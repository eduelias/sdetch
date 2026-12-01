//! Compressed images: opened, unpacked to a temporary raw file, and flashed.

mod common;

use common::{Fixture, TempDir, plain_image};
use sdetch::Error;
use sdetch::engine::{Job, prepare, run};
use sdetch::event::Event;
use sdetch::image::Image;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug)]
enum Format {
    Xz,
    Gzip,
    Zstd,
}

fn compress(format: Format, data: &[u8]) -> Vec<u8> {
    match format {
        Format::Xz => {
            let mut e = liblzma::write::XzEncoder::new(Vec::new(), 1);
            e.write_all(data).unwrap();
            e.finish().unwrap()
        }
        Format::Gzip => {
            let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        }
        Format::Zstd => zstd::encode_all(data, 1).unwrap(),
    }
}

/// `data` compressed into a file named `name` in a fresh directory.
fn compressed_file(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn no_temporary_files(dir: &Path) {
    let left: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".sdetch-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

fn read_all(image: &Image) -> Vec<u8> {
    let mut v = vec![0u8; image.size() as usize];
    image.file().read_exact_at(&mut v, 0).unwrap();
    v
}

#[test]
fn xz_gzip_zstd() {
    let fx = plain_image();
    for format in [Format::Xz, Format::Gzip, Format::Zstd] {
        let dir = TempDir::new("formats");
        // The name says nothing: the format comes from the first bytes.
        let path = compressed_file(&dir, "image.bin", &compress(format, &fx.bytes));
        let image = Image::open(&path).unwrap();
        assert_eq!(image.size(), fx.bytes.len() as u64, "{format:?}");
        assert_eq!(read_all(&image), fx.bytes, "{format:?}");
        assert_eq!(image.path(), path);
        no_temporary_files(dir.path());
    }
}

#[test]
fn concatenated_streams_are_read_to_the_end() {
    let fx = plain_image();
    let (a, b) = fx.bytes.split_at(1 << 20);
    for format in [Format::Xz, Format::Gzip, Format::Zstd] {
        let dir = TempDir::new("concat");
        let mut bytes = compress(format, a);
        bytes.extend(compress(format, b));
        let path = compressed_file(&dir, "image.img", &bytes);
        assert_eq!(
            read_all(&Image::open(&path).unwrap()),
            fx.bytes,
            "{format:?}"
        );
    }
}

#[test]
fn sparse() {
    let dir = TempDir::new("sparse");
    let mut data = vec![0u8; 64 << 20];
    data[40 << 20..(40 << 20) + 512].fill(0x5A);
    data[510] = 0x55; // not a partition table: the image is opaque, and that is fine
    let path = compressed_file(&dir, "zeros.img.xz", &compress(Format::Xz, &data));
    let image = Image::open(&path).unwrap();
    assert_eq!(image.size(), data.len() as u64);
    assert!(read_all(&image) == data);
    no_temporary_files(dir.path());
}

#[test]
fn truncated() {
    let fx = plain_image();
    for format in [Format::Xz, Format::Gzip, Format::Zstd] {
        let dir = TempDir::new("truncated");
        let whole = compress(format, &fx.bytes);
        let path = compressed_file(&dir, "cut.img", &whole[..whole.len() / 2]);
        // The decoder itself must notice: not the size check after a "successful" unpack.
        match Image::open(&path) {
            Err(Error::Io { what, .. }) => assert!(what.contains("unpacking"), "{what}"),
            Err(e) => panic!("{format:?}: {e:?}"),
            Ok(_) => panic!("{format:?} accepted a truncated file"),
        }
        no_temporary_files(dir.path());
    }
}

#[test]
fn zip_refused() {
    let dir = TempDir::new("zip");
    let mut bytes = b"PK\x03\x04".to_vec();
    bytes.resize(1024, 0);
    let path = compressed_file(&dir, "image.zip", &bytes);
    match Image::open(&path) {
        Err(Error::Image(msg)) => assert!(msg.contains("zip archives are not supported"), "{msg}"),
        Err(e) => panic!("{e:?}"),
        Ok(_) => panic!("a zip was accepted"),
    }
    no_temporary_files(dir.path());
}

#[test]
fn cancel() {
    let fx = plain_image();
    for format in [Format::Xz, Format::Gzip, Format::Zstd] {
        let dir = TempDir::new("cancel");
        let path = compressed_file(&dir, "image.img", &compress(format, &fx.bytes));
        let cancel = AtomicBool::new(false);
        let r = Image::open_with(
            &path,
            &|e| {
                if matches!(e, Event::Advanced { .. }) {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
            &cancel,
        );
        assert!(
            matches!(r, Err(Error::Cancelled)),
            "{format:?}: not Cancelled"
        );
        no_temporary_files(dir.path());
    }
}

/// Flash `path` to a fresh target file of `extra` bytes more than the image; the target.
fn flash(path: &Path, fx: &Fixture, dir: &TempDir, name: &str) -> Vec<u8> {
    let job = Job {
        image: Image::open(path).unwrap(),
        overlays: Vec::new(),
        logical_size: None,
        full: false,
        verify: true,
        tail_wipe: true,
    };
    let disk = fx.bytes.len() as u64 + (8 << 20);
    let target_path = dir.path().join(name);
    let target = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&target_path)
        .unwrap();
    target.set_len(disk).unwrap();
    let prep = prepare(&job, disk).unwrap();
    run(&job, &prep, &target, &|_| {}, &AtomicBool::new(false)).unwrap();
    let mut v = Vec::new();
    fs::File::open(&target_path)
        .unwrap()
        .read_to_end(&mut v)
        .unwrap();
    v
}

#[test]
fn flash_from_xz() {
    let fx = plain_image();
    let dir = TempDir::new("flash-xz");
    let xz = compressed_file(&dir, "image.img.xz", &compress(Format::Xz, &fx.bytes));
    let from_xz = flash(&xz, &fx, &dir, "from-xz.bin");
    let from_raw = flash(&fx.path, &fx, &dir, "from-raw.bin");
    assert!(from_xz == from_raw);
    no_temporary_files(dir.path());
}
