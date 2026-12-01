//! A partition copied out of the image into a file of its own, to be edited by tools that
//! work on whole filesystems. The copy becomes an overlay; the image file is never changed.

use crate::error::{Error, Result, io};
use crate::image::{FileSource, Image};
use crate::overlay::{Overlay, OverlayData};
use sdetch_core::ext4::used_map;
use sdetch_core::ptable::Partition;
use sdetch_core::range::Range;
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

const CHUNK: usize = 4 << 20;

pub struct PartFile {
    partition: Partition,
    path: PathBuf,
    region: Range,
}

/// Create `name` in `dir` (it must not exist yet).
fn create_in(dir: &Path, name: &str) -> std::io::Result<(PathBuf, File)> {
    let path = dir.join(name);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    Ok((path, file))
}

impl PartFile {
    /// Copy the partition into `.<image file name>.p<index>.sdetch-<pid>.ext4` beside the
    /// image, or in the temporary directory when that is not writable. All-zero chunks stay
    /// holes.
    pub fn extract(image: &Image, partition: &Partition) -> Result<PartFile> {
        let base = image
            .path()
            .file_name()
            .map_or_else(|| "image".into(), |n| n.to_string_lossy().into_owned());
        let name = format!(
            ".{base}.p{}.sdetch-{}.ext4",
            partition.index,
            std::process::id()
        );
        let beside = image
            .path()
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let (path, out) = match create_in(beside, &name) {
            Ok(created) => created,
            Err(_) => create_in(&std::env::temp_dir(), &name).map_err(io(format!(
                "creating a copy of partition {}",
                partition.index
            )))?,
        };
        let part = PartFile {
            partition: partition.clone(),
            path,
            region: partition.range,
        };
        // From here on, dropping `part` removes the copy.
        let what = || io(format!("copying partition {}", partition.index));
        let len = partition.range.len();
        let mut buf = vec![0u8; CHUNK];
        let mut pos = 0u64;
        while pos < len {
            let n = (CHUNK as u64).min(len - pos) as usize;
            image
                .file()
                .read_exact_at(&mut buf[..n], partition.range.off() + pos)
                .map_err(what())?;
            if buf[..n].iter().any(|b| *b != 0) {
                out.write_all_at(&buf[..n], pos).map_err(what())?;
            }
            pos += n as u64;
        }
        out.set_len(len).map_err(what())?;
        out.sync_all().map_err(what())?;
        Ok(part)
    }

    pub fn partition(&self) -> &Partition {
        &self.partition
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The overlay for this file. `region` is the partition range unless `set_region`
    /// changed it.
    pub fn into_overlay(self) -> Result<Overlay> {
        let file =
            File::open(&self.path).map_err(io(format!("opening {}", self.path.display())))?;
        // The open handle keeps the data; the name goes now.
        fs::remove_file(&self.path).map_err(io(format!("removing {}", self.path.display())))?;
        let whole = Range::new(0, self.region.len()).ok_or_else(|| Error::Tool {
            tool: "debugfs",
            detail: "the partition copy is too large".into(),
        })?;
        let map = used_map(&FileSource(&file), whole)
            .map_err(io("reading the edited partition"))?
            .ok_or_else(|| Error::Tool {
                tool: "debugfs",
                detail: "the edited partition is no longer an ext2/3/4 filesystem".into(),
            })?;
        let need = map
            .ranges
            .iter()
            .map(|r| {
                self.region
                    .off()
                    .checked_add(r.off())
                    .and_then(|off| Range::new(off, r.len()))
                    .ok_or_else(|| Error::Tool {
                        tool: "debugfs",
                        detail: "a used range of the edited partition is out of range".into(),
                    })
            })
            .collect::<Result<Vec<Range>>>()?;
        Ok(Overlay {
            region: self.region,
            need,
            data: OverlayData::File(file),
        })
    }

    /// Used by the grow phase: the overlay then covers `region` instead of the partition.
    pub fn set_region(&mut self, region: Range) {
        self.region = region;
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
