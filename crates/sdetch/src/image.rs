use crate::error::{Error, Result, io};
use crate::event::Event;
use crate::unpack::{self, Detected};
use sdetch_core::ext4::{UsedMap, used_map};
use sdetch_core::ptable::{Layout, Partition, read_layout};
use sdetch_core::source::ReadAt;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub struct Image {
    path: PathBuf,
    file: File,
    size: u64,
    layout: Layout,
}

/// A file as a `ReadAt` source.
pub struct FileSource<'a>(pub &'a File);

impl ReadAt for FileSource<'_> {
    type Error = std::io::Error;

    fn read_exact_at(&self, buf: &mut [u8], off: u64) -> std::io::Result<()> {
        FileExt::read_exact_at(self.0, buf, off)
    }
}

impl Image {
    /// Open a raw image, or an xz, gzip or zstd one unpacked to a temporary file first.
    pub fn open(path: &Path) -> Result<Image> {
        Image::open_with(path, &|_| {}, &AtomicBool::new(false))
    }

    /// As `open`, reporting the unpacking of a compressed file as events and stopping with
    /// `Error::Cancelled` when `cancel` is set. The format comes from the first bytes of the
    /// file, not from its name.
    pub fn open_with(path: &Path, on_event: &dyn Fn(Event), cancel: &AtomicBool) -> Result<Image> {
        let what = format!("opening {}", path.display());
        let mut file = File::open(path).map_err(io(what.clone()))?;
        let mut head = [0u8; 6];
        let mut got = 0;
        while got < head.len() {
            match file.read(&mut head[got..]).map_err(io(what.clone()))? {
                0 => break,
                n => got += n,
            }
        }
        let file = match unpack::detect(&head[..got]) {
            Detected::Raw => file,
            Detected::Zip => {
                return Err(Error::Image(
                    "zip archives are not supported; unpack the image first".into(),
                ));
            }
            Detected::Compressed(format) => {
                // The decoder reads from the start.
                std::io::Seek::rewind(&mut file).map_err(io(what.clone()))?;
                unpack::unpack(path, file, format, on_event, cancel)?
            }
        };
        let size = file.metadata().map_err(io(what))?.len();
        if size == 0 || size % 512 != 0 {
            return Err(Error::Image(format!(
                "{} is {size} bytes, not a multiple of 512: not a raw disk image",
                path.display()
            )));
        }
        let layout = read_layout(&FileSource(&file), size).map_err(io(format!(
            "reading the partition table of {}",
            path.display()
        )))?;
        Ok(Image {
            path: path.to_owned(),
            file,
            size,
            layout,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn file(&self) -> &File {
        &self.file
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }
}

#[derive(Clone, Debug)]
pub enum FsKind {
    Ext(UsedMap),
    Other,
}

#[derive(Clone, Debug)]
pub struct PartInfo {
    pub partition: Partition,
    pub fs: FsKind,
}

/// What is inside each partition of a partition table; nothing for an opaque image.
pub fn inspect(image: &Image) -> Result<Vec<PartInfo>> {
    let Layout::Table(table) = image.layout() else {
        return Ok(Vec::new());
    };
    table
        .partitions
        .iter()
        .map(|p| {
            let map = used_map(&FileSource(image.file()), p.range)
                .map_err(io(format!("reading partition {}", p.index)))?;
            Ok(PartInfo {
                partition: p.clone(),
                fs: map.map_or(FsKind::Other, FsKind::Ext),
            })
        })
        .collect()
}
