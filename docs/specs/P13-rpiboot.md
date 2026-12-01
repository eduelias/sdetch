# P13: Raspberry Pi USB boot

- **Needs:** P08
- **Evidence:** tested, human
- **PORT:** `src/usbboot.rs`, `firmware/`, and from `src/main.rs` the function `find_board`;
  from `src/disk.rs` the functions `wait_new` and `rpi_disks`

## Outcome

A Compute Module in USB boot mode is booted into the Raspberry Pi mass-storage firmware, so
its eMMC appears as a USB disk that `sdetch flash` can write. This is the `rpiboot`
protocol, in Rust, with the two firmware files built into the binary.

## Files

| File | Action |
|---|---|
| `crates/sdetch/Cargo.toml` | modify: optional dependency `nusb`; feature `rpiboot = ["dep:nusb"]`, in `default` |
| `crates/sdetch/src/lib.rs` | modify: `#[cfg(feature = "rpiboot")] pub mod rpiboot;` |
| `crates/sdetch/src/rpiboot.rs` | create |
| `crates/sdetch/firmware/msd/bootcode.bin`, `start.elf` | create: copied from the port source |
| `crates/sdetch/firmware/LICENSE.firmware`, `LICENSE.usbboot` | create: copied |
| `crates/sdetch/src/error.rs` | modify: variant `Usb(String)` |
| `crates/sdetch-cli/Cargo.toml` | modify: feature `rpiboot` forwarding to `sdetch/rpiboot`, in `default` |
| `crates/sdetch-cli/src/main.rs` | modify |
| `crates/sdetch-cli/tests/cli.rs` | modify |
| `README.md` | modify: the command, and a "Third-party files" section |
| `docs/hardware-log.md` | modify: the human steps as pending rows |
| `docs/specs/README.md` | modify: status of P13 |

## Contract

### `rpiboot.rs`

The port source's `usbboot.rs` with these changes and no others:

| # | Change |
|---|---|
| C1 | Errors are `Error::Usb(text)` instead of `anyhow`. |
| C2 | The `log` callback stays, as `&dyn Fn(&str)`. The function prints nothing itself. |
| C3 | The firmware paths are `../firmware/msd/...` relative to the new file. |

Public: `pub fn find() -> Result<bool>` (is a device in USB boot mode attached) and
`pub fn boot_to_mass_storage(wait: Option<Duration>, log: &dyn Fn(&str)) -> Result<bool>`.

### CLI

```text
sdetch rpiboot
sdetch flash IMAGE --rpiboot [...]
```

Both are compiled only with the `rpiboot` feature.

- **Finding the board** (the port source's `find_board`, with `Policy::DEFAULT` in place of
  its fixed size limits):
  1. `--disk` given: that disk.
  2. The disks whose `name` starts with `RPi-MSD`: exactly one, use it; several, exit 1 and
     ask for `--disk`.
  3. None: remember the ids of all current disks, `boot_to_mass_storage(None, ..)`, then
     poll `disks()` every 500 ms for up to 90 s for an id that was not there before. Wait
     2 s more, read the disk again. Two new disks: exit 1.
  4. `policy::check`, and the name must start with `RPi-MSD`.
- `sdetch rpiboot` finds the board, prints the disk and "nothing was written".
- `flash --rpiboot` finds the board first, then continues as P08 from the policy check.
  `--rpiboot` with `--target-file` exits 1.
- After a successful flash with `--rpiboot`, print "set the board back to eMMC boot and
  power-cycle it".

### README, "Third-party files"

`bootcode.bin` and `start.elf` come from `raspberrypi/usbboot` at commit `bd918fd6` under
the Raspberry Pi firmware licence (`LICENSE.firmware`): binary redistribution, for use with
Raspberry Pi devices only. The protocol follows that repository's `main.c` (Apache-2.0,
`LICENSE.usbboot`).

## Tests

- Unit test in `rpiboot.rs`: the file lookup returns `bootcode.bin` and `start.elf` by bare
  name and with a directory prefix, and `None` for another name.
- `cargo build -p sdetch-cli --no-default-features` succeeds and `sdetch --help` does not
  list `rpiboot`.
- `tests/cli.rs`, under `#[cfg(feature = "rpiboot")]`:
  `flash IMAGE --rpiboot --target-file x --yes` exits 1.

No test opens a USB device.

## Human steps

For the owner, with a Compute Module on a carrier board in USB boot mode. Record each in
`docs/hardware-log.md`.

- [ ] `sdetch rpiboot` reports the eMMC as a disk named `RPi-MSD...`.
- [ ] `sdetch flash IMAGE --rpiboot` writes and verifies the eMMC, and the module boots from
      it afterwards.
- [ ] Note the module type (CM3, CM3+, CM4) for each run.

## Done when

- [ ] `cargo test -p sdetch -p sdetch-cli` passes, with and without default features.
- [ ] `shasum -a 256` of the two firmware files equals that of the port source's.
- [ ] `scripts/verify.sh` exits 0.
