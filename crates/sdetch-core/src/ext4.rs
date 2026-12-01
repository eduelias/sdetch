//! Which bytes of an ext2/3/4 filesystem hold data, from its own block bitmaps.
//!
//! Blocks the filesystem marks free need not be written. The image file's holes are not
//! used for this, because a sparse-aware copy can turn written zeros (zeroed inode tables)
//! into holes.
//!
//! Every block group is checked against the free count in its group descriptor. When the
//! computed used count disagrees, the whole group is treated as used; when the filesystem
//! uses a feature this reader does not handle, the whole partition is. Errors make the
//! answer bigger, never smaller.

use crate::range::Range;
use crate::source::ReadAt;

const MAGIC: u16 = 0xEF53;
const COMPAT_RESIZE_INODE: u32 = 0x10;
const COMPAT_SPARSE_SUPER2: u32 = 0x200;
const INCOMPAT_META_BG: u32 = 0x10;
const INCOMPAT_64BIT: u32 = 0x80;
const RO_COMPAT_SPARSE_SUPER: u32 = 0x1;
const RO_COMPAT_BIGALLOC: u32 = 0x200;
const BG_BLOCK_UNINIT: u16 = 0x2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullReason {
    BadBlockSize,
    LargerThanPartition,
    BadBlocksPerGroup,
    BadFirstDataBlock,
    MetaBg,
    SparseSuper2,
    Bigalloc,
    TooManyGroups,
    BadDescriptorSize,
    Arithmetic,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsedMap {
    pub block_size: u64,
    pub blocks: u64,
    pub used_blocks: u64,
    /// Used bytes, relative to the start of the filesystem. Canonical, inside `[0, len)`.
    pub ranges: Vec<Range>,
    /// Groups whose computed used count did not match their descriptor (reported in full).
    pub mismatched_groups: u32,
    /// Set when the whole partition is reported as used.
    pub full: Option<FullReason>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub block_size: u64,
    pub blocks: u64,
    pub first_data_block: u64,
    pub blocks_per_group: u64,
    pub groups: u64,
    pub desc_size: u64,
    pub is64: bool,
    pub sparse_super: bool,
    pub gdt_blocks: u64,
    pub reserved_gdt: u64,
    pub itable_blocks: u64,
}

/// Why the scan stopped: the map must be the full partition, or a read failed.
enum Stop<E> {
    Full(FullReason),
    Read(E),
}

/// The result of a `checked_*` call; `None` reports the whole partition as used.
fn ar<T, E>(x: Option<T>) -> Result<T, Stop<E>> {
    x.ok_or(Stop::Full(FullReason::Arithmetic))
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*b.get(o..)?.first_chunk::<2>()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*b.get(o..)?.first_chunk::<4>()?))
}

fn is_power_of(mut n: u64, b: u64) -> bool {
    if n == 0 || b < 2 {
        return false;
    }
    while n.checked_rem(b) == Some(0) {
        n = n.checked_div(b).unwrap_or(0);
    }
    n == 1
}

/// Decode the superblock and run every check on it.
pub fn geometry(sb: &[u8; 1024], part_len: u64) -> Result<Geometry, FullReason> {
    geometry_checked(sb, part_len).unwrap_or(Err(FullReason::Arithmetic))
}

