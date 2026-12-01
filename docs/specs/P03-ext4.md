# P03: ext4 used blocks

- **Needs:** P01, P02 (`source.rs`, `tests/common/`)
- **Evidence:** proved, checked, tested
- **PORT:** `src/ext4.rs`

## Outcome

`sdetch-core` tells which bytes of an ext2/3/4 filesystem hold data, from the filesystem's
own block bitmaps. Every doubt makes the answer bigger, never smaller: a group that does not
add up is reported as fully used, an unsupported filesystem as fully used.

## Files

| File | Action |
|---|---|
| `crates/sdetch-core/src/ext4.rs` | create |
| `crates/sdetch-core/src/lib.rs` | modify: `pub mod ext4;` |
| `crates/sdetch-core/tests/common/tools.rs` | create: tool lookup (see ground rules) |
| `crates/sdetch-core/tests/common/mod.rs` | modify: `pub mod tools;` |
| `crates/sdetch-core/tests/ext4_e2fsprogs.rs` | create |
| `proofs/Sdetch/Proofs.lean` | modify: prove `bitRuns_exact`, `bitRuns_canonical` |
| `docs/specs/README.md` | modify: status of P03 |

## Contract

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullReason {
    BadBlockSize, LargerThanPartition, BadBlocksPerGroup, BadFirstDataBlock,
    MetaBg, SparseSuper2, Bigalloc, TooManyGroups, BadDescriptorSize, Arithmetic,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsedMap {
    pub block_size: u64,
    pub blocks: u64,
    pub used_blocks: u64,
    /// Used bytes, relative to the start of the filesystem. Canonical, inside `[0, len)`.
    pub ranges: Vec<Range>,
    pub mismatched_groups: u32,
    /// Set when the whole partition is reported as used.
    pub full: Option<FullReason>,
}

/// `None` when the partition holds no ext2/3/4 superblock.
pub fn used_map<R: ReadAt + ?Sized>(src: &R, part: Range)
    -> Result<Option<UsedMap>, R::Error>;

pub struct Geometry {
    pub block_size: u64, pub blocks: u64, pub first_data_block: u64,
    pub blocks_per_group: u64, pub groups: u64, pub desc_size: u64, pub is64: bool,
    pub sparse_super: bool, pub gdt_blocks: u64, pub reserved_gdt: u64,
    pub itable_blocks: u64,
}

pub fn geometry(sb: &[u8; 1024], part_len: u64) -> Result<Geometry, FullReason>;
pub fn bit_runs(used: &[bool]) -> Vec<Range>;     // model `bitRuns`

/// One step of `bit_runs` (model `runsFrom`): bit `i` is `bit`, `cur` is the run being
/// extended. Returns the new `cur` and the run that just ended, if any.
pub fn run_step(i: u64, cur: Option<Range>, bit: bool) -> (Option<Range>, Option<Range>);
```

`bit_runs` is a loop over `run_step` that collects the emitted runs, plus the last `cur`.

Behaviour is the port source's `map`, with these changes and no others:

| # | Change |
|---|---|
| C1 | Reads go through `ReadAt`; the filesystem is `part` (offset and length in `src`). `part.len() < 2048` gives `Ok(None)`. |
| C2 | Superblock decoding and every check on it move into `geometry`, in the order of the list below. Every sum, product, shift and subtraction in the module is a `checked_*` call; `None` gives `FullReason::Arithmetic` (after `geometry` succeeded, the same full map as C7). One exception, kept from the port source: the per-group free-count comparison uses a saturating subtraction, so a descriptor that claims more free blocks than its group holds marks that one group as mismatched, not the whole partition. |
| C3 | New checks, absent from the port source: `BadBlockSize` (the port returns an error there), `BadFirstDataBlock`, `BadDescriptorSize`, `TooManyGroups`. |
| C4 | In a group flagged `BLOCK_UNINIT`, each metadata extent of each descriptor (block bitmap, inode bitmap, inode table) is first intersected with the group's block range, and only the intersection is marked. Same result as the port source, without looping over blocks outside the group. |
| C5 | A descriptor whose block-bitmap block number is not below `blocks`: do not read it; count the group as mismatched (fully used). |
| C6 | The per-group scan for runs is `bit_runs`. Its ranges are in blocks relative to the group; the caller adds the group start, multiplies by the block size and joins a run to the previous range when they touch (the port source's `push`). |
| C7 | When `geometry` returns `Err(reason)`, the map is `UsedMap { block_size: 0, blocks: 0, used_blocks: 0, ranges: [Range(0, part.len())], mismatched_groups: 0, full: Some(reason) }`. |

**`geometry` returns the first of these that applies, else `Ok`:**

1. `log_block_size > 6`: `BadBlockSize`.
2. `first_data_block > 1`, or `blocks <= first_data_block`: `BadFirstDataBlock`.
3. `blocks * block_size > part_len`: `LargerThanPartition`.
4. `blocks_per_group == 0` or `> block_size * 8`: `BadBlocksPerGroup`.
5. incompat flag `META_BG`: `MetaBg`.
6. compat flag `SPARSE_SUPER2`: `SparseSuper2`.
7. ro-compat flag `BIGALLOC`: `Bigalloc`.
8. `desc_size` (32 without the 64-bit flag; with it, the superblock field, at least 32):
   `> 1024`, `> block_size`, or below 64 with the 64-bit flag: `BadDescriptorSize`.
9. `groups > 65536`: `TooManyGroups`.

A `checked_*` call that returns `None` anywhere gives `Arithmetic`.

Everything else stays: the feature flags treated as unsupported, the superblock-backup rule
(`has_super`), the free-count comparison per group, the leading
`[0, first_data_block * block_size)` range.

## Proof obligations

**Proved** (Lean): `bitRuns_exact`, `bitRuns_canonical`.

**Checked** (Kani):

| Harness | Input | Asserts | Cover |
|---|---|---|---|
| `check_run_step` | symbolic `i < MAX_OFFSET`, `cur`, `bit`; assumes `cur` is `None` or a non-empty range ending at `i` | `bit`: no range is emitted and the new `cur` is `Some(c)` with `c.end() == i + 1`, and `c.off()` is the old `cur`'s offset, or `i` when there was none. `!bit`: the old `cur` is emitted unchanged and the new `cur` is `None` | `bit` with `cur` already `Some` |
| `check_geometry` | symbolic `[u8; 1024]`, symbolic `part_len <= MAX_OFFSET` | no panic; `Ok(g)` implies: `g.block_size` is `1024 << k` for a `k <= 6`, `g.blocks * g.block_size <= part_len`, `1 <= g.groups <= 65536`, `32 <= g.desc_size <= 1024`, `g.first_data_block <= 1` | an `Ok` with `is64` |

## Tests

`tests/ext4_e2fsprogs.rs` needs `mke2fs`, `debugfs`, `e2fsck` and `dumpe2fs` (tool lookup
and skip rule in the ground rules). For each row it makes a 64 MiB file, formats it, writes
three files into it with `debugfs -w` (1 byte, 70 000 bytes, 5 MiB; contents from a fixed
linear congruential generator), and deletes the second:

| Case | `mke2fs` arguments |
|---|---|
| default 4K | `-t ext4 -b 4096` |
| default 1K | `-t ext4 -b 1024` |
| no flex_bg | `-t ext4 -b 4096 -O ^flex_bg` |
| 32-bit | `-t ext4 -b 4096 -O ^64bit` |
| no checksums | `-t ext4 -b 4096 -O ^metadata_csum,^uninit_bg` |
| ext2 | `-t ext2 -b 1024` |

Assertions per case:

1. `used_map` returns `Some`, `full == None`, `mismatched_groups == 0`.
2. `used_blocks == blocks - free`, with `free` from the `Free blocks:` line of `dumpe2fs -h`.
3. Copy only `ranges` into a new file of the same size filled with `0xA5`. `e2fsck -fn` on
   it exits 0, and `debugfs -R "cat <name>"` returns the two remaining files byte for byte.
4. At least one whole block of the `0xA5` file is untouched (the map did skip something).

Robustness, on the "default 4K" image: flip one byte at a pseudo-random offset in the first
8192 bytes, 2000 times (restore after each). `used_map` never panics; its `ranges` are
canonical and end at or before the partition length.

Unit tests in `ext4.rs`: a zero superblock gives `Ok(None)`; `bit_runs` on the two
`#guard` examples of `Examples.lean`; a property test (`proptest`, 256 cases, up to 64
bools) that `bit_runs` is canonical and covers exactly the set bits.

## Done when

- [ ] `scripts/check-proofs.sh bitRuns_exact bitRuns_canonical` exits 0.
- [ ] `cargo kani -p sdetch-core` reports the two new harnesses SUCCESSFUL, covers SATISFIED.
- [ ] `SDETCH_REQUIRE_TOOLS=1 cargo test -p sdetch-core` passes.
- [ ] `scripts/verify.sh` exits 0.
