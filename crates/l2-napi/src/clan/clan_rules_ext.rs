//! Node-API bindings for `l2_clan_core::clan_rules_ext`.

use l2_clan_core::clan_rules_ext as core;
use napi::bindgen_prelude::Float64Array;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// Shared simple N-API structs
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsIdAmount {
    pub self_id: f64,
    pub amount: f64,
}

#[napi(object)]
pub struct JsIdName {
    pub id: u32,
    pub name: String,
}

// ---------------------------------------------------------------------------
// 1. ClanAllianceRules
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsAllianceNpc {
    pub rodemai: u32,
    pub altar: u32,
    pub athrea: u32,
    pub kalis: u32,
}

#[napi(object)]
pub struct JsAllianceHerb {
    pub npc_id: u32,
    pub item_id: u32,
    pub name: String,
    pub area: String,
}

#[napi(object)]
pub struct JsAlliancePoison {
    pub skill_id: u32,
    pub duration_ms: u32,
    pub damage: u32,
    pub interval_ms: u32,
}

#[napi(object)]
pub struct JsAllianceConstants {
    pub npc: JsAllianceNpc,
    pub herbs: Vec<JsAllianceHerb>,
    pub items: Vec<JsIdName>,
    pub poison: JsAlliancePoison,
    pub chest_locs: Vec<Vec<i32>>,
    pub chest_hp: u32,
    pub drop_chance: f64,
    pub bot_level: u32,
    pub bot_game_minutes: u32,
    pub interaction_radius: u32,
    pub sp_reward: u32,
}

#[napi]
pub fn clan_rules_ext_alliance_constants() -> JsAllianceConstants {
    JsAllianceConstants {
        npc: JsAllianceNpc {
            rodemai: core::ALLIANCE_NPC_RODEMAI,
            altar: core::ALLIANCE_NPC_ALTAR,
            athrea: core::ALLIANCE_NPC_ATHREA,
            kalis: core::ALLIANCE_NPC_KALIS,
        },
        herbs: core::ALLIANCE_HERBS
            .iter()
            .map(|h| JsAllianceHerb {
                npc_id: h.npc_id,
                item_id: h.item_id,
                name: h.name.to_string(),
                area: h.area.to_string(),
            })
            .collect(),
        items: core::ALLIANCE_ITEMS
            .iter()
            .map(|&(id, name)| JsIdName {
                id,
                name: name.to_string(),
            })
            .collect(),
        poison: JsAlliancePoison {
            skill_id: core::ALLIANCE_POISON_SKILL_ID,
            duration_ms: core::ALLIANCE_POISON_DURATION_MS,
            damage: core::ALLIANCE_POISON_DAMAGE,
            interval_ms: core::ALLIANCE_POISON_INTERVAL_MS,
        },
        chest_locs: core::ALLIANCE_CHEST_LOCS
            .iter()
            .map(|loc| loc.to_vec())
            .collect(),
        chest_hp: core::ALLIANCE_CHEST_HP,
        drop_chance: core::ALLIANCE_DROP_CHANCE,
        bot_level: core::ALLIANCE_BOT_LEVEL,
        bot_game_minutes: core::ALLIANCE_BOT_GAME_MINUTES,
        interaction_radius: core::ALLIANCE_INTERACTION_RADIUS,
        sp_reward: core::ALLIANCE_SP_REWARD,
    }
}

#[napi]
pub fn clan_rules_ext_alliance_is_chest(self_id: f64) -> bool {
    core::alliance_is_chest(self_id)
}

#[napi]
pub fn clan_rules_ext_alliance_ritual_complete(pledged: Vec<bool>) -> bool {
    core::alliance_ritual_complete(&pledged)
}

#[napi]
pub fn clan_rules_ext_alliance_chest_winning_types(rolls: Float64Array) -> Vec<u32> {
    core::alliance_chest_winning_types(&rolls)
}

// ---------------------------------------------------------------------------
// 2. ClanWarRules
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsWarConstants {
    pub min_level: u32,
    pub min_members: u32,
    pub max_declarations: u32,
    pub clan_war_privilege: u32,
}

