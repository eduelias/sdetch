# sdetch: a verifiable disk image etcher

*   **Author:** Eduardo Elias Saleh
*   **Status:** Draft
*   **Date:** 2026-12-01

--------------------------------------------------------------------------------

## Overview

sdetch writes operating-system images to SD cards, USB sticks and Compute Module eMMCs. It
is a Rust library with a command-line tool on top, for the job balenaEtcher and Raspberry Pi
Imager do. It starts from an existing private tool that already etches one family of images
to one kind of board on macOS; this design turns the etching part of that tool into a
general, open-source one.

Two things set it apart. It writes only the blocks a filesystem uses and can adjust the
image on the way to the disk (boot files, first-boot settings, partition size) without
changing the image file. And the part that decides what gets written where is small, has no
dependencies, and is covered by machine-checked proofs.

The implementation is done by AI coding agents from the specs in
[`docs/specs/`](../specs/README.md). This document says why; the specs say exactly what.

## The Problem

Writing an image to a disk is a destructive operation with three ways to hurt the user:
writing the wrong disk, writing wrong bytes, and reporting success when the disk does not
hold the image. Existing etchers handle these with tests and care. They are also large
desktop applications, and their customization is tied to one vendor's images.

The existing private tool solved the mechanics (USB boot of a Compute Module, sparse
writing from ext4 block bitmaps, read-back verification, growing the root partition on the
host, a root helper so the user is not prompted on every run) but only for its own images,
its own board and macOS, with safety checks hard-coded to that board.

The proposal: keep those mechanics, make them general, and move every decision that can
destroy data into a pure kernel whose properties are proved (Lean 4) or model-checked on the
real code (Kani). Agents write the code and the proofs; a script, not a reviewer, decides
whether a proof counts.

## Goals

*   Flash a raw or compressed image to a removable disk on macOS with read-back
    verification, from one command.
*   Refuse every disk that is internal, holds the running system, is virtual, read-only, or
    larger than a limit, by one policy function that is checked exhaustively.
*   Write only what is needed: used ext2/3/4 blocks, every other partition and gap in full.
*   Never write a byte unless a checker with a Lean soundness proof accepted the whole write
    plan.
*   Customize at flash time without touching the image file: files on the FAT boot
    partition, a profile rendered as cloud-init or as a Raspberry Pi first-run script, files
    in the ext4 root filesystem, and growing the last partition to the disk.
*   Boot a Raspberry Pi Compute Module over USB into mass-storage mode.
*   An optional root helper that removes the per-run authorization prompt and applies the
    same policy.
*   A library API a GUI can drive later: a job in, events out, cancellable, no printing.
*   Every phase of the work has a spec an agent can execute without making a design choice,
    and a gate a script can evaluate.

## Non-Goals

*   A graphical interface. The library is shaped for one; none is built.
*   Linux and Windows disk access. The crate builds and tests on Linux, and disk access sits
    behind one trait; only macOS is implemented.
*   Proving the I/O. File and device reads and writes, USB transfers, and the third-party
    crates (`fatfs`, the decompressors, `nusb`) are tested, not proved. Read-back
    verification is the runtime check on the write path.
*   Proving that the Rust code equals the Lean model. Kani checks each Rust step function
    for all inputs, and a differential test compares the Rust list functions with the
    compiled model.
*   Disks with 4096-byte logical sectors; GPT backup-header relocation; growing GPT images;
    zip archives; downloading images; an OS catalogue.
*   Creating users or setting passwords inside an ext4 root filesystem.
*   Migrating the private tool onto this library. That happens in its own repository.

## Open Questions

*   **Name**: `sdetch` is a working name. On 2026-12-01 no crate of that name was listed
    on crates.io. A rename touches crate names, the binary, the helper paths and the Lean
    namespace.
*   **Does a current Raspberry Pi OS image ship cloud-init files on its boot partition?**
    `--preset auto` detects cloud-init by the presence of `user-data` or `meta-data` there.
    Raspberry Pi Imager does not detect; it reads the mode from its OS catalogue. If the
    image ships neither file, users must pass `--preset cloud-init`. P10's human steps
    settle this.
*   **SELinux labels of the root filesystem preset** come from a fixed table that has not
    been checked on a booted system. P11's human steps settle this; the preset is marked
    experimental until then.
