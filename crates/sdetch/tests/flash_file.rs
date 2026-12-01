mod common;

use common::tools::require_e2fsprogs;
use common::{TempDir, ext_files, linux_image, plain_image};
use sdetch::Error;
use sdetch::engine::{Job, Note, Prepared, Report, prepare, run};
use sdetch::event::{Event, Phase};
use sdetch::image::Image;
use sdetch::overlay::{Overlay, OverlayData};
use sdetch::target::Target;
use sdetch_core::plan::TAIL_WIPE;
use sdetch_core::range::Range;
use std::fs::{self, File, OpenOptions};
use std::io::Cursor;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const EXTRA: u64 = 8 << 20;

fn job(path: &Path) -> Job {
    Job {
        image: Image::open(path).unwrap(),
        overlays: Vec::new(),
        logical_size: None,
        full: false,
        verify: true,
        tail_wipe: true,
    }
}

/// A file of `size` bytes, pre-filled with 0xA5.
fn target_file(dir: &TempDir, size: u64) -> File {
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(dir.path().join("target.bin"))
        .unwrap();
    f.set_len(size).unwrap();
    Target::write_all_at(&f, &vec![0xA5; size as usize], 0).unwrap();
    f
}

fn read_all(f: &File) -> Vec<u8> {
    let mut v = vec![0u8; f.metadata().unwrap().len() as usize];
    Target::read_exact_at(f, &mut v, 0).unwrap();
    v
}

fn flash(job: &Job, target: &File) -> (Prepared, Report) {
    let disk = target.metadata().unwrap().len();
    let prep = prepare(job, disk).unwrap();
    let report = run(job, &prep, target, &|_| {}, &AtomicBool::new(false)).unwrap();
    (prep, report)
}

#[test]
fn plain_roundtrip() {
    let fx = plain_image();
    let dir = TempDir::new("roundtrip");
    let size = fx.bytes.len() as u64;
    let target = target_file(&dir, size + EXTRA);
    let (prep, report) = flash(&job(&fx.path), &target);
    let disk = read_all(&target);
    let n = fx.bytes.len();
    assert_eq!(&disk[..n], &fx.bytes[..]);
    let tail = disk.len() - TAIL_WIPE as usize;
    assert!(disk[tail..].iter().all(|b| *b == 0));
    assert!(disk[n..tail].iter().all(|b| *b == 0xA5));
    assert_eq!(report.written, prep.plan.bytes());
    assert!(report.verified);
}

#[test]
fn ext_is_trimmed() {
    let Some(fx) = linux_image() else { return };
    let Some([e2fsck, debugfs]) = require_e2fsprogs(["e2fsck", "debugfs"]) else {
        return;
    };
    let dir = TempDir::new("trim");
    let target = target_file(&dir, fx.bytes.len() as u64 + EXTRA);
    flash(&job(&fx.path), &target);
    let disk = read_all(&target);

    let (off, len) = fx.parts[1];
    let part = &disk[off as usize..(off + len) as usize];
    let part_path = dir.path().join("part2.img");
    fs::write(&part_path, part).unwrap();
    let part_str = part_path.to_str().unwrap();
    let fsck = Command::new(e2fsck)
        .args(["-fn", part_str])
        .output()
        .unwrap();
    assert!(fsck.status.success(), "{fsck:?}");
    for (name, data) in ext_files() {
        let out = Command::new(&debugfs)
            .args(["-R", &format!("cat {name}"), part_str])
            .output()
            .unwrap();
        assert!(out.stdout == data, "{name} differs");
    }
    assert!(
        part.chunks_exact(4096)
            .any(|b| b.iter().all(|x| *x == 0xA5)),
        "no block of the ext4 partition was left alone"
    );

    let (off, len) = fx.parts[0];
    let fat = Cursor::new(disk[off as usize..(off + len) as usize].to_vec());
    let fs = fatfs::FileSystem::new(fat, fatfs::FsOptions::new()).unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(
        &mut fs.root_dir().open_file("hello.txt").unwrap(),
        &mut text,
    )
    .unwrap();
    assert_eq!(text, "hello from the fat partition\n");
}

#[test]
fn full_writes_everything() {
    let Some(fx) = linux_image() else { return };
    let dir = TempDir::new("full");
    let target = target_file(&dir, fx.bytes.len() as u64 + EXTRA);
    let mut j = job(&fx.path);
    j.full = true;
    flash(&j, &target);
    assert_eq!(&read_all(&target)[..fx.bytes.len()], &fx.bytes[..]);
}

#[test]
fn overlay_replaces_partition() {
    let fx = plain_image();
    let dir = TempDir::new("overlay");
    let target = target_file(&dir, fx.bytes.len() as u64 + EXTRA);
    let (off, len) = fx.parts[0];
    let region = Range::new(off, len).unwrap();
    let data = common::lcg_bytes(7, len as usize);
    let mut j = job(&fx.path);
    j.overlays.push(Overlay {
        region,
        need: vec![region],
        data: OverlayData::Mem(data.clone()),
    });
    let (prep, _) = flash(&j, &target);
    let disk = read_all(&target);
    let (a, b) = (off as usize, (off + len) as usize);
    assert_eq!(&disk[a..b], &data[..]);
    assert_eq!(&disk[..a], &fx.bytes[..a]);
    assert_eq!(&disk[b..fx.bytes.len()], &fx.bytes[b..]);
    assert_eq!(prep.parts[0].note, Some(Note::Replaced));
    assert_eq!(prep.parts[0].written, len);
}

