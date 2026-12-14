//! Thin Node-API bindings for `l2_clan_core::roster_demand`
//! (`ClanRosterDemand` and `ClanCandidateCapabilities`).

use l2_clan_core::roster_demand;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// Candidate Capabilities (`clan_candidate_cap_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsCapabilitySkillInput {
    pub self_id: f64,
    pub level: f64,
}

#[napi(object)]
pub struct JsClassFamilyInput {
    pub class_id: f64,
    pub role: String,
    pub is_healing_buffer: bool,
    pub craft_tree_level: f64,
    pub spoil_tree_level: f64,
    pub sweep_tree_level: f64,
}

#[napi(object)]
pub struct JsClassFamilies {
    pub tank: Vec<f64>,
    pub damage: Vec<f64>,
    pub healer: Vec<f64>,
    pub main_buffer: Vec<f64>,
    pub healing_buffer: Vec<f64>,
    pub craft: Vec<f64>,
    pub spoil: Vec<f64>,
}

#[napi]
pub fn clan_candidate_cap_is_healing_skill(
    passive: bool,
    skill_type: Option<String>,
    target: Option<String>,
    source_target: Option<String>,
) -> bool {
    roster_demand::is_healing_skill(
        passive,
        skill_type.as_deref(),
        target.as_deref(),
        source_target.as_deref(),
    )
}

#[napi]
pub fn clan_candidate_cap_is_main_buff_skill(
    passive: bool,
    effect_type: Option<String>,
    target: Option<String>,
    source_target: Option<String>,
) -> bool {
    roster_demand::is_main_buff_skill(
        passive,
        effect_type.as_deref(),
        target.as_deref(),
        source_target.as_deref(),
    )
}

#[napi]
pub fn clan_candidate_cap_learned_craft_level(skills: Vec<JsCapabilitySkillInput>) -> f64 {
    let items: Vec<roster_demand::CapabilitySkillInput> = skills
        .into_iter()
        .map(|s| roster_demand::CapabilitySkillInput {
            self_id: s.self_id,
            level: s.level,
        })
        .collect();
    roster_demand::learned_craft_level(&items)
}

#[napi]
pub fn clan_candidate_cap_has_spoil_skills(skills: Vec<JsCapabilitySkillInput>) -> bool {
    let items: Vec<roster_demand::CapabilitySkillInput> = skills
        .into_iter()
        .map(|s| roster_demand::CapabilitySkillInput {
            self_id: s.self_id,
            level: s.level,
        })
        .collect();
    roster_demand::has_spoil_skills(&items)
}

#[napi]
pub fn clan_candidate_cap_eval_spoil(
    has_skills: bool,
    item_id: f64,
    drop_yield_chance: f64,
) -> bool {
    roster_demand::eval_spoil_capability(has_skills, item_id, drop_yield_chance)
}

#[napi]
pub fn clan_candidate_cap_build_class_families(
    entries: Vec<JsClassFamilyInput>,
) -> JsClassFamilies {
    let parsed: Vec<roster_demand::ClassFamilyInput> = entries
        .into_iter()
        .map(|e| roster_demand::ClassFamilyInput {
            class_id: e.class_id,
            role: e.role,
            is_healing_buffer: e.is_healing_buffer,
            craft_tree_level: e.craft_tree_level,
            spoil_tree_level: e.spoil_tree_level,
            sweep_tree_level: e.sweep_tree_level,
        })
        .collect();
    let f = roster_demand::build_class_families(&parsed);
    JsClassFamilies {
        tank: f.tank,
        damage: f.damage,
        healer: f.healer,
        main_buffer: f.main_buffer,
        healing_buffer: f.healing_buffer,
        craft: f.craft,
        spoil: f.spoil,
    }
}

#[napi]
pub fn clan_candidate_cap_select_class_ids(
    families: JsClassFamilies,
    kinds: Vec<String>,
) -> Vec<f64> {
    let f = roster_demand::ClassFamilies {
        tank: families.tank,
        damage: families.damage,
        healer: families.healer,
        main_buffer: families.main_buffer,
        healing_buffer: families.healing_buffer,
        craft: families.craft,
        spoil: families.spoil,
    };
    roster_demand::select_class_ids(&f, &kinds)
}

// ---------------------------------------------------------------------------
// Roster Demand (`clan_roster_demand_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsObjectiveSummary {
    pub reason: Option<String>,
    pub source_kind: Option<String>,
    pub raid_boss: Option<bool>,
    pub controlled_by: Option<String>,
    pub clan_id: Option<f64>,
}

#[napi(object)]
pub struct JsEquippedInstance {
    pub slot: Option<f64>,
    pub enchant: f64,
}

