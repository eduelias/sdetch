# P12: Grow

- **Needs:** P11
- **Evidence:** tested
- **PORT:** `src/fit.rs`

## Outcome

`sdetch flash --grow` makes the image's last partition and its ext4 filesystem fill the
target before writing, so the device does not have to resize on first boot. It works on a
`PartFile`; the image file is never changed.

## Files

| File | Action |
|---|---|
| `crates/sdetch/src/lib.rs` | modify: `pub mod grow;` |
| `crates/sdetch/src/grow.rs` | create |
| `crates/sdetch/tests/grow.rs` | create |
| `crates/sdetch-cli/src/main.rs` | modify |
| `crates/sdetch-cli/tests/cli.rs` | modify |
| `README.md` | modify: the option |
| `docs/specs/README.md` | modify: status of P12 |

## Contract

```rust
pub struct Grown {
    pub head: Overlay,          // the first 4096 bytes of the disk, with the new MBR entry
    pub logical_size: u64,      // end of the grown partition
    pub old_len: u64,
    pub new_len: u64,
}

/// Grow the filesystem in `part` to fill a disk of `disk_size` bytes. `None`: nothing to do.
pub fn grow(image: &Image, part: &mut PartFile, disk_size: u64) -> Result<Option<Grown>>;

pub fn last_partition(image: &Image) -> Result<Partition>;
```

Behaviour is the port source's `fit` and `apply`, with these changes and no others:

| # | Change |
|---|---|
| C1 | The partition file is the `PartFile` passed in (already extracted, possibly already edited by P11). `grow` does not extract. |
| C2 | `e2fsck -fy` and `resize2fs` run directly from `tools::e2fsprogs`, not in a container. `e2fsck` exit codes 0 and 1 are success. A failure is `Error::Tool`. |
| C3 | A GPT layout, or an `Opaque` one: `Error::Unsupported("grow needs an MBR image")`. The last partition is not ext2/3/4: `Error::Unsupported("grow needs an ext4 last partition")`. `part` is not the last partition: `Error::Image`. |
| C4 | The "sectors left after the partition" check is dropped. |
| C5 | On success: `part.set_region(Range(offset, new_len))`; `head` is an `Overlay` with `region = [0, 4096)`, `need` that one range, `data = Mem` (the image's first 4096 bytes with the partition's sector count replaced). |
| C6 | Nothing is printed. |

`disk_size < image.size()` returns `Error::DoesNotFit` before anything else.

Kept: `new_len = ((disk_size - TAIL_WIPE) - offset) / block_size * block_size`, with checked
subtraction (a `None` means nothing to grow); `None` when `new_len <= old_len`; the error when `new_len / 512` exceeds `u32::MAX`; the check after
resizing that the file length is `new_len` and the superblock's block count is
`new_len / block_size`.

`last_partition`: the highest-offset partition of a `Layout::Table`; no partition:
`Error::Image`.

### CLI

`--grow` on `flash`. Order:

1. `last = grow::last_partition(&image)`.
2. With `--preset rootfs` and the root partition being `last`: use that `PartFile` after
   `rootfs::apply`. Otherwise `PartFile::extract(&image, &last)`.
3. `grow(&image, &mut part, disk_size)`.
4. `Some(g)`: `job.overlays` gets `g.head` and `part.into_overlay()`;
   `job.logical_size = Some(g.logical_size)`. Print "last partition grown from X to Y".
   `None`: print "the last partition already fills the target"; the `PartFile` is used as an
   overlay only if the rootfs preset edited it.

The head overlay owns the disk bytes `[0, 4096)`, so no partition may start there: if a
partition starts below byte 4096, `grow` returns
`Error::Unsupported("grow needs the first partition at or after sector 8")`.

## Tests

`tests/grow.rs` (needs e2fsprogs), on `common::linux_image()`:

| Test | Asserts |
|---|---|
| `grows_to_target` | target 64 MiB larger than the image: the MBR on the target gives partition 2 the new sector count; partition 2 read from the target passes `e2fsck -fn`; `dumpe2fs -h` reports `new_len / 4096` blocks; the files read back byte for byte |
| `nothing_to_grow` | target equal to the image size plus 64 KiB: `None` |
| `image_untouched` | the image file's bytes are unchanged |
| `with_rootfs_preset` | on `rootfs_image()` with a hostname profile and `--grow`: both the new size and the new `/etc/hostname` are on the target |
| `gpt_refused` | a GPT image gives `Unsupported` |

`crates/sdetch-cli/tests/cli.rs` (needs e2fsprogs; P11 left the CLI path of its preset
untested, so both are covered here):

- `flash --target-file <tmp> --target-size <n> --yes --preset rootfs --profile <hostname
  only>` on `rootfs_image()` exits 0, and `/etc/hostname` read from the target with
  `debugfs` holds the new name.
- The same with `--grow` and a target 64 MiB larger than the image exits 0, and the MBR on
  the target gives partition 2 the grown sector count.
- `--root-part 2` without `--preset rootfs` exits 1.

## Done when

- [ ] `SDETCH_REQUIRE_TOOLS=1 cargo test -p sdetch --test grow` passes.
- [ ] `scripts/verify.sh` exits 0.