*   **`/boot/firstrun.sh` on Bookworm**: Imager's source uses `/boot/...` while Bookworm
    mounts the boot partition at `/boot/firmware`. P15's human steps settle whether the
    image bridges that.

## Critical User Journeys (CUJs)

### CUJ 1: Flash a card

*   **Given**: a Mac, a downloaded `.img.xz`, an SD card in a USB reader.
*   **When**: the user runs `sdetch flash image.img.xz`, picks the card from the list,
    confirms, and authorizes with Touch ID.
*   **Then**: the image is unpacked, the used blocks are written and read back, the card is
    ejected, and the tool reports bytes written and verified. The internal disk was never
    offered.

### CUJ 2: Flash with first-boot settings

*   **Given**: a profile file with a user, an SSH key and Wi-Fi; an image with cloud-init.
*   **When**: the user runs `sdetch flash image.img --profile lab.toml`.
*   **Then**: the card boots, joins the network and accepts the key. The image file on the
    Mac is byte-for-byte unchanged. The password in the profile was written only as a hash.

### CUJ 3: Flash a Compute Module

*   **Given**: a Compute Module on a carrier board in USB boot mode, connected by USB.
*   **When**: the user runs `sdetch flash image.raw --rpiboot --grow`.
*   **Then**: the module is booted into mass-storage mode, its eMMC is written and verified
    with the last partition already filling the eMMC, and the module boots from it.

### CUJ 4: Refuse the wrong disk

*   **Given**: the same setup as CUJ 1.
*   **When**: the user runs `sdetch flash image.img --disk disk0 --yes`.
*   **Then**: the tool exits with "disk0 is refused: Internal" and has opened nothing.

### CUJ 5: An agent implements a phase

*   **Given**: a fresh agent session in the repository, told "do P04".
*   **When**: it reads the ground rules and `P04-plan.md`, writes the listed files, and runs
    `scripts/verify.sh`.
*   **Then**: the gate passes only if the Lean statement `planCheck_sound` is proved without
    `sorry` against the frozen statement file, the Kani harnesses succeed, and the tests
    pass. The agent made no design choice and edited no file outside its list.

## Technical Plan (Architecture)

### Components

```text
                       sdetch-cli            sdetch-grant (root helper)
                           |                      |
                        sdetch (engine)           |
   image, unpack, engine, bootfs, profile,        |
   presets, partfile, grow, rpiboot, platform     |
                           |                      |
                        sdetch-core (kernel) -----+
   range, ptable, ext4, plan, policy, bootpath, crc32
                           :
                     proofs/ (Lean 4)   model, statements, proofs, oracle
```

*   **`sdetch-core`, the kernel.** Pure functions over byte ranges and byte slices. No
    dependencies, no I/O, no `unsafe`, and it cannot panic: Clippy lints forbid indexing,
    unchecked arithmetic and `unwrap`. It decides which bytes go where (`plan`), which disk
    is acceptable (`policy`), and which boot-partition path is acceptable (`bootpath`).
*   **`sdetch`, the engine.** Everything that touches the world: files, decompression,
    filesystem editing, the write and verify loops, disks, USB. It builds the inputs of the
    kernel and executes the plan the kernel returns.
*   **`sdetch-cli`.** Argument parsing, prompts, progress bars.
*   **`sdetch-grant`.** A root helper that depends on the kernel only.
*   **`proofs/`.** A Lean 4 project: a model of the kernel's algorithms, the statements
    about it, and their proofs.

### Data flow of a flash

```text
image file --unpack--> raw image --read_layout--> Layout
                                   --used_map (per ext partition)--> used ranges
boot files / profile --bootfs--> Overlay(Mem)   \
rootfs preset, grow  --partfile--> Overlay(File) +--> PlanInput --build--> segments
                                                                    |
                                                         plan::check (proved sound)
                                                                    |
disk --policy::check--> open --write chunks--> read back, compare hashes --> eject
```

An **overlay** replaces a region of the disk with bytes that are not in the image file: an
edited boot partition held in memory, an edited or grown root partition in a temporary
file, a patched partition table. The image file is opened read-only and never modified.

### The verified-checker pattern

The plan builder aligns and merges ranges, removes overlay regions and adds the tail wipe.
Proving that builder correct for all inputs is expensive. Instead:

