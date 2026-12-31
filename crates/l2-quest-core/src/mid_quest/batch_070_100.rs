//! Pure-safe Rust engine for the 31 Chronicle 4 third-profession Saga quests (`Q70..=Q100`).
//!
//! All 31 quests share one table-driven state machine representing the canonical
//! six-tablet pilgrimage at level 76+ for each 2nd-profession class path:
//! 1. Accept at the class master (`cond = 1`, level >= 76, matching 2nd-profession class).
//! 2. Visit the assigned regional courier/chef (`cond = 2` -> `cond = 3`) to receive
//!    Resonance Amulet 1.
//! 3. Commune sequentially with the six Tablets of Vision (`8646..=8659`), confronting
//!    forbidden-knowledge guardians (`5214..=5216`) and collecting 700 Halisha's Marks from
//!    Shrine of Loyalty monsters (`1646..=1651`) — or defeating an Archon/Halisha boss
//!    (`10339`, `10342`, `10346`, `10349`) directly — to unlock the 4th amulet.
//! 4. Deliver the Divine Stone of Wisdom (`7081`) step and finish the 5th and 6th tablets.
//! 5. Return to the starting master for `5,000,000` Adena, `1` Secret Book of Giants (`6622`),
//!    and `2,299,404` EXP; the host server promotes the main class atomically on completion.
//!
//! Reference: public Chronicle 4 quest catalogs (https://l2hub.info/c4/quests).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec,
    ADENA_ITEM_ID, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[
    70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92,
    93, 94, 95, 96, 97, 98, 99, 100,
];

pub const SAGA_MIN_LEVEL: i32 = 76;
const REWARD_BOOK_OF_GIANTS: i32 = 6622;
const REWARD_ADENA: i64 = 5_000_000;
const REWARD_EXP: i64 = 2_299_404;
const DIVINE_STONE_OF_WISDOM: i32 = 7081;
const HALISHA_MARK_CAP: i64 = 700;

const TABLET_1: &[i32] = &[8646];
const TABLET_2: &[i32] = &[8647, 8648, 8649];
const TABLET_3: &[i32] = &[8650, 8651, 8652, 8653];
const TABLET_4: &[i32] = &[8654];
const TABLET_5: &[i32] = &[8655];
const TABLET_6: &[i32] = &[8656, 8657, 8658, 8659];

const SAGA_SHRINE_MOBS: &[i32] = &[1646, 1647, 1648, 1649, 1650, 1651];
// 30 active Archon of Halisha quest bosses (`5225` is an unused unspawned slot in C4;
// `5226` serves both `Q76` and `Q77`) plus the 4 Four Sepulchers Halisha bosses.
const SAGA_HALISHA_BOSSES: &[i32] = &[
    5219, 5220, 5221, 5222, 5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234,
    5235, 5236, 5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    10339, 10342, 10346, 10349,
];
const SAGA_GUARDIANS: &[i32] = &[5214, 5215, 5216];
const SAGA_SEPULCHER_BOSSES: &[i32] = &[13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054];

const Q70_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5278, 5286, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q71_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5279, 5287, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q72_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5280, 5288, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q73_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5281, 5289, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q74_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5282, 5290, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q75_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5283, 5292, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q76_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5284, 5293, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q77_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5262, 5294, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q78_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5285, 5295, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q79_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5299, 5302, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q80_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5300, 5303, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q81_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5301, 5304, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q82_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5296, 5305, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q83_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5297, 5306, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q84_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5298, 5307, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q85_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5267, 5274, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q86_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5269, 5275, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q87_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5266, 5276, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q88_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5250, 5254, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q89_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5251, 5255, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q90_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5252, 5256, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q91_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5310, 5313, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q92_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5311, 5314, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q93_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5312, 5315, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q94_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5257, 5265, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q95_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5258, 5263, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q96_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5264, 5272, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q97_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5271, 5273, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q98_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5270, 5277, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q99_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5260, 5309, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];
const Q100_KILL_NPCS: &[i32] = &[
    1646, 1647, 1648, 1649, 1650, 1651, 5214, 5215, 5216, 5219, 5220, 5221, 5222,
    5223, 5224, 5226, 5227, 5228, 5229, 5230, 5231, 5232, 5233, 5234, 5235, 5236,
    5237, 5238, 5239, 5240, 5241, 5242, 5243, 5244, 5245, 5246, 5247, 5248, 5249,
    5259, 5308, 10339, 10342, 10346, 10349, 13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054,
];

