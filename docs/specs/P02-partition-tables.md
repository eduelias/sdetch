# P02: Partition tables

- **Needs:** P01
- **Evidence:** checked
- **PORT:** `src/image.rs`, function `parse_mbr` only

## Outcome

`sdetch-core` reads an MBR or GPT partition table from any byte source and either returns a
table it has validated or says the image is opaque. Opaque is the safe answer: the image is
then written in full.

## Files

| File | Action |
|---|---|
| `crates/sdetch-core/src/source.rs` | create |
| `crates/sdetch-core/src/crc32.rs` | create |
| `crates/sdetch-core/src/ptable.rs` | create |
| `crates/sdetch-core/src/lib.rs` | modify: three `pub mod` lines |
| `crates/sdetch-core/tests/common/mod.rs` | create: image builders |
| `crates/sdetch-core/tests/ptable.rs` | create |
| `docs/specs/README.md` | modify: status of P02 |

## Contract

### `source.rs`

```rust
pub trait ReadAt {
    type Error;
    /// Fill `buf` from byte `off`. Short data is an error.
    fn read_exact_at(&self, buf: &mut [u8], off: u64) -> Result<(), Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub struct OutOfRange;

impl ReadAt for [u8] { type Error = OutOfRange; /* copy, or OutOfRange */ }
```

### `crc32.rs`

`pub fn crc32(data: &[u8]) -> u32`: CRC-32/ISO-HDLC (reflected polynomial `0xEDB88320`,
initial value and final XOR `0xFFFFFFFF`), computed bit by bit, no table.

### `ptable.rs`

```rust
pub const SECTOR: u64 = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeId { Mbr(u8), Gpt([u8; 16]) }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Partition { pub index: u32, pub range: Range, pub type_id: TypeId }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme { Mbr, Gpt }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table { pub scheme: Scheme, pub partitions: Vec<Partition> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opaque { TooSmall, NoSignature, BadGpt, OutOfImage, Overlap }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Layout { Table(Table), Opaque(Opaque) }

pub fn read_layout<R: ReadAt + ?Sized>(src: &R, image_size: u64)
    -> Result<Layout, R::Error>;

// The pure parts, public so the harnesses and tests can reach them:
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MbrEntry { pub slot: u32, pub type_id: u8, pub start_lba: u64, pub sectors: u64 }
pub fn mbr_entries(sector0: &[u8; 512]) -> Option<[Option<MbrEntry>; 4]>;
pub fn gpt_geometry(sector1: &[u8; 512], image_size: u64) -> Option<GptGeometry>;
pub fn gpt_entry(entry: &[u8], index: u32) -> Option<Option<Partition>>;
pub fn validate(scheme: Scheme, parts: Vec<Partition>, image_size: u64) -> Layout;

pub struct GptGeometry {
    pub header_size: u32, pub header_crc: u32,
    pub entries_off: u64, pub entries_len: u64,   // bytes
    pub entry_count: u32, pub entry_size: u32, pub entries_crc: u32,
}
```

**Table invariant.** For `Layout::Table(t)`: the ranges of `t.partitions`, in order, are
canonical; every offset is at least 512; every end is at most `image_size`; every offset and
length is a multiple of 512.

**`read_layout`, in order:**

1. `image_size < 1024` or `image_size > MAX_OFFSET`: `Opaque(TooSmall)`.
2. Read sector 0. `mbr_entries` returns `None` (bytes 510, 511 are not `55 AA`):
   `Opaque(NoSignature)`.
3. An entry of type `0xEE` exists: GPT, steps 5 to 8. The other MBR entries are ignored.
4. Otherwise MBR: each entry becomes
   `Partition { index, range: (start * 512, count * 512), type_id: Mbr(type) }`, then
   `validate(Mbr, ..)`. Extended partitions (types `0x05`, `0x0F`, `0x85`) are ordinary
   partitions here; they are written in full.
5. Read 512 bytes at offset 512. `gpt_geometry` returns `None`: `Opaque(BadGpt)`.
6. `crc32` of the first `header_size` header bytes, with bytes 16 to 19 set to zero, differs
   from `header_crc`: `Opaque(BadGpt)`.
7. Read `entries_len` bytes at `entries_off`. Their `crc32` differs from `entries_crc`:
   `Opaque(BadGpt)`.
8. Each `entry_size` slice goes through `gpt_entry(slice, i + 1)`. `None`:
   `Opaque(BadGpt)`. `Some(None)`: unused, skip. Then `validate(Gpt, ..)`.

