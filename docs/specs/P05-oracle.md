# P05: Lean oracle

- **Needs:** P03, P04
- **Evidence:** tested

## Outcome

The Lean proofs are about the model. This phase ties the model to the Rust code: the model
is compiled to a program, and a test feeds the same random inputs to that program and to the
Rust functions and compares the answers.

## Files

| File | Action |
|---|---|
| `proofs/Oracle.lean` | create |
| `proofs/lakefile.toml` | modify: add the executable |
| `crates/sdetch-core/tests/oracle.rs` | create |
| `crates/sdetch-core/tests/common/tools.rs` | modify: find the oracle |
| `scripts/verify.sh` | modify: `(cd proofs && lake build oracle)` before the test step |
| `docs/specs/README.md` | modify: status of P05 |

## Contract

### `proofs/lakefile.toml`

Add:

```toml
[[lean_exe]]
name = "oracle"
root = "Oracle"
```

### `proofs/Oracle.lean`

`import Sdetch.Model`. A `main` that reads standard input line by line and writes one answer
line per input line. It contains parsing and printing only; every answer comes from a
`Sdetch.Model` function called directly.

A line is space-separated decimal numbers after a command word. `RANGES` is a count `n`
followed by `n` pairs `off len`.

| Line | Answer | Model function |
|---|---|---|
| `canonical RANGES` | `0` or `1` | `isCanonical` |
| `covers RANGES RANGES` (need, have) | `0` or `1` | `coversAll` |
| `disjoint RANGES RANGES` (rs, regions) | `0` or `1` | `disjointFrom` |
| `normalize a gap limit RANGES` | `RANGES` | `normalize` |
| `subtract coff clen RANGES` | `RANGES` | `subtract` |
| `chunks c off len` | `RANGES` | `chunksOf` |
| `bitruns n b1 .. bn` (each 0 or 1) | `RANGES` | `bitRuns` |
| `plan imageSize logicalSize diskSize RANGES k OVERLAY*k m SEG*m` | `0` or `1` | `planCheck` |

`OVERLAY` is `id roff rlen RANGES`. `SEG` is `off len kind id` with kind 0 = image,
1 = overlay, 2 = zero (`id` is 0 unless kind is 1). A line that does not parse answers
`error`.

### `tests/oracle.rs`

The oracle is `proofs/.lake/build/bin/oracle`, relative to the repository root
(`CARGO_MANIFEST_DIR/../..`), or `$SDETCH_ORACLE`. Missing: skip rule of the ground rules.

One test per table row. Each generates 2000 inputs with `proptest`'s generators driven from
a fixed seed, writes all lines to one oracle process, reads all answers, and compares each
with the Rust function:

| Row | Rust function | Input restrictions |
|---|---|---|
| `canonical` | `is_canonical` | up to 5 ranges, numbers below 64 |
| `covers` | `covers_all` | both lists canonical |
| `disjoint` | `disjoint_from` | up to 4 ranges each |
| `normalize` | `normalize(..).unwrap()` | sorted, inside `limit`; `a` in {1, 512, 4096}; `gap` in {0, 100, 1 << 20} |
| `subtract` | `subtract` | up to 5 ranges |
| `chunks` | `chunks` | `c` from 1 to 9, `len` below 64 |
| `bitruns` | `bit_runs` | up to 40 bits |
| `plan` | `plan::check` | segments from `plan::build` on random valid input, and the same with one segment removed or shifted by 512 |

## Done when

- [ ] `(cd proofs && lake build oracle)` succeeds.
- [ ] `scripts/check-proofs.sh` still exits 0 (the frozen files are untouched).
- [ ] `SDETCH_REQUIRE_TOOLS=1 cargo test -p sdetch-core --test oracle` passes.
- [ ] Changing the condition for the piece before the cut in the Rust `subtract` from
      `r.off() < cut.off()` to `<=` makes the `subtract` test fail (then restore it).
- [ ] `scripts/verify.sh` exits 0.
