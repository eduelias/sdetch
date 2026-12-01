# P15: Raspberry Pi first-run preset

- **Needs:** P10
- **Evidence:** tested, human

## Outcome

`--preset rpi-firstrun` customizes Raspberry Pi OS images that predate cloud-init (Bullseye
and Bookworm) the way Raspberry Pi Imager does: a `firstrun.sh` on the boot partition that
systemd runs once, calling the tools those images ship.

The mechanism is taken from Raspberry Pi Imager's main branch, read 2026-12-01:
`src/cmdline_params.h` (`systemdFirstRun`) for the kernel command line and
`src/customization_generator.cpp` for the script. This preset uses only the image's own
tools and has none of Imager's fallbacks for images without them.

## Files

| File | Action |
|---|---|
| `crates/sdetch/src/preset/mod.rs` | modify: `Preset::RpiFirstrun` |
| `crates/sdetch/src/preset/rpi_firstrun.rs` | create |
| `crates/sdetch/tests/rpi_firstrun.rs` | create |
| `crates/sdetch/Cargo.toml` | modify: dev-dependency `proptest` |
| `crates/sdetch-cli/src/main.rs` | modify: the preset name |
| `README.md` | modify: the preset and which images it is for |
| `docs/hardware-log.md` | modify: the human steps as pending rows |
| `docs/specs/README.md` | modify: status of P15 |

## Contract

```rust
pub fn ops(p: &Profile, has_cmdline: bool) -> Result<Vec<Op>>;
pub fn sh_quote(s: &str) -> String;
```

`--preset auto` never picks this preset.

**`sh_quote`:** the string in single quotes, each `'` inside written as `'\''`.

**Preconditions**, each a `Preset` error naming the cause:

- `has_cmdline` is false ("no cmdline.txt on the boot partition");
- `[user]` without `password` or `password_hash`;
- `[wifi]` without `psk`, or without `country`;
- `ssh.authorized_keys` not empty and `ssh.password_authentication = true`;
- `ssh.authorized_keys` not empty and `ssh.enable` false or absent;
- `ssh.authorized_keys` not empty without `[user]` ("keys need a user");
- `user.groups` not empty.

**Returned ops:**

1. `Put { path: firstrun.sh, data: the script }`.
2. `AppendToFirstLine { path: cmdline.txt, text: " systemd.run=/boot/firstrun.sh
   systemd.run_success_action=reboot systemd.unit=kernel-command-line.target", unless:
   "systemd.run=" }` (the text is one line with single spaces).

**The script**, with `\n` line ends. `Q(x)` is `sh_quote(x)`. A block is present only when
its profile source is; the first two lines and the last three are always there.

```sh
#!/bin/sh
set +e
```

`hostname`:

```sh
/usr/lib/raspberrypi-sys-mods/imager_custom set_hostname Q(hostname)
```

`[user]`:

```sh
/usr/lib/userconf-pi/userconf Q(name) Q(hash)
```

`ssh.enable`, without keys:

```sh
/usr/lib/raspberrypi-sys-mods/imager_custom enable_ssh
```

`ssh.enable`, with keys (all keys on the one line):

```sh
/usr/lib/raspberrypi-sys-mods/imager_custom enable_ssh -k Q(key1) Q(key2)
```

`[wifi]` (`-h` only when hidden; `-p` only when the psk is not 64 hex digits):

```sh
/usr/lib/raspberrypi-sys-mods/imager_custom set_wlan -h -p Q(ssid) Q(psk) Q(country)
```

`timezone`:

```sh
/usr/lib/raspberrypi-sys-mods/imager_custom set_timezone Q(timezone)
```

`[proxy]` (the lines between the markers are the P10 proxy script):

```sh
cat >/etc/profile.d/90-sdetch-proxy.sh <<'SDETCH_EOF'
export http_proxy='...'
SDETCH_EOF
chmod 644 /etc/profile.d/90-sdetch-proxy.sh
```

Always last:

```sh
rm -f /boot/firstrun.sh
sed -i 's| systemd.run.*||g' /boot/cmdline.txt
exit 0
```

`wifi.interface` is ignored by this preset.

## Tests

`tests/rpi_firstrun.rs`:

| Test | Asserts |
|---|---|
| `script_full` | for `fixtures/profile/full.toml` adjusted to meet the preconditions: the script equals the expected text written out in the test |
| `script_minimal` | hostname only: the five fixed lines and the hostname line |
| `cmdline_once` | applying the ops twice on `common::fat_image()` leaves one `systemd.run=` in `cmdline.txt` |
| `preconditions` | one test per precondition |
| `sh_quote_roundtrip` | `proptest`, 256 cases over printable ASCII including `'`, `"`, `$`, backtick, `\` and spaces: `sh -c "printf %s <quoted>"` prints the original string |
| `script_parses` | `sh -n` accepts the full script |

## Human steps

For the owner. Record each in `docs/hardware-log.md`.

- [ ] A Raspberry Pi OS Bookworm image flashed with a full profile boots, reboots once, and
      has the hostname, user, key and Wi-Fi.
- [ ] After that boot, `/boot/firmware/cmdline.txt` has no `systemd.run`, and
      `firstrun.sh` is gone. If either is still there, record it: Imager's source uses
      `/boot/...` while Bookworm mounts the partition at `/boot/firmware`, and whether the
      image bridges that was not confirmed when this spec was written.

## Done when

- [ ] `cargo test -p sdetch --test rpi_firstrun` passes.
- [ ] `scripts/verify.sh` exits 0.
