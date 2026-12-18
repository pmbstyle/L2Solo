import Lake
open Lake DSL

-- Local checkout path can be passed via `lake -KaeneasDir=/path/to/aeneas/backends/lean build`
-- (otherwise defaults to the portable relative path `../aeneas/backends/lean`).
def aeneasLeanPath : System.FilePath :=
  match get_config? aeneasDir with
  | some dir => dir
  | none => "../aeneas/backends/lean"

require aeneas from aeneasLeanPath

package «l2-progression-lean» where

@[default_target]
lean_lib «ProgressionLean» where
