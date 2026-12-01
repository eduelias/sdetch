/-
The proofs. One theorem per statement in `Statements.lean`, same name, type `Stmt.<name>`.
Helper lemmas sit above the theorem that needs them. Keep the theorem names and types as
they are: `Audit.lean` checks them.
-/
import Sdetch.Statements

namespace Sdetch

theorem isCanonical_iff : Stmt.isCanonical_iff := by
  intro rs
  induction rs with
  | nil => simp [isCanonical, Canonical]
  | cons r rest ih =>
    cases rest with
    | nil => simp [isCanonical, Canonical]
    | cons s rest' => simp [isCanonical, Canonical, ih, and_assoc]

/-! ## Checkers -/

theorem covers_cons (r : Range) (rs : List Range) (b : Nat) :
    Covers (r :: rs) b ↔ (r.off ≤ b ∧ b < r.stop) ∨ Covers rs b := by
  simp [Covers]

theorem coverOne_sound (hs : List Range) : ∀ (s e b : Nat),
    coverOne s e hs = true → s ≤ b → b < e → Covers hs b := by
  induction hs with
  | nil => intro s e b h hs he; simp [coverOne] at h; omega
  | cons h hs ih =>
    intro s e b hc hsb hbe
    rw [covers_cons]
    simp only [coverOne] at hc
    split at hc
    · omega
    · split at hc
      · exact Or.inr (ih s e b hc hsb hbe)
      · split at hc
        · by_cases hb : b < h.stop
          · exact Or.inl ⟨by omega, hb⟩
          · exact Or.inr (ih h.stop e b hc (by omega) hbe)
        · contradiction

theorem coversAll_sound : Stmt.coversAll_sound := by
  intro need have_ b h ⟨r, hr, h1, h2⟩
  simp only [coversAll, List.all_eq_true] at h
  exact coverOne_sound have_ _ _ b (h r hr) h1 h2

theorem disjointFrom_sound : Stmt.disjointFrom_sound := by
  intro rs regions b h ⟨r, hr, h1, h2⟩ ⟨g, hg, h3, h4⟩
  simp only [disjointFrom, List.all_eq_true, decide_eq_true_eq] at h
  have := h r hr g hg
  omega

/-! ## Normalize -/

