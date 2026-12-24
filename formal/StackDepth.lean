/-!
Model of the operand-stack rules that `verify_bytecode` checks
(`src/clorure/backend/verify.rs`). It covers straight-line instructions, jumps, branches, and
returns inside one frame; handlers and pending errors are outside the model.
-/

namespace Clorure.StackDepth

inductive Instr where
  /-- Pops `pops` operands and pushes `pushes` results, like `Const`, `Call`, and `MakeVector`. -/
  | op (pops pushes : Nat)
  | jump (target : Nat)
  /-- Pops the condition and either jumps or falls through. -/
  | branch (target : Nat)
  /-- Pops the result and leaves the frame. -/
  | ret

structure State where
  ip : Nat
  depth : Nat

/-- One machine step; no rule applies when an operand is missing. -/
inductive Step (program : List Instr) : State → State → Prop where
  | op {ip rest pops pushes : Nat} (h : program[ip]? = some (.op pops pushes)) :
      Step program ⟨ip, pops + rest⟩ ⟨ip + 1, rest + pushes⟩
  | jump {ip depth target : Nat} (h : program[ip]? = some (.jump target)) :
      Step program ⟨ip, depth⟩ ⟨target, depth⟩
  | branchTaken {ip rest target : Nat} (h : program[ip]? = some (.branch target)) :
      Step program ⟨ip, rest + 1⟩ ⟨target, rest⟩
  | branchNext {ip rest target : Nat} (h : program[ip]? = some (.branch target)) :
      Step program ⟨ip, rest + 1⟩ ⟨ip + 1, rest⟩

inductive Reachable (program : List Instr) : State → Prop where
  | start : Reachable program ⟨0, 0⟩
  | step {a b : State} (ha : Reachable program a) (h : Step program a b) : Reachable program b

/-- What the verifier establishes for an instruction entered with the given depth. -/
def Checked (depths : Nat → Option Nat) (ip depth : Nat) : Instr → Prop
  | .op pops pushes => pops ≤ depth ∧ depths (ip + 1) = some (depth - pops + pushes)
  | .jump target => depths target = some depth
  | .branch target =>
      1 ≤ depth ∧ depths target = some (depth - 1) ∧ depths (ip + 1) = some (depth - 1)
  | .ret => depth = 1

/-- `depths` is the table of entry depths that a successful verification computes. -/
structure Verified (program : List Instr) (depths : Nat → Option Nat) : Prop where
  start : depths 0 = some 0
  checked : ∀ ip depth, depths ip = some depth →
    ∃ instr, program[ip]? = some instr ∧ Checked depths ip depth instr

theorem step_preserves {program : List Instr} {depths : Nat → Option Nat}
    (hv : Verified program depths) {a b : State} (ha : depths a.ip = some a.depth)
    (h : Step program a b) : depths b.ip = some b.depth := by
  obtain ⟨instr, hi, hc⟩ := hv.checked _ _ ha
  cases h with
  | op h =>
    simp only [h, Option.some.injEq] at hi
    subst hi
    simpa [Checked] using hc.2
  | jump h =>
    simp only [h, Option.some.injEq] at hi
    subst hi
    exact hc
  | branchTaken h =>
    simp only [h, Option.some.injEq] at hi
    subst hi
    simpa [Checked] using hc.2.1
  | branchNext h =>
    simp only [h, Option.some.injEq] at hi
    subst hi
    simpa [Checked] using hc.2.2

/-- Every path reaches an instruction with the depth the verifier recorded for it. -/
theorem depth_conserved {program : List Instr} {depths : Nat → Option Nat}
    (hv : Verified program depths) {s : State} (h : Reachable program s) :
    depths s.ip = some s.depth := by
  induction h with
  | start => exact hv.start
  | step _ hstep ih => exact step_preserves hv ih hstep

/-- A verified program never underflows or leaves the program: it can always take a step, or it
is at a return with exactly one value. -/
theorem progress {program : List Instr} {depths : Nat → Option Nat}
    (hv : Verified program depths) {s : State} (h : Reachable program s) :
    (∃ next, Step program s next) ∨ (program[s.ip]? = some .ret ∧ s.depth = 1) := by
  obtain ⟨ip, depth⟩ := s
  obtain ⟨instr, hi, hc⟩ := hv.checked _ _ (depth_conserved hv h)
  cases instr with
  | op pops pushes =>
    obtain ⟨rest, rfl⟩ := Nat.exists_eq_add_of_le hc.1
    exact .inl ⟨_, .op hi⟩
  | jump target => exact .inl ⟨_, .jump hi⟩
  | branch target =>
    obtain ⟨rest, rfl⟩ := Nat.exists_eq_add_of_le' hc.1
    exact .inl ⟨_, .branchTaken hi⟩
  | ret => exact .inr ⟨hi, hc⟩

end Clorure.StackDepth
