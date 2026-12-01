/-
FROZEN FILE. Do not edit while proving. See docs/specs/00-ground-rules.md, "Frozen files".

Every statement sdetch must prove about the model. Each is a `Prop`; `Proofs.lean` holds one
theorem per statement, named `Sdetch.<name>` with type `Sdetch.Stmt.<name>`.
-/
import Sdetch.Model

namespace Sdetch.Stmt

open Sdetch

/-! ## Checkers -/

/-- R1. The canonical checker decides `Canonical`. -/
def isCanonical_iff : Prop :=
  ∀ rs : List Range, isCanonical rs = true ↔ Canonical rs

/-- R2. A positive coverage check is right for every point, whatever the two lists are. -/
def coversAll_sound : Prop :=
  ∀ (need have_ : List Range) (b : Nat),
    coversAll need have_ = true → Covers need b → Covers have_ b

/-- R3. A positive disjointness check is right for every point. -/
def disjointFrom_sound : Prop :=
  ∀ (rs regions : List Range) (b : Nat),
    disjointFrom rs regions = true → Covers rs b → ¬ Covers regions b

/-! ## Normalize -/

/-- R4. Normalizing loses no byte. -/
def normalize_covers : Prop :=
  ∀ (a gap limit : Nat) (rs : List Range) (b : Nat),
    0 < a → SortedByOff rs → (∀ r ∈ rs, r.stop ≤ limit) →
    Covers rs b → Covers (normalize a gap limit rs) b

/-- R5. Normalizing gives a canonical list. -/
def normalize_canonical : Prop :=
  ∀ (a gap limit : Nat) (rs : List Range),
    0 < a → SortedByOff rs → (∀ r ∈ rs, r.stop ≤ limit) →
    Canonical (normalize a gap limit rs)

/-- R6. Normalizing never reaches `limit` or beyond. -/
def normalize_within : Prop :=
  ∀ (a gap limit : Nat) (rs : List Range) (b : Nat),
    0 < a → (∀ r ∈ rs, r.stop ≤ limit) →
    Covers (normalize a gap limit rs) b → b < limit

/-! ## Subtract -/

/-- R7. Subtracting removes exactly the points of the cut. -/
def subtract_exact : Prop :=
  ∀ (rs : List Range) (c : Range) (b : Nat),
    Covers (subtract rs c) b ↔ (Covers rs b ∧ ¬ (c.off ≤ b ∧ b < c.stop))

/-- R8. Subtracting keeps a canonical list canonical. -/
def subtract_canonical : Prop :=
  ∀ (rs : List Range) (c : Range), Canonical rs → Canonical (subtract rs c)

/-! ## Bitmap runs -/

/-- E1. A bit index is in a run exactly when its bit is set. -/
def bitRuns_exact : Prop :=
  ∀ (bits : List Bool) (i : Nat), Covers (bitRuns bits) i ↔ bits[i]? = some true

/-- E2. The runs are canonical. -/
def bitRuns_canonical : Prop :=
  ∀ bits : List Bool, Canonical (bitRuns bits)

/-! ## Chunks -/

/-- W1. The chunks cover exactly the range they split. -/
def chunks_exact : Prop :=
  ∀ (c off len b : Nat), 0 < c →
    (Covers (chunksOf c off len) b ↔ (off ≤ b ∧ b < off + len))

/-- W2. The chunks are canonical: in order, non-empty, written once. -/
def chunks_canonical : Prop :=
  ∀ (c off len : Nat), 0 < c → Canonical (chunksOf c off len)

/-- W3. No chunk is longer than the chunk size. -/
def chunks_bounded : Prop :=
  ∀ (c off len : Nat), ∀ r ∈ chunksOf c off len, r.len ≤ c

/-! ## Plan check -/

/-- P1. What a plan that passed `planCheck` guarantees. This is the theorem the writer
relies on: it writes nothing unless `planCheck` returned `true`. -/
def planCheck_sound : Prop :=
  ∀ (inp : PlanInput) (segs : List Seg), planCheck inp segs = true →
    -- every disk byte is written at most once, in increasing order
    Canonical (segs.map (fun s => s.range))
    -- every write is inside the disk and sector-aligned
    ∧ (∀ s ∈ segs, s.range.stop ≤ inp.diskSize
        ∧ s.range.off % 512 = 0 ∧ s.range.len % 512 = 0)
    -- image reads stay inside the image file
    ∧ (∀ s ∈ segs, s.src = .image → s.range.stop ≤ inp.imageSize)
    -- an overlay write stays inside the region of its overlay
    ∧ (∀ s ∈ segs, ∀ id, s.src = .overlay id →
        ∃ o ∈ inp.overlays, o.id = id
          ∧ o.region.off ≤ s.range.off ∧ s.range.stop ≤ o.region.stop)
    -- zero fill never touches the image
    ∧ (∀ s ∈ segs, s.src = .zero → inp.logicalSize ≤ s.range.off)
    -- no byte of an overlay region is written from the image
    ∧ (∀ s ∈ segs, s.src = .image → ∀ o ∈ inp.overlays, ∀ b,
        s.range.off ≤ b → b < s.range.stop → ¬ (o.region.off ≤ b ∧ b < o.region.stop))
    -- every needed image byte outside the overlay regions is written from the image
    ∧ (∀ b, Covers inp.imageNeed b →
        (∀ o ∈ inp.overlays, ¬ (o.region.off ≤ b ∧ b < o.region.stop)) →
        ∃ s ∈ segs, s.src = .image ∧ s.range.off ≤ b ∧ b < s.range.stop)
    -- every needed overlay byte is written from that overlay
    ∧ (∀ o ∈ inp.overlays, ∀ b, Covers o.need b →
        ∃ s ∈ segs, s.src = .overlay o.id ∧ s.range.off ≤ b ∧ b < s.range.stop)

/-! ## Confirmation -/

/-- C1. `flash` writes without asking only when the policy accepted the target, the user
gave `-y`, and the command line named the target. -/
def flashDecision_write_iff : Prop :=
  ∀ p y n : Bool, flashDecision p y n = .write ↔ (p = true ∧ y = true ∧ n = true)

/-- C2. No flag gets a target the policy refused written, or even asked about. -/
def flashDecision_policy_wins : Prop :=
  ∀ y n : Bool, flashDecision false y n = .refuse

/-- C3. Without `-y`, an accepted target is always asked about, and with it never. -/
def flashDecision_ask_iff : Prop :=
  ∀ p y n : Bool, flashDecision p y n = .ask ↔ (p = true ∧ y = false)

/-! ## Verification outcome -/

/-- V1. A flash reports "verified" only when the read-back ran and matched: the flag was
not given, every write succeeded, and every chunk read back equal. -/
def outcome_verified_iff : Prop :=
  ∀ s w r : Bool, outcome s w r = .verified ↔ (s = false ∧ w = true ∧ r = true)

/-- V2. With `--skip-verify` a flash reports "written, not verified" exactly when every
write succeeded; the flag never turns into "verified". -/
def outcome_written_iff : Prop :=
  ∀ s w r : Bool, outcome s w r = .written ↔ (s = true ∧ w = true)

/-- V3. No flag hides a failed write. -/
def outcome_write_failure_wins : Prop :=
  ∀ s r : Bool, outcome s false r = .failed

end Sdetch.Stmt