#[napi(object)]
pub struct JsEquippedInventoryItem {
    pub self_id: Option<f64>,
    pub slot: Option<f64>,
    pub enchant: f64,
    pub equipped_count: f64,
    pub equipped_slots: Vec<f64>,
    pub instances: Vec<JsEquippedInstance>,
}

#[napi(object)]
pub struct JsCombatSkillEntry {
    pub self_id: Option<f64>,
    pub level: Option<f64>,
    pub passive: bool,
    pub power: Option<f64>,
}

#[napi(object)]
pub struct JsMemberFingerprintInput {
    pub id: f64,
    pub class_id: f64,
    pub level: f64,
    pub clan_id: f64,
    pub phase: Option<String>,
    pub party_id: Option<String>,
    pub activity: Option<String>,
    pub spot_id: Option<String>,
    pub recruitment_reserved: bool,
    pub player_party_takeover: bool,
    pub clan_hunt_backoffs_json: String,
    pub objective: Option<JsObjectiveSummary>,
    pub equipped_items: Vec<JsEquippedInventoryItem>,
    pub combat_class_id: Option<f64>,
    pub combat_base_json: String,
    pub combat_henna_json: String,
    pub combat_equipment_json: String,
    pub hennas_json: String,
    pub effects_json: String,
    pub skill_source: Option<String>,
    pub skills: Vec<JsCombatSkillEntry>,
    pub simulation_revision: Option<f64>,
}

fn decode_member_fp(m: JsMemberFingerprintInput) -> roster_demand::MemberFingerprintInput {
    roster_demand::MemberFingerprintInput {
        id: m.id,
        class_id: m.class_id,
        level: m.level,
        clan_id: m.clan_id,
        phase: m.phase,
        party_id: m.party_id,
        activity: m.activity,
        spot_id: m.spot_id,
        recruitment_reserved: m.recruitment_reserved,
        player_party_takeover: m.player_party_takeover,
        clan_hunt_backoffs_json: m.clan_hunt_backoffs_json,
        objective: m.objective.map(|o| roster_demand::ObjectiveSummary {
            reason: o.reason,
            source_kind: o.source_kind,
            raid_boss: o.raid_boss,
            controlled_by: o.controlled_by,
            clan_id: o.clan_id,
        }),
        equipped_items: m
            .equipped_items
            .into_iter()
            .map(|item| roster_demand::EquippedInventoryItem {
                self_id: item.self_id,
                slot: item.slot,
                enchant: item.enchant,
                equipped_count: item.equipped_count,
                equipped_slots: item.equipped_slots,
                instances: item
                    .instances
                    .into_iter()
                    .map(|inst| roster_demand::EquippedInstance {
                        slot: inst.slot,
                        enchant: inst.enchant,
                    })
                    .collect(),
            })
            .collect(),
        combat_class_id: m.combat_class_id,
        combat_base_json: m.combat_base_json,
        combat_henna_json: m.combat_henna_json,
        combat_equipment_json: m.combat_equipment_json,
        hennas_json: m.hennas_json,
        effects_json: m.effects_json,
        skill_source: m.skill_source,
        skills: m
            .skills
            .into_iter()
            .map(|s| roster_demand::CombatSkillEntry {
                self_id: s.self_id,
                level: s.level,
                passive: s.passive,
                power: s.power,
            })
            .collect(),
        simulation_revision: m.simulation_revision.unwrap_or(0.0),
    }
}

#[napi(object)]
pub struct JsClanFingerprintInput {
    pub id: f64,
    pub level: f64,
    pub mode: Option<String>,
    pub physical_member_count: f64,
    pub members: Vec<JsMemberFingerprintInput>,
}

fn decode_clan_fp(c: JsClanFingerprintInput) -> roster_demand::ClanFingerprintInput {
    roster_demand::ClanFingerprintInput {
        id: c.id,
        level: c.level,
        mode: c.mode,
        physical_member_count: c.physical_member_count,
        members: c.members.into_iter().map(decode_member_fp).collect(),
    }
}

#[napi(object)]
pub struct JsProofRow {
    pub member_id: f64,
    pub revision: f64,
    pub class_id: f64,
    pub level: f64,
    pub fingerprint: String,
}

#[napi]
pub fn clan_roster_demand_hash_json(serialized: String) -> String {
    roster_demand::hash_json_str(&serialized)
}

#[napi]
pub fn clan_roster_demand_member_fingerprint(member: JsMemberFingerprintInput) -> String {
    roster_demand::member_fingerprint(&decode_member_fp(member))
}

