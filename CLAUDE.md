# sdetch

A disk image etcher in Rust (library, CLI, root helper) with a proved kernel.

## Doing work here

- Work is spec-first. The index is `docs/specs/README.md`; every existing phase is done.
  Before any change, read `docs/specs/00-ground-rules.md` and the spec that covers the code
  you touch. New behaviour gets a new spec first, with its "Files" table, contract, proof
  obligations and tests.
- The why is in `docs/designs/sdetch.md`. Read it when a spec does not explain a choice.
- Gate: `scripts/verify.sh`. Proofs alone: `scripts/check-proofs.sh --all`.
- The files listed in `proofs/FROZEN.sha256` are the specification. Do not edit them to make
  a proof pass; a statement you believe is false goes to the maintainer with a
  counterexample. Adding a statement is a spec change: say so, and regenerate the hashes in
  the same commit.
- Never open a block or character device, in a test or by hand. Disk, Touch ID and USB steps
  are for a person and are marked "human" in the specs.
- Kani can use a lot of memory: run one harness at a time
  (`cargo kani -p sdetch-core --harness NAME`) and write harnesses over loop-free step
  functions only.
- A spec that leaves you a design decision, contradicts another, or is wrong: stop and say
  so. Do not choose.
