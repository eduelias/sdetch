# P00: Scaffold

- **Needs:** nothing
- **Evidence:** tested

## Outcome

An empty workspace that builds, and one command, `scripts/verify.sh`, that every later phase
uses as its gate.

## Files

| File | Action |
|---|---|
| `Cargo.toml` | create |
| `crates/sdetch-core/Cargo.toml`, `crates/sdetch-core/src/lib.rs` | create |
| `crates/sdetch/Cargo.toml`, `crates/sdetch/src/lib.rs` | create |
| `crates/sdetch-cli/Cargo.toml`, `crates/sdetch-cli/src/main.rs` | create |
| `scripts/verify.sh` | create |
| `docs/hardware-log.md` | create |
| `docs/specs/README.md` | modify: status of P00 |

## Contract

### `Cargo.toml`

- `[workspace]`: `members = ["crates/*"]`, `resolver = "3"`.
- `[workspace.package]`: `version = "0.1.0"`, `edition = "2024"`, `rust-version = "1.85"`,
  `license = "Apache-2.0"`.
- `[workspace.lints.rust]`: `unsafe_code = "forbid"`,
  `unexpected_cfgs = { level = "warn", check-cfg = ['cfg(kani)'] }`.
- `[profile.release]`: `lto = "thin"`.

Every crate inherits `version`, `edition`, `rust-version`, `license` and has
`[lints] workspace = true`.

### `sdetch-core`

- `[dependencies]` stays empty in every phase. `[dev-dependencies]`: `proptest`.
- `src/lib.rs` starts with:

  ```rust
  #![forbid(unsafe_code)]
  #![deny(
      clippy::unwrap_used,
      clippy::expect_used,
      clippy::panic,
      clippy::indexing_slicing,
      clippy::arithmetic_side_effects
  )]
  ```

  Test modules and `#[cfg(kani)]` modules carry `#[allow(...)]` for those five lints.
- No module yet.

### `sdetch`

- `[dependencies]`: `sdetch-core = { path = "../sdetch-core" }`, `thiserror`.
- `src/lib.rs`: `#![forbid(unsafe_code)]` and `pub use sdetch_core as core;`.

### `sdetch-cli`

- `[[bin]] name = "sdetch"`. `[dependencies]`: `sdetch = { path = "../sdetch" }`, `anyhow`,
  `clap` with feature `derive`.
- `src/main.rs`: a `clap` parser with `name = "sdetch"`, `version`, and no subcommand yet;
  running it prints the help.

### `scripts/verify.sh`

POSIX `sh`, `set -eu`, runs from the repository root, stops at the first failure, and prints
one line `verify: <step>` before each step:

1. `cargo fmt --all --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `SDETCH_REQUIRE_TOOLS=1 cargo test --workspace`
4. `cargo kani -p sdetch-core` (skip with a `verify: kani skipped (no harness yet)` line
   while `grep -rq 'kani::proof' crates/sdetch-core/src` finds nothing)
5. `scripts/check-proofs.sh` followed by the statement names of every phase whose row in
   `docs/specs/README.md` says `done`. Read the names from the second table of that file;
   do not hard-code them.

With `--quick` it runs steps 1 to 3 only, without `SDETCH_REQUIRE_TOOLS`.

### `docs/hardware-log.md`

A heading and one empty table with the columns Date, Phase, Hardware, Image, Result, Notes.

## Tests

None beyond the build.

## Done when

- [ ] `cargo build --workspace` succeeds.
- [ ] `cargo run -p sdetch-cli -- --version` prints `sdetch 0.1.0`.
- [ ] `scripts/verify.sh` exits 0.
- [ ] `scripts/verify.sh` exits non-zero after you add `let x: Option<u8> = None; x.unwrap();`
      to a function in `sdetch-core/src/lib.rs` (then remove it).