/// A target in memory that flips one bit in reads covering `fault`.
struct Faulty {
    disk: Mutex<Vec<u8>>,
    fault: u64,
}

impl Target for Faulty {
    fn write_all_at(&self, buf: &[u8], off: u64) -> std::io::Result<()> {
        self.disk.lock().unwrap()[off as usize..off as usize + buf.len()].copy_from_slice(buf);
        Ok(())
    }

    fn read_exact_at(&self, buf: &mut [u8], off: u64) -> std::io::Result<()> {
        let disk = self.disk.lock().unwrap();
        buf.copy_from_slice(&disk[off as usize..off as usize + buf.len()]);
        if (off..off + buf.len() as u64).contains(&self.fault) {
            buf[(self.fault - off) as usize] ^= 1;
        }
        Ok(())
    }

    fn sync(&self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn verify_catches_corruption() {
    let fx = plain_image();
    let fault = 3 << 20;
    let target = Faulty {
        disk: Mutex::new(vec![0xA5; fx.bytes.len() + (8 << 20)]),
        fault,
    };
    let j = job(&fx.path);
    let prep = prepare(&j, fx.bytes.len() as u64 + (8 << 20)).unwrap();
    match run(&j, &prep, &target, &|_| {}, &AtomicBool::new(false)) {
        Err(Error::VerifyMismatch { off, len }) => assert!((off..off + len).contains(&fault)),
        other => panic!("expected VerifyMismatch, got {other:?}"),
    }
}

#[test]
fn cancel_stops() {
    let fx = plain_image();
    let dir = TempDir::new("cancel");
    let target = target_file(&dir, fx.bytes.len() as u64 + EXTRA);
    let j = job(&fx.path);
    let prep = prepare(&j, fx.bytes.len() as u64 + EXTRA).unwrap();
    let cancel = AtomicBool::new(false);
    let result = run(
        &j,
        &prep,
        &target,
        &|e| {
            if matches!(e, Event::Advanced { .. }) {
                cancel.store(true, Ordering::Relaxed);
            }
        },
        &cancel,
    );
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
}

#[test]
fn too_small() {
    let fx = plain_image();
    let j = job(&fx.path);
    let disk = fx.bytes.len() as u64 - 512;
    assert!(matches!(
        prepare(&j, disk),
        Err(Error::DoesNotFit { disk: d, .. }) if d == disk
    ));
}

#[test]
fn events_are_ordered() {
    let fx = plain_image();
    let dir = TempDir::new("events");
    let target = target_file(&dir, fx.bytes.len() as u64 + EXTRA);
    let j = job(&fx.path);
    let prep = prepare(&j, fx.bytes.len() as u64 + EXTRA).unwrap();
    let events = Mutex::new(Vec::new());
    run(
        &j,
        &prep,
        &target,
        &|e| events.lock().unwrap().push(e),
        &AtomicBool::new(false),
    )
    .unwrap();
    let events = events.into_inner().unwrap();
    for phase in [Phase::Write, Phase::Verify] {
        let mine: Vec<&Event> = events
            .iter()
            .filter(|e| match e {
                Event::Started { phase: p, .. }
                | Event::Advanced { phase: p, .. }
                | Event::Finished { phase: p, .. } => *p == phase,
            })
            .collect();
        let Some(Event::Started { total, .. }) = mine.first() else {
            panic!("{phase:?}: no Started first");
        };
        assert!(matches!(mine.last(), Some(Event::Finished { bytes, .. }) if bytes == total));
        let dones: Vec<u64> = mine
            .iter()
            .filter_map(|e| match e {
                Event::Advanced { done, .. } => Some(*done),
                _ => None,
            })
            .collect();
        assert!(dones.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(dones.last(), Some(total));
        assert_eq!(
            mine.len(),
            dones.len() + 2,
            "{phase:?}: one Started, one Finished"
        );
    }
}

#[test]
fn skip_verify_reports_not_verified() {
    let fx = plain_image();
    let dir = TempDir::new("skip-verify");
    let target = target_file(&dir, fx.bytes.len() as u64 + EXTRA);
    let mut j = job(&fx.path);
    j.verify = false;
    let prep = prepare(&j, fx.bytes.len() as u64 + EXTRA).unwrap();
    let events = Mutex::new(Vec::new());
    let report = run(
        &j,
        &prep,
        &target,
        &|e| events.lock().unwrap().push(e),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(&read_all(&target)[..fx.bytes.len()], &fx.bytes[..]);
    assert!(!report.verified);
    assert!(report.verify_time.is_none());
    let saw_verify = events.into_inner().unwrap().iter().any(|e| match e {
        Event::Started { phase, .. }
        | Event::Advanced { phase, .. }
        | Event::Finished { phase, .. } => *phase == Phase::Verify,
    });
    assert!(!saw_verify);
}

#[test]
fn skip_verify_does_not_read_back() {
    let fx = plain_image();
    let target = Faulty {
        disk: Mutex::new(vec![0xA5; fx.bytes.len() + (8 << 20)]),
        fault: 3 << 20,
    };
    let mut j = job(&fx.path);
    j.verify = false;
    let prep = prepare(&j, fx.bytes.len() as u64 + (8 << 20)).unwrap();
    let report = run(&j, &prep, &target, &|_| {}, &AtomicBool::new(false)).unwrap();
    assert!(!report.verified);
}
