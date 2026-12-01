/-
FROZEN FILE. Do not edit while proving. See docs/specs/00-ground-rules.md, "Frozen files".

The mathematical model of sdetch-core. Offsets and lengths are natural numbers (bytes, or
blocks for `bitRuns`). The Rust code uses `u64`; Kani proves it does not overflow, and the
oracle test (docs/specs/P05-oracle.md) compares the Rust functions with these definitions.
-/

namespace Sdetch

/-- A half-open interval `[off, off + len)`. -/
structure Range where
  off : Nat
  len : Nat
  deriving Repr, DecidableEq

/-- One past the last element of the range. -/
def Range.stop (r : Range) : Nat := r.off + r.len

/-- `b` lies in at least one range of `rs`. -/
def Covers (rs : List Range) (b : Nat) : Prop :=
  ∃ r ∈ rs, r.off ≤ b ∧ b < r.stop

/-- Non-empty ranges in increasing order that do not overlap. -/
def Canonical : List Range → Prop
  | [] => True
  | [r] => 0 < r.len
  | r :: s :: rest => 0 < r.len ∧ r.stop ≤ s.off ∧ Canonical (s :: rest)

/-- Offsets do not decrease. Ranges may overlap and may be empty. -/
def SortedByOff : List Range → Prop
  | [] => True
  | [_] => True
  | r :: s :: rest => r.off ≤ s.off ∧ SortedByOff (s :: rest)

/-! ## Checkers (Rust: `range::is_canonical`, `range::covers_all`, `range::disjoint_from`) -/

def isCanonical : List Range → Bool
  | [] => true
  | [r] => decide (0 < r.len)
  | r :: s :: rest => decide (0 < r.len) && decide (r.stop ≤ s.off) && isCanonical (s :: rest)

/-- Do the ranges of the list, taken in order, cover every point of `[s, e)`? -/
def coverOne (s e : Nat) : List Range → Bool
  | [] => decide (e ≤ s)
  | h :: hs =>
    if e ≤ s then true
    else if h.stop ≤ s then coverOne s e hs
    else if h.off ≤ s then coverOne h.stop e hs
    else false

def coversAll (need have_ : List Range) : Bool :=
  need.all (fun r => coverOne r.off r.stop have_)

def disjointFrom (rs regions : List Range) : Bool :=
  rs.all (fun r => regions.all (fun g => decide (r.stop ≤ g.off ∨ g.stop ≤ r.off)))

/-! ## Normalize (Rust: `range::normalize`) -/

def alignDown (a x : Nat) : Nat := x / a * a

def alignUp (a x : Nat) : Nat := (x + (a - 1)) / a * a

/-- Grow a range outwards to multiples of `a`, but not past `limit`. -/
def widen (a limit : Nat) (r : Range) : Range :=
  let s := alignDown a r.off
  let e := min (alignUp a r.stop) limit
  { off := s, len := e - s }

def mergeInto (gap : Nat) (acc : Range) : List Range → List Range
  | [] => [acc]
  | r :: rs =>
    if r.off ≤ acc.stop + gap then
      mergeInto gap { off := acc.off, len := max acc.stop r.stop - acc.off } rs
    else
      acc :: mergeInto gap r rs

/-- Join ranges that overlap or lie at most `gap` apart. Input sorted by offset. -/
def merge (gap : Nat) : List Range → List Range
  | [] => []
  | r :: rs => mergeInto gap r rs

def normalize (a gap limit : Nat) (rs : List Range) : List Range :=
  merge gap ((rs.filter (fun r => decide (0 < r.len))).map (widen a limit))

/-! ## Subtract (Rust: `range::subtract`) -/

/-- The parts of `r` outside `c`: at most one piece before `c` and one after. -/
def cutOne (c r : Range) : List Range :=
  (if r.off < c.off then [{ off := r.off, len := min r.stop c.off - r.off }] else []) ++
  (if c.stop < r.stop then
    [{ off := max r.off c.stop, len := r.stop - max r.off c.stop }] else [])

def subtract (rs : List Range) (c : Range) : List Range :=
  rs.flatMap (cutOne c)

/-! ## Bitmap runs (Rust: `ext4::bit_runs`) -/

/-- Runs of `true` in a bit list, as ranges of bit indexes. `i` is the index of the next
bit, `cur` the run being extended. -/
def runsFrom (i : Nat) (cur : Option Range) : List Bool → List Range
  | [] => cur.toList
  | true :: bs =>
    runsFrom (i + 1)
      (some (match cur with
        | some r => { off := r.off, len := r.len + 1 }
        | none => { off := i, len := 1 })) bs
  | false :: bs => cur.toList ++ runsFrom (i + 1) none bs

