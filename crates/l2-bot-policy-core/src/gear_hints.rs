//! Pure C4 role/class gear, special ability, and skill hint tables and lookups.

use crate::equip_compat;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GradeBand {
    pub rank: &'static str,
    pub min: u32,
    pub max: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoleSkillSpec {
    pub min_level: u32,
    pub name: &'static str,
    pub intent: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoleHint {
    pub armor: &'static str,
    pub weapon: &'static str,
    pub stat_priority: &'static [&'static str],
    pub sa_c: &'static [&'static str],
    pub sa_b: &'static [&'static str],
    pub sa_a: &'static [&'static str],
    pub sa_s: &'static [&'static str],
    pub skills: &'static [RoleSkillSpec],
    pub consumables: &'static [&'static str],
    pub party_need: &'static str,
}

#[derive(Debug, Clone, Copy)]
struct RoleTierSpec {
    min: u32,
    max: u32,
    label: &'static str,
    example_gear: &'static [&'static str],
    skill_priorities: &'static [&'static str],
    playstyle: &'static str,
    warnings: &'static [&'static str],
}

#[derive(Debug, Clone, Copy)]
struct FamilyHintSpec {
    family: &'static str,
    skill_priorities: &'static [&'static str],
    warnings: &'static [&'static str],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillHintEntry {
    pub name: &'static str,
    pub intent: &'static str,
    pub min_level: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CharacterHint {
    pub role: String,
    pub class_id: Option<f64>,
    pub level: f64,
    pub grade: &'static str,
    pub tier: &'static str,
    pub class_family: Option<&'static str>,
    pub armor: &'static str,
    pub weapon: &'static str,
    pub stat_priority: Vec<&'static str>,
    pub special_abilities: Vec<&'static str>,
    pub skills: Vec<SkillHintEntry>,
    pub example_gear: Vec<&'static str>,
    pub consumables: Vec<&'static str>,
    pub party_need: &'static str,
    pub playstyle: Option<&'static str>,
    pub warnings: Vec<&'static str>,
    pub source: &'static str,
}

const GRADE_BANDS: [GradeBand; 6] = [
    GradeBand {
        rank: "none",
        min: 1,
        max: 19,
    },
    GradeBand {
        rank: "d",
        min: 20,
        max: 39,
    },
    GradeBand {
        rank: "c",
        min: 40,
        max: 51,
    },
    GradeBand {
        rank: "b",
        min: 52,
        max: 60,
    },
    GradeBand {
        rank: "a",
        min: 61,
        max: 75,
    },
    GradeBand {
        rank: "s",
        min: 76,
        max: 99,
    },
];

pub const ARCHER_HINT: RoleHint = RoleHint {
    armor: "light",
    weapon: "bow",
    stat_priority: &["pAtk", "crit", "range", "shot_efficiency"],
    sa_c: &["cheap_shot"],
    sa_b: &["cheap_shot"],
    sa_a: &["cheap_shot"],
    sa_s: &["focus"],
    skills: &[
        RoleSkillSpec {
            min_level: 5,
            name: "Power Shot",
            intent: "primary_damage",
        },
        RoleSkillSpec {
            min_level: 20,
            name: "Stun Shot",
            intent: "control_when_available",
        },
    ],
    consumables: &["arrows", "soulshots"],
    party_need: "buffer_or_recharger_for_downtime",
};

pub const DAGGER_HINT: RoleHint = RoleHint {
    armor: "light",
    weapon: "dagger",
    stat_priority: &["pAtk", "crit", "evasion", "backstab_windows"],
    sa_c: &["focus", "critical_damage"],
    sa_b: &["focus", "critical_damage"],
    sa_a: &["focus", "critical_damage"],
    sa_s: &["critical_damage"],
    skills: &[
        RoleSkillSpec {
            min_level: 5,
            name: "Mortal Blow",
            intent: "burst_damage",
        },
        RoleSkillSpec {
            min_level: 40,
            name: "Backstab",
            intent: "flank_damage",
        },
    ],
    consumables: &["soulshots"],
    party_need: "tank_or_leader_positioning",
};

pub const MAGE_HINT: RoleHint = RoleHint {
    armor: "robe",
    weapon: "caster_weapon",
    stat_priority: &["mAtk", "cast_speed", "maxMp", "spiritshot_efficiency"],
    sa_c: &["empower", "acumen"],
    sa_b: &["acumen"],
    sa_a: &["magic_power", "acumen"],
    sa_s: &["empower", "acumen"],
    skills: &[
        RoleSkillSpec {
            min_level: 7,
            name: "main nuke",
            intent: "two_or_three_shot_mobs",
        },
        RoleSkillSpec {
            min_level: 20,
            name: "Sleep/slow/control",
            intent: "avoid_extra_hits",
        },
    ],
    consumables: &["spiritshots"],
    party_need: "recharger_or_buffer",
};

pub const HEALER_HINT: RoleHint = RoleHint {
    armor: "robe",
    weapon: "caster_weapon",
    stat_priority: &["maxMp", "cast_speed", "mAtk", "mp_conservation"],
    sa_c: &["acumen", "conversion"],
    sa_b: &["acumen"],
    sa_a: &["acumen"],
    sa_s: &["acumen"],
    skills: &[
        RoleSkillSpec {
            min_level: 7,
            name: "Heal",
            intent: "efficient_healing",
        },
        RoleSkillSpec {
            min_level: 20,
            name: "Battle Heal",
            intent: "emergency_healing",
        },
        RoleSkillSpec {
            min_level: 40,
            name: "Might of Heaven",
            intent: "undead_solo_route",
        },
    ],
    consumables: &["spiritshots_for_emergency_heals"],
    party_need: "frontline_to_protect_mp",
};

pub const BUFFER_HINT: RoleHint = RoleHint {
    armor: "robe",
    weapon: "caster_weapon",
    stat_priority: &["maxMp", "cast_speed", "buff_uptime", "mp_conservation"],
    sa_c: &["acumen", "conversion"],
    sa_b: &["acumen"],
    sa_a: &["acumen"],
    sa_s: &["acumen"],
    skills: &[
        RoleSkillSpec {
            min_level: 7,
            name: "Heal",
            intent: "backup_heal_only",
        },
        RoleSkillSpec {
            min_level: 20,
            name: "Might/Shield/Wind Walk",
            intent: "core_support",
        },
        RoleSkillSpec {
            min_level: 40,
            name: "Haste/Acumen/Focus package",
            intent: "party_throughput",
        },
    ],
    consumables: &["spiritshots_for_backup_heals"],
    party_need: "fighter_party",
};

pub const TANK_HINT: RoleHint = RoleHint {
    armor: "heavy",
    weapon: "one_handed_sword_or_blunt",
    stat_priority: &["pDef", "shield_defense", "hp", "aggro_control"],
    sa_c: &["health"],
    sa_b: &["health", "haste"],
    sa_a: &["health"],
    sa_s: &["health"],
    skills: &[
        RoleSkillSpec {
            min_level: 20,
            name: "Aggression",
            intent: "protect_party",
        },
        RoleSkillSpec {
            min_level: 20,
            name: "Shield Stun",
            intent: "control_dangerous_mobs",
        },
    ],
    consumables: &["soulshots"],
    party_need: "healer_and_damage_dealers",
};

pub const SPOILER_HINT: RoleHint = RoleHint {
    armor: "heavy",
    weapon: "one_handed_blunt",
    stat_priority: &["pAtk", "pDef", "spoil_value", "carry_weight"],
    sa_c: &["haste", "health"],
    sa_b: &["haste", "health"],
    sa_a: &["haste", "health"],
    sa_s: &["health"],
    skills: &[
        RoleSkillSpec {
            min_level: 10,
            name: "Spoil",
            intent: "mark_mobs_before_kill",
        },
        RoleSkillSpec {
            min_level: 10,
            name: "Sweeper",
            intent: "collect_spoils_after_death",
        },
        RoleSkillSpec {
            min_level: 40,
            name: "Hammer Crush",
            intent: "stun_utility",
        },
    ],
    consumables: &["soulshots"],
    party_need: "fast_kill_party_for_spoil_volume",
};

pub const CRAFTER_HINT: RoleHint = RoleHint {
    armor: "heavy",
    weapon: "one_handed_blunt",
    stat_priority: &["pAtk", "pDef", "craft_materials", "carry_weight"],
    sa_c: &["haste", "health"],
    sa_b: &["haste", "health"],
    sa_a: &["health"],
    sa_s: &["health"],
    skills: &[
        RoleSkillSpec {
            min_level: 5,
            name: "Create Item",
            intent: "crafting_identity",
        },
        RoleSkillSpec {
            min_level: 40,
            name: "Summon Mechanic Golem",
            intent: "utility_when_available",
        },
    ],
    consumables: &["soulshots"],
    party_need: "material_supply",
};

pub const DPS_HINT: RoleHint = RoleHint {
    armor: "heavy",
    weapon: "one_handed_sword_or_blunt",
    stat_priority: &["pAtk", "pDef", "shot_efficiency"],
    sa_c: &["focus", "haste"],
    sa_b: &["focus", "haste"],
    sa_a: &["focus", "haste"],
    sa_s: &["focus"],
    skills: &[
        RoleSkillSpec {
            min_level: 5,
            name: "Power Strike",
            intent: "starter_damage",
        },
        RoleSkillSpec {
            min_level: 20,
            name: "Stun/War Cry when available",
            intent: "fighter_utility",
        },
    ],
    consumables: &["soulshots"],
    party_need: "buffer_for_sustained_grind",
};

const ORC_SHAMAN_SKILLS: [RoleSkillSpec; 4] = [
    RoleSkillSpec {
        min_level: 20,
        name: "Soul Cry",
        intent: "melee_damage_with_mp_budget",
    },
    RoleSkillSpec {
        min_level: 20,
        name: "Stun Attack",
        intent: "blunt_control",
    },
    RoleSkillSpec {
        min_level: 20,
        name: "Life Drain",
        intent: "damage_and_hp_recovery",
    },
    RoleSkillSpec {
        min_level: 20,
        name: "Chants",
        intent: "party_support",
    },
];

const ORC_SHAMAN_STAT_PRIORITY: [&str; 4] = ["pAtk", "pDef", "mp_conservation", "buff_uptime"];
const ORC_SHAMAN_CONSUMABLES: [&str; 2] = ["soulshots", "spiritshots_for_drain"];
const ORC_SHAMAN_TIER: RoleTierSpec = RoleTierSpec {
    min: 20,
    max: 99,
    label: "orc_shaman_melee_support",
    example_gear: &["one-handed physical blunt", "shield", "heavy armor"],
    skill_priorities: &[],
    playstyle: "melee_leveling_and_party_support",
    warnings: &["reserve MP for support and recovery"],
};

const ARCHER_TIERS: [RoleTierSpec; 6] = [
    RoleTierSpec {
        min: 1,
        max: 19,
        label: "starter_bow",
        example_gear: &["starter bow", "no-grade light armor"],
        skill_priorities: &["Power Shot when MP allows", "kite weak mobs"],
        playstyle: "kite_solo",
        warnings: &["carry arrows before leaving town"],
    },
    RoleTierSpec {
        min: 20,
        max: 39,
        label: "d_grade_bow",
        example_gear: &["best affordable D bow", "light armor", "basic jewels"],
        skill_priorities: &["Power Shot opener", "Stun Shot control"],
        playstyle: "single_target_kiting",
        warnings: &["shots and arrows decide downtime"],
    },
    RoleTierSpec {
        min: 40,
        max: 51,
        label: "c_grade_cheap_shot",
        example_gear: &[
            "Eminence Bow + Cheap Shot",
            "Plated Leather or Composite fallback",
        ],
        skill_priorities: &["Power Shot", "Stun Shot", "avoid melee trades"],
        playstyle: "low_downtime_ranged_farm",
        warnings: &["without Cheap Shot this class burns adena fast"],
    },
    RoleTierSpec {
        min: 52,
        max: 60,
        label: "b_grade_bow",
        example_gear: &["Bow of Peril + Cheap Shot", "Doom Light or Blue Wolf Light"],
        skill_priorities: &["range control", "stun dangerous mobs"],
        playstyle: "party_or_buffed_solo",
        warnings: &["needs buffs for sustained farming"],
    },
    RoleTierSpec {
        min: 61,
        max: 75,
        label: "a_grade_bow",
        example_gear: &["Soul Bow + Cheap Shot", "Majestic Light"],
        skill_priorities: &["assist party target", "hold distance"],
        playstyle: "ranged_party_damage",
        warnings: &["avoid overpulling social mobs"],
    },
    RoleTierSpec {
        min: 76,
        max: 99,
        label: "s_grade_bow",
        example_gear: &["Draconic Bow + Focus", "Majestic or Draconic Light"],
        skill_priorities: &["focus fire", "stay behind frontline"],
        playstyle: "high_level_ranged_party",
        warnings: &["solo remains expensive without support"],
    },
];

const DAGGER_TIERS: [RoleTierSpec; 6] = [
    RoleTierSpec {
        min: 1,
        max: 19,
        label: "starter_dagger",
        example_gear: &["starter dagger", "no-grade light armor"],
        skill_priorities: &["Mortal Blow on tough mobs"],
        playstyle: "short_solo_fights",
        warnings: &["avoid long trades with higher-level mobs"],
    },
    RoleTierSpec {
        min: 20,
        max: 39,
        label: "d_grade_dagger",
        example_gear: &["best affordable D dagger", "light armor"],
        skill_priorities: &["Mortal Blow", "move behind party target"],
        playstyle: "flank_assist",
        warnings: &["bad solo sustain without buffs"],
    },
    RoleTierSpec {
        min: 40,
        max: 51,
        label: "c_grade_focus_dagger",
        example_gear: &["Dark Screamer + Focus", "Plated Leather"],
        skill_priorities: &["Backstab/Mortal Blow", "assist tank target"],
        playstyle: "crit_burst_pve",
        warnings: &["needs positioning more than raw pDef"],
    },
    RoleTierSpec {
        min: 52,
        max: 60,
        label: "b_grade_focus_dagger",
        example_gear: &["Kris + Focus", "Doom Light"],
        skill_priorities: &["burst from flank", "do not pull first"],
        playstyle: "party_burst_damage",
        warnings: &["fragile when tank loses aggro"],
    },
    RoleTierSpec {
        min: 61,
        max: 75,
        label: "a_grade_dagger",
        example_gear: &[
            "Bloody Orchid + Focus",
            "Nightmare Light or Dark Crystal Light",
        ],
        skill_priorities: &["flank priority targets", "save blows for openings"],
        playstyle: "mobile_melee_damage",
        warnings: &["avoid stun-heavy mobs without support"],
    },
    RoleTierSpec {
        min: 76,
        max: 99,
        label: "s_grade_dagger",
        example_gear: &[
            "Angel Slayer + Critical Damage",
            "Draconic or Dark Crystal Light",
        ],
        skill_priorities: &["burst priority targets"],
        playstyle: "high_level_flank_damage",
        warnings: &["poor unattended farming class"],
    },
];

const MAGE_TIERS: [RoleTierSpec; 6] = [
    RoleTierSpec {
        min: 1,
        max: 19,
        label: "starter_nuker",
        example_gear: &["starter caster weapon", "no-grade robe"],
        skill_priorities: &["main nuke", "rest before empty MP"],
        playstyle: "short_nuke_cycles",
        warnings: &["MP is the limiting resource"],
    },
    RoleTierSpec {
        min: 20,
        max: 39,
        label: "d_grade_nuker",
        example_gear: &[
            "best affordable D caster weapon",
            "robe set",
            "basic jewels",
        ],
        skill_priorities: &["main nuke", "control if resisted"],
        playstyle: "normal_hp_mob_farming",
        warnings: &["avoid high-HP mobs solo"],
    },
    RoleTierSpec {
        min: 40,
        max: 51,
        label: "c_grade_damage_cast",
        example_gear: &[
            "Sword of Whispering Death + Empower",
            "Demon Set",
            "Homunkulus + Acumen as safe cast-speed option",
        ],
        skill_priorities: &["two-shot normal HP mobs", "Sleep/slow/control on adds"],
        playstyle: "damage_over_cast_speed_pve",
        warnings: &["Demon Set is fragile; bad if taking hits"],
    },
    RoleTierSpec {
        min: 52,
        max: 60,
        label: "b_grade_acumen",
        example_gear: &["Sword of Valhalla + Acumen", "Doom Robe or Avadon Robe"],
        skill_priorities: &["nuke efficiency", "control adds"],
        playstyle: "buffed_solo_or_small_party",
        warnings: &["needs recharger for long sessions"],
    },
    RoleTierSpec {
        min: 61,
        max: 75,
        label: "a_grade_magic_power",
        example_gear: &[
            "Elemental Sword + Magic Power",
            "Nightmare Robe",
            "Sword of Miracles + Acumen for safer cast speed",
        ],
        skill_priorities: &["burst normal HP mobs", "avoid magic resistant targets"],
        playstyle: "high_damage_field_farm",
        warnings: &["party route is usually better than high-HP solo"],
    },
    RoleTierSpec {
        min: 76,
        max: 99,
        label: "s_grade_nuker",
        example_gear: &[
            "Arcana Mace + Acumen or Imperial Staff + Empower",
            "Dark Crystal Robe",
        ],
        skill_priorities: &["high-level nuke rotation", "party focus fire"],
        playstyle: "mage_party_damage",
        warnings: &["solo farming stays support-dependent"],
    },
];

const HEALER_TIERS: [RoleTierSpec; 6] = [
    RoleTierSpec {
        min: 1,
        max: 19,
        label: "starter_healer",
        example_gear: &["starter caster weapon", "robe"],
        skill_priorities: &["Heal efficiently", "use spiritshots only under pressure"],
        playstyle: "support_or_undead_solo",
        warnings: &["low damage outside undead route"],
    },
    RoleTierSpec {
        min: 20,
        max: 39,
        label: "d_grade_healer",
        example_gear: &["D caster weapon", "robe", "MP jewels"],
        skill_priorities: &["Heal", "Battle Heal emergency only"],
        playstyle: "party_support",
        warnings: &["do not overheal; MP is party tempo"],
    },
    RoleTierSpec {
        min: 40,
        max: 51,
        label: "c_grade_undead_healer",
        example_gear: &["Homunkulus + Acumen or Conversion", "Karmian/Divine robe"],
        skill_priorities: &[
            "Might of Heaven on undead",
            "efficient Heal",
            "emergency Battle Heal",
        ],
        playstyle: "undead_solo_or_party_heal",
        warnings: &["spiritshot emergency heals, not every heal"],
    },
    RoleTierSpec {
        min: 52,
        max: 60,
        label: "b_grade_party_healer",
        example_gear: &["Sword of Valhalla + Acumen", "Blue Wolf/Avadon robe"],
        skill_priorities: &["keep tank alive", "conserve MP between pulls"],
        playstyle: "main_party_support",
        warnings: &["bad groups drain MP fast"],
    },
    RoleTierSpec {
        min: 61,
        max: 75,
        label: "a_grade_party_healer",
        example_gear: &["Sword of Miracles + Acumen", "Dark Crystal or Tallum robe"],
        skill_priorities: &["pre-heal dangerous pulls", "clean emergency targets"],
        playstyle: "deep_party_support",
        warnings: &["position behind frontline"],
    },
    RoleTierSpec {
        min: 76,
        max: 99,
        label: "s_grade_party_healer",
        example_gear: &["Arcana Mace + Acumen", "Dark Crystal/Major Arcana robe"],
        skill_priorities: &["high-level heals", "party survival cooldowns"],
        playstyle: "endgame_support",
        warnings: &["never pull aggro with panic heals"],
    },
];

const BUFFER_TIERS: [RoleTierSpec; 6] = [
    RoleTierSpec {
        min: 1,
        max: 19,
        label: "starter_buffer",
        example_gear: &["starter caster weapon", "robe"],
        skill_priorities: &["Heal as backup", "starter buffs"],
        playstyle: "support_learner",
        warnings: &["solo is slow"],
    },
    RoleTierSpec {
        min: 20,
        max: 39,
        label: "d_grade_buffer",
        example_gear: &["D caster weapon", "robe"],
        skill_priorities: &["Might/Shield/Wind Walk", "backup Heal"],
        playstyle: "small_party_support",
        warnings: &["buff only useful targets when MP is low"],
    },
    RoleTierSpec {
        min: 40,
        max: 51,
        label: "c_grade_buffer",
        example_gear: &["Homunkulus + Acumen or Conversion", "Karmian/Divine robe"],
        skill_priorities: &["full core buff package", "spiritshot backup heals"],
        playstyle: "fighter_party_enabler",
        warnings: &["Prophet-style bots should not pretend to be main healers"],
    },
    RoleTierSpec {
        min: 52,
        max: 60,
        label: "b_grade_buffer",
        example_gear: &[
            "Sword of Valhalla + Acumen",
            "Blue Wolf robe for support stats",
        ],
        skill_priorities: &["rebuff before pulls", "conserve MP"],
        playstyle: "sustained_party_support",
        warnings: &["late parties expect buff uptime"],
    },
    RoleTierSpec {
        min: 61,
        max: 75,
        label: "a_grade_buffer",
        example_gear: &["Sword of Miracles + Acumen", "Dark Crystal/Tallum robe"],
        skill_priorities: &["rebuff windows", "backup heal only"],
        playstyle: "high_level_party_support",
        warnings: &["standing idle after buffs feels fake"],
    },
    RoleTierSpec {
        min: 76,
        max: 99,
        label: "s_grade_buffer",
        example_gear: &["Arcana Mace + Acumen", "support robe set"],
        skill_priorities: &["full buff cycle", "party sustain"],
        playstyle: "endgame_support_rhythm",
        warnings: &["prioritize party over random buff beggars"],
    },
];

const TANK_TIERS: [RoleTierSpec; 6] = [
    RoleTierSpec {
        min: 1,
        max: 19,
        label: "starter_tank",
        example_gear: &["starter sword/blunt", "no-grade heavy or light fallback"],
        skill_priorities: &["Power Strike", "shield use"],
        playstyle: "safe_solo",
        warnings: &["damage is slower than DPS"],
    },
    RoleTierSpec {
        min: 20,
        max: 39,
        label: "d_grade_tank",
        example_gear: &["D one-handed weapon", "shield", "heavy armor"],
        skill_priorities: &["Aggression", "Shield Stun"],
        playstyle: "small_party_frontline",
        warnings: &["do not overpull without healer"],
    },
    RoleTierSpec {
        min: 40,
        max: 51,
        label: "c_grade_tank",
        example_gear: &[
            "one-handed sword/blunt + Health",
            "Full Plate/Composite heavy",
            "shield",
        ],
        skill_priorities: &["hold aggro", "stun dangerous mobs"],
        playstyle: "party_frontline",
        warnings: &["solo is reliable but slow"],
    },
    RoleTierSpec {
        min: 52,
        max: 60,
        label: "b_grade_tank",
        example_gear: &["health weapon", "Doom/Blue Wolf heavy", "shield"],
        skill_priorities: &["protect healer", "lead pulls"],
        playstyle: "dungeon_party_frontline",
        warnings: &["needs damage dealers to be efficient"],
    },
    RoleTierSpec {
        min: 61,
        max: 75,
        label: "a_grade_tank",
        example_gear: &["Health weapon", "Tallum/Nightmare/Majestic heavy"],
        skill_priorities: &["controlled pulls", "protect low HP party members"],
        playstyle: "deep_dungeon_tank",
        warnings: &["bad route choice gets party killed"],
    },
    RoleTierSpec {
        min: 76,
        max: 99,
        label: "s_grade_tank",
        example_gear: &["Health weapon", "Imperial Crusader heavy"],
        skill_priorities: &["endgame aggro control", "positioning"],
        playstyle: "endgame_frontline",
        warnings: &["never chase while healer is behind"],
    },
];

const SPOILER_TIERS: [RoleTierSpec; 6] = [
    RoleTierSpec {
        min: 1,
        max: 19,
        label: "starter_spoil",
        example_gear: &["starter blunt", "no-grade heavy/light"],
        skill_priorities: &[
            "use automatic Spoil and Sweeper from level 10",
            "spoil before kill",
        ],
        playstyle: "material_starter",
        warnings: &["Sweep spoiled corpses before moving on"],
    },
    RoleTierSpec {
        min: 20,
        max: 39,
        label: "d_grade_spoil",
        example_gear: &["Tarbar-style D blunt", "D heavy armor"],
        skill_priorities: &["Spoil every valuable mob", "Sweep quickly"],
        playstyle: "adena_material_route",
        warnings: &["XP-only spots are a waste for spoilers"],
    },
    RoleTierSpec {
        min: 40,
        max: 51,
        label: "c_grade_spoil",
        example_gear: &[
            "Yaksa/Aoba-style blunt with Haste or Health",
            "Full Plate or heavy set",
        ],
        skill_priorities: &["Spoil/Sweeper loop", "Hammer Crush utility"],
        playstyle: "branded_cruma_material_farm",
        warnings: &["party kill speed matters more than personal DPS"],
    },
    RoleTierSpec {
        min: 52,
        max: 60,
        label: "b_grade_spoil",
        example_gear: &[
            "Art of Battle Axe + Haste/Health",
            "Doom Plate",
            "BO jewels",
        ],
        skill_priorities: &["high-value material targets", "stun if party threatened"],
        playstyle: "party_spoil_volume",
        warnings: &["carry capacity and return-to-town matter"],
    },
    RoleTierSpec {
        min: 61,
        max: 75,
        label: "a_grade_spoil",
        example_gear: &[
            "A-grade blunt with Health/Haste",
            "heavy armor",
            "A/B jewels",
        ],
        skill_priorities: &["SOP/recipe/material routes", "avoid low-value XP grind"],
        playstyle: "market_driven_farming",
        warnings: &["route should follow material demand"],
    },
    RoleTierSpec {
        min: 76,
        max: 99,
        label: "s_grade_spoil",
        example_gear: &["S-grade blunt", "heavy armor"],
        skill_priorities: &["high-grade spoil targets", "party utility stuns"],
        playstyle: "endgame_material_party",
        warnings: &["not every raid/party is worth spoiling"],
    },
];

const CRAFTER_TIERS: [RoleTierSpec; 6] = [
    RoleTierSpec {
        min: 1,
        max: 19,
        label: "starter_crafter",
        example_gear: &["starter blunt", "no-grade armor"],
        skill_priorities: &["Create Item identity", "basic combat"],
        playstyle: "starter_material_gathering",
        warnings: &["craft role is economic, not pure combat"],
    },
    RoleTierSpec {
        min: 20,
        max: 39,
        label: "d_grade_crafter",
        example_gear: &["D blunt", "D heavy armor"],
        skill_priorities: &["Create Item", "material awareness"],
        playstyle: "combat_with_crafting_goal",
        warnings: &["needs material supply"],
    },
    RoleTierSpec {
        min: 40,
        max: 51,
        label: "c_grade_crafter",
        example_gear: &["C blunt with Haste/Health", "heavy armor"],
        skill_priorities: &["craft identity", "party utility"],
        playstyle: "economic_support_dps",
        warnings: &["do not evaluate only XP/hour"],
    },
    RoleTierSpec {
        min: 52,
        max: 60,
        label: "b_grade_crafter",
        example_gear: &["B blunt", "Doom/Blue Wolf heavy"],
        skill_priorities: &["material routing", "summon utility when available"],
        playstyle: "craft_market_support",
        warnings: &["merchant/craft behavior should influence goals"],
    },
    RoleTierSpec {
        min: 61,
        max: 75,
        label: "a_grade_crafter",
        example_gear: &["A blunt", "heavy armor"],
        skill_priorities: &["craft supply chain", "party utility"],
        playstyle: "market_driven_character",
        warnings: &["needs economy loop to feel real"],
    },
    RoleTierSpec {
        min: 76,
        max: 99,
        label: "s_grade_crafter",
        example_gear: &["S blunt", "heavy armor"],
        skill_priorities: &["endgame crafting identity"],
        playstyle: "endgame_economic_role",
        warnings: &["combat alone undersells the class"],
    },
];

const DPS_TIERS: [RoleTierSpec; 6] = [
    RoleTierSpec {
        min: 1,
        max: 19,
        label: "starter_fighter",
        example_gear: &["starter sword/blunt", "no-grade armor"],
        skill_priorities: &["Power Strike", "rest only when needed"],
        playstyle: "simple_solo",
        warnings: &["avoid red mobs"],
    },
    RoleTierSpec {
        min: 20,
        max: 39,
        label: "d_grade_fighter",
        example_gear: &["D weapon", "D heavy/light by mastery"],
        skill_priorities: &["main damage skill", "stun if available"],
        playstyle: "solo_or_duo_grind",
        warnings: &["buffs change good spots"],
    },
    RoleTierSpec {
        min: 40,
        max: 51,
        label: "c_grade_fighter",
        example_gear: &[
            "C weapon with Focus/Haste",
            "Plated Leather for DD or heavy for bruiser",
        ],
        skill_priorities: &["efficient single-target damage", "avoid downtime"],
        playstyle: "c_grade_progression",
        warnings: &["gear quality strongly affects route choice"],
    },
    RoleTierSpec {
        min: 52,
        max: 60,
        label: "b_grade_fighter",
        example_gear: &["B weapon with Focus/Haste", "Doom/Blue Wolf set by role"],
        skill_priorities: &["assist party target", "use shots"],
        playstyle: "buffed_solo_or_party",
        warnings: &["unbuffed farming slows hard"],
    },
    RoleTierSpec {
        min: 61,
        max: 75,
        label: "a_grade_fighter",
        example_gear: &["A weapon with Focus/Haste/Health", "A armor set by role"],
        skill_priorities: &["party assist", "manage aggro"],
        playstyle: "high_level_party_or_buffed_solo",
        warnings: &["do not fight like starter zone anymore"],
    },
    RoleTierSpec {
        min: 76,
        max: 99,
        label: "s_grade_fighter",
        example_gear: &["S weapon with role SA", "S/A armor set"],
        skill_priorities: &["endgame role rotation"],
        playstyle: "endgame_party_damage",
        warnings: &["support composition matters"],
    },
];

pub fn role_hint(role: &str) -> &'static RoleHint {
    match role {
        "archer" => &ARCHER_HINT,
        "dagger" => &DAGGER_HINT,
        "mage" => &MAGE_HINT,
        "healer" => &HEALER_HINT,
        "buffer" => &BUFFER_HINT,
        "tank" => &TANK_HINT,
        "spoiler" => &SPOILER_HINT,
        "crafter" => &CRAFTER_HINT,
        _ => &DPS_HINT,
    }
}

