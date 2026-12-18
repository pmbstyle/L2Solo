import Lake
open Lake DSL

-- Local Aeneas checkout path can be passed via
-- `lake -KaeneasDir=/path/to/aeneas/backends/lean build`
-- (otherwise defaults to the portable relative path `../aeneas/backends/lean`).
def aeneasLeanPath : System.FilePath :=
  match get_config? aeneasDir with
  | some dir => dir
  | none => "../aeneas/backends/lean"

require aeneas from aeneasLeanPath
require «l2-c4-spec-lean» from "../l2-c4-spec-lean"
require «l2-progression-lean» from "../l2-progression-lean"
require «l2-c4-rules-lean» from "../l2-c4-rules-lean"
require «l2-economy-lean» from "../l2-economy-lean"
require «l2-geodata-lean» from "../l2-geodata-lean"
require «l2-stat-lean» from "../l2-stat-lean"
require «l2-combat-lean» from "../l2-combat-lean"

package «l2-c4-refinement-lean» where

@[default_target]
lean_lib «C4Refinement» where
