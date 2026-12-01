# Contributing

## Build and check

```bash
cargo build --workspace
scripts/verify.sh --quick     # formatting, lints, tests
scripts/verify.sh             # also the Lean proofs, the oracle and Kani
```

The full run needs [Kani](https://model-checking.github.io/kani/),
[elan](https://github.com/leanprover/elan) and e2fsprogs (`brew install e2fsprogs`).

## How changes are made here

- **Spec first.** Each piece of work has a spec in [docs/specs/](docs/specs/README.md) that
  lists the files it touches, the contract, the proof obligations and the tests. Read
  [docs/specs/00-ground-rules.md](docs/specs/00-ground-rules.md) before a change, and put a
  behaviour change into a spec before the code.
- **The kernel stays pure.** `crates/sdetch-core` has no dependencies, no I/O and no
  `unsafe`, and denies the Clippy lints that allow a panic. A new list algorithm there is a
  loop over a loop-free step function with a Kani harness, plus a Lean statement.
- **Frozen files.** The files listed in `proofs/FROZEN.sha256` are the specification. A
  change to them is a change to what is being proved: say so in the pull request, and
  regenerate the hashes in the same commit.
- **No device access in tests.** Tests write regular files only.

## Hardware results

The steps in [docs/hardware-log.md](docs/hardware-log.md) have not been run. A report of one
of them, passed or failed, with the hardware and image used, is a welcome contribution.

## Licence

Contributions are accepted under the Apache-2.0 licence of the project.
