//! Byte-range arithmetic. Each list function is a short loop over a step function that has
//! no loop and no allocation. The model of every function is in `proofs/Sdetch/Model.lean`.

/// No offset or range end lies above this, so sums of two of them fit a `u64`.
pub const MAX_OFFSET: u64 = 1 << 60;

/// A half-open byte interval `[off, off + len)` that ends at or below [`MAX_OFFSET`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    off: u64,
    len: u64,
}

impl Range {
    /// `None` when `off + len` overflows or exceeds [`MAX_OFFSET`].
    pub const fn new(off: u64, len: u64) -> Option<Range> {
        match off.checked_add(len) {
            Some(end) if end <= MAX_OFFSET => Some(Range { off, len }),
            _ => None,
        }
    }

    pub const fn off(&self) -> u64 {
        self.off
    }

    pub const fn len(&self) -> u64 {
        self.len
    }

    /// One past the last byte.
    pub const fn end(&self) -> u64 {
        // `new` keeps off + len at or below MAX_OFFSET, so this never wraps.
        self.off.wrapping_add(self.len)
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub const fn contains(&self, b: u64) -> bool {
        self.off <= b && b < self.end()
    }

    pub const fn disjoint(&self, other: Range) -> bool {
        self.end() <= other.off || other.end() <= self.off
    }

    pub const fn within(&self, outer: Range) -> bool {
        outer.off <= self.off && self.end() <= outer.end()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RangeError {
    Unsorted,
    OutOfBounds,
    BadAlign,
    Overflow,
}

/// `[start, end)`. Every caller passes `start <= end`, with `end` the end of a `Range`.
const fn span(start: u64, end: u64) -> Range {
    Range {
        off: start,
        len: end.saturating_sub(start),
    }
}

// Step functions: no loop, no allocation.

/// `a` is non-empty and ends at or before the start of `b`.
pub fn ordered(a: Range, b: Range) -> bool {
    a.len > 0 && a.end() <= b.off
}

/// The parts of `r` outside `cut`: `[before, after]`.
pub fn cut_one(cut: Range, r: Range) -> [Option<Range>; 2] {
    let before = (r.off < cut.off).then(|| span(r.off, r.end().min(cut.off)));
    let after = (cut.end() < r.end()).then(|| span(r.off.max(cut.end()), r.end()));
    [before, after]
}

/// Grow `r` outwards to multiples of `align`, but not past `limit`.
pub fn widen(r: Range, align: u64, limit: u64) -> Option<Range> {
    let start = r.off.checked_div(align)?.checked_mul(align)?;
    let up = r
        .end()
        .checked_add(align.checked_sub(1)?)?
        .checked_div(align)?
        .checked_mul(align)?;
    Range::new(start, up.min(limit).checked_sub(start)?)
}

pub enum Merged {
    Joined(Range),
    Split(Range, Range),
}

/// Join `r` to `acc` when it starts at most `gap` after the end of `acc`.
pub fn merge_step(acc: Range, r: Range, gap: u64) -> Merged {
    // Saturating is exact here: an offset is at most MAX_OFFSET, below u64::MAX.
    if r.off <= acc.end().saturating_add(gap) {
        Merged::Joined(span(acc.off, acc.end().max(r.end())))
    } else {
        Merged::Split(acc, r)
    }
}

pub enum Cover {
    Done,
    Skip,
    Advance(u64),
    Fail,
}

/// One step of covering `[s, e)` with `h`.
pub fn cover_step(s: u64, e: u64, h: Range) -> Cover {
    if e <= s {
        Cover::Done
    } else if h.end() <= s {
        Cover::Skip
    } else if h.off <= s {
        Cover::Advance(h.end())
    } else {
        Cover::Fail
    }
}

/// Split off the first piece of at most `chunk` bytes: `(first, rest)`.
pub fn chunk_step(r: Range, chunk: u64) -> Option<(Range, Range)> {
    if chunk == 0 || r.is_empty() {
        return None;
    }
    let first = Range {
        off: r.off,
        len: chunk.min(r.len),
    };
    Some((first, span(first.end(), r.end())))
}

// List functions: loops over the step functions.

pub fn is_canonical(rs: &[Range]) -> bool {
    rs.iter().all(|r| !r.is_empty())
        && rs
            .windows(2)
            .all(|w| matches!(w, [a, b] if ordered(*a, *b)))
}

pub fn is_sorted_by_off(rs: &[Range]) -> bool {
    rs.is_sorted_by_key(|r| r.off)
}

/// Every byte of `need` lies in `have`. A `true` is backed by a chain of `have` ranges for
/// any input; for unsorted `need` the answer may be `false` where the model says `true`.
pub fn covers_all(need: &[Range], have: &[Range]) -> bool {
    let mut start: usize = 0;
    for n in need {
        let (mut s, e) = (n.off, n.end());
        let mut i = start;
        loop {
            let Some(h) = have.get(i) else {
                // Past the end of `have`: covered only when nothing is left to cover.
                if e <= s {
                    break;
                }
                return false;
            };
            i = i.saturating_add(1);
            match cover_step(s, e, *h) {
                Cover::Done => break,
                Cover::Skip => start = i,
                Cover::Advance(next) => s = next,
                Cover::Fail => return false,
            }
        }
    }
    true
}

pub fn disjoint_from(rs: &[Range], regions: &[Range]) -> bool {
    rs.iter().all(|r| regions.iter().all(|g| r.disjoint(*g)))
}

/// Drop empty ranges, widen each to `align` (not past `limit`), and join ranges that overlap
/// or lie at most `gap` apart. The input must be sorted by offset and end at or below `limit`.
pub fn normalize(rs: &[Range], align: u64, gap: u64, limit: u64) -> Result<Vec<Range>, RangeError> {
    if align == 0 || gap > MAX_OFFSET || limit > MAX_OFFSET {
        return Err(RangeError::BadAlign);
    }
    if !is_sorted_by_off(rs) {
        return Err(RangeError::Unsorted);
    }
    if rs.iter().any(|r| r.end() > limit) {
        return Err(RangeError::OutOfBounds);
    }
    let mut out: Vec<Range> = Vec::new();
    for r in rs.iter().filter(|r| !r.is_empty()) {
        let w = widen(*r, align, limit).ok_or(RangeError::Overflow)?;
        match out.pop() {
            None => out.push(w),
            Some(acc) => match merge_step(acc, w, gap) {
                Merged::Joined(j) => out.push(j),
                Merged::Split(a, b) => out.extend([a, b]),
            },
        }
    }
    Ok(out)
}

/// The parts of `rs` outside `cut`, in order.
pub fn subtract(rs: &[Range], cut: Range) -> Vec<Range> {
    rs.iter().flat_map(|r| cut_one(cut, *r)).flatten().collect()
}

/// Split `r` into consecutive pieces of at most `chunk` bytes.
pub fn chunks(r: Range, chunk: u64) -> Vec<Range> {
    let mut out = Vec::new();
    let mut rest = r;
    while let Some((first, tail)) = chunk_step(rest, chunk) {
        out.push(first);
        rest = tail;
    }
    out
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

    fn rs(pairs: &[(u64, u64)]) -> Vec<Range> {
        pairs
            .iter()
            .map(|&(off, len)| Range::new(off, len).unwrap())
            .collect()
    }

    fn r(off: u64, len: u64) -> Range {
        Range::new(off, len).unwrap()
    }

    // The examples of proofs/Sdetch/Examples.lean, same values.

    #[test]
    fn normalize_examples() {
        assert_eq!(
            normalize(
                &rs(&[(100, 10), (5000, 100), (5 << 20, 4096)]),
                4096,
                1 << 20,
                10 << 20
            ),
            Ok(rs(&[(0, 8192), (5 << 20, 4096)]))
        );
        assert_eq!(
            normalize(&rs(&[(4100, 10)]), 4096, 0, 5000),
            Ok(rs(&[(4096, 904)]))
        );
        assert_eq!(normalize(&rs(&[(10, 0)]), 4096, 0, 8192), Ok(vec![]));
    }

    #[test]
    fn subtract_examples() {
        assert_eq!(
            subtract(&rs(&[(0, 100)]), r(10, 20)),
            rs(&[(0, 10), (30, 70)])
        );
        assert_eq!(subtract(&rs(&[(0, 100)]), r(0, 100)), vec![]);
        assert_eq!(
            subtract(&rs(&[(0, 10), (20, 10)]), r(5, 20)),
            rs(&[(0, 5), (25, 5)])
        );
    }

    #[test]
    fn is_canonical_examples() {
        assert!(is_canonical(&rs(&[(0, 10), (10, 5)])));
        assert!(!is_canonical(&rs(&[(0, 10), (9, 5)])));
        assert!(!is_canonical(&rs(&[(0, 0)])));
    }

    #[test]
    fn covers_all_examples() {
        assert!(covers_all(&rs(&[(5, 10)]), &rs(&[(0, 8), (8, 20)])));
        assert!(!covers_all(&rs(&[(5, 10)]), &rs(&[(0, 8), (9, 20)])));
        assert!(covers_all(&[], &[]));
    }

    #[test]
    fn disjoint_from_examples() {
        assert!(disjoint_from(&rs(&[(0, 10)]), &rs(&[(10, 5)])));
        assert!(!disjoint_from(&rs(&[(0, 11)]), &rs(&[(10, 5)])));
    }

    #[test]
    fn chunks_examples() {
        assert_eq!(chunks(r(10, 10), 4), rs(&[(10, 4), (14, 4), (18, 2)]));
        assert_eq!(chunks(r(10, 0), 4), vec![]);
    }

    #[test]
    fn normalize_errors() {
        assert_eq!(
            normalize(&rs(&[(10, 5), (0, 5)]), 512, 0, 4096),
            Err(RangeError::Unsorted)
        );
        assert_eq!(
            normalize(&rs(&[(0, 5000)]), 512, 0, 4096),
            Err(RangeError::OutOfBounds)
        );
        assert_eq!(
            normalize(&rs(&[(0, 5)]), 0, 0, 4096),
            Err(RangeError::BadAlign)
        );
    }

    #[test]
    fn subtract_empty_range_at_cut_start() {
        assert_eq!(subtract(&rs(&[(10, 0)]), r(10, 20)), vec![]);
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

    impl kani::Arbitrary for Range {
        fn any() -> Self {
            let off = kani::any();
            let len = kani::any();
            kani::assume(Range::new(off, len).is_some());
            Range { off, len }
        }
    }

    #[kani::proof]
    fn check_new() {
        let off: u64 = kani::any();
        let len: u64 = kani::any();
        let r = Range::new(off, len);
        assert_eq!(r.is_some(), off as u128 + len as u128 <= MAX_OFFSET as u128);
        if let Some(r) = r {
            assert_eq!(r.end(), off + len);
        }
        kani::cover!(r.is_some() && len > 0);
    }

    #[kani::proof]
    fn check_disjoint_within() {
        let a: Range = kani::any();
        let g: Range = kani::any();
        let b: u64 = kani::any();
        if a.disjoint(g) && a.contains(b) {
            assert!(!g.contains(b));
        }
        if a.within(g) && a.contains(b) {
            assert!(g.contains(b));
        }
        kani::cover!(a.within(g) && !a.is_empty());
    }

    #[kani::proof]
    fn check_ordered() {
        let a: Range = kani::any();
        let c: Range = kani::any();
        let b: u64 = kani::any();
        let b2: u64 = kani::any();
        if ordered(a, c) && a.contains(b) && c.contains(b2) {
            assert!(b < b2);
        }
        kani::cover!(ordered(a, c) && a.end() == c.off());
    }

    #[kani::proof]
    fn check_cut_one() {
        let cut: Range = kani::any();
        let r: Range = kani::any();
        let b: u64 = kani::any();
        let [before, after] = cut_one(cut, r);
        let has = |p: Option<Range>| p.is_some_and(|p| p.contains(b));
        assert_eq!(has(before) || has(after), r.contains(b) && !cut.contains(b));
        if !r.is_empty() {
            assert!(before.is_none_or(|p| !p.is_empty()));
            assert!(after.is_none_or(|p| !p.is_empty()));
        }
        if let (Some(x), Some(y)) = (before, after) {
            assert!(x.end() <= y.off());
        }
        kani::cover!(before.is_some() && after.is_some());
    }

    #[kani::proof]
    fn check_widen() {
        let r: Range = kani::any();
        let align: u64 = kani::any();
        let limit: u64 = kani::any();
        let b: u64 = kani::any();
        kani::assume(align == 512 || align == 4096);
        kani::assume(limit <= MAX_OFFSET);
        kani::assume(!r.is_empty());
        kani::assume(r.end() <= limit);
        let w = widen(r, align, limit);
        assert!(w.is_some());
        let w = w.unwrap();
        if r.contains(b) {
            assert!(w.contains(b));
        }
        assert!(w.end() <= limit);
        assert_eq!(w.off() % align, 0);
        assert!(!w.is_empty());
        assert!(w.off() <= r.off());
        kani::cover!(w.len() > r.len());
    }

    #[kani::proof]
    fn check_merge_step() {
        let acc: Range = kani::any();
        let r: Range = kani::any();
        let gap: u64 = kani::any();
        kani::assume(gap <= MAX_OFFSET);
        kani::assume(acc.off() <= r.off());
        kani::assume(!acc.is_empty() && !r.is_empty());
        let m = merge_step(acc, r, gap);
        match &m {
            Merged::Joined(j) => {
                assert_eq!(j.off(), acc.off());
                assert_eq!(j.end(), acc.end().max(r.end()));
                assert!(r.off() <= acc.end() + gap);
            }
            Merged::Split(x, y) => {
                assert_eq!(*x, acc);
                assert_eq!(*y, r);
                assert!(acc.end() + gap < r.off());
            }
        }
        kani::cover!(matches!(m, Merged::Joined(_)));
        kani::cover!(matches!(m, Merged::Split(..)));
    }

    #[kani::proof]
    fn check_cover_step() {
        let s: u64 = kani::any();
        let e: u64 = kani::any();
        let h: Range = kani::any();
        let c = cover_step(s, e, h);
        match c {
            Cover::Done => {
                assert!(e <= s);
            }
            Cover::Skip => {
                assert!(s < e && h.end() <= s);
            }
            Cover::Advance(n) => {
                assert!(s < e && n == h.end() && h.contains(s));
            }
            Cover::Fail => {
                assert!(s < e && s < h.off());
            }
        }
        kani::cover!(matches!(c, Cover::Done));
        kani::cover!(matches!(c, Cover::Skip));
        kani::cover!(matches!(c, Cover::Advance(_)));
        kani::cover!(matches!(c, Cover::Fail));
    }

    #[kani::proof]
    fn check_chunk_step() {
        let r: Range = kani::any();
        let chunk: u64 = kani::any();
        let step = chunk_step(r, chunk);
        assert_eq!(step.is_none(), chunk == 0 || r.is_empty());
        if let Some((f, rest)) = step {
            assert_eq!(f.off(), r.off());
            assert!(0 < f.len() && f.len() <= chunk);
            assert_eq!(rest.off(), f.end());
            assert_eq!(f.len() + rest.len(), r.len());
        }
        kani::cover!(step.is_some_and(|(_, rest)| !rest.is_empty()));
    }
}
