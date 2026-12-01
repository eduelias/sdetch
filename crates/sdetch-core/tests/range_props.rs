//! Property tests for `range`, against a brute-force reference that marks bytes in a
//! `Vec<bool>` of 256 entries.

use proptest::prelude::*;
use sdetch_core::range::{
    Range, chunks, covers_all, is_canonical, is_sorted_by_off, normalize, subtract,
};

const N: u64 = 256;

fn marks(rs: &[Range]) -> Vec<bool> {
    (0..N).map(|b| rs.iter().any(|r| r.contains(b))).collect()
}

/// Every marked byte of `a` is marked in `b`.
fn implies(a: &[bool], b: &[bool]) -> bool {
    a.iter().zip(b).all(|(x, y)| !x || *y)
}

/// Any range below 256, empty ones included.
fn any_range() -> impl Strategy<Value = Range> {
    (0..=N)
        .prop_flat_map(|off| (Just(off), 0..=N - off))
        .prop_map(|(off, len)| Range::new(off, len).unwrap())
}

fn any_list() -> impl Strategy<Value = Vec<Range>> {
    prop::collection::vec(any_range(), 0..8)
}

/// A canonical list below 256: (gap, length) pairs laid end to end. Gap 0 makes ranges touch.
fn canonical_list() -> impl Strategy<Value = Vec<Range>> {
    prop::collection::vec((0..24u64, 1..24u64), 0..12).prop_map(|pairs| {
        let mut out = Vec::new();
        let mut at = 0;
        for (gap, len) in pairs {
            if at + gap + len > N {
                break;
            }
            out.push(Range::new(at + gap, len).unwrap());
            at += gap + len;
        }
        out
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn normalize_is_canonical_covers_input_and_stays_below_limit(
        mut input in any_list(),
        align in 1..40u64,
        gap in 0..40u64,
        slack in 0..40u64,
    ) {
        input.sort_by_key(|r| r.off());
        prop_assert!(is_sorted_by_off(&input));
        let limit = (input.iter().map(|r| r.end()).max().unwrap_or(0) + slack).min(N);
        let out = normalize(&input, align, gap, limit).unwrap();
        prop_assert!(is_canonical(&out));
        prop_assert!(implies(&marks(&input), &marks(&out)));
        prop_assert!(out.iter().all(|r| r.end() <= limit));
    }

    #[test]
    fn subtract_equals_reference(input in any_list(), cut in any_range()) {
        let want: Vec<bool> = marks(&input)
            .iter()
            .zip(marks(&[cut]))
            .map(|(x, c)| *x && !c)
            .collect();
        prop_assert_eq!(marks(&subtract(&input, cut)), want);
    }

    #[test]
    fn subtract_keeps_canonical(input in canonical_list(), cut in any_range()) {
        prop_assert!(is_canonical(&input));
        prop_assert!(is_canonical(&subtract(&input, cut)));
    }

    #[test]
    fn covers_all_equals_reference_for_canonical(a in canonical_list(), b in canonical_list()) {
        prop_assert_eq!(covers_all(&a, &b), implies(&marks(&a), &marks(&b)));
    }

    #[test]
    fn covers_all_true_agrees_with_reference(a in any_list(), b in any_list()) {
        if covers_all(&a, &b) {
            prop_assert!(implies(&marks(&a), &marks(&b)));
        }
    }

    #[test]
    fn chunks_cover_exactly_with_bounded_pieces(r in any_range(), chunk in 1..300u64) {
        let pieces = chunks(r, chunk);
        prop_assert_eq!(marks(&pieces), marks(&[r]));
        prop_assert!(is_canonical(&pieces));
        prop_assert!(pieces.iter().all(|p| p.len() <= chunk));
    }
}
