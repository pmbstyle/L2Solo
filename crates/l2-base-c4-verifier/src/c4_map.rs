//! Unified Honest C4 (Protocol 656) Completeness Map for Layer 1 (0 bots).
//!
//! Tracks every C4 gameplay domain (`Domain0`..=`Domain10`), maps all 202
//! normal-path oracle checks across the 8 verifier modules (198 domain checks
//! plus 4 harness infrastructure checks), explicitly enumerates every `Blind`
//! subsystem and remaining JS/MJS tooling debt, and enforces strict check
//! bijection against the oracle source files on disk.
//!
//! Clean-room invariant: no `Blind`, `SmokeOnly`, or `StubBypassable` contract
//! may be inflated to `OracleReadyRed` or `VerifiedE2eGreen`, and
//! `c4ParityComplete` stays `false` whenever any non-green contract, JS debt
//! file, or scan error remains.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::Serialize;

/// All 11 C4 (protocol 656) completeness domains (`0..=10`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum DomainId {
    Domain0,
    Domain1,
    Domain2,
    Domain3,
    Domain4,
    Domain5,
    Domain6,
    Domain7,
    Domain8,
    Domain9,
    Domain10,
}

impl DomainId {
    pub const ALL: [Self; 11] = [
        Self::Domain0,
        Self::Domain1,
        Self::Domain2,
        Self::Domain3,
        Self::Domain4,
        Self::Domain5,
        Self::Domain6,
        Self::Domain7,
        Self::Domain8,
        Self::Domain9,
        Self::Domain10,
    ];

    pub const fn number(self) -> u8 {
        match self {
            Self::Domain0 => 0,
            Self::Domain1 => 1,
            Self::Domain2 => 2,
            Self::Domain3 => 3,
            Self::Domain4 => 4,
            Self::Domain5 => 5,
            Self::Domain6 => 6,
            Self::Domain7 => 7,
            Self::Domain8 => 8,
            Self::Domain9 => 9,
            Self::Domain10 => 10,
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Domain0 => "auth_lobby_pvp",
            Self::Domain1 => "world_npcs_economy_trade",
            Self::Domain2 => "combat_skills_gear_henna",
            Self::Domain3 => "craft_crystallize_fishing",
            Self::Domain4 => "world_geodata_zones_ai",
            Self::Domain5 => "party_pets_servitors_cubics",
            Self::Domain6 => "quests_class_transfers_subclass",
            Self::Domain7 => "clans_alliances_ch_sieges_manor",
            Self::Domain8 => "ssq_rift_olympiad_hero_epics",
            Self::Domain9 => "social_protocol_ui",
            Self::Domain10 => "js_debt_formal_closure",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Domain0 => "Auth, Lobby, Races/Classes & Base PvP Foundation",
            Self::Domain1 => "World NPCs, Economy, Trade & Inventory",
            Self::Domain2 => "Combat, Skills, Buffs, Gear, Enchanting & Henna",
            Self::Domain3 => "Craft, Crystallize & Fishing",
            Self::Domain4 => "World, Geodata, Doors, Zones, Travel & Mob/Raid AI",
            Self::Domain5 => "Party, Pets, Servitors & Cubics",
            Self::Domain6 => "Quests, Class Transfers (1/2/3) & Subclass",
            Self::Domain7 => "Clans, Alliances, Wars, Clan Halls, Castle Sieges & Manor",
            Self::Domain8 => "Seven Signs, Dimensional Rift, Olympiad, Noblesse, Heroes & Grand Bosses",
            Self::Domain9 => "Social Protocol & UI",
            Self::Domain10 => "JS Debt Elimination & Formal Closure",
        }
    }

    pub const fn from_number(n: u8) -> Option<Self> {
        match n {
            0 => Some(Self::Domain0),
            1 => Some(Self::Domain1),
            2 => Some(Self::Domain2),
            3 => Some(Self::Domain3),
            4 => Some(Self::Domain4),
            5 => Some(Self::Domain5),
            6 => Some(Self::Domain6),
            7 => Some(Self::Domain7),
            8 => Some(Self::Domain8),
            9 => Some(Self::Domain9),
            10 => Some(Self::Domain10),
            _ => None,
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        let num = trimmed
            .parse::<u8>()
            .map_err(|_| format!("Invalid --domain '{raw}' (expected integer 0..=10)"))?;
        Self::from_number(num)
            .ok_or_else(|| format!("Invalid --domain '{raw}' (expected integer 0..=10)"))
    }
}

/// Strict verification maturity status for one C4 contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractStatus {
    Blind,
    SmokeOnly,
    StubBypassable,
    OracleReadyRed,
    VerifiedE2eGreen,
}

impl ContractStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Blind => "blind",
            Self::SmokeOnly => "smoke_only",
            Self::StubBypassable => "stub_bypassable",
            Self::OracleReadyRed => "oracle_ready_red",
            Self::VerifiedE2eGreen => "verified_e2e_green",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Blind => "BLIND",
            Self::SmokeOnly => "SMOKE",
            Self::StubBypassable => "STUB-BYPASS",
            Self::OracleReadyRed => "ORACLE-RED",
            Self::VerifiedE2eGreen => "E2E-GREEN",
        }
    }
}

/// Static specification of one C4 (656) contract in the completeness map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct C4Contract {
    pub id: &'static str,
    pub domain: DomainId,
    pub title: &'static str,
    pub status: ContractStatus,
    pub linked_checks: &'static [&'static str],
    pub gap_reason: &'static str,
    pub temporary_shortcut: Option<&'static str>,
}

/// Serializable contract view emitted by `--map --json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct C4ContractView {
    pub id: String,
    pub domain: u8,
    pub domain_slug: String,
    pub title: String,
    pub status: ContractStatus,
    pub linked_checks: Vec<String>,
    pub gap_reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temporary_shortcut: Option<String>,
}

impl From<&C4Contract> for C4ContractView {
    fn from(c: &C4Contract) -> Self {
        Self {
            id: c.id.to_string(),
            domain: c.domain.number(),
            domain_slug: c.domain.slug().to_string(),
            title: c.title.to_string(),
            status: c.status,
            linked_checks: c.linked_checks.iter().map(|s| (*s).to_string()).collect(),
            gap_reason: c.gap_reason.to_string(),
            temporary_shortcut: c.temporary_shortcut.map(str::to_string),
        }
    }
}

/// Per-domain completeness breakdown.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainSummary {
    pub domain: u8,
    pub slug: String,
    pub title: String,
    pub total_contracts: usize,
    pub verified_e2e_green: usize,
    pub oracle_ready_red: usize,
    pub stub_bypassable: usize,
    pub smoke_only: usize,
    pub blind: usize,
    pub e2e_readiness_pct: f64,
}

/// Summary embedded in `--report`, `--strict`, and `--map` JSON outputs.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletenessMapSummary {
    pub total_contracts: usize,
    pub verified_e2e_green: usize,
    pub oracle_ready_red: usize,
    pub stub_bypassable: usize,
    pub smoke_only: usize,
    pub blind: usize,
    pub harness_infra_checks: usize,
    pub mapped_oracle_checks: usize,
    pub e2e_readiness_pct: f64,
    pub c4_parity_complete: bool,
    pub remaining_js_scripts_count: usize,
    pub remaining_js_scripts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub js_scan_error: Option<String>,
    pub domains: Vec<DomainSummary>,
}

/// Full report emitted by `--map [--domain <0..10>] [--json]`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletenessMapReport {
    pub schema_version: u32,
    pub domain_filter: Option<u8>,
    pub summary: CompletenessMapSummary,
    pub harness_infra_check_ids: Vec<String>,
    pub contracts: Vec<C4ContractView>,
}

/// The 4 harness-infrastructure checks excluded from gameplay contract counts
/// but explicitly accounted for in the 202/202 check bijection.
pub const HARNESS_INFRA_CHECK_IDS: &[&str] = &[
    "lobby_relog::clean_shutdown",
    "lobby_relog::admin_buff_persisted",
    "town_npcs::clean_shutdown",
    "combat_ai_pets::clean_shutdown",
];

/// Fail-only boot, login, setup, and logout guard IDs emitted only when harness
/// setup/teardown fails, tracked separately so source bijection accounts for
/// every `module::id` literal across all oracle source files.
pub const FAIL_ONLY_HARNESS_GUARD_IDS: &[&str] = &[
    "c4_combat_skills::login_char1",
    "c4_combat_skills::login_char2",
    "c4_combat_skills::login_char3",
    "c4_endgame_systems::login_char1",
    "c4_endgame_systems::login_char2",
    "c4_party_pets_ai::login_char1",
    "c4_party_pets_ai::login_char2",
    "c4_services_world::harness_ready",
    "c4_services_world::login_char1",
    "c4_services_world::login_char2",
    "clans_economy_endgame::admin_open",
    "clans_economy_endgame::c1_logout_ack",
    "clans_economy_endgame::c2_logout_ack",
    "clans_economy_endgame::char_setup",
    "clans_economy_endgame::clean_shutdown",
    "clans_economy_endgame::giran_rendezvous",
    "clans_economy_endgame::login",
    "clans_economy_endgame::server_boot",
    "combat_ai_pets::char_setup",
    "combat_ai_pets::idle_logout_ack",
    "combat_ai_pets::killer_logout_ack",
    "combat_ai_pets::login",
    "combat_ai_pets::server_boot",
    "combat_ai_pets::warlock_logout_ack",
    "lobby_relog::relogin_persistence",
    "lobby_relog::server_boot",
    "town_npcs::admin_open",
    "town_npcs::char_create",
    "town_npcs::enter_world",
    "town_npcs::logout",
    "town_npcs::server_boot",
    "town_npcs::world_sweep_char_setup",
];

