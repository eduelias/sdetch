//! Lookup of the tools outside Cargo that some tests need.

use std::env;
use std::path::PathBuf;

const E2FSPROGS_DIRS: [&str; 4] = [
    "/opt/homebrew/opt/e2fsprogs/sbin",
    "/usr/local/opt/e2fsprogs/sbin",
    "/sbin",
    "/usr/sbin",
];

/// One e2fsprogs tool: `$SDETCH_E2FSPROGS_DIR`, then `PATH`, then the usual places.
pub fn e2fsprogs(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    env::var_os("SDETCH_E2FSPROGS_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain(env::split_paths(&path))
        .chain(E2FSPROGS_DIRS.map(PathBuf::from))
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

/// Every tool of `names`, in order. A missing one prints `skipped: <tool> not found` and
/// gives `None`, so the test passes; with `SDETCH_REQUIRE_TOOLS=1` it fails instead.
pub fn require_e2fsprogs<const N: usize>(names: [&str; N]) -> Option<[PathBuf; N]> {
    let mut found = Vec::new();
    for name in names {
        match e2fsprogs(name) {
            Some(p) => found.push(p),
            None if env::var_os("SDETCH_REQUIRE_TOOLS").is_some_and(|v| v == "1") => {
                panic!("{name} not found and SDETCH_REQUIRE_TOOLS=1")
            }
            None => {
                println!("skipped: {name} not found");
                return None;
            }
        }
    }
    found.try_into().ok()
}

/// The Lean oracle: `$SDETCH_ORACLE`, else `proofs/.lake/build/bin/oracle`. Missing: the
/// same skip rule as `require_e2fsprogs`.
pub fn require_oracle() -> Option<PathBuf> {
    let path = env::var_os("SDETCH_ORACLE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../proofs/.lake/build/bin/oracle")
        });
    if path.is_file() {
        return Some(path);
    }
    if env::var_os("SDETCH_REQUIRE_TOOLS").is_some_and(|v| v == "1") {
        panic!(
            "oracle not found at {} and SDETCH_REQUIRE_TOOLS=1",
            path.display()
        );
    }
    println!("skipped: oracle not found");
    None
}
