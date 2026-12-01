# P14: Compressed images

- **Needs:** P07
- **Evidence:** tested

## Outcome

`sdetch` accepts `.xz`, `.gz` and `.zst` images as they are downloaded. The image is
unpacked to a temporary raw file first, because trimming and customization need random
access; everything after that is unchanged.

## Files

| File | Action |
|---|---|
| `crates/sdetch/Cargo.toml` | modify: dependencies `liblzma`, `flate2`, `zstd` |
| `crates/sdetch/src/image.rs` | modify |
| `crates/sdetch/src/unpack.rs` | create |
| `crates/sdetch/src/lib.rs` | modify: `mod unpack;` |
| `crates/sdetch/src/event.rs` | modify: `Phase::Unpack` |
| `crates/sdetch/tests/compressed.rs` | create |
| `crates/sdetch-cli/src/main.rs` | modify: draw the unpack bar; pass the cancel flag |
| `README.md` | modify: accepted formats |
| `docs/specs/README.md` | modify: status of P14 |

## Contract

```rust
impl Image {
    /// As `open`, and unpacks a compressed file first.
    pub fn open_with(path: &Path, on_event: &dyn Fn(Event), cancel: &AtomicBool)
        -> Result<Image>;
}
```

`Image::open(path)` becomes `open_with` with a callback that does nothing and a flag that is
never set.

**Format**, from the first bytes of the file, not from its name:

| First bytes | Format |
|---|---|
| `FD 37 7A 58 5A 00` | xz |
| `1F 8B` | gzip |
| `28 B5 2F FD` | zstd |
| `50 4B 03 04` | zip: `Error::Image("zip archives are not supported; unpack the image first")` |
| anything else | raw |

**Unpacking** (`unpack.rs`):

1. Create `.<file name>.sdetch-<pid>.raw` in the image's directory, or in
   `std::env::temp_dir()` when that directory is not writable.
2. Stream the decoder's output into it in 1 MiB pieces. A piece that is all zeros is skipped
   with a seek, so the file stays sparse; set the final length at the end.
3. Events: `Started { Unpack, total: compressed size }`, `Advanced { Unpack, done:
   compressed bytes read }` after each piece, `Finished`.
4. `cancel` is read before each piece; when set, remove the file and return `Cancelled`.
5. Remove the path once the file is open; the handle keeps the data. Any error removes the
   file.
6. A file made of several concatenated streams (xz, zstd) or members (gzip) is read to the
   end.

The `Image` then has `file` = the unpacked handle, `size` = the unpacked length, and
`path()` = the original path. The size rule of `Image::open` applies to the unpacked length.

## Tests

`tests/compressed.rs`, compressing `common::plain_image()` in the test with the same crates:

| Test | Asserts |
|---|---|
| `xz`, `gzip`, `zstd` | `open` gives an image whose size and bytes equal the original; no `.sdetch-` file remains in the directory afterwards |
| `sparse` | a 64 MiB image of zeros with one non-zero sector, as xz: the bytes match |
| `truncated` | each format cut in half gives an error and leaves no temporary file |
| `zip_refused` | a file starting with `PK\x03\x04` gives `Error::Image` |
| `cancel` | a flag set by the first `Advanced` gives `Cancelled` and leaves no temporary file |
| `flash_from_xz` | `prepare` and `run` to a target file give the same target as from the raw image |

`crates/sdetch-cli/tests/cli.rs` is not changed; `info` on a `.xz` is covered here through
the library.

## Done when

- [ ] `cargo test -p sdetch --test compressed` passes.
- [ ] `scripts/verify.sh` exits 0.
