# sdetch

[![verify](https://github.com/eduelias/sdetch/actions/workflows/verify.yml/badge.svg)](https://github.com/eduelias/sdetch/actions/workflows/verify.yml)
[![licence: Apache-2.0](https://img.shields.io/badge/licence-Apache--2.0-blue.svg)](LICENSE)

**A disk image etcher whose write decisions are machine-checked.**

sdetch writes operating-system images to SD cards, USB sticks and Raspberry Pi Compute Module
eMMCs from the command line, on macOS. The part that decides what gets written where is a
small, dependency-free kernel: its algorithms are proved in Lean 4, its Rust code is checked
with Kani, and nothing is written unless a proved checker accepted the whole write plan.

> **Status: pre-release, early hardware runs.** A Compute Module eMMC has been flashed over
> USB boot, verified, and booted, and an SD card has been flashed and has booted a Raspberry
> Pi (2026-12-01 to 2026-12-03). The system disk was refused, and the root helper has handed
> a disk over without a prompt and given it back to root afterwards. USB sticks and the
> customization presets have run against regular files only. The runs and the open steps are in
> [docs/hardware-log.md](docs/hardware-log.md). This tool overwrites disks: until those steps
> are ticked, use it only on media you can afford to lose.

## Why another etcher

- **Writing a disk is destructive, so the decisions are proved.** Which disk may be written,
  which bytes go where, when a run may say "verified", what `-y` may skip: each is a small
  pure function with a Lean proof or an exhaustive Kani check behind it. See
  [what is proved](#what-is-proved-and-what-is-not).
- **It changes the image on the way to the disk, never the image file.** Boot files,
  first-boot settings and partition size are applied as overlays at flash time.
- **It writes only what is in use.** On the example below that is 27% of the image.
- **It is a command-line tool**, scriptable, with no GUI and no telemetry.

```text
$ sdetch info demo-os.img

==> demo-os.img, 537919488 bytes (537.9 MB)
  layout: MBR, 2 partition(s)
  1: type 0x0c, other, size 33554432 bytes, written 33554432 bytes
  2: type 0x83, ext2/3/4, 4 KiB blocks, size 503316480 bytes, written 112095232 bytes
  total: 146698240 bytes (146.7 MB), 27.3% of the image, 4 segment(s)
```

## Testers wanted

The software side is done and gated; the hardware side has its first runs. If you have a Mac
and a spare SD card, USB stick, Raspberry Pi or Compute Module, running one step from
[docs/hardware-log.md](docs/hardware-log.md) and
[reporting it](https://github.com/eduelias/sdetch/issues/new?template=hardware-report.md),
passed or failed, is the most useful contribution right now.

## What it does

- Flashes a raw image, or one compressed with xz, gzip or zstd, and reads back what it wrote.
- Writes only the blocks an ext2/3/4 filesystem uses; everything else is written in full.
- Refuses disks that are internal, hold the running system, are virtual, read-only or larger
  than a limit. One policy function decides, and it is checked exhaustively.
- Changes the image on the way to the disk without touching the image file: files on the
  boot partition, a profile (user, SSH keys, Wi-Fi, proxy, hostname) as cloud-init or as a
  Raspberry Pi first-run script, files in the ext4 root, and a last partition grown to fill
  the disk.
- Boots a Raspberry Pi Compute Module over USB so its eMMC can be written.
- Optionally installs a root helper that removes the authorization prompt on every run.

## Build and use

Needs macOS, Rust 1.85 or later and the Xcode command-line tools (two dependencies build C
code). `--grow`, `--preset rootfs` and the full test suite also need e2fsprogs
(`brew install e2fsprogs`).

```bash
cargo install --git https://github.com/eduelias/sdetch sdetch-cli --locked
```

That installs the `sdetch` command. To work on it, clone the repository and run
`cargo build --release`. There are no binary releases yet.

```text
sdetch list                           # disks, and which may be written
sdetch info IMAGE                     # what flashing IMAGE would write
sdetch flash IMAGE                    # pick a disk, confirm, authorize, write, verify
sdetch flash IMAGE --disk disk4 -y    # no "Write it?" prompt
sdetch flash IMAGE --skip-verify      # no read-back pass
```

`-y` (`--yes`) skips the confirmation only. It needs a named target (`--disk`, or a board
found through `--rpiboot`): it never picks a disk for you, and it cannot get a disk written
that the policy refuses. macOS still asks for Touch ID or your password unless the grant
helper is installed.

`--skip-verify` leaves out the read-back pass, which roughly halves the time. The run then
ends with "not verified": a bad write will not be noticed. "verified" is only ever printed
when the read-back ran and every chunk matched. `--no-verify` is the same flag.

## What is proved, and what is not

| Evidence | What it covers | Run it |
|---|---|---|
| Proved in Lean 4, for all inputs | 20 statements about the kernel's model: range arithmetic, bitmap runs, chunking, the write-plan check, the `-y` decision, the reported outcome | `scripts/check-proofs.sh --all` |
| Checked with Kani on the Rust code, for all inputs | 23 harnesses: each loop-free step of those algorithms, the header and superblock parsers, the disk policy, the two flag decisions | `cargo kani -p sdetch-core` |
| Tested | ext4 against e2fsprogs, flashing into regular files, the compiled Lean model against the Rust kernel | `cargo test --workspace` |
| Seen on hardware | a Compute Module eMMC and an SD card flashed, verified and booted; the system disk refused; one flash through the root helper with no prompt | [docs/hardware-log.md](docs/hardware-log.md) |

Nothing is written unless a checker with a Lean soundness proof accepted the whole write
plan. Not proved: file, device and USB I/O, the third-party crates, and that the Rust code
equals the Lean model (a test compares them). The reasoning is in
[docs/designs/sdetch.md](docs/designs/sdetch.md).

`scripts/verify.sh` runs everything; it needs [Kani](https://model-checking.github.io/kani/),
[elan](https://github.com/leanprover/elan) and e2fsprogs. The heaviest Kani harness peaks at
about 3.5 GB of memory.

## What is here

| Path | What |
|---|---|
| `crates/sdetch-core/` | The kernel: pure functions, no dependencies, no I/O |
| `crates/sdetch/` | The engine: images, filesystems, disks, customization |
| `crates/sdetch-cli/` | The `sdetch` command |
| `crates/sdetch-grant/`, `helper/` | The optional root helper and its installer |
| `proofs/` | Lean 4: the model, the statements, the proofs, the oracle |
| `docs/designs/sdetch.md` | Why it is built this way |
| `docs/specs/` | One spec per phase of the work, written for AI coding agents |

## Accepted images

`sdetch info` and `sdetch flash` take a raw disk image, or one compressed with xz, gzip or
zstd (`.img.xz`, `.img.gz`, `.img.zst`, as downloaded). The format comes from the first bytes
of the file, not its name. A compressed image is unpacked first to a hidden temporary file
beside it (or in the system temporary directory), because trimming and customizing need
random access; the file is removed as soon as it is open, and on any error or Ctrl-C. All-zero
stretches stay holes, so it takes only the space of the real data. Zip archives are refused:
unpack them first.

## Raspberry Pi USB boot

A Compute Module in USB boot mode can be booted into the Raspberry Pi mass-storage firmware,
so its eMMC appears as a USB disk that `sdetch flash` can write:

```text
sdetch rpiboot                     # boot the board, show its disk, write nothing
sdetch flash IMAGE --rpiboot       # boot the board, then write its eMMC
```

`--disk ID` names the disk when it is already exposed or several boards are attached.
`--rpiboot` cannot be combined with `--target-file`. After a flash, set the board back to
eMMC boot and power-cycle it. The commands exist when the `rpiboot` feature is on, which is
the default (`cargo build --no-default-features` leaves out the USB code).

## Customizing

`sdetch flash` can change the boot partition of the image without touching the image file:
the edited partition is written in place of the original.

```text
sdetch flash IMAGE --put LOCAL=DEST            # a file onto the FAT boot partition
sdetch flash IMAGE --profile profile.toml      # a profile, as cloud-init files
sdetch flash IMAGE --profile profile.toml --preset cloud-init
```

`--put` may repeat; `DEST` is a plain relative path (no `..`, no `\`, no `:`). `--profile`
writes `user-data`, `meta-data` and, with Wi-Fi, `network-config`, and adds `ds=nocloud` to
`cmdline.txt` when it exists. `--preset` defaults to `auto`: the image must already hold
`user-data` or `meta-data` on its boot partition, else name the preset. Nothing prints a
profile value or a file's contents; a password reaches the image only as a `$6$` hash.

A profile is a TOML file. Unknown keys are an error. Every table and key is optional, except
`user.name` when `[user]` is present and `wifi.ssid` when `[wifi]` is present.

```toml
hostname = "lab-pi"                # 1 to 63 of a-z, 0-9, -
timezone = "Europe/Amsterdam"

[user]
name = "alex"                      # [a-z_][a-z0-9_-]{0,31}
password = "plain text"            # or: password_hash = "$6$..."   (not both)
groups = ["sudo", "video"]

[ssh]
enable = true
password_authentication = false
authorized_keys = ["ssh-ed25519 AAAA... me@laptop"]   # needs a [user]

[wifi]
ssid = "home"
psk = "passphrase"                 # 8 to 63 characters or 64 hex digits; leave out for an open network
hidden = false
country = "NL"
interface = "wlan0"                # default

[proxy]
http = "http://proxy.lan:3128"
https = "http://proxy.lan:3128"
no_proxy = "localhost,127.0.0.1"
```

### The rpi-firstrun preset

For Raspberry Pi OS images that predate cloud-init (Bullseye and Bookworm),
`--preset rpi-firstrun` customizes the image the way Raspberry Pi Imager does: it puts a
`firstrun.sh` on the boot partition and adds `systemd.run=/boot/firstrun.sh` and two more
words to `cmdline.txt`, so systemd runs the script once on first boot and reboots. The script
calls the tools those images ship (`imager_custom`, `userconf`) and removes itself and the
command-line words afterwards. It has none of Imager's fallbacks for images without those
tools.

```text
sdetch flash IMAGE --profile profile.toml --preset rpi-firstrun
```

It needs a `cmdline.txt` on the boot partition, a password or `password_hash` with `[user]`,
a `psk` and a `country` with `[wifi]`, and `ssh.enable = true` with SSH keys (and no password
login). It cannot set `user.groups`. `--preset auto` never picks it. Every profile value is
shell-quoted before it goes into the script. Whether the cleanup finds `/boot/cmdline.txt` on
images that mount the boot partition at `/boot/firmware` has not been confirmed on hardware.

### The rootfs preset (experimental)

For images with no first-boot mechanism (no cloud-init), `--preset rootfs` writes the profile
straight into the ext4 root filesystem:

```text
sdetch flash IMAGE --profile profile.toml --preset rootfs [--root-part N]
```

It writes the SSH keys of an existing user (`<home>/.ssh/authorized_keys`), a NetworkManager
Wi-Fi connection, the proxy script and the hostname. It edits a temporary copy of the root
partition with `debugfs` from e2fsprogs (`brew install e2fsprogs` on macOS), checks it with
`e2fsck`, and writes the copy in place of the partition; the image file is never changed.
The root partition is the last ext2/3/4 partition unless `--root-part` names another.
`--preset auto` never picks this preset.

It does not create users, set passwords, change groups, set the time zone, or enable or
configure the SSH service: a profile with `user.password`, `user.password_hash`,
`user.groups`, `timezone`, `ssh.enable` or `ssh.password_authentication` is refused, and
`wifi.country` is not written. On an ostree system (Fedora IoT and similar) the files go into
the one deployment and its `var`. With SELinux enabled the files get labels from a fixed
table that has not been checked on a running system yet.

The preset is experimental until it has been seen to work on real hardware.

## Growing the last partition

```text
sdetch flash IMAGE --grow
```

`--grow` makes the image's last partition and its ext4 filesystem fill the target before
writing, so the device does not have to resize on first boot. It needs an MBR image whose
last partition is ext2/3/4 and starts at sector 8 or later, and `e2fsck` and `resize2fs`
from e2fsprogs. The resizing happens on a temporary copy of the partition; the image file is
never changed. It combines with `--preset rootfs`: the grown partition carries the edits.

## Grant helper

On macOS, `sdetch flash` opens a disk through `authopen`, which asks for Touch ID or your
password every time. The optional grant helper removes that prompt. It is a small root
program, `sdetch-grant`, that one sudoers rule lets you run without a password. It hands one
raw disk node (`/dev/rdiskN`) to you, and only when the disk passes the same policy check as
`sdetch flash`, within the limits of a root-owned configuration file.

Before you install it, know what it grants:

- **Passwordless raw write access to every disk the policy accepts**, for the user who
  installed it. The installer therefore requires a name prefix (the start of the disk's
  IORegistry name, as `sdetch list` shows it); `--any-disk` is the explicit override that
  installs without one, and then every USB or SD disk the policy accepts, external backup
  drives included, can be handed over. Size limits narrow it further.
- **The grant lasts until the disk is unplugged**, when macOS gives the node back to root,
  and it covers every process of that user, not only `sdetch`.
- **`install.sh` installs the binary you built** (`target/release/sdetch-grant`) as a program
  that runs as root. That is the same trust as running anything with `sudo`: build it from
  source you have read.

```bash
cargo build --release -p sdetch-grant
sudo helper/install.sh --name-prefix "RPi-MSD" --max-size 64000000000
```

Without `--name-prefix` (or `--any-disk`) the installer refuses and installs nothing.

It installs `/usr/local/libexec/sdetch-grant`, the rule `/etc/sudoers.d/sdetch` and, when an
option sets a limit, `/etc/sdetch-grant.conf`. The helper refuses to run when that file, or
any directory from `/etc` up to `/`, is not root-owned or is writable by group or others.
Remove everything with `sudo helper/install.sh --uninstall`.

## Third-party files

`crates/sdetch/firmware/msd/bootcode.bin` and `start.elf` come from `raspberrypi/usbboot` at
commit `bd918fd6` under the Raspberry Pi firmware licence
([`LICENSE.firmware`](crates/sdetch/firmware/LICENSE.firmware)): binary redistribution, for
use with Raspberry Pi devices only. The protocol follows that repository's `main.c`
(Apache-2.0, [`LICENSE.usbboot`](crates/sdetch/firmware/LICENSE.usbboot)).

## How it was built

The code and the proofs were written by AI coding agents, one phase at a time, from the
specs in [docs/specs/](docs/specs/README.md). The Lean model and statements are frozen
(`proofs/FROZEN.sha256`), and a theorem counts as proved only when it rests on no `sorry`,
no added axiom and no `native_decide`; `scripts/check-proofs.sh` enforces both.

## Contributing and security

See [CONTRIBUTING.md](CONTRIBUTING.md). Report a vulnerability privately as
[SECURITY.md](SECURITY.md) describes.

## Licence

Apache-2.0, see [LICENSE](LICENSE).
