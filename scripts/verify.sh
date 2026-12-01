#!/bin/sh
# The gate every phase uses. --quick runs formatting, lints and tests only.
set -eu
cd "$(dirname "$0")/.."

quick=0
[ "${1:-}" = "--quick" ] && quick=1

echo "verify: fmt"
cargo fmt --all --check
echo "verify: clippy"
cargo clippy --workspace --all-targets -- -D warnings
echo "verify: test"
if [ "$quick" = 1 ]; then
    cargo test --workspace
    exit 0
fi
(cd proofs && lake build oracle)
SDETCH_REQUIRE_TOOLS=1 cargo test --workspace

if grep -rq 'kani::proof' crates/sdetch-core/src; then
    echo "verify: kani"
    cargo kani -p sdetch-core
else
    echo "verify: kani skipped (no harness yet)"
fi

echo "verify: proofs"
# Statement names of every phase marked done, read from the second table of the specs README.
names=$(awk '
    /^\| Phase \| Spec/ { t = 1; next }
    /^\| Phase \| Statements/ { t = 2; next }
    t == 1 && /^\| P[0-9]+ \|/ { n = split($0, f, "|"); gsub(/ /, "", f[2]); if (f[n-1] ~ /done/) done[f[2]] = 1 }
    t == 2 && /^\| P[0-9]+ \|/ { split($0, f, "|"); gsub(/ /, "", f[2]); if (f[2] in done) print f[3] }
' docs/specs/README.md | tr -d '`,' )
# shellcheck disable=SC2086
scripts/check-proofs.sh $names
