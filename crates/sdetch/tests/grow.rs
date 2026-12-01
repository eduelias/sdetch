//! `grow` on fixture images: a partition copy resized with e2fsprogs, flashed to a target
//! file and read back. Nothing is mounted and no device is opened.

mod common;

use common::tools::require_e2fsprogs;
use common::{Fixture, TempDir, ext_files, linux_image, rootfs_image};
use sdetch::Error;
use sdetch::engine::{Job, prepare, run};
use sdetch::grow::{Grown, grow, last_partition};
use sdetch::image::Image;
use sdetch::partfile::PartFile;
use sdetch::preset::rootfs;
use sdetch::profile::Profile;
use sdetch_core::crc32::crc32;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

const MIB: u64 = 1 << 20;

/// The last partition of `fx` as a copy, optionally edited by `edit`, grown for a disk of
/// `extra` bytes more than the image, and flashed to a target file. Returns the target
/// path, the disk size and what `grow` returned.
fn flash_grown(
    fx: &Fixture,
    dir: &TempDir,
    extra: u64,
    edit: impl FnOnce(&PartFile),
) -> (PathBuf, u64, Option<(u64, u64)>) {
    let image = Image::open(&fx.path).unwrap();
    let last = last_partition(&image).unwrap();
    let mut part = PartFile::extract(&image, &last).unwrap();
    edit(&part);
    let disk = fx.bytes.len() as u64 + extra;
    let grown = grow(&image, &mut part, disk).unwrap();
    let mut job = Job {
        image,
        overlays: Vec::new(),
        logical_size: None,
        full: false,
        verify: true,
        tail_wipe: true,
    };
    let sizes = grown.map(
        |Grown {
             head,
             logical_size,
             old_len,
             new_len,
         }| {
            job.overlays.push(head);
            job.logical_size = Some(logical_size);
            (old_len, new_len)
        },
    );
    if sizes.is_some() || extra == 0 {
        job.overlays.push(part.into_overlay().unwrap());
    }
    let path = dir.0.join("target.bin");
    let target = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
        .unwrap();
    target.set_len(disk).unwrap();
    let prep = prepare(&job, disk).unwrap();
    run(&job, &prep, &target, &|_| {}, &AtomicBool::new(false)).unwrap();
    (path, disk, sizes)
}

fn tool(name: &str) -> PathBuf {
    let [p] = require_e2fsprogs([name]).unwrap();
    p
}

/// Partition 2 of the target, as a file.
fn partition_file(target: &Path, fx: &Fixture, dir: &TempDir, len: u64) -> PathBuf {
    let disk = fs::read(target).unwrap();
    let off = fx.parts[1].0;
    let path = dir.0.join("part2.ext4");
    fs::write(&path, &disk[off as usize..(off + len) as usize]).unwrap();
    path
}

fn mbr_sectors(target: &Path) -> u32 {
    let disk = fs::read(target).unwrap();
    u32::from_le_bytes(disk[446 + 16 + 12..446 + 16 + 16].try_into().unwrap())
}

