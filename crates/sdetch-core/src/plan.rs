//! What gets written where: an ordered list of writes, and the checker that accepts or
//! rejects such a list. Nothing is written unless `check` said yes, so a bug in `build`
//! becomes a refused plan, not a damaged disk.

use crate::ptable::Layout;
use crate::range::{MAX_OFFSET, Range, RangeError, covers_all, is_canonical, normalize, subtract};

/// Writes are widened to this alignment (image data, so harmless) and gaps below
/// `MERGE_GAP` are filled in, to keep the link busy with big sequential writes.
pub const ALIGN: u64 = 4096;
pub const MERGE_GAP: u64 = 1 << 20;
/// Zeroed at the end of the disk, so no stale GPT backup header (last 33 sectors) from an
/// earlier layout is left.
pub const TAIL_WIPE: u64 = 64 << 10;

const SECTOR: u64 = 512;

/// Where the bytes of a segment come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    /// Bytes at the same offset in the image file.
    Image,
    /// Bytes of the overlay with this id.
    Overlay(u32),
    Zero,
}

/// One write: the disk byte range and its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seg {
    pub range: Range,
    pub src: Src,
}

/// A part of the disk whose bytes are replaced: `region` is the disk byte range the overlay
/// owns, `need` the bytes inside it that must be written.
pub struct OverlayNeed<'a> {
    pub id: u32,
    pub region: Range,
    pub need: &'a [Range],
}

pub struct PlanInput<'a> {
    /// Bytes readable from the image file.
    pub image_size: u64,
    /// End of the image on disk; more than `image_size` after a grow.
    pub logical_size: u64,
    pub disk_size: u64,
    /// Image bytes that must reach the disk (before overlays are taken out).
    pub image_need: &'a [Range],
    pub overlays: &'a [OverlayNeed<'a>],
    /// 0 or `TAIL_WIPE`.
    pub tail_wipe: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PlanError {
    Input(&'static str),
    Range(RangeError),
    CheckFailed,
}

/// Segments that passed `check`. Only `build` makes one.
#[derive(Debug)]
pub struct Plan {
    segs: Vec<Seg>,
}

impl Plan {
    pub fn segs(&self) -> &[Seg] {
        &self.segs
    }

    /// Sum of the segment lengths.
    pub fn bytes(&self) -> u64 {
        self.segs
            .iter()
            .fold(0, |sum, s| sum.saturating_add(s.range.len()))
    }
}

pub enum SegVsOverlay {
    Bad,
    Clear,
    Inside,
}

/// Rules 2 to 5 of `check` for one segment against one overlay. `image_size`,
/// `logical_size` and `disk_size` as in `PlanInput`.
pub fn seg_vs_overlay(
    seg: Seg,
    overlay_id: u32,
    region: Range,
    image_size: u64,
    logical_size: u64,
    disk_size: u64,
) -> SegVsOverlay {
    let r = seg.range;
    if r.end() > disk_size || r.off() % SECTOR != 0 || r.len() % SECTOR != 0 {
        return SegVsOverlay::Bad;
    }
    match seg.src {
        Src::Image if r.end() > image_size || !r.disjoint(region) => SegVsOverlay::Bad,
        Src::Zero if r.off() < logical_size => SegVsOverlay::Bad,
        Src::Overlay(id) if id == overlay_id && r.within(region) => SegVsOverlay::Inside,
        _ => SegVsOverlay::Clear,
    }
}

/// Rules 2 to 5 for one segment: no overlay gives `Bad`, and an `Overlay` segment is
/// `Inside` at least one.
fn seg_ok(inp: &PlanInput, seg: Seg) -> bool {
    let is_overlay = matches!(seg.src, Src::Overlay(_));
    let verdict = |id: u32, region: Range| {
        seg_vs_overlay(
            seg,
            id,
            region,
            inp.image_size,
            inp.logical_size,
            inp.disk_size,
        )
    };
    if inp.overlays.is_empty() {
        // One call with an empty region and an id the segment does not have.
        let other_id = match seg.src {
            Src::Overlay(id) => id.wrapping_add(1),
            _ => 0,
        };
        return !is_overlay
            && Range::new(0, 0)
                .is_some_and(|empty| matches!(verdict(other_id, empty), SegVsOverlay::Clear));
    }
    let mut inside = false;
    for o in inp.overlays {
        match verdict(o.id, o.region) {
            SegVsOverlay::Bad => return false,
            SegVsOverlay::Inside => inside = true,
            SegVsOverlay::Clear => {}
        }
    }
    inside || !is_overlay
}

fn ranges_from(segs: &[Seg], src: Src) -> Vec<Range> {
    segs.iter()
        .filter(|s| s.src == src)
        .map(|s| s.range)
        .collect()
}

/// Model `planCheck`. `tail_wipe` plays no part.
pub fn check(inp: &PlanInput, segs: &[Seg]) -> bool {
    let ranges: Vec<Range> = segs.iter().map(|s| s.range).collect();
    if !is_canonical(&ranges) || !segs.iter().all(|s| seg_ok(inp, *s)) {
        return false;
    }
    let mut outside = inp.image_need.to_vec();
    for o in inp.overlays {
        outside = subtract(&outside, o.region);
    }
    covers_all(&outside, &ranges_from(segs, Src::Image))
        && inp
            .overlays
            .iter()
            .all(|o| covers_all(o.need, &ranges_from(segs, Src::Overlay(o.id))))
}

fn sector_aligned(r: Range) -> bool {
    r.off() % SECTOR == 0 && r.len() % SECTOR == 0
}

fn validate(inp: &PlanInput) -> Result<(), &'static str> {
    let sizes = [inp.image_size, inp.logical_size, inp.disk_size];
    if !(inp.image_size <= inp.logical_size
        && inp.logical_size <= inp.disk_size
        && inp.disk_size <= MAX_OFFSET)
    {
        return Err("sizes must satisfy image <= logical <= disk <= MAX_OFFSET");
    }
    if sizes.iter().any(|s| s % SECTOR != 0) {
        return Err("sizes must be multiples of 512");
    }
    if !is_canonical(inp.image_need) || inp.image_need.iter().any(|r| r.end() > inp.image_size) {
        return Err("image_need must be canonical and inside the image");
    }
    let regions: Vec<Range> = inp.overlays.iter().map(|o| o.region).collect();
    if !is_canonical(&regions)
        || regions
            .iter()
            .any(|r| r.end() > inp.logical_size || !sector_aligned(*r))
    {
        return Err("overlay regions must be canonical, sector aligned and inside the image");
    }
    let mut ids: Vec<u32> = inp.overlays.iter().map(|o| o.id).collect();
    ids.sort_unstable();
    if ids.windows(2).any(|w| matches!(w, [a, b] if a == b)) {
        return Err("overlay ids must be distinct");
    }
    if inp
        .overlays
        .iter()
        .any(|o| !is_canonical(o.need) || o.need.iter().any(|r| !r.within(o.region)))
    {
        return Err("an overlay need must be canonical and inside its region");
    }
    if inp.tail_wipe != 0 && inp.tail_wipe != TAIL_WIPE {
        return Err("tail_wipe must be 0 or TAIL_WIPE");
    }
    Ok(())
}