/// `None` when a `checked_*` call fails.
fn geometry_checked(sb: &[u8; 1024], part_len: u64) -> Option<Result<Geometry, FullReason>> {
    let log_block_size = u32_at(sb, 0x18)?;
    if log_block_size > 6 {
        return Some(Err(FullReason::BadBlockSize));
    }
    let block_size = 1024u64.checked_shl(log_block_size)?;
    let first_data_block = u64::from(u32_at(sb, 0x14)?);
    let blocks_per_group = u64::from(u32_at(sb, 0x20)?);
    let inodes_per_group = u64::from(u32_at(sb, 0x28)?);
    let inode_size = u64::from(u16_at(sb, 0x58)?);
    let compat = u32_at(sb, 0x5C)?;
    let incompat = u32_at(sb, 0x60)?;
    let ro_compat = u32_at(sb, 0x64)?;
    let reserved_gdt = if compat & COMPAT_RESIZE_INODE != 0 {
        u64::from(u16_at(sb, 0xCE)?)
    } else {
        0
    };
    let is64 = incompat & INCOMPAT_64BIT != 0;
    let blocks_lo = u64::from(u32_at(sb, 0x4)?);
    let blocks = if is64 {
        blocks_lo | u64::from(u32_at(sb, 0x150)?).checked_shl(32)?
    } else {
        blocks_lo
    };
    let desc_size = if is64 {
        u64::from(u16_at(sb, 0xFE)?).max(32)
    } else {
        32
    };

    if first_data_block > 1 || blocks <= first_data_block {
        return Some(Err(FullReason::BadFirstDataBlock));
    }
    if blocks.checked_mul(block_size)? > part_len {
        return Some(Err(FullReason::LargerThanPartition));
    }
    if blocks_per_group == 0 || blocks_per_group > block_size.checked_mul(8)? {
        return Some(Err(FullReason::BadBlocksPerGroup));
    }
    if incompat & INCOMPAT_META_BG != 0 {
        return Some(Err(FullReason::MetaBg));
    }
    if compat & COMPAT_SPARSE_SUPER2 != 0 {
        return Some(Err(FullReason::SparseSuper2));
    }
    if ro_compat & RO_COMPAT_BIGALLOC != 0 {
        return Some(Err(FullReason::Bigalloc));
    }
    if desc_size > 1024 || desc_size > block_size || (is64 && desc_size < 64) {
        return Some(Err(FullReason::BadDescriptorSize));
    }
    let groups = blocks
        .checked_sub(first_data_block)?
        .div_ceil(blocks_per_group);
    if groups > 65536 {
        return Some(Err(FullReason::TooManyGroups));
    }
    Some(Ok(Geometry {
        block_size,
        blocks,
        first_data_block,
        blocks_per_group,
        groups,
        desc_size,
        is64,
        sparse_super: ro_compat & RO_COMPAT_SPARSE_SUPER != 0,
        gdt_blocks: groups.checked_mul(desc_size)?.div_ceil(block_size),
        reserved_gdt,
        itable_blocks: inodes_per_group
            .checked_mul(inode_size)?
            .div_ceil(block_size),
    }))
}

/// One step of `bit_runs` (model `runsFrom`): bit `i` is `bit`, `cur` is the run being
/// extended. Returns the new `cur` and the run that just ended, if any.
pub fn run_step(i: u64, cur: Option<Range>, bit: bool) -> (Option<Range>, Option<Range>) {
    if !bit {
        return (None, cur);
    }
    let (off, len) = match cur {
        Some(r) => (r.off(), r.len()),
        None => (i, 0),
    };
    // `Range::new` cannot fail for an index below MAX_OFFSET, which a slice index always is.
    (len.checked_add(1).and_then(|n| Range::new(off, n)), None)
}

/// Runs of `true`, as ranges of indexes. Model `bitRuns`.
pub fn bit_runs(used: &[bool]) -> Vec<Range> {
    let mut out = Vec::new();
    let mut cur = None;
    for (i, &bit) in (0u64..).zip(used) {
        let (next, ended) = run_step(i, cur, bit);
        out.extend(ended);
        cur = next;
    }
    out.extend(cur);
    out
}

struct Desc {
    block_bitmap: u64,
    inode_bitmap: u64,
    inode_table: u64,
    free: u64,
    flags: u16,
}

fn desc(d: &[u8], is64: bool) -> Option<Desc> {
    let hi = |o: usize| -> Option<u64> {
        if is64 {
            u64::from(u32_at(d, o)?).checked_shl(32)
        } else {
            Some(0)
        }
    };
    let free_hi = if is64 {
        u64::from(u16_at(d, 0x2C)?).checked_shl(16)?
    } else {
        0
    };
    Some(Desc {
        block_bitmap: u64::from(u32_at(d, 0x0)?) | hi(0x20)?,
        inode_bitmap: u64::from(u32_at(d, 0x4)?) | hi(0x24)?,
        inode_table: u64::from(u32_at(d, 0x8)?) | hi(0x28)?,
        free: u64::from(u16_at(d, 0xC)?) | free_hi,
        flags: u16_at(d, 0x12)?,
    })
}

