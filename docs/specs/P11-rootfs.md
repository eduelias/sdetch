# P11: Root filesystem preset

- **Needs:** P10
- **Evidence:** tested, human
- **Status of the feature:** experimental until its human steps are recorded
- **PORT:** `src/fit.rs`, function `extract` only

## Outcome

For images with no first-boot mechanism, `--preset rootfs` writes the profile straight into
the ext4 root filesystem: SSH keys for an existing user, a NetworkManager Wi-Fi connection,
a proxy script and the hostname. It works on a temporary copy of the root partition with
`debugfs` from e2fsprogs, unprivileged, and that copy becomes an overlay. The image file is
never changed.

What this preset does not do, and says so with an error naming the key: create users, set
passwords, change groups, set the time zone, enable or configure the SSH service.

## Files

| File | Action |
|---|---|
| `crates/sdetch/src/lib.rs` | modify: module lines |
| `crates/sdetch/src/tools.rs` | create |
| `crates/sdetch/src/partfile.rs` | create |
| `crates/sdetch/src/preset/mod.rs` | modify: `Preset::Rootfs` |
| `crates/sdetch/src/preset/rootfs.rs` | create |
| `crates/sdetch/src/error.rs` | modify: variants below |
| `crates/sdetch/tests/common/mod.rs` | modify: `rootfs_image()`, `ostree_image()` |
| `crates/sdetch/tests/rootfs.rs` | create |
| `crates/sdetch-cli/src/main.rs` | modify |
| `README.md` | modify: the preset, its limits, the e2fsprogs requirement |
| `docs/hardware-log.md` | modify: the human steps as pending rows |
| `docs/specs/README.md` | modify: status of P11 |

## Contract

### Errors

Add to `Error`: `ToolMissing { tool: &'static str, hint: &'static str }`,
`Tool { tool: &'static str, detail: String }`.

### `tools.rs`

`pub fn e2fsprogs(tool: &'static str) -> Result<PathBuf>` for `debugfs`, `e2fsck`,
`resize2fs`: the lookup order of the ground rules. Not found: `ToolMissing` with the hint
`brew install e2fsprogs` on macOS, `install the e2fsprogs package` elsewhere.

### `partfile.rs`

```rust
pub struct PartFile { /* partition, path, private */ }
impl PartFile {
    pub fn extract(image: &Image, partition: &Partition) -> Result<PartFile>;
    pub fn partition(&self) -> &Partition;
    pub fn path(&self) -> &Path;
    /// The overlay for this file. `region` is the partition range unless `set_region`
    /// changed it.
    pub fn into_overlay(self) -> Result<Overlay>;
    pub fn set_region(&mut self, region: Range);          // used by P12
}
```

- `extract` copies the partition into `.<image file name>.p<index>.sdetch-<pid>.ext4` in the
  image's directory, or in `std::env::temp_dir()` when that directory is not writable. The
  copy is sparse, as in the port source's `extract`.
- Dropping a `PartFile` removes the file.
- `into_overlay` opens the file, removes its path (the open handle keeps the data), and
  returns `Overlay { region, need, data: File }`. `need` is `ext4::used_map` of the file,
  each range shifted by `region.off()`. A file that is no longer ext2/3/4 is `Tool`.

### `preset/rootfs.rs`

```rust
pub struct Applied { pub files: Vec<String>, pub warnings: Vec<String> }

pub fn root_partition(image: &Image, forced: Option<u32>) -> Result<Partition>;
pub fn apply(p: &Profile, root: &PartFile) -> Result<Applied>;

/// Run debugfs commands that change the filesystem in `file`, one per line.
pub fn run_script(file: &Path, lines: &[String]) -> Result<()>;
```

**Root partition:** with `forced`, the partition with that index, which must be ext2/3/4.
Otherwise the highest-offset partition that `ext4::used_map` recognises. None: `Preset`.

**Running debugfs.** A read is `debugfs -R "<command>" <file>`; its standard output is the
answer and its standard error is ignored. A path exists when the standard output of
`stat <path>` has a line starting with `Inode:`. A change is `run_script`:
`debugfs -w -f <script> <file>`, one command per script line. debugfs exits 0 even when a
command fails, so for a change any standard-error line that does not start with
`debugfs 1.` is a failure (`Tool`).

**Layout:**

- *Plain:* `/etc/passwd` exists. Paths are used as they are.
- *ostree:* `/ostree/deploy` exists. `ls -p /ostree/deploy` must list exactly one name
  besides `.` and `..` (the stateroot `S`); `ls -p /ostree/deploy/S/deploy` must list
  exactly one directory (`D`; a mode field starting with `04`). Then `/etc/x` maps to
  `/ostree/deploy/S/deploy/D/etc/x`, `/var/x` to `/ostree/deploy/S/var/x`, `/home/x` to
  `/ostree/deploy/S/var/home/x`, `/root/x` to `/ostree/deploy/S/var/roothome/x`. Any other
  path, or more than one stateroot or deployment: `Preset`.
- Neither: `Preset` ("no /etc/passwd in the root filesystem").

`ls -p` prints one entry per line as `/<inode>/<mode>/<uid>/<gid>/<name>/<size>/`.

**SELinux:** enabled when the mapped `/etc/selinux/config` has a line `SELINUX=enforcing` or
`SELINUX=permissive`. Then every created file and directory gets its label with
`ea_set <path> security.selinux <label>`, and `Applied.warnings` gains "SELinux labels come
from a fixed table and have not been checked on this distribution".

**What is written.** Paths below are before mapping. Owner is root unless stated.