#[napi]
pub fn clan_rules_ext_war_constants() -> JsWarConstants {
    JsWarConstants {
        min_level: core::WAR_MIN_LEVEL,
        min_members: core::WAR_MIN_MEMBERS,
        max_declarations: core::WAR_MAX_DECLARATIONS,
        clan_war_privilege: core::WAR_CLAN_WAR_PRIVILEGE,
    }
}

#[napi]
pub fn clan_rules_ext_war_is_valid_id(value: f64) -> bool {
    core::war_is_valid_id(value)
}

#[napi]
pub fn clan_rules_ext_war_key(from: f64, to: f64) -> String {
    core::war_key(from, to)
}

#[napi]
pub fn clan_rules_ext_war_pair_key(a: f64, b: f64) -> String {
    core::war_pair_key(a, b)
}

#[napi(object)]
pub struct JsWarRelation {
    pub outgoing: bool,
    pub incoming: bool,
    pub mutual: bool,
    pub revision: f64,
    pub status: String,
}

#[napi]
pub fn clan_rules_ext_war_relation(
    sent: bool,
    out_rev: f64,
    received: bool,
    in_rev: f64,
) -> JsWarRelation {
    let r = core::war_relation(sent, out_rev, received, in_rev);
    JsWarRelation {
        outgoing: r.outgoing,
        incoming: r.incoming,
        mutual: r.mutual,
        revision: r.revision,
        status: r.status.to_string(),
    }
}

#[napi(object)]
pub struct JsWarClanRef {
    pub id: Option<f64>,
    pub level: f64,
    pub members: f64,
    pub ally_id: f64,
    pub dissolving_expiry_time: f64,
}

fn to_core_war_clan(c: &JsWarClanRef) -> core::WarClanRef {
    core::WarClanRef {
        id: c.id,
        level: c.level,
        members: c.members,
        ally_id: c.ally_id,
        dissolving_expiry_time: c.dissolving_expiry_time,
    }
}

#[napi]
pub fn clan_rules_ext_war_declaration(
    clan: Option<JsWarClanRef>,
    target: Option<JsWarClanRef>,
    outgoing_count: f64,
    manual: bool,
    replying: bool,
) -> Option<String> {
    let c = clan.as_ref().map(to_core_war_clan);
    let t = target.as_ref().map(to_core_war_clan);
    core::war_declaration(c.as_ref(), t.as_ref(), outgoing_count, manual, replying)
        .map(str::to_string)
}

#[napi]
pub fn clan_rules_ext_war_can_wage(clan: Option<JsWarClanRef>, members: f64) -> bool {
    let c = clan.as_ref().map(to_core_war_clan);
    core::war_can_wage(c.as_ref(), members)
}

// ---------------------------------------------------------------------------
// 3. ClanStageMetrics
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsStageSamplesInput {
    pub stage: String,
    pub values: Float64Array,
}

#[napi(object)]
pub struct JsStageSnapshotRow {
    pub stage: String,
    pub count: u32,
    pub avg_ms: f64,
    #[napi(js_name = "p95Ms")]
    pub p95_ms: f64,
    pub max_ms: f64,
}

#[napi]
pub fn clan_rules_ext_stage_append(existing: Float64Array, duration_ms: f64) -> Vec<f64> {
    core::stage_append_sample(&existing, duration_ms)
}

