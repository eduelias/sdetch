# P08: macOS disks

- **Needs:** P06, P07
- **Evidence:** tested, human
- **PORT:** `src/disk.rs`, and from `src/main.rs` the functions `find_board` (the `--disk`
  branch only) and the disk half of `etch`

## Outcome

`sdetch list` shows the disks and says which may be written. `sdetch flash IMAGE` writes a
real SD card, USB stick or exposed eMMC on macOS, after the policy check, with Touch ID
through `authopen`.

## Files

| File | Action |
|---|---|
| `crates/sdetch/Cargo.toml` | modify: dependency `plist`; `rustix` feature `net` |
| `crates/sdetch/src/platform/mod.rs` | modify |
| `crates/sdetch/src/platform/macos.rs` | create |
| `crates/sdetch/src/platform/unsupported.rs` | create |
| `crates/sdetch/src/error.rs` | modify: variants below |
| `crates/sdetch/tests/macos_facts.rs` | create |
| `crates/sdetch/tests/fixtures/diskutil/*.plist` | create |
| `crates/sdetch-cli/src/main.rs` | modify |
| `crates/sdetch-cli/tests/cli.rs` | modify |
| `docs/hardware-log.md` | modify: the human steps as pending rows |
| `docs/specs/README.md` | modify: status of P08 |

## Contract

### Errors

Add to `Error`: `Refused { disk: String, reason: Refusal }` ("{disk} is refused: {reason:?}"),
`Command { what: String, detail: String }` (a system command failed),
`NotAuthorized(String)`.

### `platform/mod.rs`

```rust
#[derive(Clone, Debug)]
pub struct Disk {
    pub id: String,          // "disk4"
    pub name: String,        // registry name without a trailing " Media", else the media name
    pub facts: DiskFacts,
}
impl Disk {
    pub fn node(&self) -> String;       // "/dev/disk4"
    pub fn raw_node(&self) -> String;   // "/dev/rdisk4"
}

pub trait Platform {
    fn disks(&self) -> Result<Vec<Disk>>;          // whole physical disks, sorted by id
    fn disk(&self, id: &str) -> Result<Disk>;
    fn unmount(&self, d: &Disk) -> Result<()>;
    fn open_rw(&self, d: &Disk) -> Result<File>;
    fn eject(&self, d: &Disk) -> Result<()>;
}

pub fn current() -> Box<dyn Platform>;
```

`current()` is the macOS implementation under `cfg(target_os = "macos")`. Elsewhere it is
`unsupported.rs`, whose every method returns `Error::Unsupported("disks on this system")`.
The crate, its tests and `--target-file` work on every system.

### `platform/macos.rs`

All commands run with their absolute path (`/usr/sbin/diskutil`, `/usr/libexec/authopen`,
`/usr/bin/sudo`). A non-zero exit is `Error::Command` with the trimmed standard error.

**Parsing, as pure functions tested from fixtures:**

```rust
pub fn system_disks(root_info: &plist::Value) -> Vec<String>;
pub fn disk_from_plist(info: &plist::Value, system: &[String]) -> Option<Disk>;
pub fn whole_disks(list: &plist::Value) -> Vec<String>;
```

- `system_disks` takes the output of `diskutil info -plist /` and returns the string under
  `ParentWholeDisk`, plus, for every dictionary in the array `APFSPhysicalStores`, its
  `APFSPhysicalStore` string with the trailing `s<digits>` removed (`disk0s2` gives `disk0`).
- `disk_from_plist` takes the output of `diskutil info -plist <id>`. `None` when
  `DeviceIdentifier` is missing. `RawFacts` comes from these keys, a missing key staying
  `None`: `Internal`, `WholeDisk`, `RemovableMedia`, `WritableMedia`, `BusProtocol`,
  `TotalSize` (else `Size`), `DeviceBlockSize`; `virtual_disk` is
  `Some(VirtualOrPhysical == "Virtual")`, and `None` when that key is missing. Then
  `policy::facts(&raw, system.contains(&id))`. `name` is `IORegistryEntryName` without a
  trailing ` Media`, or `MediaName` when that is empty.
- `whole_disks` takes the output of `diskutil list -plist physical` and returns the strings
  of `WholeDisks`.