| Profile | Path | Mode | Content | Label | Precondition |
|---|---|---|---|---|---|
| `hostname` | `/etc/hostname` | 0644 | the hostname and a newline | `system_u:object_r:hostname_etc_t:s0` | none |
| `ssh.authorized_keys` | `<home>/.ssh` (directory) | 0700, the user | none | `unconfined_u:object_r:ssh_home_t:s0` | `[user]`; the user has a line in `/etc/passwd`; `<home>` exists |
| `ssh.authorized_keys` | `<home>/.ssh/authorized_keys` | 0600, the user | the keys, one per line | `unconfined_u:object_r:ssh_home_t:s0` | as above |
| `[wifi]` | `/etc/NetworkManager/system-connections/sdetch-wifi.nmconnection` | 0600 | the keyfile below | `system_u:object_r:NetworkManager_etc_rw_t:s0` | the directory exists |
| `[proxy]` | `/etc/profile.d/90-sdetch-proxy.sh` | 0644 | as in P10 | `system_u:object_r:bin_t:s0` | the directory exists |

- The user's uid, gid and home come from fields 3, 4 and 6 of its `/etc/passwd` line. A
  home that is not made of letters, digits, `.`, `_`, `-` and `/` is a `Preset` error.
- A precondition that fails is a `Preset` error naming it.
- `user.password`, `user.password_hash`, `user.groups`, `timezone`, `ssh.enable`,
  `ssh.password_authentication` present in the profile: `Preset` error naming the key.
- `wifi.country` is not written; `Applied.warnings` says so.
- `wifi.ssid` and `wifi.psk` must be printable ASCII without `;`, `#`, `\`, and without a
  leading or trailing space; otherwise `Preset`.

The keyfile, with `interface-name` only when the profile sets `wifi.interface`, `hidden`
only when true, and the `[wifi-security]` section only with a `psk`:

```ini
[connection]
id=<ssid>
type=wifi
interface-name=<interface>
autoconnect=true

[wifi]
mode=infrastructure
ssid=<ssid>
hidden=true

[wifi-security]
key-mgmt=wpa-psk
psk=<psk>

[ipv4]
method=auto

[ipv6]
method=auto
```

**Script, per file:** stage the content in a file under `std::env::temp_dir()` named
`sdetch-stage-<pid>-<n>`; then `rm <path>` when it exists, `write <staged> <path>`,
`sif <path> mode 0100<mode>`, `sif <path> uid <uid>`, `sif <path> gid <gid>`, and the
`ea_set` line when SELinux is enabled. **Per directory** that does not exist: `mkdir <path>`,
`sif <path> mode 040<mode>`, the uid and gid lines, the `ea_set` line. The staged files are
removed afterwards.

**After the script:** `e2fsck -fn <file>` must exit 0, and `cat <path>` must return each
file's content. Either failing is `Tool`.

### CLI

`--preset rootfs` and `--root-part N` on `flash`. `--preset auto` never picks `rootfs`.
Order in `flash`: `root_partition`, `PartFile::extract`, `apply`, `into_overlay`. Print
`Applied.files` in the plan and each warning. Print once: "the rootfs preset is
experimental".

## Tests

`tests/common/mod.rs` (both need e2fsprogs; built with `mke2fs` and a `debugfs -w` script):

- `rootfs_image()`: MBR; partition 1 FAT; partition 2 ext4 with `/etc/passwd` (root, and
  `tester:x:1000:1000::/home/tester:/bin/sh`), `/etc/hostname`, the directories
  `/etc/NetworkManager/system-connections`, `/etc/profile.d`, and `/home/tester` owned by
  1000.
- `ostree_image()`: the same content under `/ostree/deploy/os/deploy/abc.0/etc` and
  `/ostree/deploy/os/var/home/tester`, plus the file `/ostree/deploy/os/deploy/abc.0.origin`
  and `etc/selinux/config` containing `SELINUX=enforcing`.

`tests/rootfs.rs`, each flashing to a target file and reading partition 2 back from it with
`debugfs`:

| Test | Asserts |
|---|---|
| `plain_all` | all four items are present with their content; `stat` shows mode 0600 and uid 1000 for `authorized_keys`, mode 0700 for `.ssh`; `e2fsck -fn` exits 0 |
| `ostree_paths` | the files are under the mapped paths; `ea_get <path> security.selinux` returns each label |
| `image_untouched` | the image file's bytes are unchanged; no `.sdetch-` file is left beside it |
| `unknown_user` | a user without a passwd line gives `Preset` |
| `unsupported_keys` | a profile with `user.password` gives `Preset` naming the key |
| `no_networkmanager` | a root without the connections directory and a `[wifi]` profile gives `Preset` |
| `two_deployments` | a second deployment directory gives `Preset` |
| `failed_command_is_caught` | `run_script` with a `write` to a path in a missing directory gives `Tool` |

## Human steps

For the owner. Record each in `docs/hardware-log.md`. The feature stays "experimental" in
the README and the CLI until all are recorded.

- [ ] An image without cloud-init (Debian or Raspberry Pi OS based), flashed with keys and
      Wi-Fi through `--preset rootfs`, boots, joins the network and accepts the key.
- [ ] The same on a Fedora image with SELinux enforcing; `ausearch -m avc` shows no denial
      for the four files. If a label is wrong, record the right one: the label table is
      then corrected by a spec change.

## Done when

- [ ] `SDETCH_REQUIRE_TOOLS=1 cargo test -p sdetch --test rootfs` passes.
- [ ] `scripts/verify.sh` exits 0.
