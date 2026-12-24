/-!
Model of the UTF-16 surrogate arithmetic in `Reader::read_unicode_escape`
(`src/clorure/reader.rs`). The reader combines a high and a low surrogate with
`0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00)`.
-/

namespace Clorure.Utf16

def IsHigh (unit : Nat) : Prop := 0xd800 ≤ unit ∧ unit ≤ 0xdbff

def IsLow (unit : Nat) : Prop := 0xdc00 ≤ unit ∧ unit ≤ 0xdfff

/-- Scalar values that UTF-16 represents with a surrogate pair. -/
def IsSupplementary (scalar : Nat) : Prop := 0x10000 ≤ scalar ∧ scalar ≤ 0x10ffff

def decode (high low : Nat) : Nat :=
  0x10000 + ((high - 0xd800) <<< 10) + (low - 0xdc00)

def encodeHigh (scalar : Nat) : Nat := 0xd800 + (scalar - 0x10000) / 1024

def encodeLow (scalar : Nat) : Nat := 0xdc00 + (scalar - 0x10000) % 1024

/-- A decoded pair is always a valid scalar value, so `char::from_u32` accepts it. -/
theorem decode_isSupplementary {high low : Nat} (hh : IsHigh high) (hl : IsLow low) :
    IsSupplementary (decode high low) := by
  unfold IsHigh at hh
  unfold IsLow at hl
  unfold IsSupplementary decode
  omega

theorem decode_encode {scalar : Nat} (h : IsSupplementary scalar) :
    decode (encodeHigh scalar) (encodeLow scalar) = scalar := by
  unfold IsSupplementary at h
  unfold decode encodeHigh encodeLow
  omega

theorem encode_decode {high low : Nat} (hh : IsHigh high) (hl : IsLow low) :
    encodeHigh (decode high low) = high ∧ encodeLow (decode high low) = low := by
  unfold IsHigh at hh
  unfold IsLow at hl
  unfold decode encodeHigh encodeLow
  omega

end Clorure.Utf16