/// Mark the blocks of `[start, start + count)` that lie in the group `[gstart, gstart + n)`,
/// where `n` is `used.len()`.
fn mark(used: &mut [bool], gstart: u64, start: u64, count: u64) -> Option<()> {
    let n = u64::try_from(used.len()).ok()?;
    let lo = start.max(gstart);
    let hi = start.checked_add(count)?.min(gstart.checked_add(n)?);
    if lo < hi {
        let a = usize::try_from(lo.checked_sub(gstart)?).ok()?;
        let b = usize::try_from(hi.checked_sub(gstart)?).ok()?;
        used.get_mut(a..b)?.fill(true);
    }
    Some(())
}

/// `None` when the partition holds no ext2/3/4 superblock.
pub fn used_map<R: ReadAt + ?Sized>(src: &R, part: Range) -> Result<Option<UsedMap>, R::Error> {
    if part.len() < 2048 {
        return Ok(None);
    }
    let mut sb = [0u8; 1024];
    src.read_exact_at(&mut sb, part.off().saturating_add(1024))?;
    if u16_at(&sb, 0x38) != Some(MAGIC) {
        return Ok(None);
    }
    let scanned = match geometry(&sb, part.len()) {
        Ok(g) => scan(src, part, &g),
        Err(reason) => Err(Stop::Full(reason)),
    };
    match scanned {
        Ok(map) => Ok(Some(map)),
        Err(Stop::Read(e)) => Err(e),
        Err(Stop::Full(reason)) => Ok(Some(UsedMap {
            block_size: 0,
            blocks: 0,
            used_blocks: 0,
            ranges: Range::new(0, part.len()).into_iter().collect(),
            mismatched_groups: 0,
            full: Some(reason),
        })),
    }
}

fn scan<R: ReadAt + ?Sized>(src: &R, part: Range, g: &Geometry) -> Result<UsedMap, Stop<R::Error>> {
    let bs = g.block_size;
    let read = |buf: &mut [u8], block: u64| -> Result<(), Stop<R::Error>> {
        let off = ar(block
            .checked_mul(bs)
            .and_then(|o| o.checked_add(part.off())))?;
        src.read_exact_at(buf, off).map_err(Stop::Read)
    };
    let to_usize = |x: u64| ar(usize::try_from(x).ok());

    let mut gdt = vec![0u8; to_usize(ar(g.gdt_blocks.checked_mul(bs))?)?];
    read(&mut gdt, ar(g.first_data_block.checked_add(1))?)?;
    let descs: Vec<Desc> = ar(gdt
        .chunks_exact(to_usize(g.desc_size)?)
        .take(to_usize(g.groups)?)
        .map(|d| desc(d, g.is64))
        .collect())?;

    let has_super = |group: u64| {
        !g.sparse_super
            || group <= 1
            || is_power_of(group, 3)
            || is_power_of(group, 5)
            || is_power_of(group, 7)
    };

    let mut used_blocks = 0u64;
    let mut mismatched = 0u32;
    let mut ranges: Vec<Range> = Vec::new();
    let mut bitmap = vec![0u8; to_usize(bs)?];

    for (group, d) in (0u64..).zip(&descs) {
        let gstart = ar(group
            .checked_mul(g.blocks_per_group)
            .and_then(|x| x.checked_add(g.first_data_block)))?;
        let n = g.blocks_per_group.min(ar(g.blocks.checked_sub(gstart))?);
        let mut used = vec![false; to_usize(n)?];
        let mut readable = true;
        if d.flags & BG_BLOCK_UNINIT != 0 {
            // Not on disk: the kernel computes it as the group's own superblock backup and
            // descriptor blocks, plus any bitmaps or inode table placed inside the group.
            if has_super(group) {
                let count = ar(g
                    .gdt_blocks
                    .checked_add(g.reserved_gdt)
                    .and_then(|x| x.checked_add(1)))?;
                ar(mark(&mut used, gstart, gstart, count))?;
            }
            for o in &descs {
                ar(mark(&mut used, gstart, o.block_bitmap, 1))?;
                ar(mark(&mut used, gstart, o.inode_bitmap, 1))?;
                ar(mark(&mut used, gstart, o.inode_table, g.itable_blocks))?;
            }
        } else if d.block_bitmap < g.blocks {
            read(&mut bitmap, d.block_bitmap)?;
            for (i, u) in used.iter_mut().enumerate() {
                let byte = ar(bitmap.get(i / 8))?;
                let bit = ar(u32::try_from(i % 8).ok().and_then(|s| 1u8.checked_shl(s)))?;
                *u = byte & bit != 0;
            }
        } else {
            // The descriptor points outside the filesystem: nothing to read.
            readable = false;
        }
        let count = used.iter().filter(|u| **u).count();
        if !readable || u64::try_from(count).ok() != Some(n.saturating_sub(d.free)) {
            mismatched = ar(mismatched.checked_add(1))?;
            used.fill(true);
        }
        for run in bit_runs(&used) {
            let off = ar(gstart
                .checked_add(run.off())
                .and_then(|b| b.checked_mul(bs)))?;
            let len = ar(run.len().checked_mul(bs))?;
            used_blocks = ar(used_blocks.checked_add(run.len()))?;
            // Join a run to the previous range when they touch.
            let joined = match ranges.last() {
                Some(last) if last.end() == off => {
                    ar(last.len().checked_add(len)).map(|l| (last.off(), l, true))?
                }
                _ => (off, len, false),
            };
            let range = ar(Range::new(joined.0, joined.1))?;
            if joined.2 {
                ranges.pop();
            }
            ranges.push(range);
        }
    }
    // Blocks before the first group (block 0 on 1 KiB filesystems) and the superblock area.
    if g.first_data_block > 0 {
        let lead = ar(g
            .first_data_block
            .checked_mul(bs)
            .and_then(|len| Range::new(0, len)))?;
        ranges.insert(0, lead);
        used_blocks = ar(used_blocks.checked_add(g.first_data_block))?;
    }
    Ok(UsedMap {
        block_size: bs,
        blocks: g.blocks,
        used_blocks,
        ranges,
        mismatched_groups: mismatched,
        full: None,
    })
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::*;
    use crate::range::is_canonical;
    use proptest::prelude::*;

    fn rs(pairs: &[(u64, u64)]) -> Vec<Range> {
        pairs
            .iter()
            .map(|&(off, len)| Range::new(off, len).unwrap())
            .collect()
    }

    #[test]
    fn zero_superblock_is_not_ext() {
        let img = vec![0u8; 4096];
        assert_eq!(used_map(&img[..], Range::new(0, 4096).unwrap()), Ok(None));
    }

    // The examples of proofs/Sdetch/Examples.lean, same values.
    #[test]
    fn bit_runs_examples() {
        assert_eq!(bit_runs(&[true, true, false, true]), rs(&[(0, 2), (3, 1)]));
        assert_eq!(bit_runs(&[false, false]), vec![]);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn bit_runs_canonical_and_exact(bits in prop::collection::vec(any::<bool>(), 0..=64)) {
            let runs = bit_runs(&bits);
            prop_assert!(is_canonical(&runs));
            for (i, &bit) in bits.iter().enumerate() {
                prop_assert_eq!(runs.iter().any(|r| r.contains(i as u64)), bit);
            }
            prop_assert!(runs.iter().all(|r| r.end() <= bits.len() as u64));
        }
    }
}

