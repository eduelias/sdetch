//! Tools outside Cargo that the engine runs.

use crate::error::{Error, Result};
use std::env;
use std::path::PathBuf;

const E2FSPROGS_DIRS: [&str; 4] = [
    "/opt/homebrew/opt/e2fsprogs/sbin",
    "/usr/local/opt/e2fsprogs/sbin",
    "/sbin",
    "/usr/sbin",
];

const HINT: &str = if cfg!(target_os = "macos") {
    "brew install e2fsprogs"
} else {
    "install the e2fsprogs package"
};

/// `debugfs`, `e2fsck` or `resize2fs`: `$SDETCH_E2FSPROGS_DIR`, then `PATH`, then the usual
/// places.
pub fn e2fsprogs(tool: &'static str) -> Result<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    env::var_os("SDETCH_E2FSPROGS_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain(env::split_paths(&path))
        .chain(E2FSPROGS_DIRS.map(PathBuf::from))
        .map(|dir| dir.join(tool))
        .find(|p| p.is_file())
        .ok_or(Error::ToolMissing { tool, hint: HINT })
}
