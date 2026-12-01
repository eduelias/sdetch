# P01: Ranges

- **Needs:** P00
- **Evidence:** proved, checked
- **PORT:** `src/plan.rs`, functions `normalize` and `subtract` only

## Outcome

The byte-range arithmetic everything else is built on, in `sdetch-core`. Each list function
is a short loop over a **step function** that has no loop and no allocation. Kani checks
every step function for all inputs; Lean proves what follows for lists of any length.

## Files

| File | Action |
|---|---|
| `crates/sdetch-core/src/range.rs` | create |
| `crates/sdetch-core/src/lib.rs` | modify: `pub mod range;` |
| `crates/sdetch-core/tests/range_props.rs` | create |
| `proofs/Sdetch/Proofs.lean` | modify: prove the ten statements below |
| `docs/specs/README.md` | modify: status of P01 |

## Contract

The model of every function is in `proofs/Sdetch/Model.lean`. The Rust function returns
what the model returns whenever the Rust preconditions hold.

```rust
pub const MAX_OFFSET: u64 = 1 << 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range { off: u64, len: u64 }          // private fields

impl Range {
    pub const fn new(off: u64, len: u64) -> Option<Range>;
    pub const fn off(&self) -> u64;
    pub const fn len(&self) -> u64;
    pub const fn end(&self) -> u64;              // off + len; cannot overflow
    pub const fn is_empty(&self) -> bool;
    pub const fn contains(&self, b: u64) -> bool;
    pub const fn disjoint(&self, other: Range) -> bool;
    pub const fn within(&self, outer: Range) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
pub enum RangeError { Unsorted, OutOfBounds, BadAlign, Overflow }

// Step functions: no loop, no allocation.
pub fn ordered(a: Range, b: Range) -> bool;
pub fn cut_one(cut: Range, r: Range) -> [Option<Range>; 2];
pub fn widen(r: Range, align: u64, limit: u64) -> Option<Range>;
pub enum Merged { Joined(Range), Split(Range, Range) }
pub fn merge_step(acc: Range, r: Range, gap: u64) -> Merged;
pub enum Cover { Done, Skip, Advance(u64), Fail }
pub fn cover_step(s: u64, e: u64, h: Range) -> Cover;
pub fn chunk_step(r: Range, chunk: u64) -> Option<(Range, Range)>;

// List functions: loops over the step functions.
pub fn is_canonical(rs: &[Range]) -> bool;
pub fn is_sorted_by_off(rs: &[Range]) -> bool;
pub fn covers_all(need: &[Range], have: &[Range]) -> bool;
pub fn disjoint_from(rs: &[Range], regions: &[Range]) -> bool;
pub fn normalize(rs: &[Range], align: u64, gap: u64, limit: u64)
    -> Result<Vec<Range>, RangeError>;
pub fn subtract(rs: &[Range], cut: Range) -> Vec<Range>;
pub fn chunks(r: Range, chunk: u64) -> Vec<Range>;
```

### Step functions

| Function | Behaviour | Model |
|---|---|---|
| `Range::new` | `None` when `off + len` overflows or exceeds `MAX_OFFSET`. `Some` otherwise, empty ranges included. | `Range` |
| `disjoint(other)` | `self.end <= other.off \|\| other.end <= self.off` | the test inside `disjointFrom` |
| `within(outer)` | `outer.off <= self.off && self.end <= outer.end` | the region test inside `segOk` |
| `ordered(a, b)` | `a.len() > 0 && a.end() <= b.off()` | one step of `isCanonical` |
| `cut_one(cut, r)` | `[before, after]`. `before` is `Some([r.off, min(r.end, cut.off)))` when `r.off < cut.off`. `after` is `Some([max(r.off, cut.end), r.end))` when `cut.end < r.end`. | `cutOne` |
| `widen(r, align, limit)` | `[r.off / align * align, min((r.end + align - 1) / align * align, limit))`. `None` when `align == 0` or a checked operation fails. | `widen` |
| `merge_step(acc, r, gap)` | `r.off <= acc.end + gap`: `Joined([acc.off, max(acc.end, r.end)))`. Otherwise `Split(acc, r)`. | one step of `mergeInto` |
| `cover_step(s, e, h)` | `e <= s`: `Done`. Else `h.end <= s`: `Skip`. Else `h.off <= s`: `Advance(h.end)`. Else `Fail`. | one step of `coverOne` |
| `chunk_step(r, chunk)` | `None` when `chunk == 0` or `r` is empty. Otherwise `Some((first, rest))`: `first = [r.off, r.off + min(chunk, r.len))`, `rest` the remainder. | one step of `chunksFuel` |

### List functions

