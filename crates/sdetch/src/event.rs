#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Unpacking a compressed image; the numbers are compressed bytes.
    Unpack,
    Write,
    Verify,
}

#[derive(Clone, Debug)]
pub enum Event {
    Started {
        phase: Phase,
        total: u64,
    },
    /// `done` is cumulative bytes.
    Advanced {
        phase: Phase,
        done: u64,
    },
    Finished {
        phase: Phase,
        bytes: u64,
        elapsed: std::time::Duration,
    },
}
