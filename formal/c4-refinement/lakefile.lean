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
require «l2-c4-spec-lean» from "../c4-spec"
require «l2-progression-lean» from "../aeneas/progression"
require «l2-c4-rules-lean» from "../aeneas/c4-rules"
require «l2-economy-lean» from "../aeneas/economy"
require «l2-geodata-lean» from "../aeneas/geodata"
require «l2-stat-lean» from "../aeneas/stat"
require «l2-combat-lean» from "../aeneas/combat"

package «l2-c4-refinement-lean» where

@[default_target]
lean_lib «C4Refinement» where