1.  `plan::check` examines a finished plan against its input. It is a few linear scans.
2.  The Lean statement `planCheck_sound` says what a plan that passes guarantees: every disk
    byte is written at most once; every write is inside the disk and sector-aligned; image
    reads stay inside the image; overlay writes stay inside their region; no overlay region
    receives image bytes; every needed image byte and every needed overlay byte is written
    from the right source.
3.  `Plan` has a private constructor: the only way to get one is `build`, which ends with
    `check` and fails if it says no.
4.  The engine's `run` takes a `Plan`. So nothing is written unless `check` accepted.

A builder bug then produces a refused flash, not a damaged disk. The builder is covered by
property tests that also confirm it never fails `check` on valid input.

### Four levels of evidence

| Level | About | Covers | Tool |
|---|---|---|---|
| proved | the Lean model, all inputs | range algebra, bitmap runs, chunking, plan check | Lean 4 |
| checked | Rust step functions, all inputs | one step of each range algorithm; header and superblock parsing; the disk policy | Kani |
| tested | the Rust code, sample inputs | ext4 against e2fsprogs, the engine against file targets, model against code | cargo test |
| human | the real world | disks, Touch ID, USB boot, booted images | hardware log |

Kani and Lean split the work along the loop. Every list algorithm in the kernel is a short
loop over a **step function** with no loop and no allocation (`cut_one`, `widen`,
`merge_step`, `cover_step`, `chunk_step`, `run_step`, `seg_vs_overlay`). Kani checks each
step on the real code for every `u64` input, overflow included, in seconds. Lean proves by
induction what the steps add up to for lists of any length. This split is forced as much as
chosen: measured with Kani 0.68, a harness over a `Vec`-returning function ran out of
memory at two symbolic ranges.

The Lean model uses natural numbers; the Rust code uses `u64` capped at
`MAX_OFFSET = 2^60`. The oracle test (P05) compiles the model and compares it with the Rust
list functions on random inputs. Together: the algorithm is right for all inputs (Lean),
each step of the code is right for all inputs (Kani), the loops around the steps match the
model where tested (oracle), and the code cannot panic (lints).

What "everything is proved" cannot honestly mean here is stated under Non-Goals. The trusted
base is: the Lean kernel, Kani and CBMC, rustc, the operating system's read and write, the
XXH3 hash for read-back comparison, the truth of the image's own ext4 bitmaps, and the
third-party crates.

### Keeping agents honest

*   The Lean model, statements, examples and audit file are **frozen**: their hashes are in
    `proofs/FROZEN.sha256`, and `scripts/check-proofs.sh` refuses to run if one differs. An
    agent can add proofs but cannot weaken what is being proved.
*   A theorem counts as proved only if `#print axioms` lists nothing beyond `propext`,
    `Classical.choice` and `Quot.sound`. That excludes `sorry`, new axioms and
    `native_decide`.
*   Every Kani harness ends in a `kani::cover!`, so a harness made vacuous by its
    assumptions is visible, and each is shown to fail on a deliberately broken function.
*   Each spec lists the files a phase may write.
*   The statements were sanity-checked before freezing: the model is pinned to the existing
    code's behaviour by `#guard` examples that run at build time, and each statement was
    evaluated on all small inputs by brute force.

### Disk safety

`policy::check` is one function over nine facts. The CLI calls it before listing a disk as
writable, again before opening it, and compares the facts once more after the user
confirms. The root helper calls the same function as root, on facts it reads itself, and
re-reads them after granting; a change revokes the grant. A fact the operating system does
not report takes the value that makes the check refuse.

### Customization

One profile file, several ways to apply it, chosen by `--preset`:

| Preset | Mechanism | For |
|---|---|---|
| `cloud-init` | `user-data`, `network-config`, `meta-data` on the FAT boot partition | Ubuntu, current Raspberry Pi OS |
| `rpi-firstrun` | `firstrun.sh` plus a kernel command-line entry | Raspberry Pi OS Bullseye and Bookworm |
| `rootfs` | files written into the ext4 root with `debugfs` | images with no first-boot mechanism |

`--put LOCAL=DEST` drops any file on the boot partition and covers everything else.
cloud-init files are emitted as JSON, which YAML parsers accept, so no value needs manual
quoting. Plain passwords in a profile are hashed before they are written.