const Q70_START_NPCS: &[i32] = &[7849];
const Q71_START_NPCS: &[i32] = &[7852];
const Q72_START_NPCS: &[i32] = &[7853];
const Q73_START_NPCS: &[i32] = &[7849];
const Q74_START_NPCS: &[i32] = &[7850];
const Q75_START_NPCS: &[i32] = &[8327];
const Q76_START_NPCS: &[i32] = &[8339];
const Q77_START_NPCS: &[i32] = &[8336];
const Q78_START_NPCS: &[i32] = &[8336];
const Q79_START_NPCS: &[i32] = &[8603];
const Q80_START_NPCS: &[i32] = &[8603];
const Q81_START_NPCS: &[i32] = &[8603];
const Q82_START_NPCS: &[i32] = &[7702];
const Q83_START_NPCS: &[i32] = &[7702];
const Q84_START_NPCS: &[i32] = &[7702];
const Q85_START_NPCS: &[i32] = &[7191];
const Q86_START_NPCS: &[i32] = &[7191];
const Q87_START_NPCS: &[i32] = &[7191];
const Q88_START_NPCS: &[i32] = &[7176];
const Q89_START_NPCS: &[i32] = &[7174];
const Q90_START_NPCS: &[i32] = &[7175];
const Q91_START_NPCS: &[i32] = &[8605];
const Q92_START_NPCS: &[i32] = &[7174];
const Q93_START_NPCS: &[i32] = &[7175];
const Q94_START_NPCS: &[i32] = &[7832];
const Q95_START_NPCS: &[i32] = &[8582];
const Q96_START_NPCS: &[i32] = &[8582];
const Q97_START_NPCS: &[i32] = &[8580];
const Q98_START_NPCS: &[i32] = &[8581];
const Q99_START_NPCS: &[i32] = &[8594];
const Q100_START_NPCS: &[i32] = &[8592];