A read error from `src` is returned as `Err`.

**`mbr_entries`:** the four 16-byte entries at offset 446. Type is byte 4, start LBA is the
little-endian `u32` at byte 8, sector count the little-endian `u32` at byte 12. An entry
with type 0 or count 0 is `None`. `slot` is the position plus 1. The result is a fixed array
so that Kani can check the function.

**`gpt_geometry`** returns `None` unless all hold (integers little-endian):

| Offset | Field | Condition |
|---|---|---|
| 0 | signature, 8 bytes | equals `EFI PART` |
| 12 | header size, `u32` | 92 to 512 |
| 16 | header CRC, `u32` | none |
| 24 | own LBA, `u64` | equals 1 |
| 72 | entries LBA, `u64` | at least 2 |
| 80 | entry count, `u32` | 1 to 1024 |
| 84 | entry size, `u32` | 128, 256 or 512 |
| 88 | entries CRC, `u32` | none |

and `entries_lba * 512 + entry_count * entry_size <= image_size`, with checked arithmetic.

**`gpt_entry`:** `None` when the slice is shorter than 128 bytes. `Some(None)` when the 16
type bytes are all zero. Otherwise first LBA is the `u64` at 32 and last LBA (inclusive) the
`u64` at 40; `None` when `first > last` or `(last + 1) * 512` does not fit a `Range`.
`type_id` is `Gpt(the 16 bytes as stored)`.

**`validate`:** a partition with offset below 512, end above `image_size`, or an offset or
length that is not a multiple of 512, gives `Opaque(OutOfImage)`. Sort by offset. Not canonical (`range::is_canonical` on the ranges)
gives `Opaque(Overlap)`. Otherwise `Table`. No partitions at all is a valid, empty `Table`.
`validate` is the only code that builds a `Table`, and its last step is the invariant test
itself, so the invariant holds by construction.

## Proof obligations

**Checked** (Kani):

| Harness | Input | Asserts | Cover |
|---|---|---|---|
| `check_mbr_entries` | symbolic `[u8; 512]` | no panic; `None` exactly when bytes 510, 511 are not `55 AA`; every `Some` entry has `type_id != 0`, `sectors > 0`, `slot` from 1 to 4, and `Range::new(start_lba * 512, sectors * 512)` is `Some` | two `Some` entries |
| `check_gpt_geometry` | symbolic `[u8; 512]`, symbolic `image_size` | `Some(g)` implies `g.entries_off + g.entries_len <= image_size` and `g.entries_len <= 1024 * 512` | a `Some` |
| `check_gpt_entry` | symbolic `[u8; 128]` | no panic; `Some(Some(p))` implies `p.range.off() % 512 == 0` and `p.range.len() >= 512` | a `Some(Some(_))` |

`read_layout` and `validate` build vectors and are covered by the tests below, not by Kani.

## Tests

`tests/common/mod.rs` builds images in memory:
`mbr_image(parts: &[(u8, u32, u32)], sectors: u64) -> Vec<u8>` and
`gpt_image(parts: &[(u64, u64)], sectors: u64) -> Vec<u8>` (protective MBR, header with both
CRCs, 128 entries of 128 bytes at LBA 2).

`tests/ptable.rs`:

- `crc32(b"123456789") == 0xCBF43926`.
- MBR with two partitions gives a `Table` in offset order, also when slot 1 lies after slot 2.
- MBR partition past the image end gives `Opaque(OutOfImage)`; two overlapping give
  `Opaque(Overlap)`; no signature gives `Opaque(NoSignature)`.
- GPT with two partitions gives a `Table` with `Scheme::Gpt`.
- GPT with one header byte flipped gives `Opaque(BadGpt)`; same for one entry byte flipped.
- A 600-byte image gives `Opaque(TooSmall)`.
- Property test, 256 cases: 4096 random bytes never make `read_layout` panic, and a `Table`
  result satisfies the table invariant.
- Property test, 256 cases: `validate` on up to 4 random partitions (offsets and lengths
  below 64 sectors, some misaligned) returns a `Table` exactly when the brute-force invariant
  test passes on the sorted input.

## Done when

- [ ] `cargo kani -p sdetch-core` reports the three new harnesses SUCCESSFUL, covers SATISFIED.
- [ ] `cargo test -p sdetch-core` passes.
- [ ] `scripts/verify.sh` exits 0.
