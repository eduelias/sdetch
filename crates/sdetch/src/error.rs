#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("{what}: {source}")]
    Io {
        what: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{0}")]
    Image(String),
    #[error("the image ({image} bytes) does not fit the target ({disk} bytes)")]
    DoesNotFit { image: u64, disk: u64 },
    #[error("internal: the write plan was rejected ({0:?})")]
    Plan(sdetch_core::plan::PlanError),
    #[error("stopped")]
    Cancelled,
    #[error("verification failed: {len} bytes at byte {off} differ from what was written")]
    VerifyMismatch { off: u64, len: u64 },
    #[error("not supported: {0}")]
    Unsupported(&'static str),
    #[error("{disk} is refused: {reason:?}")]
    Refused {
        disk: String,
        reason: sdetch_core::policy::Refusal,
    },
    /// A system command failed.
    #[error("{what}: {detail}")]
    Command { what: String, detail: String },
    #[error("{0}")]
    NotAuthorized(String),
    #[error("the image has no FAT boot partition")]
    NoBootPartition,
    #[error("the boot partition is {0} bytes: more than 1 GiB is not supported")]
    BootPartitionTooLarge(u64),
    #[error("boot partition: {0}")]
    Fat(String),
    #[error("profile: {0}")]
    Profile(String),
    #[error("usb: {0}")]
    Usb(String),
    #[error("preset: {0}")]
    Preset(String),
    #[error("{tool} not found: {hint}")]
    ToolMissing {
        tool: &'static str,
        hint: &'static str,
    },
    #[error("{tool}: {detail}")]
    Tool { tool: &'static str, detail: String },
}

pub type Result<T> = std::result::Result<T, Error>;

/// `map_err(io("reading the image"))`: an I/O error with what was being done.
pub(crate) fn io(what: impl Into<String>) -> impl FnOnce(std::io::Error) -> Error {
    let what = what.into();
    move |source| Error::Io { what, source }
}
