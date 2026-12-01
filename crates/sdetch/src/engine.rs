//! Plan a flash and carry it out: a reader thread fills page-aligned 4 MiB buffers from the
//! image (or an overlay), the calling thread hashes (XXH3) and writes them; verification
//! re-reads every written chunk from the target and compares hashes.

use crate::buffer::AlignedBuf;
use crate::error::{Error, Result, io};
use crate::event::{Event, Phase};
use crate::image::{FsKind, Image, inspect};
use crate::overlay::{Overlay, OverlayData};
use crate::target::Target;
use sdetch_core::ext4::FullReason;
use sdetch_core::outcome::{Outcome, outcome};
use sdetch_core::plan::{self, OverlayNeed, Plan, PlanInput, Seg, Src, TAIL_WIPE};
use sdetch_core::ptable::{Layout, Partition};
use sdetch_core::range::{Range, chunks};
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};
use xxhash_rust::xxh3::xxh3_64;

pub const CHUNK: u64 = 4 << 20;

pub struct Job {
    pub image: Image,
    pub overlays: Vec<Overlay>,
    /// `None` = image size.
    pub logical_size: Option<u64>,
    /// Write every byte of the image.
    pub full: bool,
    pub verify: bool,
    pub tail_wipe: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    Full(FullReason),
    Mismatched(u32),
    Replaced,
}

#[derive(Clone, Debug)]
pub struct PartReport {
    pub partition: Partition,
    /// `Some` for ext2/3/4.
    pub ext_block_size: Option<u64>,
    pub written: u64,
    pub note: Option<Note>,
}

pub struct Prepared {
    pub plan: Plan,
    pub parts: Vec<PartReport>,
    pub image_size: u64,
    pub logical_size: u64,
    pub disk_size: u64,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub written: u64,
    pub verified: bool,
    pub write_time: Duration,
    pub verify_time: Option<Duration>,
}

fn overlap(a: Range, b: Range) -> u64 {
    a.end().min(b.end()).saturating_sub(a.off().max(b.off()))
}

pub fn prepare(job: &Job, disk_size: u64) -> Result<Prepared> {
    let image = &job.image;
    let logical = job.logical_size.unwrap_or(image.size());
    if logical > disk_size {
        return Err(Error::DoesNotFit {
            image: logical,
            disk: disk_size,
        });
    }
    let infos = if job.full {
        Vec::new()
    } else {
        inspect(image)?
    };
    let used: Vec<(u32, &[Range])> = infos
        .iter()
        .filter_map(|i| match &i.fs {
            FsKind::Ext(m) => Some((i.partition.index, &m.ranges[..])),
            FsKind::Other => None,
        })
        .collect();
    let image_need = plan::image_need(image.layout(), image.size(), &used).map_err(Error::Plan)?;

    for (i, o) in job.overlays.iter().enumerate() {
        let short = match &o.data {
            OverlayData::Mem(v) => v.len() as u64 != o.region.len(),
            OverlayData::File(f) => {
                f.metadata().map_err(io(format!("overlay {i}")))?.len() < o.region.len()
            }
        };
        if short {
            return Err(Error::Image(format!(
                "overlay {i} does not hold the {} bytes of its region",
                o.region.len()
            )));
        }
    }
    let mut needs: Vec<OverlayNeed> = job
        .overlays
        .iter()
        .enumerate()
        .map(|(i, o)| OverlayNeed {
            id: i as u32,
            region: o.region,
            need: &o.need,
        })
        .collect();
    needs.sort_by_key(|o| o.region.off());

    let plan = plan::build(&PlanInput {
        image_size: image.size(),
        logical_size: logical,
        disk_size,
        image_need: &image_need,
        overlays: &needs,
        tail_wipe: if job.tail_wipe { TAIL_WIPE } else { 0 },
    })
    .map_err(Error::Plan)?;

    let parts = match image.layout() {
        Layout::Table(t) => t
            .partitions
            .iter()
            .map(|p| {
                let map = infos
                    .iter()
                    .find(|i| i.partition.index == p.index)
                    .and_then(|i| match &i.fs {
                        FsKind::Ext(m) => Some(m),
                        FsKind::Other => None,
                    });
                let note = if job
                    .overlays
                    .iter()
                    .any(|o| o.region.contains(p.range.off()))
                {
                    Some(Note::Replaced)
                } else if let Some(reason) = map.and_then(|m| m.full) {
                    Some(Note::Full(reason))
                } else {
                    map.filter(|m| m.mismatched_groups > 0)
                        .map(|m| Note::Mismatched(m.mismatched_groups))
                };
                PartReport {
                    partition: p.clone(),
                    ext_block_size: map.filter(|m| m.full.is_none()).map(|m| m.block_size),
                    written: plan.segs().iter().map(|s| overlap(s.range, p.range)).sum(),
                    note,
                }
            })
            .collect(),
        Layout::Opaque(_) => Vec::new(),
    };
    Ok(Prepared {
        plan,
        parts,
        image_size: image.size(),
        logical_size: logical,
        disk_size,
    })
}