## Alternatives Considered

### Alternative A: Translate the Rust code to Lean (Aeneas) and prove the code itself

*   **Pros**: the proofs would be about the real code, with no model in between and no need
    for the oracle test.
*   **Cons**: the toolchain (Charon, Aeneas) is not installed and supports a subset of safe
    Rust; the kernel would have to be written to fit that subset, and every agent session
    would depend on a research toolchain building.
*   **Reason for Rejection**: Rejected by author: a hand-written model plus Kani plus a
    differential test gives most of the assurance with tools already installed (Lean 4.36,
    Kani 0.68). The kernel is small and pure, so adopting Aeneas later stays possible.

### Alternative B: Prove the plan builder instead of a checker

*   **Pros**: no runtime check; a proof that `build` always succeeds on valid input.
*   **Cons**: the builder composes sorting, alignment, merging and subtraction; its proof is
    several times larger than the checker's, and every change to the builder would need the
    proof redone.
*   **Reason for Rejection**: Rejected by author: the checker gives the safety property for
    any builder, costs one linear pass at run time, and keeps the proof small enough for an
    agent to finish. Builder completeness is left to property tests because its failure
    mode is a refusal, not data loss.

### Alternative C: Kani only, no Lean

*   **Pros**: one tool; proofs are about the Rust code.
*   **Cons**: bounded in list length, and in practice not even that: a harness over two
    symbolic ranges and a `Vec` result ran out of memory.
*   **Reason for Rejection**: Rejected by author: list algorithms need induction to be
    proved for every length, and Lean gives that. Kani stays for what it is good at: the
    real code of loop-free steps, overflow, parsers over fixed-size headers, and the finite
    policy function.

### Alternative D: Keep the root helper as a shell script

*   **Pros**: fifty lines, readable by anyone, no build step.
*   **Cons**: a second copy of the disk policy, in a language the proof tools do not reach.
*   **Reason for Rejection**: Rejected by author: the helper runs as root and decides which
    disk a user may overwrite. A Rust helper calls the one checked `policy::check`.

### Alternative E: Edit the root filesystem by mounting it

*   **Pros**: real kernel filesystem semantics, extended attributes and ownership for free.
*   **Cons**: needs root on Linux and a privileged Linux virtual machine on macOS.
*   **Reason for Rejection**: Rejected by author: `debugfs` works unprivileged on a file on
    both systems. Its limits (a fixed SELinux label table, no in-place edits) are accepted
    and stated; the preset is experimental until checked on booted systems.

### Alternative F: Stream compressed images straight to the disk

*   **Pros**: no temporary file, less disk space, what other etchers do.
*   **Cons**: no random access, so no block trimming, no boot-partition editing, no grow.
*   **Reason for Rejection**: Rejected by author: every distinguishing feature needs random
    access. Unpacking first costs disk space and time once.

--------------------------------------------------------------------------------

## Non-Functional Requirements

*   **Security**: the engine and the helper run system commands by absolute path; the
    helper clears its environment. The helper's configuration must be root-owned. Profiles
    may hold secrets: the tool never prints a profile value or a file's contents, `Debug`
    output redacts them, and plain passwords are written only as SHA-512 crypt hashes. A
    Wi-Fi passphrase is written to the target as given, because the target needs it.
*   **Data safety**: the image file is opened read-only. Temporary files (unpacked image,
    partition copy) are unlinked as soon as they are open and removed on every error path.
    A cancelled or failed flash leaves the target partly written and says so.
*   **Performance**: 4 MiB chunks, uncached I/O, a reader thread ahead of the writer, as in
    the tool this starts from. The plan check adds linear passes over a few thousand
    ranges. No performance target is set beyond "not slower than the starting point".
*   **Licensing**: Apache-2.0 for the whole project; the USB boot module is a port of
    Apache-2.0 code. The two Raspberry Pi firmware files are redistributed in binary form
    under their own licence and can be left out with a Cargo feature.

--------------------------------------------------------------------------------

### Additional Resources

*   [`docs/specs/00-ground-rules.md`](../specs/00-ground-rules.md): the rules every phase
    follows.
*   [`proofs/Sdetch/Statements.lean`](../../proofs/Sdetch/Statements.lean): every statement
    to prove.