/// Canonical list of all 202 normal-path check IDs across all 8 oracle modules.
pub const ALL_ORACLE_CHECK_IDS: &[&str] = &[
    // lobby_relog (17)
    "lobby_relog::login_server_auth",
    "lobby_relog::races_starter_classes_lobby",
    "lobby_relog::enter_world",
    "lobby_relog::shortcut_invalid_slot_rejected",
    "lobby_relog::shortcut_register",
    "lobby_relog::macro_invalid_rejected",
    "lobby_relog::macro_create",
    "lobby_relog::shortcut_relog_persist",
    "lobby_relog::macro_relog_persist",
    "lobby_relog::cleanup_persisted",
    "lobby_relog::admin_buff_persisted",
    "lobby_relog::rapid_relog_3x",
    "lobby_relog::buff_expiry_relog_parity",
    "lobby_relog::skill_cooldown_relog_cycle",
    "lobby_relog::buff_and_effect_relog_persistence",
    "lobby_relog::concurrent_logout_race",
    "lobby_relog::clean_shutdown",
    // town_npcs (19)
    "town_npcs::content_audit_coverage",
    "town_npcs::content_cross_reference_gap",
    "town_npcs::quest_npc_availability_gap",
    "town_npcs::spawn_catalogue_full_gap",
    "town_npcs::npc_catalogue_audit",
    "town_npcs::quest_data_integrity_audit",
    "town_npcs::npc_spawn_catalogue_audit",
    "town_npcs::content_cross_reference_integrity",
    "town_npcs::managed_spawns_gap",
    "town_npcs::quest_radar_session_local_schema",
    "town_npcs::invalid_npc_negative",
    "town_npcs::all_town_live_sweep",
    "town_npcs::dynamic_service_npcs_gap",
    "town_npcs::quest_live_npc_probe",
    "town_npcs::clean_shutdown",
    "town_npcs::world_active_quest_npcs_live_sweep",
    "town_npcs::world_combined_service_quest_live_sweep",
    "town_npcs::world_merchants_live_sweep",
    "town_npcs::world_service_npcs_live_sweep",
    // combat_ai_pets (17)
    "combat_ai_pets::equipment_reflect_catalog_audit",
    "combat_ai_pets::doors_catalog_audit",
    "combat_ai_pets::posture_toggle",
    "combat_ai_pets::melee_kill_and_bystander_control",
    "combat_ai_pets::skill_dispatch_controls",
    "combat_ai_pets::spawn_corpse_decay",
    "combat_ai_pets::posture_regen_check",
    "combat_ai_pets::mob_ai_combat_loop",
    "combat_ai_pets::damage_target_modifiers",
    "combat_ai_pets::paired_accessory_slot_swap",
    "combat_ai_pets::geodata_los_and_doors",
    "combat_ai_pets::strong_type_hp_mul_audit",
    "combat_ai_pets::npc_kill_item_drop",
    "combat_ai_pets::pet_cubic_lifecycle",
    "combat_ai_pets::servitor_lifecycle",
    "combat_ai_pets::sa_weapon_procs",
    "combat_ai_pets::clean_shutdown",
    // clans_economy_endgame (46)
    "clans_economy_endgame::recipe_catalog_present",
    "clans_economy_endgame::clan_hall_catalog_present",
    "clans_economy_endgame::raid_boss_spawns_present",
    "clans_economy_endgame::grand_boss_catalog_audit",
    "clans_economy_endgame::item_shop_numeric_audit",
    "clans_economy_endgame::party_reward_scope",
    "clans_economy_endgame::party_lifecycle",
    "clans_economy_endgame::enchant_unarmed_rejected",
    "clans_economy_endgame::enchant_armed_invalid_object",
    "clans_economy_endgame::enchant_safe_plus_one_positive",
    "clans_economy_endgame::trade_self_rejected",
    "clans_economy_endgame::trade_request_decline",
    "clans_economy_endgame::p2p_trade_commit_cancel",
    "clans_economy_endgame::ground_drop_lifecycle",
    "clans_economy_endgame::shop_castle_tax",
    "clans_economy_endgame::manor_order_and_trade",
    "clans_economy_endgame::recipe_catalog_audit",
    "clans_economy_endgame::warehouse_far_rejected",
    "clans_economy_endgame::warehouse_open_positive",
    "clans_economy_endgame::private_warehouse_deposit_withdraw",
    "clans_economy_endgame::party_invite_accept_dismiss",
    "clans_economy_endgame::siege_herald_clanless_rejected",
    "clans_economy_endgame::siege_db_clean",
    "clans_economy_endgame::clan_level_up_cost",
    "clans_economy_endgame::clan_hall_functions",
    "clans_economy_endgame::alliance_management",
    "clans_economy_endgame::clan_war_lifecycle",
    "clans_economy_endgame::siege_artifacts_capture",
    "clans_economy_endgame::recipe_book_open_positive",
    "clans_economy_endgame::siege_hq_and_skills",
    "clans_economy_endgame::ssq_status_response",
    "clans_economy_endgame::arena_giran_zone",
    "clans_economy_endgame::olympiad_competition",
    "clans_economy_endgame::noblesse_grant_and_status",
    "clans_economy_endgame::olympiad_hero_status",
    "clans_economy_endgame::seven_signs_cycle",
    "clans_economy_endgame::seven_signs_record_item",
    "clans_economy_endgame::fishing_activity",
    "clans_economy_endgame::rift_passage_access",
    "clans_economy_endgame::raid_entity_balance_audit",
    "clans_economy_endgame::seven_signs_dungeon_access",
    "clans_economy_endgame::seven_signs_priest_blessing",
    "clans_economy_endgame::private_store_partial_sell_revision",
    "clans_economy_endgame::private_store_manage_sell",
    "clans_economy_endgame::private_store_buy_package",
    "clans_economy_endgame::private_store_quit_unlocks_trade",
    // c4_services_world (30)
    "c4_services_world::karma_npc_refusal",
    "c4_services_world::multisell_list_tax_enchant",
    "c4_services_world::quest_limit_16",
    "c4_services_world::quest_registry_completeness",
    "c4_services_world::consumable_skill_integrity",
    "c4_services_world::skill_books_and_catalog",
    "c4_services_world::clan_hall_doors_and_catalog",
    "c4_services_world::environmental_zones_and_arenas",
    "c4_services_world::gatekeeper_teleport_execution",
    "c4_services_world::escape_soe_bsoe_unstuck",
    "c4_services_world::chat_channels_all",
    "c4_services_world::friend_list",
    "c4_services_world::block_list",
    "c4_services_world::evaluate_recommend",
    "c4_services_world::social_emotes",
    "c4_services_world::walk_run_toggle",
    "c4_services_world::shortcut_execution",
    "c4_services_world::macro_overwrite_and_cap_48",
    "c4_services_world::community_board",
    "c4_services_world::petitions_gm",
    "c4_services_world::boats_vehicles",
    "c4_services_world::item_destroy",
    "c4_services_world::weight_penalties",
    "c4_services_world::grade_penalties",
    "c4_services_world::inventory_warehouse_slot_limits",
    "c4_services_world::freight_delivery",
    "c4_services_world::castle_shop_tax_live",
    "c4_services_world::class_transfers_1_2_3",
    "c4_services_world::skill_trainer_learning",
    "c4_services_world::subclass_system",
    // c4_combat_skills (26)
    "c4_combat_skills::damage_shield_additive_no_bow",
    "c4_combat_skills::effect_pool_20_and_debuff_refresh",
    "c4_combat_skills::dance_song_mp_stacking",
    "c4_combat_skills::cast_interrupt_maxhp_and_level",
    "c4_combat_skills::death_drop_pk6_cap5_and_white_mob_drop",
    "c4_combat_skills::pvp_flag_duration_20s",
    "c4_combat_skills::live_pvp_pk_karma_wash",
    "c4_combat_skills::mp_consume_split_start_and_finish",
    "c4_combat_skills::one_sided_clan_war_exp_quarter",
    "c4_combat_skills::raid_boss_curse_level_gap",
    "c4_combat_skills::reflect_skill_debuff_and_overwrite",
    "c4_combat_skills::debuff_land_rate_range_0_to_95",
    "c4_combat_skills::dispel_cancel_bane_mass_rules",
    "c4_combat_skills::blow_backstab_caps_shield_and_dex_crit",
    "c4_combat_skills::resurrect_confirm_dlg_and_offer_guard",
    "c4_combat_skills::active_skill_stats_and_flags",
    "c4_combat_skills::curse_of_disease_heal_halving",
    "c4_combat_skills::petrify_fear_aggro_seeds_energy_territory",
    "c4_combat_skills::resurrect_low_wit_and_scrolls",
    "c4_combat_skills::positional_angle_sectors_90_deg",
    "c4_combat_skills::blow_overhit_shield_order_and_negate_level",
    "c4_combat_skills::mp_reuse_buckets_quiver_race_fortune_unlock",
    "c4_combat_skills::live_shots_and_arrows",
    "c4_combat_skills::cp_combat_potions_regen",
    "c4_combat_skills::enchanting_beyond_plus_one",
    "c4_combat_skills::henna_tattoos",
    // c4_party_pets_ai (25)
    "c4_party_pets_ai::live_geodata_movement_los",
    "c4_party_pets_ai::party_individual_level_gap_penalty",
    "c4_party_pets_ai::party_remainder_random_distribution",
    "c4_party_pets_ai::party_strict_3d_radius_1500",
    "c4_party_pets_ai::party_adena_even_split",
    "c4_party_pets_ai::party_spoil_loot_modes",
    "c4_party_pets_ai::pet_hunger_autofeed_starvation_and_logout",
    "c4_party_pets_ai::pet_inventory_equip_rename_and_pk_drop",
    "c4_party_pets_ai::pet_death_exp_penalty_war_or_siege_only",
    "c4_party_pets_ai::pet_summon_soulshot_spiritshot",
    "c4_party_pets_ai::pet_exp_share_3d_radius_1500_and_party_order",
    "c4_party_pets_ai::party_full_inventory_skip_and_quest_item_owner",
    "c4_party_pets_ai::party_position_cadence_and_sysmsgs",
    "c4_party_pets_ai::cubics_limit_3_heal_threshold_and_olympiad_clean",
    "c4_party_pets_ai::mob_aggro_scaling_and_hate_skills",
    "c4_party_pets_ai::raid_boss_minion_lifecycle",
    "c4_party_pets_ai::raid_healer_and_fighter_skills",
    "c4_party_pets_ai::raid_boss_strider_curse_4258",
    "c4_party_pets_ai::mob_aggro_delay_territory_and_chase_range",
    "c4_party_pets_ai::mob_social_assist_clan_attacked",
    "c4_party_pets_ai::raid_leash_teleport_and_peace_zone_reset",
    "c4_party_pets_ai::geodata_los_diagonal_slope_and_closed_doors",
    "c4_party_pets_ai::swimming_drowning_breath",
    "c4_party_pets_ai::fall_damage_live",
    "c4_party_pets_ai::day_night_cycle",
    // c4_endgame_systems (22)
    "c4_endgame_systems::fishing_wire_packets_ex_13_to_16",
    "c4_endgame_systems::crystallize_live",
    "c4_endgame_systems::dwarven_craft_live",
    "c4_endgame_systems::clan_warehouse_cp_cl_view_privilege",
    "c4_endgame_systems::clan_penalties_5d_7d_10d",
    "c4_endgame_systems::alliance_oust_24h_penalty",
    "c4_endgame_systems::clan_hall_function_billing_and_regen_mul",
    "c4_endgame_systems::castle_sales_tax_sysget_and_aden_tribute",
    "c4_endgame_systems::chamberlain_prices_and_siege_hq_hp",
    "c4_endgame_systems::manor_5pct_seller_fee_and_setting_packets",
    "c4_endgame_systems::seven_signs_festival_50_50_weighting",
    "c4_endgame_systems::olympiad_min5_entry_cleanse_bonus_and_packets",
    "c4_endgame_systems::crest_size_alliance_war_stop_multibid_ch_funcs",
    "c4_endgame_systems::siege_limits_ally_attacker_14d_cycle_chamberlain",
    "c4_endgame_systems::manor_lockout_price_bounds_prob_reward_type2",
    "c4_endgame_systems::seven_signs_rounding_festival_pool_and_ssq_0xf5",
    "c4_endgame_systems::olympiad_ceil_points_arenas_timings_calendar_spectator",
    "c4_endgame_systems::seven_signs_full_live_cycle",
    "c4_endgame_systems::dimensional_rift_full_run",
    "c4_endgame_systems::olympiad_live_1v1_match",
    "c4_endgame_systems::castle_siege_full_loop",
    "c4_endgame_systems::manor_full_loop",
];