| Function | Behaviour |
|---|---|
| `is_canonical` | Every range is non-empty and `ordered(rs[i], rs[i + 1])` for every adjacent pair. Model `isCanonical`. |
| `is_sorted_by_off` | Model `SortedByOff`, as a `bool`. |
| `covers_all` | For each `need` range, in order: walk `have` with `cover_step` from a start index; `Done` accepts the range and `Fail` returns `false`. At the end of `have` the range is accepted when nothing is left to cover (`e <= s`, as model `coverOne` on an empty list) and `false` is returned otherwise. The start index moves forward past every `Skip` and is kept for the next `need` range; an `Advance` does not move it. A `true` is therefore always backed by a chain of `have` ranges, for any input. For canonical inputs the result equals model `coversAll`; for unsorted `need` it may be `false` where the model says `true`. |
| `disjoint_from` | Every range of `rs` is `disjoint` from every range of `regions`. Model `disjointFrom`. |
| `normalize` | Errors, checked in this order: `align == 0`, or `gap` or `limit` above `MAX_OFFSET`, gives `BadAlign`; not sorted by offset gives `Unsorted`; a range ending after `limit` gives `OutOfBounds`. Otherwise: drop empty ranges, `widen` each (`None` gives `Overflow`), fold with `merge_step`. Model `normalize`. |
| `subtract` | The `Some` pieces of `cut_one(cut, r)` for each `r`, in order. Model `subtract`. This differs from the port source for empty input ranges (the port passes a range through untouched when it does not overlap the cut; the model applies the two conditions of `cutOne` to it like to any other range, so an empty range on the cut's edge gives nothing, and one strictly before or after the cut gives an empty piece). Follow the model. |
| `chunks` | Repeated `chunk_step`. Model `chunksOf chunk r.off r.len`. |

Under Kani, `Range` implements `kani::Arbitrary` by hand:
`let off = kani::any(); let len = kani::any(); kani::assume(Range::new(off, len).is_some());`.

## Proof obligations

**Proved** (Lean): `coversAll_sound`, `disjointFrom_sound`, `normalize_covers`,
`normalize_canonical`, `normalize_within`, `subtract_exact`, `subtract_canonical`,
`chunks_exact`, `chunks_canonical`, `chunks_bounded`.

**Checked** (Kani), every input symbolic. `b` is a symbolic `u64`; `has(p, b)` is "`p` is
`Some` and contains `b`".

| Harness | Assumes | Asserts | Cover |
|---|---|---|---|
| `check_new` | nothing | `new(off, len).is_some() == (off as u128 + len as u128 <= MAX_OFFSET as u128)`; for `Some(r)`, `r.end() == off + len` | a `Some` with `len > 0` |
| `check_disjoint_within` | nothing | `a.disjoint(g)` and `a.contains(b)` imply `!g.contains(b)`; `a.within(g)` and `a.contains(b)` imply `g.contains(b)` | `a.within(g)` with `a` non-empty |
| `check_ordered` | nothing | `ordered(a, c)`, `a.contains(b)` and `c.contains(b2)` imply `b < b2` | `ordered` true with touching ranges |
| `check_cut_one` | nothing | `has(before, b) \|\| has(after, b)` equals `r.contains(b) && !cut.contains(b)`; with `r` non-empty every `Some` piece is non-empty; both `Some` implies `before.end() <= after.off()` | both pieces `Some` |
| `check_widen` | `align` is 512 or 4096; `limit <= MAX_OFFSET`; `r` non-empty; `r.end() <= limit` | the result is `Some(w)`; `r.contains(b)` implies `w.contains(b)`; `w.end() <= limit`; `w.off() % align == 0`; `w` non-empty; `w.off() <= r.off()` | `w` strictly larger than `r` |
| `check_merge_step` | `gap <= MAX_OFFSET`; `acc.off() <= r.off()`; both non-empty | `Joined(j)`: `j.off() == acc.off()`, `j.end() == max(acc.end(), r.end())`, `r.off() <= acc.end() + gap`. `Split(x, y)`: `x == acc`, `y == r`, `acc.end() + gap < r.off()` | each variant |
| `check_cover_step` | nothing | `Done`: `e <= s`. `Skip`: `s < e` and `h.end() <= s`. `Advance(n)`: `s < e`, `n == h.end()`, `h.contains(s)`. `Fail`: `s < e` and `s < h.off()` | each variant |
| `check_chunk_step` | nothing | `None` exactly when `chunk == 0` or `r` is empty; `Some((f, rest))`: `f.off() == r.off()`, `0 < f.len() <= chunk`, `rest.off() == f.end()`, `f.len() + rest.len() == r.len()` | a `Some` with a non-empty rest |

## Tests

Unit tests in `range.rs`:

- The `#guard` examples of `proofs/Sdetch/Examples.lean` for `normalize`, `subtract`,
  `isCanonical`, `coversAll`, `disjointFrom` and `chunksOf`, one assertion each, same values.
- `normalize` returns `Unsorted`, `OutOfBounds` and `BadAlign` for one input each.
- `subtract(&[Range(10, 0)], Range(10, 20))` is empty.

Property tests (`proptest`, 512 cases each) in `crates/sdetch-core/tests/range_props.rs`,
with a brute-force reference that marks bytes in a `Vec<bool>` of 256 entries:

- For random sorted input below 256, `normalize` output is canonical, covers the input, and
  stays below `limit`.
- `subtract` equals the reference, and keeps a canonical list canonical.
- `covers_all(a, b)` equals the reference for canonical `a`, `b`; for arbitrary `a`, `b` a
  `true` result agrees with the reference.
- `chunks` covers exactly its range with pieces of at most `chunk`.

## Done when

- [ ] `scripts/check-proofs.sh` followed by the ten statement names exits 0.
- [ ] `cargo kani -p sdetch-core` reports the eight harnesses SUCCESSFUL, covers SATISFIED.
- [ ] `cargo test -p sdetch-core` passes.
- [ ] `scripts/verify.sh` exits 0.
