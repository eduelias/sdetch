mod common;

use common::{gpt_image, mbr_image};
use proptest::prelude::*;
use sdetch_core::crc32::crc32;
use sdetch_core::ptable::{
    Layout, Opaque, Partition, Scheme, Table, TypeId, read_layout, validate,
};
use sdetch_core::range::{Range, is_canonical};

fn layout(img: &[u8]) -> Layout {
    read_layout(img, img.len() as u64).unwrap()
}

fn table(img: &[u8]) -> Table {
    match layout(img) {
        Layout::Table(t) => t,
        other => panic!("expected a table, got {other:?}"),
    }
}

fn spans(t: &Table) -> Vec<(u64, u64)> {
    t.partitions
        .iter()
        .map(|p| (p.range.off(), p.range.len()))
        .collect()
}

#[test]
fn crc32_check_value() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn mbr_two_partitions_in_offset_order() {
    let img = mbr_image(&[(0x83, 2048, 100), (0x0C, 64, 100)], 4096);
    let t = table(&img);
    assert_eq!(t.scheme, Scheme::Mbr);
    assert_eq!(
        spans(&t),
        vec![(64 * 512, 100 * 512), (2048 * 512, 100 * 512)]
    );
    assert_eq!(t.partitions[0].index, 2);
    assert_eq!(t.partitions[0].type_id, TypeId::Mbr(0x0C));
}

#[test]
fn mbr_past_the_end_is_out_of_image() {
    let img = mbr_image(&[(0x83, 2048, 5000)], 4096);
    assert_eq!(layout(&img), Layout::Opaque(Opaque::OutOfImage));
}

#[test]
fn mbr_overlap() {
    let img = mbr_image(&[(0x83, 100, 100), (0x83, 150, 100)], 4096);
    assert_eq!(layout(&img), Layout::Opaque(Opaque::Overlap));
}

#[test]
fn mbr_without_signature() {
    let mut img = mbr_image(&[(0x83, 100, 100)], 4096);
    img[511] = 0;
    assert_eq!(layout(&img), Layout::Opaque(Opaque::NoSignature));
}

#[test]
fn gpt_two_partitions() {
    let img = gpt_image(&[(34, 99), (100, 199)], 512);
    let t = table(&img);
    assert_eq!(t.scheme, Scheme::Gpt);
    assert_eq!(
        spans(&t),
        vec![(34 * 512, 66 * 512), (100 * 512, 100 * 512)]
    );
    assert_eq!(t.partitions[1].index, 2);
}

#[test]
fn gpt_flipped_header_byte() {
    let mut img = gpt_image(&[(34, 99)], 512);
    img[512 + 40] ^= 1;
    assert_eq!(layout(&img), Layout::Opaque(Opaque::BadGpt));
}

#[test]
fn gpt_flipped_entry_byte() {
    let mut img = gpt_image(&[(34, 99)], 512);
    img[1024 + 40] ^= 1;
    assert_eq!(layout(&img), Layout::Opaque(Opaque::BadGpt));
}

#[test]
fn tiny_image() {
    let img = vec![0u8; 600];
    assert_eq!(layout(&img), Layout::Opaque(Opaque::TooSmall));
}

fn invariant(t: &Table, size: u64) -> bool {
    let rs: Vec<Range> = t.partitions.iter().map(|p| p.range).collect();
    is_canonical(&rs)
        && rs
            .iter()
            .all(|r| r.off() >= 512 && r.end() <= size && r.off() % 512 == 0 && r.len() % 512 == 0)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn random_bytes_never_panic(mut bytes in prop::collection::vec(any::<u8>(), 4096)) {
        // Half the cases get a valid signature so the parsers go further.
        if bytes[0] & 1 == 1 {
            bytes[510] = 0x55;
            bytes[511] = 0xAA;
        }
        if let Layout::Table(t) = layout(&bytes) {
            prop_assert!(invariant(&t, 4096));
        }
    }

    #[test]
    fn validate_matches_brute_force(
        raw in prop::collection::vec((0u64..64, 0u64..64, 0u64..512, 0u64..512, any::<bool>()), 0..5)
    ) {
        let size = 64 * 512;
        let parts: Vec<Partition> = raw
            .iter()
            .enumerate()
            .map(|(i, &(off, len, moff, mlen, skew))| {
                let (a, b) = if skew { (moff % 8, mlen % 8) } else { (0, 0) };
                Partition {
                    index: i as u32 + 1,
                    range: Range::new(off * 512 + a, len * 512 + b).unwrap(),
                    type_id: TypeId::Mbr(0x83),
                }
            })
            .collect();
        let mut sorted: Vec<Range> = parts.iter().map(|p| p.range).collect();
        sorted.sort_by_key(|r| r.off());
        let ok = is_canonical(&sorted)
            && sorted.iter().all(|r| {
                r.off() >= 512 && r.end() <= size && r.off() % 512 == 0 && r.len() % 512 == 0
            });
        let got = validate(Scheme::Mbr, parts, size);
        prop_assert_eq!(matches!(got, Layout::Table(_)), ok);
    }
}
