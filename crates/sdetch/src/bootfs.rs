//! Files on the image's FAT boot partition. The partition is read into memory, edited with
//! `fatfs`, and handed to the engine as an overlay: the image file is never changed.

use crate::error::{Error, Result, io};
use crate::image::Image;
use crate::overlay::{Overlay, OverlayData};
use sdetch_core::bootpath::BootPath;
use sdetch_core::ptable::{Layout, Partition};
use std::fmt;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::FileExt;

const MAX_BOOT_PARTITION: u64 = 1 << 30;

pub enum Op {
    Put {
        path: BootPath,
        data: Vec<u8>,
    },
    /// Append `text` to the first line of an existing file, unless that line already
    /// contains `unless`.
    AppendToFirstLine {
        path: BootPath,
        text: String,
        unless: String,
    },
}

/// Paths and sizes only: file contents may be secret.
impl fmt::Debug for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Op::Put { path, data } => write!(f, "Put({}, {} bytes)", path.as_str(), data.len()),
            Op::AppendToFirstLine { path, .. } => write!(f, "AppendToFirstLine({})", path.as_str()),
        }
    }
}

pub struct BootFs {
    partition: Partition,
    bytes: Vec<u8>,
}

fn fat(e: impl fmt::Display) -> Error {
    Error::Fat(e.to_string())
}

/// Read-only view of a partition of the image file, enough for `fatfs` to try opening it.
struct Probe<'a> {
    file: &'a File,
    base: u64,
    len: u64,
    pos: u64,
}

impl Read for Probe<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.len.saturating_sub(self.pos);
        let n = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let got = self.file.read_at(&mut buf[..n], self.base + self.pos)?;
        self.pos += got as u64;
        Ok(got)
    }
}

impl Write for Probe<'_> {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("probe is read-only"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Seek for Probe<'_> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let new = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = new.ok_or_else(|| std::io::Error::other("seek before the start"))?;
        Ok(self.pos)
    }
}

type Mem<'a> = Cursor<&'a mut Vec<u8>>;

fn mount(bytes: &mut Vec<u8>) -> Result<fatfs::FileSystem<Mem<'_>>> {
    fatfs::FileSystem::new(Cursor::new(bytes), fatfs::FsOptions::new()).map_err(fat)
}

/// Open the file at `path`, `None` when it is missing.
fn open_file<'f, 'm>(
    fs: &'f fatfs::FileSystem<Mem<'m>>,
    path: &BootPath,
) -> Result<Option<fatfs::File<'f, Mem<'m>>>> {
    match fs.root_dir().open_file(path.as_str()) {
        Ok(f) => Ok(Some(f)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(fat(e)),
    }
}

impl BootFs {
    /// The partition with the lowest offset that `fatfs` opens as a filesystem.
    pub fn open(image: &Image) -> Result<BootFs> {
        let Layout::Table(table) = image.layout() else {
            return Err(Error::NoBootPartition);
        };
        for p in &table.partitions {
            let probe = Probe {
                file: image.file(),
                base: p.range.off(),
                len: p.range.len(),
                pos: 0,
            };
            if fatfs::FileSystem::new(probe, fatfs::FsOptions::new()).is_err() {
                continue;
            }
            if p.range.len() > MAX_BOOT_PARTITION {
                return Err(Error::BootPartitionTooLarge(p.range.len()));
            }
            let mut bytes = vec![
                0u8;
                usize::try_from(p.range.len())
                    .map_err(|_| Error::BootPartitionTooLarge(p.range.len()))?
            ];
            image
                .file()
                .read_exact_at(&mut bytes, p.range.off())
                .map_err(io("reading the boot partition"))?;
            return Ok(BootFs {
                partition: p.clone(),
                bytes,
            });
        }
        Err(Error::NoBootPartition)
    }

    pub fn exists(&mut self, path: &BootPath) -> Result<bool> {
        let fs = mount(&mut self.bytes)?;
        if open_file(&fs, path)?.is_some() {
            return Ok(true);
        }
        match fs.root_dir().open_dir(path.as_str()) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(fat(e)),
        }
    }

    pub fn read(&mut self, path: &BootPath) -> Result<Option<Vec<u8>>> {
        let fs = mount(&mut self.bytes)?;
        let Some(mut f) = open_file(&fs, path)? else {
            return Ok(None);
        };
        let mut data = Vec::new();
        f.read_to_end(&mut data).map_err(fat)?;
        Ok(Some(data))
    }

    /// Run the ops in order, then read back the last `Put` of each path.
    pub fn apply(&mut self, ops: &[Op]) -> Result<()> {
        {
            let fs = mount(&mut self.bytes)?;
            for op in ops {
                match op {
                    Op::Put { path, data } => put(&fs, path, data)?,
                    Op::AppendToFirstLine { path, text, unless } => {
                        append_to_first_line(&fs, path, text, unless)?
                    }
                }
            }
            fs.unmount().map_err(fat)?;
        }
        // Files whose last op is a `Put`: what is on the partition now must be what was put.
        for (i, op) in ops.iter().enumerate() {
            let Op::Put { path, data } = op else { continue };
            let later = ops.iter().skip(i + 1).any(|o| match o {
                Op::Put { path: p, .. } | Op::AppendToFirstLine { path: p, .. } => p == path,
            });
            if !later && self.read(path)?.as_deref() != Some(&data[..]) {
                return Err(Error::Fat(format!(
                    "{} does not read back as written",
                    path.as_str()
                )));
            }
        }
        Ok(())
    }

    pub fn into_overlay(self) -> Overlay {
        Overlay {
            region: self.partition.range,
            need: vec![self.partition.range],
            data: OverlayData::Mem(self.bytes),
        }
    }
}

fn put(fs: &fatfs::FileSystem<Mem<'_>>, path: &BootPath, data: &[u8]) -> Result<()> {
    let parts: Vec<&str> = path.components().collect();
    let Some((name, dirs)) = parts.split_last() else {
        return Err(Error::Fat("empty path".into()));
    };
    let mut dir = fs.root_dir();
    for d in dirs {
        dir = dir.create_dir(d).map_err(fat)?;
    }
    let mut f = dir.create_file(name).map_err(fat)?;
    f.truncate().map_err(fat)?;
    f.write_all(data).map_err(fat)?;
    f.flush().map_err(fat)
}

fn append_to_first_line(
    fs: &fatfs::FileSystem<Mem<'_>>,
    path: &BootPath,
    text: &str,
    unless: &str,
) -> Result<()> {
    let Some(mut f) = open_file(fs, path)? else {
        return Err(Error::Fat(format!("{} does not exist", path.as_str())));
    };
    let mut data = Vec::new();
    f.read_to_end(&mut data).map_err(fat)?;
    let newline = data.iter().position(|b| *b == b'\n');
    let line_end = newline.unwrap_or(data.len());
    // A carriage return before the newline stays after the appended text.
    let cr = newline.is_some() && line_end > 0 && data.get(line_end - 1) == Some(&b'\r');
    let text_end = if cr { line_end - 1 } else { line_end };
    let line = &data[..text_end];
    if !unless.is_empty() && line.windows(unless.len()).any(|w| w == unless.as_bytes()) {
        return Ok(());
    }
    let mut out = line.to_vec();
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(&data[text_end..]);
    f.seek(SeekFrom::Start(0)).map_err(fat)?;
    f.truncate().map_err(fat)?;
    f.write_all(&out).map_err(fat)?;
    f.flush().map_err(fat)
}
