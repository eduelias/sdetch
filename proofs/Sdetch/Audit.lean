/-
FROZEN FILE. Do not edit while proving. See docs/specs/00-ground-rules.md, "Frozen files".

Type-checks every theorem against its statement and prints the axioms it rests on.
`scripts/check-proofs.sh` reads that output.
-/
import Sdetch.Proofs

namespace Sdetch

example : Stmt.isCanonical_iff := isCanonical_iff
#print axioms isCanonical_iff

example : Stmt.coversAll_sound := coversAll_sound
#print axioms coversAll_sound

example : Stmt.disjointFrom_sound := disjointFrom_sound
#print axioms disjointFrom_sound

example : Stmt.normalize_covers := normalize_covers
#print axioms normalize_covers

example : Stmt.normalize_canonical := normalize_canonical
#print axioms normalize_canonical

example : Stmt.normalize_within := normalize_within
#print axioms normalize_within

example : Stmt.subtract_exact := subtract_exact
#print axioms subtract_exact

example : Stmt.subtract_canonical := subtract_canonical
#print axioms subtract_canonical

example : Stmt.bitRuns_exact := bitRuns_exact
#print axioms bitRuns_exact

example : Stmt.bitRuns_canonical := bitRuns_canonical
#print axioms bitRuns_canonical

example : Stmt.chunks_exact := chunks_exact
#print axioms chunks_exact

example : Stmt.chunks_canonical := chunks_canonical
#print axioms chunks_canonical

example : Stmt.chunks_bounded := chunks_bounded
#print axioms chunks_bounded

example : Stmt.planCheck_sound := planCheck_sound
#print axioms planCheck_sound

example : Stmt.flashDecision_write_iff := flashDecision_write_iff
#print axioms flashDecision_write_iff

example : Stmt.flashDecision_policy_wins := flashDecision_policy_wins
#print axioms flashDecision_policy_wins

example : Stmt.flashDecision_ask_iff := flashDecision_ask_iff
#print axioms flashDecision_ask_iff

example : Stmt.outcome_verified_iff := outcome_verified_iff
#print axioms outcome_verified_iff

example : Stmt.outcome_written_iff := outcome_written_iff
#print axioms outcome_written_iff

example : Stmt.outcome_write_failure_wins := outcome_write_failure_wins
#print axioms outcome_write_failure_wins

end Sdetch
