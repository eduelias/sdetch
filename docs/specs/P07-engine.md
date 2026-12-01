# P07: Engine and file targets

- **Needs:** P03, P04
- **Evidence:** tested
- **PORT:** `src/writer.rs`, `src/ui.rs`, and from `src/main.rs` the functions `etch`,
  `print_plan`, `map`, `prepare_target`

## Outcome

`sdetch info IMAGE` shows what flashing an image would write, and
`sdetch flash IMAGE --target-file FILE` flashes it into a regular file with read-back
verification. The engine is a library a GUI could drive: it takes a job, reports progress as
events, and can be cancelled.

## Files

| File | Action |
|---|---|
| `crates/sdetch/Cargo.toml` | modify: dependencies `xxhash-rust` (feature `xxh3`), `rustix` (feature `fs`); dev-dependency `fatfs` |
| `crates/sdetch/src/lib.rs` | modify: module lines |
| `crates/sdetch/src/error.rs` | create |
| `crates/sdetch/src/event.rs` | create |
| `crates/sdetch/src/image.rs` | create |
| `crates/sdetch/src/overlay.rs` | create |
| `crates/sdetch/src/target.rs` | create |
| `crates/sdetch/src/buffer.rs` | create |
| `crates/sdetch/src/engine.rs` | create |
| `crates/sdetch/src/platform/mod.rs` | create |
| `crates/sdetch/tests/common/mod.rs`, `crates/sdetch/tests/common/tools.rs` | create |
| `crates/sdetch/tests/flash_file.rs` | create |
| `crates/sdetch-cli/Cargo.toml` | modify: dependencies `indicatif`, `ctrlc`; dev-dependency `fatfs` |
| `crates/sdetch-cli/src/main.rs` | modify |
| `crates/sdetch-cli/src/ui.rs` | create |
| `crates/sdetch-cli/tests/cli.rs` | create |
| `docs/specs/README.md` | modify: status of P07 |

## Contract

### `error.rs`

```rust
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("{what}: {source}")]
    Io { what: String, #[source] source: std::io::Error },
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
}
pub type Result<T> = std::result::Result<T, Error>;
```

Later phases add variants; each says which.

### `event.rs`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase { Write, Verify }

#[derive(Clone, Debug)]
pub enum Event {
    Started { phase: Phase, total: u64 },
    Advanced { phase: Phase, done: u64 },          // cumulative bytes
    Finished { phase: Phase, bytes: u64, elapsed: std::time::Duration },
}
```

### `image.rs`

```rust
pub struct Image { /* path, file, size, layout: private */ }
impl Image {
    pub fn open(path: &Path) -> Result<Image>;
    pub fn path(&self) -> &Path;
    pub fn file(&self) -> &File;
    pub fn size(&self) -> u64;
    pub fn layout(&self) -> &Layout;
}

pub struct FileSource<'a>(pub &'a File);           // ReadAt, Error = std::io::Error

pub enum FsKind { Ext(UsedMap), Other }
pub struct PartInfo { pub partition: Partition, pub fs: FsKind }
pub fn inspect(image: &Image) -> Result<Vec<PartInfo>>;
```

`Image::open`: the size is not a multiple of 512, or is 0: `Error::Image`. The layout comes
from `ptable::read_layout`. `inspect` calls `ext4::used_map` on every partition of a
`Layout::Table`; `None` is `FsKind::Other`. For `Layout::Opaque` it returns an empty vector.

### `overlay.rs`

```rust
pub enum OverlayData { Mem(Vec<u8>), File(File) }