/// Complete honest registry of all C4 (656) contracts across Domains 0..=10.
pub const C4_CONTRACTS: &[C4Contract] = &[
    // =========================================================================
    // Domain 0 — Auth, Lobby, Races/Classes & Base PvP Foundation
    // =========================================================================
    C4Contract {
        id: "d0.login_server_auth",
        domain: DomainId::Domain0,
        title: "LoginServer :2106 Blowfish/RSA/PlayOk/ServerList & duplicate kick",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::login_server_auth"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d0.races_starter_classes_lobby",
        domain: DomainId::Domain0,
        title: "All 5 races, 9 starter classes, 7-slot cap, duplicate reject, CharDelete (0x0c) & Restart (0x46)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::races_starter_classes_lobby"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d0.live_pvp_pk_karma_wash",
        domain: DomainId::Domain0,
        title: "Live PvP kill tally, PK kill karma award & mob EXP karma wash cycle",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::live_pvp_pk_karma_wash"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d0.enter_world_smoke",
        domain: DomainId::Domain0,
        title: "Authenticated LoginServer PlayOk EnterWorld with initial stats/spawn/gear",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::enter_world"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d0.rapid_relog_smoke",
        domain: DomainId::Domain0,
        title: "Rapid 3x relog conservation (adena, stacks, +1 enchant, buffs, EXP/SP, vitals, loc)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::rapid_relog_3x"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d0.pvp_flag_duration_20s",
        domain: DomainId::Domain0,
        title: "PvP flag 20s duration, 5s blink, repeat-hit refresh, peace/no-ctrl/red-target controls",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::pvp_flag_duration_20s"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d0.concurrent_logout_race",
        domain: DomainId::Domain0,
        title: "Concurrent logout race safety",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::concurrent_logout_race"],
        gap_reason: "",
        temporary_shortcut: None,
    },

    // =========================================================================
    // Domain 1 — World NPCs, Economy, Trade & Inventory
    // =========================================================================
    C4Contract {
        id: "d1.p2p_trade_commit_cancel",
        domain: DomainId::Domain1,
        title: "Positive P2P trade (accept, add item/adena, commit) & cancel rollback",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::p2p_trade_commit_cancel"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.private_warehouse_deposit_withdraw",
        domain: DomainId::Domain1,
        title: "Private Warehouse deposit, withdraw, 30-Adena fee & relog persistence",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::private_warehouse_deposit_withdraw"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.freight_delivery",
        domain: DomainId::Domain1,
        title: "Freight deposit & pickup (0x9e/0x9f)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::freight_delivery"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.private_store_buy_package",
        domain: DomainId::Domain1,
        title: "Private Store Buy (0x90-0x96) & Package Sell",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::private_store_buy_package"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.weight_penalties",
        domain: DomainId::Domain1,
        title: "Weight penalties at 50% / 66.6% / 80% / 100%",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::weight_penalties"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.grade_penalties",
        domain: DomainId::Domain1,
        title: "Equipment grade penalties (D/C/B/A/S)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::grade_penalties"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.inventory_warehouse_slot_limits",
        domain: DomainId::Domain1,
        title: "Inventory (80/100) & warehouse slot caps",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::inventory_warehouse_slot_limits"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.item_destroy",
        domain: DomainId::Domain1,
        title: "Item destroy (0x59) lifecycle & equipped/trade guards",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::item_destroy"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.castle_shop_tax_live",
        domain: DomainId::Domain1,
        title: "Live non-zero castle shop tax (>0%) & treasury credit",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::castle_shop_tax_live"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.content_cross_reference_integrity",
        domain: DomainId::Domain1,
        title: "Static content cross-reference integrity audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::content_cross_reference_integrity"],
        gap_reason: "Static JSON cross-reference audit only; does not execute live NPC interactions.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.npc_spawn_catalogue_audit",
        domain: DomainId::Domain1,
        title: "Static NPC spawn catalogue audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::npc_spawn_catalogue_audit"],
        gap_reason: "Static spawn catalogue check only; does not verify live NPC behavior or combat/service loops.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.content_audit_coverage",
        domain: DomainId::Domain1,
        title: "Static content audit coverage counter",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::content_audit_coverage"],
        gap_reason: "Static coverage counter only; no live gameplay loop verified.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.spawn_catalogue_full_gap",
        domain: DomainId::Domain1,
        title: "Static full spawn catalogue gap audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::spawn_catalogue_full_gap"],
        gap_reason: "Static spawn diff report only; no live spawn interaction verified.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.npc_catalogue_audit",
        domain: DomainId::Domain1,
        title: "Static NPC catalogue audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::npc_catalogue_audit"],
        gap_reason: "Static template audit only; no live wire verification.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.invalid_npc_negative",
        domain: DomainId::Domain1,
        title: "Invalid NPC target negative guard",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::invalid_npc_negative"],
        gap_reason: "Negative-refusal-only check without pairing a full live service transaction.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.all_town_live_sweep",
        domain: DomainId::Domain1,
        title: "All-town Gatekeeper HTML sweep",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::all_town_live_sweep"],
        gap_reason: "Gatekeeper HTML grep smoke only; never executes actual teleports or deducts fees.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.managed_spawns_gap",
        domain: DomainId::Domain1,
        title: "Managed spawns absence check",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::managed_spawns_gap"],
        gap_reason: "Absence-only static gap check; does not verify managed spawn behavior live.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.content_cross_reference_gap",
        domain: DomainId::Domain1,
        title: "Static content cross-reference gap report",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::content_cross_reference_gap"],
        gap_reason: "Static gap counter only; no live runtime loop executed.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.dynamic_service_npcs_gap",
        domain: DomainId::Domain1,
        title: "Dynamic & non-Giran service NPCs live Double-Lock (buy/WH/multisell/GM/Ziggurat)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["town_npcs::dynamic_service_npcs_gap"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.world_merchants_live_sweep",
        domain: DomainId::Domain1,
        title: "World merchants sweep + Double-Lock Buy/Sell (tax covered by d1.castle_shop_tax_live)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["town_npcs::world_merchants_live_sweep"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.world_combined_service_quest_live_sweep",
        domain: DomainId::Domain1,
        title: "World combined service/quest NPCs sweep + live buy & Q258 quest accept",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["town_npcs::world_combined_service_quest_live_sweep"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.world_service_npcs_live_sweep",
        domain: DomainId::Domain1,
        title: "World service NPCs sweep + Double-Lock WH/multisell/GM/doorman/paid TP (henna in d2.henna_tattoos)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["town_npcs::world_service_npcs_live_sweep"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.item_shop_numeric_audit",
        domain: DomainId::Domain1,
        title: "Static item/shop numeric snapshot audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::item_shop_numeric_audit"],
        gap_reason: "Static snapshot comparison only; 7 item weights aligned (3031, 6316, 7554-7558) while 11 Other.Quest items (990-1000) intentionally keep price=0/mass=0.", 
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.trade_self_rejected",
        domain: DomainId::Domain1,
        title: "Self-trade refusal paired with positive trade-open control",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::trade_self_rejected"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.trade_request_decline",
        domain: DomainId::Domain1,
        title: "Trade request decline and unlocked follow-up accept",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::trade_request_decline"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.warehouse_far_rejected",
        domain: DomainId::Domain1,
        title: "Warehouse out-of-range refusal paired with in-range deposit/withdraw",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::warehouse_far_rejected"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.warehouse_open_positive",
        domain: DomainId::Domain1,
        title: "Warehouse deposit/withdraw roundtrip with decoded 0x41/0x42 and 30-Adena fee",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::warehouse_open_positive"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.shop_castle_tax_ownerless",
        domain: DomainId::Domain1,
        title: "NPC shop ownerless 0% tax check",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::shop_castle_tax"],
        gap_reason: "Covers ownerless 0% tax only; never verifies positive castle tax (>0%) or treasury credit.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.private_store_manage_sell",
        domain: DomainId::Domain1,
        title: "Private Store sell setup, buyer settlement, DB conservation & quit",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::private_store_manage_sell"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.multisell_list_tax_enchant",
        domain: DomainId::Domain1,
        title: "MultiSell list independence, castle tax & keep_enchanted",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["c4_services_world::multisell_list_tax_enchant"],
        gap_reason: "Live E2E proves per-NPC allowlist, list-id independence (7300->1001), duty-free exchange, keep_enchanted +2 swap, ownerless 0% fee, and non-vacuous 2x Saber+1 rejection; positive (>0%) castle tax and treasury credit are unit-tested only in multisell::tests because fresh-DB castles start ownerless without SQL seeding or a live siege.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.karma_npc_refusal",
        domain: DomainId::Domain1,
        title: "Karma refusal on merchant, warehouse, gatekeeper & fisherman",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::karma_npc_refusal"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.clan_warehouse_cp_cl_view_privilege",
        domain: DomainId::Domain1,
        title: "Clan Warehouse CP_CL_VIEW_WAREHOUSE (0x04) privilege gating",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_endgame_systems::clan_warehouse_cp_cl_view_privilege"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.private_store_quit_unlocks_trade",
        domain: DomainId::Domain1,
        title: "Private Store quit unlocks P2P trade",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::private_store_quit_unlocks_trade"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.ground_drop_lifecycle",
        domain: DomainId::Domain1,
        title: "Ground drop and pickup lifecycle",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::ground_drop_lifecycle"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d1.private_store_partial_sell_revision",
        domain: DomainId::Domain1,
        title: "Private Store partial sell revision safety",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::private_store_partial_sell_revision"],
        gap_reason: "",
        temporary_shortcut: None,
    },

    // =========================================================================
    // Domain 2 — Combat, Skills, Buffs, Gear, Enchanting & Henna
    // =========================================================================
    C4Contract {
        id: "d2.live_shots_and_arrows",
        domain: DomainId::Domain2,
        title: "Live player Soulshots/Spiritshots/Blessed Spiritshots (0xd0:0x05) & Arrows",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::live_shots_and_arrows"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.armor_set_bonuses_live",
        domain: DomainId::Domain2,
        title: "Live Armor Set bonuses (D/C/B/A/S & shield sets)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage verifying full armor set stat bonuses activating on equip and removing on unequip.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.weapon_sa_stat_and_economy",
        domain: DomainId::Domain2,
        title: "Live stat SAs, on-crit procs, Cheap Shot & Miser weapon SA effects",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage across stat SAs, on-crit effects, Cheap Shot, and Miser MP/shot savings (existing SA check covers only 1 proc).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.enchanting_beyond_plus_one",
        domain: DomainId::Domain2,
        title: "Enchanting beyond +1 (safe +3/+4, overenchant break, blessed reset-to-0, +4 glow, armor/jewelry stats)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::enchanting_beyond_plus_one"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.skill_enchanting",
        domain: DomainId::Domain2,
        title: "Skill Enchanting (0xd0:0x06/0x07)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for skill enchant list, SP/EXP/Book of Giants consumption, success/fail progression, and enchanted effect scaling.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.henna_tattoos",
        domain: DomainId::Domain2,
        title: "Henna / Tattoos (0xba-0xbf, 0xe2-0xe6, +5 cap, 3 slots, 5-dye refund, relog)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::henna_tattoos"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.dance_song_mp_stacking",
        domain: DomainId::Domain2,
        title: "Dances & Songs live MP penalty stacking (+100% per active song/dance)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::dance_song_mp_stacking"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.cp_combat_potions_regen",
        domain: DomainId::Domain2,
        title: "Live CP combat absorption, CP potions & CP regeneration",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::cp_combat_potions_regen"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.weapon_archetype_mechanics",
        domain: DomainId::Domain2,
        title: "Live Bow, Polearm AoE, Dual, Dagger & Fist mechanics",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for weapon archetype rules (polearm multi-target cone, dual hit split, dagger crit, fist hits, bow reuse).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.posture_toggle",
        domain: DomainId::Domain2,
        title: "Sit/stand posture toggle and seated movement/attack/cast guards",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["combat_ai_pets::posture_toggle"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.skill_dispatch_controls",
        domain: DomainId::Domain2,
        title: "Skill dispatch basic controls smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["combat_ai_pets::skill_dispatch_controls"],
        gap_reason: "Basic dispatch guard smoke only; does not cover cast cancel, target loss, or reuse gating across skill kinds.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.equipment_reflect_catalog_audit",
        domain: DomainId::Domain2,
        title: "Equipment reflect catalog source grep audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["combat_ai_pets::equipment_reflect_catalog_audit"],
        gap_reason: "Static source grep audit only; zero live combat reflection verified.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.enchant_unarmed_rejected",
        domain: DomainId::Domain2,
        title: "Enchant unarmed refusal check",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &[
            "clans_economy_endgame::enchant_unarmed_rejected",
            "c4_combat_skills::enchanting_beyond_plus_one",
        ],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.enchant_armed_invalid_object",
        domain: DomainId::Domain2,
        title: "Enchant invalid object refusal check",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &[
            "clans_economy_endgame::enchant_armed_invalid_object",
            "c4_combat_skills::enchanting_beyond_plus_one",
        ],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.enchant_safe_plus_one_positive",
        domain: DomainId::Domain2,
        title: "Enchant safe +0 to +1 weapon smoke",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &[
            "clans_economy_endgame::enchant_safe_plus_one_positive",
            "c4_combat_skills::enchanting_beyond_plus_one",
        ],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.consumable_skill_integrity",
        domain: DomainId::Domain2,
        title: "Consumable skill mapping integrity (potions & mana drugs)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::consumable_skill_integrity"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.skill_books_and_catalog",
        domain: DomainId::Domain2,
        title: "Spellbook requirements & core C4 skill catalog",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_services_world::skill_books_and_catalog"],
        gap_reason: "Zero positive control for AcquireSkill (0x6c) so a stub SystemMessage passes, plus JSON ID presence only.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.damage_shield_additive_no_bow",
        domain: DomainId::Domain2,
        title: "Additive Damage Shield (86) without bow reflection",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::damage_shield_additive_no_bow"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.effect_pool_20_and_debuff_refresh",
        domain: DomainId::Domain2,
        title: "Unified 20-slot effect pool & equal-level debuff refresh",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::effect_pool_20_and_debuff_refresh"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.cast_interrupt_maxhp_and_level",
        domain: DomainId::Domain2,
        title: "Cast interrupt scaling with maxHp & level difference",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::cast_interrupt_maxhp_and_level"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.death_drop_pk6_cap5_and_white_mob_drop",
        domain: DomainId::Domain2,
        title: "Death drop PK>=6 threshold, cap 5 & white mob drop chance",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_combat_skills::death_drop_pk6_cap5_and_white_mob_drop"],
        gap_reason: "Pure unit check supplies 1.0 and 5 directly; calling with 0.0 in server death handling defeats scanner while leaving white drop off.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.mp_consume_split_start_and_finish",
        domain: DomainId::Domain2,
        title: "Split MP consumption (start mpConsume1 vs finish mpConsume2)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::mp_consume_split_start_and_finish"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.one_sided_clan_war_exp_quarter",
        domain: DomainId::Domain2,
        title: "One-sided clan war 1/4 death EXP reduction",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_combat_skills::one_sided_clan_war_exp_quarter"],
        gap_reason: "Uses pure death EXP core assertions plus static server check; lacks full live TCP two-clan one-sided war death EXP verification.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.reflect_skill_debuff_and_overwrite",
        domain: DomainId::Domain2,
        title: "Skill reflect debuff-only & overwrite semantics",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::reflect_skill_debuff_and_overwrite"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.debuff_land_rate_range_0_to_95",
        domain: DomainId::Domain2,
        title: "Debuff land rate range [0%, 95%]",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::debuff_land_rate_range_0_to_95"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.dispel_cancel_bane_mass_rules",
        domain: DomainId::Domain2,
        title: "Dispel, Cancel, Bane & mass dispel rules",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::dispel_cancel_bane_mass_rules"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.blow_backstab_caps_shield_and_dex_crit",
        domain: DomainId::Domain2,
        title: "Fatal Blow/Backstab caps, 3x shield block & DEX crit scaling",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::blow_backstab_caps_shield_and_dex_crit"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.resurrect_confirm_dlg_and_offer_guard",
        domain: DomainId::Domain2,
        title: "Resurrect ConfirmDlg (0xed) & better-offer guard",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::resurrect_confirm_dlg_and_offer_guard"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.active_skill_stats_and_flags",
        domain: DomainId::Domain2,
        title: "Active skill stats & flags (15 audited skills)",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_combat_skills::active_skill_stats_and_flags"],
        gap_reason: "13 of 15 skills are JSON ID plus Debug-string checks (dead struct field passes); Aura Symphony lacks seeded positive control.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.petrify_fear_aggro_seeds_energy_territory",
        domain: DomainId::Domain2,
        title: "Petrify, Fear, Vengeance, Seeds, Energy Max & Escape territory",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_combat_skills::petrify_fear_aggro_seeds_energy_territory"],
        gap_reason: "9 of 10 mechanics check JSON selfId existence only; Sonic Focus allows OOM early stop.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.resurrect_low_wit_and_scrolls",
        domain: DomainId::Domain2,
        title: "Resurrection low-WIT scaling & pet/blessed scrolls",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::resurrect_low_wit_and_scrolls"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.positional_angle_sectors_90_deg",
        domain: DomainId::Domain2,
        title: "Positional 90-degree angle sectors (behind/side/front)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::positional_angle_sectors_90_deg"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.blow_overhit_shield_order_and_negate_level",
        domain: DomainId::Domain2,
        title: "Blow overhit, block-first shield order & Negate slot-level filter",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_combat_skills::blow_overhit_shield_order_and_negate_level"],
        gap_reason: "Omits blow overhit; zero positive controls for roll_shield_use (0 passes) and select_negate_effects (empty passes).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.mp_reuse_buckets_quiver_race_fortune_unlock",
        domain: DomainId::Domain2,
        title: "MP/reuse buckets, Quiver (323), race restriction, Fortune (1325) & Unlock (27)",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_combat_skills::mp_reuse_buckets_quiver_race_fortune_unlock"],
        gap_reason: "Unused song field passes Debug check; quiver, reuse buckets, race restriction, Fortune, and Unlock lack behavioral assertions.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.sa_weapon_procs_partial",
        domain: DomainId::Domain2,
        title: "Weapon Special Ability live proc coverage",
        status: ContractStatus::StubBypassable,
        linked_checks: &["combat_ai_pets::sa_weapon_procs"],
        gap_reason: "Verifies only 1 SA proc live; omits remaining stat, on-crit, Cheap Shot, and Miser SA categories.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.buff_and_effect_relog_persistence",
        domain: DomainId::Domain2,
        title: "Buff and effect relog persistence",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::buff_and_effect_relog_persistence"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.paired_accessory_slot_swap",
        domain: DomainId::Domain2,
        title: "Paired ring/earring accessory slot swap",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["combat_ai_pets::paired_accessory_slot_swap"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.npc_kill_item_drop",
        domain: DomainId::Domain2,
        title: "NPC kill item drop (playerRateDrop)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["combat_ai_pets::npc_kill_item_drop"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.curse_of_disease_heal_halving",
        domain: DomainId::Domain2,
        title: "Curse of Disease (1269) halves active heal without halving passive regen",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::curse_of_disease_heal_halving"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.buff_expiry_relog_parity",
        domain: DomainId::Domain2,
        title: "Buff expiry relog parity",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::buff_expiry_relog_parity"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.skill_cooldown_relog_cycle",
        domain: DomainId::Domain2,
        title: "Skill cooldown relog persistence cycle",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::skill_cooldown_relog_cycle"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.melee_kill_and_bystander_control",
        domain: DomainId::Domain2,
        title: "Melee kill and bystander isolation control",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["combat_ai_pets::melee_kill_and_bystander_control"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.posture_regen_check",
        domain: DomainId::Domain2,
        title: "Sit/stand HP/MP regeneration rate check",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["combat_ai_pets::posture_regen_check"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.damage_target_modifiers",
        domain: DomainId::Domain2,
        title: "Target damage modifier verification",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["combat_ai_pets::damage_target_modifiers"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d2.strong_type_hp_mul_audit",
        domain: DomainId::Domain2,
        title: "Strong-type NPC max HP multiplier verification",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["combat_ai_pets::strong_type_hp_mul_audit"],
        gap_reason: "",
        temporary_shortcut: None,
    },

    // =========================================================================
    // Domain 3 — Craft, Crystallize & Fishing
    // =========================================================================
    C4Contract {
        id: "d3.dwarven_craft_live",
        domain: DomainId::Domain3,
        title: "Dwarven Craft live (0xaf Create Item, recipe register, MP/ingredients, 60%/70%/100% RNG)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_endgame_systems::dwarven_craft_live"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d3.private_manufacture_store",
        domain: DomainId::Domain3,
        title: "Private Manufacture Store (0xb0-0xb7)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for opening a Dwarven manufacture workshop, setting prices, and crafting for another player.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d3.crystallize_live",
        domain: DomainId::Domain3,
        title: "Item Crystallize (0x72)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_endgame_systems::crystallize_live"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d3.fishing_full_catch_loop",
        domain: DomainId::Domain3,
        title: "Fishing full catch loop (ExFishingStartCombat 0x15, HpRegen 0x16, Pump/Reel, End 0x14, fish drop)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for the full fishing minigame combat loop through fish reward or line break.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d3.recipe_catalog_present",
        domain: DomainId::Domain3,
        title: "Recipe catalog file present",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::recipe_catalog_present"],
        gap_reason: "Verifies full 782-row recipes.csv parse (681 dwarven/101 common), duplicate scroll 5008->[138,436], data/Items closure, and Layer-1 wiring; live recipe execution remains unverified without unseeded recipe/material acquisition (see d3.dwarven_craft_live).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d3.recipe_catalog_audit",
        domain: DomainId::Domain3,
        title: "Static recipe catalog audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::recipe_catalog_audit"],
        gap_reason: "Verifies 782-row snapshot parity plus live non-crafter 0xac/0xae/0xaf ActionFailed(0x25) controls with DB unchanged; no recipe scroll registration or item craft executes unseeded because no NPC/admin shop sells recipe scrolls or raw materials (see d3.dwarven_craft_live).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d3.recipe_book_open_positive",
        domain: DomainId::Domain3,
        title: "Recipe book open smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::recipe_book_open_positive"],
        gap_reason: "Verifies level-10 common 0xac(1)->0xd6 exact max_mp/count=0, non-dwarf 0xac(0) refusal, and unlearned/unknown 0xae/0xaf ActionFailed(0x25) controls; never registers a recipe or crafts an item unseeded because no NPC/admin shop sells recipe scrolls or raw materials.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d3.fishing_activity_smoke",
        domain: DomainId::Domain3,
        title: "Fishing start/cancel smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::fishing_activity"],
        gap_reason: "Verifies 25 fishing vectors, 9 wired kernels, Klaus (8579) learn 1312..=1315 (-400 SP)/idempotent re-learn/info/unknown/out-of-range (walk >250u with active dialog), and pre-learn/dry-land/idle-pump-reel/water-no-rod/no-active-dialog ActionFailed(0x25) controls; live rod+lure cast/cancel and bite/pump/reel/catch remain blocked because rod/lure/shot templates (6529..=6534, 7560, 6519..=6528, 6535..=6540) are absent from data/Items/, Fisherman NPCs have no shop, and ExFishing* (0xfe:0x13..0x16) are unimplemented.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d3.fishing_wire_packets_ex_13_to_16",
        domain: DomainId::Domain3,
        title: "Fishing extended packets (0xfe:0x13..0x16)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_endgame_systems::fishing_wire_packets_ex_13_to_16"],
        gap_reason: "",
        temporary_shortcut: None,
    },

    // =========================================================================
    // Domain 4 — World, Geodata, Doors, Zones, Travel & Mob/Raid AI
    // =========================================================================
    C4Contract {
        id: "d4.live_geodata_movement_los",
        domain: DomainId::Domain4,
        title: "Live server Geodata terrain movement blocking & ranged/skill LOS blocking",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::live_geodata_movement_los"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.swimming_drowning_breath",
        domain: DomainId::Domain4,
        title: "Swimming, breath gauge & drowning damage live",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::swimming_drowning_breath"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.fall_damage_live",
        domain: DomainId::Domain4,
        title: "Live fall damage calculation & death boundary",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::fall_damage_live"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    // Official C4 (Scions of Destiny) charges standard Adena fees at all levels;
    // free Gatekeeper teleport below Lv40 was introduced in Gracia Part 1.
    C4Contract {
        id: "d4.gatekeeper_teleport_execution",
        domain: DomainId::Domain4,
        title: "Live Gatekeeper teleport execution (coords, C4 Adena fee at all levels, free routes, guards)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::gatekeeper_teleport_execution"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.escape_soe_bsoe_unstuck",
        domain: DomainId::Domain4,
        title: "SoE, BSoE & Unstuck (i_escape) live execution",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::escape_soe_bsoe_unstuck"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.day_night_cycle",
        domain: DomainId::Domain4,
        title: "Day/Night cycle (SunRise/SunSet, Shadow Sense, night spawns)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::day_night_cycle"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.boats_vehicles",
        domain: DomainId::Domain4,
        title: "Boats & Vehicles (0x5c/0x5d)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::boats_vehicles"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.doors_catalog_audit",
        domain: DomainId::Domain4,
        title: "Static doors catalog audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["combat_ai_pets::doors_catalog_audit"],
        gap_reason: "Static catalog audit only; omits live multi-door state/LOS transitions.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.mob_ai_combat_loop",
        domain: DomainId::Domain4,
        title: "Basic mob AI combat loop smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["combat_ai_pets::mob_ai_combat_loop"],
        gap_reason: "Narrow single-mob melee engagement smoke; omits aggro radius, social assist, casting, and territory leash.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.raid_boss_spawns_present",
        domain: DomainId::Domain4,
        title: "Raid boss spawn catalog present",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::raid_boss_spawns_present"],
        gap_reason: "Static catalog presence check only; no live raid encounter executed.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.raid_entity_balance_audit",
        domain: DomainId::Domain4,
        title: "Static raid entity balance audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::raid_entity_balance_audit"],
        gap_reason: "Static balance JSON audit only; does not verify live boss AI or scaling.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.arena_giran_zone",
        domain: DomainId::Domain4,
        title: "Giran Arena zone bounds smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::arena_giran_zone"],
        gap_reason: "Narrow Giran bounds check only; omits full multi-arena PK/karma contrast.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.clan_hall_doors_and_catalog",
        domain: DomainId::Domain4,
        title: "Clan Hall door wire packets (0x4c/0x4d) & catalog",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_services_world::clan_hall_doors_and_catalog"],
        gap_reason: "Live TCP DoorInfo (0x4c) for Giran CH 22220012, Cruma 20210001, Colosseum 24190001 (open), Sepulcher 25150001, Valakas 24210004, non-owner doorman guard, and all 6 door JSON catalogs pass (with unit test covering owner 0x4d open/close); live-TCP owner open/close requires >=1d auction settlement without SQL seeding or an unauthentic GM bypass.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.environmental_zones_and_arenas",
        domain: DomainId::Domain4,
        title: "Environmental zones (damage/poison/swamp/mother_tree) & 4 combat arenas",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::environmental_zones_and_arenas"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.raid_boss_curse_level_gap",
        domain: DomainId::Domain4,
        title: "Raid boss level-gap curse (>8 -> 4515/4215, ==8 -> none)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_combat_skills::raid_boss_curse_level_gap"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.mob_aggro_scaling_and_hate_skills",
        domain: DomainId::Domain4,
        title: "Mob aggro scaling & Hate/AggroReduce skills",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_party_pets_ai::mob_aggro_scaling_and_hate_skills"],
        gap_reason: "aggro_hate_for_skill checks >0 only; omits level-gap scaling and AggroReduce skills.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.raid_boss_minion_lifecycle",
        domain: DomainId::Domain4,
        title: "Raid boss minion spawn, alert, 500 leash, respawn & despawn",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::raid_boss_minion_lifecycle"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.raid_healer_and_fighter_skills",
        domain: DomainId::Domain4,
        title: "Raid healer (<50% HP) & fighter skill AI",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::raid_healer_and_fighter_skills"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.raid_boss_strider_curse_4258",
        domain: DomainId::Domain4,
        title: "Raid boss anti-strider curse (4258:1)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::raid_boss_strider_curse_4258"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.mob_aggro_delay_territory_and_chase_range",
        domain: DomainId::Domain4,
        title: "Mob aggro delay, spawn territory gate & 3D chase range",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_party_pets_ai::mob_aggro_delay_territory_and_chase_range"],
        gap_reason: "Checks 2 constants only; omits spawn territory gate, 3D chase distance, and |dZ| <= 500 check.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.mob_social_assist_clan_attacked",
        domain: DomainId::Domain4,
        title: "Mob social assist (CLAN_ATTACKED) 7s spawn delay",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_party_pets_ai::mob_social_assist_clan_attacked"],
        gap_reason: "Checks 1 constant only; zero live social-assist behavior tested.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.raid_leash_teleport_and_peace_zone_reset",
        domain: DomainId::Domain4,
        title: "Raid boss leash teleport & peace-zone reset",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::raid_leash_teleport_and_peace_zone_reset"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.geodata_los_diagonal_slope_and_closed_doors",
        domain: DomainId::Domain4,
        title: "Geodata LOS diagonal walls, slope threshold & closed doors",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_party_pets_ai::geodata_los_diagonal_slope_and_closed_doors"],
        gap_reason: "Omits diagonal walls, slope threshold, and closed doors (uses empty DynamicBarriers).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.geodata_los_and_doors_partial",
        domain: DomainId::Domain4,
        title: "Geodata LOS & door blocking partial live check",
        status: ContractStatus::StubBypassable,
        linked_checks: &["combat_ai_pets::geodata_los_and_doors"],
        gap_reason: "Covers 1 door plus local geodata file parsing; lacks live server terrain movement and ranged/skill LOS blocking.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d4.spawn_corpse_decay",
        domain: DomainId::Domain4,
        title: "Spawn corpse decay timing",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["combat_ai_pets::spawn_corpse_decay"],
        gap_reason: "",
        temporary_shortcut: None,
    },

    // =========================================================================
    // Domain 5 — Party, Pets, Servitors & Cubics
    // =========================================================================
    C4Contract {
        id: "d5.pet_live_combat",
        domain: DomainId::Domain5,
        title: "Pet live combat (ActionUse pet attack)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage driving a summoned pet to attack, take damage, and kill a target via ActionUse.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.pet_evolution_baby_pets",
        domain: DomainId::Domain5,
        title: "Hatchling to Strider evolution & Baby Pets",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for Hatchling->Strider evolution quests/items or Baby Pet healing/buff behavior.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.strider_wyvern_riding",
        domain: DomainId::Domain5,
        title: "Strider & Wyvern riding (0x86)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for mount/dismount (0x86), mounted speed/flight, and attack/skill restrictions.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.pet_death_vanish_timer",
        domain: DomainId::Domain5,
        title: "Pet death corpse vanish timer",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage confirming dead pet corpse persistence window and automatic vanish expiry.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.servitor_combat_upkeep_transfer_pain",
        domain: DomainId::Domain5,
        title: "Servitor live combat, skills, crystal upkeep, EXP tax & Transfer Pain (1262)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for servitor combat/skills, periodic crystal upkeep, EXP tax deduction, and Transfer Pain HP split.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.party_invite_accept_dismiss",
        domain: DomainId::Domain5,
        title: "Party invite, accept & dismiss smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::party_invite_accept_dismiss"],
        gap_reason: "Membership toggle smoke only; does not cover leader transfer, loot modes, or combat reward splits.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.servitor_lifecycle_smoke",
        domain: DomainId::Domain5,
        title: "Servitor summon/unsummon smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["combat_ai_pets::servitor_lifecycle"],
        gap_reason: "Summon/unsummon smoke only; omits combat, skills, upkeep ticks, EXP tax, and Transfer Pain.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.party_remainder_random_distribution",
        domain: DomainId::Domain5,
        title: "Party random remainder distribution of EXP/SP",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::party_remainder_random_distribution"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.party_spoil_loot_modes",
        domain: DomainId::Domain5,
        title: "Party spoil loot distribution across modes 0/1/3/4",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::party_spoil_loot_modes"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.pet_hunger_autofeed_starvation_and_logout",
        domain: DomainId::Domain5,
        title: "Pet hunger penalties (<50%), autofeed (<55%), starvation & logout unsummon",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::pet_hunger_autofeed_starvation_and_logout"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.pet_inventory_equip_rename_and_pk_drop",
        domain: DomainId::Domain5,
        title: "Pet inventory, equip, rename, foreign-owner guard & PK>=6 drop",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::pet_inventory_equip_rename_and_pk_drop"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.pet_death_exp_penalty_war_or_siege_only",
        domain: DomainId::Domain5,
        title: "Pet death EXP penalty reduction in war or siege only",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_party_pets_ai::pet_death_exp_penalty_war_or_siege_only"],
        gap_reason: "Live TCP covers non-war PvP Wolf full neutral EXP loss (negative control); active clan war and siege battlefield 1/4 branches are unit-tested only because base-game TCP has no unseeded Lv3 15-member clan war or siege-start trigger.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.pet_summon_soulshot_spiritshot",
        domain: DomainId::Domain5,
        title: "Pet & summon soulshot/spiritshot consumption & damage boost",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::pet_summon_soulshot_spiritshot"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.pet_exp_share_3d_radius_1500_and_party_order",
        domain: DomainId::Domain5,
        title: "Pet 3D EXP share radius (1500) & party->pet order",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_party_pets_ai::pet_exp_share_3d_radius_1500_and_party_order"],
        gap_reason: "Live TCP covers owner-share Baby Buffalo near (dZ=0) party->pet order and far (dZ=+1800) 3D 1500 exclusion; damage-share Wolf party->pet order and dynamic pet_damage/avg_member_damage split are unit-tested only because native pet attack (ActionUse 0x10/0x16) is not yet implemented (see d5.pet_live_combat).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.party_full_inventory_skip_and_quest_item_owner",
        domain: DomainId::Domain5,
        title: "Party full-inventory skip in By Turn & quest item owner retention",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::party_full_inventory_skip_and_quest_item_owner"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.party_position_cadence_and_sysmsgs",
        domain: DomainId::Domain5,
        title: "Party position packet (0xa7) cadence & SysMsgs (107/108/201/1384)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::party_position_cadence_and_sysmsgs"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.cubics_limit_3_heal_threshold_and_olympiad_clean",
        domain: DomainId::Domain5,
        title: "Cubic cap (3), heal thresholds & Olympiad cleanse",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_party_pets_ai::cubics_limit_3_heal_threshold_and_olympiad_clean"],
        gap_reason: "Live TCP covers SK Lv49 Mastery Lv1 2-slot eviction ([5,2]->[2,4]), SK Lv55 Mastery Lv2 3-slot cap ([5,2,4]), and live TK Life Cubic (4051) heal tick (1x 0x48); Olympiad match-start cleanse is unit-tested only (no unseeded base-game Noblesse/Olympiad-start TCP trigger) and exact 13/33/53% thresholds are pure/unit-tested.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.pet_cubic_lifecycle_partial",
        domain: DomainId::Domain5,
        title: "Pet & cubic lifecycle partial live check",
        status: ContractStatus::StubBypassable,
        linked_checks: &["combat_ai_pets::pet_cubic_lifecycle"],
        gap_reason: "Partial summon/unsummon lifecycle check; omits full pet combat, feeding penalties, cubic proc ticks, and cap enforcement.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.party_individual_level_gap_penalty",
        domain: DomainId::Domain5,
        title: "Party individual level-gap EXP penalty",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::party_individual_level_gap_penalty"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.party_strict_3d_radius_1500",
        domain: DomainId::Domain5,
        title: "Party strict 3D reward radius (<1500)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::party_strict_3d_radius_1500"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.party_adena_even_split",
        domain: DomainId::Domain5,
        title: "Party even Adena split in 3D <=1500",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_party_pets_ai::party_adena_even_split"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.party_lifecycle",
        domain: DomainId::Domain5,
        title: "Party lifecycle & PartySpelled (0xee)",
        status: ContractStatus::OracleReadyRed,
        linked_checks: &["clans_economy_endgame::party_lifecycle"],
        gap_reason: "Anti-stub live E2E check currently failing on PartySpelled (0xee) parity.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d5.party_reward_scope",
        domain: DomainId::Domain5,
        title: "Party reward scope isolation",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::party_reward_scope"],
        gap_reason: "",
        temporary_shortcut: None,
    },

    // =========================================================================
    // Domain 6 — Quests, Class Transfers (1/2/3) & Subclass
    // =========================================================================
    C4Contract {
        id: "d6.quest_playthroughs_e2e",
        domain: DomainId::Domain6,
        title: "Live E2E quest playthroughs (accept -> kill -> drop -> turn-in -> reward)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero of ~305 C4 quests are played end-to-end live from accept through kill drop to reward turn-in.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d6.class_transfers_1_2_3",
        domain: DomainId::Domain6,
        title: "Live 1st, 2nd & 3rd Class Transfers across all 5 races",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["c4_services_world::class_transfers_1_2_3"],
        gap_reason: "Live E2E covers Lv20/40/76 NPC promotions across 5 Fighter branches at Temple Priest 7070, GM questless refusal, and relog persistence; does not execute real 1st-profession (Q401-Q418), 2nd-profession (Q211-Q233), or 3rd-profession (Q1001) quests, mark-gated Grand Master promotions, or Mystic branches.",
        temporary_shortcut: Some("autoClassMaster (opt-in, default false)"),
    },
    C4Contract {
        id: "d6.skill_trainer_learning",
        domain: DomainId::Domain6,
        title: "C4 Skill Trainer learning (0x6b/0x6c, SP deduction & Spellbooks)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::skill_trainer_learning"],
        gap_reason: "",
        temporary_shortcut: Some("autoLearnSkills (opt-in, default false)"),
    },
    C4Contract {
        id: "d6.subclass_system",
        domain: DomainId::Domain6,
        title: "Subclass system (75+ -> 40 add & switching)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::subclass_system"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d6.quest_npc_availability_gap",
        domain: DomainId::Domain6,
        title: "Quest NPC availability gap audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::quest_npc_availability_gap"],
        gap_reason: "Static availability diff only; does not play any quest end-to-end.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d6.quest_data_integrity_audit",
        domain: DomainId::Domain6,
        title: "Quest data integrity static audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::quest_data_integrity_audit"],
        gap_reason: "Static JSON integrity check only; no quest execution verified.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d6.quest_radar_session_local_schema",
        domain: DomainId::Domain6,
        title: "Quest radar session-local schema smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::quest_radar_session_local_schema"],
        gap_reason: "Schema check only; omits live quest progression and radar updates.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d6.quest_live_npc_probe",
        domain: DomainId::Domain6,
        title: "Quest NPC dialog live probe",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::quest_live_npc_probe"],
        gap_reason: "Opens quest NPC dialog only; never accepts, progresses, or turns in a quest.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d6.world_active_quest_npcs_live_sweep",
        domain: DomainId::Domain6,
        title: "World active quest NPCs dialog sweep",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["town_npcs::world_active_quest_npcs_live_sweep"],
        gap_reason: "Dialog-open sweep only; zero quests completed end-to-end.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d6.quest_registry_completeness",
        domain: DomainId::Domain6,
        title: "Quest registry completeness",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_services_world::quest_registry_completeness"],
        gap_reason: "Checks Vec::len() count only; dummy unplayable rows pass.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d6.quest_limit_16",
        domain: DomainId::Domain6,
        title: "Active quest cap of 16 & QuestAbort slot release",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::quest_limit_16"],
        gap_reason: "",
        temporary_shortcut: None,
    },

    // =========================================================================
    // Domain 7 — Clans, Alliances, Wars, Clan Halls, Castle Sieges & Manor
    // =========================================================================
    C4Contract {
        id: "d7.clan_lv3_to_5_skills_notices",
        domain: DomainId::Domain7,
        title: "Clan Lv3/4/5 progression, clan skills & notices",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for Clan Lv3->5 upgrades (items, proof of blood, member counts), notices, and clan skills.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.alliance_full_lifecycle",
        domain: DomainId::Domain7,
        title: "Alliance full live lifecycle (Lv5 create, invite, oust, crest, ally chat, dissolve)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for complete alliance creation, invite, oust, crest upload, ally chat, and dissolution.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.clan_war_full_combat",
        domain: DomainId::Domain7,
        title: "Clan War live combat, kill & peace/stop flow",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for mutual/one-sided clan war declarations, war kills, relation packets, and war stop.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.clan_hall_auction_and_functions",
        domain: DomainId::Domain7,
        title: "Clan Hall auction win, outbid refund, rent & live function effects",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for winning a CH auction, outbid refund, rent billing, and live HP/MP/EXP/buff/teleport functions.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.castle_siege_full_loop",
        domain: DomainId::Domain7,
        title: "Castle Siege full live loop (Lv4+ reg -> start -> gate break -> Seal of Ruler 246 -> owner transfer -> Wyvern)",
        status: ContractStatus::OracleReadyRed,
        linked_checks: &["c4_endgame_systems::castle_siege_full_loop"],
        gap_reason: "Full live siege loop verified including Wyvern UserInfo/CharInfo/death/role isolation, but Wyvern Manager still waives the canonical C4 Lv55+ mounted Strider prerequisite until native pet mount state exists.",
        temporary_shortcut: Some("Wyvern Manager mounts castle lord directly for 10x Crystal B (1460) without canonical C4 Lv55+ mounted Strider prerequisite"),
    },
    C4Contract {
        id: "d7.manor_full_loop",
        domain: DomainId::Domain7,
        title: "Manor full live loop (lord config -> seed buy -> sow -> harvest -> crop sell -> rollover)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_endgame_systems::manor_full_loop"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.clan_hall_catalog_present",
        domain: DomainId::Domain7,
        title: "Clan Hall catalog file present",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::clan_hall_catalog_present"],
        gap_reason: "Static file presence check only; no live Clan Hall workflow executed.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.manor_order_and_trade_smoke",
        domain: DomainId::Domain7,
        title: "Manor order & trade smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::manor_order_and_trade"],
        gap_reason: "Narrow manor smoke without full lord setup, sow, harvest, crop sell, or rollover.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.siege_herald_clanless_rejected",
        domain: DomainId::Domain7,
        title: "Siege herald clanless refusal check",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::siege_herald_clanless_rejected"],
        gap_reason: "Negative-refusal-only check without positive siege registration or capture.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.siege_db_clean",
        domain: DomainId::Domain7,
        title: "Siege DB initial clean state check",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::siege_db_clean"],
        gap_reason: "Clean DB state assertion only; does not test any siege state transition.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.clan_hall_functions_smoke",
        domain: DomainId::Domain7,
        title: "Clan Hall functions smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::clan_hall_functions"],
        gap_reason: "Smoke check only; does not verify CH auction win, rent billing, or live buff/regen effects.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.alliance_management_smoke",
        domain: DomainId::Domain7,
        title: "Alliance management smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::alliance_management"],
        gap_reason: "Negative/narrow smoke only; omits full Lv5 alliance lifecycle.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.clan_war_lifecycle_smoke",
        domain: DomainId::Domain7,
        title: "Clan War lifecycle smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::clan_war_lifecycle"],
        gap_reason: "Smoke check only; omits full live war combat, kills, and peace stop.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.siege_artifacts_capture_smoke",
        domain: DomainId::Domain7,
        title: "Siege artifacts capture smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::siege_artifacts_capture"],
        gap_reason: "Narrow negative/smoke check without live Seal of Ruler (246) ownership transfer.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.siege_hq_and_skills_smoke",
        domain: DomainId::Domain7,
        title: "Siege HQ & skills smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::siege_hq_and_skills"],
        gap_reason: "Smoke check only; does not verify HQ HP, siege flag spawn/destroy, or live siege skills.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.alliance_oust_24h_penalty",
        domain: DomainId::Domain7,
        title: "Alliance oust 24h penalty",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_endgame_systems::alliance_oust_24h_penalty"],
        gap_reason: "alliances.oustPenaltyExpiry persistence and dual-side 24h invite/accept lockouts are fixed and unit-tested; live unseeded TCP E2E requires a Lv5 clan (Proof of Blood 1419 has no unseeded shop/drop acquisition path).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.clan_hall_function_billing_and_regen_mul",
        domain: DomainId::Domain7,
        title: "Clan Hall function billing & regen multiplier",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_endgame_systems::clan_hall_function_billing_and_regen_mul"],
        gap_reason: "HP/MP regen multipliers (1+level/100), lock-free hot-world regen refresh across movement/restart/auction-transfer, Manager HTML, and CH EXP restore (post-destination, non-arena, recomputed max vitals) are fixed and unit-tested; live unseeded TCP E2E requires winning a 24h+ auction and waiting for 7d billing without SQL writes.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.castle_sales_tax_sysget_and_aden_tribute",
        domain: DomainId::Domain7,
        title: "Castle sales tax, sysget & Aden tribute",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["c4_endgame_systems::castle_sales_tax_sysget_and_aden_tribute"],
        gap_reason: "All 7 C4 schedules/regions (Rune is C5), live unowned Giran 7082 purchase (0 tax, treasuries 0), and Chamberlain schedule preview wired (live shop.rs::distribute_tax still follows the Lean-proved shop.castle_tax Aden tax_pct model without sysget_rate deduction); live owned-castle taxed purchase and Aden tribute redirect await d7.castle_siege_full_loop.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.chamberlain_prices_and_siege_hq_hp",
        domain: DomainId::Domain7,
        title: "Chamberlain prices & Siege HQ HP (247/326)",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["c4_endgame_systems::chamberlain_prices_and_siege_hq_hp"],
        gap_reason: "Chamberlain talk routing fixed (no longer shadowed by Seven Signs), live 12252 renders C4 fees (14k not 100k) + Dawn cert link and rejects non-owner func_buy (0x0f+0x25, 0 rows), 56 JSON routes, active.json HQ skills 247/326, NPC 12024 maxHp=158000, and HQ 247/326 (158k/316k) verified; live active-siege HQ spawn and owner func_buy debit await d7.castle_siege_full_loop.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.manor_5pct_seller_fee_and_setting_packets",
        domain: DomainId::Domain7,
        title: "Manor 5% seller fee & setting packets (0xfe:0x1f/0x20)",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["c4_endgame_systems::manor_5pct_seller_fee_and_setting_packets"],
        gap_reason: "0xfe:0x1f/0x20 strictly lord-gated on seed_setting/crop_setting (linked in configure HTML, unit-tested with castle lord; public seed_info/crop_info emit no lord opcodes, live non-lord refusal verified with drained [0x25,0x0f,0x25]) and canonical manor.order_and_trade checks (treasury -(cost+5%), reward_count=10, negative controls) verified; live lord 0xfe:0x1f/0x20, public ExShowSeedInfo/CropInfo 0xfe:0x1c/0x1d, cross-territory sell_crop, and real C4 656 r2_tag capture await d7.manor_full_loop.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.crest_size_alliance_war_stop_multibid_ch_funcs",
        domain: DomainId::Domain7,
        title: "Crest size, alliance war stop, multi-bid & CH funcs",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_endgame_systems::crest_size_alliance_war_stop_multibid_ch_funcs"],
        gap_reason: "Crest cap (3072B in l2-clan-core, game_requests.rs, C4Spec/Clan.lean, and blocking clan.title_and_crest), alliance crest cap (3072B), alliance dissolve guard, war-stop combat-flag guard, and multi-bid guard are fixed and unit-tested; live unseeded TCP E2E for Lv3 crest upload, alliance dissolve/war-stop, and additional CH funcs (teleport/buffs/item/banish) remain pending.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.siege_limits_ally_attacker_14d_cycle_chamberlain",
        domain: DomainId::Domain7,
        title: "Siege limits, ally-attacker guard, 14d cycle & Chamberlain",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["c4_endgame_systems::siege_limits_ally_attacker_14d_cycle_chamberlain"],
        gap_reason: "7-castle catalog, 14d default cycle, 256/255 caps, fail-closed ally-attacker guard, atomic SQLite-first defend/approve (incl. defender_pending persistence and owner Herald approve links), and order-isolated live Herald+Chamberlain refusal checks (0x0f+0x25) verified; live 256-clan cap and allied Lv4-5 owner siege registration await d7.castle_siege_full_loop.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.manor_lockout_price_bounds_prob_reward_type2",
        domain: DomainId::Domain7,
        title: "Manor lockout, price bounds, harvest prob, reward type 2 & rollover reserve",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["c4_endgame_systems::manor_lockout_price_bounds_prob_reward_type2"],
        gap_reason: "6-min lockout (after static arg validation), 0.6x..10x bounds, harvest prob, reward type 2, checked-overflow reserve/refund, floor(90%) harvest=0/1/2 matching C4Spec/Manor.lean, and public crop_info non-leak verified; live 24h rollover cycle and lord order config/sell_crop await d7.manor_full_loop.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.clan_penalties_5d_7d_10d",
        domain: DomainId::Domain7,
        title: "Clan leave/kick (5d), dissolve (7d) & create (10d) penalties",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_endgame_systems::clan_penalties_5d_7d_10d"],
        gap_reason: "Live zero-SQL-write oracle verifies leave(5d, clan=0, cooldown HTML), oust(5d both, cooldown HTML), clean-clan pending dissolve(7d, invite refused with dissolving msg), and leader clanCreateExpiryTime(10d) bounds; live post-7d finalization and post-dissolve 10d create-cooldown refusal require waiting 7 days without SQL writes or a fake clock (covered by epoch unit tests in clan.rs).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d7.clan_level_up_cost_lv0_to_2",
        domain: DomainId::Domain7,
        title: "Clan level-up cost (Lv0->1->2 SP/Adena only; Lv3->5 tracked separately)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::clan_level_up_cost"],
        gap_reason: "",
        temporary_shortcut: None,
    },

    // =========================================================================
    // Domain 8 — Seven Signs, Dimensional Rift, Olympiad, Noblesse, Heroes & Grand Bosses
    // =========================================================================
    C4Contract {
        id: "d8.seven_signs_full_live_cycle",
        domain: DomainId::Domain8,
        title: "Seven Signs full live cycle (Dawn/Dusk, Catacombs/Necropolis, Seal Stones, Festival, Validation, Mammon)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_endgame_systems::seven_signs_full_live_cycle"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.dimensional_rift_full_run",
        domain: DomainId::Domain8,
        title: "Dimensional Rift full party run (fragments, waves, room jumps, Anakazel)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_endgame_systems::dimensional_rift_full_run"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.olympiad_live_1v1_match",
        domain: DomainId::Domain8,
        title: "Olympiad full live 1v1 match (arena teleport, countdown, combat, points, spectator)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_endgame_systems::olympiad_live_1v1_match"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.noblesse_full_live_flow",
        domain: DomainId::Domain8,
        title: "Noblesse full live flow (grant, Tiara, Noblesse Blessing 1323, teleports)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage verifying Noblesse grant, Tiara, Blessing skill 1323 persistence, and Noblesse teleports.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.hero_full_live_flow",
        domain: DomainId::Domain8,
        title: "Hero full live flow (election, aura, Hero skills 395/396/1374..1376, Hero Voice, Infinity weapon)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for Hero election, aura, Hero skills, Hero Voice chat, and Infinity weapon grant.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.grand_epic_bosses_live",
        domain: DomainId::Domain8,
        title: "Grand/Epic Bosses live (Antharas, Valakas, Baium, Queen Ant, Core, Orfen, Zaken)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Zero live E2E coverage for Epic Boss lairs, entrance quests, wake-up, AI, respawn timers, and epic jewel drops.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.grand_boss_catalog_audit",
        domain: DomainId::Domain8,
        title: "Static Grand Boss catalog audit",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::grand_boss_catalog_audit"],
        gap_reason: "Static catalog audit only; no Epic Boss lair or combat tested live.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.ssq_status_response",
        domain: DomainId::Domain8,
        title: "Seven Signs status response smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::ssq_status_response"],
        gap_reason: "Status response smoke only; omits registration, seal stones, festival, and validation.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.olympiad_competition_smoke",
        domain: DomainId::Domain8,
        title: "Olympiad competition refusal smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::olympiad_competition"],
        gap_reason: "Lv10 refusal HTML smoke only; never executes an Olympiad match.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.noblesse_grant_and_status_smoke",
        domain: DomainId::Domain8,
        title: "Noblesse grant & status smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::noblesse_grant_and_status"],
        gap_reason: "Narrow refusal/status smoke only; omits Tiara, Blessing 1323, and Noblesse teleports.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.olympiad_hero_status_smoke",
        domain: DomainId::Domain8,
        title: "Olympiad Hero status smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::olympiad_hero_status"],
        gap_reason: "Refusal/status smoke only; omits Hero election, aura, skills, voice, and Infinity weapons.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.seven_signs_cycle_smoke",
        domain: DomainId::Domain8,
        title: "Seven Signs cycle smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::seven_signs_cycle"],
        gap_reason: "Status smoke only; omits live period transition, Seal Stone turn-in, and Festival.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.rift_passage_access_smoke",
        domain: DomainId::Domain8,
        title: "Dimensional Rift passage refusal smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::rift_passage_access"],
        gap_reason: "Refusal HTML smoke only; never runs a party through Rift rooms or Anakazel.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.seven_signs_dungeon_access_smoke",
        domain: DomainId::Domain8,
        title: "Seven Signs dungeon access smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::seven_signs_dungeon_access"],
        gap_reason: "Access gate smoke only; does not test Catacombs/Necropolis mobs or Mammon.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.seven_signs_priest_blessing_smoke",
        domain: DomainId::Domain8,
        title: "Seven Signs priest blessing smoke",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["clans_economy_endgame::seven_signs_priest_blessing"],
        gap_reason: "Priest dialog smoke only; does not verify full Seven Signs cycle benefits.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.seven_signs_festival_50_50_weighting",
        domain: DomainId::Domain8,
        title: "Seven Signs Festival 50/50 weighting",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_endgame_systems::seven_signs_festival_50_50_weighting"],
        gap_reason: "Zero positive control for Festival points (setting festival points to zero passes).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.olympiad_min5_entry_cleanse_bonus_and_packets",
        domain: DomainId::Domain8,
        title: "Olympiad min-5 queue gate, cleanse, bonus & 0xfe:0x29",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_endgame_systems::olympiad_min5_entry_cleanse_bonus_and_packets"],
        gap_reason: "Omits min-5 queue gate and cleanse; undecoded 3-byte 0xfe 0x29 stub passes.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.seven_signs_rounding_festival_pool_and_ssq_0xf5",
        domain: DomainId::Domain8,
        title: "Seven Signs rounding, festival pool & SSQ status (0xf5)",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_endgame_systems::seven_signs_rounding_festival_pool_and_ssq_0xf5"],
        gap_reason: "Omits festival_pool; zero positive controls at 35% and 10% thresholds (owners all zero passes).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.olympiad_ceil_points_arenas_timings_calendar_spectator",
        domain: DomainId::Domain8,
        title: "Olympiad ceil points, arenas, timings, calendar & spectator",
        status: ContractStatus::StubBypassable,
        linked_checks: &["c4_endgame_systems::olympiad_ceil_points_arenas_timings_calendar_spectator"],
        gap_reason: "Omits 4 of 6 named systems; hardcoded delta=1 passes the (1, 1, 3) case.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d8.seven_signs_record_item",
        domain: DomainId::Domain8,
        title: "Seven Signs record item purchase & inspection",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["clans_economy_endgame::seven_signs_record_item"],
        gap_reason: "",
        temporary_shortcut: None,
    },

    // =========================================================================
    // Domain 9 — Social Protocol & UI
    // =========================================================================
    C4Contract {
        id: "d9.chat_channels_all",
        domain: DomainId::Domain9,
        title: "All chat channels (All, Shout, Trade, Party, Clan, Ally, Whisper, Hero Voice, Command Channel)",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["c4_services_world::chat_channels_all"],
        gap_reason: "Live TCP verifies All/Shout/Trade/Party/Clan/Whisper routing (incl. empty/self/offline whisper), speaker_id checks, range scoping, Ally/CC/Hero negative guards, and flood guard; positive Ally/Command Channel delivery requires Clan Lv5+ proof items (1419/3874/3870) and positive Hero Voice requires an active Olympiad Hero across a 30-day cycle (unobtainable on a fresh unseeded server without SQL writes).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.friend_list",
        domain: DomainId::Domain9,
        title: "Friend List (0x5e-0x61)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::friend_list"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.block_list",
        domain: DomainId::Domain9,
        title: "Block List (0xa0)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::block_list"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.evaluate_recommend",
        domain: DomainId::Domain9,
        title: "Evaluate / Recommend (0xb9)",
        status: ContractStatus::SmokeOnly,
        linked_checks: &["c4_services_world::evaluate_recommend"],
        gap_reason: "Live TCP verifies Recommend(0xb9) + ActionUse(0x28), Lv1/9/10/20/40 tiers, invalid/self/duplicate/exhausted guards, UserInfo/CharInfo actor-filtered updates, and relog persistence; UTC day+1 reset/decay requires +24h clock jump and 255 TargetFull cap requires 255 distinct same-day characters (both unit-tested on WorldStore).",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.petitions_gm",
        domain: DomainId::Domain9,
        title: "Petitions & GM queue (0x7f-0x81)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::petitions_gm"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.social_emotes",
        domain: DomainId::Domain9,
        title: "Social emotes (0x1b)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::social_emotes"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.walk_run_toggle",
        domain: DomainId::Domain9,
        title: "Walk / Run toggle",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::walk_run_toggle"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.community_board",
        domain: DomainId::Domain9,
        title: "Community Board (0x57)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::community_board"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.shortcut_execution",
        domain: DomainId::Domain9,
        title: "Shortcut execution (item, skill & macro shortcuts)",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::shortcut_execution"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.macro_overwrite_and_cap_48",
        domain: DomainId::Domain9,
        title: "Macro overwrite & 48-macro cap",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["c4_services_world::macro_overwrite_and_cap_48"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.shortcut_invalid_slot_rejected",
        domain: DomainId::Domain9,
        title: "Shortcut invalid slot/kind/id/skill refusal & live execution",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::shortcut_invalid_slot_rejected", "c4_services_world::shortcut_execution"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.shortcut_register",
        domain: DomainId::Domain9,
        title: "Shortcut register, overwrite & item/skill/macro execution",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::shortcut_register", "c4_services_world::shortcut_execution"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.shortcut_relog_persist",
        domain: DomainId::Domain9,
        title: "Shortcut relog persistence & live execution",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::shortcut_relog_persist", "c4_services_world::shortcut_execution"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.cleanup_persisted",
        domain: DomainId::Domain9,
        title: "Shortcut/macro cleanup, cascade delete & 48-cap persistence",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::cleanup_persisted", "c4_services_world::shortcut_execution", "c4_services_world::macro_overwrite_and_cap_48"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.macro_invalid_rejected",
        domain: DomainId::Domain9,
        title: "Macro invalid input bounds refusal, overwrite & 48-cap",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::macro_invalid_rejected", "c4_services_world::macro_overwrite_and_cap_48"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.macro_create",
        domain: DomainId::Domain9,
        title: "Macro create, in-place overwrite & 48-cap enforcement",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::macro_create", "c4_services_world::macro_overwrite_and_cap_48"],
        gap_reason: "",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d9.macro_relog_persist",
        domain: DomainId::Domain9,
        title: "Macro 48-cap relog persistence & live command execution",
        status: ContractStatus::VerifiedE2eGreen,
        linked_checks: &["lobby_relog::macro_relog_persist", "c4_services_world::macro_overwrite_and_cap_48"],
        gap_reason: "",
        temporary_shortcut: None,
    },

    // =========================================================================
    // Domain 10 — JS Debt Elimination & Formal Closure
    // =========================================================================
    C4Contract {
        id: "d10.eliminate_js_mjs_debt",
        domain: DomainId::Domain10,
        title: "Eliminate all remaining non-launcher, non-browser-UI JS/MJS scripts (target: 0)",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Dynamic JS-debt scan still reports remaining JS/MJS scripts outside launcher, browser UI, and independent vector generators.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d10.formal_refinement_and_aeneas_strict",
        domain: DomainId::Domain10,
        title: "Enforce Lean c4-refinement and Aeneas proofs in --strict",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "Wired into --strict (lean-c4-refinement + 8 lean-aeneas-* cores via verification/check-proofs.sh); all 10 Lean projects pass with standard axioms only, but Charon extraction drift (verification/aeneas/verify.sh) requires Rust nightly and full --strict (with Kani/TLA+) has not yet run green.",
        temporary_shortcut: None,
    },
    C4Contract {
        id: "d10.conformance_63_remaining_rules",
        domain: DomainId::Domain10,
        title: "Close all 63 unsupported/not-executed C4 conformance rules",
        status: ContractStatus::Blind,
        linked_checks: &[],
        gap_reason: "63 conformance rules remain unsupported or not-executed and outside blocking-rules.json.",
        temporary_shortcut: None,
    },
];

