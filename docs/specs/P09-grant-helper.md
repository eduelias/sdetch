# P09: Grant helper

- **Needs:** P08
- **Evidence:** checked (P06 harnesses), tested, human
- **PORT:** the grant script and `install.sh` under `helper/`

## Outcome

An optional root helper for macOS that lets `sdetch` open a disk without a Touch ID prompt
on every run. It is a small Rust program that hands one raw disk node to the calling user,
and only when the disk passes the same `policy::check` the CLI uses, within limits a
root-owned file sets. Installing it is the owner's choice; without it `sdetch` keeps using
`authopen`.

What it grants is passwordless raw write access to every disk the policy accepts, for the
user who installed it. The installer says so before it installs.

## Files

| File | Action |
|---|---|
| `crates/sdetch-grant/Cargo.toml` | create |
| `crates/sdetch-grant/src/main.rs` | create |
| `crates/sdetch-grant/tests/refusals.rs` | create |
| `helper/install.sh` | create |
| `README.md` | modify: a "Grant helper" section. It says: what the helper grants; that the grant lasts until the disk is unplugged and covers every process of that user, not only `sdetch`; that `install.sh` installs the binary you built, with the same trust as any `sudo` |
| `docs/hardware-log.md` | modify: the human steps as pending rows |
| `docs/specs/README.md` | modify: status of P09 |

## Contract

### `sdetch-grant`

`[dependencies]`: `sdetch-core`, `plist`, `rustix` (feature `process`). Binary name
`sdetch-grant`. It prints to standard error with the prefix `sdetch-grant: ` and exits 1 on
any refusal.

Usage: `sdetch-grant diskN`. Steps, in order, each a refusal when it fails:

1. The effective user id is 0.
2. Exactly one argument, and `policy::valid_disk_name` accepts it.
3. `SUDO_UID` is set, is one to ten ASCII digits, and is not 0.
4. Configuration: `/etc/sdetch-grant.conf`. It lives under `/etc` because that directory
   is root-owned on every Mac; `/usr/local/etc` is user-writable where Homebrew created it,
   and a user who can delete the file removes its limits. Before looking at the file, every
   directory from the file's canonical parent (`/private/etc`) up to `/` must be owned by
   uid 0 and not writable by group or others; otherwise refuse. Missing file:
   `Policy::DEFAULT`, no name prefix. Present: checked with `lstat`, it must be a regular
   file (a symlink is refused) owned by uid 0 and not writable by group or others; at most
   64 KiB are read; every line must parse with `policy::parse_conf_line`; a key given twice
   is a refusal. `MinSize`, `MaxSize` and `NamePrefix` replace the defaults.
5. Run `/usr/sbin/diskutil info -plist /` and `/usr/sbin/diskutil info -plist <disk>` with
   an empty environment (`Command::env_clear`). The `DeviceIdentifier` in the answer must
   equal the disk that was asked for. Build `RawFacts` from the same keys as P08
   and the system-disk list the same way (this small extraction is duplicated on purpose:
   the helper must not depend on the engine crate).
6. `policy::check(&facts, &policy)` is `Ok`.
7. With a name prefix configured: `IORegistryEntryName` starts with it.
8. `/dev/r<disk>` is a character device.
9. `std::os::unix::fs::chown("/dev/r<disk>", Some(uid), None)`.
10. Read the disk's facts and registry name again. If anything differs from step 5, chown
    the node back to uid 0 and refuse ("the disk changed").
11. Print `sdetch-grant: /dev/r<disk> handed to uid <uid>` and exit 0.

For tests, two environment variables are honoured **only when the effective user id is not
0**: `SDETCH_GRANT_TEST_PLIST_DIR` (read `root.plist` and `<disk>.plist` from that directory
instead of running `diskutil`) and `SDETCH_GRANT_TEST_CONF` (the configuration path, without
the ownership and directory checks). With either set, step 1 is skipped and steps 8 to 10 are replaced by
printing `would hand /dev/r<disk> to uid <uid>`. As root both variables are ignored.

### `helper/install.sh`

The port source's `install.sh` with these changes:

- names: `/usr/local/libexec/sdetch-grant`, `/etc/sudoers.d/sdetch`,
  `/etc/sdetch-grant.conf`;
- the helper it installs is `target/release/sdetch-grant`; it stops with the build command
  (`cargo build --release -p sdetch-grant`) when that file is missing;
- options `--name-prefix TEXT`, `--max-size BYTES`, `--min-size BYTES`: written to the configuration file (root:wheel, mode 644). `--name-prefix` is required: without it the installer stops and says that the helper would otherwise hand over any USB or SD disk up to the size limit, external backup drives included, and names the two ways forward. `--any-disk` is the explicit override: it installs without a name prefix, and cannot be combined with `--name-prefix`. With `--any-disk` and no size option, no file is written and an old one is removed;
- before installing it prints what the helper grants (the second paragraph of "Outcome",
  with the limits in effect) and asks for `yes`, unless `--yes` is given;
- `--uninstall` removes the three files.

The check that every directory above the helper is root-owned and not writable by others,
the `visudo -cf` check of the rule, and the atomic `mv` stay as they are.

## Tests

`tests/refusals.rs` runs the built binary (`env!("CARGO_BIN_EXE_sdetch-grant")`) as the
normal user with `SDETCH_GRANT_TEST_PLIST_DIR` pointing at a temporary directory of
hand-written plists and `SUDO_UID=501`:

| Case | Expect |
|---|---|
| USB stick, no configuration | exit 0, prints `would hand /dev/rdisk4 to uid 501` |
| internal disk | exit 1 |
| USB stick that is in the system list | exit 1 |
| USB stick larger than `max_size=1000` | exit 1 |
| USB stick, `name_prefix=RPi-MSD`, other name | exit 1 |
| USB stick, `name_prefix=RPi-MSD`, matching name | exit 0 |
| configuration with an unknown key | exit 1 |
| argument `disk4s1`, `../disk4`, empty, two arguments | exit 1 |
| `SUDO_UID` missing, `0`, `abc` | exit 1 |
| no test variables set, run as the normal user | exit 1 ("must run as root") |

## Human steps

For the owner. Record each in `docs/hardware-log.md`.

- [ ] `sudo helper/install.sh --name-prefix <prefix of your card reader>` installs.
- [ ] `sdetch flash` on that reader writes without a Touch ID prompt.
- [ ] `sudo -n /usr/local/libexec/sdetch-grant disk0` is refused.
- [ ] After unplugging and replugging the reader, `ls -l /dev/rdiskN` shows root as owner.
- [ ] `sudo helper/install.sh` without `--name-prefix` or `--any-disk` refuses and installs nothing.
- [ ] `sudo helper/install.sh --uninstall` removes everything.

## Done when

- [ ] `cargo test -p sdetch-grant` passes.
- [ ] `sh -n helper/install.sh` exits 0.
- [ ] `cargo tree -p sdetch-grant` shows no `sdetch` engine crate, no `nusb`, no `fatfs`.
- [ ] `scripts/verify.sh` exits 0.