**Methods:**

- `disks`: `system_disks`, `whole_disks`, then `disk_from_plist` for each; an id for which
  it returns `None` is left out. The result is sorted by the number after `disk`.
- `disk(id)`: accepts `disk4`, `/dev/disk4`, `/dev/rdisk4` and `4`. The normalized name must
  pass `policy::valid_disk_name`, else `Error::Command` with `what = "disk name"`.
  `disk_from_plist` returning `None` is `Error::Command` with `what = "diskutil info"`.
- `unmount`: `diskutil unmountDisk <node>`.
- `eject`: `diskutil eject <node>`.
- `open_rw`: if `/usr/local/libexec/sdetch-grant` exists, run `sudo -n <helper> <id>` with a
  null standard input; on success open the raw node read-write and return it. If the helper
  is missing or fails, use `authopen`. A failing helper is not an error.
- `authopen` is the port source's `open_authorized_path`, with the socket pair made by
  `std::os::unix::net::UnixStream::pair()` and the descriptor received with
  `rustix::net::recvmsg` and a `RecvAncillaryBuffer`. A failing or refused `authopen` is
  `Error::NotAuthorized`.

### CLI

```text
sdetch list [--all]
sdetch flash IMAGE [--disk ID] [--yes] [--no-verify] [--full] [--allow-large]
```

- `list` prints one line per disk that `policy::check` accepts with `Policy::DEFAULT`: id,
  size, name, bus. With `--all`, every whole physical disk, and for a refused one the
  refusal in words. No disks: "no writable disk found".
- `flash` without `--target-file` now works:
  1. `--disk ID`: that disk. Otherwise list the accepted disks and let the user pick one by
     number (`ui::choose`); none accepted exits 1. `--yes` without `--disk` exits 1.
  2. `policy::check` with `Policy::DEFAULT`, or with `max_size = u64::MAX` under
     `--allow-large`. A refusal is `Error::Refused`.
  3. `prepare` with the disk size. Print the plan and the disk (id, name, size).
  4. Ask for confirmation unless `--yes`.
  5. Read the disk's facts again. Any difference in `facts` or `name` from step 1 exits 1
     with "the disk changed".
  6. `unmount`, `open_rw`, `set_uncached`, `run`, drop the file, `eject`.
  7. Print the result.

## Tests

`tests/fixtures/diskutil/`: hand-written plists holding only the keys named above, no serial
numbers or volume names from a real machine: `root.plist` (a boot volume on `disk3s1s1`
whose physical store is `disk0s2`), `usb-stick.plist`, `sd-builtin.plist`, `internal.plist`,
`dmg.plist` (virtual), `missing-keys.plist` (only `DeviceIdentifier`), `list.plist`.

`tests/macos_facts.rs` (runs on every system: the parsing functions are not `cfg`-gated):

- `system_disks(root)` is `["disk3", "disk0"]` in any order.
- `usb-stick` is accepted by `policy::check`; `sd-builtin` is accepted; `internal`, `dmg`
  and `missing-keys` are refused, each with the expected `Refusal`.
- A USB stick whose id is in the system list is refused with `Refusal::System`.
- `whole_disks(list)` returns the ids of the fixture.

`tests/cli.rs`: `sdetch flash IMAGE --yes` without `--disk` exits 1. Nothing in the test
suite calls `open_rw`, `unmount` or `eject`.

## Human steps

For the owner, on a Mac, with an SD card or USB stick that may be erased. Record each in
`docs/hardware-log.md`.

- [ ] `sdetch list --all` shows the internal disk as refused and the card as accepted.
- [ ] `sdetch flash <a Raspberry Pi OS Lite image> --disk <card>` asks for Touch ID, writes,
      verifies and ejects.
- [ ] The card boots a Raspberry Pi.
- [ ] `sdetch flash ... --disk disk0` is refused.

## Done when

- [ ] `cargo test -p sdetch -p sdetch-cli` passes.
- [ ] `grep -rn "unsafe" crates/` finds only the `forbid` lines.
- [ ] `scripts/verify.sh` exits 0.
- [ ] The human steps are listed in `docs/hardware-log.md` as pending.
