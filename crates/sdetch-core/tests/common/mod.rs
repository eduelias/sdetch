//! Image builders for the partition table tests, and the tool lookup.
#![allow(dead_code)]

pub mod tools;

use sdetch_core::crc32::crc32;

fn put(img: &mut [u8], off: usize, bytes: &[u8]) {
    img[off..off + bytes.len()].copy_from_slice(bytes);
}

/// An MBR image of `sectors` sectors. Each part is `(type, start_lba, sector_count)`, placed
/// in slots 1, 2, ... in the order given.
pub fn mbr_image(parts: &[(u8, u32, u32)], sectors: u64) -> Vec<u8> {
    let mut img = vec![0u8; (sectors * 512) as usize];
    for (i, (t, start, count)) in parts.iter().enumerate() {
        let base = 446 + i * 16;
        img[base + 4] = *t;
        put(&mut img, base + 8, &start.to_le_bytes());
        put(&mut img, base + 12, &count.to_le_bytes());
    }
    put(&mut img, 510, &[0x55, 0xAA]);
    img
}

/// A GPT image of `sectors` sectors (at least 34). Each part is `(first_lba, last_lba)`
/// inclusive. A protective MBR, a header at LBA 1 and 128 entries of 128 bytes at LBA 2.
pub fn gpt_image(parts: &[(u64, u64)], sectors: u64) -> Vec<u8> {
    let mut img = mbr_image(
        &[(0xEE, 1, (sectors - 1).min(u32::MAX as u64) as u32)],
        sectors,
    );
    for (i, (first, last)) in parts.iter().enumerate() {
        let base = 1024 + i * 128;
        put(&mut img, base, &[0xA2; 16]);
        put(&mut img, base + 16, &[(i + 1) as u8; 16]);
        put(&mut img, base + 32, &first.to_le_bytes());
        put(&mut img, base + 40, &last.to_le_bytes());
    }
    let entries_crc = crc32(&img[1024..1024 + 128 * 128]);
    let h = 512;
    put(&mut img, h, b"EFI PART");
    put(&mut img, h + 8, &[0, 0, 1, 0]);
    put(&mut img, h + 12, &92u32.to_le_bytes());
    put(&mut img, h + 24, &1u64.to_le_bytes());
    put(&mut img, h + 32, &(sectors - 1).to_le_bytes());
    put(&mut img, h + 40, &34u64.to_le_bytes());
    put(&mut img, h + 48, &(sectors - 2).to_le_bytes());
    put(&mut img, h + 72, &2u64.to_le_bytes());
    put(&mut img, h + 80, &128u32.to_le_bytes());
    put(&mut img, h + 84, &128u32.to_le_bytes());
    put(&mut img, h + 88, &entries_crc.to_le_bytes());
    let header_crc = crc32(&img[h..h + 92]);
    put(&mut img, h + 16, &header_crc.to_le_bytes());
    img
}