/// Dynamically lists every `.js`/`.mjs`/`.cjs` file under `repo_root` outside
/// the justified allowlist (`launcher/**`, `src/WorldObserver/public/**`,
/// `verification/**/gen-*vectors*.mjs`, plus `.git`/`node_modules`/`target`/`tmp`/caches).
/// Never follows symlinks.
pub fn scan_remaining_js_debt(repo_root: &Path) -> Result<Vec<String>, String> {
    if !repo_root.is_dir() {
        return Err(format!("Repository root not found: {}", repo_root.display()));
    }
    let mut found = Vec::new();
    let mut stack = vec![repo_root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("Failed reading directory {}: {e}", dir.display()))?;
        for entry_res in entries {
            let entry = entry_res
                .map_err(|e| format!("Failed reading entry in {}: {e}", dir.display()))?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(|e| format!("Failed stating {}: {e}", path.display()))?;
            let ftype = meta.file_type();
            if ftype.is_symlink() {
                continue;
            }
            if ftype.is_dir() {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if matches!(
                    name,
                    ".git" | ".lake" | "node_modules" | "target" | "tmp" | ".cache" | ".shared-target"
                ) {
                    continue;
                }
                stack.push(path);
                continue;
            }
            if !ftype.is_file() {
                continue;
            }
            let ext_is_js = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "js" | "mjs" | "cjs"));
            if !ext_is_js {
                continue;
            }
            let rel = path
                .strip_prefix(repo_root)
                .map_err(|e| format!("Failed relativizing {}: {e}", path.display()))?
                .to_string_lossy()
                .replace('\\', "/");
            if is_allowlisted_js_path(&rel) {
                continue;
            }
            found.push(rel);
        }
    }
    found.sort();
    Ok(found)
}

