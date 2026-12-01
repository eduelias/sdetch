/-
The model as a program. Reads one command per line on standard input and writes one answer
per line: parsing and printing only, every answer comes from a `Sdetch` model function.
See docs/specs/P05-oracle.md for the line formats.
-/
import Sdetch.Model

open Sdetch

abbrev P := StateT (List Nat) Option

def next : P Nat := fun
  | [] => none
  | x :: xs => some (x, xs)

def rangesN : Nat → P (List Range)
  | 0 => pure []
  | k + 1 => do
    let off ← next
    let len ← next
    let rest ← rangesN k
    pure (⟨off, len⟩ :: rest)

def ranges : P (List Range) := do rangesN (← next)

def overlaysN : Nat → P (List OverlayNeed)
  | 0 => pure []
  | k + 1 => do
    let id ← next
    let off ← next
    let len ← next
    let need ← ranges
    let rest ← overlaysN k
    pure ({ id := id, region := ⟨off, len⟩, need := need } :: rest)

def segsN : Nat → P (List Seg)
  | 0 => pure []
  | k + 1 => do
    let off ← next
    let len ← next
    let kind ← next
    let id ← next
    let src ← match kind with
      | 0 => pure Src.image
      | 1 => pure (Src.overlay id)
      | 2 => pure Src.zero
      | _ => failure
    let rest ← segsN k
    pure (⟨⟨off, len⟩, src⟩ :: rest)

def bitsN : Nat → P (List Bool)
  | 0 => pure []
  | k + 1 => do
    let b ← next
    let rest ← bitsN k
    match b with
    | 0 => pure (false :: rest)
    | 1 => pure (true :: rest)
    | _ => failure

def showBool (b : Bool) : String := if b then "1" else "0"

def showRanges (rs : List Range) : String :=
  " ".intercalate (toString rs.length :: rs.flatMap (fun r => [toString r.off, toString r.len]))

/-- The command word and its numbers, answered by the model; `none` when the line is
malformed. -/
def answer (cmd : String) : P String := do
  match cmd with
  | "canonical" => pure (showBool (isCanonical (← ranges)))
  | "covers" =>
    let need ← ranges
    let have_ ← ranges
    pure (showBool (coversAll need have_))
  | "disjoint" =>
    let rs ← ranges
    let regions ← ranges
    pure (showBool (disjointFrom rs regions))
  | "normalize" =>
    let a ← next
    let gap ← next
    let limit ← next
    pure (showRanges (normalize a gap limit (← ranges)))
  | "subtract" =>
    let off ← next
    let len ← next
    pure (showRanges (subtract (← ranges) ⟨off, len⟩))
  | "chunks" =>
    let c ← next
    let off ← next
    let len ← next
    pure (showRanges (chunksOf c off len))
  | "bitruns" => pure (showRanges (bitRuns (← bitsN (← next))))
  | "plan" =>
    let imageSize ← next
    let logicalSize ← next
    let diskSize ← next
    let imageNeed ← ranges
    let overlays ← overlaysN (← next)
    let segs ← segsN (← next)
    pure (showBool (planCheck
      { imageSize, logicalSize, diskSize, imageNeed, overlays } segs))
  | "outcome" =>
    let sk ← next
    let w ← next
    let r ← next
    pure (match outcome (sk != 0) (w != 0) (r != 0) with
      | .failed => "0"
      | .written => "1"
      | .verified => "2")
  | "decision" =>
    let p ← next
    let y ← next
    let n ← next
    pure (match flashDecision (p != 0) (y != 0) (n != 0) with
      | .refuse => "0"
      | .ask => "1"
      | .write => "2")
  | _ => failure

def run (line : String) : String :=
  match (line.splitOn " ").filter (· ≠ "") with
  | [] => "error"
  | cmd :: args =>
    match args.mapM String.toNat? with
    | none => "error"
    | some nums =>
      match (answer cmd).run nums with
      | some (out, []) => out
      | _ => "error"

partial def loop (stdin stdout : IO.FS.Stream) : IO Unit := do
  let line ← stdin.getLine
  if line.isEmpty then return
  stdout.putStrLn (run line.trimAscii.toString)
  loop stdin stdout

def main : IO Unit := do
  loop (← IO.getStdin) (← IO.getStdout)