#[napi]
pub fn clan_roster_demand_proof_row(member: JsMemberFingerprintInput) -> JsProofRow {
    let row = roster_demand::proof_row(&decode_member_fp(member));
    JsProofRow {
        member_id: row.member_id,
        revision: row.revision,
        class_id: row.class_id,
        level: row.level,
        fingerprint: row.fingerprint,
    }
}

#[napi]
pub fn clan_roster_demand_own_fingerprint(clan: JsClanFingerprintInput) -> String {
    roster_demand::own_fingerprint(&decode_clan_fp(clan))
}

#[napi]
pub fn clan_roster_demand_own_join_fingerprint(clan: JsClanFingerprintInput) -> String {
    roster_demand::own_join_fingerprint(&decode_clan_fp(clan))
}

#[napi]
pub fn clan_roster_demand_owner_section(
    requested: Option<String>,
    has_goal: bool,
    goal_type: Option<String>,
    goal_status: Option<String>,
) -> String {
    roster_demand::owner_section(
        requested.as_deref(),
        has_goal,
        goal_type.as_deref(),
        goal_status.as_deref(),
    )
    .to_string()
}

#[napi(object)]
pub struct JsSourceSpotInput {
    pub id: Option<String>,
    pub avg_level: Option<f64>,
    pub raid_boss_template_id: Option<f64>,
    pub raid_instance_id: Option<String>,
    pub raid_authority_revision: f64,
    pub raid_world_available: bool,
}

#[napi]
pub fn clan_roster_demand_source_fingerprint(spot: JsSourceSpotInput) -> String {
    roster_demand::source_fingerprint(&roster_demand::SourceSpotInput {
        id: spot.id,
        avg_level: spot.avg_level,
        raid_boss_template_id: spot.raid_boss_template_id,
        raid_instance_id: spot.raid_instance_id,
        raid_authority_revision: spot.raid_authority_revision,
        raid_world_available: spot.raid_world_available,
    })
}

#[napi(object)]
pub struct JsGoalFingerprintInput {
    pub goal_key: Option<String>,
    pub goal_type: Option<String>,
    pub status: Option<String>,
    pub controlled_by: Option<String>,
    pub target_json: String,
    pub plan_kind: Option<String>,
    pub plan_source_id: Option<String>,
    pub economic_requirements_json: String,
    pub assigned_member_ids: Vec<f64>,
}

#[napi]
pub fn clan_roster_demand_goal_fingerprint(goal: Option<JsGoalFingerprintInput>) -> String {
    let parsed = goal.map(|g| roster_demand::GoalFingerprintInput {
        goal_key: g.goal_key,
        goal_type: g.goal_type,
        status: g.status,
        controlled_by: g.controlled_by,
        target_json: g.target_json,
        plan_kind: g.plan_kind,
        plan_source_id: g.plan_source_id,
        economic_requirements_json: g.economic_requirements_json,
        assigned_member_ids: g.assigned_member_ids,
    });
    roster_demand::goal_fingerprint(parsed.as_ref())
}

#[napi(object)]
pub struct JsScanSpotInput {
    pub id: Option<String>,
    pub avg_level: Option<f64>,
    pub raid_boss_template_id: Option<f64>,
}

#[napi]
pub fn clan_roster_demand_scan_sources(spots: Vec<JsScanSpotInput>) -> String {
    let items: Vec<roster_demand::ScanSpotInput> = spots
        .into_iter()
        .map(|s| roster_demand::ScanSpotInput {
            id: s.id,
            avg_level: s.avg_level,
            raid_boss_template_id: s.raid_boss_template_id,
        })
        .collect();
    roster_demand::scan_sources_ordered(&items)
}

#[napi(object)]
pub struct JsScanClanMemberInput {
    pub id: f64,
    pub class_id: f64,
}

#[napi(object)]
pub struct JsScanKeyInput {
    pub clan_id: f64,
    pub clan_level: f64,
    pub mode: Option<String>,
    pub physical_member_count: f64,
    pub members: Vec<JsScanClanMemberInput>,
    pub section: Option<String>,
    pub prev_target_member_id: Option<f64>,
    pub prev_target_item_id: Option<f64>,
    pub sources: Option<String>,
}

