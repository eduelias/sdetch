//! MBR and GPT partition tables, validated. Anything doubtful is `Opaque`, and an opaque
//! image is written in full.

use crate::crc32::crc32;
use crate::range::{MAX_OFFSET, Range, is_canonical};
use crate::source::ReadAt;

pub const SECTOR: u64 = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeId {
    Mbr(u8),
    Gpt([u8; 16]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Partition {
    pub index: u32,
    pub range: Range,
    pub type_id: TypeId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Mbr,
    Gpt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub scheme: Scheme,
    pub partitions: Vec<Partition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opaque {
    TooSmall,
    NoSignature,
    BadGpt,
    OutOfImage,
    Overlap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Layout {
    Table(Table),
    Opaque(Opaque),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MbrEntry {
    pub slot: u32,
    pub type_id: u8,
    pub start_lba: u64,
    pub sectors: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GptGeometry {
    pub header_size: u32,
    pub header_crc: u32,
    /// Bytes.
    pub entries_off: u64,
    pub entries_len: u64,
    pub entry_count: u32,
    pub entry_size: u32,
    pub entries_crc: u32,
}

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*b.get(off..)?.first_chunk::<4>()?))
}

fn u64_at(b: &[u8], off: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*b.get(off..)?.first_chunk::<8>()?))
}

pub fn read_layout<R: ReadAt + ?Sized>(src: &R, image_size: u64) -> Result<Layout, R::Error> {
    if !(1024..=MAX_OFFSET).contains(&image_size) {
        return Ok(Layout::Opaque(Opaque::TooSmall));
    }
    let mut sector0 = [0u8; 512];
    src.read_exact_at(&mut sector0, 0)?;
    let Some(entries) = mbr_entries(&sector0) else {
        return Ok(Layout::Opaque(Opaque::NoSignature));
    };
    let protective = entries.iter().flatten().any(|e| e.type_id == 0xEE);
    if !protective {
        let mut parts = Vec::new();
        for e in entries.iter().flatten() {
            let off = e.start_lba.saturating_mul(SECTOR);
            let len = e.sectors.saturating_mul(SECTOR);
            // Cannot fail: a 32-bit sector count times 512 stays far below MAX_OFFSET.
            let Some(range) = Range::new(off, len) else {
                return Ok(Layout::Opaque(Opaque::OutOfImage));
            };
            parts.push(Partition {
                index: e.slot,
                range,
                type_id: TypeId::Mbr(e.type_id),
            });
        }
        return Ok(validate(Scheme::Mbr, parts, image_size));
    }

    let mut sector1 = [0u8; 512];
    src.read_exact_at(&mut sector1, SECTOR)?;
    let bad = Ok(Layout::Opaque(Opaque::BadGpt));
    let Some(g) = gpt_geometry(&sector1, image_size) else {
        return bad;
    };
    let mut header = sector1;
    if let Some(crc_field) = header.get_mut(16..20) {
        crc_field.fill(0);
    }
    let header_len = g.header_size as usize;
    match header.get(..header_len) {
        Some(h) if crc32(h) == g.header_crc => {}
        _ => return bad,
    }
    let Ok(entries_len) = usize::try_from(g.entries_len) else {
        return bad;
    };
    let mut raw = vec![0u8; entries_len];
    src.read_exact_at(&mut raw, g.entries_off)?;
    if crc32(&raw) != g.entries_crc {
        return bad;
    }
    let mut parts = Vec::new();
    for (i, slice) in raw.chunks_exact(g.entry_size as usize).enumerate() {
        let index = u32::try_from(i).unwrap_or(u32::MAX).saturating_add(1);
        match gpt_entry(slice, index) {
            None => return bad,
            Some(None) => {}
            Some(Some(p)) => parts.push(p),
        }
    }
    Ok(validate(Scheme::Gpt, parts, image_size))
}

pub fn mbr_entries(sector0: &[u8; 512]) -> Option<[Option<MbrEntry>; 4]> {
    if !matches!(sector0.get(510..512), Some([0x55, 0xAA])) {
        return None;
    }
    Some([
        mbr_entry(sector0, 446, 1),
        mbr_entry(sector0, 462, 2),
        mbr_entry(sector0, 478, 3),
        mbr_entry(sector0, 494, 4),
    ])
}

fn mbr_entry(sector0: &[u8; 512], base: usize, slot: u32) -> Option<MbrEntry> {
    let type_id = *sector0.get(base.saturating_add(4))?;
    let start_lba = u64::from(u32_at(sector0, base.saturating_add(8))?);
    let sectors = u64::from(u32_at(sector0, base.saturating_add(12))?);
    if type_id == 0 || sectors == 0 {
        return None;
    }
    Some(MbrEntry {
        slot,
        type_id,
        start_lba,
        sectors,
    })
}

pub fn gpt_geometry(sector1: &[u8; 512], image_size: u64) -> Option<GptGeometry> {
    if sector1.get(0..8)? != b"EFI PART" {
        return None;
    }
    let header_size = u32_at(sector1, 12)?;
    let header_crc = u32_at(sector1, 16)?;
    let own_lba = u64_at(sector1, 24)?;
    let entries_lba = u64_at(sector1, 72)?;
    let entry_count = u32_at(sector1, 80)?;
    let entry_size = u32_at(sector1, 84)?;
    let entries_crc = u32_at(sector1, 88)?;
    if !(92..=512).contains(&header_size)
        || own_lba != 1
        || entries_lba < 2
        || !(1..=1024).contains(&entry_count)
        || !matches!(entry_size, 128 | 256 | 512)
    {
        return None;
    }
    let entries_off = entries_lba.checked_mul(SECTOR)?;
    let entries_len = u64::from(entry_count).checked_mul(u64::from(entry_size))?;
    if entries_off.checked_add(entries_len)? > image_size {
        return None;
    }
    Some(GptGeometry {
        header_size,
        header_crc,
        entries_off,
        entries_len,
        entry_count,
        entry_size,
        entries_crc,
    })
}

pub fn gpt_entry(entry: &[u8], index: u32) -> Option<Option<Partition>> {
    let type_bytes = *entry.get(..16)?.first_chunk::<16>()?;
    let first = u64_at(entry, 32)?;
    let last = u64_at(entry, 40)?;
    if type_bytes == [0; 16] {
        return Some(None);
    }
    if first > last {
        return None;
    }
    let off = first.checked_mul(SECTOR)?;
    let end = last.checked_add(1)?.checked_mul(SECTOR)?;
    // `first <= last`, so `end > off`.
    let range = Range::new(off, end.checked_sub(off)?)?;
    Some(Some(Partition {
        index,
        range,
        type_id: TypeId::Gpt(type_bytes),
    }))
}

pub fn validate(scheme: Scheme, mut parts: Vec<Partition>, image_size: u64) -> Layout {
    let bad_place = parts.iter().any(|p| {
        let r = p.range;
        r.off() < SECTOR || r.end() > image_size || r.off() % SECTOR != 0 || r.len() % SECTOR != 0
    });
    if bad_place {
        return Layout::Opaque(Opaque::OutOfImage);
    }
    parts.sort_by_key(|p| p.range.off());
    let ranges: Vec<Range> = parts.iter().map(|p| p.range).collect();
    if !is_canonical(&ranges) {
        return Layout::Opaque(Opaque::Overlap);
    }
    Layout::Table(Table {
        scheme,
        partitions: parts,
    })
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

    fn check_entry(e: Option<MbrEntry>) {
        if let Some(e) = e {
            assert!(e.type_id != 0 && e.sectors > 0);
            assert!((1..=4).contains(&e.slot));
            assert!(Range::new(e.start_lba * 512, e.sectors * 512).is_some());
        }
    }

    #[kani::proof]
    fn check_mbr_entries() {
        let sector: [u8; 512] = kani::any();
        let r = mbr_entries(&sector);
        assert_eq!(r.is_none(), !(sector[510] == 0x55 && sector[511] == 0xAA));
        if let Some(es) = r {
            check_entry(es[0]);
            check_entry(es[1]);
            check_entry(es[2]);
            check_entry(es[3]);
            kani::cover!(es[0].is_some() && es[1].is_some());
        }
    }

    #[kani::proof]
    fn check_gpt_geometry() {
        let sector: [u8; 512] = kani::any();
        let image_size: u64 = kani::any();
        let g = gpt_geometry(&sector, image_size);
        if let Some(g) = g {
            assert!(g.entries_off + g.entries_len <= image_size);
            assert!(g.entries_len <= 1024 * 512);
        }
        kani::cover!(g.is_some());
    }

    #[kani::proof]
    fn check_gpt_entry() {
        let entry: [u8; 128] = kani::any();
        let r = gpt_entry(&entry, 1);
        if let Some(Some(p)) = &r {
            assert!(p.range.off() % 512 == 0 && p.range.len() >= 512);
        }
        kani::cover!(matches!(r, Some(Some(_))));
    }
}
