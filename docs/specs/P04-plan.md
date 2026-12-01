# P04: Plan and plan check

- **Needs:** P01, P02
- **Evidence:** proved, checked
- **PORT:** `src/plan.rs`, function `build` and `Plan::add_tail_wipe`

## Outcome

`sdetch-core` turns "what must reach the disk" into an ordered list of writes, and a checker
accepts or rejects that list. The builder is ordinary tested code. The checker is the part
with a proof, and nothing is written unless the checker said yes. A bug in the builder then
becomes a refused flash, not a damaged disk.

## Files

| File | Action |
|---|---|
| `crates/sdetch-core/src/plan.rs` | create |
| `crates/sdetch-core/src/lib.rs` | modify: `pub mod plan;` |
| `crates/sdetch-core/tests/plan_props.rs` | create |
| `proofs/Sdetch/Proofs.lean` | modify: prove `planCheck_sound` |
| `docs/specs/README.md` | modify: status of P04 |

## Contract

```rust
pub const ALIGN: u64 = 4096;
pub const MERGE_GAP: u64 = 1 << 20;
pub const TAIL_WIPE: u64 = 64 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src { Image, Overlay(u32), Zero }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seg { pub range: Range, pub src: Src }

pub struct OverlayNeed<'a> { pub id: u32, pub region: Range, pub need: &'a [Range] }

pub struct PlanInput<'a> {
    pub image_size: u64,      // bytes readable from the image file
    pub logical_size: u64,    // end of the image on disk; more than image_size after a grow
    pub disk_size: u64,
    pub image_need: &'a [Range],
    pub overlays: &'a [OverlayNeed<'a>],
    pub tail_wipe: u64,       // 0 or TAIL_WIPE
}

#[derive(Debug, PartialEq, Eq)]
pub enum PlanError { Input(&'static str), Range(RangeError), CheckFailed }

pub struct Plan { segs: Vec<Seg> }                // private field: only `build` makes one
impl Plan {
    pub fn segs(&self) -> &[Seg];
    pub fn bytes(&self) -> u64;                   // sum of the segment lengths
}

pub fn check(inp: &PlanInput, segs: &[Seg]) -> bool;
pub fn build(inp: &PlanInput) -> Result<Plan, PlanError>;
pub fn image_need(layout: &Layout, image_size: u64, used: &[(u32, &[Range])])
    -> Result<Vec<Range>, PlanError>;
```

### `check`

Model `planCheck` (`tail_wipe` plays no part). It is the conjunction of:

1. the segment ranges, in order, are canonical;
2. every segment ends at or before `disk_size`, and its offset and length are multiples of
   512;
3. an `Image` segment ends at or before `image_size` and is disjoint from every overlay
   region;
4. an `Overlay(id)` segment lies inside the region of an overlay with that id;
5. a `Zero` segment starts at or after `logical_size`;
6. `covers_all(image_need with every overlay region subtracted, the Image segments)`;
7. for every overlay, `covers_all(its need, the Overlay(its id) segments)`.

### `build`

1. **Validate the input**, else `Input(reason)`:
   `image_size <= logical_size <= disk_size <= MAX_OFFSET`; the three sizes are multiples of
   512; `image_need` is canonical and ends at or before `image_size`; the overlay regions,
   in the order given, are canonical, end at or before `logical_size`, and have offsets and
   lengths that are multiples of 512; overlay ids are distinct; each overlay's `need` is
   canonical and lies inside its region; `tail_wipe` is 0 or `TAIL_WIPE`.
2. **Image segments:** `normalize(image_need, ALIGN, MERGE_GAP, image_size)`, then
   `subtract` each overlay region. Source `Image`.
3. **Overlay segments**, per overlay: `normalize(need, ALIGN, MERGE_GAP, region.end())`, then
   clip every range to the region (`max` of the offsets, `min` of the ends, drop it when
   empty). Source `Overlay(id)`.
4. **Tail:** when `tail_wipe > 0`, let
   `start = (disk_size.saturating_sub(tail_wipe)) / ALIGN * ALIGN`. If
   `start >= logical_size` and `start < disk_size`, add `Seg { [start, disk_size), Zero }`.
