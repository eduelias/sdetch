//! Property tests for `plan`: `build` on random valid input, a byte-level simulation of
//! the plan it returns, and `image_need` on random tables.

use proptest::prelude::*;
use sdetch_core::plan::{
    OverlayNeed, Plan, PlanError, PlanInput, Src, TAIL_WIPE, build, check, image_need,
};
use sdetch_core::ptable::{Layout, Partition, Scheme, Table, TypeId};
use sdetch_core::range::{Range, is_canonical};

fn range(off: u64, len: u64) -> Range {
    Range::new(off, len).unwrap()
}

/// A canonical list inside `[0, len)`, from (gap, length) pairs laid end to end.
fn canonical_within(len: u64, pairs: &[(u64, u64)]) -> Vec<Range> {
    let mut out = Vec::new();
    let mut at = 0;
    for &(gap, n) in pairs {
        if at + gap + n > len {
            break;
        }
        out.push(range(at + gap, n));
        at += gap + n;
    }
    out
}

/// Deterministic bytes for the simulated image and overlay.
fn lcg_bytes(seed: u64, len: u64) -> Vec<u8> {
    let mut x = seed;
    (0..len)
        .map(|_| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) as u8
        })
        .collect()
}

/// (gap, length) pairs for `canonical_within`.
type Pairs = Vec<(u64, u64)>;

/// What proptest draws; `Case::new` turns it into valid input.
#[derive(Clone, Debug)]
struct Raw {
    /// Per partition: gap before it and length, in units; its `used` pairs, if any.
    parts: Vec<(u64, u64, Option<Pairs>)>,
    tail_units: u64,
    grow_sectors: u64,
    disk_extra_sectors: u64,
    tail_wipe: bool,
    /// Partition picked for the overlay (modulo the partition count), its id, its need.
    overlay: Option<(usize, u32, Pairs)>,
    extend_overlay: bool,
    seed: u64,
}

fn raw() -> impl Strategy<Value = Raw> {
    let pairs = || prop::collection::vec((0..3000u64, 1..6000u64), 0..5);
    (
        prop::collection::vec((1..6u64, 1..12u64, prop::option::of(pairs())), 0..=3),
        0..4u64,
        0..16u64,
        1..300u64,
        any::<bool>(),
        prop::option::of((0..3usize, any::<u32>(), pairs())),
        any::<bool>(),
        any::<u64>(),
    )
        .prop_map(
            |(
                parts,
                tail_units,
                grow_sectors,
                disk_extra_sectors,
                tail_wipe,
                overlay,
                extend_overlay,
                seed,
            )| Raw {
                parts,
                tail_units,
                grow_sectors,
                disk_extra_sectors,
                tail_wipe,
                overlay,
                extend_overlay,
                seed,
            },
        )
}

/// Valid input for `build`, owned.
struct Case {
    image_size: u64,
    logical_size: u64,
    disk_size: u64,
    tail_wipe: u64,
    table: Table,
    used: Vec<(u32, Vec<Range>)>,
    need: Vec<Range>,
    /// Id, region and need of the overlay.
    overlay: Option<(u32, Range, Vec<Range>)>,
    seed: u64,
}

impl Case {
    /// Partition offsets and lengths are multiples of `unit`.
    fn new(raw: &Raw, unit: u64) -> Case {
        let mut partitions = Vec::new();
        let mut used = Vec::new();
        let mut at = 0;
        for (i, (gap, len, used_pairs)) in raw.parts.iter().enumerate() {
            let p = range(at + gap * unit, len * unit);
            at = p.end();
            let index = i as u32 + 1;
            if let Some(pairs) = used_pairs {
                used.push((index, canonical_within(p.len(), pairs)));
            }
            partitions.push(Partition {
                index,
                range: p,
                type_id: TypeId::Mbr(0x83),
            });
        }
        let image_size = (at + raw.tail_units * unit).max(1024);
        let logical_size = image_size + raw.grow_sectors * 512;
        let disk_size = logical_size + raw.disk_extra_sectors * 512;
        let table = Table {
            scheme: Scheme::Mbr,
            partitions,
        };
        let used_refs: Vec<(u32, &[Range])> = used.iter().map(|(i, v)| (*i, &v[..])).collect();
        let need = image_need(&Layout::Table(table.clone()), image_size, &used_refs).unwrap();

        let overlay = raw.overlay.as_ref().and_then(|(pick, id, pairs)| {
            let count = table.partitions.len();
            let p = table.partitions.get(pick % count.max(1))?;
            // The last partition may have been grown up to the logical size.
            let last = pick % count == count - 1;
            let end = if last && raw.extend_overlay {
                logical_size
            } else {
                p.range.end()
            };
            let region = range(p.range.off(), end - p.range.off());
            let need = canonical_within(region.len(), pairs)
                .iter()
                .map(|r| range(region.off() + r.off(), r.len()))
                .collect();
            Some((*id, region, need))
        });
        Case {
            image_size,
            logical_size,
            disk_size,
            tail_wipe: if raw.tail_wipe { TAIL_WIPE } else { 0 },
            table,
            used,
            need,
            overlay,
            seed: raw.seed,
        }
    }

