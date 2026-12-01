//! Grow the image's last partition and its ext4 filesystem to fill the target before
//! writing, so the device does not have to resize on first boot. It works on a `PartFile`
//! (a copy of the partition); the image file is never changed.

use crate::error::{Error, Result, io};
use crate::image::Image;
use crate::overlay::{Overlay, OverlayData};
use crate::partfile::PartFile;
use crate::tools::e2fsprogs;
use sdetch_core::plan::TAIL_WIPE;
use sdetch_core::ptable::{Layout, Partition, Scheme};
use sdetch_core::range::Range;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::process::{Command, Stdio};

const SECTOR: u64 = 512;

pub struct Grown {
    /// The first 4096 bytes of the disk, with the new MBR entry.
    pub head: Overlay,
    /// End of the grown partition.
    pub logical_size: u64,
    pub old_len: u64,
    pub new_len: u64,
}

/// The highest-offset partition of a partition table.
pub fn last_partition(image: &Image) -> Result<Partition> {
    let Layout::Table(t) = image.layout() else {
        return Err(Error::Image("the image has no partition table".into()));
    };
    t.partitions
        .iter()
        .max_by_key(|p| p.range.off())
        .cloned()
        .ok_or_else(|| Error::Image("the image has no partitions".into()))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*b.get(o..)?.first_chunk::<4>()?))
}

/// Block size and block count from the superblock of an ext2/3/4 file; `None` when it is
/// not one.
fn superblock(f: &File) -> Result<Option<(u64, u64)>> {
    let mut sb = [0u8; 1024];
    f.read_exact_at(&mut sb, 1024)
        .map_err(io("reading the partition copy"))?;
    if sb.get(0x38..0x3A) != Some(&[0x53, 0xEF]) {
        return Ok(None);
    }
    let log = u32_at(&sb, 0x18).unwrap_or(u32::MAX);
    let blocks = u32_at(&sb, 0x4).unwrap_or(0);
    if log > 6 {
        return Ok(None);
    }
    Ok(Some((1024u64 << log, u64::from(blocks))))
}

fn tool_error(tool: &'static str, out: &std::process::Output, what: &str) -> Error {
    Error::Tool {
        tool,
        detail: format!(
            "{what} ({}): {}{}",
            out.status,
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        ),
    }
}

/// Grow the filesystem in `part` to fill a disk of `disk_size` bytes. `None`: nothing to do.
pub fn grow(image: &Image, part: &mut PartFile, disk_size: u64) -> Result<Option<Grown>> {
    if disk_size < image.size() {
        return Err(Error::DoesNotFit {
            image: image.size(),
            disk: disk_size,
        });
    }
    match image.layout() {
        Layout::Table(t) if t.scheme == Scheme::Mbr => {}
        _ => return Err(Error::Unsupported("grow needs an MBR image")),
    }
    let last = last_partition(image)?;
    if part.partition().index != last.index {
        return Err(Error::Image(
            "the partition copy is not the image's last partition".into(),
        ));
    }
    // The head overlay owns the first 4096 bytes.
    if last.range.off() < 4096 {
        return Err(Error::Unsupported(
            "grow needs the first partition at or after sector 8",
        ));
    }
    let file = File::open(part.path()).map_err(io("opening the partition copy"))?;
    let Some((bs, _)) = superblock(&file)? else {
        return Err(Error::Unsupported("grow needs an ext4 last partition"));
    };
    drop(file);

    // End the partition just before the zeroed tail, on a filesystem block boundary.
    let off = last.range.off();
    let old_len = last.range.len();
    let Some(span) = disk_size
        .checked_sub(TAIL_WIPE)
        .and_then(|d| d.checked_sub(off))
    else {
        return Ok(None);
    };
    let new_len = span / bs * bs;
    if new_len <= old_len {
        return Ok(None);
    }
    if new_len / SECTOR > u64::from(u32::MAX) {
        return Err(Error::Unsupported(
            "the target is too large for an MBR partition",
        ));
    }
    let blocks = new_len / bs;

    let e2fsck = e2fsprogs("e2fsck")?;
    let resize2fs = e2fsprogs("resize2fs")?;
    let check = Command::new(e2fsck)
        .arg("-fy")
        .arg(part.path())
        .stdin(Stdio::null())
        .output()
        .map_err(io("running e2fsck"))?;
    if !matches!(check.status.code(), Some(0 | 1)) {
        return Err(tool_error(
            "e2fsck",
            &check,
            "the root filesystem does not check out",
        ));
    }
    let resize = Command::new(resize2fs)
        .arg(part.path())
        .arg(blocks.to_string())
        .stdin(Stdio::null())
        .output()
        .map_err(io("running resize2fs"))?;
    if !resize.status.success() {
        return Err(tool_error(
            "resize2fs",
            &resize,
            "growing the root filesystem failed",
        ));
    }

    // Check the result from the outside.
    let file = File::open(part.path()).map_err(io("opening the partition copy"))?;
    let file_len = file
        .metadata()
        .map_err(io("reading the partition copy"))?
        .len();
    let fs_blocks = superblock(&file)?.map_or(0, |(_, b)| b);
    if file_len != new_len || fs_blocks != blocks {
        return Err(Error::Tool {
            tool: "resize2fs",
            detail: format!(
                "after resizing: file {file_len} bytes, filesystem {fs_blocks} blocks \
                 (expected {new_len}, {blocks})"
            ),
        });
    }

    // The head: the image's first 4096 bytes, with the partition's new sector count.
    let mut head = vec![0u8; 4096];
    image
        .file()
        .read_exact_at(&mut head, 0)
        .map_err(io("reading the start of the image"))?;
    let entry = 446 + (last.index as usize - 1) * 16;
    let sectors = (new_len / SECTOR) as u32;
    head.get_mut(entry + 12..entry + 16)
        .ok_or_else(|| Error::Image("bad partition slot".into()))?
        .copy_from_slice(&sectors.to_le_bytes());
    let head_region = Range::new(0, 4096).ok_or_else(|| Error::Image("bad head range".into()))?;
    let new_region =
        Range::new(off, new_len).ok_or(Error::Unsupported("the grown partition is too large"))?;
    part.set_region(new_region);
    Ok(Some(Grown {
        head: Overlay {
            region: head_region,
            need: vec![head_region],
            data: OverlayData::Mem(head),
        },
        logical_size: off + new_len,
        old_len,
        new_len,
    }))
}