5. Sort all segments by offset.
6. `check(inp, &segs)` is `false`: `Err(CheckFailed)`. Otherwise `Ok(Plan)`.

A `RangeError` from step 2 or 3 is returned as `PlanError::Range`.

### `image_need`

- `Layout::Opaque(_)`: `[Range(0, image_size)]`.
- `Layout::Table(t)`: walk the partitions in order with a cursor that starts at 0. Before
  each partition, the gap `[cursor, partition offset)`. For the partition: if `used` has an
  entry with its index, each range of that entry shifted by the partition offset (an entry
  that is not canonical, or a range that leaves the partition, gives `Input`); otherwise
  the whole partition. After the last partition, `[cursor, image_size)`. Empty ranges are
  left out.

For a table that satisfies P02's table invariant the result is canonical and ends at or
before `image_size`: `build` accepts it as `image_need`.

## Proof obligations

**Proved** (Lean): `planCheck_sound`.

**Checked** (Kani):

`check` is built from one step function, which is what Kani checks:

```rust
/// Rules 2 to 5 of `check` for one segment against one overlay. `image_size`,
/// `logical_size` and `disk_size` as in `PlanInput`.
pub enum SegVsOverlay { Bad, Clear, Inside }
pub fn seg_vs_overlay(seg: Seg, overlay_id: u32, region: Range,
                      image_size: u64, logical_size: u64, disk_size: u64) -> SegVsOverlay;
```

- `Bad`: the segment ends after `disk_size`, or its offset or length is not a multiple of
  512; or it is `Image` and ends after `image_size` or is not `disjoint` from `region`; or
  it is `Zero` and starts before `logical_size`.
- `Inside`: it is `Overlay(overlay_id)` and `within(region)`.
- `Clear`: everything else.

A segment passes rules 2 to 5 when no overlay gives `Bad` and, for an `Overlay` segment, at
least one overlay gives `Inside`. With no overlays at all, `check` calls the function once
with an empty region at offset 0 and an id the segment does not have, and requires `Clear`.

| Harness | Input | Asserts | Cover |
|---|---|---|---|
| `check_seg_vs_overlay` | every argument symbolic; `b` symbolic | not `Bad` implies `seg.range.end() <= disk_size`, offset and length multiples of 512; not `Bad` and `Image` imply `seg.range.end() <= image_size`, and `seg.range.contains(b)` implies `!region.contains(b)`; not `Bad` and `Zero` imply `logical_size <= seg.range.off()`; `Inside` implies the source is `Overlay(overlay_id)`, and `seg.range.contains(b)` implies `region.contains(b)` | each of the three results |

`check`, `build` and `image_need` loop over lists and are covered by Lean
(`planCheck_sound`), the property tests below and the oracle (P05).

## Tests

Unit tests in `plan.rs`: the four `planCheck` examples of `Examples.lean`, with the same
values.

`tests/plan_props.rs` (`proptest`, 512 cases):

- For random valid input (up to 3 partitions, an overlay on one of them or none, disk larger
  than the image), `build` returns `Ok`, never `CheckFailed`.
- For that plan, a byte-level simulation agrees: fill a `Vec<u8>` "disk" with `0xA5`, apply
  the segments from a random image and random overlay data, and compare with the expected
  byte for every byte of `image_need` and of each overlay `need`.
- Removing from a built plan any one segment that holds a needed byte makes `check` return
  `false`. (A segment can hold none: alignment may leave an image piece beside an overlay
  region that is only padding, for example `image_need = [(9000, 100)]` with an overlay
  region `(8704, 3584)` gives the image segment `[8192, 8704)`. The `Zero` tail holds none
  either.)
- `image_need` on a random valid table (up to 3 partitions, canonical `used` lists for some)
  is canonical and ends at or before `image_size`; a `used` list that is out of order or
  leaves its partition gives `Input`.

## Done when

- [ ] `scripts/check-proofs.sh planCheck_sound` exits 0.
- [ ] `cargo kani -p sdetch-core` reports the new harness SUCCESSFUL, covers SATISFIED.
- [ ] `cargo test -p sdetch-core` passes.
- [ ] `scripts/verify.sh` exits 0.