fn is_allowlisted_js_path(rel: &str) -> bool {
    if rel.starts_with("launcher/") || rel.starts_with("src/WorldObserver/public/") {
        return true;
    }
    if rel.starts_with("verification/") {
        let base = rel.rsplit('/').next().unwrap_or(rel);
        if base.starts_with("gen-") && base.contains("vectors") && base.ends_with(".mjs") {
            return true;
        }
    }
    false
}

fn extract_module_check_literals(src: &str) -> BTreeSet<String> {
    const MODULES: &[&str] = &[
        "lobby_relog",
        "town_npcs",
        "combat_ai_pets",
        "clans_economy_endgame",
        "c4_services_world",
        "c4_combat_skills",
        "c4_party_pets_ai",
        "c4_endgame_systems",
    ];
    let lexed = crate::ci_guard::lex_rust_source(src);
    let non_prod = crate::ci_guard::find_non_prod_line_ranges(&lexed.scrubbed);
    let mut ids = BTreeSet::new();
    for s in lexed.strings {
        if non_prod
            .iter()
            .any(|&(start, end)| s.line >= start && s.line <= end)
        {
            continue;
        }
        let Some((module, check)) = s.value.split_once("::") else {
            continue;
        };
        if !MODULES.contains(&module)
            || check.is_empty()
            || !check.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            continue;
        }
        ids.insert(s.value);
    }
    ids
}