fn role_tiers(role: &str) -> &'static [RoleTierSpec] {
    match role {
        "archer" => &ARCHER_TIERS,
        "dagger" => &DAGGER_TIERS,
        "mage" => &MAGE_TIERS,
        "healer" => &HEALER_TIERS,
        "buffer" => &BUFFER_TIERS,
        "tank" => &TANK_TIERS,
        "spoiler" => &SPOILER_TIERS,
        "crafter" => &CRAFTER_TIERS,
        _ => &DPS_TIERS,
    }
}

pub fn grade_for_level(level: f64) -> GradeBand {
    for band in GRADE_BANDS {
        if level >= f64::from(band.min) && level <= f64::from(band.max) {
            return band;
        }
    }
    GRADE_BANDS[0]
}

fn tier_for_role(role: &str, level: f64) -> &'static RoleTierSpec {
    let tiers = role_tiers(role);
    for tier in tiers {
        if level >= f64::from(tier.min) && level <= f64::from(tier.max) {
            return tier;
        }
    }
    &tiers[tiers.len() - 1]
}

fn family_hint(class_id: Option<f64>, role: &str) -> Option<FamilyHintSpec> {
    let id = class_id.unwrap_or(0.0);
    if role == "mage" {
        if id == 13.0 || id == 27.0 || id == 40.0 {
            return Some(FamilyHintSpec {
                family: "necromancer",
                skill_priorities: &[
                    "Death Spike when bones are stocked",
                    "Curse/anchor control",
                    "manage summon cost when used",
                ],
                warnings: &["consumable bones can become the real limiter"],
            });
        }
        return Some(FamilyHintSpec {
            family: "elemental_nuker",
            skill_priorities: &["main elemental nuke", "control resisted or social pulls"],
            warnings: &["avoid mobs with bad resist profile"],
        });
    }
    if role == "healer" {
        if id == 15.0 || id == 16.0 {
            return Some(FamilyHintSpec {
                family: "bishop",
                skill_priorities: &[
                    "main heal first",
                    "Battle Heal only under pressure",
                    "resurrection duty",
                ],
                warnings: &["best in real parties, weak as unattended solo"],
            });
        }
        return Some(FamilyHintSpec {
            family: "elder_recharger",
            skill_priorities: &[
                "heal efficiently",
                "recharge/support when available",
                "undead route if solo",
            ],
            warnings: &["party value is higher than solo damage"],
        });
    }
    if role == "buffer" {
        if id == 17.0 {
            return Some(FamilyHintSpec {
                family: "prophet",
                skill_priorities: &[
                    "correct buffs for party role",
                    "backup heal with spiritshots",
                    "avoid main-healer behavior",
                ],
                warnings: &["Prophet is a buffer first, not a Bishop"],
            });
        }
        if id == 49.0 || id == 50.0 || id == 51.0 {
            return Some(FamilyHintSpec {
                family: "orc_buffer",
                skill_priorities: &[
                    "fighter-party buff rhythm",
                    "drain/sustain if solo",
                    "rebuff before pulls",
                ],
                warnings: &["strong in fighter parties, less suited to mage parties"],
            });
        }
    }
    if role == "spoiler" {
        return Some(FamilyHintSpec {
            family: "bounty_hunter",
            skill_priorities: &[
                "spoil before damage rotation finishes",
                "sweep immediately after death",
                "prefer material route over raw XP",
            ],
            warnings: &["if the mob is not worth spoiling, the spot may be wrong"],
        });
    }
    if role == "crafter" {
        return Some(FamilyHintSpec {
            family: "warsmith",
            skill_priorities: &[
                "track materials",
                "craft identity",
                "summon utility when useful",
            ],
            warnings: &["needs economy behavior to feel like a real player"],
        });
    }
    None
}

