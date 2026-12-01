# P17: `--skip-verify` and the reported outcome

- **Needs:** P07, P05
- **Evidence:** proved, checked, tested

## Outcome

`sdetch flash --skip-verify` writes without the read-back pass. What a flash may report is
one small decision in the kernel, with a Lean proof and a Kani harness: "verified" is
reported only when the read-back ran and matched, the flag can never turn into "verified",
and it cannot hide a failed write.

`--no-verify`, the name the flag had since P07, stays as a second spelling.

## Files

| File | Action |
|---|---|
| `crates/sdetch-core/src/outcome.rs` | create |
| `crates/sdetch-core/src/lib.rs` | modify: `pub mod outcome;` |
| `crates/sdetch-core/tests/oracle.rs` | modify: the `outcome` row |
| `proofs/Sdetch/Model.lean`, `Statements.lean`, `Examples.lean`, `Audit.lean` | modify (by the owner), then `proofs/FROZEN.sha256` |
| `proofs/Sdetch/Proofs.lean` | modify: prove the three statements |
| `proofs/Oracle.lean` | modify: the `outcome` row |
| `crates/sdetch/src/engine.rs` | modify |
| `crates/sdetch/tests/flash_file.rs` | modify |
| `crates/sdetch-cli/src/main.rs` | modify |
| `crates/sdetch-cli/tests/cli.rs` | modify |
| `README.md` | modify |
| `docs/specs/README.md` | modify: the P17 rows |

## Contract

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome { Failed, Written, Verified }

pub const fn outcome(skip_verify: bool, write_ok: bool, readback_ok: bool) -> Outcome;
```

`outcome` is model `outcome`: `!write_ok` gives `Failed`; else `skip_verify` gives
`Written`; else `readback_ok` gives `Verified`; else `Failed`.

### Engine

`engine::run` takes the three results of a run from `outcome`, with
`skip_verify = !job.verify`:

- After the last write succeeded: when `outcome(skip_verify, true, false)` is `Written`,
  return the report with `verified: false` and no read-back. (That is exactly the
  `skip_verify` case.)
- A chunk that reads back different: `outcome(skip_verify, true, false)` is `Failed`;
  return `Error::VerifyMismatch` as before.
- After the last chunk read back equal: `Report.verified` is
  `outcome(skip_verify, true, true) == Outcome::Verified`.

`Report.verified` is set from `outcome` and nowhere else. `Job.verify` keeps its name and
meaning. A write error still returns its `Error::Io` before any of this.

### CLI

- `flash` takes `--skip-verify`; `--no-verify` is an alias. Both set `Job.verify = false`.
- With the flag, the plan printout gains the line
  `verify: skipped (--skip-verify): a bad write will not be noticed`.
- The final line says `verified`, or `not verified (--skip-verify)`.

## Proof obligations

**Proved** (Lean): `outcome_verified_iff`, `outcome_written_iff`,
`outcome_write_failure_wins`.

**Checked** (Kani), every input symbolic:

| Harness | Asserts | Cover |
|---|---|---|
| `check_outcome` | `Verified` exactly when `!skip_verify && write_ok && readback_ok`; `Written` exactly when `skip_verify && write_ok`; `!write_ok` implies `Failed` | each of the three results |

## Tests

- Unit tests in `outcome.rs`: the six `#guard` examples of `Examples.lean`.
- `tests/oracle.rs`, row `outcome s w r` (each 0 or 1; answer 0 = failed, 1 = written,
  2 = verified): all eight inputs agree with the model.
- `tests/flash_file.rs`, `skip_verify_reports_not_verified`: with `job.verify = false` the
  target holds the image, `report.verified` is false, `report.verify_time` is `None`, and
  no `Phase::Verify` event is seen.
- `tests/flash_file.rs`, `skip_verify_does_not_read_back`: with `job.verify = false` on the
  target of `verify_catches_corruption` (which corrupts reads), the run succeeds.
- `tests/cli.rs`: `flash --target-file <tmp> --target-size <n> -y --skip-verify` exits 0
  and prints `not verified (--skip-verify)`; the same with `--no-verify`; without either,
  it prints `verified` and not `not verified`.

## Done when

- [ ] `scripts/check-proofs.sh outcome_verified_iff outcome_written_iff
      outcome_write_failure_wins` exits 0.
- [ ] `cargo kani -p sdetch-core --harness check_outcome` is SUCCESSFUL, covers SATISFIED.
- [ ] `SDETCH_REQUIRE_TOOLS=1 cargo test --workspace` passes.
- [ ] `scripts/verify.sh` exits 0.