/// Validates structural invariants, exact 202/202 check bijection, and (when
/// `repo_root` contains `crates/l2-base-c4-verifier/src/oracles/`) exact
/// correspondence with all oracle source literals on disk.
pub fn validate_c4_map(repo_root: Option<&Path>) -> Result<(), String> {
    if ALL_ORACLE_CHECK_IDS.len() != 202 {
        return Err(format!(
            "ALL_ORACLE_CHECK_IDS must have 202 entries, found {}",
            ALL_ORACLE_CHECK_IDS.len()
        ));
    }
    if HARNESS_INFRA_CHECK_IDS.len() != 4 {
        return Err(format!(
            "HARNESS_INFRA_CHECK_IDS must have 4 entries, found {}",
            HARNESS_INFRA_CHECK_IDS.len()
        ));
    }

    let mut all_checks = BTreeSet::new();
    for &id in ALL_ORACLE_CHECK_IDS {
        if !all_checks.insert(id) {
            return Err(format!("Duplicate check ID in ALL_ORACLE_CHECK_IDS: '{id}'"));
        }
    }

    let mut harness_checks = BTreeSet::new();
    for &id in HARNESS_INFRA_CHECK_IDS {
        if !all_checks.contains(id) {
            return Err(format!(
                "HARNESS_INFRA_CHECK_IDS entry '{id}' missing from ALL_ORACLE_CHECK_IDS"
            ));
        }
        if !harness_checks.insert(id) {
            return Err(format!("Duplicate check ID in HARNESS_INFRA_CHECK_IDS: '{id}'"));
        }
    }

    let mut guard_checks = BTreeSet::new();
    for &id in FAIL_ONLY_HARNESS_GUARD_IDS {
        if !guard_checks.insert(id) {
            return Err(format!(
                "Duplicate check ID in FAIL_ONLY_HARNESS_GUARD_IDS: '{id}'"
            ));
        }
        if all_checks.contains(id) {
            return Err(format!(
                "Check ID '{id}' appears in both ALL_ORACLE_CHECK_IDS and FAIL_ONLY_HARNESS_GUARD_IDS"
            ));
        }
    }

    let mut contract_ids = BTreeSet::new();
    let mut domains_seen = BTreeSet::new();
    let mut mapped_checks = BTreeSet::new();

    for c in C4_CONTRACTS {
        let expected_prefix = format!("d{}.", c.domain.number());
        if !c.id.starts_with(&expected_prefix) {
            return Err(format!(
                "Contract '{}' must start with domain prefix '{expected_prefix}'",
                c.id
            ));
        }
        if !contract_ids.insert(c.id) {
            return Err(format!("Duplicate contract ID: '{}'", c.id));
        }
        if c.title.trim().is_empty() {
            return Err(format!("Contract '{}' has empty title", c.id));
        }
        domains_seen.insert(c.domain);

        match c.status {
            ContractStatus::VerifiedE2eGreen => {
                if c.linked_checks.is_empty() {
                    return Err(format!(
                        "VerifiedE2eGreen contract '{}' must have non-empty linked_checks",
                        c.id
                    ));
                }
                if !c.gap_reason.is_empty() {
                    return Err(format!(
                        "VerifiedE2eGreen contract '{}' must have empty gap_reason",
                        c.id
                    ));
                }
            }
            ContractStatus::Blind => {
                if !c.linked_checks.is_empty() {
                    return Err(format!(
                        "Blind contract '{}' must have empty linked_checks",
                        c.id
                    ));
                }
                if c.gap_reason.trim().is_empty() {
                    return Err(format!(
                        "Blind contract '{}' must have non-empty gap_reason",
                        c.id
                    ));
                }
            }
            ContractStatus::OracleReadyRed
            | ContractStatus::StubBypassable
            | ContractStatus::SmokeOnly => {
                if c.linked_checks.is_empty() {
                    return Err(format!(
                        "{:?} contract '{}' must have non-empty linked_checks",
                        c.status, c.id
                    ));
                }
                if c.gap_reason.trim().is_empty() {
                    return Err(format!(
                        "{:?} contract '{}' must have non-empty gap_reason",
                        c.status, c.id
                    ));
                }
            }
        }

        let mut local_seen = BTreeSet::new();
        for &chk in c.linked_checks {
            if !local_seen.insert(chk) {
                return Err(format!(
                    "Contract '{}' lists duplicate linked check '{chk}'",
                    c.id
                ));
            }
            if !all_checks.contains(chk) {
                return Err(format!(
                    "Contract '{}' links unknown check ID '{chk}'",
                    c.id
                ));
            }
            if harness_checks.contains(chk) {
                return Err(format!(
                    "Contract '{}' must not link harness infra check '{chk}'",
                    c.id
                ));
            }
            mapped_checks.insert(chk);
        }
    }

    for dom in DomainId::ALL {
        if !domains_seen.contains(&dom) {
            return Err(format!("Domain {} ({}) has zero contracts", dom.number(), dom.slug()));
        }
    }

    let expected_mapped: BTreeSet<&str> = all_checks
        .difference(&harness_checks)
        .copied()
        .collect();
    if mapped_checks != expected_mapped {
        let missing: Vec<&str> = expected_mapped.difference(&mapped_checks).copied().collect();
        let extra: Vec<&str> = mapped_checks.difference(&expected_mapped).copied().collect();
        return Err(format!(
            "Check bijection mismatch: missing={missing:?}, extra={extra:?}"
        ));
    }

    if let Some(root) = repo_root {
        let oracles_dir = root
            .join("crates")
            .join("l2-base-c4-verifier")
            .join("src")
            .join("oracles");
        if oracles_dir.is_dir() {
            const SOURCE_FILES: &[&str] = &[
                "lobby_relog.rs",
                "town_npcs.rs",
                "world_npc_sweep.rs",
                "combat_ai_pets.rs",
                "clans_economy_endgame.rs",
                "c4_services_world.rs",
                "c4_combat_skills.rs",
                "c4_skills_buffs_ext.rs",
                "c4_party_pets_ai.rs",
                "c4_endgame_systems.rs",
            ];
            let mut src_ids = BTreeSet::new();
            for fname in SOURCE_FILES {
                let path = oracles_dir.join(fname);
                let text = fs::read_to_string(&path)
                    .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
                src_ids.extend(extract_module_check_literals(&text));
            }
            let known_ids: BTreeSet<String> = all_checks
                .iter()
                .chain(guard_checks.iter())
                .map(|s| (*s).to_string())
                .collect();
            let missing_in_map: Vec<&String> = src_ids.difference(&known_ids).collect();
            let missing_in_src: Vec<&&str> = all_checks
                .iter()
                .filter(|id| !src_ids.contains(**id))
                .collect();
            if !missing_in_map.is_empty() || !missing_in_src.is_empty() {
                return Err(format!(
                    "Oracle source bijection failed: unmapped_in_source={missing_in_map:?}, missing_in_source={missing_in_src:?}"
                ));
            }
        }
        let map_src_path = root
            .join("crates")
            .join("l2-base-c4-verifier")
            .join("src")
            .join("c4_map.rs");
        if map_src_path.is_file() {
            let map_src = fs::read_to_string(&map_src_path)
                .map_err(|e| format!("Failed reading {}: {e}", map_src_path.display()))?;
            let header: String = map_src.lines().take(12).collect::<Vec<_>>().join("\n");
            let total = ALL_ORACLE_CHECK_IDS.len();
            let domain_total = total.saturating_sub(HARNESS_INFRA_CHECK_IDS.len());
            let expected_all = format!("maps all {total}");
            let expected_dom = format!("({domain_total} domain checks");
            if !header.contains(&expected_all) || !header.contains(&expected_dom) {
                return Err(format!(
                    "c4_map.rs header doc drift: expected '{expected_all}' and '{expected_dom}' in module doc comment"
                ));
            }
        }
    }

    Ok(())
}

