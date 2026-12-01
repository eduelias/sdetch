#!/bin/sh
# Check the Lean proofs.
#
#   scripts/check-proofs.sh            build, then list every statement as proved or open
#   scripts/check-proofs.sh NAME...    also fail unless each NAME is proved
#   scripts/check-proofs.sh --all      also fail unless every statement is proved
#
# "Proved" means: the frozen files are unchanged, the project builds, and the theorem rests
# on no axiom other than propext, Classical.choice and Quot.sound (so no sorry, no new
# axiom, no native_decide).

set -eu
cd "$(dirname "$0")/../proofs"

shasum -a 256 -c FROZEN.sha256 >/dev/null 2>&1 || {
    echo "check-proofs: a frozen file changed (proofs/FROZEN.sha256)" >&2
    shasum -a 256 -c FROZEN.sha256 2>&1 | grep -v ': OK$' >&2 || true
    exit 1
}

log=$(mktemp)
trap 'rm -f "$log"' EXIT
lake build >"$log" 2>&1 || { cat "$log" >&2; echo "check-proofs: lake build failed" >&2; exit 1; }
lake env lean Sdetch/Audit.lean >"$log" 2>&1 || { cat "$log" >&2; exit 1; }

all=$(sed -n "s/^'Sdetch\.\([A-Za-z0-9_]*\)' .*/\1/p" "$log")
[ -n "$all" ] || { echo "check-proofs: no audit output" >&2; exit 1; }

proved() {
    line=$(grep "^'Sdetch\.$1' " "$log") || return 1
    case "$line" in
        *"does not depend on any axioms"*) return 0 ;;
    esac
    axioms=$(printf '%s\n' "$line" | sed 's/.*\[\(.*\)\].*/\1/' | tr ',' '\n' | tr -d ' ')
    for a in $axioms; do
        case "$a" in
            propext|Classical.choice|Quot.sound) ;;
            *) return 1 ;;
        esac
    done
}

want=""
case "${1:-}" in
    --all) want=$all ;;
    *) want="$*" ;;
esac

for n in $all; do
    if proved "$n"; then echo "proved  $n"; else echo "open    $n"; fi
done

fail=0
for n in $want; do
    printf '%s\n' "$all" | grep -qx "$n" || { echo "check-proofs: no statement named $n" >&2; fail=1; continue; }
    proved "$n" || { echo "check-proofs: $n is not proved" >&2; fail=1; }
done
exit $fail
