# sdetch

A disk image etcher in Rust (library, CLI, root helper) with a proved kernel. Working name.

## Doing work here

- Implementation goes phase by phase. The index is `docs/specs/README.md`. Before any change,
  read `docs/specs/00-ground-rules.md` and the spec of the one phase you are doing; its
  "Files" table is the list of files you may write.
- The why is in `docs/designs/sdetch.md`. Read it when a spec does not explain a choice.
- Gate: `scripts/verify.sh` (exists from P00). Proofs alone: `scripts/check-proofs.sh`.
- The files listed in `proofs/FROZEN.sha256` are the specification. Do not edit them; a
  statement you believe is false goes to the owner with a counterexample.
- Never open a block or character device, in a test or by hand. Disk, Touch ID and USB steps
  are the owner's and are marked "human" in the specs.
- The port source and the names that must not be carried over from it are in
  `CLAUDE.local.md` (not in git). If a spec says `PORT:` and that file is missing, ask.
- A spec that leaves you a design decision, contradicts another, or is wrong: stop and say
  so. Do not choose.