#[napi]
pub fn clan_rules_ext_stage_snapshot(
    entries: Vec<JsStageSamplesInput>,
) -> Vec<JsStageSnapshotRow> {
    let raw: Vec<(String, Vec<f64>)> = entries
        .into_iter()
        .map(|e| (e.stage, e.values.to_vec()))
        .collect();
    core::stage_snapshot(&raw)
        .into_iter()
        .map(|(stage, s)| JsStageSnapshotRow {
            stage,
            count: s.count,
            avg_ms: s.avg_ms,
            p95_ms: s.p95_ms,
            max_ms: s.max_ms,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 4. ClanRaidSupply
// ---------------------------------------------------------------------------

#[napi]
pub fn clan_rules_ext_raid_supply_missing(
    has_roster: bool,
    has_target: bool,
    target_qty: f64,
    owned_qty: f64,
) -> Option<f64> {
    core::raid_supply_missing(has_roster, has_target, target_qty, owned_qty)
}

#[napi]
pub fn clan_rules_ext_raid_supply_validate_quote(
    has_quote: bool,
    quote_units: f64,
    missing: f64,
    cash: f64,
    cash_needed: f64,
    price_cap: f64,
) -> Option<String> {
    core::raid_supply_validate_quote(
        has_quote,
        quote_units,
        missing,
        cash,
        cash_needed,
        price_cap,
    )
    .map(str::to_string)
}

#[napi(object)]
pub struct JsRaidQuoteLine {
    pub record_id: String,
    pub line_id: String,
    pub count: f64,
}

#[napi(object)]
pub struct JsRaidClaimDelta {
    pub key: String,
    pub count: f64,
}

#[napi]
pub fn clan_rules_ext_raid_supply_claim_deltas(
    lines: Vec<JsRaidQuoteLine>,
) -> Vec<JsRaidClaimDelta> {
    let raw: Vec<core::RaidQuoteLine> = lines
        .into_iter()
        .map(|l| core::RaidQuoteLine {
            record_id: l.record_id,
            line_id: l.line_id,
            count: l.count,
        })
        .collect();
    core::raid_supply_claim_deltas(&raw)
        .into_iter()
        .map(|(key, count)| JsRaidClaimDelta { key, count })
        .collect()
}

#[napi(object)]
pub struct JsRaidMarkerMeta {
    pub id: String,
    pub expires_at: f64,
}

#[napi]
pub fn clan_rules_ext_raid_supply_marker_meta(
    generation: String,
    character_id: f64,
    timestamp: f64,
) -> JsRaidMarkerMeta {
    let (id, expires_at) = core::raid_supply_marker_meta(&generation, character_id, timestamp);
    JsRaidMarkerMeta { id, expires_at }
}

#[napi(object)]
pub struct JsRaidAdvanceDecision {
    pub action: String,
    pub missing: f64,
    pub next_resolve_at: f64,
}

#[napi]
pub fn clan_rules_ext_raid_supply_advance_decision(
    marker_owner: Option<String>,
    has_travel: bool,
    has_market_return: bool,
    activity: String,
    target_qty: f64,
    owned_qty: f64,
    timestamp: f64,
) -> JsRaidAdvanceDecision {
    let d = core::raid_supply_advance_decision(
        marker_owner.as_deref(),
        has_travel,
        has_market_return,
        &activity,
        target_qty,
        owned_qty,
        timestamp,
    );
    JsRaidAdvanceDecision {
        action: d.action.to_string(),
        missing: d.missing,
        next_resolve_at: d.next_resolve_at,
    }
}

// ---------------------------------------------------------------------------
// 5. ClanAmbitionRules
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsAmbitionNpc {
    pub gustav: u32,
    pub martien: u32,
    pub fritz: u32,
    pub lutz: u32,
    pub kurtz: u32,
    pub kusto: u32,
    pub balthazar: u32,
    pub rodemai: u32,
    pub cleo: u32,
    pub coffer: u32,
}

#[napi(object)]
pub struct JsAmbitionMob {
    pub drake: u32,
    pub thunder: u32,
    pub blitz: u32,
    pub soldier: u32,
    pub scout: u32,
    pub guard: u32,
    pub keymaster: u32,
    pub slave: u32,
    pub keeper: u32,
}

#[napi(object)]
pub struct JsAmbitionItem {
    pub recipe: u32,
    pub mist: u32,
    pub blitz: u32,
    pub drake: u32,
    pub thunder: u32,
    pub brooch: u32,
    pub crystal: u32,
    pub broken: u32,
    pub stone: u32,
    pub key: u32,
    pub first: u32,
    pub second: u32,
    pub third: u32,
    pub scepter: u32,
    pub seal: u32,
    pub coin: u32,
}

#[napi(object)]
pub struct JsAmbitionCoords {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

#[napi(object)]
pub struct JsAmbitionCorpse {
    pub key: String,
    pub npc: u32,
    pub give: Vec<Vec<u32>>,
    pub ambush: Option<u32>,
}

#[napi(object)]
pub struct JsAmbitionTalk {
    pub key: String,
    pub npc: u32,
    pub from: Vec<u32>,
    pub next: Option<u32>,
    pub take: Option<Vec<Vec<f64>>>,
    pub give: Option<Vec<Vec<u32>>>,
    pub label: String,
}

#[napi(object)]
pub struct JsAmbitionConstants {
    pub id: u32,
    pub npc: JsAmbitionNpc,
    pub mob: JsAmbitionMob,
    pub item: JsAmbitionItem,
    pub names: Vec<JsIdName>,
    pub eggs: Vec<Vec<f64>>,
    pub golem: Vec<Vec<f64>>,
    pub keys: u32,
    pub corpses: Vec<JsAmbitionCorpse>,
    pub talk: Vec<JsAmbitionTalk>,
    pub kill_npcs: Vec<u32>,
    pub dynamic_npcs: Vec<u32>,
    pub keeper_banishment: JsAmbitionCoords,
    pub sp_reward: u32,
    pub bot_min_level: u32,
}

#[napi]
pub fn clan_rules_ext_ambition_constants() -> JsAmbitionConstants {
    let find_val = |arr: &[(&str, u32)], key: &str| -> u32 {
        arr.iter()
            .find(|&&(k, _)| k == key)
            .map(|&(_, v)| v)
            .unwrap_or(0)
    };
    JsAmbitionConstants {
        id: core::AMBITION_ID,
        npc: JsAmbitionNpc {
            gustav: find_val(&core::AMBITION_NPC, "gustav"),
            martien: find_val(&core::AMBITION_NPC, "martien"),
            fritz: find_val(&core::AMBITION_NPC, "fritz"),
            lutz: find_val(&core::AMBITION_NPC, "lutz"),
            kurtz: find_val(&core::AMBITION_NPC, "kurtz"),
            kusto: find_val(&core::AMBITION_NPC, "kusto"),
            balthazar: find_val(&core::AMBITION_NPC, "balthazar"),
            rodemai: find_val(&core::AMBITION_NPC, "rodemai"),
            cleo: find_val(&core::AMBITION_NPC, "cleo"),
            coffer: find_val(&core::AMBITION_NPC, "coffer"),
        },
        mob: JsAmbitionMob {
            drake: find_val(&core::AMBITION_MOB, "drake"),
            thunder: find_val(&core::AMBITION_MOB, "thunder"),
            blitz: find_val(&core::AMBITION_MOB, "blitz"),
            soldier: find_val(&core::AMBITION_MOB, "soldier"),
            scout: find_val(&core::AMBITION_MOB, "scout"),
            guard: find_val(&core::AMBITION_MOB, "guard"),
            keymaster: find_val(&core::AMBITION_MOB, "keymaster"),
            slave: find_val(&core::AMBITION_MOB, "slave"),
            keeper: find_val(&core::AMBITION_MOB, "keeper"),
        },
        item: JsAmbitionItem {
            recipe: find_val(&core::AMBITION_ITEM, "recipe"),
            mist: find_val(&core::AMBITION_ITEM, "mist"),
            blitz: find_val(&core::AMBITION_ITEM, "blitz"),
            drake: find_val(&core::AMBITION_ITEM, "drake"),
            thunder: find_val(&core::AMBITION_ITEM, "thunder"),
            brooch: find_val(&core::AMBITION_ITEM, "brooch"),
            crystal: find_val(&core::AMBITION_ITEM, "crystal"),
            broken: find_val(&core::AMBITION_ITEM, "broken"),
            stone: find_val(&core::AMBITION_ITEM, "stone"),
            key: find_val(&core::AMBITION_ITEM, "key"),
            first: find_val(&core::AMBITION_ITEM, "first"),
            second: find_val(&core::AMBITION_ITEM, "second"),
            third: find_val(&core::AMBITION_ITEM, "third"),
            scepter: find_val(&core::AMBITION_ITEM, "scepter"),
            seal: find_val(&core::AMBITION_ITEM, "seal"),
            coin: find_val(&core::AMBITION_ITEM, "coin"),
        },
        names: core::AMBITION_NAMES
            .iter()
            .map(|&(id, name)| JsIdName {
                id,
                name: name.to_string(),
            })
            .collect(),
        eggs: core::AMBITION_EGGS
            .iter()
            .map(|&(id, amt)| vec![id as f64, amt])
            .collect(),
        golem: core::AMBITION_GOLEM
            .iter()
            .map(|&(id, amt)| vec![id as f64, amt])
            .collect(),
        keys: core::AMBITION_KEYS,
        corpses: core::AMBITION_CORPSES
            .iter()
            .map(|c| JsAmbitionCorpse {
                key: c.key.to_string(),
                npc: c.npc,
                give: c.give.iter().map(|&(id, amt)| vec![id, amt]).collect(),
                ambush: c.ambush,
            })
            .collect(),
        talk: core::AMBITION_TALK
            .iter()
            .map(|t| JsAmbitionTalk {
                key: t.key.to_string(),
                npc: t.npc,
                from: t.from.to_vec(),
                next: t.next,
                take: t
                    .take
                    .map(|slice| slice.iter().map(|&(id, amt)| vec![id as f64, amt]).collect()),
                give: t
                    .give
                    .map(|slice| slice.iter().map(|&(id, amt)| vec![id, amt]).collect()),
                label: t.label.to_string(),
            })
            .collect(),
        kill_npcs: core::AMBITION_KILL_NPCS.to_vec(),
        dynamic_npcs: core::AMBITION_DYNAMIC_NPCS.to_vec(),
        keeper_banishment: JsAmbitionCoords {
            loc_x: core::AMBITION_KEEPER_BANISHMENT.0,
            loc_y: core::AMBITION_KEEPER_BANISHMENT.1,
            loc_z: core::AMBITION_KEEPER_BANISHMENT.2,
        },
        sp_reward: core::AMBITION_SP_REWARD,
        bot_min_level: core::AMBITION_BOT_MIN_LEVEL,
    }
}

#[napi(object)]
pub struct JsAmbitionItemCount {
    pub id: u32,
    pub amount: f64,
}

#[napi(object)]
pub struct JsAmbitionRequired {
    pub id: f64,
    pub amount: f64,
}

#[napi]
pub fn clan_rules_ext_ambition_has(
    items: Vec<JsAmbitionItemCount>,
    required: Vec<JsAmbitionRequired>,
) -> bool {
    let raw_items: Vec<(u32, f64)> = items.into_iter().map(|x| (x.id, x.amount)).collect();
    let raw_req: Vec<(f64, f64)> = required.into_iter().map(|x| (x.id, x.amount)).collect();
    core::ambition_has(&raw_items, &raw_req)
}

#[napi]
pub fn clan_rules_ext_ambition_can_talk_event(
    stage: Option<f64>,
    items: Vec<JsAmbitionItemCount>,
    event: String,
) -> bool {
    let raw_items: Vec<(u32, f64)> = items.into_iter().map(|x| (x.id, x.amount)).collect();
    core::ambition_can_talk_event(stage, &raw_items, &event)
}

// ---------------------------------------------------------------------------
// 6. ClanCraftingPolicy
// ---------------------------------------------------------------------------

#[napi]
pub fn clan_rules_ext_crafting_resource_ids() -> Vec<u32> {
    core::CRAFTING_RESOURCE_IDS.to_vec()
}

#[napi]
pub fn clan_rules_ext_crafting_is_resource(id: f64) -> bool {
    core::crafting_is_resource(id)
}

#[napi]
pub fn clan_rules_ext_crafting_clan_id_for(
    clan_id: Option<f64>,
    stats_clan_id: Option<f64>,
) -> f64 {
    core::crafting_clan_id_for(clan_id, stats_clan_id)
}

#[napi]
pub fn clan_rules_ext_crafting_is_personal_craft(
    clan_id: f64,
    plan_strategy: Option<String>,
    plan_clan_goal_id: f64,
    is_dual_bridge: bool,
) -> bool {
    core::crafting_is_personal_craft(
        clan_id,
        plan_strategy.as_deref(),
        plan_clan_goal_id,
        is_dual_bridge,
    )
}

#[napi(object)]
pub struct JsCraftingStockRow {
    pub self_id: f64,
    pub kind: String,
    pub name: Option<String>,
    pub amount: f64,
    pub reserved_amount: f64,
    pub is_recipe: bool,
}

#[napi(object)]
pub struct JsCraftingStockDelta {
    pub self_id: f64,
    pub name: Option<String>,
    pub amount: f64,
}

#[napi]
pub fn clan_rules_ext_crafting_stock_delta(
    rows: Vec<JsCraftingStockRow>,
    include_dual_components: bool,
) -> Vec<JsCraftingStockDelta> {
    let raw: Vec<core::CraftingStockRow> = rows
        .into_iter()
        .map(|r| core::CraftingStockRow {
            self_id: r.self_id,
            kind: r.kind,
            name: r.name,
            amount: r.amount,
            reserved_amount: r.reserved_amount,
            is_recipe: r.is_recipe,
        })
        .collect();
    core::crafting_stock_delta(&raw, include_dual_components)
        .into_iter()
        .map(|d| JsCraftingStockDelta {
            self_id: d.self_id,
            name: d.name,
            amount: d.amount,
        })
        .collect()
}

#[napi(object)]
pub struct JsCraftingProviderInput {
    pub recipe_id: f64,
    pub public_station: bool,
    pub known: bool,
    pub workshop: bool,
}

#[napi(object)]
pub struct JsCraftingRecipeNode {
    pub recipe_id: f64,
    pub recipe_item_id: f64,
    pub product_id: f64,
    pub product_count: f64,
    pub materials: Vec<JsIdAmount>,
}

fn to_core_provider(p: JsCraftingProviderInput) -> core::CraftingProvider {
    core::CraftingProvider {
        recipe_id: p.recipe_id,
        public_station: p.public_station,
        known: p.known,
        workshop: p.workshop,
    }
}

fn to_core_recipe_node(n: JsCraftingRecipeNode) -> core::CraftingRecipeNode {
    core::CraftingRecipeNode {
        recipe_id: n.recipe_id,
        recipe_item_id: n.recipe_item_id,
        product_id: n.product_id,
        product_count: n.product_count,
        materials: n
            .materials
            .into_iter()
            .map(|m| (m.self_id, m.amount))
            .collect(),
    }
}

#[napi]
pub fn clan_rules_ext_crafting_provider_materials(
    materials: Vec<JsIdAmount>,
    recipe_item_id: f64,
    provider: Option<JsCraftingProviderInput>,
    batches: f64,
) -> Vec<JsIdAmount> {
    let mats: Vec<(f64, f64)> = materials
        .into_iter()
        .map(|m| (m.self_id, m.amount))
        .collect();
    let prov = provider.map(to_core_provider);
    core::crafting_provider_materials(&mats, recipe_item_id, prov.as_ref(), batches)
        .into_iter()
        .map(|(self_id, amount)| JsIdAmount { self_id, amount })
        .collect()
}

#[napi(object)]
pub struct JsCraftingRequirementsOut {
    pub demand: Vec<JsIdAmount>,
    pub used_recipes: Vec<f64>,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn clan_rules_ext_crafting_requirements(
    root: Option<JsCraftingRecipeNode>,
    recipes: Vec<JsCraftingRecipeNode>,
    inventory: Vec<JsIdAmount>,
    allowed_recipe_ids: Option<Vec<f64>>,
    count: f64,
    providers: Vec<JsCraftingProviderInput>,
    component_recipes: Vec<JsIdAmount>,
) -> JsCraftingRequirementsOut {
    let core_root = root.map(to_core_recipe_node);
    let core_recipes: Vec<core::CraftingRecipeNode> =
        recipes.into_iter().map(to_core_recipe_node).collect();
    let core_inv: Vec<(f64, f64)> = inventory
        .into_iter()
        .map(|i| (i.self_id, i.amount))
        .collect();
    let core_provs: Vec<core::CraftingProvider> =
        providers.into_iter().map(to_core_provider).collect();
    let core_comps: Vec<(f64, f64)> = component_recipes
        .into_iter()
        .map(|c| (c.self_id, c.amount))
        .collect();
    let out = core::crafting_requirements(
        core_root.as_ref(),
        &core_recipes,
        &core_inv,
        allowed_recipe_ids.as_deref(),
        count,
        &core_provs,
        &core_comps,
    );
    JsCraftingRequirementsOut {
        demand: out
            .demand
            .into_iter()
            .map(|(self_id, amount)| JsIdAmount { self_id, amount })
            .collect(),
        used_recipes: out.used_recipes,
    }
}

#[napi(object)]
pub struct JsCraftingWarehouseRow {
    pub self_id: f64,
    pub amount: f64,
    pub reserved_amount: f64,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn clan_rules_ext_crafting_warehouse_materials(
    root: Option<JsCraftingRecipeNode>,
    recipes: Vec<JsCraftingRecipeNode>,
    plan_materials: Vec<JsIdAmount>,
    providers: Vec<JsCraftingProviderInput>,
    component_recipes: Vec<JsIdAmount>,
    inventory: Vec<JsIdAmount>,
    rows: Vec<JsCraftingWarehouseRow>,
    stored_inventory: Vec<JsIdAmount>,
) -> Vec<JsIdAmount> {
    let core_root = root.map(to_core_recipe_node);
    let core_recipes: Vec<core::CraftingRecipeNode> =
        recipes.into_iter().map(to_core_recipe_node).collect();
    let core_plan_mats: Vec<(f64, f64)> = plan_materials
        .into_iter()
        .map(|m| (m.self_id, m.amount))
        .collect();
    let core_provs: Vec<core::CraftingProvider> =
        providers.into_iter().map(to_core_provider).collect();
    let core_comps: Vec<(f64, f64)> = component_recipes
        .into_iter()
        .map(|c| (c.self_id, c.amount))
        .collect();
    let core_inv: Vec<(f64, f64)> = inventory
        .into_iter()
        .map(|i| (i.self_id, i.amount))
        .collect();
    let core_rows: Vec<(f64, f64, f64)> = rows
        .into_iter()
        .map(|r| (r.self_id, r.amount, r.reserved_amount))
        .collect();
    let core_stored: Vec<(f64, f64)> = stored_inventory
        .into_iter()
        .map(|i| (i.self_id, i.amount))
        .collect();
    core::crafting_warehouse_materials(
        core_root.as_ref(),
        &core_recipes,
        &core_plan_mats,
        &core_provs,
        &core_comps,
        &core_inv,
        &core_rows,
        &core_stored,
    )
    .into_iter()
    .map(|(self_id, amount)| JsIdAmount { self_id, amount })
    .collect()
}

// ---------------------------------------------------------------------------
// 7. ClanWarehousePolicy
// ---------------------------------------------------------------------------

#[napi]
pub fn clan_rules_ext_warehouse_is_blood_mark(
    self_id: f64,
    blood_mark_item_id: Option<f64>,
) -> bool {
    core::warehouse_is_blood_mark(self_id, blood_mark_item_id)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn clan_rules_ext_warehouse_is_candidate(
    self_id: f64,
    amount: f64,
    kind: String,
    equipped: bool,
    equipped_count: f64,
    demand: f64,
    is_skill_book: bool,
    is_recipe: bool,
    blood_mark_item_id: Option<f64>,
) -> bool {
    core::warehouse_is_candidate(
        self_id,
        amount,
        &kind,
        equipped,
        equipped_count,
        demand,
        is_skill_book,
        is_recipe,
        blood_mark_item_id,
    )
}

#[napi(object)]
pub struct JsWarehouseCandidateInput {
    pub index: u32,
    pub id: f64,
    pub self_id: f64,
    pub name: String,
    pub kind: String,
    pub amount: f64,
    pub enchant: f64,
    pub equipped: bool,
    pub equipped_count: f64,
    pub stackable: bool,
    pub is_skill_book: bool,
    pub is_recipe: bool,
    pub demand: f64,
}

#[napi(object)]
pub struct JsWarehouseDepositCandidate {
    pub index: u32,
    pub id: f64,
    pub self_id: f64,
    pub name: String,
    pub kind: String,
    pub amount: f64,
    pub enchant: f64,
    pub stackable: bool,
    pub recipe_limit: f64,
    pub reason: String,
}

#[napi]
pub fn clan_rules_ext_warehouse_deposit_candidates(
    items: Vec<JsWarehouseCandidateInput>,
    reserved_entries: Vec<JsIdAmount>,
    warehouse_items: Vec<JsIdAmount>,
    blood_mark_item_id: Option<f64>,
) -> Vec<JsWarehouseDepositCandidate> {
    let raw_items: Vec<core::WarehouseCandidateInput> = items
        .into_iter()
        .map(|i| core::WarehouseCandidateInput {
            index: i.index,
            id: i.id,
            self_id: i.self_id,
            name: i.name,
            kind: i.kind,
            amount: i.amount,
            enchant: i.enchant,
            equipped: i.equipped,
            equipped_count: i.equipped_count,
            stackable: i.stackable,
            is_skill_book: i.is_skill_book,
            is_recipe: i.is_recipe,
            demand: i.demand,
        })
        .collect();
    let raw_reserved: Vec<(f64, f64)> = reserved_entries
        .into_iter()
        .map(|e| (e.self_id, e.amount))
        .collect();
    let raw_wh: Vec<(f64, f64)> = warehouse_items
        .into_iter()
        .map(|e| (e.self_id, e.amount))
        .collect();
    core::warehouse_deposit_candidates(&raw_items, &raw_reserved, &raw_wh, blood_mark_item_id)
        .into_iter()
        .map(|c| JsWarehouseDepositCandidate {
            index: c.index,
            id: c.id,
            self_id: c.self_id,
            name: c.name,
            kind: c.kind,
            amount: c.amount,
            enchant: c.enchant,
            stackable: c.stackable,
            recipe_limit: c.recipe_limit,
            reason: c.reason.to_string(),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 8. ClanWarehouseEquipmentPolicy
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsEquipRowInput {
    pub id: f64,
    pub self_id: f64,
    pub amount: f64,
    pub enchant: f64,
    pub slot: f64,
    pub equipped: bool,
}

fn to_core_equip_row(r: JsEquipRowInput) -> core::EquipRowInput {
    core::EquipRowInput {
        id: r.id,
        self_id: r.self_id,
        amount: r.amount,
        enchant: r.enchant,
        slot: r.slot,
        equipped: r.equipped,
    }
}

#[napi]
pub fn clan_rules_ext_warehouse_equip_signature(rows: Vec<JsEquipRowInput>) -> String {
    let raw: Vec<core::EquipRowInput> = rows.into_iter().map(to_core_equip_row).collect();
    core::warehouse_equip_signature(&raw)
}

#[napi(object)]
pub struct JsWearableInventoryEntry {
    pub self_id: f64,
    pub amount: f64,
    pub expected_slots: Vec<f64>,
}

#[napi]
pub fn clan_rules_ext_warehouse_equip_inventory_matches(
    rows: Vec<JsEquipRowInput>,
    entries: Vec<JsWearableInventoryEntry>,
) -> bool {
    let raw_rows: Vec<core::EquipRowInput> = rows.into_iter().map(to_core_equip_row).collect();
    let raw_entries: Vec<core::WearableInventoryEntry> = entries
        .into_iter()
        .map(|e| core::WearableInventoryEntry {
            self_id: e.self_id,
            amount: e.amount,
            expected_slots: e.expected_slots,
        })
        .collect();
    core::warehouse_equip_inventory_matches(&raw_rows, &raw_entries)
}

#[napi]
pub fn clan_rules_ext_warehouse_equip_stock_available(amount: f64, reserved_amount: f64) -> bool {
    core::warehouse_equip_stock_available(amount, reserved_amount)
}

#[napi]
pub fn clan_rules_ext_warehouse_equip_returned_indices(
    rows: Vec<JsEquipRowInput>,
    slot: i32,
) -> Option<Vec<u32>> {
    let raw: Vec<core::EquipRowInput> = rows.into_iter().map(to_core_equip_row).collect();
    core::warehouse_equip_returned_indices(&raw, slot)
}