*   Raspberry Pi Imager source (`src/customization_generator.cpp`, `src/cmdline_params.h`,
    main branch, read 2026-12-01): the cloud-init and first-run mechanisms.
*   `raspberrypi/usbboot`: the USB boot protocol and the mass-storage firmware.

### Future Improvements

*   **Linux disks**: an implementation of the `Platform` trait over udisks2 and polkit.
*   **Aeneas**: proofs about the Rust code itself, replacing the oracle test.
*   **ext4 as a model**: a Lean model of the group scan, so the used-block map is proved
    against the bitmaps and not only tested against e2fsprogs.
*   **A GUI** on the engine's job and event API.
*   **Passwords and users in the root filesystem preset.**

--------------------------------------------------------------------------------

## Detailed Implementation Plan

The work is sixteen phases. Each has a spec in [`docs/specs/`](../specs/README.md) that
lists every file it creates or modifies, the contract, the proof obligations, the tests and
a "Done when" checklist. Those file lists are the write allowlist of each phase and are not
repeated here.

### Target Files to Create/Modify

#### 1. `docs/specs/P00-scaffold.md` to `docs/specs/P06-policy.md` (Create)

*   **Type / Scope**: Workspace, the kernel crate `crates/sdetch-core/`, the Lean proofs in
    `proofs/Sdetch/Proofs.lean`, the oracle `proofs/Oracle.lean`.
*   **Proposed Changes**: P00 workspace and `scripts/verify.sh`; P01 ranges; P02 partition
    tables; P03 ext4 used blocks; P04 plan and plan check; P05 Lean oracle; P06 disk policy
    and boot paths. After P06 every proof obligation of the project is discharged.

#### 2. `docs/specs/P07-engine.md` to `docs/specs/P09-grant-helper.md` (Create)

*   **Type / Scope**: The engine crate `crates/sdetch/`, the CLI `crates/sdetch-cli/`, the
    helper `crates/sdetch-grant/` and `helper/install.sh`.
*   **Proposed Changes**: P07 flashing to a regular file with verification, events and
    cancel; P08 macOS disks and `sdetch list`; P09 the root helper. After P08 the tool does
    what a plain etcher does.

#### 3. `docs/specs/P10-boot-files.md` to `docs/specs/P15-rpi-firstrun.md` (Create)

*   **Type / Scope**: Engine modules and CLI options.
*   **Proposed Changes**: P10 boot files, profiles, cloud-init; P11 root filesystem preset;
    P12 grow; P13 Raspberry Pi USB boot; P14 compressed images; P15 first-run preset. P13
    and P14 depend only on P08 and P07 and can be done at any point after them.

#### 4. `proofs/Sdetch/Model.lean`, `Statements.lean`, `Examples.lean`, `Audit.lean` (Create, done)

*   **Type / Scope**: Lean 4 specification, frozen.
*   **Proposed Changes**: Already written and type-checked. Seventeen statements, all proved.

#### 5. `scripts/check-proofs.sh` (Create, done)

*   **Type / Scope**: Gate script.
*   **Proposed Changes**: Already written: checks the frozen hashes, builds, and reports
    each statement as proved or open from `#print axioms`.

### Verification Plan

*   **Compilation/Build**: `cargo build --workspace`; `(cd proofs && lake build)`.
*   **Unit Tests**: `SDETCH_REQUIRE_TOOLS=1 cargo test --workspace` (needs e2fsprogs).
*   **Static Analysis & Linting**: `cargo fmt --all --check`;
    `cargo clippy --workspace --all-targets -- -D warnings`, which in the kernel includes the
    five no-panic lints.
*   **Model checking**: `cargo kani -p sdetch-core`, every harness SUCCESSFUL, every cover
    SATISFIED.
*   **Proofs**: `scripts/check-proofs.sh --all` exits 0.
*   **Test Coverage Requirement**: none as a number. Every public kernel function has a
    harness or a statement; every engine feature has the tests its spec lists.
*   **E2E/Integration**: `scripts/verify.sh` runs all of the above. The hardware steps in
    P08, P09, P10, P11, P13 and P15 are done by the owner and recorded in
    `docs/hardware-log.md`.

--------------------------------------------------------------------------------

*Drafted with EGM's design template; not yet reviewed with `/egm:egm-review`.*
