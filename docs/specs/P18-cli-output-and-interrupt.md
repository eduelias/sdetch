# P18: Closed output and Ctrl-C in the CLI

- **Needs:** P07, P16
- **Evidence:** tested

## Outcome

Two CLI behaviours that were wrong:

1. Output into a pipe that closes (`sdetch info IMAGE | head -2`) ended in a panic. A
   closed standard output or standard error must never stop the program, and above all
   never stop a flash halfway: sdetch keeps working and stops printing.
2. Ctrl-C at the "Write it?" prompt or at the disk picker did nothing until Enter was
   pressed, because the Ctrl-C handler swallowed the signal. Ctrl-C there must stop at once,
   with nothing written and temporary files removed.

And the final message tells the truth about the target: "partly written" only when the
write had started.

## Files

| File | Action |
|---|---|
| `crates/sdetch-cli/src/ui.rs` | modify |
| `crates/sdetch-cli/src/main.rs` | modify |
| `crates/sdetch-cli/tests/cli.rs` | modify |
| `CHANGELOG.md` | modify |
| `docs/specs/README.md` | modify: the P18 row |

## Contract

### Output

- `ui::out(args: fmt::Arguments)` and `ui::err(args: fmt::Arguments)` write to standard
  output and standard error, flush, and ignore every error. The macros `outln!`, `out!`
  and `errln!` call them.
- Every `println!`, `print!` and `eprintln!` in `sdetch-cli` is replaced by these. No
  print macro of `std` is left in the crate.
- The progress bars (`indicatif`) already ignore write errors; they are unchanged.

### Interruption

- The Ctrl-C flag is installed once, before any prompt (as it is now, through
  `cancel_flag()`).
- `ui::ask` reads its line on a separate thread and waits for either the line or the
  flag, checking the flag every 50 ms. When the flag is set it returns `None`.
  `ui::ask` returns `Option<String>`; `None` also when standard input is closed.
- `ui::confirm` and `ui::choose` return `Err(Interrupted)` (a unit struct in `ui`) when
  `ask` returned `None` because of the flag. A closed standard input answers the default:
  "no" for `confirm`, no choice for `choose`.
- `go_ahead` returns `Result<bool>`; an interrupted prompt is `sdetch::Error::Cancelled`.
- A static `WRITE_STARTED: AtomicBool` in `main.rs` is set just before `engine::run`.
- `main` on `Error::Cancelled`: when `WRITE_STARTED`, the message is
  `stopped: the target is partly written`; otherwise `stopped: nothing was written`. The
  exit code is 130 in both cases.
- Because the error travels back through `main`, every destructor runs: partition copies
  and unpacked images are removed.

## Tests

`crates/sdetch-cli/tests/cli.rs`:

| Test | Setup | Asserts |
|---|---|---|
| `info_into_a_closed_pipe` | `info IMAGE` with standard output a pipe whose read end is closed before the start (`std::io::pipe`) | exit 0; standard error has no `panicked` |
| `flash_into_a_closed_pipe` | `flash --target-file T -y` with standard output and standard error closed pipes | exit 0; T holds the image |
| `ctrl_c_at_the_prompt` | `flash --target-file T` without `-y`, standard input an open pipe that is never written; wait for `Write it?` on standard output, then send SIGINT with `kill -INT` | exit 130 within 5 s; standard error says `nothing was written`; the first 512 bytes of T are zero |
| `ctrl_c_while_writing` | an image of 1 GiB: an MBR sector with no partitions, the rest a hole, so it is written in full; `flash --target-file T -y`; poll T until byte 510 is `0x55`, then send SIGINT | exit 130; standard error says `partly written` |

`ctrl_c_while_writing` depends on the write taking longer than the signal; on a fast disk
it can finish first. If it fails with exit 0, report it rather than shrinking the image
silently.

## Done when

- [ ] `grep -nE 'println!|eprintln!|print!' crates/sdetch-cli/src` finds only the
      definitions in `ui.rs`.
- [ ] `SDETCH_REQUIRE_TOOLS=1 cargo test --workspace` passes.
- [ ] `scripts/verify.sh` exits 0.