    fn with_input<T>(&self, f: impl FnOnce(&PlanInput) -> T) -> T {
        let overlays: Vec<OverlayNeed> = self
            .overlay
            .iter()
            .map(|(id, region, need)| OverlayNeed {
                id: *id,
                region: *region,
                need,
            })
            .collect();
        f(&PlanInput {
            image_size: self.image_size,
            logical_size: self.logical_size,
            disk_size: self.disk_size,
            image_need: &self.need,
            overlays: &overlays,
            tail_wipe: self.tail_wipe,
        })
    }

    fn build(&self) -> Result<Plan, PlanError> {
        self.with_input(build)
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn build_accepts_valid_input_and_the_plan_delivers_every_needed_byte(raw in raw()) {
        let case = Case::new(&raw, 512);
        let plan = case.build();
        prop_assert!(plan.is_ok(), "build failed: {:?}", plan.err());
        let plan = plan.unwrap();
        prop_assert_eq!(
            plan.bytes(),
            plan.segs().iter().map(|s| s.range.len()).sum::<u64>()
        );

        // Apply the plan to a simulated disk.
        let image = lcg_bytes(case.seed, case.image_size);
        let overlay_data = case
            .overlay
            .as_ref()
            .map(|(_, region, _)| lcg_bytes(!case.seed, region.len()));
        let mut disk = vec![0xA5u8; case.disk_size as usize];
        for seg in plan.segs() {
            let (a, b) = (seg.range.off() as usize, seg.range.end() as usize);
            match seg.src {
                Src::Image => disk[a..b].copy_from_slice(&image[a..b]),
                Src::Overlay(id) => {
                    let (overlay_id, region, _) = case.overlay.as_ref().unwrap();
                    prop_assert_eq!(id, *overlay_id);
                    let base = region.off() as usize;
                    let data = overlay_data.as_ref().unwrap();
                    disk[a..b].copy_from_slice(&data[a - base..b - base]);
                }
                Src::Zero => disk[a..b].fill(0),
            }
        }

        // Every needed overlay byte comes from the overlay; every needed image byte outside
        // the overlay region comes from the image.
        let region = case.overlay.as_ref().map(|(_, region, _)| *region);
        if let Some((_, region, need)) = &case.overlay {
            let data = overlay_data.as_ref().unwrap();
            for b in need.iter().flat_map(|r| r.off()..r.end()) {
                prop_assert_eq!(disk[b as usize], data[(b - region.off()) as usize], "overlay byte {}", b);
            }
        }
        for b in case.need.iter().flat_map(|r| r.off()..r.end()) {
            if !region.is_some_and(|g| g.contains(b)) {
                prop_assert_eq!(disk[b as usize], image[b as usize], "image byte {}", b);
            }
        }
    }

    // Holds for these inputs because the whole image lies within one MERGE_GAP, so every
    // image segment reaches back to a needed byte. In general `build` can emit an image
    // segment with no needed byte: the 4096 widening next to an overlay region that is
    // only 512-aligned.
    #[test]
    fn every_segment_but_the_zero_tail_is_required(raw in raw()) {
        let case = Case::new(&raw, 512);
        let plan = case.build().unwrap();
        for (i, seg) in plan.segs().iter().enumerate() {
            let mut fewer = plan.segs().to_vec();
            fewer.remove(i);
            let accepted = case.with_input(|inp| check(inp, &fewer));
            prop_assert_eq!(accepted, seg.src == Src::Zero, "without segment {}: {:?}", i, seg);
        }
    }

    #[test]
    fn image_need_is_canonical_and_inside_the_image(raw in raw()) {
        let case = Case::new(&raw, 512);
        prop_assert!(is_canonical(&case.need));
        prop_assert!(case.need.iter().all(|r| r.end() <= case.image_size));

        // A `used` list that is out of order, or leaves its partition, is refused.
        if let Some(p) = case.table.partitions.first() {
            let layout = Layout::Table(case.table.clone());
            let out_of_order = [range(600, 10), range(0, 10)];
            let leaves = [range(p.range.len() - 1, 2)];
            for bad in [&out_of_order[..], &leaves[..]] {
                let mut used: Vec<(u32, &[Range])> =
                    case.used.iter().map(|(i, v)| (*i, &v[..])).collect();
                used.retain(|(i, _)| *i != p.index);
                used.push((p.index, bad));
                let got = image_need(&layout, case.image_size, &used);
                prop_assert!(matches!(got, Err(PlanError::Input(_))), "accepted {:?}", bad);
            }
        }
    }
}

#[test]
fn opaque_layout_needs_the_whole_image() {
    use sdetch_core::ptable::Opaque;
    assert_eq!(
        image_need(&Layout::Opaque(Opaque::NoSignature), 4096, &[]),
        Ok(vec![range(0, 4096)])
    );
}