const Q70_NPCS: &[i32] = &[
    7849, 8277, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657,
    8658, 8659,
];
const Q71_NPCS: &[i32] = &[
    7852, 8280, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657,
    8658, 8659,
];
const Q72_NPCS: &[i32] = &[
    7853, 8537, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657,
    8658, 8659,
];
const Q73_NPCS: &[i32] = &[
    7849, 8281, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657,
    8658, 8659,
];
const Q74_NPCS: &[i32] = &[
    7850, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q75_NPCS: &[i32] = &[
    8327, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q76_NPCS: &[i32] = &[
    8339, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q77_NPCS: &[i32] = &[
    8336, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q78_NPCS: &[i32] = &[
    8336, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q79_NPCS: &[i32] = &[
    8603, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q80_NPCS: &[i32] = &[
    8603, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q81_NPCS: &[i32] = &[
    8603, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q82_NPCS: &[i32] = &[
    7702, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q83_NPCS: &[i32] = &[
    7702, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q84_NPCS: &[i32] = &[
    7702, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q85_NPCS: &[i32] = &[
    7191, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q86_NPCS: &[i32] = &[
    7191, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q87_NPCS: &[i32] = &[
    7191, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q88_NPCS: &[i32] = &[
    7176, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q89_NPCS: &[i32] = &[
    7174, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q90_NPCS: &[i32] = &[
    7175, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q91_NPCS: &[i32] = &[
    8605, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q92_NPCS: &[i32] = &[
    7174, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q93_NPCS: &[i32] = &[
    7175, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q94_NPCS: &[i32] = &[
    7832, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q95_NPCS: &[i32] = &[
    8582, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q96_NPCS: &[i32] = &[
    8582, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q97_NPCS: &[i32] = &[
    8580, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q98_NPCS: &[i32] = &[
    8581, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q99_NPCS: &[i32] = &[
    8594, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657, 8658,
    8659,
];
const Q100_NPCS: &[i32] = &[
    8592, 8273, 8624, 8646, 8647, 8648, 8649, 8650, 8651, 8652, 8653, 8654, 8655, 8656, 8657,
    8658, 8659,
];

#[derive(Clone, Copy)]
struct SagaSpec {
    id: i32,
    name: &'static str,
    parent_class_id: i32,
    target_class_id: i32,
    start_npcs: &'static [i32],
    helper_npc: i32,
    tablet_3_boss: i32,
}

const SAGAS: &[SagaSpec] = &[
    SagaSpec { id: 70, name: "Saga of the Phoenix Knight", parent_class_id: 5, target_class_id: 90, start_npcs: Q70_START_NPCS, helper_npc: 8277, tablet_3_boss: 5286 },
    SagaSpec { id: 71, name: "Saga of Eva's Templar", parent_class_id: 20, target_class_id: 99, start_npcs: Q71_START_NPCS, helper_npc: 8280, tablet_3_boss: 5287 },
    SagaSpec { id: 72, name: "Saga of the Sword Muse", parent_class_id: 21, target_class_id: 100, start_npcs: Q72_START_NPCS, helper_npc: 8537, tablet_3_boss: 5288 },
    SagaSpec { id: 73, name: "Saga of the Duelist", parent_class_id: 2, target_class_id: 88, start_npcs: Q73_START_NPCS, helper_npc: 8281, tablet_3_boss: 5289 },
    SagaSpec { id: 74, name: "Saga of the Dreadnought", parent_class_id: 3, target_class_id: 89, start_npcs: Q74_START_NPCS, helper_npc: 8624, tablet_3_boss: 5290 },
    SagaSpec { id: 75, name: "Saga of the Titan", parent_class_id: 46, target_class_id: 113, start_npcs: Q75_START_NPCS, helper_npc: 8624, tablet_3_boss: 5292 },
    SagaSpec { id: 76, name: "Saga of the Grand Khavatari", parent_class_id: 48, target_class_id: 114, start_npcs: Q76_START_NPCS, helper_npc: 8624, tablet_3_boss: 5293 },
    SagaSpec { id: 77, name: "Saga of the Dominator", parent_class_id: 51, target_class_id: 115, start_npcs: Q77_START_NPCS, helper_npc: 8624, tablet_3_boss: 5294 },
    SagaSpec { id: 78, name: "Saga of the Doomcryer", parent_class_id: 52, target_class_id: 116, start_npcs: Q78_START_NPCS, helper_npc: 8624, tablet_3_boss: 5295 },
    SagaSpec { id: 79, name: "Saga of the Adventurer", parent_class_id: 8, target_class_id: 93, start_npcs: Q79_START_NPCS, helper_npc: 8624, tablet_3_boss: 5299 },
    SagaSpec { id: 80, name: "Saga of the Wind Rider", parent_class_id: 23, target_class_id: 101, start_npcs: Q80_START_NPCS, helper_npc: 8624, tablet_3_boss: 5300 },
    SagaSpec { id: 81, name: "Saga of the Ghost Hunter", parent_class_id: 36, target_class_id: 108, start_npcs: Q81_START_NPCS, helper_npc: 8624, tablet_3_boss: 5301 },
    SagaSpec { id: 82, name: "Saga of the Sagittarius", parent_class_id: 9, target_class_id: 92, start_npcs: Q82_START_NPCS, helper_npc: 8624, tablet_3_boss: 5296 },
    SagaSpec { id: 83, name: "Saga of the Moonlight Sentinel", parent_class_id: 24, target_class_id: 102, start_npcs: Q83_START_NPCS, helper_npc: 8624, tablet_3_boss: 5297 },
    SagaSpec { id: 84, name: "Saga of the Ghost Sentinel", parent_class_id: 37, target_class_id: 109, start_npcs: Q84_START_NPCS, helper_npc: 8624, tablet_3_boss: 5298 },
    SagaSpec { id: 85, name: "Saga of the Cardinal", parent_class_id: 16, target_class_id: 97, start_npcs: Q85_START_NPCS, helper_npc: 8624, tablet_3_boss: 5267 },
    SagaSpec { id: 86, name: "Saga of the Hierophant", parent_class_id: 17, target_class_id: 98, start_npcs: Q86_START_NPCS, helper_npc: 8624, tablet_3_boss: 5269 },
    SagaSpec { id: 87, name: "Saga of Eva's Saint", parent_class_id: 30, target_class_id: 105, start_npcs: Q87_START_NPCS, helper_npc: 8624, tablet_3_boss: 5266 },
    SagaSpec { id: 88, name: "Saga of the Archmage", parent_class_id: 12, target_class_id: 94, start_npcs: Q88_START_NPCS, helper_npc: 8624, tablet_3_boss: 5250 },
    SagaSpec { id: 89, name: "Saga of the Mystic Muse", parent_class_id: 27, target_class_id: 103, start_npcs: Q89_START_NPCS, helper_npc: 8624, tablet_3_boss: 5251 },
    SagaSpec { id: 90, name: "Saga of the Storm Screamer", parent_class_id: 40, target_class_id: 110, start_npcs: Q90_START_NPCS, helper_npc: 8624, tablet_3_boss: 5252 },
    SagaSpec { id: 91, name: "Saga of the Arcana Lord", parent_class_id: 14, target_class_id: 96, start_npcs: Q91_START_NPCS, helper_npc: 8624, tablet_3_boss: 5313 },
    SagaSpec { id: 92, name: "Saga of the Elemental Master", parent_class_id: 28, target_class_id: 104, start_npcs: Q92_START_NPCS, helper_npc: 8624, tablet_3_boss: 5314 },
    SagaSpec { id: 93, name: "Saga of the Spectral Master", parent_class_id: 41, target_class_id: 111, start_npcs: Q93_START_NPCS, helper_npc: 8624, tablet_3_boss: 5315 },
    SagaSpec { id: 94, name: "Saga of the Soultaker", parent_class_id: 13, target_class_id: 95, start_npcs: Q94_START_NPCS, helper_npc: 8624, tablet_3_boss: 5257 },
    SagaSpec { id: 95, name: "Saga of the Hell Knight", parent_class_id: 6, target_class_id: 91, start_npcs: Q95_START_NPCS, helper_npc: 8624, tablet_3_boss: 5258 },
    SagaSpec { id: 96, name: "Saga of the Spectral Dancer", parent_class_id: 34, target_class_id: 107, start_npcs: Q96_START_NPCS, helper_npc: 8624, tablet_3_boss: 5272 },
    SagaSpec { id: 97, name: "Saga of the Shillien Templar", parent_class_id: 33, target_class_id: 106, start_npcs: Q97_START_NPCS, helper_npc: 8624, tablet_3_boss: 5271 },
    SagaSpec { id: 98, name: "Saga of the Shillien Saint", parent_class_id: 43, target_class_id: 112, start_npcs: Q98_START_NPCS, helper_npc: 8624, tablet_3_boss: 5270 },
    SagaSpec { id: 99, name: "Saga of the Fortune Seeker", parent_class_id: 55, target_class_id: 117, start_npcs: Q99_START_NPCS, helper_npc: 8624, tablet_3_boss: 5260 },
    SagaSpec { id: 100, name: "Saga of the Maestro", parent_class_id: 57, target_class_id: 118, start_npcs: Q100_START_NPCS, helper_npc: 8273, tablet_3_boss: 5259 },
];

fn spec_for(id: i32) -> Option<&'static SagaSpec> {
    SAGAS.iter().find(|s| s.id == id)
}

/// Returns `(parent_2nd_class_id, target_3rd_class_id)` for a Saga quest (`70..=100`).
pub fn saga_target_class(quest_id: i32) -> Option<(i32, i32)> {
    spec_for(quest_id).map(|s| (s.parent_class_id, s.target_class_id))
}

#[inline]
fn amulet(quest_id: i32, stage_1_to_6: i32) -> i32 {
    let idx = quest_id - 70;
    7268 + (stage_1_to_6 - 1) * 31 + idx
}

#[inline]
fn halisha_mark(quest_id: i32) -> i32 {
    7485 + (quest_id - 70)
}

fn saga_items_buf(quest_id: i32) -> Vec<i32> {
    vec![
        amulet(quest_id, 1),
        amulet(quest_id, 2),
        amulet(quest_id, 3),
        amulet(quest_id, 4),
        amulet(quest_id, 5),
        amulet(quest_id, 6),
        halisha_mark(quest_id),
    ]
}

fn step_spec(
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    exp: i64,
    sp: i64,
    status: QuestStatus,
    variables: BTreeMap<String, String>,
) -> MidStepSpec {
    MidStepSpec {
        takes,
        gives,
        exp,
        sp,
        status,
        variables,
        preserve_live_vars: false,
        pk: None,
        promote_class_to: None,
        grant_noblesse: false,
    }
}

fn with_cond(ctx: &MidQuestContext, cond: i32) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert("cond".to_owned(), cond.to_string());
    vars
}

fn with_cond_flag(ctx: &MidQuestContext, cond: i32, key: &str, val: &str) -> BTreeMap<String, String> {
    let mut vars = with_cond(ctx, cond);
    vars.insert(key.to_owned(), val.to_owned());
    vars
}

fn is_start_npc(spec: &SagaSpec, npc_id: i32) -> bool {
    spec.start_npcs.contains(&npc_id)
}

const fn saga_meta(
    id: i32,
    name: &'static str,
    npcs: &'static [i32],
    start_npcs: &'static [i32],
    kill_npcs: &'static [i32],
) -> MidQuestMeta {
    MidQuestMeta {
        id,
        name,
        npcs,
        start_npcs,
        kill_npcs,
        quest_items: &[],
        quest_spawns: &[],
        has_on_kill: true,
        has_on_abort: true,
        needs_adena_rate: false,
        needs_nearby_talk_npc: false,
        needs_active_npc_talk: true,
        needs_owned_spawns: false,
        needs_pk_and_sin_eater: false,
        needs_active_quest_count: false,
    }
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    match id {
        70 => Some(saga_meta(70, "Saga of the Phoenix Knight", Q70_NPCS, Q70_START_NPCS, Q70_KILL_NPCS)),
        71 => Some(saga_meta(71, "Saga of Eva's Templar", Q71_NPCS, Q71_START_NPCS, Q71_KILL_NPCS)),
        72 => Some(saga_meta(72, "Saga of the Sword Muse", Q72_NPCS, Q72_START_NPCS, Q72_KILL_NPCS)),
        73 => Some(saga_meta(73, "Saga of the Duelist", Q73_NPCS, Q73_START_NPCS, Q73_KILL_NPCS)),
        74 => Some(saga_meta(74, "Saga of the Dreadnought", Q74_NPCS, Q74_START_NPCS, Q74_KILL_NPCS)),
        75 => Some(saga_meta(75, "Saga of the Titan", Q75_NPCS, Q75_START_NPCS, Q75_KILL_NPCS)),
        76 => Some(saga_meta(76, "Saga of the Grand Khavatari", Q76_NPCS, Q76_START_NPCS, Q76_KILL_NPCS)),
        77 => Some(saga_meta(77, "Saga of the Dominator", Q77_NPCS, Q77_START_NPCS, Q77_KILL_NPCS)),
        78 => Some(saga_meta(78, "Saga of the Doomcryer", Q78_NPCS, Q78_START_NPCS, Q78_KILL_NPCS)),
        79 => Some(saga_meta(79, "Saga of the Adventurer", Q79_NPCS, Q79_START_NPCS, Q79_KILL_NPCS)),
        80 => Some(saga_meta(80, "Saga of the Wind Rider", Q80_NPCS, Q80_START_NPCS, Q80_KILL_NPCS)),
        81 => Some(saga_meta(81, "Saga of the Ghost Hunter", Q81_NPCS, Q81_START_NPCS, Q81_KILL_NPCS)),
        82 => Some(saga_meta(82, "Saga of the Sagittarius", Q82_NPCS, Q82_START_NPCS, Q82_KILL_NPCS)),
        83 => Some(saga_meta(83, "Saga of the Moonlight Sentinel", Q83_NPCS, Q83_START_NPCS, Q83_KILL_NPCS)),
        84 => Some(saga_meta(84, "Saga of the Ghost Sentinel", Q84_NPCS, Q84_START_NPCS, Q84_KILL_NPCS)),
        85 => Some(saga_meta(85, "Saga of the Cardinal", Q85_NPCS, Q85_START_NPCS, Q85_KILL_NPCS)),
        86 => Some(saga_meta(86, "Saga of the Hierophant", Q86_NPCS, Q86_START_NPCS, Q86_KILL_NPCS)),
        87 => Some(saga_meta(87, "Saga of Eva's Saint", Q87_NPCS, Q87_START_NPCS, Q87_KILL_NPCS)),
        88 => Some(saga_meta(88, "Saga of the Archmage", Q88_NPCS, Q88_START_NPCS, Q88_KILL_NPCS)),
        89 => Some(saga_meta(89, "Saga of the Mystic Muse", Q89_NPCS, Q89_START_NPCS, Q89_KILL_NPCS)),
        90 => Some(saga_meta(90, "Saga of the Storm Screamer", Q90_NPCS, Q90_START_NPCS, Q90_KILL_NPCS)),
        91 => Some(saga_meta(91, "Saga of the Arcana Lord", Q91_NPCS, Q91_START_NPCS, Q91_KILL_NPCS)),
        92 => Some(saga_meta(92, "Saga of the Elemental Master", Q92_NPCS, Q92_START_NPCS, Q92_KILL_NPCS)),
        93 => Some(saga_meta(93, "Saga of the Spectral Master", Q93_NPCS, Q93_START_NPCS, Q93_KILL_NPCS)),
        94 => Some(saga_meta(94, "Saga of the Soultaker", Q94_NPCS, Q94_START_NPCS, Q94_KILL_NPCS)),
        95 => Some(saga_meta(95, "Saga of the Hell Knight", Q95_NPCS, Q95_START_NPCS, Q95_KILL_NPCS)),
        96 => Some(saga_meta(96, "Saga of the Spectral Dancer", Q96_NPCS, Q96_START_NPCS, Q96_KILL_NPCS)),
        97 => Some(saga_meta(97, "Saga of the Shillien Templar", Q97_NPCS, Q97_START_NPCS, Q97_KILL_NPCS)),
        98 => Some(saga_meta(98, "Saga of the Shillien Saint", Q98_NPCS, Q98_START_NPCS, Q98_KILL_NPCS)),
        99 => Some(saga_meta(99, "Saga of the Fortune Seeker", Q99_NPCS, Q99_START_NPCS, Q99_KILL_NPCS)),
        100 => Some(saga_meta(100, "Saga of the Maestro", Q100_NPCS, Q100_START_NPCS, Q100_KILL_NPCS)),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    let Some(spec) = spec_for(id) else {
        return MidEventNpcs::None;
    };
    match event {
        "start" | "finish" => MidEventNpcs::Many(spec.start_npcs),
        "helper_exchange" | "wisdom_step" => MidEventNpcs::One(spec.helper_npc),
        "tablet_1" => MidEventNpcs::Many(TABLET_1),
        "tablet_2" => MidEventNpcs::Many(TABLET_2),
        "tablet_3" => MidEventNpcs::Many(TABLET_3),
        "tablet_4" => MidEventNpcs::Many(TABLET_4),
        "tablet_5" => MidEventNpcs::Many(TABLET_5),
        "tablet_6" => MidEventNpcs::Many(TABLET_6),
        "shrine_brief" => MidEventNpcs::Many(spec.start_npcs),
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    let Some(spec) = spec_for(id) else {
        return false;
    };
    if ctx.is_completed() || ctx.is_subclass {
        return false;
    }
    ctx.is_started() || (ctx.level >= SAGA_MIN_LEVEL && ctx.class_id == spec.parent_class_id)
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    let Some(spec) = spec_for(id) else {
        return MidQuestOutcome::none();
    };
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            spec.name,
            "You have already completed this pilgrimage and claimed the legend.",
            "",
        ));
    }
    if ctx.is_subclass {
        return MidQuestOutcome::html_only(page(
            spec.name,
            "Switch back to your main class to undertake or complete this third-profession trial.",
            "",
        ));
    }
    if !ctx.is_started() {
        if !is_start_npc(spec, npc_id) {
            return MidQuestOutcome::none();
        }
        if ctx.class_id != spec.parent_class_id {
            return MidQuestOutcome::html_only(page(
                spec.name,
                "This trial is reserved for masters of the matching second-class profession.",
                "",
            ));
        }
        if ctx.level < SAGA_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                spec.name,
                "Return once you have reached level 76 to begin this third-profession trial.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            spec.name,
            "Six Tablets of Vision guard the secret of the ancient heroes. Will you undertake the pilgrimage?",
            &link(spec.id, "start", "Begin the pilgrimage"),
        ));
    }

    let cond = ctx.cond();
    if cond == 1 && npc_id == spec.helper_npc {
        return MidQuestOutcome::html_only(page(
            spec.name,
            "Take this cold-forged Resonance Amulet and seek the first Tablet of Vision.",
            &link(spec.id, "helper_exchange", "Receive Resonance Amulet 1"),
        ));
    }
    if cond == 2 && TABLET_1.contains(&npc_id) && ctx.has(amulet(spec.id, 1)) {
        return MidQuestOutcome::html_only(page(
            spec.name,
            "The first tablet hums with ancient energy.",
            &link(spec.id, "tablet_1", "Commune with the first tablet"),
        ));
    }
    if cond == 3 && TABLET_2.contains(&npc_id) && ctx.has(amulet(spec.id, 2)) {
        let guardian_ok = ctx.get_int("guardian_2") > 0;
        let text = if guardian_ok {
            "The guardian has fallen. Commune with the second tablet."
        } else {
            "Defeat a Guardian of Forbidden Knowledge before finishing communion with the second tablet."
        };
        let action = if guardian_ok {
            link(spec.id, "tablet_2", "Commune with the second tablet")
        } else {
            String::new()
        };
        return MidQuestOutcome::html_only(page(spec.name, text, &action));
    }
    if cond == 4 && TABLET_3.contains(&npc_id) && ctx.has(amulet(spec.id, 3)) {
        return MidQuestOutcome::html_only(page(
            spec.name,
            "The third tablet reveals a path toward the Shrine of Loyalty.",
            &link(spec.id, "tablet_3", "Commune with the third tablet"),
        ));
    }
    if cond == 5 && is_start_npc(spec, npc_id) {
        return MidQuestOutcome::html_only(page(
            spec.name,
            "Travel to the Shrine of Loyalty. Gather 700 Halisha's Marks or slay an Archon of Halisha to claim the fourth amulet.",
            &link(spec.id, "shrine_brief", "Accept the Shrine assignment"),
        ));
    }
    if cond == 7 && TABLET_4.contains(&npc_id) && ctx.has(amulet(spec.id, 4)) {
        return MidQuestOutcome::html_only(page(
            spec.name,
            "The fourth tablet resonates with Halisha's mark.",
            &link(spec.id, "tablet_4", "Commune with the fourth tablet"),
        ));
    }
    if cond == 8 && npc_id == spec.helper_npc {
        if !ctx.has(DIVINE_STONE_OF_WISDOM) {
            return MidQuestOutcome::html_only(page(
                spec.name,
                "Bring a Divine Stone of Wisdom before I can entrust you with Resonance Amulet 5.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            spec.name,
            "Hand over the Divine Stone of Wisdom to receive the fifth Resonance Amulet.",
            &link(spec.id, "wisdom_step", "Receive Resonance Amulet 5"),
        ));
    }
    if cond == 9 && TABLET_5.contains(&npc_id) && ctx.has(amulet(spec.id, 5)) {
        return MidQuestOutcome::html_only(page(
            spec.name,
            "The fifth tablet vibrates in unison with the final monument.",
            &link(spec.id, "tablet_5", "Commune with the fifth tablet"),
        ));
    }
    if cond == 10 && TABLET_6.contains(&npc_id) && ctx.has(amulet(spec.id, 6)) {
        return MidQuestOutcome::html_only(page(
            spec.name,
            "The final Tablet of Vision opens its wisdom to you.",
            &link(spec.id, "tablet_6", "Commune with the sixth tablet"),
        ));
    }
    if cond == 11 && is_start_npc(spec, npc_id) {
        return MidQuestOutcome::html_only(page(
            spec.name,
            "You have mastered all six Tablets of Vision. Step forward to claim your third profession.",
            &link(spec.id, "finish", "Claim the legend"),
        ));
    }

    let hint = match cond {
        1 => "Visit your assigned envoy to obtain Resonance Amulet 1.",
        2 => "Bring Resonance Amulet 1 to the first Tablet of Vision.",
        3 => "Defeat a Guardian of Forbidden Knowledge and commune with the second Tablet of Vision.",
        4 => "Commune with the third Tablet of Vision.",
        5 => "Return to your master for instructions on the Shrine of Loyalty.",
        6 => "Hunt Shrine of Loyalty monsters for 700 Halisha's Marks, or defeat an Archon of Halisha.",
        7 => "Commune with the fourth Tablet of Vision.",
        8 => "Return to your envoy to obtain Resonance Amulet 5.",
        9 => "Commune with the fifth Tablet of Vision.",
        10 => "Commune with the sixth Tablet of Vision.",
        11 => "Return to your starting master to complete your advancement.",
        _ => "Continue your pilgrimage.",
    };
    MidQuestOutcome::html_only(page(spec.name, hint, ""))
}

pub fn on_event(id: i32, ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let Some(spec) = spec_for(id) else {
        return MidQuestOutcome::none();
    };
    let cond = ctx.cond();
    if ctx.is_subclass {
        return MidQuestOutcome::html_only(page(
            spec.name,
            "Third-profession Saga trials may only be progressed on your main class.",
            "",
        ));
    }
    match event {
        "start" => {
            if ctx.is_started()
                || ctx.is_completed()
                || ctx.level < SAGA_MIN_LEVEL
                || ctx.class_id != spec.parent_class_id
                || !is_start_npc(spec, ctx.active_npc_talk_id)
            {
                return MidQuestOutcome::none();
            }
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_owned(), "1".to_owned());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                Vec::new(),
                0,
                0,
                QuestStatus::Started,
                vars,
            ))
            .sound(SOUND_ACCEPT);
            out.with_html(page(
                spec.name,
                "Your pilgrimage begins. Seek your envoy to obtain Resonance Amulet 1.",
                "",
            ))
        }
        "helper_exchange" => {
            if !ctx.is_started() || cond != 1 || ctx.active_npc_talk_id != spec.helper_npc {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(amulet(spec.id, 1), 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                spec.name,
                "Carry Resonance Amulet 1 to the first Tablet of Vision.",
                "",
            ))
        }
        "tablet_1" => {
            let a1 = amulet(spec.id, 1);
            if !ctx.is_started() || cond != 2 || !ctx.has(a1) || !TABLET_1.contains(&ctx.active_npc_talk_id) {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(a1, 1)],
                vec![(amulet(spec.id, 2), 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 3),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                spec.name,
                "The first tablet fractures your seal into Resonance Amulet 2. Defeat a Guardian of Forbidden Knowledge and seek the second tablet.",
                "",
            ))
        }
        "tablet_2" => {
            let a2 = amulet(spec.id, 2);
            if !ctx.is_started()
                || cond != 3
                || !ctx.has(a2)
                || ctx.get_int("guardian_2") <= 0
                || !TABLET_2.contains(&ctx.active_npc_talk_id)
            {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(a2, 1)],
                vec![(amulet(spec.id, 3), 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 4),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                spec.name,
                "Resonance Amulet 3 is revealed. Seek the third Tablet of Vision.",
                "",
            ))
        }
        "tablet_3" => {
            let a3 = amulet(spec.id, 3);
            if !ctx.is_started() || cond != 4 || !ctx.has(a3) || !TABLET_3.contains(&ctx.active_npc_talk_id) {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(a3, 1)],
                Vec::new(),
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 5),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                spec.name,
                "Return to your starting master for the Shrine of Loyalty assignment.",
                "",
            ))
        }
        "shrine_brief" => {
            if !ctx.is_started() || cond != 5 || !is_start_npc(spec, ctx.active_npc_talk_id) {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                Vec::new(),
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 6),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                spec.name,
                "Collect 700 Halisha's Marks in the Shrine of Loyalty or defeat an Archon of Halisha to earn Resonance Amulet 4.",
                "",
            ))
        }
        "tablet_4" => {
            let a4 = amulet(spec.id, 4);
            if !ctx.is_started() || cond != 7 || !ctx.has(a4) || !TABLET_4.contains(&ctx.active_npc_talk_id) {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(a4, 1)],
                Vec::new(),
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 8),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                spec.name,
                "Seek your envoy with a Divine Stone of Wisdom to obtain Resonance Amulet 5.",
                "",
            ))
        }
        "wisdom_step" => {
            if !ctx.is_started() || cond != 8 || ctx.active_npc_talk_id != spec.helper_npc {
                return MidQuestOutcome::none();
            }
            if !ctx.has(DIVINE_STONE_OF_WISDOM) {
                return MidQuestOutcome::html_only(page(
                    spec.name,
                    "You must bring a Divine Stone of Wisdom to obtain Resonance Amulet 5.",
                    "",
                ));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(DIVINE_STONE_OF_WISDOM, 1)],
                vec![(amulet(spec.id, 5), 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 9),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                spec.name,
                "Take Resonance Amulet 5 to the fifth Tablet of Vision.",
                "",
            ))
        }
        "tablet_5" => {
            let a5 = amulet(spec.id, 5);
            if !ctx.is_started() || cond != 9 || !ctx.has(a5) || !TABLET_5.contains(&ctx.active_npc_talk_id) {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(a5, 1)],
                vec![(amulet(spec.id, 6), 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 10),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                spec.name,
                "Resonance Amulet 6 shines brightly. Complete your pilgrimage at the sixth Tablet of Vision.",
                "",
            ))
        }
        "tablet_6" => {
            let a6 = amulet(spec.id, 6);
            if !ctx.is_started() || cond != 10 || !ctx.has(a6) || !TABLET_6.contains(&ctx.active_npc_talk_id) {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(a6, 1)],
                Vec::new(),
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 11),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                spec.name,
                "All six tablets are attuned. Return to your starting master to complete the third-profession advancement.",
                "",
            ))
        }
        "finish" => {
            if !ctx.is_started()
                || cond != 11
                || ctx.level < SAGA_MIN_LEVEL
                || ctx.class_id != spec.parent_class_id
                || !is_start_npc(spec, ctx.active_npc_talk_id)
            {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(MidStepSpec {
                takes: Vec::new(),
                gives: vec![(ADENA_ITEM_ID, REWARD_ADENA), (REWARD_BOOK_OF_GIANTS, 1)],
                exp: REWARD_EXP,
                sp: 0,
                status: QuestStatus::Completed,
                variables: BTreeMap::new(),
                preserve_live_vars: false,
                pk: None,
                promote_class_to: Some(spec.target_class_id),
                grant_noblesse: false,
            })
            .sound(SOUND_FINISH);
            out.with_html(page(
                spec.name,
                "Your legend is sealed. You have received your reward and advanced to your third profession.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_kill(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    let Some(spec) = spec_for(id) else {
        return MidQuestOutcome::none();
    };
    if !ctx.is_started() || ctx.is_subclass {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();
    if cond == 3 && npc_id == spec.tablet_3_boss {
        let a2 = amulet(spec.id, 2);
        let a3 = amulet(spec.id, 3);
        if ctx.has(a3) {
            return MidQuestOutcome::none();
        }
        if ctx.has(a2) {
            // Keep `a2` intact and `cond == 3` so Tablet 2 still consumes `a2` and reveals `a3`.
            if ctx.get_int("guardian_2") > 0 {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                Vec::new(),
                0,
                0,
                QuestStatus::Started,
                with_cond_flag(ctx, 3, "guardian_2", "1"),
            ))
            .sound(SOUND_MIDDLE);
            return out;
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            vec![(a3, 1)],
            0,
            0,
            QuestStatus::Started,
            with_cond_flag(ctx, 4, "guardian_2", "1"),
        ))
        .sound(SOUND_MIDDLE);
        return out;
    }
    if cond == 3 && SAGA_GUARDIANS.contains(&npc_id) && ctx.get_int("guardian_2") <= 0 {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            0,
            0,
            QuestStatus::Started,
            with_cond_flag(ctx, 3, "guardian_2", "1"),
        ))
        .sound(SOUND_MIDDLE);
        return out;
    }
    if cond == 8 && SAGA_SEPULCHER_BOSSES.contains(&npc_id) {
        let a5 = amulet(spec.id, 5);
        if ctx.has(a5) {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            vec![(a5, 1)],
            0,
            0,
            QuestStatus::Started,
            with_cond(ctx, 9),
        ))
        .sound(SOUND_MIDDLE);
        return out;
    }
    if cond == 6 {
        let mark_id = halisha_mark(spec.id);
        let a4 = amulet(spec.id, 4);
        if SAGA_HALISHA_BOSSES.contains(&npc_id) {
            let have = ctx.count(mark_id);
            let takes = if have > 0 { vec![(mark_id, have)] } else { Vec::new() };
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                takes,
                vec![(a4, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 7),
            ))
            .sound(SOUND_MIDDLE);
            return out;
        }
        if SAGA_SHRINE_MOBS.contains(&npc_id) {
            let have = ctx.count(mark_id);
            let mut out = MidQuestOutcome::none();
            if have.saturating_add(1) >= HALISHA_MARK_CAP {
                out.apply_step(step_spec(
                    vec![(mark_id, have)],
                    vec![(a4, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    with_cond(ctx, 7),
                ))
                .sound(SOUND_MIDDLE);
            } else {
                out.apply_step(step_spec(
                    Vec::new(),
                    vec![(mark_id, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_ITEMGET);
            }
            return out;
        }
    }
    MidQuestOutcome::none()
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    if spec_for(id).is_none() {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.abandon(&saga_items_buf(id));
    out
}
