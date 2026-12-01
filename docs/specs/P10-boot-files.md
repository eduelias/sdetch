# P10: Boot files and cloud-init

- **Needs:** P06 (`BootPath`), P07
- **Evidence:** tested, human
- **PORT:** `src/esp.rs` for the FAT editing pattern only (read the partition into memory,
  edit with `fatfs`, read back). Carry over none of its names.

## Outcome

`sdetch flash` can put files on the image's FAT boot partition (`--put`) and can turn one
profile file (Wi-Fi, proxy, SSH keys, user and password, hostname) into cloud-init files
there (`--profile`). The image file is never changed: the edited partition is an overlay.

## Files

| File | Action |
|---|---|
| `crates/sdetch/Cargo.toml` | modify: dependencies `fatfs`, `serde` (feature `derive`), `serde_json`, `toml`, `sha-crypt` |
| `crates/sdetch/src/lib.rs` | modify: module lines |
| `crates/sdetch/src/bootfs.rs` | create |
| `crates/sdetch/src/profile.rs` | create |
| `crates/sdetch/src/preset/mod.rs` | create |
| `crates/sdetch/src/preset/cloud_init.rs` | create |
| `crates/sdetch/src/error.rs` | modify: variants below |
| `crates/sdetch/tests/boot_files.rs` | create |
| `crates/sdetch/tests/common/mod.rs` | modify: `fat_image()` |
| `crates/sdetch/tests/fixtures/profile/full.toml`, `minimal.toml` | create |
| `crates/sdetch-cli/src/main.rs` | modify |
| `crates/sdetch-cli/tests/cli.rs` | modify |
| `README.md` | modify: a "Customizing" section with the profile format |
| `docs/hardware-log.md` | modify: the human steps as pending rows |
| `docs/specs/README.md` | modify: status of P10 |

## Contract

### Errors

Add to `Error`: `NoBootPartition`, `BootPartitionTooLarge(u64)`, `Fat(String)`,
`Profile(String)`, `Preset(String)`.

### `bootfs.rs`

```rust
pub enum Op {
    Put { path: BootPath, data: Vec<u8> },
    /// Append `text` to the first line of an existing file, unless that line already
    /// contains `unless`.
    AppendToFirstLine { path: BootPath, text: String, unless: String },
}

pub struct BootFs { /* partition, bytes: private */ }
impl BootFs {
    pub fn open(image: &Image) -> Result<BootFs>;
    pub fn exists(&mut self, path: &BootPath) -> Result<bool>;
    pub fn read(&mut self, path: &BootPath) -> Result<Option<Vec<u8>>>;
    pub fn apply(&mut self, ops: &[Op]) -> Result<()>;
    pub fn into_overlay(self) -> Overlay;
}
```

- **Boot partition:** the partition with the lowest offset whose bytes `fatfs` opens as a
  filesystem. None: `NoBootPartition`. Larger than 1 GiB: `BootPartitionTooLarge`. An
  `Opaque` layout has no boot partition.
- `open` reads the whole partition into memory.
- `Put` creates missing parent directories, creates or truncates the file, writes, flushes.
- `AppendToFirstLine`: the file must exist (else `Fat`). The first line ends at the first
  `\n` or the end of the file; a `\r` before the `\n` stays after the appended text.
- Ops run in the order given; a later `Put` to the same path replaces an earlier one.
- After the last op, `apply` unmounts, opens the filesystem again and reads back the last
  `Put` of each path; a difference is `Fat`.
- `into_overlay`: `region` is the partition range, `need` is that one range, `data` is
  `Mem`.
- A `fatfs` error becomes `Fat(its text)`.

### `profile.rs`

A TOML file. Unknown keys are an error (`deny_unknown_fields`).

```toml
hostname = "lab-pi"
timezone = "Europe/Amsterdam"

[user]
name = "alex"
password = "plain text"          # or: password_hash = "$6$..."   (not both)
groups = ["sudo", "video"]

[ssh]
enable = true
password_authentication = false
authorized_keys = ["ssh-ed25519 AAAA... me@laptop"]

[wifi]
ssid = "home"
psk = "passphrase"               # leave out for an open network
hidden = false
country = "NL"
interface = "wlan0"              # default

[proxy]
http = "http://proxy.lan:3128"
https = "http://proxy.lan:3128"
no_proxy = "localhost,127.0.0.1"
```

Every table and key is optional, except `user.name` when `[user]` is present and
`wifi.ssid` when `[wifi]` is present.