fn readiness_pct(green: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        ((green as f64) * 1000.0 / (total as f64)).round() / 10.0
    }
}

/// Builds the full 11-domain completeness summary (including dynamic JS-debt scan).
pub fn build_completeness_map_summary(repo_root: &Path) -> CompletenessMapSummary {
    let (remaining_js_scripts, js_scan_error) = match scan_remaining_js_debt(repo_root) {
        Ok(list) => (list, None),
        Err(err) => (Vec::new(), Some(err)),
    };
    let remaining_js_scripts_count = remaining_js_scripts.len();

    let mut per_domain: BTreeMap<DomainId, [usize; 5]> = BTreeMap::new();
    for dom in DomainId::ALL {
        per_domain.insert(dom, [0; 5]);
    }
    let mut mapped_set = BTreeSet::new();
    for c in C4_CONTRACTS {
        let counts = per_domain.entry(c.domain).or_insert([0; 5]);
        match c.status {
            ContractStatus::VerifiedE2eGreen => counts[0] += 1,
            ContractStatus::OracleReadyRed => counts[1] += 1,
            ContractStatus::StubBypassable => counts[2] += 1,
            ContractStatus::SmokeOnly => counts[3] += 1,
            ContractStatus::Blind => counts[4] += 1,
        }
        for &chk in c.linked_checks {
            mapped_set.insert(chk);
        }
    }

    let mut domains = Vec::with_capacity(DomainId::ALL.len());
    let mut verified_e2e_green = 0usize;
    let mut oracle_ready_red = 0usize;
    let mut stub_bypassable = 0usize;
    let mut smoke_only = 0usize;
    let mut blind = 0usize;

    for dom in DomainId::ALL {
        let [g, r, sb, sm, b] = per_domain.get(&dom).copied().unwrap_or([0; 5]);
        let dom_total = g + r + sb + sm + b;
        verified_e2e_green += g;
        oracle_ready_red += r;
        stub_bypassable += sb;
        smoke_only += sm;
        blind += b;
        domains.push(DomainSummary {
            domain: dom.number(),
            slug: dom.slug().to_string(),
            title: dom.title().to_string(),
            total_contracts: dom_total,
            verified_e2e_green: g,
            oracle_ready_red: r,
            stub_bypassable: sb,
            smoke_only: sm,
            blind: b,
            e2e_readiness_pct: readiness_pct(g, dom_total),
        });
    }

    let total_contracts = verified_e2e_green + oracle_ready_red + stub_bypassable + smoke_only + blind;
    let c4_parity_complete = total_contracts > 0
        && oracle_ready_red == 0
        && stub_bypassable == 0
        && smoke_only == 0
        && blind == 0
        && remaining_js_scripts_count == 0
        && js_scan_error.is_none();

    CompletenessMapSummary {
        total_contracts,
        verified_e2e_green,
        oracle_ready_red,
        stub_bypassable,
        smoke_only,
        blind,
        harness_infra_checks: HARNESS_INFRA_CHECK_IDS.len(),
        mapped_oracle_checks: mapped_set.len() + HARNESS_INFRA_CHECK_IDS.len(),
        e2e_readiness_pct: readiness_pct(verified_e2e_green, total_contracts),
        c4_parity_complete,
        remaining_js_scripts_count,
        remaining_js_scripts,
        js_scan_error,
        domains,
    }
}