theorem sorted_pairwise (rs : List Range) (h : SortedByOff rs) :
    rs.Pairwise (fun r s => r.off ≤ s.off) := by
  induction rs with
  | nil => exact List.Pairwise.nil
  | cons r rest ih =>
    cases rest with
    | nil => simp
    | cons s rest' =>
      simp only [SortedByOff] at h
      have ih' := ih h.2
      refine List.pairwise_cons.2 ⟨?_, ih'⟩
      intro x hx
      rcases List.mem_cons.1 hx with rfl | hx
      · exact h.1
      · exact Nat.le_trans h.1 ((List.pairwise_cons.1 ih').1 x hx)

theorem alignDown_le (a x : Nat) : alignDown a x ≤ x := Nat.div_mul_le_self x a

theorem alignDown_mono (a : Nat) {x y : Nat} (h : x ≤ y) : alignDown a x ≤ alignDown a y :=
  Nat.mul_le_mul_right a (Nat.div_le_div_right h)

theorem le_alignUp (a x : Nat) (ha : 0 < a) : x ≤ alignUp a x := by
  unfold alignUp
  have h1 := Nat.div_add_mod (x + (a - 1)) a
  have h2 := Nat.mod_lt (x + (a - 1)) ha
  rw [Nat.mul_comm] at h1
  omega

theorem widen_spec (a limit : Nat) (r : Range) (ha : 0 < a) (hl : r.stop ≤ limit) :
    (widen a limit r).off ≤ r.off ∧ r.stop ≤ (widen a limit r).stop
      ∧ (widen a limit r).stop ≤ limit := by
  have h1 := alignDown_le a r.off
  have h2 := le_alignUp a r.stop ha
  simp only [widen, Range.stop] at *
  omega

theorem mergeInto_covers (gap b : Nat) (rs : List Range) : ∀ acc : Range,
    (∀ r ∈ rs, acc.off ≤ r.off) → rs.Pairwise (fun r s => r.off ≤ s.off) →
    ((acc.off ≤ b ∧ b < acc.stop) ∨ Covers rs b) → Covers (mergeInto gap acc rs) b := by
  induction rs with
  | nil => intro acc _ _ h; simpa [mergeInto, Covers] using h
  | cons r rs ih =>
    intro acc hacc hp h
    rw [List.pairwise_cons] at hp
    have hr := hacc r (List.mem_cons_self ..)
    rw [covers_cons] at h
    simp only [mergeInto]
    split
    · apply ih
      · exact fun x hx => hacc x (List.mem_cons_of_mem _ hx)
      · exact hp.2
      · simp only [Range.stop] at *
        rcases h with h | h | h
        · left; omega
        · left; omega
        · right; exact h
    · rw [covers_cons]
      rcases h with h | h
      · left; exact h
      · right; exact ih r hp.1 hp.2 h

theorem mergeInto_stop_le (gap L : Nat) (rs : List Range) : ∀ acc : Range,
    acc.stop ≤ L → (∀ r ∈ rs, r.stop ≤ L) → ∀ x ∈ mergeInto gap acc rs, x.stop ≤ L := by
  induction rs with
  | nil => intro acc h _ x hx; simp only [mergeInto, List.mem_singleton] at hx; exact hx ▸ h
  | cons r rs ih =>
    intro acc hacc hrs x hx
    have hr := hrs r (List.mem_cons_self ..)
    have hrs' : ∀ y ∈ rs, y.stop ≤ L := fun y hy => hrs y (List.mem_cons_of_mem _ hy)
    simp only [mergeInto] at hx
    split at hx
    · refine ih _ ?_ hrs' x hx
      simp only [Range.stop] at *
      omega
    · rcases List.mem_cons.1 hx with rfl | hx
      · exact hacc
      · exact ih r hr hrs' x hx

theorem mergeInto_head (gap : Nat) (rs : List Range) : ∀ acc : Range,
    ∃ h t, mergeInto gap acc rs = h :: t ∧ h.off = acc.off := by
  induction rs with
  | nil => intro acc; exact ⟨acc, [], rfl, rfl⟩
  | cons r rs ih =>
    intro acc
    simp only [mergeInto]
    split
    · exact ih _
    · exact ⟨acc, _, rfl, rfl⟩

theorem mergeInto_canonical (gap : Nat) (rs : List Range) : ∀ acc : Range,
    0 < acc.len → (∀ r ∈ rs, 0 < r.len) → (∀ r ∈ rs, acc.off ≤ r.off) →
    rs.Pairwise (fun r s => r.off ≤ s.off) → Canonical (mergeInto gap acc rs) := by
  induction rs with
  | nil => intro acc h _ _ _; simpa [mergeInto, Canonical] using h
  | cons r rs ih =>
    intro acc hacc hlen hoff hp
    rw [List.pairwise_cons] at hp
    have hr := hoff r (List.mem_cons_self ..)
    have hrl := hlen r (List.mem_cons_self ..)
    have hlen' : ∀ y ∈ rs, 0 < y.len := fun y hy => hlen y (List.mem_cons_of_mem _ hy)
    simp only [mergeInto]
    split
    · apply ih
      · simp only [Range.stop]; omega
      · exact hlen'
      · exact fun x hx => hoff x (List.mem_cons_of_mem _ hx)
      · exact hp.2
    · next hgap =>
      have ih' := ih r hrl hlen' hp.1 hp.2
      obtain ⟨h, t, heq, hoff'⟩ := mergeInto_head gap rs r
      rw [heq] at ih' ⊢
      simp only [Canonical]
      refine ⟨hacc, ?_, ih'⟩
      simp only [Range.stop] at *
      omega

theorem widened_spec (a limit : Nat) (rs : List Range) (ha : 0 < a)
    (hl : ∀ r ∈ rs, r.stop ≤ limit) :
    ∀ x ∈ (rs.filter (fun r => decide (0 < r.len))).map (widen a limit),
      0 < x.len ∧ x.stop ≤ limit := by
  intro x hx
  obtain ⟨r, hr, rfl⟩ := List.mem_map.1 hx
  rw [List.mem_filter, decide_eq_true_eq] at hr
  have := widen_spec a limit r ha (hl r hr.1)
  simp only [Range.stop] at *
  omega

theorem widened_sorted (a limit : Nat) (rs : List Range) (hs : SortedByOff rs) :
    ((rs.filter (fun r => decide (0 < r.len))).map (widen a limit)).Pairwise
      (fun r s => r.off ≤ s.off) :=
  List.pairwise_map.2
    (((sorted_pairwise rs hs).filter _).imp (fun h => alignDown_mono a h))

theorem merge_covers (gap b : Nat) (xs : List Range)
    (hp : xs.Pairwise (fun r s => r.off ≤ s.off)) (h : Covers xs b) :
    Covers (merge gap xs) b := by
  cases xs with
  | nil => exact h
  | cons x xs =>
    rw [List.pairwise_cons] at hp
    exact mergeInto_covers gap b xs x hp.1 hp.2 ((covers_cons x xs b).1 h)

theorem merge_canonical (gap : Nat) (xs : List Range) (hlen : ∀ x ∈ xs, 0 < x.len)
    (hp : xs.Pairwise (fun r s => r.off ≤ s.off)) : Canonical (merge gap xs) := by
  cases xs with
  | nil => trivial
  | cons x xs =>
    rw [List.pairwise_cons] at hp
    exact mergeInto_canonical gap xs x (hlen x (List.mem_cons_self ..))
      (fun y hy => hlen y (List.mem_cons_of_mem _ hy)) hp.1 hp.2

theorem merge_stop_le (gap L : Nat) (xs : List Range) (h : ∀ x ∈ xs, x.stop ≤ L) :
    ∀ y ∈ merge gap xs, y.stop ≤ L := by
  cases xs with
  | nil => intro y hy; cases hy
  | cons x xs =>
    exact mergeInto_stop_le gap L xs x (h x (List.mem_cons_self ..))
      (fun z hz => h z (List.mem_cons_of_mem _ hz))

theorem normalize_covers : Stmt.normalize_covers := by
  intro a gap limit rs b ha hs hl ⟨r, hr, h1, h2⟩
  have hw := widen_spec a limit r ha (hl r hr)
  refine merge_covers gap b _ (widened_sorted a limit rs hs)
    ⟨widen a limit r, List.mem_map.2 ⟨r, ?_, rfl⟩, by omega, by omega⟩
  rw [List.mem_filter, decide_eq_true_eq]
  simp only [Range.stop] at h2
  exact ⟨hr, by omega⟩

theorem normalize_canonical : Stmt.normalize_canonical := by
  intro a gap limit rs ha hs hl
  exact merge_canonical gap _ (fun x hx => (widened_spec a limit rs ha hl x hx).1)
    (widened_sorted a limit rs hs)

theorem normalize_within : Stmt.normalize_within := by
  intro a gap limit rs b ha hl ⟨y, hy, _, h2⟩
  have := merge_stop_le gap limit _ (fun x hx => (widened_spec a limit rs ha hl x hx).2) y hy
  omega

/-! ## Subtract -/

theorem cutOne_covers (c r : Range) (b : Nat) :
    Covers (cutOne c r) b ↔ (r.off ≤ b ∧ b < r.stop) ∧ ¬ (c.off ≤ b ∧ b < c.stop) := by
  simp only [Covers, cutOne, Range.stop]
  by_cases h1 : r.off < c.off <;> by_cases h2 : c.off + c.len < r.off + r.len <;>
    simp [h1, h2] <;> omega

theorem subtract_exact : Stmt.subtract_exact := by
  intro rs c b
  constructor
  · intro ⟨p, hp, h1, h2⟩
    obtain ⟨r, hr, hpr⟩ := List.mem_flatMap.1 hp
    have := (cutOne_covers c r b).1 ⟨p, hpr, h1, h2⟩
    exact ⟨⟨r, hr, this.1⟩, this.2⟩
  · intro ⟨⟨r, hr, h⟩, hc⟩
    obtain ⟨p, hp, h'⟩ := (cutOne_covers c r b).2 ⟨h, hc⟩
    exact ⟨p, List.mem_flatMap.2 ⟨r, hr, hp⟩, h'⟩

/-- `Canonical` as a property of each range and of each pair of ranges. -/
theorem canonical_iff (rs : List Range) :
    Canonical rs ↔ (∀ r ∈ rs, 0 < r.len) ∧ rs.Pairwise (fun r s => r.stop ≤ s.off) := by
  induction rs with
  | nil => simp [Canonical]
  | cons r rest ih =>
    cases rest with
    | nil => simp [Canonical]
    | cons s rest' =>
      simp only [Canonical, ih]
      constructor
      · intro ⟨h1, h2, h3, h4⟩
        have hs : 0 < s.len := h3 s (List.mem_cons_self ..)
        refine ⟨?_, List.pairwise_cons.2 ⟨?_, h4⟩⟩
        · intro x hx
          rcases List.mem_cons.1 hx with rfl | hx
          · exact h1
          · exact h3 x hx
        · intro x hx
          rcases List.mem_cons.1 hx with rfl | hx
          · exact h2
          · have := (List.pairwise_cons.1 h4).1 x hx
            simp only [Range.stop] at *
            omega
      · intro ⟨h1, h2⟩
        rw [List.pairwise_cons] at h2
        exact ⟨h1 r (List.mem_cons_self ..), h2.1 s (List.mem_cons_self ..),
          fun x hx => h1 x (List.mem_cons_of_mem _ hx), h2.2⟩

theorem cutOne_mem (c r p : Range) (hp : p ∈ cutOne c r) (hr : 0 < r.len) :
    0 < p.len ∧ r.off ≤ p.off ∧ p.stop ≤ r.stop := by
  simp only [cutOne, List.mem_append] at hp
  rcases hp with hp | hp <;> split at hp <;> simp only [List.mem_singleton, List.not_mem_nil] at hp
  all_goals subst hp; simp only [Range.stop] at *; omega

theorem cutOne_pairwise (c r : Range) :
    (cutOne c r).Pairwise (fun x y => x.stop ≤ y.off) := by
  simp only [cutOne, Range.stop]
  by_cases h1 : r.off < c.off <;> by_cases h2 : c.off + c.len < r.off + r.len <;>
    simp [h1, h2] <;> omega

theorem subtract_canonical : Stmt.subtract_canonical := by
  intro rs c h
  rw [canonical_iff] at h ⊢
  obtain ⟨hlen, hpw⟩ := h
  constructor
  · intro p hp
    obtain ⟨r, hr, hpr⟩ := List.mem_flatMap.1 hp
    exact (cutOne_mem c r p hpr (hlen r hr)).1
  · unfold subtract
    rw [List.pairwise_flatMap]
    refine ⟨fun r _ => cutOne_pairwise c r, hpw.imp_of_mem ?_⟩
    intro r s hr hs hrs x hx y hy
    have h1 := cutOne_mem c r x hx (hlen r hr)
    have h2 := cutOne_mem c s y hy (hlen s hs)
    omega

/-! ## Bitmap runs -/

theorem covers_append (xs ys : List Range) (b : Nat) :
    Covers (xs ++ ys) b ↔ Covers xs b ∨ Covers ys b := by
  simp only [Covers, List.mem_append, or_and_right, exists_or]

theorem covers_toList (cur : Option Range) (b : Nat) :
    Covers cur.toList b ↔ ∃ r, cur = some r ∧ r.off ≤ b ∧ b < r.stop := by
  cases cur <;> simp [Covers]

theorem getElem?_cons_sub (x : Bool) (bits : List Bool) (i b : Nat) (h : i ≤ b) :
    (x :: bits)[b - i]? = some true ↔
      (b = i ∧ x = true) ∨ (i + 1 ≤ b ∧ bits[b - (i + 1)]? = some true) := by
  by_cases hb : b = i
  · subst hb; simp; intro h; omega
  · have : b - i = (b - (i + 1)) + 1 := by omega
    rw [this, List.getElem?_cons_succ]
    grind

theorem runsFrom_covers (b : Nat) (bits : List Bool) : ∀ (i : Nat) (cur : Option Range),
    (∀ r, cur = some r → r.stop = i) →
    (Covers (runsFrom i cur bits) b ↔
      (∃ r, cur = some r ∧ r.off ≤ b ∧ b < r.stop) ∨ (i ≤ b ∧ bits[b - i]? = some true)) := by
  induction bits with
  | nil => intro i cur _; simp [runsFrom, covers_toList]
  | cons bit bits ih =>
    intro i cur hcur
    have hidx := fun x => getElem?_cons_sub x bits i b
    cases bit <;> cases cur <;> simp only [runsFrom]
    · rw [covers_append, covers_toList, ih (i + 1) none (by simp)]
      grind
    · rw [covers_append, covers_toList, ih (i + 1) none (by simp)]
      grind
    · rw [ih (i + 1) _ (by simp [Range.stop])]
      grind [Range.stop]
    · rename_i c
      have := hcur c rfl
      rw [ih (i + 1) _ (by simp [Range.stop] at *; omega)]
      grind [Range.stop]

theorem bitRuns_exact : Stmt.bitRuns_exact := by
  intro bits i
  unfold bitRuns
  rw [runsFrom_covers i bits 0 none (by simp)]
  simp

/-- Every run of `runsFrom` is non-empty and starts where `cur` starts or at `i` or later;
the runs are in order. -/
theorem runsFrom_spec (bits : List Bool) : ∀ (i : Nat) (cur : Option Range),
    (∀ r, cur = some r → 0 < r.len ∧ r.stop = i) →
    (∀ x ∈ runsFrom i cur bits, 0 < x.len ∧ ((∃ r, cur = some r ∧ x.off = r.off) ∨ i ≤ x.off))
      ∧ (runsFrom i cur bits).Pairwise (fun x y => x.stop ≤ y.off) := by
  induction bits with
  | nil => intro i cur hcur; cases cur <;> simp [runsFrom]; exact (hcur _ rfl).1
  | cons bit bits ih =>
    intro i cur hcur
    cases bit <;> cases cur <;> simp only [runsFrom, Option.toList, List.nil_append,
      List.singleton_append, List.pairwise_cons, List.mem_cons]
    · have := ih (i + 1) none (by simp)
      grind
    · rename_i c
      have := ih (i + 1) none (by simp)
      have := hcur c rfl
      grind
    · have := ih (i + 1) (some { off := i, len := 1 }) (by simp [Range.stop])
      grind
    · rename_i c
      have := hcur c rfl
      have := ih (i + 1) (some { off := c.off, len := c.len + 1 }) (by
        simp [Range.stop] at *; omega)
      grind

theorem bitRuns_canonical : Stmt.bitRuns_canonical := by
  intro bits
  rw [canonical_iff]
  obtain ⟨h1, h2⟩ := runsFrom_spec bits 0 none (by simp)
  exact ⟨fun r hr => (h1 r hr).1, h2⟩

/-! ## Chunks -/

theorem chunksFuel_covers (c b : Nat) (hc : 0 < c) : ∀ fuel off len, len ≤ fuel →
    (Covers (chunksFuel c fuel off len) b ↔ off ≤ b ∧ b < off + len) := by
  intro fuel
  induction fuel with
  | zero => intro off len h; simp [chunksFuel, Covers]; omega
  | succ n ih =>
    intro off len h
    simp only [chunksFuel]
    split
    · simp [Covers]; omega
    · rw [covers_cons, ih _ _ (by omega)]
      simp only [Range.stop]
      omega

theorem chunksFuel_mem (c : Nat) : ∀ fuel off len, ∀ x ∈ chunksFuel c fuel off len,
    off ≤ x.off ∧ 0 < x.len ∧ x.len ≤ c := by
  intro fuel
  induction fuel with
  | zero => intro off len x hx; simp [chunksFuel] at hx
  | succ n ih =>
    intro off len x hx
    simp only [chunksFuel] at hx
    split at hx
    · cases hx
    · rcases List.mem_cons.1 hx with rfl | hx
      · simp only; omega
      · have := ih _ _ x hx
        omega

theorem chunksFuel_pairwise (c : Nat) : ∀ fuel off len,
    (chunksFuel c fuel off len).Pairwise (fun x y => x.stop ≤ y.off) := by
  intro fuel
  induction fuel with
  | zero => intro off len; simp [chunksFuel]
  | succ n ih =>
    intro off len
    simp only [chunksFuel]
    split
    · exact List.Pairwise.nil
    · exact List.pairwise_cons.2 ⟨fun y hy => (chunksFuel_mem c n _ _ y hy).1, ih _ _⟩

theorem chunks_exact : Stmt.chunks_exact := by
  intro c off len b hc
  exact chunksFuel_covers c b hc len off len (Nat.le_refl len)

theorem chunks_canonical : Stmt.chunks_canonical := by
  intro c off len _
  rw [canonical_iff]
  exact ⟨fun r hr => (chunksFuel_mem c len off len r hr).2.1, chunksFuel_pairwise c len off len⟩

theorem chunks_bounded : Stmt.chunks_bounded := by
  intro c off len r hr
  exact (chunksFuel_mem c len off len r hr).2.2

/-! ## Plan check -/

/-- What one segment that passed `segOk` satisfies, per source. -/
theorem segOk_spec (inp : PlanInput) (s : Seg) (h : segOk inp s = true) :
    (s.range.stop ≤ inp.diskSize ∧ s.range.off % 512 = 0 ∧ s.range.len % 512 = 0)
    ∧ (s.src = .image → s.range.stop ≤ inp.imageSize
        ∧ ∀ o ∈ inp.overlays, s.range.stop ≤ o.region.off ∨ o.region.stop ≤ s.range.off)
    ∧ (∀ id, s.src = .overlay id → ∃ o ∈ inp.overlays, o.id = id
        ∧ o.region.off ≤ s.range.off ∧ s.range.stop ≤ o.region.stop)
    ∧ (s.src = .zero → inp.logicalSize ≤ s.range.off) := by
  unfold segOk at h
  cases hs : s.src <;>
    simp only [hs, Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true, List.any_eq_true] at h <;>
    simp <;> grind

/-- A point covered by the segments of one kind lies in a segment of that kind. -/
theorem segsOf_covers (p : Src → Bool) (segs : List Seg) (b : Nat)
    (h : Covers (segsOf p segs) b) :
    ∃ s ∈ segs, p s.src = true ∧ s.range.off ≤ b ∧ b < s.range.stop := by
  obtain ⟨r, hr, h1, h2⟩ := h
  simp only [segsOf, List.mem_map, List.mem_filter] at hr
  obtain ⟨s, ⟨hs, hp⟩, rfl⟩ := hr
  exact ⟨s, hs, hp, h1, h2⟩

/-- Taking the overlay regions out of a list removes exactly their points. -/
theorem foldl_subtract_covers (b : Nat) (os : List OverlayNeed) : ∀ acc : List Range,
    (Covers (os.foldl (fun acc o => subtract acc o.region) acc) b ↔
      Covers acc b ∧ ∀ o ∈ os, ¬ (o.region.off ≤ b ∧ b < o.region.stop)) := by
  induction os with
  | nil => intro acc; simp
  | cons o os ih =>
    intro acc
    rw [List.foldl_cons, ih, subtract_exact acc o.region b]
    simp only [List.mem_cons, forall_eq_or_imp, and_assoc]

theorem planCheck_sound : Stmt.planCheck_sound := by
  intro inp segs h
  simp only [planCheck, Bool.and_eq_true, List.all_eq_true] at h
  obtain ⟨⟨⟨hcan, hseg⟩, himg⟩, hov⟩ := h
  have hs := fun s hs => segOk_spec inp s (hseg s hs)
  refine ⟨(isCanonical_iff _).1 hcan, fun s m => (hs s m).1, fun s m e => ((hs s m).2.1 e).1,
    fun s m id e => (hs s m).2.2.1 id e, fun s m e => (hs s m).2.2.2 e, ?_, ?_, ?_⟩
  · intro s m e o ho b h1 h2 h3
    have := ((hs s m).2.1 e).2 o ho
    omega
  · intro b hb hout
    have hc : Covers (imageNeedOutside inp) b :=
      (foldl_subtract_covers b inp.overlays inp.imageNeed).2 ⟨hb, hout⟩
    obtain ⟨s, m, hp, h1, h2⟩ := segsOf_covers _ segs b (coversAll_sound _ _ b himg hc)
    exact ⟨s, m, by simpa using hp, h1, h2⟩
  · intro o ho b hb
    obtain ⟨s, m, hp, h1, h2⟩ := segsOf_covers _ segs b (coversAll_sound _ _ b (hov o ho) hb)
    exact ⟨s, m, by simpa using hp, h1, h2⟩

/-! ## Confirmation -/

theorem flashDecision_write_iff : Stmt.flashDecision_write_iff := by
  intro p y n
  cases p <;> cases y <;> cases n <;> simp [flashDecision, pick, gate]

theorem flashDecision_policy_wins : Stmt.flashDecision_policy_wins := by
  intro y n
  cases y <;> cases n <;> simp [flashDecision, pick, gate]

theorem flashDecision_ask_iff : Stmt.flashDecision_ask_iff := by
  intro p y n
  cases p <;> cases y <;> cases n <;> simp [flashDecision, pick, gate]

/-! ## Verification outcome -/

theorem outcome_verified_iff : Stmt.outcome_verified_iff := by
  intro s w r
  cases s <;> cases w <;> cases r <;> simp [outcome]

theorem outcome_written_iff : Stmt.outcome_written_iff := by
  intro s w r
  cases s <;> cases w <;> cases r <;> simp [outcome]

theorem outcome_write_failure_wins : Stmt.outcome_write_failure_wins := by
  intro s r
  cases s <;> cases r <;> simp [outcome]

end Sdetch
