import Lake
open Lake DSL

-- Clean-room C4 mathematical specification. This library intentionally has no
-- dependency on Aeneas, Mathlib, or any generated Lean model.
package «l2-c4-spec-lean» where

@[default_target]
lean_lib «C4Spec» where