#[derive(Clone, Copy)]
struct Chunk {
    range: Range,
    seg: usize,
}

fn chunk_list(segs: &[Seg]) -> Vec<Chunk> {
    segs.iter()
        .enumerate()
        .flat_map(|(seg, s)| {
            chunks(s.range, CHUNK)
                .into_iter()
                .map(move |range| Chunk { range, seg })
        })
        .collect()
}

fn fill(job: &Job, seg: &Seg, c: Range, buf: &mut [u8]) -> Result<()> {
    match seg.src {
        Src::Image => FileExt::read_exact_at(job.image.file(), buf, c.off())
            .map_err(io(format!("reading the image at byte {}", c.off()))),
        Src::Overlay(i) => {
            let o = job.overlays.get(i as usize).ok_or_else(|| {
                Error::Image(format!("the plan names overlay {i}, which is missing"))
            })?;
            let at = c.off().saturating_sub(o.region.off());
            match &o.data {
                OverlayData::Mem(v) => {
                    let src = usize::try_from(at)
                        .ok()
                        .and_then(|s| v.get(s..s.checked_add(buf.len())?))
                        .ok_or_else(|| Error::Image(format!("overlay {i} is too short")))?;
                    buf.copy_from_slice(src);
                    Ok(())
                }
                OverlayData::File(f) => FileExt::read_exact_at(f, buf, at)
                    .map_err(io(format!("reading overlay {i} at byte {at}"))),
            }
        }
        Src::Zero => {
            buf.fill(0);
            Ok(())
        }
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

pub fn run(
    job: &Job,
    prep: &Prepared,
    target: &dyn Target,
    on_event: &(dyn Fn(Event) + Sync),
    cancel: &AtomicBool,
) -> Result<Report> {
    let segs = prep.plan.segs();
    let list = chunk_list(segs);
    let total = prep.plan.bytes();
    let mut hashes = vec![0u64; list.len()];

    // Write.
    let started = Instant::now();
    on_event(Event::Started {
        phase: Phase::Write,
        total,
    });
    let (tx, rx) = sync_channel::<Result<(usize, AlignedBuf)>>(6);
    std::thread::scope(|scope| -> Result<()> {
        let list = &list;
        scope.spawn(move || {
            for (i, c) in list.iter().enumerate() {
                let mut b = AlignedBuf::new(CHUNK as usize);
                let filled = segs
                    .get(c.seg)
                    .ok_or_else(|| Error::Image("internal: chunk without segment".into()))
                    .and_then(|s| fill(job, s, c.range, b.slice_mut(c.range.len() as usize)));
                let msg = filled.map(|()| (i, b));
                let stop = msg.is_err();
                if tx.send(msg).is_err() || stop {
                    return;
                }
            }
        });
        let outcome = (|| -> Result<()> {
            let mut done = 0u64;
            for msg in rx.iter() {
                let (i, b) = msg?;
                check_cancel(cancel)?;
                let c = list[i].range;
                let data = b.slice(c.len() as usize);
                hashes[i] = xxh3_64(data);
                target
                    .write_all_at(data, c.off())
                    .map_err(io(format!("writing at byte {}", c.off())))?;
                done += c.len();
                on_event(Event::Advanced {
                    phase: Phase::Write,
                    done,
                });
            }
            Ok(())
        })();
        // Closing the channel stops the reader thread before the scope waits for it.
        drop(rx);
        outcome
    })?;
    // The read-back below is the check that counts.
    target.sync().ok();
    let write_time = started.elapsed();
    on_event(Event::Finished {
        phase: Phase::Write,
        bytes: total,
        elapsed: write_time,
    });
    // What may be reported is decided by the kernel's `outcome`, nowhere else.
    let skip_verify = !job.verify;
    if outcome(skip_verify, true, false) == Outcome::Written {
        return Ok(Report {
            written: total,
            verified: false,
            write_time,
            verify_time: None,
        });
    }

    // Verify.
    let started = Instant::now();
    on_event(Event::Started {
        phase: Phase::Verify,
        total,
    });
    let mut b = AlignedBuf::new(CHUNK as usize);
    let mut done = 0u64;
    for (i, c) in list.iter().enumerate() {
        check_cancel(cancel)?;
        let data = b.slice_mut(c.range.len() as usize);
        target
            .read_exact_at(data, c.range.off())
            .map_err(io(format!("reading back at byte {}", c.range.off())))?;
        if xxh3_64(data) != hashes[i] && outcome(skip_verify, true, false) == Outcome::Failed {
            return Err(Error::VerifyMismatch {
                off: c.range.off(),
                len: c.range.len(),
            });
        }
        done += c.range.len();
        on_event(Event::Advanced {
            phase: Phase::Verify,
            done,
        });
    }
    let verify_time = started.elapsed();
    on_event(Event::Finished {
        phase: Phase::Verify,
        bytes: total,
        elapsed: verify_time,
    });
    Ok(Report {
        written: total,
        verified: outcome(skip_verify, true, true) == Outcome::Verified,
        write_time,
        verify_time: Some(verify_time),
    })
}