/// Replaces the disk bytes of `region`. Byte 0 of `data` is disk byte `region.off()`.
/// `need`: the absolute disk ranges inside `region` that must be written, sorted by offset.
pub struct Overlay { pub region: Range, pub need: Vec<Range>, pub data: OverlayData }
```

### `target.rs`

```rust
pub trait Target: Sync {
    fn write_all_at(&self, buf: &[u8], off: u64) -> std::io::Result<()>;
    fn read_exact_at(&self, buf: &mut [u8], off: u64) -> std::io::Result<()>;
    fn sync(&self) -> std::io::Result<()>;
}
impl Target for File { /* FileExt, sync_all */ }
```

### `buffer.rs`

`pub struct AlignedBuf` with `new(cap: usize)`, `slice(&self, len)`, `slice_mut(&mut self,
len)`: a `Vec<u8>` of `cap + 4096` zero bytes and the offset
`vec.as_ptr().align_offset(4096)`; the slices start at that offset. No `unsafe`.

### `platform/mod.rs`

`pub fn set_uncached(f: &File)`: on macOS sets `F_NOCACHE` on the descriptor through
`rustix::fs` and ignores an error; on every other system does nothing.

### `engine.rs`

```rust
pub const CHUNK: u64 = 4 << 20;

pub struct Job {
    pub image: Image,
    pub overlays: Vec<Overlay>,
    pub logical_size: Option<u64>,     // None = image size
    pub full: bool,                    // write every byte of the image
    pub verify: bool,
    pub tail_wipe: bool,
}

pub enum Note { Full(FullReason), Mismatched(u32), Replaced }
pub struct PartReport {
    pub partition: Partition,
    pub ext_block_size: Option<u64>,   // Some for ext2/3/4
    pub written: u64,
    pub note: Option<Note>,
}

pub struct Prepared {
    pub plan: Plan,
    pub parts: Vec<PartReport>,
    pub image_size: u64, pub logical_size: u64, pub disk_size: u64,
}

pub struct Report {
    pub written: u64, pub verified: bool,
    pub write_time: Duration, pub verify_time: Option<Duration>,
}

pub fn prepare(job: &Job, disk_size: u64) -> Result<Prepared>;
pub fn run(job: &Job, prep: &Prepared, target: &dyn Target,
           on_event: &(dyn Fn(Event) + Sync), cancel: &AtomicBool) -> Result<Report>;