/// The part of `r` inside `region`, when there is one.
fn clip(r: Range, region: Range) -> Option<Range> {
    let off = r.off().max(region.off());
    let len = r.end().min(region.end()).checked_sub(off)?;
    Range::new(off, len).filter(|c| !c.is_empty())
}

pub fn build(inp: &PlanInput) -> Result<Plan, PlanError> {
    validate(inp).map_err(PlanError::Input)?;

    let mut image =
        normalize(inp.image_need, ALIGN, MERGE_GAP, inp.image_size).map_err(PlanError::Range)?;
    for o in inp.overlays {
        image = subtract(&image, o.region);
    }
    let mut segs: Vec<Seg> = image
        .into_iter()
        .map(|range| Seg {
            range,
            src: Src::Image,
        })
        .collect();

    for o in inp.overlays {
        let wide = normalize(o.need, ALIGN, MERGE_GAP, o.region.end()).map_err(PlanError::Range)?;
        segs.extend(wide.into_iter().filter_map(|r| {
            Some(Seg {
                range: clip(r, o.region)?,
                src: Src::Overlay(o.id),
            })
        }));
    }

    if inp.tail_wipe > 0 {
        let start = inp
            .disk_size
            .saturating_sub(inp.tail_wipe)
            .checked_div(ALIGN)
            .and_then(|q| q.checked_mul(ALIGN));
        let tail = start
            .filter(|s| *s >= inp.logical_size)
            .and_then(|s| Range::new(s, inp.disk_size.checked_sub(s)?))
            .filter(|r| !r.is_empty());
        segs.extend(tail.map(|range| Seg {
            range,
            src: Src::Zero,
        }));
    }

    segs.sort_by_key(|s| s.range.off());
    if !check(inp, &segs) {
        return Err(PlanError::CheckFailed);
    }
    Ok(Plan { segs })
}

