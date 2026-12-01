use crate::error::Result;
use sdetch_core::policy::DiskFacts;
use std::fs::File;

pub mod macos;
pub mod unsupported;

/// Turn off the buffer cache for `f` (macOS `F_NOCACHE`); an error is ignored. Does nothing
/// on other systems.
pub fn set_uncached(f: &File) {
    #[cfg(target_os = "macos")]
    let _ = rustix::fs::fcntl_nocache(f, true);
    #[cfg(not(target_os = "macos"))]
    let _ = f;
}

#[derive(Clone, Debug)]
pub struct Disk {
    /// `disk4`.
    pub id: String,
    /// The registry name without a trailing " Media", else the media name.
    pub name: String,
    pub facts: DiskFacts,
}

impl Disk {
    pub fn node(&self) -> String {
        format!("/dev/{}", self.id)
    }

    pub fn raw_node(&self) -> String {
        format!("/dev/r{}", self.id)
    }
}

pub trait Platform {
    /// Whole physical disks, sorted by id.
    fn disks(&self) -> Result<Vec<Disk>>;
    fn disk(&self, id: &str) -> Result<Disk>;
    fn unmount(&self, d: &Disk) -> Result<()>;
    fn open_rw(&self, d: &Disk) -> Result<File>;
    fn eject(&self, d: &Disk) -> Result<()>;
}

#[cfg(target_os = "macos")]
pub fn current() -> Box<dyn Platform> {
    Box::new(macos::Macos)
}

#[cfg(not(target_os = "macos"))]
pub fn current() -> Box<dyn Platform> {
    Box::new(unsupported::Unsupported)
}