fn no_partition_copies_left(fx: &Fixture) {
    let left: Vec<_> = fs::read_dir(fx.path.parent().unwrap())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".sdetch-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn grows_to_target() {
    let Some(fx) = linux_image() else { return };
    require_e2fsprogs(["e2fsck", "resize2fs", "dumpe2fs", "debugfs"]).unwrap();
    let dir = TempDir::new("grow");
    let (target, _, sizes) = flash_grown(&fx, &dir, 64 * MIB, |_| {});
    let (old_len, new_len) = sizes.expect("something to grow");
    assert_eq!(old_len, fx.parts[1].1);
    assert!(new_len > old_len + 60 * MIB, "{old_len} -> {new_len}");
    assert_eq!(mbr_sectors(&target) as u64, new_len / 512);

    let part = partition_file(&target, &fx, &dir, new_len);
    let fsck = Command::new(tool("e2fsck"))
        .arg("-fn")
        .arg(&part)
        .output()
        .unwrap();
    assert!(fsck.status.success(), "{fsck:?}");
    let dump = Command::new(tool("dumpe2fs"))
        .arg("-h")
        .arg(&part)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&dump.stdout);
    let blocks: u64 = text
        .lines()
        .find_map(|l| l.strip_prefix("Block count:"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(blocks, new_len / 4096);
    for (name, data) in ext_files() {
        let out = Command::new(tool("debugfs"))
            .args(["-R", &format!("cat {name}")])
            .arg(&part)
            .output()
            .unwrap();
        assert!(out.stdout == data, "{name} differs");
    }
    no_partition_copies_left(&fx);
}

#[test]
fn nothing_to_grow() {
    let Some(fx) = linux_image() else { return };
    let image = Image::open(&fx.path).unwrap();
    let last = last_partition(&image).unwrap();
    let mut part = PartFile::extract(&image, &last).unwrap();
    let disk = fx.bytes.len() as u64 + 64 * 1024;
    assert!(grow(&image, &mut part, disk).unwrap().is_none());
}

#[test]
fn image_untouched() {
    let Some(fx) = linux_image() else { return };
    let before = fs::read(&fx.path).unwrap();
    let dir = TempDir::new("grow-untouched");
    flash_grown(&fx, &dir, 64 * MIB, |_| {});
    assert_eq!(fs::read(&fx.path).unwrap(), before);
    no_partition_copies_left(&fx);
}

#[test]
fn with_rootfs_preset() {
    let Some(fx) = rootfs_image() else { return };
    let dir = TempDir::new("grow-rootfs");
    let profile = Profile::parse("hostname = \"grown-pi\"\n").unwrap();
    let (target, _, sizes) = flash_grown(&fx, &dir, 64 * MIB, |part| {
        rootfs::apply(&profile, part).unwrap();
    });
    let (_, new_len) = sizes.expect("something to grow");
    assert_eq!(mbr_sectors(&target) as u64, new_len / 512);
    let part = partition_file(&target, &fx, &dir, new_len);
    let out = Command::new(tool("debugfs"))
        .args(["-R", "cat /etc/hostname"])
        .arg(&part)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "grown-pi\n");
    let fsck = Command::new(tool("e2fsck"))
        .arg("-fn")
        .arg(&part)
        .output()
        .unwrap();
    assert!(fsck.status.success(), "{fsck:?}");
}

/// A GPT image: protective MBR, one 1 MiB partition at sector 2048.
fn gpt_image(dir: &TempDir) -> PathBuf {
    let sectors = 4096u64;
    let mut img = vec![0u8; (sectors * 512) as usize];
    img[446 + 4] = 0xEE;
    img[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
    img[446 + 12..446 + 16].copy_from_slice(&((sectors - 1) as u32).to_le_bytes());
    img[510] = 0x55;
    img[511] = 0xAA;
    let e = 1024;
    img[e..e + 16].fill(0xA2);
    img[e + 16..e + 32].fill(1);
    img[e + 32..e + 40].copy_from_slice(&2048u64.to_le_bytes());
    img[e + 40..e + 48].copy_from_slice(&4095u64.to_le_bytes());
    let entries_crc = crc32(&img[1024..1024 + 128 * 128]);
    let h = 512;
    img[h..h + 8].copy_from_slice(b"EFI PART");
    img[h + 12..h + 16].copy_from_slice(&92u32.to_le_bytes());
    img[h + 24..h + 32].copy_from_slice(&1u64.to_le_bytes());
    img[h + 72..h + 80].copy_from_slice(&2u64.to_le_bytes());
    img[h + 80..h + 84].copy_from_slice(&128u32.to_le_bytes());
    img[h + 84..h + 88].copy_from_slice(&128u32.to_le_bytes());
    img[h + 88..h + 92].copy_from_slice(&entries_crc.to_le_bytes());
    let header_crc = crc32(&img[h..h + 92]);
    img[h + 16..h + 20].copy_from_slice(&header_crc.to_le_bytes());
    let path = dir.0.join("gpt.img");
    fs::write(&path, img).unwrap();
    path
}

#[test]
fn gpt_refused() {
    let dir = TempDir::new("grow-gpt");
    let path = gpt_image(&dir);
    let image = Image::open(&path).unwrap();
    let last = last_partition(&image).unwrap();
    let mut part = PartFile::extract(&image, &last).unwrap();
    let r = grow(&image, &mut part, 64 * MIB);
    assert!(matches!(
        &r,
        Err(Error::Unsupported("grow needs an MBR image"))
    ));
}