```rust
pub struct Profile {
    pub hostname: Option<String>,
    pub timezone: Option<String>,
    pub user: Option<User>,
    pub ssh: Option<Ssh>,
    pub wifi: Option<Wifi>,
    pub proxy: Option<Proxy>,
}
pub struct User {
    pub name: String,
    pub password: Option<String>,
    pub password_hash: Option<String>,
    pub groups: Vec<String>,                 // default empty
}
pub struct Ssh {
    pub enable: bool,                        // default false
    pub password_authentication: bool,       // default false
    pub authorized_keys: Vec<String>,        // default empty
}
pub struct Wifi {
    pub ssid: String,
    pub psk: Option<String>,
    pub hidden: bool,                        // default false
    pub country: Option<String>,
    pub interface: Option<String>,           // cloud-init uses "wlan0" when None
}
pub struct Proxy {
    pub http: Option<String>,
    pub https: Option<String>,
    pub no_proxy: Option<String>,
}

impl Profile {
    pub fn parse(text: &str) -> Result<Profile>;         // parse + validate
    pub fn password_hash(&self) -> Result<Option<String>>;
}
```

Validation, each failure a `Profile(message naming the key)`:

| Key | Rule |
|---|---|
| `hostname` | 1 to 63 of `a-z`, `0-9`, `-`; not starting or ending with `-` |
| `timezone` | 1 to 64 of letters, digits, `/`, `_`, `-`, `+` |
| `user.name` | `[a-z_][a-z0-9_-]{0,31}` |
| `user.password`, `user.password_hash` | not both; hash starts with `$` and has no whitespace or `:` |
| `user.groups` | each like `user.name` |
| `ssh.authorized_keys` | each one line, starting with `ssh-`, `ecdsa-` or `sk-` |
| `wifi.ssid` | 1 to 32 bytes, no control characters |
| `wifi.psk` | 8 to 63 printable ASCII characters, or 64 hex digits |
| `wifi.country` | two uppercase ASCII letters |
| `wifi.interface` | 1 to 15 of letters, digits, `-`, `_` |
| `proxy.*` | `http`, `https`: start with `http://` or `https://`; all three: printable ASCII without space, `'`, `"`, `\`, `$` or backtick |

`password_hash()` returns the given hash, or the SHA-512 crypt (`$6$`) of `password` made
with the `sha-crypt` crate and its default rounds. `Debug` for `Profile` prints `***` for
`password`, `password_hash` and `psk`.

### `preset/mod.rs`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset { CloudInit }                  // P11 and P15 add variants

pub fn detect(boot: &mut BootFs) -> Result<Option<Preset>>;
```

`detect` returns `Some(CloudInit)` when the boot partition's root holds `user-data` or
`meta-data`, else `None`.

### `preset/cloud_init.rs`

```rust
pub fn ops(p: &Profile, instance_id: &str, has_cmdline: bool) -> Result<Vec<Op>>;
```

The files follow what Raspberry Pi Imager writes for cloud-init images (its
`src/customization_generator.cpp` and `src/cmdline_params.h`, main branch, read
2026-12-01). They are written as JSON, which every YAML parser reads, so no value needs
hand-made quoting.

**`user-data`** is the line `#cloud-config`, a newline, and a JSON object with these keys,
each left out when its source is absent:

| Key | Value | Present when |
|---|---|---|
| `hostname` | the hostname | `hostname` |
| `manage_etc_hosts` | `true` | `hostname` |
| `timezone` | the time zone | `timezone` |
| `user` | object: `name`; `shell: "/bin/bash"`; `lock_passwd` (`false` with a password hash, else `true`); `passwd` (the hash, only with one); `ssh_authorized_keys` (only when not empty); `sudo: "ALL=(ALL) NOPASSWD:ALL"`; `groups` (the list joined with `,`, only when not empty) | `[user]` |
| `ssh_pwauth` | `ssh.password_authentication`, default `false` | `[ssh]` |
| `runcmd` | `[["sh", "-c", "systemctl enable --now ssh \|\| systemctl enable --now sshd"]]` | `ssh.enable` is true |
| `write_files` | one entry: `path: "/etc/profile.d/90-sdetch-proxy.sh"`, `permissions: "0644"`, `content`: one `export NAME='value'` line per set proxy value, in lower and upper case (`http_proxy`, `HTTP_PROXY`, `https_proxy`, `HTTPS_PROXY`, `no_proxy`, `NO_PROXY`) | `[proxy]` |
| `apt` | object with `http_proxy` and `https_proxy`, each only when set | `proxy.http` or `proxy.https` |

