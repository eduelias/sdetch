//! The Lean model, compiled (`proofs/Oracle.lean`), against the Rust functions: the same
//! random inputs go to both and the answers are compared.

mod common;

use common::tools::require_oracle;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
use sdetch_core::confirm::{Gate, decision};
use sdetch_core::ext4::bit_runs;
use sdetch_core::outcome::{Outcome, outcome};
use sdetch_core::plan::{OverlayNeed, PlanInput, Seg, Src, TAIL_WIPE, build, check as plan_check};
use sdetch_core::range::{
    Range, chunks, covers_all, disjoint_from, is_canonical, normalize, subtract,
};
use std::io::{Read, Write};
use std::process::{Command, Stdio};

const CASES: usize = 2000;

fn range(off: u64, len: u64) -> Range {
    Range::new(off, len).unwrap()
}

/// `CASES` values of `strategy`, from a fixed seed.
fn samples<S: Strategy>(strategy: S, seed: u8) -> Vec<S::Value> {
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &[seed; 32]);
    let mut runner = TestRunner::new_with_rng(Config::default(), rng);
    (0..CASES)
        .map(|_| strategy.new_tree(&mut runner).unwrap().current())
        .collect()
}

fn ranges_text(rs: &[Range]) -> String {
    let mut s = rs.len().to_string();
    for r in rs {
        s += &format!(" {} {}", r.off(), r.len());
    }
    s
}

fn bool_text(b: bool) -> String {
    u8::from(b).to_string()
}

/// One oracle process for all lines; compare each answer with the Rust one.
fn compare(row: &str, cases: Vec<(String, String)>) {
    let Some(oracle) = require_oracle() else {
        return;
    };
    let mut child = Command::new(oracle)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let input: String = cases.iter().map(|(line, _)| format!("{line}\n")).collect();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()).unwrap());
    let mut out = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    writer.join().unwrap();
    assert!(child.wait().unwrap().success());
    let answers: Vec<&str> = out.lines().collect();
    assert_eq!(answers.len(), cases.len(), "{row}: one answer per line");
    for ((line, rust), model) in cases.iter().zip(answers) {
        assert_eq!(
            model, rust,
            "{row}: the model and Rust disagree on `{line}`"
        );
    }
}

/// Up to `max` ranges with numbers below 64, empty and overlapping ones included.
fn any_ranges(max: usize) -> impl Strategy<Value = Vec<Range>> {
    prop::collection::vec((0..64u64, 0..64u64), 0..=max)
        .prop_map(|v| v.into_iter().map(|(o, l)| range(o, l)).collect())
}

/// A canonical list below 64, from (gap, length) pairs laid end to end.
fn canonical_ranges() -> impl Strategy<Value = Vec<Range>> {
    prop::collection::vec((0..8u64, 1..12u64), 0..6).prop_map(|pairs| lay_out(&pairs, 64))
}

fn lay_out(pairs: &[(u64, u64)], limit: u64) -> Vec<Range> {
    let mut out = Vec::new();
    let mut at = 0;
    for &(gap, len) in pairs {
        if at + gap + len > limit {
            break;
        }
        out.push(range(at + gap, len));
        at += gap + len;
    }
    out
}

#[test]
fn canonical() {
    let cases = samples(any_ranges(5), 1)
        .into_iter()
        .chain(samples(canonical_ranges(), 2))
        .map(|rs| {
            (
                format!("canonical {}", ranges_text(&rs)),
                bool_text(is_canonical(&rs)),
            )
        })
        .collect();
    compare("canonical", cases);
}

#[test]
fn covers() {
    let cases = samples((canonical_ranges(), canonical_ranges()), 3)
        .into_iter()
        .map(|(need, have)| {
            (
                format!("covers {} {}", ranges_text(&need), ranges_text(&have)),
                bool_text(covers_all(&need, &have)),
            )
        })
        .collect();
    compare("covers", cases);
}

#[test]
fn disjoint() {
    let cases = samples((any_ranges(4), any_ranges(4)), 4)
        .into_iter()
        .map(|(rs, regions)| {
            (
                format!("disjoint {} {}", ranges_text(&rs), ranges_text(&regions)),
                bool_text(disjoint_from(&rs, &regions)),
            )
        })
        .collect();
    compare("disjoint", cases);
}

#[test]
fn normalize_row() {
    let input = (
        prop::sample::select(vec![1u64, 512, 4096]),
        prop::sample::select(vec![0u64, 100, 1 << 20]),
        1..30_000u64,
        prop::collection::vec((0..30_000u64, 0..9_000u64), 0..6),
    )
        .prop_map(|(a, gap, limit, raw)| {
            // Sorted by offset, every range inside the limit.
            let mut rs: Vec<Range> = raw
                .into_iter()
                .map(|(o, l)| {
                    let off = o % limit;
                    range(off, l.min(limit - off))
                })
                .collect();
            rs.sort_by_key(|r| r.off());
            (a, gap, limit, rs)
        });
    let cases = samples(input, 5)
        .into_iter()
        .map(|(a, gap, limit, rs)| {
            let out = normalize(&rs, a, gap, limit).unwrap();
            (
                format!("normalize {a} {gap} {limit} {}", ranges_text(&rs)),
                ranges_text(&out),
            )
        })
        .collect();
    compare("normalize", cases);
}

#[test]
fn subtract_row() {
    let cases = samples((any_ranges(5), 0..64u64, 0..64u64), 6)
        .into_iter()
        .map(|(rs, off, len)| {
            (
                format!("subtract {off} {len} {}", ranges_text(&rs)),
                ranges_text(&subtract(&rs, range(off, len))),
            )
        })
        .collect();
    compare("subtract", cases);
}