def bitRuns (bits : List Bool) : List Range := runsFrom 0 none bits

/-! ## Chunks (Rust: `range::chunks`) -/

/-- Split `[off, off + len)` into consecutive pieces of at most `c`. `fuel` only makes the
recursion structural; `chunksOf` passes enough of it. -/
def chunksFuel (c : Nat) : Nat → Nat → Nat → List Range
  | 0, _, _ => []
  | fuel + 1, off, len =>
    if c = 0 ∨ len = 0 then []
    else { off := off, len := min c len } :: chunksFuel c fuel (off + min c len) (len - min c len)

def chunksOf (c off len : Nat) : List Range := chunksFuel c len off len

/-! ## Plan check (Rust: `plan::check`) -/

/-- Where the bytes of a segment come from. -/
inductive Src where
  | image
  | overlay (id : Nat)
  | zero
  deriving Repr, DecidableEq

/-- One write: the disk byte range and its source. -/
structure Seg where
  range : Range
  src : Src
  deriving Repr

/-- A part of the disk whose bytes are replaced: `region` is the disk byte range the overlay
owns, `need` the bytes inside it that must be written. -/
structure OverlayNeed where
  id : Nat
  region : Range
  need : List Range
  deriving Repr

structure PlanInput where
  /-- Bytes readable from the image file. -/
  imageSize : Nat
  /-- End of the image as it will be on disk: `imageSize`, or more after a grow. -/
  logicalSize : Nat
  diskSize : Nat
  /-- Image bytes that must reach the disk (before overlays are taken out). -/
  imageNeed : List Range
  overlays : List OverlayNeed
  deriving Repr

/-- The ranges of the segments whose source satisfies `p`. -/
def segsOf (p : Src → Bool) (segs : List Seg) : List Range :=
  (segs.filter (fun s => p s.src)).map (fun s => s.range)

/-- Image need with every overlay region removed. -/
def imageNeedOutside (inp : PlanInput) : List Range :=
  inp.overlays.foldl (fun acc o => subtract acc o.region) inp.imageNeed

def segOk (inp : PlanInput) (s : Seg) : Bool :=
  decide (s.range.stop ≤ inp.diskSize)
  && decide (s.range.off % 512 = 0) && decide (s.range.len % 512 = 0)
  && (match s.src with
      | .image =>
        decide (s.range.stop ≤ inp.imageSize)
        && inp.overlays.all (fun o =>
            decide (s.range.stop ≤ o.region.off ∨ o.region.stop ≤ s.range.off))
      | .overlay id =>
        inp.overlays.any (fun o =>
          decide (o.id = id)
          && decide (o.region.off ≤ s.range.off ∧ s.range.stop ≤ o.region.stop))
      | .zero => decide (inp.logicalSize ≤ s.range.off))

def planCheck (inp : PlanInput) (segs : List Seg) : Bool :=
  isCanonical (segs.map (fun s => s.range))
  && segs.all (segOk inp)
  && coversAll (imageNeedOutside inp) (segsOf (fun x => decide (x = .image)) segs)
  && inp.overlays.all (fun o =>
      coversAll o.need (segsOf (fun x => decide (x = .overlay o.id)) segs))

/-! ## Confirmation (Rust: `confirm::pick`, `confirm::gate`, `confirm::decision`) -/

/-- How `flash` gets its target. -/
inductive Pick where
  | named
  | prompt
  | refuse
  deriving Repr, DecidableEq

/-- What `flash` does with a target once the disk policy has judged it. -/
inductive Gate where
  | refuse
  | ask
  | write
  deriving Repr, DecidableEq

/-- `yes` is the `-y` flag; `named` says the command line named the target. `-y` never
picks a target by itself. -/
def pick (yes named : Bool) : Pick :=
  if named then .named else if yes then .refuse else .prompt

/-- `policyOk` says the disk policy accepted the target. -/
def gate (policyOk yes : Bool) : Gate :=
  if !policyOk then .refuse else if yes then .write else .ask

/-- The two steps in the order `flash` runs them. -/
def flashDecision (policyOk yes named : Bool) : Gate :=
  match pick yes named with
  | .refuse => .refuse
  | _ => gate policyOk yes

/-! ## Verification outcome (Rust: `outcome::outcome`) -/

/-- What a flash reports when it ends. -/
inductive Outcome where
  | failed
  | written
  | verified
  deriving Repr, DecidableEq

/-- `skipVerify` is the `--skip-verify` flag; `writeOk` says every write succeeded;
`readbackOk` says every chunk read back equal to what was written. -/
def outcome (skipVerify writeOk readbackOk : Bool) : Outcome :=
  if !writeOk then .failed
  else if skipVerify then .written
  else if readbackOk then .verified
  else .failed

end Sdetch