/// The image bytes that must reach the disk: everything outside the partitions, and of
/// each partition its `used` ranges (relative to the partition) or, without an entry in
/// `used`, all of it.
pub fn image_need(
    layout: &Layout,
    image_size: u64,
    used: &[(u32, &[Range])],
) -> Result<Vec<Range>, PlanError> {
    let whole = |off: u64, end: u64| end.checked_sub(off).and_then(|len| Range::new(off, len));
    let table = match layout {
        Layout::Opaque(_) => {
            let all = whole(0, image_size).ok_or(PlanError::Input("image size out of range"))?;
            return Ok(vec![all]);
        }
        Layout::Table(t) => t,
    };
    let mut out: Vec<Range> = Vec::new();
    let mut cursor = 0u64;
    for p in &table.partitions {
        // Everything outside the partitions (partition table, alignment gaps) is needed.
        out.extend(whole(cursor, p.range.off()).filter(|r| !r.is_empty()));
        cursor = cursor.max(p.range.end());
        match used.iter().find(|(index, _)| *index == p.index) {
            None => out.extend(Some(p.range).filter(|r| !r.is_empty())),
            Some((_, ranges)) => {
                if !is_canonical(ranges) {
                    return Err(PlanError::Input("used ranges must be canonical"));
                }
                for r in *ranges {
                    let shifted = p
                        .range
                        .off()
                        .checked_add(r.off())
                        .and_then(|off| Range::new(off, r.len()))
                        .filter(|s| s.within(p.range));
                    out.push(shifted.ok_or(PlanError::Input("used range leaves its partition"))?);
                }
            }
        }
    }
    out.extend(whole(cursor, image_size).filter(|r| !r.is_empty()));
    Ok(out)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::*;

    fn r(off: u64, len: u64) -> Range {
        Range::new(off, len).unwrap()
    }

    fn seg(off: u64, len: u64, src: Src) -> Seg {
        Seg {
            range: r(off, len),
            src,
        }
    }

    // The plan examples of proofs/Sdetch/Examples.lean, same values: image need [0, 8192),
    // an overlay owning [4096, 8192), a zero tail at the disk end.
    #[test]
    fn check_examples() {
        let image_need = [r(0, 8192)];
        let overlay_need = [r(4096, 512)];
        let overlays = [OverlayNeed {
            id: 1,
            region: r(4096, 4096),
            need: &overlay_need,
        }];
        let inp = PlanInput {
            image_size: 8192,
            logical_size: 8192,
            disk_size: 16384,
            image_need: &image_need,
            overlays: &overlays,
            tail_wipe: 0,
        };
        assert!(check(
            &inp,
            &[
                seg(0, 4096, Src::Image),
                seg(4096, 512, Src::Overlay(1)),
                seg(12288, 4096, Src::Zero)
            ]
        ));
        // The image must not supply bytes of the overlay region.
        assert!(!check(&inp, &[seg(0, 8192, Src::Image)]));
        // A needed image byte is missing.
        assert!(!check(
            &inp,
            &[seg(512, 3584, Src::Image), seg(4096, 512, Src::Overlay(1))]
        ));
        // A write past the end of the disk.
        assert!(!check(
            &inp,
            &[
                seg(0, 4096, Src::Image),
                seg(4096, 512, Src::Overlay(1)),
                seg(12288, 8192, Src::Zero)
            ]
        ));
    }
}

#[cfg(kani)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod proofs {
    use super::*;

    #[kani::proof]
    fn check_seg_vs_overlay() {
        let src = match kani::any::<u8>() % 3 {
            0 => Src::Image,
            1 => Src::Overlay(kani::any()),
            _ => Src::Zero,
        };
        let seg = Seg {
            range: kani::any(),
            src,
        };
        let overlay_id: u32 = kani::any();
        let region: Range = kani::any();
        let image_size: u64 = kani::any();
        let logical_size: u64 = kani::any();
        let disk_size: u64 = kani::any();
        let b: u64 = kani::any();
        let v = seg_vs_overlay(seg, overlay_id, region, image_size, logical_size, disk_size);
        if !matches!(v, SegVsOverlay::Bad) {
            assert!(seg.range.end() <= disk_size);
            assert!(seg.range.off() % 512 == 0 && seg.range.len() % 512 == 0);
            if seg.src == Src::Image {
                assert!(seg.range.end() <= image_size);
                if seg.range.contains(b) {
                    assert!(!region.contains(b));
                }
            }
            if seg.src == Src::Zero {
                assert!(logical_size <= seg.range.off());
            }
        }
        if matches!(v, SegVsOverlay::Inside) {
            assert_eq!(seg.src, Src::Overlay(overlay_id));
            if seg.range.contains(b) {
                assert!(region.contains(b));
            }
        }
        kani::cover!(matches!(v, SegVsOverlay::Bad));
        kani::cover!(matches!(v, SegVsOverlay::Clear));
        kani::cover!(matches!(v, SegVsOverlay::Inside));
    }
}