`ssh.authorized_keys` without `[user]` is a `Preset` error ("keys need a user").

**`network-config`**, only with `[wifi]`: the JSON object

```json
{"network": {"version": 2, "wifis": {"<interface>": {
  "dhcp4": true, "optional": true,
  "regulatory-domain": "<country>",
  "access-points": {"<ssid>": {"password": "<psk>", "hidden": true}}}}}}
```

`regulatory-domain` only with a country; `hidden` only when true; without a `psk` the
access point is `{"auth": {"key-management": "none"}}`.

**`meta-data`:** the text `instance-id: <instance_id>` and a newline.

**Returned ops:** `Put` for `user-data`, `meta-data`, and `network-config` when present.
With `has_cmdline`: `AppendToFirstLine { path: cmdline.txt, text: " ds=nocloud;i=<instance_id>",
unless: "ds=nocloud" }`.

### CLI

```text
sdetch flash IMAGE ... [--put LOCAL=DEST]... [--profile FILE] [--preset auto|cloud-init]
```

- `--put` may repeat. `LOCAL` is read from disk; `DEST` goes through `BootPath::parse`.
- `--profile` reads and validates the file. `--preset` defaults to `auto`: `detect`, and
  when it returns `None` exit 1 with "this image has no cloud-init files on its boot
  partition; name a preset with --preset". `--preset` without `--profile` exits 1.
- The instance id is `sdetch-<seconds since the Unix epoch>`. `has_cmdline` is
  `boot.exists("cmdline.txt")`.
- Order: profile ops first, then the `--put` ops, in one `BootFs::apply`. The overlay joins
  `job.overlays`.
- The plan printout gains one line per file put on the boot partition (path and size), and
  never prints a file's contents.

## Tests

`tests/boot_files.rs`, on the FAT partition of a fixture image (`common::fat_image()`: MBR,
one 16 MiB FAT partition made with `fatfs::format_volume`, holding `cmdline.txt` with the
line `console=tty1 root=PARTUUID=x rootwait` and an empty `user-data`):

| Test | Asserts |
|---|---|
| `put_roundtrip` | after `apply` and a flash to a target file, `fatfs` on the target reads the file; a nested `a/b/c.txt` works |
| `append_once` | applying the cloud-init ops twice leaves one `ds=nocloud` in `cmdline.txt`, and the line still ends as before |
| `image_untouched` | the image file's bytes are the same before and after |
| `no_boot_partition` | `plain_image()` gives `NoBootPartition` |
| `detect_cloud_init` | `Some(CloudInit)` on the fixture, `None` after building it without `user-data` |
| `user_data_full` | for `full.toml`: `user-data` starts with `#cloud-config\n`; the rest parses as JSON equal to the expected value written out in the test |
| `user_data_minimal` | for `minimal.toml` (hostname only): exactly `hostname` and `manage_etc_hosts` |
| `network_config` | with and without `psk`, `hidden`, `country` |
| `password_is_hashed` | `password = "x"` gives a `passwd` starting with `$6$`; the text `x` appears nowhere as a JSON value; `sha-crypt`'s check function accepts it |
| `validation` | one rejected value per row of the validation table |
| `debug_redacts` | `format!("{:?}", profile)` contains neither the password nor the psk |
| `yaml_reads_it` | when `python3 -c "import yaml"` works: PyYAML loads `user-data` and `network-config` to the same values as `serde_json`. Otherwise print `skipped` and pass, also under `SDETCH_REQUIRE_TOOLS` |

`tests/cli.rs`: `flash --target-file ... --put a.txt=x/a.txt --yes` puts the file;
`--put a.txt=../a.txt` exits 1; `--preset cloud-init` without `--profile` exits 1.

## Human steps

For the owner. Record each in `docs/hardware-log.md`.

- [ ] A current Raspberry Pi OS image flashed with a profile (user, key, Wi-Fi) boots, joins
      the network and accepts the key.
- [ ] The same for an Ubuntu Server image for Raspberry Pi.
- [ ] Note for each image whether `--preset auto` detected cloud-init.

## Done when

- [ ] `cargo test -p sdetch -p sdetch-cli` passes.
- [ ] `scripts/verify.sh` exits 0.
