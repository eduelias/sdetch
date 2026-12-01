# P06: Disk policy and boot paths

- **Needs:** P00
- **Evidence:** checked

## Outcome

Two small decisions that guard the user's data, as pure functions in `sdetch-core`: which
disk may be written, and which path may be created on a boot partition. The CLI and the root
helper both call the same policy function, so there is one rule and it is checked
exhaustively.

## Files

| File | Action |
|---|---|
| `crates/sdetch-core/src/policy.rs` | create |
| `crates/sdetch-core/src/bootpath.rs` | create |
| `crates/sdetch-core/src/lib.rs` | modify: two `pub mod` lines |
| `docs/specs/README.md` | modify: status of P06 |

## Contract

### `policy.rs`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus { Usb, Sd, Other }

/// What the operating system reported. `None` = the key was missing.
#[derive(Clone, Copy, Debug, Default)]
pub struct RawFacts<'a> {
    pub internal: Option<bool>,
    pub whole: Option<bool>,
    pub removable: Option<bool>,
    pub writable: Option<bool>,
    pub virtual_disk: Option<bool>,
    pub bus: Option<&'a str>,
    pub size: Option<u64>,
    pub block_size: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskFacts {
    pub internal: bool, pub whole: bool, pub removable: bool, pub writable: bool,
    pub virtual_disk: bool, pub system: bool, pub bus: Bus, pub size: u64, pub block_size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy { pub min_size: u64, pub max_size: u64 }

impl Policy {
    pub const DEFAULT: Policy = Policy { min_size: 0, max_size: 256_000_000_000 };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotWhole, System, Virtual, ReadOnly, Internal, Bus, BlockSize, TooSmall, TooLarge,
}

pub fn facts(raw: &RawFacts, system: bool) -> DiskFacts;
pub fn check(d: &DiskFacts, p: &Policy) -> Result<(), Refusal>;

pub fn valid_disk_name(name: &[u8]) -> bool;

#[derive(Debug, PartialEq, Eq)]
pub enum ConfItem<'a> { Blank, MinSize(u64), MaxSize(u64), NamePrefix(&'a [u8]) }
pub fn parse_conf_line(line: &[u8]) -> Option<ConfItem<'_>>;
```

**`facts`:** a missing key takes the value that makes `check` refuse: `internal` true,
`whole` false, `removable` false, `writable` false, `virtual_disk` true, `size` 0,
`block_size` 0. `bus`: `"USB"` is `Usb`, `"Secure Digital"` is `Sd`, anything else or
missing is `Other`.

**`check`** returns the first refusal in this order, else `Ok(())`:

| Refusal | When |
|---|---|
| `NotWhole` | `!whole` |
| `System` | `system` |
| `Virtual` | `virtual_disk` |
| `ReadOnly` | `!writable` |
| `Internal` | `internal && !(bus == Sd && removable)` |
| `Bus` | `bus == Other` |
| `BlockSize` | `block_size != 512` |
| `TooSmall` | `size < min_size` or `size == 0` |
| `TooLarge` | `size > max_size` |

The built-in card reader of a laptop reports an internal, removable Secure Digital disk;
that is the one internal disk accepted.

**`valid_disk_name`:** `true` exactly for `disk` followed by one to three ASCII digits.

**`parse_conf_line`** (one line of the grant helper's configuration, without its newline):
empty, all spaces, or starting with `#` gives `Blank`. `min_size=N` and `max_size=N` with
`N` one to twenty ASCII digits that fit a `u64`. `name_prefix=S` with `S` one to 64 bytes,
each an ASCII letter, digit, space, `-`, `_` or `.`. No spaces around `=`. Anything else
gives `None`.

### `bootpath.rs`

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootPath(String);                      // private field

#[derive(Debug, PartialEq, Eq)]
pub enum PathError { Empty, TooLong, BadComponent, BadCharacter }

impl BootPath {
    pub fn parse(s: &str) -> Result<BootPath, PathError>;
    pub fn as_str(&self) -> &str;                 // no leading slash, `/` separated
    pub fn components(&self) -> impl Iterator<Item = &str>;
}

pub fn check_bytes(s: &[u8]) -> Result<(), PathError>;
```

`parse` removes one leading `/`, then accepts what `check_bytes` accepts:

- not empty (`Empty`), at most 255 bytes (`TooLong`);
- every byte is printable ASCII (`0x20` to `0x7E`) and none of `\ : * ? " < > |`
  (`BadCharacter`);
- split on `/`: no component is empty, `.` or `..`, and none ends with a space or a dot
  (`BadComponent`).

## Proof obligations

**Checked** (Kani). The policy harnesses are fully symbolic. The three byte-array harnesses
loop over a fixed-size array (see the ground rules).

| Harness | Asserts | Cover |
|---|---|---|
| `check_policy_exact` | `check(d, p).is_ok()` equals `whole && !system && !virtual_disk && writable && (!internal \|\| (bus == Sd && removable)) && bus != Other && block_size == 512 && size > 0 && min_size <= size && size <= max_size` | an `Ok` with `internal` true |
| `check_facts_fail_safe` | with every `RawFacts` field `None`, `check(&facts(&raw, false), &p)` is an `Err` for every `p` | reached |
| `check_valid_disk_name` | symbolic `[u8; 8]` and length: `true` implies the length is 5 to 7, the first four bytes are `disk`, the rest are digits | a `true` of length 7 |
| `check_conf_line` | symbolic `[u8; 24]` and length: no panic; `NamePrefix(s)` implies `1 <= s.len() <= 64` | a `MaxSize` |
| `check_bootpath` | symbolic `[u8; 8]` and length: `Ok` implies the bytes contain no `\`, no byte below `0x20`, and no component equal to `..` | an `Ok` with two components |

## Tests

Unit tests:

- `check`: one test per `Refusal`, each from an accepted disk with one field changed; the
  built-in card reader case is accepted.
- `parse_conf_line`: `max_size=64000000000`, `name_prefix=RPi-MSD`, `# note`, an empty
  line; rejects `max_size = 5`, `max_size=`, `unknown=1`, `name_prefix=a/b`.
- `BootPath::parse`: accepts `config.txt`, `/user-data`, `overlays/x.dtbo`; rejects `""`,
  `a//b`, `../x`, `a/..`, `x.`, `a\b`, `a:b`, a 256-byte path.

## Done when

- [ ] `cargo kani -p sdetch-core` reports the five new harnesses SUCCESSFUL, covers SATISFIED.
- [ ] `cargo test -p sdetch-core` passes.
- [ ] `scripts/verify.sh` exits 0.
