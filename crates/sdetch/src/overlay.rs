use sdetch_core::range::Range;
use std::fs::File;

pub enum OverlayData {
    Mem(Vec<u8>),
    File(File),
}

/// Replaces the disk bytes of `region`. Byte 0 of `data` is disk byte `region.off()`.
/// `need`: the absolute disk ranges inside `region` that must be written, sorted by offset.
pub struct Overlay {
    pub region: Range,
    pub need: Vec<Range>,
    pub data: OverlayData,
}
