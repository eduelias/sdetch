# Ground rules

Read this file, then the spec of the one phase you were given. Read
[the design](../designs/sdetch.md) only when a spec does not tell you why.

## Workspace

```text
Cargo.toml                 workspace
crates/sdetch-core/        the kernel: pure functions, no dependencies, no I/O
crates/sdetch/             the engine: files, disks, filesystems, customization
crates/sdetch-cli/         the `sdetch` binary
crates/sdetch-grant/       the root helper (macOS)
proofs/                    Lean 4 project: model, statements, proofs
scripts/                   verify.sh, check-proofs.sh
docs/specs/                one spec per phase
```

## The four levels of evidence

Every claim in a spec carries one of these words. Deliver exactly that level.

| Word | Means | Tool |
|---|---|---|
| **proved** | True for all inputs, about the Lean model | `scripts/check-proofs.sh NAME` |
| **checked** | True for all inputs, about one Rust step function | `cargo kani` |
| **tested** | True for the cases a test runs | `cargo test` |
| **human** | Seen on real hardware by the owner | an entry in `docs/hardware-log.md` |

The kernel also has a fifth, cheaper guarantee: it **cannot panic**. `sdetch-core` denies the
Clippy lints `unwrap_used`, `expect_used`, `panic`, `indexing_slicing` and
`arithmetic_side_effects`, so every index is a `get` and every sum is a `checked_add`.

## Rules for every phase

1. **Write only the files your spec lists under "Files".** Something else needs changing:
   stop and report it.
2. **A spec leaves you no design decision.** If it does, or it contradicts the code or
   another spec, stop and report. Do not pick.
3. **No `unsafe`.** Every crate has `#![forbid(unsafe_code)]`.
4. **No block devices.** Tests and agents write regular files only (`--target-file`). A step
   marked **human** is for the owner; leave its checklist unticked.
5. **Dependencies:** only the crates your spec names, added with `cargo add <name>` (latest
   release; `Cargo.lock` pins it). A named crate lacks what the spec expects: stop and
   report.
6. **Port, do not rewrite.** A spec that says `PORT: <path>` was written for a phase that
   started from a file of an earlier private tool by the same author, changing only what
   the spec lists. That tool is not public. Those phases are done: when you change such a
   module now, the code in this repository is the reference, and its spec describes the
   intent.
7. **The engine never prints.** `sdetch` (the library) reports through return values and
   `Event`s. Only `sdetch-cli` writes to the terminal.
8. **Commit per phase**, message `Pnn: <what>`. Do not push.

## Frozen files

`proofs/Sdetch/Model.lean`, `Statements.lean`, `Examples.lean`, `Audit.lean` and
`proofs/lean-toolchain` are the specification. `proofs/FROZEN.sha256` holds their hashes and
`scripts/check-proofs.sh` refuses to run when one differs.

You believe a statement is false, or the model does not match the Rust contract in your
spec: find a counterexample with `#eval`, stop, and report it with the counterexample. The
owner changes frozen files, not you.

## Lean rules

- Lean core only: no Mathlib, no other package.
- Proofs go in `proofs/Sdetch/Proofs.lean`. Keep each theorem's name and type. Helper lemmas
  go above the theorem that uses them. When the file passes 600 lines, move helpers to
  `proofs/Sdetch/Lemmas/<Topic>.lean` and import them.
- No `sorry`, no `axiom`, no `native_decide`, no `unsafe`, no `implemented_by`.
- `isCanonical_iff` is already proved; use it as the style example.
- Done means `scripts/check-proofs.sh NAME...` exits 0 for the names in your spec.

## Kani rules

- Kani checks **step functions**: no loop over a list, no allocation, every input symbolic.
  Lean proves what follows for lists of any length, and the oracle test (P05) ties the Rust
  list functions to the model. Measured on 2026-12-01 with Kani 0.68: three step harnesses
  finish in under two seconds each; a harness over a `Vec`-returning function used 12 GB
  and failed at two symbolic ranges. So: no harness over a function that returns a `Vec` or
  takes a slice of symbolic length.
- A parser over a fixed-size byte array may loop over that array; give the bound with
  `#[kani::unwind(K)]`, `K` = iterations + 2.
- Harnesses live at the bottom of the file they check, in
  `#[cfg(kani)] mod proofs { ... }`, one `#[kani::proof]` function per row of the spec's
  table, named as in the table.
- A "for every byte `b`" property takes `let b: u64 = kani::any();` and asserts the
  implication for that one symbolic `b`.
- Run one harness at a time while developing (`cargo kani --harness NAME`) and watch
  memory. A harness that does not finish in ten minutes, or passes 8 GB: stop it and
  report. Do not weaken it.
- End every harness with `kani::cover!(<the interesting case>)` as the table says. A harness
  whose cover is UNSATISFIABLE proves nothing: fix the assumptions.
- For each harness, break the function once on purpose (flip a comparison), see the harness
  fail, restore. Name the mutation in the commit message.
- Done means `cargo kani -p <crate>` reports every harness SUCCESSFUL and every cover
  SATISFIED.

## Test rules

- Tools outside Cargo (e2fsprogs, the Lean oracle, python3 with PyYAML) are found by the
  helper `tests/common/tools.rs` of the crate that needs them. A missing tool makes the test
  print `skipped: <tool> not found` and pass, unless `SDETCH_REQUIRE_TOOLS=1`, which makes
  it fail. `scripts/verify.sh` sets that variable.
- e2fsprogs lookup order: `$SDETCH_E2FSPROGS_DIR`, `PATH`, `/opt/homebrew/opt/e2fsprogs/sbin`,
  `/usr/local/opt/e2fsprogs/sbin`, `/sbin`, `/usr/sbin`.
- Test files go under `std::env::temp_dir()` in a directory the test creates and removes.

## Done

A phase is done when every box under "Done when" in its spec is ticked by a command you
ran, `scripts/verify.sh` exits 0, and the phase's row in [README.md](README.md) says `done`.
State in your final message what you did not verify.