#[test]
fn chunks_row() {
    let cases = samples((1..10u64, 0..64u64, 0..64u64), 7)
        .into_iter()
        .map(|(c, off, len)| {
            (
                format!("chunks {c} {off} {len}"),
                ranges_text(&chunks(range(off, len), c)),
            )
        })
        .collect();
    compare("chunks", cases);
}

#[test]
fn bitruns() {
    let cases = samples(prop::collection::vec(any::<bool>(), 0..=40), 8)
        .into_iter()
        .map(|bits| {
            let digits: String = bits.iter().map(|b| format!(" {}", u8::from(*b))).collect();
            (
                format!("bitruns {}{digits}", bits.len()),
                ranges_text(&bit_runs(&bits)),
            )
        })
        .collect();
    compare("bitruns", cases);
}

/// Owned valid input for `build`.
#[derive(Debug)]
struct PlanCase {
    image_size: u64,
    logical_size: u64,
    disk_size: u64,
    image_need: Vec<Range>,
    overlays: Vec<(u32, Range, Vec<Range>)>,
    tail_wipe: u64,
}

type Pairs = Vec<(u64, u64)>;

fn plan_case() -> impl Strategy<Value = PlanCase> {
    (
        2..40u64,
        0..8u64,
        0..40u64,
        prop::collection::vec((0..3000u64, 1..4000u64), 0..5),
        prop::collection::vec((0..6u64, 1..8u64), 0..3),
        prop::collection::vec(prop::collection::vec((0..2000u64, 1..3000u64), 0..4), 3),
        any::<bool>(),
    )
        .prop_map(
            |(image_sectors, grow, extra, need_pairs, region_pairs, overlay_pairs, wipe): (
                u64,
                u64,
                u64,
                Pairs,
                Pairs,
                Vec<Pairs>,
                bool,
            )| {
                let image_size = image_sectors * 512;
                let logical_size = image_size + grow * 512;
                let disk_size = logical_size + extra * 512;
                let image_need = lay_out(&need_pairs, image_size);
                let overlays = lay_out(&region_pairs, logical_size / 512)
                    .iter()
                    .zip(&overlay_pairs)
                    .enumerate()
                    .map(|(i, (sectors, pairs))| {
                        let region = range(sectors.off() * 512, sectors.len() * 512);
                        let need = lay_out(pairs, region.len())
                            .iter()
                            .map(|r| range(region.off() + r.off(), r.len()))
                            .collect();
                        (7 + i as u32, region, need)
                    })
                    .collect();
                PlanCase {
                    image_size,
                    logical_size,
                    disk_size,
                    image_need,
                    overlays,
                    tail_wipe: if wipe { TAIL_WIPE } else { 0 },
                }
            },
        )
}

fn seg_text(s: &Seg) -> String {
    let (kind, id) = match s.src {
        Src::Image => (0, 0),
        Src::Overlay(id) => (1, id),
        Src::Zero => (2, 0),
    };
    format!("{} {} {kind} {id}", s.range.off(), s.range.len())
}

#[test]
fn plan() {
    let mut cases = Vec::new();
    for c in samples(plan_case(), 9) {
        let overlays: Vec<OverlayNeed> = c
            .overlays
            .iter()
            .map(|(id, region, need)| OverlayNeed {
                id: *id,
                region: *region,
                need,
            })
            .collect();
        let inp = PlanInput {
            image_size: c.image_size,
            logical_size: c.logical_size,
            disk_size: c.disk_size,
            image_need: &c.image_need,
            overlays: &overlays,
            tail_wipe: c.tail_wipe,
        };
        let plan = build(&inp).unwrap();
        let segs = plan.segs().to_vec();

        // The plan itself, with one segment removed, and with one shifted by 512.
        let mut variants = vec![segs.clone()];
        for i in 0..segs.len() {
            let mut fewer = segs.clone();
            fewer.remove(i);
            variants.push(fewer);
            let mut shifted = segs.clone();
            if let Some(r) = Range::new(segs[i].range.off() + 512, segs[i].range.len()) {
                shifted[i].range = r;
                variants.push(shifted);
            }
        }

        let mut head = format!("plan {} {} {} ", c.image_size, c.logical_size, c.disk_size);
        head += &ranges_text(&c.image_need);
        head += &format!(" {}", c.overlays.len());
        for (id, region, need) in &c.overlays {
            head += &format!(
                " {id} {} {} {}",
                region.off(),
                region.len(),
                ranges_text(need)
            );
        }
        for v in variants {
            let segs_text: String = v.iter().map(|s| format!(" {}", seg_text(s))).collect();
            cases.push((
                format!("{head} {}{segs_text}", v.len()),
                bool_text(plan_check(&inp, &v)),
            ));
        }
    }
    compare("plan", cases);
}

#[test]
fn decision_row() {
    let mut cases = Vec::new();
    for bits in 0u8..8 {
        let (p, y, n) = (bits & 4 != 0, bits & 2 != 0, bits & 1 != 0);
        let rust = match decision(p, y, n) {
            Gate::Refuse => "0",
            Gate::Ask => "1",
            Gate::Write => "2",
        };
        cases.push((
            format!("decision {} {} {}", u8::from(p), u8::from(y), u8::from(n)),
            rust.to_string(),
        ));
    }
    compare("decision", cases);
}

#[test]
fn outcome_row() {
    let mut cases = Vec::new();
    for bits in 0u8..8 {
        let (s, w, r) = (bits & 4 != 0, bits & 2 != 0, bits & 1 != 0);
        let rust = match outcome(s, w, r) {
            Outcome::Failed => "0",
            Outcome::Written => "1",
            Outcome::Verified => "2",
        };
        cases.push((
            format!("outcome {} {} {}", u8::from(s), u8::from(w), u8::from(r)),
            rust.to_string(),
        ));
    }
    compare("outcome", cases);
}