/// Builds a `--map` report, optionally filtered to one domain (`0..=10`).
pub fn build_completeness_map_report(
    repo_root: &Path,
    domain_filter: Option<DomainId>,
) -> CompletenessMapReport {
    let mut summary = build_completeness_map_summary(repo_root);
    let contracts: Vec<C4ContractView> = C4_CONTRACTS
        .iter()
        .filter(|c| domain_filter.is_none_or(|d| c.domain == d))
        .map(C4ContractView::from)
        .collect();

    if let Some(dom) = domain_filter {
        summary.domains.retain(|d| d.domain == dom.number());
    }

    CompletenessMapReport {
        schema_version: 1,
        domain_filter: domain_filter.map(DomainId::number),
        summary,
        harness_infra_check_ids: HARNESS_INFRA_CHECK_IDS
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        contracts,
    }
}

/// Renders a human-readable completeness map table for `--map`.
pub fn format_completeness_map_human(report: &CompletenessMapReport) -> String {
    let s = &report.summary;
    let mut lines = vec![
        "Layer 1 — Unified Honest C4 (Protocol 656) Completeness Map (0 bots)".to_string(),
        "====================================================================".to_string(),
        format!(
            "Overall C4 Parity Complete: {} | E2E Readiness: {:.1}% ({}/{} contracts VerifiedE2eGreen)",
            s.c4_parity_complete, s.e2e_readiness_pct, s.verified_e2e_green, s.total_contracts
        ),
        format!(
            "Checks Accounted: {}/{} ({} domain + {} harness infra) | JS/MJS Debt: {} file(s)",
            s.mapped_oracle_checks,
            ALL_ORACLE_CHECK_IDS.len(),
            s.mapped_oracle_checks.saturating_sub(s.harness_infra_checks),
            s.harness_infra_checks,
            s.remaining_js_scripts_count
        ),
        String::new(),
        format!(
            "{:<4}  {:<58}  {:>5}  {:>5}  {:>5}  {:>5}  {:>5}  {:>5}  {:>6}",
            "Dom", "Title", "Tot", "Green", "Red", "Stub", "Smoke", "Blind", "E2E%"
        ),
        format!(
            "{}  {}  {}  {}  {}  {}  {}  {}  {}",
            "-".repeat(4),
            "-".repeat(58),
            "-".repeat(5),
            "-".repeat(5),
            "-".repeat(5),
            "-".repeat(5),
            "-".repeat(5),
            "-".repeat(5),
            "-".repeat(6)
        ),
    ];

    for d in &s.domains {
        let short_title = if d.title.chars().count() > 58 {
            let mut t: String = d.title.chars().take(55).collect();
            t.push_str("...");
            t
        } else {
            d.title.to_string()
        };
        lines.push(format!(
            "D{:<3}  {:<58}  {:>5}  {:>5}  {:>5}  {:>5}  {:>5}  {:>5}  {:>5.1}%",
            d.domain,
            short_title,
            d.total_contracts,
            d.verified_e2e_green,
            d.oracle_ready_red,
            d.stub_bypassable,
            d.smoke_only,
            d.blind,
            d.e2e_readiness_pct
        ));
    }

    lines.push(format!(
        "{}  {}  {}  {}  {}  {}  {}  {}  {}",
        "-".repeat(4),
        "-".repeat(58),
        "-".repeat(5),
        "-".repeat(5),
        "-".repeat(5),
        "-".repeat(5),
        "-".repeat(5),
        "-".repeat(5),
        "-".repeat(6)
    ));
    lines.push(format!(
        "{:<4}  {:<58}  {:>5}  {:>5}  {:>5}  {:>5}  {:>5}  {:>5}  {:>5.1}%",
        "ALL",
        "Total across all 11 domains (0..=10)",
        s.total_contracts,
        s.verified_e2e_green,
        s.oracle_ready_red,
        s.stub_bypassable,
        s.smoke_only,
        s.blind,
        s.e2e_readiness_pct
    ));

    if let Some(dom_num) = report.domain_filter {
        lines.push(String::new());
        lines.push(format!("Domain {dom_num} Contracts ({}):", report.contracts.len()));
        for c in &report.contracts {
            let links = if c.linked_checks.is_empty() {
                "-".to_string()
            } else {
                c.linked_checks.join(", ")
            };
            lines.push(format!(
                "  - [{}] {} — {} (checks: {links})",
                c.status.label(),
                c.id,
                c.title
            ));
            if !c.gap_reason.is_empty() {
                lines.push(format!("      gap: {}", c.gap_reason));
            }
            if let Some(shortcut) = &c.temporary_shortcut {
                lines.push(format!("      temporaryShortcut: {shortcut}"));
            }
        }
    }

    if let Some(err) = &s.js_scan_error {
        lines.push(String::new());
        lines.push(format!("Domain 10 JS/MJS Debt Scan ERROR: {err}"));
    } else if report.domain_filter.is_none() || report.domain_filter == Some(10) {
        lines.push(String::new());
        lines.push(format!(
            "Domain 10 Remaining JS/MJS Debt ({} files outside launcher, WorldObserver UI, and vector generators):",
            s.remaining_js_scripts_count
        ));
        for path in &s.remaining_js_scripts {
            lines.push(format!("  - {path}"));
        }
    }

    if report.domain_filter.is_none() {
        lines.push(String::new());
        lines.push(format!(
            "Harness Infrastructure Checks (excluded from gameplay totals, {}):",
            report.harness_infra_check_ids.len()
        ));
        for id in &report.harness_infra_check_ids {
            lines.push(format!("  - {id}"));
        }
    }

    let mut out = lines.join("\n");
    out.push('\n');
    out
}
