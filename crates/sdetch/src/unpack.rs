//! Unpack an xz, gzip or zstd image to a temporary raw file. Trimming and customizing need
//! random access, so the image is not streamed.

use crate::error::{Error, Result, io};
use crate::event::{Event, Phase};
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

const PIECE: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Xz,
    Gzip,
    Zstd,
}

pub enum Detected {
    Raw,
    Zip,
    Compressed(Format),
}

/// The format from the first bytes of the file.
pub fn detect(head: &[u8]) -> Detected {
    if head.starts_with(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00]) {
        Detected::Compressed(Format::Xz)
    } else if head.starts_with(&[0x1F, 0x8B]) {
        Detected::Compressed(Format::Gzip)
    } else if head.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        Detected::Compressed(Format::Zstd)
    } else if head.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        Detected::Zip
    } else {
        Detected::Raw
    }
}

/// Counts the compressed bytes the decoder has read.
struct Counting {
    inner: File,
    count: Arc<AtomicU64>,
}

impl Read for Counting {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// The temporary file, removed when dropped unless it was disarmed.
struct Temp(Option<PathBuf>);

impl Drop for Temp {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = fs::remove_file(p);
        }
    }
}

fn create_in(dir: &Path, name: &str) -> std::io::Result<(PathBuf, File)> {
    let path = dir.join(name);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    Ok((path, file))
}

/// Unpack `source` (the opened `path`, at its start) into a temporary file and return it.
/// Any error, and a cancel, removes the file.
pub fn unpack(
    path: &Path,
    source: File,
    format: Format,
    on_event: &dyn Fn(Event),
    cancel: &AtomicBool,
) -> Result<File> {
    let name = format!(
        ".{}.sdetch-{}.raw",
        path.file_name()
            .map_or_else(|| "image".into(), |n| n.to_string_lossy().into_owned()),
        std::process::id()
    );
    let beside = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let what = format!("unpacking {}", path.display());
    let (tmp_path, out) = match create_in(beside, &name) {
        Ok(created) => created,
        Err(_) => create_in(&std::env::temp_dir(), &name).map_err(io(what.clone()))?,
    };
    let mut guard = Temp(Some(tmp_path));

    let total = source.metadata().map_err(io(what.clone()))?.len();
    let count = Arc::new(AtomicU64::new(0));
    let counting = Counting {
        inner: source,
        count: Arc::clone(&count),
    };
    let mut decoder: Box<dyn Read> = match format {
        Format::Xz => Box::new(liblzma::read::XzDecoder::new_multi_decoder(counting)),
        Format::Gzip => Box::new(flate2::read::MultiGzDecoder::new(counting)),
        Format::Zstd => {
            Box::new(zstd::stream::read::Decoder::new(counting).map_err(io(what.clone()))?)
        }
    };

    let started = Instant::now();
    on_event(Event::Started {
        phase: Phase::Unpack,
        total,
    });
    let mut buf = vec![0u8; PIECE];
    let mut pos = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        // Fill the piece: the decoder may return less than asked.
        let mut n = 0;
        while n < buf.len() {
            match decoder.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    return Err(Error::Io {
                        what: what.clone(),
                        source: e,
                    });
                }
            }
        }
        if n == 0 {
            break;
        }
        // An all-zero piece stays a hole.
        if buf[..n].iter().any(|b| *b != 0) {
            out.write_all_at(&buf[..n], pos).map_err(io(what.clone()))?;
        }
        pos += n as u64;
        on_event(Event::Advanced {
            phase: Phase::Unpack,
            done: count.load(Ordering::Relaxed).min(total),
        });
        if n < buf.len() {
            break;
        }
    }
    out.set_len(pos).map_err(io(what.clone()))?;
    out.sync_all().map_err(io(what))?;
    on_event(Event::Finished {
        phase: Phase::Unpack,
        bytes: total,
        elapsed: started.elapsed(),
    });
    // The open handle keeps the data.
    if let Some(p) = guard.0.take() {
        let _ = fs::remove_file(p);
    }
    Ok(out)
}
