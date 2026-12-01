#![forbid(unsafe_code)]

pub use sdetch_core as core;

pub mod bootfs;
pub mod buffer;
pub mod engine;
pub mod error;
pub mod event;
pub mod grow;
pub mod image;
pub mod overlay;
pub mod partfile;
pub mod platform;
pub mod preset;
pub mod profile;
#[cfg(feature = "rpiboot")]
pub mod rpiboot;
pub mod target;
pub mod tools;
mod unpack;

pub use error::{Error, Result};
