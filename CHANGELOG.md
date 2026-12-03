# Changelog

## Unreleased

First public version. Pre-release: nothing here has run on real hardware yet; see
`docs/hardware-log.md`.

### What is in it

- `sdetch list`, `sdetch info`, `sdetch flash` on macOS, with read-back verification.
- Raw images and images compressed with xz, gzip or zstd.
- Only the used blocks of ext2/3/4 filesystems are written.
- A disk policy that refuses internal, system, virtual, read-only and over-size disks.
- `-y` to skip the confirmation, `--skip-verify` to skip the read-back.
- Customization at flash time: `--put`, `--profile` with the `cloud-init`, `rpi-firstrun`
  and (experimental) `rootfs` presets, `--grow`.
- `sdetch rpiboot` and `flash --rpiboot` for Raspberry Pi Compute Modules.
- An optional root helper that removes the authorization prompt.
- 20 Lean statements proved, 23 Kani harnesses, and a test that compares the compiled Lean
  model with the Rust kernel.

### Known gaps

- One hardware run so far: a Compute Module eMMC flashed over USB boot, written and verified,
  not yet booted. The root helper has been installed and has refused the system disk; it has
  not yet handed a disk over. The other steps of `docs/hardware-log.md` are open.
- Ctrl-C has only been tested through the engine's cancel flag.
- Piping the output into a program that stops reading (`sdetch info IMAGE | head -2`) ends
  with a broken-pipe panic message.
- macOS only. Disks with 4096-byte logical sectors are refused.
- The `rootfs` preset's SELinux labels come from an unchecked table.
