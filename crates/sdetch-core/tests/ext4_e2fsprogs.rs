//! `ext4::used_map` against filesystems made and checked by e2fsprogs.

mod common;

use common::tools::require_e2fsprogs;
use sdetch_core::ext4::{UsedMap, used_map};
use sdetch_core::range::{Range, is_canonical};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SIZE: u64 = 64 << 20;

struct Tools {
    mke2fs: PathBuf,
    debugfs: PathBuf,
    e2fsck: PathBuf,
    dumpe2fs: PathBuf,
}

fn tools() -> Option<Tools> {
    let [mke2fs, debugfs, e2fsck, dumpe2fs] =
        require_e2fsprogs(["mke2fs", "debugfs", "e2fsck", "dumpe2fs"])?;
    Some(Tools {
        mke2fs,
        debugfs,
        e2fsck,
        dumpe2fs,
    })
}

/// A directory under the system temp directory, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(case: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("sdetch-ext4-{}-{case}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `len` bytes from a fixed linear congruential generator.
fn lcg_bytes(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed;
    (0..len)
        .map(|_| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) as u8
        })
        .collect()
}

fn run(tool: &Path, args: &[&str]) -> Output {
    let out = Command::new(tool).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{} {args:?} failed: {}",
        tool.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

struct Fixture {
    _dir: TempDir,
    dir: PathBuf,
    image: Vec<u8>,
    image_path: String,
    /// The files that remain: name and contents.
    kept: Vec<(&'static str, Vec<u8>)>,
}

/// A 64 MiB filesystem with three files written and the second one deleted.
fn fixture(t: &Tools, case: &str, mke2fs_args: &[&str]) -> Fixture {
    let tmp = TempDir::new(case);
    let dir = tmp.0.clone();
    let image_path = dir.join("fs.img");
    fs::File::create(&image_path)
        .unwrap()
        .set_len(SIZE)
        .unwrap();
    let image_str = image_path.to_str().unwrap().to_owned();

    let mut args = vec!["-q", "-F"];
    args.extend(mke2fs_args);
    args.push(&image_str);
    run(&t.mke2fs, &args);

    let files = [
        ("one.bin", lcg_bytes(1, 1)),
        ("gone.bin", lcg_bytes(2, 70_000)),
        ("big.bin", lcg_bytes(3, 5 << 20)),
    ];
    let mut script = String::new();
    for (name, data) in &files {
        let src = dir.join(name);
        fs::write(&src, data).unwrap();
        script += &format!("write {} {name}\n", src.display());
    }
    script += "rm gone.bin\n";
    let script_path = dir.join("debugfs.cmd");
    fs::write(&script_path, script).unwrap();
    run(
        &t.debugfs,
        &["-w", "-f", script_path.to_str().unwrap(), &image_str],
    );

    let [one, _, big] = files;
    Fixture {
        _dir: tmp,
        dir,
        image: fs::read(&image_path).unwrap(),
        image_path: image_str,
        kept: vec![one, big],
    }
}

fn map_of(image: &[u8]) -> UsedMap {
    used_map(image, Range::new(0, image.len() as u64).unwrap())
        .unwrap()
        .expect("an ext superblock")
}

fn free_blocks(t: &Tools, image_path: &str) -> u64 {
    let out = run(&t.dumpe2fs, &["-h", image_path]);
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("Free blocks:"))
        .expect("a Free blocks line")
        .trim()
        .parse()
        .unwrap()
}

fn case(name: &str, mke2fs_args: &[&str]) {
    let Some(t) = tools() else { return };
    let fx = fixture(&t, name, mke2fs_args);
    let map = map_of(&fx.image);

    // 1. A real map, with every group adding up.
    assert_eq!(map.full, None);
    assert_eq!(map.mismatched_groups, 0);
    assert!(is_canonical(&map.ranges));

    // 2. The used count is the filesystem's own.
    assert_eq!(
        map.used_blocks,
        map.blocks - free_blocks(&t, &fx.image_path)
    );

    // 3. A copy that holds only the used ranges is a clean filesystem with the same files.
    let mut copy = vec![0xA5u8; fx.image.len()];
    for r in &map.ranges {
        let (a, b) = (r.off() as usize, r.end() as usize);
        copy[a..b].copy_from_slice(&fx.image[a..b]);
    }
    let copy_path = fx.dir.join("copy.img");
    fs::write(&copy_path, &copy).unwrap();
    let copy_str = copy_path.to_str().unwrap();
    run(&t.e2fsck, &["-fn", copy_str]);
    for (file, data) in &fx.kept {
        let out = run(&t.debugfs, &["-R", &format!("cat {file}"), copy_str]);
        assert!(out.stdout == *data, "{file} differs in the copy");
    }

    // 4. The map did skip something: one whole block was never copied.
    let bs = map.block_size;
    let skipped = (0..SIZE / bs).any(|b| {
        let block = Range::new(b * bs, bs).unwrap();
        map.ranges.iter().all(|r| r.disjoint(block))
    });
    assert!(skipped, "no block was skipped");
}

#[test]
fn default_4k() {
    case("default-4k", &["-t", "ext4", "-b", "4096"]);
}

#[test]
fn default_1k() {
    case("default-1k", &["-t", "ext4", "-b", "1024"]);
}

#[test]
fn no_flex_bg() {
    case(
        "no-flex-bg",
        &["-t", "ext4", "-b", "4096", "-O", "^flex_bg"],
    );
}

#[test]
fn thirty_two_bit() {
    case("32-bit", &["-t", "ext4", "-b", "4096", "-O", "^64bit"]);
}

#[test]
fn no_checksums() {
    case(
        "no-checksums",
        &[
            "-t",
            "ext4",
            "-b",
            "4096",
            "-O",
            "^metadata_csum,^uninit_bg",
        ],
    );
}

#[test]
fn ext2() {
    case("ext2", &["-t", "ext2", "-b", "1024"]);
}

/// One flipped byte in the first 8192 bytes never makes `used_map` panic, and what it
/// returns stays canonical and inside the partition.
#[test]
fn flipped_bytes() {
    let Some(t) = tools() else { return };
    let fx = fixture(&t, "flipped", &["-t", "ext4", "-b", "4096"]);
    let mut image = fx.image;
    let len = image.len() as u64;
    let mut x = 0x5DE7C4u64;
    for _ in 0..2000 {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let at = (x >> 33) as usize % 8192;
        image[at] ^= 0xFF;
        let result = used_map(&image[..], Range::new(0, len).unwrap()).unwrap();
        if let Some(map) = result {
            assert!(is_canonical(&map.ranges), "byte {at}: not canonical");
            assert!(
                map.ranges.iter().all(|r| r.end() <= len),
                "byte {at}: past the partition"
            );
        }
        image[at] ^= 0xFF;
    }
}
