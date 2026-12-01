/-
FROZEN FILE. Worked examples that pin the model to the behaviour of the code it was
written from. They run at build time; a failing `#guard` stops the build.
-/
import Sdetch.Model

namespace Sdetch

-- normalize: same cases as the Rust unit test `merge_and_align`
#guard normalize 4096 (1 <<< 20) (10 <<< 20) [⟨100, 10⟩, ⟨5000, 100⟩, ⟨5 <<< 20, 4096⟩]
  = [⟨0, 8192⟩, ⟨5 <<< 20, 4096⟩]
-- the limit clamps the rounded-up end
#guard normalize 4096 0 5000 [⟨4100, 10⟩] = [⟨4096, 904⟩]
-- empty ranges vanish
#guard normalize 4096 0 8192 [⟨10, 0⟩] = []

-- subtract: same cases as the Rust unit test `subtract_middle`
#guard subtract [⟨0, 100⟩] ⟨10, 20⟩ = [⟨0, 10⟩, ⟨30, 70⟩]
#guard subtract [⟨0, 100⟩] ⟨0, 100⟩ = []
#guard subtract [⟨0, 10⟩, ⟨20, 10⟩] ⟨5, 20⟩ = [⟨0, 5⟩, ⟨25, 5⟩]

#guard isCanonical [⟨0, 10⟩, ⟨10, 5⟩] = true
#guard isCanonical [⟨0, 10⟩, ⟨9, 5⟩] = false
#guard isCanonical [⟨0, 0⟩] = false

-- a need that spans two adjacent ranges is covered; a hole is not
#guard coversAll [⟨5, 10⟩] [⟨0, 8⟩, ⟨8, 20⟩] = true
#guard coversAll [⟨5, 10⟩] [⟨0, 8⟩, ⟨9, 20⟩] = false
#guard coversAll [] [] = true

#guard disjointFrom [⟨0, 10⟩] [⟨10, 5⟩] = true
#guard disjointFrom [⟨0, 11⟩] [⟨10, 5⟩] = false

#guard bitRuns [true, true, false, true] = [⟨0, 2⟩, ⟨3, 1⟩]
#guard bitRuns [false, false] = []

#guard chunksOf 4 10 10 = [⟨10, 4⟩, ⟨14, 4⟩, ⟨18, 2⟩]
#guard chunksOf 4 10 0 = []

-- a plan: image need [0,8192), an overlay owning [4096,8192), zero tail at the disk end
def exInput : PlanInput :=
  { imageSize := 8192, logicalSize := 8192, diskSize := 16384,
    imageNeed := [⟨0, 8192⟩],
    overlays := [{ id := 1, region := ⟨4096, 4096⟩, need := [⟨4096, 512⟩] }] }

#guard planCheck exInput
  [⟨⟨0, 4096⟩, .image⟩, ⟨⟨4096, 512⟩, .overlay 1⟩, ⟨⟨12288, 4096⟩, .zero⟩] = true
-- the image must not supply bytes of the overlay region
#guard planCheck exInput [⟨⟨0, 8192⟩, .image⟩] = false
-- a needed image byte is missing
#guard planCheck exInput [⟨⟨512, 3584⟩, .image⟩, ⟨⟨4096, 512⟩, .overlay 1⟩] = false
-- a write past the end of the disk
#guard planCheck exInput
  [⟨⟨0, 4096⟩, .image⟩, ⟨⟨4096, 512⟩, .overlay 1⟩, ⟨⟨12288, 8192⟩, .zero⟩] = false

-- `-y` with a named, accepted target writes; without a name it refuses; without `-y` it asks
#guard flashDecision true true true = .write
#guard flashDecision true true false = .refuse
#guard flashDecision true false true = .ask
#guard flashDecision true false false = .ask
-- a target the policy refused is refused whatever the flags
#guard flashDecision false true true = .refuse
#guard flashDecision false false false = .refuse

-- without the flag: a matching read-back verifies, a mismatch fails
#guard outcome false true true = .verified
#guard outcome false true false = .failed
-- with `--skip-verify`: written, never verified, whatever a read-back would have said
#guard outcome true true true = .written
#guard outcome true true false = .written
-- a failed write fails with or without the flag
#guard outcome true false true = .failed
#guard outcome false false true = .failed

end Sdetch