fn special_abilities_for_rank(hint: &RoleHint, rank: &str) -> &'static [&'static str] {
    match rank {
        "c" => hint.sa_c,
        "b" => hint.sa_b,
        "a" => hint.sa_a,
        "s" => hint.sa_s,
        _ => &[],
    }
}

pub fn for_character(class_id: Option<f64>, level: f64, role: &str) -> CharacterHint {
    let level = if level == 0.0 || level.is_nan() {
        1.0
    } else {
        level
    };
    let shaman = class_id.is_some_and(|id| id == 50.0);
    let base = role_hint(role);
    let grade = grade_for_level(level);
    let tier = if shaman {
        &ORC_SHAMAN_TIER
    } else {
        tier_for_role(role, level)
    };
    let family = family_hint(class_id, role);

    let (stat_priority, special_abilities, base_skills, consumables) = if shaman {
        (
            ORC_SHAMAN_STAT_PRIORITY.to_vec(),
            Vec::new(),
            &ORC_SHAMAN_SKILLS[..],
            ORC_SHAMAN_CONSUMABLES.to_vec(),
        )
    } else {
        (
            base.stat_priority.to_vec(),
            special_abilities_for_rank(base, grade.rank).to_vec(),
            base.skills,
            base.consumables.to_vec(),
        )
    };

    let mut skills = Vec::new();
    for skill in base_skills {
        if level >= f64::from(skill.min_level) {
            skills.push(SkillHintEntry {
                name: skill.name,
                intent: skill.intent,
                min_level: skill.min_level,
            });
        }
    }
    for &name in tier.skill_priorities {
        skills.push(SkillHintEntry {
            name,
            intent: "tier_priority",
            min_level: tier.min,
        });
    }
    if let Some(fam) = family {
        for &name in fam.skill_priorities {
            skills.push(SkillHintEntry {
                name,
                intent: "class_family_priority",
                min_level: tier.min,
            });
        }
    }

    let mut warnings = Vec::new();
    for &w in tier.warnings {
        if !w.is_empty() && !warnings.contains(&w) {
            warnings.push(w);
        }
    }
    if let Some(fam) = family {
        for &w in fam.warnings {
            if !w.is_empty() && !warnings.contains(&w) {
                warnings.push(w);
            }
        }
    }

    CharacterHint {
        role: role.to_string(),
        class_id,
        level,
        grade: grade.rank,
        tier: tier.label,
        class_family: family.map(|f| f.family),
        armor: equip_compat::armor_style_for(role, class_id),
        weapon: equip_compat::weapon_hint_for(role, class_id),
        stat_priority,
        special_abilities,
        skills,
        example_gear: tier.example_gear.to_vec(),
        consumables,
        party_need: if shaman {
            BUFFER_HINT.party_need
        } else {
            base.party_need
        },
        playstyle: if tier.playstyle.is_empty() {
            None
        } else {
            Some(tier.playstyle)
        },
        warnings,
        source: "c4_guide_hints",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grade_bands_cover_expected_levels_and_fallback() {
        assert_eq!(grade_for_level(1.0).rank, "none");
        assert_eq!(grade_for_level(19.0).rank, "none");
        assert_eq!(grade_for_level(20.0).rank, "d");
        assert_eq!(grade_for_level(39.0).rank, "d");
        assert_eq!(grade_for_level(40.0).rank, "c");
        assert_eq!(grade_for_level(51.0).rank, "c");
        assert_eq!(grade_for_level(52.0).rank, "b");
        assert_eq!(grade_for_level(60.0).rank, "b");
        assert_eq!(grade_for_level(61.0).rank, "a");
        assert_eq!(grade_for_level(75.0).rank, "a");
        assert_eq!(grade_for_level(76.0).rank, "s");
        assert_eq!(grade_for_level(99.0).rank, "s");
        assert_eq!(grade_for_level(100.0).rank, "none");
        assert_eq!(grade_for_level(-5.0).rank, "none");
        assert_eq!(grade_for_level(f64::NAN).rank, "none");
    }

    #[test]
    fn mage_and_necromancer_hints_match_c4_expectations() {
        let sps = for_character(Some(12.0), 44.0, "mage");
        assert_eq!(sps.grade, "c");
        assert_eq!(sps.tier, "c_grade_damage_cast");
        assert_eq!(sps.class_family, Some("elemental_nuker"));
        assert_eq!(sps.armor, "robe");
        assert_eq!(sps.special_abilities, vec!["empower", "acumen"]);
        assert!(sps.consumables.contains(&"spiritshots"));

        let necro = for_character(Some(13.0), 62.0, "mage");
        assert_eq!(necro.class_family, Some("necromancer"));
        assert_eq!(necro.tier, "a_grade_magic_power");
        assert!(necro.skills.iter().any(|s| s.name.contains("Death Spike")));
    }

    #[test]
    fn orc_shaman_and_melee_buffers_use_correct_kits() {
        let shaman = for_character(Some(50.0), 28.0, "buffer");
        assert_eq!(shaman.armor, "heavy");
        assert_eq!(shaman.weapon, "one_handed_blunt");
        assert_eq!(shaman.tier, "orc_shaman_melee_support");
        assert_eq!(shaman.class_family, Some("orc_buffer"));
        assert!(shaman.special_abilities.is_empty());
        assert!(shaman.consumables.contains(&"soulshots"));
        assert!(!shaman.skills.iter().any(|s| s.name == "Heal"));
        assert!(shaman.skills.iter().any(|s| s.name == "Soul Cry"));
        assert_eq!(shaman.party_need, "fighter_party");

        let sws = for_character(Some(21.0), 48.0, "buffer");
        assert_eq!(sws.weapon, "melee_sword_or_blunt");
        assert_eq!(sws.armor, "heavy");
        assert_eq!(sws.class_family, None);

        let unknown_buf = for_character(None, 48.0, "buffer");
        assert_eq!(unknown_buf.weapon, "caster_weapon");
        assert_eq!(unknown_buf.armor, "robe");
    }

    #[test]
    fn high_level_tier_fallback_uses_s_grade_tier() {
        let over = for_character(Some(9.0), 120.0, "archer");
        assert_eq!(over.grade, "none");
        assert_eq!(over.tier, "s_grade_bow");
        assert!(over.special_abilities.is_empty());
    }
}
