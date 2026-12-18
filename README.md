<a href="https://l2solo.com">
<img alt="Lineage2 Solo local server" src="https://github.com/user-attachments/assets/feaccb0c-2d3b-4c47-a3b0-79b40ca0e7a5" />
</a>


# L2Solo (C4: Scions of Destiny)

Old-school Lineage 2 solo play, locally in a live world with over 1700 bot population.

L2Solo is a local-first Lineage II C4 server emulator, tuned for a solo MMO experiment: one real player, a live world, and bots with AI that makes the server feel alive.
Nothing is auto-generated. Everything in the world is the result of a player's or a bot's actions.

**Project status:** PUBLIC BETA

🏗️ Work in progress. Playable.

Start with the **[Playing with Bots player guide](docs/player-guide/README.md)**. Find your first party, make friends, trade, and lead your clan into raids and sieges.

See [what bots can do](#what-bots-can-do-in-l2solo) and browse the [in-game commands](#in-game-commands).

💬 [Discord](https://discord.gg/dXsQ8SJA7k)
Support, updates, and communication. Join the Discord to stay up to date with development.

⚔️ [Game client](https://drive.google.com/file/d/1u0nW3m9c6Hql8sR9POQAcvglxIno23lv/view?usp=sharing)
Clean C4 client protocol 656

🧩 [L2Solo client mod](https://drive.google.com/file/d/1T1HFhTrkfq0qN7v5rONDbZwD35E82YdS/view?usp=sharing)
Optional but highly recommended for a better experience


💻 Simulation - everything that is happening in the game world besides player actions.

🧊 Cold bots - bots in the background, everywhere on the server where the player cannot see. Works like a less detailed simulation but keeps base bot abilities, stats, and goals, including cold bot parties, clans, etc. Bots become cold when goes out of the player's view range. Can communicate, including with the player (optional LLM integration). Uses much less compute.

🔥 Hot bots - bots that the player can see, or within maximum client view range. Any cold bot can become hot if the player is nearby. Highest detail level, uses much more compute for realistic movement, actions, etc.

🌳 Static bots - static traders in towns and crafting stations in Giran. Needed only for a specific function, no brain, no communication or goals.


## What Bots Can Do in L2Solo

Bots are adventurers with their own classes, gear, Adena, and goals. You can meet them in a starter village, hunt alongside them, buy gear they crafted, or lead them into a raid.

### 🦾 Starting out and leveling up

- **Start in the beginner regions.** New adventurers arrive in waves, so you can meet low-level bots even after earlier groups have moved on to harder areas. The adventuring population can grow to 1,700 bots.
- **Earn XP and change profession.** Bots gain XP and SP from hunting, advance to their next profession at levels 20, 40, and 76, and automatically learn the skills available to their class as they level up.
- **Keep playing out of sight.** The world simulates bots beyond your view too. They can hunt, travel, trade, and make progress on the same characters you meet in game. Town service characters such as permanent shopkeepers and crafting stations stay at their posts.

### ⚔️ Hunting and farming

- **Pick a hunting ground.** Bots look for monsters they can handle with their current level, gear, and skills. They can move on when a camp is crowded, fights are going badly, or they need a particular drop.
- **Fight according to class.** Archers try to keep their distance, mages choose spells they can afford to cast, and summoners fight with their servitors. Dwarves with Spoil can use Sweep to collect extra materials and other loot.
- **Manage supplies and recover.** Bots use potions and class-appropriate shots, rest when low on HP or MP, and retreat from dangerous fights. They can respawn after dying and switch to easier hunting grounds after repeated losses.
- **Make town trips.** Bots sell loot, restock, visit the Newbie Guide when eligible, and take Gatekeeper routes or walk where a route is available. If a bag fills up, a bot may clear out low-value items so it can keep hunting.

### 🎒 Getting a specific item

- **Choose an upgrade.** Bots look for gear that fits their class and level. They can keep a complete armor set for its bonus and set aside Adena for supplies before spending on gear.
- **Buy the finished item.** Bots can use NPC shops for basic gear, buy from other characters, or post a buy order. If a finished item is too expensive, they can save up or pursue another source.
- **Hunt for the item or its parts.** Bots can target monsters that drop the item they want, or collect the recipe and materials through drops, Spoil, or trade. They can look for a party when the source is too tough to farm alone.
- **Turn materials into gear.** Bots can use a dwarven crafter or a crafting station to turn components into equipment. They can also take compatible swords to a blacksmith to make dual swords.
- **Improve their build.** Bots can enchant equipment, use the Blacksmith of Mammon to unseal eligible armor, and add a Special Ability to a suitable weapon with a Soul Crystal. They can also get dyes and pay to apply a henna symbol.

For example, a tank looking for a **Blue Wolf Breastplate** could buy one from a shop that has it in stock. If it pursues a crafting route, it can gather the recipe, breastplate parts, and other materials for a dwarven crafter. The finished breastplate also drops from monsters, including Glow Wisps in Blazing Swamp. You can check those sources yourself with `.items Blue Wolf Breastplate`.

### 💰 Trading and town services

- **Buy and sell through private stores.** Bots can sell spare gear, materials, and consumables, buy things they need, and advertise in trade chat. Use the in-game **Market Board** to look for items, buyers, or crafting offers by town. Some listings let you arrange a meeting with the bot.
- **Trade face to face.** Target a bot and use `.trade` to open a trade. Bots can make offers for items they need and decide whether to accept based on what you offer.
- **Craft for other characters.** Dwarven crafters can make equipment, components, Soulshots, Spiritshots, and Blessed Spiritshots. Their offers depend on the recipes and crafting skills available to them.
- **Sell buffs.** Target an eligible buffer and type `.buff` for a quote. Bots can also buy buffs from one another before going back out to hunt.

### 🤖 Hunting with a party

- **Form their own groups.** Bots look for suitable teammates to level, farm materials, or take on stronger monsters. Tanks draw attacks, damage dealers focus targets, and support classes heal, buff, restore MP, or resurrect allies according to their skills.
- **Join your party.** Use `.bp` to find available bots by level or role, or `/invite <name>` to invite a particular bot. Your main party can hold you and up to eight companions. A bot may be busy or decline an invitation based on its relationship with you.
- **Let you lead an existing bot party.** Use `.joinparty <name>` to ask to lead that bot's party, or `.joinparty` to ask the nearest eligible group. The group can resume its own hunt after you leave.
- **Follow your orders.** Use `.b` to make companions follow, hold, or regroup. You can set their combat behavior, choose who pulls monsters, and toggle loot pickup. Collected loot follows your party's distribution settings. Bring companions to town when they need to restock.

### 💬 Chat and friendships

- **Talk in game.** Bots can greet you, call for a party, advertise trades, and warn about PKs. Address a companion by name for simple requests such as `follow`, `wait`, or `heal`. With optional AI dialogue enabled, bots can have more open-ended conversations.
- **Remember how you treat them.** Shared hunts and help can build trust. Insults and hostile behavior can hurt your chances of teaming up again. Some bots prefer company, while others are more comfortable hunting alone.
- **Keep a regular group.** Use `.bf` to manage bot friendships and build a **const party**, a regular group of friends you can invite again.

### 🛡️ Clans and raids

- **Build and grow clans.** Bots can found clans, recruit members, contribute Adena and materials, and work toward clan halls and higher clan levels. Eligible autonomous leaders can pursue the **Pursuit of Clan Ambition** quest to reach clan level 5.
- **Work toward shared gear goals.** Clan members can gather ingredients together, use the clan warehouse to pool resources, and craft or pass along equipment to clanmates.
- **Organize raids.** Bot clans can choose a boss, assemble several parties, and stock up before setting out. Bots can raid with you too, including against Queen Ant, Core, and Orfen for a chance at epic jewelry.
- **Fight in several parties under your command.** If you lead a clan and already have a main party, you can create additional parties of up to nine bots each from your own clan. The parties can focus on the same boss and share loot under the main party's rules. Each party handles its own healing, buffs, and resurrection. As clan leader you can save and reassemble those lineups with `.partysave` and `.partyrestore`.

<details>
<summary>Queen Ant, Core, and Orfen encounter details</summary>

- These bosses use their C4 stats and scripted mechanics, including guards, healers, and Orfen's retreat and pull. Autonomous clans can fight them while you are elsewhere.
- Players can fight these three bosses beyond the usual +8 Raid Curse threshold. C4 deep-blue drop penalties, shared raid stat reductions, and ordinary loot rates still apply. Epic jewelry has a separate 30% chance to drop one item at default settings. The `General.epicDropChanceRate` setting controls that chance independently of the leveling preset.
- Queen Ant respawns after **36 ± 17 hours**, Core after **60 ± 23 hours**, and Orfen after **48 ± 20 hours**. Their rings and earring are also available in the admin shop. Wearing two copies of the same piece grants its passive effect once.

</details>

### 🗡️ PvP and clan wars

- **React to threats and disputes.** Bots can defend themselves or their teammates, warn someone competing for the same monsters, or retreat when a fight looks too risky. Some bots hunt other characters as PKs.
- **Take part in clan wars.** Autonomous clans can declare, answer, or withdraw from wars. They can send groups after enemy clan members and change course when they're taking too many losses.

For more party and trade commands, see the [in-game command reference](#in-game-commands).

## Castle sieges

Gludio, Dion, Giran, Oren, Aden, Innadril and Goddard each have their own siege schedule. Leaders of clans level 4 and above can register at a castle messenger. Use `.siege [castle]` to command your clan parties on attack or defense. You can assign defensive posts or send a party after an enemy headquarters. Eligible bot clans can also launch assaults and defend their castles. See the [player guide to sieges](docs/player-guide/pvp-and-sieges.md) for orders and registration.

Open **Castle Sieges** in World Observer for owners, countdowns, registrations and castle finances. In the desktop launcher, use **Settings → Castle sieges** to configure participation and timing.

## Offline character autopilot

From the desktop launcher's **Home** screen, open **World Observer** and choose **Autopilot**. Select an offline character, then set a target level, choose a drop to collect or select **Free progression**. Choose how to handle new loot before starting. Stop the run in World Observer or sign in to the game to take control again.

## Latest updates

- **2026-12-04** Castle sieges, offline character autopilot, dual-sword forging and siege settings in the launcher.
- **2026-11-22** Clan level 5, bot Soul Crystal progression, trade and economy updates, and improved bot dialogue.
- **2026-11-20** Multi-party support. Ant Queen, Core, and Orfen. Epic jewelry. Bot economy improvements and bug fixes
- **2026-11-13** Bot AI improvements, clan raid expeditions, party and movement fixes
- **2026-11-09** Shot production and recipe supply, bot recovery, inventory and cross-floor combat fixes, Windows launcher updates
- **2026-11-08** Bug fixes, bot progression, garden of eva doors, launcher update
- **2026-11-07** L2Solo launcher, server and bot progression optimization, bug fixes
- **2026-10-30** Clan wars, geodata, bug fixes
- **2026-10-26** Server stability, better AI, spoil, hunting, bug fixes
- **2026-10-18** A living world economy, market board, better bot progression
- **2026-10-03** Bot and performance fixes, player-led raids, better observer, quests and more
- **2026-09-29** Market, recipes, bot shoulshots craft, paid buffs, fixes and improvements
- **2026-09-26** Bot raid boss farm, player bot party join, SA, fixes and updates
- **2026-09-22** Bot progression, clan party, craft, trading fixes; realistic bot and clan names
- **2026-09-21** L2Solo client mod, server-side mod support, in-game items db
- **2026-09-20** Clan halls, clan craft goals, clan WH resources collection, fixes and improvements
- **2026-09-17** Death exp penalties, overhit bonus, max level setting, bot lucky protection
- **2026-09-17** Gameplay fixes, clan progression, skills, and town services
- **2026-09-14** Better class-specific bot gameplay, fixes, and improvements
- **2026-09-12** Bot persistent social memory and hot/cold PvP
- **2026-09-08** Pets, striders, clan lvl 4, fixes and updates
- **2026-09-06** Bot PvP, save game, save TP location, optimization, chat, navigation
- **2026-09-04** Player clan warehouse use for equipment exchange, bug fixes

<details>
<summary>Earlier</summary>

- **2026-09-02** AFK trade, market observer, xN mob fix
- **2026-08-31** Expand bot world simulation, arena duels, and server knowledge tools
- **2026-08-28** Skills, bot behavior, gear planning, and seeder fixes and improvements
- **2026-08-27** Add LLM-driven clan management
- **2026-08-26** Observer update, better and faster, player clan crest control, player clan goal control
- **2026-08-25** Bot clans update follow-up, bug fixes
- **2026-08-24** Bot clans, better cold/hot performance, bug fixes, and more
- **2026-08-20** Loot and mob skills bug fixes, bot social graph base
- **2026-08-19** Runtime optimization, cold bot progression bottlenecks fix, bot equipment enchantment
- **2026-08-18** Fixes, cold bots progression, better AI compatibility
- **2026-08-17** Fix cold bot progression, melee and polearm attack range, raid minion party fear
- **2026-08-16** Summoners, BD, SWS, agro skills and Observer update
- **2026-08-15** Blade Dancers and Sword Singers bot progression update
- **2026-08-15** Raid Encounter and Gameplay Stability Update
- **2026-08-15** Server stability and performance update
- **2026-08-13** Fix hot party performance issues, fix raid boss attack freeze
- **2026-08-13** Raid bosses, better bot progression and market use, skill fixes, party finder update
- **2026-08-11** Expand C4 world content and bot progression systems
- **2026-08-09** Expand C4 world content and runtime fidelity

</details>

See the full update log on our Discord server.

<p align="center">
<img src="https://github.com/user-attachments/assets/ddb9c791-63ef-4c9f-861a-be822340a866" />


<img src="https://github.com/user-attachments/assets/99695c45-80e8-4300-afa6-cada58ccd3bd" />
</p>

## C4 proof scope and depth

The C4 reference model is a hand-written Lean 4 specification (`crates/l2-c4-spec-lean`, no Aeneas or Mathlib) plus a separate Aeneas refinement bridge (`crates/l2-c4-refinement-lean`). It proves exact integer, rational and abstract-model properties; bit-exact f64/RNG evaluation, data rows, SQLite/packet/transaction behavior and runtime wiring remain oracle-vector or runtime tested. This is the Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization state (complete/maximal, reference-perfect; it supersedes Goal v13 C4 Reference Perfection, Goal v12 Reference Certainty Closure, the Goal v11 model-sync freeze, the Goal v10 runtime-target freeze and the Goal v9 reference/residual closure; M5 depth baseline `develop` `ec1b426e3`); the runtime goal is Goal v15 one-pass clean-core runtime. Per-rule evidence, provenance and evidence are in [`verification/c4/README.md`](verification/c4/README.md), [`verification/COVERAGE.md`](verification/COVERAGE.md) §8.10 and [`verification/c4/gap-report.md`](verification/c4/gap-report.md).

**Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (2026-12-18; current truth; complete/maximal; ready for Goal v15 one-pass clean-core runtime).** Goal v14 completes and maximizes the Lean reference model and the Aeneas bridge without changing Rust runtime, data, live/save or tests; the next goal is Goal v15 one-pass clean-core runtime. The Goal v13 reference-perfect baseline is retained: `status: reference-perfect`, 316/316 rules + A1–A11 final, all nine readiness zero fields 0 (`semanticUnresolved`, `referenceLimitations`, `dataGaps`, `openUnresolvedDivergences`, `referenceProofDebt`, `explicitCeiling`, `C4OutOfScope`, `mediumConfidenceOpen`, `modelSyncDebt`), `referenceProofDebt` 0, `readyForRuntime: true`, `readyForGoalV14: true` (Lean-completeness readiness) and `readyForGoalV15: true` (one-pass clean-core runtime readiness); lead-decided sign-off 3/3 (`policy-boundary`, `A7`, `A10`; no user sign-off). Authority labels: `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1; statuses resolved 51 / runtime-handoff 265 / data-handoff 0; confidence high 79 / medium-high 237 / medium 0. Goal v14 records `leanCompleteness` in `verification/c4/runtime-target-decisions.json` and the generated `runtime-target-matrix.json`/`.md`, and adds `verification/c4/lean-completeness-matrix.json`/`.md` and the `verification/c4/lean-to-rust-handoff.json`/`.md` handoff pack.

**Lean completeness and bridge maximization.** `verification/c4/lean-completeness-matrix.json` classifies all 316/316 rules: lean-model-complete 43 / bridgeable-now 5 (all 5 bridged in Goal v14) / runtime-dependent-bridge 252 / policy 16. Every `none`/`partial`/`unsupported` Lean layer is classified and explained; `pureLeanGapsRemaining` 0; `fakeBridges` 0. Bridges move 22→27 (20→25 proven, 2 runtime-equivalence; 9 refined); all 5 `bridgeable-now` rules are bridged in Goal v14 — `geodata.los`, `prototype.geodata_model`, `summon.servitor_lifecycle`, `stats.vitals_and_load` and `effect.damage_reflection` (component scope where stated; full runtime pieces remain in RTO groups). New C4Refinement modules `Reflection.lean` (`reflectionSplit_eq_effect`, `melee_reflection_split_refines_reflection`) and `Vitals.lean` (`clamp_vital_index_refines`, `clamp_vital_index_lt`, helpers) plus extended `Geodata.lean` LOS theorems (`seeOverClear_eq_losSeeOver`, `see_over_clear_refines_losSeeOver`, `see_over_clear_refines_losDecision_near2d`) carry the bridge: 105 audits across 15 modules (up from 96 audits / 13 modules); C4Refinement axiom audit passed with 105/105 `#print axioms`, standard axioms only, no `sorry`/`admit`, 0 warnings. The 3 P3 pure-Lean closures are preserved (`damage.reflection`, `enchant.stat_scaling`, `req.bitmask_evaluator`).

**Pure-Lean model completions.** C4Spec starts from the 5,117-theorem baseline and adds 84 persist-all Effects theorems (buffs, debuffs, toggles, periodic DoT/HoT/mana state, remaining expiry, phase and restore order: `PersistAllEffect`, `PeriodicState`, `persistAllEffects`, `pruneAllEffects`, `serializeAllOne`, `deserializeAllOne` and their invariants), 67 Pvp/Shots/Economy general invariants (`pvp.kill_tally` complete kill-outcome partition, `shot.item_grade_compatibility` general iff/known tables, `shop.castle_tax` exact floor-quotient and general quoteChanged), and the model-lean-2 second-wave general invariants (169 declared: 160 rule-mapped — Combat 30, WeaponSets 60, Pet 35, Social 30, Economy 5 — plus 9 helper lemmas); final exact totals: 5,437 C4Spec audits and 5,152 rule theorem claims. C4Spec has 61 modules / 61 proof modules, standard axioms only, no `sorry`/`admit`, 0 warnings and 0 unlisted/unaudited declarations after final sync.

**Runtime handoff (Goal v15 one-pass clean-core runtime).** 10 groups / 273 rule ids (+1 non-RTO residual enchant.stat_scaling#1): `RTO-01..RTO-10` cover 265 runtime-handoff rules + 8 resolved rules with residual runtime-equivalence components; `enchant.stat_scaling#1` stays outside RTO as a handoff note. `verification/c4/lean-to-rust-handoff.json` + `.md` is the per-RTO/rule handoff pack: Lean spec/defs, canonical constants/defaults, expected vectors, edge/invariant list, acceptance criteria, implementation notes, pass order/dependencies and the blocking re-promotion plan. Runtime pass order: data/loader → combat/A6 → SA/pet → death/party/Q402/expMul/overhit → weight/shop/clan/etc → Noblesse/Olympiad/Hero → conformance/blocking re-promotion + Aeneas closure. Blocking re-promotion (after runtime alignment, adapter/conformance parity and lead approval): `magic.resist_outcome`, `hit.blow_land`, `magic.success_rate`, `resurrect.mass`, `resurrect.pet` and the other advisory RTO-05/RTO-10 rules.

**A6, SA, pet and other final targets (four-build reference).** Shield block is rolled first with a conditional perfect block using 2 × target DEX factor (perfect damage 1, never crits); magic crit ×4 precedes the two-stage resist check in every branch (full-failure base 1, half ×0.5, full base) using a resist helper with offsets −130/−100, clamps [0,95]/[1,95], WIT² ratio and caster-state adjust 0/+160; magic crit chance is `casterWIT × 0.5 × mCritRateMul + mCritRateAdd` with no armed gate; blow landing is `min(80, positional × height × DEX × blowRate × (blowChanceParam+100)/100 × casterBlowMult)`; blow damage uses the 6.0 crit-add constant, continuous spread, positional crit tables and no minimum-1 denominator guard; combat arithmetic is double-precision with truncation at application; effect landing keeps the public/data target with explicit BaseLandRate defaults 80/50/40. SA Magic Paralyze 3075/3079: 120 s, activate_rate 20, lv_bonus_rate 1, WIT, 5% item bindings, no −50% speed, item proc then effect landing; the 15 s catalog is a final L2Solo compatibility policy. Pet resurrection 2179 uses WIT factor `1 + WIT bonus/100` (WIT 20 → 1.00, WIT 1 → 0.40, WIT 99 → 47.20; power 200 gives 100% at WIT ≥ 6 and 80/84/88/92/96% at WIT 1/2/3/4/5); ineligible-pet eligibility defaults and mass resurrection 1254 range 200 are final. Castle shop tax resolves the reference residence tax-complement keyword/fields and final display/charge/tribute/reporter formulas. Noblesse/Olympiad/Hero targets are final: subclass 75 + Path, skills 1323–1327 and 325/326/327, Harmony 250 / Symphony 400, Hero weapons 6611–6621, 18+3/week Olympiad points, 20:00–24:00, 22 arenas, 45/180 s, exchange >40 cap 2000 at 1000 GP/point, hero/standby +100, classless 50, transfer `min(floor(p1/3), floor(p2/3))`, hero match_count ≥ 5 / wins ≥ 1 / exact tie → no hero, season reset, post-C4 hero-skill script excluded, Hero weapon passives as PvP anchor; Giran Arena's 6 rules are a final L2Solo-policy non-C4 extension (`runtime-handoff` #332); persist-all effect expiry (confidence high), raid-balance configurable flag default off (0.75 optional) and 15 s PvP flag are final policy defaults.

**C4 reference data closure (D2-11).** Full C4 snapshot 7,849 items = 7,838 public C4 + 11 four-build-only; local 6,087; missing 1,762 (179 recipe + 64 quest); 782 recipes; 179 missing recipe ids and 64 quest ids all present in the full snapshot; 123 quest refs / 113 contract refs / 56 missing local; recipe closure 0 missing against the snapshot; public recipe refs 7,779 / 634 missing vs canonical 6,865 / 533; stackable 5,455 / 2,394; numeric audit 11 price / 18 weight / NPC fee 325+457 / shop list 71 = 72 / NPC 7420; D2-11 reconciliation audit pins `c4-full-item-snapshot.json`, `c4-full-recipe-snapshot.json` and `check_d2_reconciliation.mjs`. Local data import/loader/DB reconciliation is a Goal v15 one-pass clean-core runtime obligation.

**Formal, divergence, vector, conformance and command state.** `referenceProofDebt` 0; 5,437 C4Spec audits and 5,152 rule theorem claims (5,084 C4Spec + 68 C4Refinement); 105 audits across 15 modules; 27 bridged (25 proven + 2 runtime-equivalence), 9 refined; three P3 pure-Lean closures; 10 RTO groups covering 273 rule ids (+ the single non-RTO residual `enchant.stat_scaling#1`) for Goal v15 one-pass clean-core runtime. Divergence ledger v2: 417 divergences / 224 rules / 29 decisions (documented-final 193 / runtime-equivalence-obligation 186 / policy-final 24 / data-closed-by-c4-snapshot 14; all 417 `referenceFinal: true`; 29 decisions final with Goal v15 one-pass clean-core runtime wording; `openUnresolvedDivergences` 0). Vectors 7,428 across 103 files (+43 vs 7,385; includes 14 data reconciliation vectors in `d2-reconciliation.json` under non-blocking `shop.price_resolution`); the `effects.json` `restore-filter-expired` vector is now aligned to the persisted schema (clean model keeps `debuff1`, drops `dot1`; `buff2` expired; same 5 restored keys) after the generator fix. Citations 549. Blocking 75 PASS (`hit.blow_land`, `magic.success_rate`, `resurrect.mass` and `resurrect.pet` demoted with crosswalk; `magic.resist_outcome` advisory; re-promotion per the handoff plan after runtime alignment and lead approval); crosswalk 22 entries / 20 explained / 15 explained runtime-lag / 2 unsupported / 0 unapplied; mismatch 18 rules / 129 vectors / 0 new-finding; conformance pass 113 / fail 18 / unsupported 79 / not-executed 106; adapter 4,306 handled / 3,392 supported = 3,263 pass / 129 fail / 914 unsupported; union 3,887/7,428 (52.33%); existing C4 tests 40/40 unchanged; Rust tests read only non-A6 vectors. Commands: `bash verification/check-proofs.sh c4-spec`, `bash verification/check-proofs.sh c4-refinement`, `python3 verification/c4/check-theorem-audits.py --check`, `python3 verification/c4/check-coverage.py --check`, `node verification/c4/gen-oracle-vectors.mjs --check`, `node verification/c4/gen-crosscutting-catalog.mjs --check`, `python3 verification/c4/check-citations.py --check`, `node verification/c4/check-runtime-target-matrix.mjs --check`/`--selftest` (197 cases), `node verification/c4/check-reference-status.mjs --check`/`--selftest` (102 cases), `node verification/c4/conformance/run-conformance.mjs --blocking`, `git diff --check`.

### Historical snapshots (Goal v13 and earlier; retained historical evidence; superseded by the Goal v14 current truth above)

> **Historical Goal v13 and earlier snapshots.** The Goal v13 reference-perfection paragraph, the Lean formalization depth table and the Goal v12/Goal v11/Goal v10/Goal v9/M5 paragraphs below are retained historical evidence; their counts, labels and runtime-handoff wording are superseded by the Goal v14 current truth above.

**C4 reference perfection (Goal v13; 2026-12-18; historical baseline; retained historical evidence; superseded by the Goal v14 current truth above).** Goal v13 closes reference perfection for all 316 rules and A1–A11 (`status: reference-perfect`, `readyForRuntime: true`, `readyForGoalV14: true`, lead-decided; 3/3 sign-off items `policy-boundary`/`A7`/`A10` lead-decided, no user sign-off; 9/9 readiness zero fields 0). Authority labels: `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1; statuses resolved 51 / runtime-handoff 265 / data-handoff 0; confidence high 79 / medium-high 237 / medium 0. Goal v13 makes no Rust runtime, data or live/save change; the runtime goal is Goal v14 clean-core runtime, with the 10 `runtimeEquivalenceObligations` groups covering that runtime work separately from the final reference target. Full rows and evidence are in [`verification/c4/README.md`](verification/c4/README.md), [`verification/COVERAGE.md`](verification/COVERAGE.md) §8.9 and [`verification/c4/gap-report.md`](verification/c4/gap-report.md).

**Lean formalization depth (316 rules).** Every registry rule has an explicit A–E level and target; the taxonomy, target mapping and `check-depth.py --strict` completion gate were introduced by M0, and current levels equal targets: A 83 / B 116 / C 89 / D 28 / E 0. **Not modeled: 0. Below target: 0.**

| Domain | Rules | A cur/tgt | B cur/tgt | C cur/tgt | D cur/tgt | E cur/tgt | Not modeled | Below target |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| D1 | 51 | 15/15 | 13/13 | 23/23 | 0/0 | 0/0 | 0 | 0 |
| D2 | 40 | 12/12 | 17/17 | 8/8 | 3/3 | 0/0 | 0 | 0 |
| D3a | 38 | 7/7 | 3/3 | 28/28 | 0/0 | 0/0 | 0 | 0 |
| D3b | 33 | 3/3 | 18/18 | 12/12 | 0/0 | 0/0 | 0 | 0 |
| D4 | 43 | 11/11 | 20/20 | 12/12 | 0/0 | 0/0 | 0 | 0 |
| D5 | 20 | 10/10 | 9/9 | 0/0 | 1/1 | 0/0 | 0 | 0 |
| D6 | 54 | 23/23 | 23/23 | 3/3 | 5/5 | 0/0 | 0 | 0 |
| D7 | 34 | 2/2 | 13/13 | 1/1 | 18/18 | 0/0 | 0 | 0 |
| D8 | 3 | 0/0 | 0/0 | 2/2 | 1/1 | 0/0 | 0 | 0 |
| **Total** | **316** | **83/83** | **116/116** | **89/89** | **28/28** | **0/0** | **0** | **0** |

**C4Spec clean-room spec.** 5045 audited theorems in `C4Spec/CheckAxioms.lean` (4,977 at the Goal v9 baseline, +31 Goal v11 model-sync audits: Combat +4, Manor +27, plus the Goal v12 Noblesse/Olympiad Social target audits; standard axioms only; no `sorry`/`admit`). Final module inventory by pass: D1 progression/rewards/death/resurrection: DeathPenalty, Drops, Eligibility, ExpMul, Karma, LevelUp, Party, Pet, Progression, Pvp, Quest, QuestState, Rates, Resurrect, Rewards, SevenSigns, Sp; D2 economy/inventory/drop/warehouse/trade/shop: Craft, Drops, Economy, Enchant, Inventory, ItemSchema, Items, Store, Trade, Warehouse; D3a combat/stats/timing/modifiers: Combat, Modifiers, Npc, Stats, Timing; D3b effects/skills/shots: Effects, Enchant, Reflection, Regen, Shots, SkillReq, SkillTargets, Skills, Summons, WeaponAbilities, WeaponSets; D4 world/actor: Aggro, Geodata, Movement, PvpParty, Restart, WorldRules; D5 PvP/party/command-channel: Config, PvpParty, WorldRules; D6 social/events: Clan, Events, Manor, SevenSigns, Siege, Social; D7 quests/NPC/content: Content, DataSchema, QuestFlow, QuestRuntime; D8 rounding/RNG/data: ItemSchema, Rng, Rounding; Shared/support modules (no direct rule model claims): BridgeKernels, Requirements.

Final classification counts and `provenScope` are recorded per rule in the registry and coverage matrix; `provenScope` qualifies every proven/refined rule; coverage matrix 377 rows / discovery catalog 298/298 proposed IDs; `refinementStatus` none 297 / proven 17 / partial 2.

**Aeneas refinement bridge.** 68 audited theorems in 10 modules (Economy, Enchant, Geodata, Progression, ShopPrice, Siege, Warehouse, WeightPenalty, Servitor, HardCaps); 19 bridged rules (17 `proven`, 2 `partial`); 9 rules classified `refined`; `C4Spec/BridgeKernels.lean` adds 46 bridge-kernel theorems. The two partial rules (`enchant.chance_and_safe`, `siege.castle_services_and_recovery`) are post-runtime formal proof debt (unextracted runtime code/kernels; not upgradable by pure Lean without fake refinement); `weight.penalty_grade_and_effects` is the canonical proven/full rule in `C4Spec.Stats` (`refinementStatus: none`), while frozen-parity `C4Refinement.WeightPenalty` theorems remain attached to `inventory.weight_limit_and_penalty`; complete server review found the weight grade consumed only for movement/regeneration multipliers and status reporting, with no server-side grade-gated combat/quest/action check beyond the Lv4 zero-speed movement penalty (client/emulator quest gates remain a documented public divergence; #331/#340). Refined rules are the discrete progression, economy, enchant, geodata, shop-price, siege-delay, warehouse and weight-penalty kernels; all other modeled rules are clean-room proofs only, and runtime wiring is tracked under handoff issues. Death v2.1 and party Aeneas refinement are deferred to Goal v14 clean-core runtime; do not add bridge theorems against frozen legacy kernels — C4Spec proofs and oracle vectors carry reference truth. Goal v12 adds `Servitor.lean` (`servitor.exp_penalty`) and `HardCaps.lean` (`stats.hard_caps`); Goal v11 model-sync updated the Combat and Manor models/proofs/vectors.

**Verified Rust kernels.** Progression 13, C4Lean 20, Economy 9, Combat 7, Stat 7, Geodata 9, Planner 9, Wish 11. `check-theorem-audits.py --check` (governance pass) closes the declared/claimed theorem audit chain across all 10 Lean projects; C4Spec grew from 2,060 at the governance baseline (`b68725835`) to 5045 at Goal v12 (4,977 at Goal v9; +31 Goal v11 model-sync: Combat +4, Manor +27; plus Goal v12 Social Noblesse/Olympiad audits; 0 unlisted, 0 unaudited); 4742 rule theorem claims across 6 projects are bound to their claimed module crate, and C4Refinement has 68 audited theorems across 10 modules.

**Reference closure (Goal v9 historical snapshot; M5 depth baseline + Goal v8 v2.2 + Goal v9 residual closure; Goal v14 current counts are in the Goal v14 current-truth paragraph above).** jsRef 2536/2536 claims resolve; 102 oracle-vector files / 7,301 vectors with matching hashes; 531 citations; 411 reference divergences across 221 rules and 29 decisions (all 411 with public citations); 14 table schemas / 5 linked audits; coverage matrix 377 rows / 316 rules with the discovery catalog at 298/298 proposed IDs (0 unmapped); D2 data baseline 195 files matches. The roster of checks and final counts is in [`verification/c4/gap-report.md`](verification/c4/gap-report.md) §13. **v2.1 Q402 update:** the DataSchema authored-reward model/vector correction (3,200 EXP + SP 1,500 + 1,920/extra for 3..6 Coins of Lords, max 7,260, Sword of Ritual item 1161) added 3 C4Spec audits and 4 vectors and is included in the totals above; runtime `l2-quest-core` stays frozen and its Q402 reward remains a clean-core follow-up. **v2.1 death/party model update:** C4Spec/DeathPenalty, Clan, Party, Eligibility, PvpParty and Config encode the internal provisional canonical death linear taper (percent=max(4,10-(level-1)/8), halfBps=max(800,2000-25*(level-1)), truncation normal/quarter, enemy/war either-direction 25% quartering, same pledge/alliance friendly, gated enemy peaceCell zero, specialZone rational multiplier, dontDecexp skip, Lucky <5 && knows with counter caveat, 10/7/4 retired) and party model (10-entry table ending 1.72, >=20 bonus-count-only exclusion, strict 3-D 1500 reward range, pool-before-bonus truncation+remainder, post-share gap/EXP-only overhit/exprate nested truncations; quest credit 2500/400 kept separate). Frozen runtime/data remain on the legacy models. **Goal v8 reference closure (v2.2):** D-02/DEC-14, D-03/DEC-15, D-04/DEC-20, D-07/DEC-19 (#387), D-09/DEC-27 (#361) and D-11 are final/resolved; D-01..D-10 are final/resolved/no-change and D-11 resolved; canonical runtime-lag mismatches are triaged in `divergence-crosswalk.json` (#295/#291/#363/#375/#387/#361); canonical `weight.penalty_grade_and_effects` is proven/full in `C4Spec.Stats` with `refinementStatus: none` while frozen-parity `C4Refinement.WeightPenalty` theorems remain attached to `inventory.weight_limit_and_penalty`; conformance mismatch at the Goal v8 snapshot: 15 documented rules / 97 vectors with 0 new-finding, blocking 80 PASS, existing tests 40/40; findings #365–#371 reference-resolved (#369/#371 reclassified reference-corrected). **Goal v9 reference/residual closure (2026-12-18):** DEC-11 final (Option A: Q501 and Q503 both floor/truncation; pre-cutover JS Q503 `Math.round` is a frozen-runtime/JS divergence and the frozen adapter still rounds, crosswalk-documented; #292); DEC-16 final-fixed (C4 alliance cap = 12 clans including the leader, creation level >= 5, 10-day create-after-dissolution, 24h oust/dismiss; public C4 guide + pinned Mobius/Lisvus defaults + four-build cross-check; later chronicles differ C1 5 / C5+ 3; independent retail certification unavailable as explicit ceiling; #349/#364); party bonus table unchanged and now publicly corroborated (official C3.06 patch note 2-8 plus public C4-era before-tables 2-9 including 72%/1.72; L2 Classic 1.1..2.0 and High Five 1.1..2.2 differ); D-07 pet fixed-split EXP+SP expMul parity closed canonically (frozen pre-cutover runtime EXP-only is a parity divergence #322/#387; actor-Expertise-on-pets is an unconfirmed explicit limitation); pet restore-200 binary formula resolved (effective cap `min(100%, (power+20)%, caster-stat factor x power%)`; 200 restores full lost EXP for normal caster stats and never exceeds 100%; exact caster-stat/WIT detail explicit ceiling; blocking vectors unchanged; #322/#295); weight Lv4 complete server review (no grade-gated combat/quest/action check beyond Lv4 zero-speed; client/emulator gates public divergence; refinement ceiling unchanged; #331/#340); shop tax-complement provenance final (system tax-take rate loaded from the reference castle data script by the castle script parser, not a builder/DB command; exact parser keyword/token name explicit ceiling; #317); servitor binary scope explicit ceiling (no servitor-skill-id penalty found in the observed reward distributor; canonical public-emulator policy EXP-only solo / EXP+SP party; frozen blocking vectors EXP-only; #322); #143 resolved by c6394b7de (66 unspawned legacy NPCs cleared; separate from valid reward-group overall>100, 11 groups max 200). Conformance at the Goal v9 closure: status pass 118 / fail 16 / unsupported 76 / not-executed 106; adapter 4,292 handled / 3,412 supported = 3,314 pass / 98 fail / 880 unsupported; existing-oracle 549 executed (7.52%; 626 file-level); union 3,907..3,907 / 7,301 (53.51%); mismatch 16 documented rules / 98 vectors with 0 new-finding; blocking 80 PASS; existing tests 40/40; crosswalk 18 entries / 11 explained runtime-lag rules; classes vector-executable 183 / known-divergence 42 / uncovered 30 / runtime-path 31 / data-only 17 / model-only 13; model corrections pending 0 / follow-up 0 / open 0 / noChange 41.

**C4 runtime target freeze (Goal v10; 2026-12-18; historical snapshot — MSD-01..MSD-03 resolved by Goal v11; see the Goal v14 current truth above and the historical Goal v11 paragraph below).** Goal v10 freezes one unambiguous, machine-checkable C4 runtime target for Goal v14 clean-core runtime without changing runtime, data, models or vectors ([`runtime-target-matrix.md`](verification/c4/runtime-target-matrix.md), [`runtime-target-matrix.json`](verification/c4/runtime-target-matrix.json); source [`runtime-target-decisions.json`](verification/c4/runtime-target-decisions.json); drift guard [`check-runtime-target-matrix.mjs`](verification/c4/check-runtime-target-matrix.mjs), run with `--check` and `--selftest` in CI `c4-verification.yml` `c4-spec`). All 316/316 rules are labelled — `C4-public` 250, `C4-internal-provisional` 36, `L2Solo-policy` 10, `explicit-ceiling` 11, `out-of-scope` 9 (target classes also include `configurable` 1) — via 100 sparse overrides + 216 component/default rows; statuses resolved 50 / runtime-handoff 237 / explicit-ceiling 20 / out-of-scope 9. A1–A11 freeze the remaining target choices and explicit ceilings: A1 24 h/no-5-day clan-war target with public 5-day ceiling; A2 clan-hall defaults/ceilings; A3 SA Magic Paralyze data/no -50%/order; A4 pet core + WIT/edge ceilings + L2Solo pet policy; A5 manor C4 accounting + timing ceiling + model-sync item MSD-01 (resolved by Goal v11); A6 R-D3a-1 block-first conditional perfect (perfect damage 1 and never crits), R-D3a-2 crit-before-resist in all branches (full-fail base 1 / half x0.5; crit+resisted = 4, crit+half = 2*base, crit+full = 4*base), R-D3a-3 symmetric spread matches, adjacent ceilings, model-sync items MSD-02/MSD-03 (resolved by Goal v11); A7 Seven Signs C4-canonical/runtime, Olympiad/hero/Noblesse out-of-scope with numeric ceiling, cold-only bot clan 6-8, configurable siege scheduling, bot economy out-of-scope; A8 D2/data classifications; A9 runtime-adjacent handoffs/ceilings; A10 L2Solo policy boundary; A11 authority ledger. Lead sign-off on `policy-boundary`, `A7` and `A10` is recorded (required 3, pending 0, signed-off 3; 2026-12-18). At the freeze, formal proof debt (33 formal-only items: 22 proof-debt / 11 runtime-dependent / 0 semantic-target), runtime-only lag (16 mismatch rules / 98 vectors; 0 new-finding; 18 crosswalk entries / 11 explained runtime-lag / 2 unsupported) and model-sync debt (3: MSD-01..MSD-03; all resolved by Goal v11) were tracked separately; reference counts were 4,977 C4Spec audits; 62 refinement; 4,668 claims; 102/7,301 vectors; 531 citations; 411/221/29 divergences; 377 coverage rows; depth 316/316; conformance 118/16/76/106; blocking 80; tests 40/40; handoff to Goal v14 clean-core runtime; no fake bridge claims. Goal v11 current counts are in the paragraph below.

**C4 reference certainty closure (Goal v12; 2026-12-18; historical snapshot — superseded by the Goal v14 current truth above).** Goal v12 finalizes all 316 rule targets and A1–A11 (`status: reference-complete`, `semanticUnresolved: 0`, `modelSyncDebt: 0`, `readyForRuntime: true`, `readyForGoalV14: true`); lead-decided (no user sign-off); no Rust runtime, data or live/save change; the runtime handoff is Goal v14 clean-core runtime. Full target rows, evidence and limits are in [`verification/c4/README.md`](verification/c4/README.md) and [`verification/c4/gap-report.md`](verification/c4/gap-report.md) §18. Final authority ledger: `C4-public` 261 / `C4-internal-canonical` 39 / `L2Solo-policy` 16; target classes `C4-canonical-public` 261 / `C4-canonical-internal` 39 / `L2Solo-policy` 15 / `configurable` 1; the 36 internal labels are finalized as `C4-internal-canonical`; A7 top-level is `C4-public` / `resolved`; A10 top-level is `L2Solo-policy` / `resolved`; the three sign-off items `policy-boundary`, `A7` and `A10` are lead-signed-off (no user sign-off). Rule-status tallies (resolved / runtime-handoff / data-handoff) = resolved 51 / runtime-handoff 263 / data-handoff 2. The 11 former default rows are final: craft/item data-handoff #318/#359 (782 recipes; 179 missing ids confirmed present in full C4 item data); enchant defaults 40/66/52/54, safe 3 / full-body 4 (#321/#347); geodata resolved; siege (#212/#334); shop tax (#317); clan hall `nDay` pass-through default 7, 24 h/8-fail, static table (#349); manor accounting (#348); SA (#329); servitor EXP-only (#322/#387); resurrect.pet full-restore/WIT limit (#295/#322). A2–A6 are closed to final defaults. Noblesse/Olympiad (all three rules) are `C4-internal-canonical` / `C4-canonical-internal` / `runtime-handoff` #350: Noblesse = subclass 75 + Path to a Noblesse (third-class not required), skills 325/326/327/1323–1327, items 7694/6842, Hero weapons 6611–6621 (PK-drop exempt); Olympiad = monthly 18 initial + 3/week (days 7/14/21/28), 20:00–24:00, 22 arenas, 45 s/180 s, eligible Noblesse + third-class + main class + points > 0, `min(floor(p1/3), floor(p2/3))` transfer, non-classed bonus 50, exchange > 50 @ 1000 GP/point, 1 hero/main class (match_count ≥ 5, wins ≥ 1; points then matches; exact tie → no hero; one-month status). Giran Arena (6 rules) is a final L2Solo-policy non-C4 extension, `runtime-handoff` #332. The 9 L2Solo-policy + 1 configurable decisions are final (persist-all effect expiry as L2Solo-policy `runtime-handoff` #293; configurable raid balance defaulting to raw C4 overlay with optional 0.75 flag off; preserved pet/overcap/15 s PvP policies; resolved beginner reward/QA preset/A* heuristic/bot town-travel). Formal proof debt is separate: 33 formal-only items, 19 bridged (17 proven, 2 partial), 9 refined, 13 post-runtime proof-debt items, 3 pure-Lean bridgeable follow-ups; C4Refinement 68 audits / 10 modules; C4Spec 5045 audits, 4742 claims; `semanticUnresolved` 0. Runtime-only lag is separate: 17 mismatch rules / 102 vectors / 0 new-finding, crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported, blocking 79 PASS (`magic.resist_outcome` advisory with crosswalk explanation; re-promote after Goal v13 passes 14/14 plus lead approval), existing tests 40/40; 102 oracle-vector files / 7385 vectors; 547 citations; 417 divergences across 224 rules and 29 decisions; 377 coverage rows (12 non-rule coverage-boundary rows) / catalog 298/298; depth 316/316 (A 83 / B 116 / C 89 / D 28 / E 0). Conformance status 117 pass / 17 fail / 76 unsupported / 106 not-executed; adapter 4,296 handled (58.17%) / 3,416 supported (46.26%) = 3,314 pass / 102 fail / 880 unsupported; union 3,911 / 7,385 = 52.96%.
**C4 reference model-sync freeze (Goal v11; 2026-12-18; historical snapshot — superseded by the Goal v14 current truth above).** Goal v11 resolves the three Goal v10 model-sync items (`modelSyncDebt` 0; `readyForRuntime` true) and syncs C4Spec/Combat, C4Spec/Manor, proofs and oracle vectors to the frozen target; Goal v14 clean-core runtime implements the synced target, while the frozen conformance adapter/runtime remains JS/native runtime lag (17 rules / 102 vectors, 0 new-finding). MSD-01 manor C4 accounting (seed sales credit the treasury; 06:00 projected-cost reserve/debit; 20:00 90% mature-crop transfer + unspent refund; 5% cross-territory commission floor; 20:00-06:00 config window; 20:06 turnover boundary 72,360,000 ms; explicit ceilings: 20:00 vs 20:06 ordering, config-window boundary, fee/reward rounding; JS per-sale/no-fee/100% is a labelled L2Solo-policy fallback only and `manorClaim` a legacy fallback), MSD-02 shield block-first conditional perfect (default 4%; perfect damage 1 and never crits; rolls `[blockRoll, perfectRoll]`; factor/rate ceiling; JS 5% unconditional / Mobius 9% divergences; renamed `rollShield_block_required_for_perfect`, `shieldConditionalPerfectRate`, `shieldChancesWith`), MSD-03 magic crit x4 before resist in all branches (full-fail base 1, half x0.5, full base; crit+resisted = 4, crit+half = 2*base, crit+full = 4*base; outcome tree unchanged; frozen adapter/runtime JS behavior is runtime handoff #293; `magicResistedDamage := 1`, renamed `magicResistedDamage_one`, added `magicOutcomeBaseRaw`, `magicOutcomeDamage`, four `magicOutcomeDamage_crit_*` theorems). Counts: 5,008 C4Spec audits (Combat +4, Manor +27), 62 refinement, 4,699 claims, 102/7,343 vectors (+42), 531 citations, 411/221/29 divergences, 377 coverage rows (12 non-rule coverage-boundary rows) / catalog 298/298, depth 316/316; authority labels 250/36/10/11/9; policy boundary 22 items / 5 scope rulings (6 component rows); sign-off 3/3. Per-rule vectors: hit.shield_block 46, magic.resist_outcome 14, damage.physical_skill_resolution 9, damage.magic_formula 16, damage.rounding_and_minimum 13, manor.order_and_trade 38, manor.sow_chance 11. Conformance: pass 117 / fail 17 / unsupported 76 / not-executed 106; adapter 4,296 handled / 3,416 supported = 3,314 pass / 102 fail / 880 unsupported; existing-oracle 549 (7.48%; 626 file-level); union 3,911..3,911 / 7,343 (53.26%); mismatch 17 rules / 102 vectors / 0 new-finding; crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported / 0 unapplied; blocking 79 PASS (`magic.resist_outcome` demoted with justification; re-promote after Goal v13 passes 14/14 + lead approval); existing tests 40/40; formal proof debt 33 items (17 bridged = 15 proven + 2 partial; death/party Aeneas deferral to Goal v13); matrix checker selftest 30 cases; reference-status selftest 52 cases. No Rust runtime/data/live change.

**Key limits (historical Goal v12 summary; Goal v14 current truth is in the Goal v14 current-truth section above).** Proofs cover the stated integer/rational/abstract domains only. Bit-exact f64 rounding (`Math.pow`, division, floor/ceil boundaries), RNG streams, CSV/data rows, SQLite transactions, packet ordering and runtime handlers remain vector- or runtime-tested; f64/RNG rules target depth C and data rules target D with those boundaries recorded per rule. No runtime crate, data file or live save changed in the M5 depth pass; runtime gaps remain tracked under their handoff issues in the registry and gap report. The clean-room spec and refinement crates have no Aeneas/Mathlib dependency; the eight kernel pairs are Aeneas-extracted and audited separately. M5 includes the baseline statement-strength audit (`tmp/c4-depth-audit-baseline.md`) and an independent final audit on integrated develop (`tmp/c4-depth-audit-final.md`, task-12). Recorded residual/divergence examples: D4/D5 runtime f64 vs C4Spec rational `respawn_hp` (36 mismatches in `maxHp` 1..2000; oracle vectors restricted to agreeing values, `restart.revive_state#4`), the weight penalties canonical-vs-frozen parameter split (`weight.penalty_grade_and_effects#2`), D3b modifier-family/abnormalMask/relogin gaps, and the D7 legacy `validate-deliver-no-takes` vector outlier (`quest.definition_integrity#1`); all are registered in `reference-divergences.json` and section 18 of the gap report. Recorded limitations and runtime handoffs are itemized in `verification/c4/reference-arbitration.md` and `verification/c4/gap-report.md` §18: WIT/restore detail, actor-Expertise-on-pets, parser token name, weight client/emulator gates, Enchant/Siege partial refinement as post-runtime proof debt, death/party Aeneas deferral to Goal v13, and runtime follow-ups under the linked handoff issues.

## 🎮 Download L2Solo launcher

👉 **[Download the latest release](https://github.com/pmbstyle/L2Solo/releases/latest)**

In **Assets**, choose the `L2Solo-Launcher` installer ending in the filename suffix for your platform.

<!-- STABLE_DOWNLOADS -->
| Platform | Installer |
| --- | --- |
| **Windows x64** | `windows-x64-Setup.exe` |
| **macOS** | `mac-arm64.dmg` for Apple Silicon or `mac-x64.dmg` for Intel |
| **Linux x64** | `linux-x86_64.AppImage` or `linux-amd64.deb` |
<!-- STABLE_DOWNLOADS_END -->

On Windows, if you see the standard warning that the app publisher is unknown, click 'More info' and 'Run anyway'.

On Mac, after installing, run `xattr -dr com.apple.quarantine "/Applications/L2Solo Launcher.app"`


### Run from source

The stable release uses Node.js 22.23.0.

```bash
git clone https://github.com/pmbstyle/L2Solo.git
cd L2Solo
npm ci
npm start
```

`npm start` bootstraps geodata and launches the native Rust `l2-server` binary (`bin/l2-server.<platform>-<arch>`, or `target/release/l2-server` in a source checkout). For the desktop launcher, see the [launcher setup](launcher/README.md#development).

Before opening the game server, L2Solo verifies `data/Geodata`, downloads and unpacks it if needed.

```bash
npm run geodata
```
Manual download links:

https://l2solo.com/files/geodata-c4-client-20261027.zip

or

https://drive.google.com/file/d/1nIsV6wthb_hO6o1lPGGK8GVZf7GFlC0h/view?usp=sharing


**Checking bot tables**

The committed bot tables under `data/Bots/` are shipped with the server. `npm run check` validates them (`node scripts/check-tables.js --strict`) and syntax-checks the remaining launcher/helper JavaScript. Table generation tools moved with the removed JavaScript server.

**Contributing and issue tokens**

PR bodies and commit messages must classify fork issue references with `Closes TON14/L2Solo#N` (completed) or `Tracked in TON14/L2Solo#N` (follow-ups/tracked); bare `#N` is rejected and `land` closes only explicit closing tokens. See [docs/contributing/issue-token-convention.md](docs/contributing/issue-token-convention.md).

**Configuration**

Committed defaults live in `config/default.ini`.

Private local overrides go to `config/local.ini`. This is where API keys and a machine-specific SQLite path belong.

The tracked `config/profiles/c4-player.ini` profile runs a no-bots player-core world on isolated ports and a separate database path; see [docs/testing/no-bots-player-core.md](docs/testing/no-bots-player-core.md) and `scripts/live-no-bots-smoke.js`.


## In-Game Commands

Enter dot commands in local chat. Replace `<name>` with a character's name; square brackets such as `[name]` mark an optional argument.

[Party and companions](#party-and-companions) · [Clan multi-party](#clan-multi-party) · [Save and restore parties](#save-and-restore-parties) · [Trade and services](#trade-and-services) · [Bot diagnostics](#bot-diagnostics) · [Menus and arena](#menus-and-arena)

### Party and companions

Your main party holds you and up to eight bots. Bots outside your clan can join under the normal invitation rules.

| Command | What it does |
| --- | --- |
| `.bot` / `.b` | Open companion controls, including loot pickup settings. |
| `.botparty` / `.bp` | Find bots to invite; distant companions catch up after joining. |
| `.invite <name>` / `/invite <name>` | Invite a bot into your main party. The native `/invite` action also works with a targeted bot. |
| `.joinparty [name]` | Ask to take over the named autonomous bot party, or the nearest eligible party if no name is given. Bots resume their autonomous party when you leave. |
| `.botfriends` / `.bf` | Open the friend list and const party management. |
| `.kick <name>` / `/dismiss <name>` | Dismiss one companion from the main party. |
| `.leave` / `/leave` | Dismiss your main companion party and all additional parties. |

Nearby bots also react to plain chat lines such as `hi`, `follow`, `wait`, `hunt`, `heal`, and `buff`.

### Clan multi-party

Clan leaders with an existing main party can assemble additional parties from their own clan's bots. Each additional party holds up to nine bots, including its leader. There is no separate limit on the number of additional parties.

| Command | What it does |
| --- | --- |
| `.createparty <leader>` | Create the next additional party with the named clan bot as its leader. |
| `.invite-p1 <name>` | Invite a clan bot into p1. |
| `.kick-p1 <name>` | Dismiss one member of p1. |
| `.leader-p1 <name>` | Promote an existing member to leader of p1. |
| `.dismiss-p1` | Dismiss all members of p1. |
| `.parties` | List additional parties, their leaders, members and movement orders. |
| `.p1 hold` | Hold current positions and defend nearby. |
| `.p1 follow` | Resume following the player. |
| `.p1 regroup` | Gather in formation, then resume the previous movement order. |
| `.main hold` / `.main follow` / `.main regroup` | Give a movement order to the main party. |
| `.all hold` / `.all follow` / `.all regroup` | Give a movement order to the main party and every additional party. |

Replace `p1` with `p2`, `p3`, and so on to address another party. Dismissing p1 does not renumber the others. Remove a bot from the main party before inviting it into an additional party.

Parties share combat targets and threats, while buffs, healing and resurrection stay inside each party. The main party's loot pickup toggle and client loot distribution apply to all additional parties. Leaving the main party or disconnecting dismisses the additional parties too.

### Save and restore parties

For clan leaders: keep one saved composition per character, including the main party, every additional party and their designated leaders. The save survives logout and server restarts.

| Command | What it does |
| --- | --- |
| `.partysave` | Save the current composition, replacing the previous save. |
| `.partyrestore` | Assemble the saved main party first, then all saved additional parties. Works when you are alone too. |

Already assembled members are skipped. Unavailable characters are reported in chat; repeat `.partyrestore` to retry them. If current parties conflict with the saved assignments, adjust those parties first.

### Trade and services

| Command | What it does |
| --- | --- |
| `.trade` / `/trade` | Open the trade window with the targeted bot; also works as a fallback to the native client trade action. |
| `.sell` | Sell all unequipped non-Adena items for 50% item value. |
| `.afksell` | Open the native private-sale window and leave a persistent AFK shop at the current peace-zone location. |
| `.afkbuy` | Open the native private-purchase window and reserve its Adena budget in a persistent AFK shop. |
| `.afkstop` | Close the active AFK shop remotely and return remaining reserved items or Adena. |
| `.buff` | Ask the targeted bot for a paid buff service. |

### Bot diagnostics

| Command | What it does |
| --- | --- |
| `.botstatus [name]` / `.bs [name]` | Show the bot overview panel, or detailed status for the named bot. |
| `.botpath [name]` / `.bpath [name]` | Inspect bot movement, town-route waypoints and geodata path diagnostics. |

### Menus and arena

| Command | What it does |
| --- | --- |
| `.menu` | Open the main in-game menu. |
| `.admin` | Open the admin menu. |
| `.siege [castle]` | Open **Siege tactics** for the named castle or your clan's current siege target. |
| `.go` | Start arena PvP. |

## Credits

This project is a heavily modified solo-MMO fork of the original [NodeL2 Server Emulator](https://github.com/NodeL2/NodeL2).

L2Solo is licensed under the Apache 2.0 license.

Crafting with ❤️ by players for players 🤘

<img width="600"  alt="L2solo hit the star" src="https://github.com/user-attachments/assets/5e22564f-fe8e-4956-af21-1158f1849a31" />
