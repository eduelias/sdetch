#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

pub mod bootpath;
pub mod confirm;
pub mod crc32;
pub mod ext4;
pub mod outcome;
pub mod plan;
pub mod policy;
pub mod ptable;
pub mod range;
pub mod source;