```

**`prepare`:**

1. `logical = job.logical_size.unwrap_or(image.size())`. `logical > disk_size`:
   `DoesNotFit { image: logical, disk: disk_size }`.
2. `infos = inspect(&job.image)`, or empty when `job.full`.
3. `used`: `(partition.index, &map.ranges)` for every `FsKind::Ext(map)`.
4. `image_need = plan::image_need(layout, image.size(), &used)`.
5. Overlay `i` of `job.overlays` becomes `OverlayNeed { id: i, region, need }`. The
   `OverlayNeed`s are then sorted by region offset (the id stays the index in
   `job.overlays`), so callers may add overlays in any order. A `Mem` whose length differs
   from `region.len()`, or a `File` shorter than `region.len()`: `Error::Image`.
   Overlapping regions surface as `Error::Plan` from step 6.
6. `plan::build` with `tail_wipe = TAIL_WIPE` when `job.tail_wipe`, else 0. An error is
   `Error::Plan`.
7. `parts`: one `PartReport` per partition of the layout. `ext_block_size` is
   `Some(map.block_size)` for an ext map that is not full, else `None`. `written` is the
   number of plan bytes inside the partition's range. `note`: `Replaced` when an overlay region contains
   the partition's offset; else `Full(reason)` when the map is full; else `Mismatched(n)`
   when `n > 0`.

**`run`** is the port source's `write_and_verify`, with these changes and no others:

| # | Change |
|---|---|
| C1 | No printing and no progress bars. `Started`, `Advanced` (after every chunk, cumulative) and `Finished` events instead, for `Phase::Write` and, when `job.verify`, `Phase::Verify`. |
| C2 | The chunk list is `range::chunks(seg.range, CHUNK)` for every segment of `prep.plan`, in order. |
| C3 | Chunk bytes: `Src::Image` reads the image file at the chunk offset; `Src::Overlay(i)` reads `job.overlays[i].data` at `chunk offset - region.off()`; `Src::Zero` is zeros. |
| C4 | The target is `&dyn Target`. The caller sets up caching; `run` does not call `set_uncached`. |
| C5 | Buffers are `AlignedBuf`. |
| C6 | `cancel` is read before every chunk write and every verify read; when set, return `Error::Cancelled`. The reader thread stops when the channel closes. |
| C7 | A hash mismatch returns `VerifyMismatch { off, len }` of the chunk. |
| C8 | `target.sync()` runs once after the last write; its error is ignored, as in the port source. Read-back is the check that counts. |

### CLI

`ui.rs` is the port source's `ui.rs` without `attention`.

```text
sdetch info IMAGE [--full]
sdetch flash IMAGE --target-file FILE [--target-size BYTES] [--yes] [--no-verify] [--full]
```

- `info` runs `prepare` with `disk_size = image size` and `tail_wipe = false`, then prints:
  the file name and size; the layout (MBR, GPT, or the `Opaque` reason and "written in
  full"); one line per `PartReport` (index, type id, size, bytes written, note); the total
  bytes written, as a number and as a percentage of the image; the number of segments.
- `flash`: `--target-file` and `--target-size` are hidden options (default size
  16 000 000 000). Without `--target-file`, exit 1 with "no disk support in this build yet".
  The path is refused when it starts with `/dev/` or exists and is not a regular file. The
  file is created if missing and extended to the target size. Print the plan as `info`
  does, ask "Everything on the target will be replaced. Write it?" unless `--yes`, then
  `run` with `verify = !no_verify`, `tail_wipe = true`. Draw one `indicatif` bar per phase
  from the events. Print bytes written, whether verified, and the elapsed time.
- Ctrl-C sets the cancel flag (`ctrlc`). `Error::Cancelled` prints "stopped: the target is
  partly written" and exits 130. Any other error prints `error: <chain>` and exits 1.

## Tests

`tests/common/mod.rs` builds fixture images in a temporary directory:

- `plain_image()`: MBR, two partitions of type `0xDA` (1 MiB and 3 MiB) filled with
  pseudo-random bytes, first partition at sector 2048. Needs no tool.
- `linux_image()`: MBR, partition 1 type `0x0C`, 16 MiB at sector 2048, formatted with
  `fatfs::format_volume` and holding `hello.txt`; partition 2 type `0x83`, 48 MiB, made
  with `mke2fs -t ext4 -b 4096` and filled like P03's fixture. Needs e2fsprogs.

`tests/flash_file.rs`. "Target" is a file pre-filled with `0xA5`, 8 MiB larger than the
image, unless stated.

| Test | Asserts |
|---|---|
| `plain_roundtrip` | target `[0, image size)` equals the image; the last 64 KiB are zero; the bytes between are still `0xA5`; `report.written == prep.plan.bytes()`; `report.verified` |
| `ext_is_trimmed` | on `linux_image`: partition 2 read from the target passes `e2fsck -fn` and returns its files byte for byte; at least one 4096-byte block inside partition 2 is still all `0xA5`; `hello.txt` reads back through `fatfs` |
| `full_writes_everything` | `job.full`: target `[0, image size)` equals the image |
| `overlay_replaces_partition` | a `Mem` overlay over partition 1 of `plain_image`: the target holds the overlay bytes there and image bytes elsewhere |
| `verify_catches_corruption` | a `Target` over a `Mutex<Vec<u8>>` that flips one bit on reads covering a chosen offset: `Err(VerifyMismatch)` whose range contains the offset |
| `cancel_stops` | the event callback sets the flag on the first `Advanced`: `Err(Cancelled)` |
| `too_small` | `prepare` with a disk one sector smaller than the image: `Err(DoesNotFit)` |
| `events_are_ordered` | per phase: one `Started`, `Advanced` values that only grow, last `done == total`, one `Finished` |

`crates/sdetch-cli/tests/cli.rs`, using `env!("CARGO_BIN_EXE_sdetch")`. It shares the
engine's fixture builders with
`#[path = "../../sdetch/tests/common/mod.rs"] mod common;` (no copy):

- `info` on `plain_image` exits 0 and prints both partition sizes.
- `flash --target-file <tmp> --target-size <n> --yes` exits 0 and the file matches.
- `flash --target-file /dev/null --yes` exits 1.
- `flash` without `--target-file` exits 1.

## Done when

- [ ] `SDETCH_REQUIRE_TOOLS=1 cargo test -p sdetch -p sdetch-cli` passes.
- [ ] `grep -rn "println\|eprintln\|print!" crates/sdetch/src` finds nothing.
- [ ] `scripts/verify.sh` exits 0.