#[cfg(kani)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod proofs {
    use super::*;
    use crate::range::MAX_OFFSET;

    #[kani::proof]
    fn check_run_step() {
        let i: u64 = kani::any();
        let cur: Option<Range> = if kani::any() { Some(kani::any()) } else { None };
        let bit: bool = kani::any();
        kani::assume(i < MAX_OFFSET);
        kani::assume(cur.is_none_or(|r| !r.is_empty() && r.end() == i));
        let (next, ended) = run_step(i, cur, bit);
        if bit {
            assert!(ended.is_none());
            let c = next.unwrap();
            assert_eq!(c.end(), i + 1);
            assert_eq!(c.off(), cur.map_or(i, |r| r.off()));
        } else {
            assert_eq!(ended, cur);
            assert!(next.is_none());
        }
        kani::cover!(bit && cur.is_some());
    }

    #[kani::proof]
    fn check_geometry() {
        let sb: [u8; 1024] = kani::any();
        let part_len: u64 = kani::any();
        kani::assume(part_len <= MAX_OFFSET);
        let r = geometry(&sb, part_len);
        if let Ok(g) = &r {
            assert!(matches!(
                g.block_size,
                1024 | 2048 | 4096 | 8192 | 16384 | 32768 | 65536
            ));
            assert!(g.blocks * g.block_size <= part_len);
            assert!(1 <= g.groups && g.groups <= 65536);
            assert!(32 <= g.desc_size && g.desc_size <= 1024);
            assert!(g.first_data_block <= 1);
        }
        kani::cover!(r.is_ok_and(|g| g.is64));
    }
}
