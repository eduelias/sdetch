# P16: `-y` and the confirmation decision

- **Needs:** P08, P05
- **Evidence:** proved, checked, tested

## Outcome

`sdetch flash -y` (long form `--yes`) writes without the "Write it?" prompt. What `-y` may
and may not skip is one small decision in the kernel, with a Lean proof and Kani harnesses:
`-y` never picks a disk, and never gets a disk written that the policy refused.

## Files

| File | Action |
|---|---|
| `crates/sdetch-core/src/confirm.rs` | create |
| `crates/sdetch-core/src/lib.rs` | modify: `pub mod confirm;` |
| `crates/sdetch-core/tests/oracle.rs` | modify: the `decision` row |
| `proofs/Sdetch/Model.lean`, `Statements.lean`, `Examples.lean`, `Audit.lean` | modify (by the owner), then `proofs/FROZEN.sha256` |
| `proofs/Sdetch/Proofs.lean` | modify: prove the three statements |
| `proofs/Oracle.lean` | modify: the `decision` row |
| `crates/sdetch-cli/src/main.rs` | modify |
| `crates/sdetch-cli/tests/cli.rs` | modify |
| `helper/install.sh` | modify: `-y` as a second spelling of `--yes` |
| `README.md` | modify |
| `docs/specs/README.md` | modify: the P16 rows |

## Contract

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick { Named, Prompt, Refuse }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate { Refuse, Ask, Write }

pub const fn pick(yes: bool, named: bool) -> Pick;
pub const fn gate(policy_ok: bool, yes: bool) -> Gate;
pub const fn decision(policy_ok: bool, yes: bool, named: bool) -> Gate;
```

| Function | Behaviour | Model |
|---|---|---|
| `pick(yes, named)` | `named`: `Named`. Else `yes`: `Refuse`. Else `Prompt`. | `pick` |
| `gate(policy_ok, yes)` | `!policy_ok`: `Refuse`. Else `yes`: `Write`. Else `Ask`. | `gate` |
| `decision(policy_ok, yes, named)` | `Refuse` when `pick` refuses, else `gate(policy_ok, yes)`. | `flashDecision` |

`named` is true when the command line fixed the target: `--disk`, `--target-file`, or a
board found through `--rpiboot`.

### CLI

- `flash` takes `-y` as the short form of `--yes`.
- Where `flash` has no named disk, it calls `pick(yes, false)`: `Refuse` exits 1 with
  "--yes needs --disk: it will not pick a disk for you", `Prompt` shows the picker.
- After the policy check, `flash` computes `gate(policy_ok, yes)` once. `Refuse` is the
  existing `Error::Refused`. `Ask` shows the prompt and stops with "nothing written" on a
  no. `Write` goes on without a prompt.
- A `--target-file` target has no disk policy: `gate(true, yes)`.
- The re-read of the disk's facts after the confirmation step stays, with or without `-y`.

### `helper/install.sh`

`-y` is accepted wherever `--yes` is.

## Proof obligations

**Proved** (Lean): `flashDecision_write_iff`, `flashDecision_policy_wins`,
`flashDecision_ask_iff`.

**Checked** (Kani), every input symbolic:

| Harness | Asserts | Cover |
|---|---|---|
| `check_pick` | `Named` exactly when `named`; `Refuse` exactly when `yes && !named` | a `Prompt` |
| `check_gate` | `Write` exactly when `policy_ok && yes`; `!policy_ok` implies `Refuse` | an `Ask` |
| `check_decision` | `Write` exactly when `policy_ok && yes && named`; `!policy_ok` implies `Refuse`; `Ask` exactly when `policy_ok && !yes` | each of the three results |

## Tests

- Unit tests in `confirm.rs`: the six `#guard` examples of `Examples.lean`.
- `tests/oracle.rs`, row `decision p y n` (each 0 or 1; answer 0 = refuse, 1 = ask,
  2 = write): all eight inputs agree with the model.
- `tests/cli.rs`: `flash --target-file <tmp> --target-size <n> -y` exits 0 and the file
  matches; `flash IMAGE -y` without `--disk` exits 1 with "--yes needs --disk".

## Done when

- [ ] `scripts/check-proofs.sh flashDecision_write_iff flashDecision_policy_wins
      flashDecision_ask_iff` exits 0.
- [ ] `cargo kani -p sdetch-core` reports the three new harnesses SUCCESSFUL, covers
      SATISFIED.
- [ ] `SDETCH_REQUIRE_TOOLS=1 cargo test --workspace` passes.
- [ ] `scripts/verify.sh` exits 0.
