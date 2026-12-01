//! What a profile means for a given image: which files to write.

use crate::bootfs::BootFs;
use crate::error::Result;
use sdetch_core::bootpath::BootPath;

pub mod cloud_init;
pub mod rootfs;
pub mod rpi_firstrun;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    CloudInit,
    /// Experimental: writes into the ext4 root filesystem. `detect` never returns it.
    Rootfs,
    /// `firstrun.sh` for Raspberry Pi OS images that predate cloud-init. `detect` never
    /// returns it.
    RpiFirstrun,
}

/// `CloudInit` when the root of the boot partition holds `user-data` or `meta-data`.
pub fn detect(boot: &mut BootFs) -> Result<Option<Preset>> {
    for name in ["user-data", "meta-data"] {
        if let Ok(path) = BootPath::parse(name) {
            if boot.exists(&path)? {
                return Ok(Some(Preset::CloudInit));
            }
        }
    }
    Ok(None)
}