#[napi]
pub fn clan_roster_demand_scan_key_for_sources(input: JsScanKeyInput) -> String {
    let members: Vec<roster_demand::ScanClanMemberInput> = input
        .members
        .into_iter()
        .map(|m| roster_demand::ScanClanMemberInput {
            id: m.id,
            class_id: m.class_id,
        })
        .collect();
    roster_demand::scan_key_for_sources(
        input.clan_id,
        input.clan_level,
        input.mode.as_deref(),
        input.physical_member_count,
        &members,
        input.section.as_deref(),
        input.prev_target_member_id,
        input.prev_target_item_id,
        input.sources.as_deref(),
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn clan_roster_demand_scan_key(
    clan_id: f64,
    clan_level: f64,
    mode: Option<String>,
    physical_member_count: f64,
    members: Vec<JsScanClanMemberInput>,
    section: Option<String>,
    prev_target_member_id: Option<f64>,
    prev_target_item_id: Option<f64>,
    spots: Vec<JsScanSpotInput>,
) -> String {
    let spot_items: Vec<roster_demand::ScanSpotInput> = spots
        .into_iter()
        .map(|s| roster_demand::ScanSpotInput {
            id: s.id,
            avg_level: s.avg_level,
            raid_boss_template_id: s.raid_boss_template_id,
        })
        .collect();
    let sources = roster_demand::scan_sources(&spot_items);
    let member_items: Vec<roster_demand::ScanClanMemberInput> = members
        .into_iter()
        .map(|m| roster_demand::ScanClanMemberInput {
            id: m.id,
            class_id: m.class_id,
        })
        .collect();
    roster_demand::scan_key_for_sources(
        clan_id,
        clan_level,
        mode.as_deref(),
        physical_member_count,
        &member_items,
        section.as_deref(),
        prev_target_member_id,
        prev_target_item_id,
        Some(&sources),
    )
}

#[napi(object)]
pub struct JsNeededKindsInput {
    pub has_healing: bool,
    pub has_main_buffers: bool,
    pub has_tanks: bool,
    pub has_damage_fallback: bool,
    pub reason: Option<String>,
}

#[napi]
pub fn clan_roster_demand_needed_kinds(input: JsNeededKindsInput) -> Vec<String> {
    roster_demand::needed_kinds(&roster_demand::NeededKindsInput {
        has_healing: input.has_healing,
        has_main_buffers: input.has_main_buffers,
        has_tanks: input.has_tanks,
        has_damage_fallback: input.has_damage_fallback,
        reason: input.reason,
    })
    .into_iter()
    .map(|s| s.to_string())
    .collect()
}

#[napi(object)]
pub struct JsCraftRecipeCandidate {
    pub recipe_id: f64,
    pub is_dwarven: bool,
}

#[napi(object)]
pub struct JsEconomicRequirementsInput {
    pub strategy: Option<String>,
    pub craft_candidates: Vec<JsCraftRecipeCandidate>,
    pub allowed_recipe_ids: Vec<f64>,
    pub next_kind: Option<String>,
    pub spoil_capable: bool,
    pub next_item_id: f64,
    pub next_npc_id: f64,
    pub next_spot_id: String,
    pub next_spot_level: f64,
}

#[napi(object)]
pub struct JsEconomicRequirement {
    pub kind: String,
    pub recipe_id: Option<f64>,
    pub item_id: Option<f64>,
    pub npc_id: Option<f64>,
    pub spot_id: Option<String>,
    pub spot_level: Option<f64>,
}

#[napi]
pub fn clan_roster_demand_economic_requirements(
    input: JsEconomicRequirementsInput,
) -> Vec<JsEconomicRequirement> {
    let candidates: Vec<roster_demand::CraftRecipeCandidate> = input
        .craft_candidates
        .into_iter()
        .map(|c| roster_demand::CraftRecipeCandidate {
            recipe_id: c.recipe_id,
            is_dwarven: c.is_dwarven,
        })
        .collect();
    roster_demand::build_economic_requirements(
        input.strategy.as_deref(),
        &candidates,
        &input.allowed_recipe_ids,
        input.next_kind.as_deref(),
        input.spoil_capable,
        input.next_item_id,
        input.next_npc_id,
        input.next_spot_id,
        input.next_spot_level,
    )
    .into_iter()
    .map(|r| JsEconomicRequirement {
        kind: r.kind,
        recipe_id: r.recipe_id,
        item_id: r.item_id,
        npc_id: r.npc_id,
        spot_id: r.spot_id,
        spot_level: r.spot_level,
    })
    .collect()
}

#[napi(object)]
pub struct JsEconomicRequestBounds {
    pub min_level: f64,
    pub max_level: f64,
    pub key: String,
}

#[napi]
pub fn clan_roster_demand_economic_request_bounds(
    kind: String,
    craft_start_levels: Vec<f64>,
    npc_level: f64,
    operation_max_target_level_gap: f64,
    requirement_json: String,
) -> JsEconomicRequestBounds {
    let (min_level, max_level, key) = roster_demand::economic_request_bounds(
        &kind,
        &craft_start_levels,
        npc_level,
        operation_max_target_level_gap,
        &requirement_json,
    );
    JsEconomicRequestBounds {
        min_level,
        max_level,
        key,
    }
}

#[napi(object)]
pub struct JsSpoilRequirementFilterRow {
    pub kind: String,
    pub npc_id: f64,
    pub item_id: f64,
    pub spot_id: Option<String>,
}

#[napi(object)]
pub struct JsOwnedSpoilFilterInput {
    pub member_eligible: bool,
    pub has_plan: bool,
    pub plan_next_npc_id: f64,
    pub plan_next_item_id: f64,
    pub plan_next_spot_id: Option<String>,
    pub requirements: Vec<JsSpoilRequirementFilterRow>,
}

#[napi]
pub fn clan_roster_demand_owned_spoil_indices(input: JsOwnedSpoilFilterInput) -> Vec<u32> {
    let reqs: Vec<roster_demand::SpoilRequirementFilterRow> = input
        .requirements
        .into_iter()
        .map(|r| roster_demand::SpoilRequirementFilterRow {
            kind: r.kind,
            npc_id: r.npc_id,
            item_id: r.item_id,
            spot_id: r.spot_id,
        })
        .collect();
    roster_demand::owned_spoil_candidate_indices(
        input.member_eligible,
        input.has_plan,
        input.plan_next_npc_id,
        input.plan_next_item_id,
        input.plan_next_spot_id.as_deref(),
        &reqs,
    )
}

#[napi(object)]
pub struct JsKnownRecipePair {
    pub character_id: f64,
    pub recipe_id: f64,
}

#[napi(object)]
pub struct JsCrafterSelection {
    pub index: u32,
    pub learned: bool,
}

#[napi]
pub fn clan_roster_demand_select_crafter(
    eligible_ids: Vec<f64>,
    known_pairs: Vec<JsKnownRecipePair>,
    recipe_id: f64,
) -> Option<JsCrafterSelection> {
    let pairs: Vec<(f64, f64)> = known_pairs
        .into_iter()
        .map(|p| (p.character_id, p.recipe_id))
        .collect();
    roster_demand::select_crafter_index(&eligible_ids, &pairs, recipe_id).map(|(index, learned)| {
        JsCrafterSelection { index, learned }
    })
}

#[napi(object)]
pub struct JsKnowledgeTriple {
    pub provider_id: f64,
    pub recipe_id: f64,
    pub known: bool,
}

#[napi]
pub fn clan_roster_demand_economic_knowledge_hash(entries: Vec<JsKnowledgeTriple>) -> String {
    let triples: Vec<(f64, f64, bool)> = entries
        .into_iter()
        .map(|e| (e.provider_id, e.recipe_id, e.known))
        .collect();
    roster_demand::economic_knowledge_hash(&triples)
}

#[napi(object)]
pub struct JsSpoilFingerprintRow {
    pub spot_id: Option<String>,
    pub spot_level: Option<f64>,
    pub npc_id: Option<f64>,
    pub npc_level: Option<f64>,
    pub item_id: Option<f64>,
    pub spoils_json: String,
}

#[napi]
pub fn clan_roster_demand_economic_fingerprint(
    recipes_json: Vec<String>,
    spoil_rows: Vec<JsSpoilFingerprintRow>,
) -> String {
    let rows: Vec<roster_demand::SpoilFingerprintRow> = spoil_rows
        .into_iter()
        .map(|r| roster_demand::SpoilFingerprintRow {
            spot_id: r.spot_id,
            spot_level: r.spot_level,
            npc_id: r.npc_id,
            npc_level: r.npc_level,
            item_id: r.item_id,
            spoils_json: r.spoils_json,
        })
        .collect();
    roster_demand::economic_fingerprint(&recipes_json, &rows)
}

#[napi(object)]
pub struct JsEconomicSourceRowCheck {
    pub kind: String,
    pub recipe_exists: bool,
    pub spot_level: f64,
    pub current_spot_avg_level: f64,
    pub reward_selected_at_spot: bool,
    pub drop_yield_chance: f64,
}

#[napi]
pub fn clan_roster_demand_economic_source_current(
    expected_fingerprint: Option<String>,
    recipes_json: Vec<String>,
    spoil_rows: Vec<JsSpoilFingerprintRow>,
    checks: Vec<JsEconomicSourceRowCheck>,
) -> bool {
    let rows: Vec<roster_demand::SpoilFingerprintRow> = spoil_rows
        .into_iter()
        .map(|r| roster_demand::SpoilFingerprintRow {
            spot_id: r.spot_id,
            spot_level: r.spot_level,
            npc_id: r.npc_id,
            npc_level: r.npc_level,
            item_id: r.item_id,
            spoils_json: r.spoils_json,
        })
        .collect();
    let computed = roster_demand::economic_fingerprint(&recipes_json, &rows);
    let parsed_checks: Vec<roster_demand::EconomicSourceRowCheck> = checks
        .into_iter()
        .map(|c| roster_demand::EconomicSourceRowCheck {
            kind: c.kind,
            recipe_exists: c.recipe_exists,
            spot_level: c.spot_level,
            current_spot_avg_level: c.current_spot_avg_level,
            reward_selected_at_spot: c.reward_selected_at_spot,
            drop_yield_chance: c.drop_yield_chance,
        })
        .collect();
    roster_demand::is_economic_source_current(
        expected_fingerprint.as_deref(),
        &computed,
        &parsed_checks,
    )
}

#[napi(object)]
pub struct JsOwnAvailabilityInput {
    pub phase: Option<String>,
    pub recruitment_reserved: bool,
    pub trade_meeting: bool,
    pub player_party_takeover: bool,
    pub party_id: Option<String>,
    pub objective_clan_id: Option<f64>,
}

#[napi]
pub fn clan_roster_demand_own_available_indices(
    clan_id: f64,
    members: Vec<JsOwnAvailabilityInput>,
) -> Vec<u32> {
    let items: Vec<roster_demand::OwnAvailabilityInput> = members
        .into_iter()
        .map(|m| roster_demand::OwnAvailabilityInput {
            phase: m.phase,
            recruitment_reserved: m.recruitment_reserved,
            trade_meeting: m.trade_meeting,
            player_party_takeover: m.player_party_takeover,
            party_id: m.party_id,
            objective_clan_id: m.objective_clan_id,
        })
        .collect();
    roster_demand::own_available_indices(clan_id, &items)
}

#[napi(object)]
pub struct JsBuildEconomicTeamInput {
    pub clan: JsClanFingerprintInput,
    pub own_ids: Vec<f64>,
    pub provider_ids: Vec<f64>,
    pub has_spoil_req: bool,
    pub own_has_spoil_capable: bool,
    pub first_capable_spoil_prospect_id: Option<f64>,
    pub raid_prospective_ids: Vec<f64>,
    pub raid_row_ids: Vec<f64>,
    pub prospect_ids: Vec<f64>,
    pub prospect_any_req_capable: Vec<bool>,
    pub raid_needed_kinds: Vec<String>,
    pub selected_req_kinds: Vec<String>,
}

#[napi(object)]
pub struct JsBuildEconomicTeamResult {
    pub prospective_ids: Vec<f64>,
    pub retained_prospects: Vec<f64>,
    pub row_indices: Vec<u32>,
    pub own_fingerprint: String,
    pub own_join_fingerprint: String,
    pub needed_kinds: Vec<String>,
    pub deficit_count: u32,
}

#[napi]
pub fn clan_roster_demand_build_economic_team(
    input: JsBuildEconomicTeamInput,
) -> Option<JsBuildEconomicTeamResult> {
    let clan = decode_clan_fp(input.clan);
    roster_demand::build_economic_team(
        &clan,
        &input.own_ids,
        &input.provider_ids,
        input.has_spoil_req,
        input.own_has_spoil_capable,
        input.first_capable_spoil_prospect_id,
        &input.raid_prospective_ids,
        &input.raid_row_ids,
        &input.prospect_ids,
        &input.prospect_any_req_capable,
        &input.raid_needed_kinds,
        &input.selected_req_kinds,
    )
    .map(|res| JsBuildEconomicTeamResult {
        prospective_ids: res.prospective_ids,
        retained_prospects: res.retained_prospects,
        row_indices: res
            .row_indices
            .into_iter()
            .filter_map(|i| u32::try_from(i).ok())
            .collect(),
        own_fingerprint: res.own_fingerprint,
        own_join_fingerprint: res.own_join_fingerprint,
        needed_kinds: res.needed_kinds,
        deficit_count: res.deficit_count,
    })
}

#[napi]
pub fn clan_roster_demand_retained_economic_prospects(
    prospect_ids: Vec<f64>,
    capable_flat: Vec<bool>,
    req_count: u32,
    raid_ids: Vec<f64>,
) -> Vec<f64> {
    roster_demand::retained_economic_prospects(
        &prospect_ids,
        &capable_flat,
        req_count as usize,
        &raid_ids,
    )
}

#[napi(object)]
pub struct JsPrepareMemberMeta {
    pub id: f64,
    pub recruitment_reserved: bool,
    pub trade_meeting: bool,
    pub player_party_takeover: bool,
}

#[napi(object)]
pub struct JsPrepareProspectMeta {
    pub id: f64,
    pub clan_id: f64,
    pub capable: bool,
}

#[napi(object)]
pub struct JsPrepareSpotMeta {
    pub raid_boss: bool,
    pub raid_world_available: bool,
}

#[napi(object)]
pub struct JsPreparePreflightResult {
    pub bail_early: bool,
    pub free_slots: u32,
    pub available_member_indices: Vec<u32>,
    pub pool_prospect_indices: Vec<u32>,
    pub eligible_spot_indices: Vec<u32>,
}

#[napi]
pub fn clan_roster_demand_prepare_preflight(
    clan_level: f64,
    physical_member_count: f64,
    members: Vec<JsPrepareMemberMeta>,
    prospects: Vec<JsPrepareProspectMeta>,
    spots: Vec<JsPrepareSpotMeta>,
) -> JsPreparePreflightResult {
    let mems: Vec<roster_demand::PrepareMemberMeta> = members
        .into_iter()
        .map(|m| roster_demand::PrepareMemberMeta {
            id: m.id,
            recruitment_reserved: m.recruitment_reserved,
            trade_meeting: m.trade_meeting,
            player_party_takeover: m.player_party_takeover,
        })
        .collect();
    let pros: Vec<roster_demand::PrepareProspectMeta> = prospects
        .into_iter()
        .map(|p| roster_demand::PrepareProspectMeta {
            id: p.id,
            clan_id: p.clan_id,
            capable: p.capable,
        })
        .collect();
    let sps: Vec<roster_demand::PrepareSpotMeta> = spots
        .into_iter()
        .map(|s| roster_demand::PrepareSpotMeta {
            raid_boss: s.raid_boss,
            raid_world_available: s.raid_world_available,
        })
        .collect();
    let res = roster_demand::prepare_preflight(
        clan_level,
        physical_member_count,
        &mems,
        &pros,
        &sps,
    );
    JsPreparePreflightResult {
        bail_early: res.bail_early,
        free_slots: res.free_slots,
        available_member_indices: res.available_member_indices,
        pool_prospect_indices: res.pool_prospect_indices,
        eligible_spot_indices: res.eligible_spot_indices,
    }
}

#[napi(object)]
pub struct JsPrepareSelectProspectsResult {
    pub selected_indices: Vec<u32>,
    pub any_non_own: bool,
}

#[napi]
pub fn clan_roster_demand_prepare_select_prospects(
    own_ids: Vec<f64>,
    eligible_ids: Vec<f64>,
    free_slots: u32,
) -> JsPrepareSelectProspectsResult {
    let (selected_indices, any_non_own) =
        roster_demand::prepare_select_prospect_indices(&own_ids, &eligible_ids, free_slots);
    JsPrepareSelectProspectsResult {
        selected_indices,
        any_non_own,
    }
}

#[napi(object)]
pub struct JsPrepareRequestSpotInput {
    pub avg_level: f64,
    pub max_level: f64,
    pub needed_kinds: Vec<String>,
}

#[napi(object)]
pub struct JsPreparedRequest {
    pub kind: String,
    pub kinds: Vec<String>,
    pub min_level: f64,
    pub max_level: f64,
}

#[napi]
pub fn clan_roster_demand_prepare_aggregate_requests(
    spots: Vec<JsPrepareRequestSpotInput>,
) -> Vec<JsPreparedRequest> {
    let items: Vec<roster_demand::PrepareRequestSpotInput> = spots
        .into_iter()
        .map(|s| roster_demand::PrepareRequestSpotInput {
            avg_level: s.avg_level,
            max_level: s.max_level,
            needed_kinds: s.needed_kinds,
        })
        .collect();
    roster_demand::prepare_aggregate_requests(&items)
        .into_iter()
        .map(|r| JsPreparedRequest {
            kind: r.kind,
            kinds: r.kinds,
            min_level: r.min_level,
            max_level: r.max_level,
        })
        .collect()
}

#[napi(object)]
pub struct JsDemandProofRowInput {
    pub id: f64,
    pub class_id: f64,
    pub level: f64,
    pub fingerprint: Option<String>,
}

#[napi(object)]
pub struct JsBuildDemandMetaInput {
    pub economic: bool,
    pub clan_id: f64,
    pub section: Option<String>,
    pub goal_key: Option<String>,
    pub source_json: String,
    pub source_fingerprint: Option<String>,
    pub source_avg_level: f64,
    pub max_level: f64,
    pub rows: Vec<JsDemandProofRowInput>,
    pub req_min_levels: Vec<f64>,
    pub req_class_ids: Vec<f64>,
    pub needed_kinds: Vec<String>,
    pub prospective_roles: Vec<String>,
    pub requirements_json: String,
    pub member_ids: Vec<f64>,
    pub core_member_ids: Option<Vec<f64>>,
    pub uncharged_helper_ids: Option<Vec<f64>>,
}

#[napi(object)]
pub struct JsBuildDemandMetaResult {
    pub generation: String,
    pub min_level: f64,
    pub max_level: f64,
    pub needed_kinds: Vec<String>,
    pub class_ids: Option<Vec<f64>>,
}

#[napi]
pub fn clan_roster_demand_build_demand_meta(
    input: JsBuildDemandMetaInput,
) -> JsBuildDemandMetaResult {
    let rows: Vec<roster_demand::DemandProofRowInput> = input
        .rows
        .iter()
        .map(|r| roster_demand::DemandProofRowInput {
            id: r.id,
            class_id: r.class_id,
            level: r.level,
            fingerprint: r.fingerprint.clone(),
        })
        .collect();
    if input.economic {
        let generation = roster_demand::build_demand_economic_generation(
            input.clan_id,
            input.section.as_deref(),
            input.goal_key.as_deref(),
            &input.source_json,
            &rows,
        );
        let row_levels: Vec<f64> = rows.iter().map(|r| r.level).collect();
        let row_class_ids: Vec<f64> = rows.iter().map(|r| r.class_id).collect();
        let (min_level, class_ids) = roster_demand::build_demand_economic_bounds(
            &row_levels,
            &input.req_min_levels,
            &row_class_ids,
            &input.req_class_ids,
        );
        JsBuildDemandMetaResult {
            generation,
            min_level,
            max_level: 100.0,
            needed_kinds: input.needed_kinds,
            class_ids: Some(class_ids),
        }
    } else {
        let generation = roster_demand::build_demand_raid_generation(
            input.clan_id,
            input.section.as_deref(),
            input.goal_key.as_deref(),
            input.source_fingerprint.as_deref(),
            &rows,
            &input.requirements_json,
            &input.member_ids,
            input.core_member_ids.as_deref(),
            input.uncharged_helper_ids.as_deref(),
        );
        let kinds =
            roster_demand::build_demand_raid_kinds(&input.needed_kinds, &input.prospective_roles);
        let min_level = roster_demand::build_demand_raid_min_level(input.source_avg_level);
        JsBuildDemandMetaResult {
            generation,
            min_level,
            max_level: input.max_level,
            needed_kinds: kinds,
            class_ids: None,
        }
    }
}

#[napi]
pub fn clan_roster_demand_is_active_demand(
    has_demand: bool,
    demand_goal_key: Option<String>,
    has_goal: bool,
    goal_key: Option<String>,
    goal_status: Option<String>,
    goal_controlled_by: Option<String>,
) -> bool {
    roster_demand::is_active_demand(
        has_demand,
        demand_goal_key.as_deref(),
        has_goal,
        goal_key.as_deref(),
        goal_status.as_deref(),
        goal_controlled_by.as_deref(),
    )
}

#[napi(object)]
pub struct JsIntakeContextInput {
    pub mode: Option<String>,
    pub has_active_demand: bool,
    pub clan_level: f64,
    pub physical_member_count: f64,
    pub member_count: u32,
    pub own_member_ids: Vec<f64>,
    pub strategy_capability: bool,
    pub candidate_id: f64,
    pub candidate_level: f64,
    pub demand_new_member_ids: Vec<f64>,
    pub demand_min_level: f64,
    pub demand_max_level: f64,
    pub candidate_capable: bool,
}

#[napi(object)]
pub struct JsIntakeContextResult {
    pub contextual_allowed: bool,
    pub role_need: Option<bool>,
    pub growth_need: Option<bool>,
    pub target_member_count: Option<u32>,
}

#[napi]
pub fn clan_roster_demand_intake_context(
    input: JsIntakeContextInput,
) -> Option<JsIntakeContextResult> {
    roster_demand::evaluate_intake_context(
        input.mode.as_deref(),
        input.has_active_demand,
        input.clan_level,
        input.physical_member_count,
        input.member_count as usize,
        &input.own_member_ids,
        input.strategy_capability,
        input.candidate_id,
        input.candidate_level,
        &input.demand_new_member_ids,
        input.demand_min_level,
        input.demand_max_level,
        input.candidate_capable,
    )
    .map(|r| JsIntakeContextResult {
        contextual_allowed: r.contextual_allowed,
        role_need: r.role_need,
        growth_need: r.growth_need,
        target_member_count: r.target_member_count,
    })
}
