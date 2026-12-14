//! Thin, `worker_threads`-safe Node-API bindings for `l2_bot_ai_planning_core::spot_table_math`.
//! Zero global mutable state, zero `unsafe`, zero `.unwrap()` / `.expect()`.

use l2_bot_ai_planning_core::spot_table_math::{
    arrival_candidates, build_spots_from_spawns, constrain_to_spot_grid, distance2d,
    eligible_density, exp_gap_factor, exp_scan_level_order, filled_curve, hunt_band, hunt_share,
    is_suitable, kit_surface_band, level_fit, level_mix, loot_rate_factor, outleveled, spawn_area,
    stable_hash_utf16, walked, BuiltSpot, FixtureCombatOut, FixtureFieldLayout, FixtureTable,
    IncomeBaseCache, IncomeBasis, RoleBandCurves, SpawnBuildItem, SpotValueRow, ValueMemo,
    MAX_INCOME_BASE_CELLS, MAX_VALUE_MEMO,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

#[inline]
fn f64_to_safe_i64(v: f64, name: &str) -> Result<i64> {
    if !v.is_finite() || v.fract() != 0.0 || v.abs() > 9_007_199_254_740_991.0 {
        return Err(Error::new(
            Status::InvalidArg,
            format!("{name} must be a safe integer"),
        ));
    }
    Ok(v as i64)
}

#[inline]
fn opt_f64_to_i64(v: Option<f64>) -> Option<i64> {
    v.filter(|x| x.is_finite() && x.fract() == 0.0 && x.abs() <= 9_007_199_254_740_991.0)
        .map(|x| x as i64)
}

// ============================================================================
// Stateless SpotValueTable & SpotService Functions (`bot_ai_plan_spot_*`)
// ============================================================================

#[napi]
pub fn bot_ai_plan_spot_exp_gap_factor(gap: f64) -> f64 {
    exp_gap_factor(gap)
}

#[napi]
pub fn bot_ai_plan_spot_hunt_share(production: f64, hunters: f64, kills: f64) -> f64 {
    hunt_share(production, hunters, kills)
}

#[napi]
pub fn bot_ai_plan_spot_loot_rate_factor(at10: f64, at50: f64, drop_rate: f64) -> f64 {
    loot_rate_factor(at10, at50, drop_rate)
}

#[napi]
pub fn bot_ai_plan_spot_walked(kph: f64, ref_walk: f64, gap_walk: f64, measured: f64) -> f64 {
    walked(kph, ref_walk, gap_walk, measured)
}

#[napi]
pub fn bot_ai_plan_spot_outleveled(
    spot_level: f64,
    max_level: f64,
    level: f64,
    deep_blue_gap: f64,
) -> i32 {
    outleveled(spot_level, max_level, level, deep_blue_gap)
}

#[napi]
pub fn bot_ai_plan_spot_fill_curve(values: Vec<Option<f64>>, neutral: f64) -> Vec<f64> {
    filled_curve(&values, neutral)
}

#[napi]
pub fn bot_ai_plan_spot_exp_scan_level_order(
    bot_level: i32,
    min_spot_lvl: i32,
    max_spot_lvl: i32,
) -> Vec<i32> {
    exp_scan_level_order(bot_level, min_spot_lvl, max_spot_lvl)
}

#[napi(object)]
#[derive(Clone, Copy)]
pub struct JsKitSurfaceRow {
    pub fight: f64,
    pub taken: f64,
}

#[napi]
pub fn bot_ai_plan_spot_kit_surface_band(
    by_band: Vec<Option<JsKitSurfaceRow>>,
    want: i32,
    max_band: i32,
) -> Option<JsKitSurfaceRow> {
    let pairs: Vec<Option<(f64, f64)>> = by_band
        .into_iter()
        .map(|o| o.map(|r| (r.fight, r.taken)))
        .collect();
    kit_surface_band(&pairs, want, max_band).map(|(fight, taken)| JsKitSurfaceRow { fight, taken })
}

#[napi]
pub fn bot_ai_plan_spot_distance2d(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    distance2d(ax, ay, bx, by)
}

#[napi]
pub fn bot_ai_plan_spot_stable_hash(text: String) -> u32 {
    stable_hash_utf16(&text)
}

#[napi]
pub fn bot_ai_plan_spot_spawn_area(
    coords_xy: Float64Array,
    cells: u32,
    cell_size: f64,
) -> Option<f64> {
    spawn_area(coords_xy.as_ref(), cells, cell_size)
}

#[napi(object)]
pub struct JsPoint2d {
    pub loc_x: f64,
    pub loc_y: f64,
}

#[napi]
pub fn bot_ai_plan_spot_constrain_to_grid(
    spot_id: String,
    anchor_x: f64,
    anchor_y: f64,
    loc_x: f64,
    loc_y: f64,
    cell_size: f64,
) -> JsPoint2d {
    let (x, y) = constrain_to_spot_grid(&spot_id, anchor_x, anchor_y, loc_x, loc_y, cell_size);
    JsPoint2d { loc_x: x, loc_y: y }
}

#[napi(object)]
pub struct JsLevelMix {
    pub low: f64,
    pub high: f64,
}

#[napi]
pub fn bot_ai_plan_spot_level_mix(
    levels: Float64Array,
    counts: Float64Array,
    fallback_min: f64,
    fallback_max: f64,
) -> JsLevelMix {
    let (low, high) = level_mix(levels.as_ref(), counts.as_ref(), fallback_min, fallback_max);
    JsLevelMix { low, high }
}

#[napi(object)]
pub struct JsHuntBandOut {
    pub min: f64,
    pub max: f64,
}

#[napi]
pub fn bot_ai_plan_spot_hunt_band(
    target_level: f64,
    min_gap: Option<f64>,
    max_gap: Option<f64>,
) -> JsHuntBandOut {
    let b = hunt_band(target_level, min_gap, max_gap);
    JsHuntBandOut {
        min: b.min,
        max: b.max,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_ai_plan_spot_eligible_density(
    has_counts: bool,
    levels: Float64Array,
    counts: Float64Array,
    min_level: f64,
    max_level: f64,
    density: f64,
    target_level: f64,
    min_gap: Option<f64>,
    max_gap: Option<f64>,
) -> f64 {
    eligible_density(
        has_counts,
        levels.as_ref(),
        counts.as_ref(),
        min_level,
        max_level,
        density,
        target_level,
        min_gap,
        max_gap,
    )
}

#[napi(object)]
pub struct JsLevelFitOut {
    pub band: JsHuntBandOut,
    pub eligible_density: f64,
    pub eligible_ratio: f64,
    pub average_gap: f64,
    pub dangerous_level_span: f64,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_ai_plan_spot_level_fit(
    has_counts: bool,
    levels: Float64Array,
    counts: Float64Array,
    min_level: f64,
    max_level: f64,
    avg_level: f64,
    density: f64,
    target_level: f64,
    min_gap: Option<f64>,
    max_gap: Option<f64>,
) -> JsLevelFitOut {
    let f = level_fit(
        has_counts,
        levels.as_ref(),
        counts.as_ref(),
        min_level,
        max_level,
        avg_level,
        density,
        target_level,
        min_gap,
        max_gap,
    );
    JsLevelFitOut {
        band: JsHuntBandOut {
            min: f.band.min,
            max: f.band.max,
        },
        eligible_density: f.eligible_density,
        eligible_ratio: f.eligible_ratio,
        average_gap: f.average_gap,
        dangerous_level_span: f.dangerous_level_span,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_ai_plan_spot_is_suitable(
    has_counts: bool,
    levels: Float64Array,
    counts: Float64Array,
    min_level: f64,
    max_level: f64,
    avg_level: f64,
    density: f64,
    target_level: f64,
    min_gap: Option<f64>,
    max_gap: Option<f64>,
    min_eligible_density: Option<f64>,
    min_eligible_ratio: Option<f64>,
) -> bool {
    is_suitable(
        has_counts,
        levels.as_ref(),
        counts.as_ref(),
        min_level,
        max_level,
        avg_level,
        density,
        target_level,
        min_gap,
        max_gap,
        min_eligible_density,
        min_eligible_ratio,
    )
}

#[napi(object)]
pub struct JsSpawnBuildItem {
    pub cell_key: String,
    pub gx: i32,
    pub gy: i32,
    pub suffix: String,
    pub area_id: Option<String>,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub level: i32,
    pub name: String,
    pub self_id: f64,
    pub npc_key: String,
    pub production: f64,
    pub record_idx: u32,
}

#[napi(object)]
pub struct JsPieceFloor {
    pub cell: String,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

#[napi(object)]
pub struct JsSpotJoinEntry {
    pub id: String,
    pub cell: String,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

#[napi(object)]
pub struct JsSpotNpcEntry {
    pub self_id: f64,
    pub name: String,
    pub level: i32,
    pub count: u32,
    pub production: f64,
}

#[napi(object)]
pub struct JsSpotLevelCount {
    pub level: i32,
    pub count: u32,
}

#[napi(object)]
pub struct JsBuiltSpot {
    pub id: String,
    pub name: String,
    pub center_x: f64,
    pub center_y: f64,
    pub center_z: f64,
    pub min_level: i32,
    pub max_level: i32,
    pub avg_level: f64,
    pub density: u32,
    pub npc_names: Vec<String>,
    pub npc_self_ids: Vec<f64>,
    pub npc_entries: Vec<JsSpotNpcEntry>,
    pub arrival_xyz: Vec<f64>,
    pub level_counts: Vec<JsSpotLevelCount>,
    pub dominant_levels: Vec<JsSpotLevelCount>,
    pub partitioned_area_id: Option<String>,
    pub floor: Option<JsPieceFloor>,
    pub joins: Option<Vec<JsSpotJoinEntry>>,
    pub spawn_area: Option<f64>,
    pub record_indices: Vec<u32>,
}

#[napi(object)]
pub struct JsBuiltSpotsResult {
    pub spots: Vec<JsBuiltSpot>,
    pub cell_count: u32,
    pub split_floors: u32,
    pub joined_fragments: u32,
}

fn convert_built_spot(s: BuiltSpot) -> JsBuiltSpot {
    JsBuiltSpot {
        id: s.id,
        name: s.name,
        center_x: s.center_x,
        center_y: s.center_y,
        center_z: s.center_z,
        min_level: s.min_level,
        max_level: s.max_level,
        avg_level: s.avg_level,
        density: s.density,
        npc_names: s.npc_names,
        npc_self_ids: s.npc_self_ids.into_iter().map(|id| id as f64).collect(),
        npc_entries: s
            .npc_entries
            .into_iter()
            .map(|e| JsSpotNpcEntry {
                self_id: e.self_id as f64,
                name: e.name,
                level: e.level,
                count: e.count,
                production: e.production,
            })
            .collect(),
        arrival_xyz: s.arrival_xyz,
        level_counts: s
            .level_counts
            .into_iter()
            .map(|lc| JsSpotLevelCount {
                level: lc.level,
                count: lc.count,
            })
            .collect(),
        dominant_levels: s
            .dominant_levels
            .into_iter()
            .map(|lc| JsSpotLevelCount {
                level: lc.level,
                count: lc.count,
            })
            .collect(),
        partitioned_area_id: s.partitioned_area_id,
        floor: s.floor.map(|f| JsPieceFloor {
            cell: f.cell,
            low: f.low,
            high: f.high,
        }),
        joins: s.joins.map(|list| {
            list.into_iter()
                .map(|j| JsSpotJoinEntry {
                    id: j.id,
                    cell: j.cell,
                    low: j.low,
                    high: j.high,
                })
                .collect()
        }),
        spawn_area: s.spawn_area,
        record_indices: s.record_indices,
    }
}

#[napi]
pub fn bot_ai_plan_spot_build_spots(
    spawns: Vec<JsSpawnBuildItem>,
    floor_bound: f64,
    reach: f64,
    cell_size: f64,
) -> Result<JsBuiltSpotsResult> {
    let mut items = Vec::with_capacity(spawns.len());
    for s in spawns {
        let self_id = f64_to_safe_i64(s.self_id, "selfId")?;
        items.push(SpawnBuildItem {
            cell_key: s.cell_key,
            gx: s.gx,
            gy: s.gy,
            suffix: s.suffix,
            area_id: s.area_id,
            x: s.x,
            y: s.y,
            z: s.z,
            level: s.level,
            name: s.name,
            self_id,
            npc_key: s.npc_key,
            production: s.production,
            record_idx: s.record_idx,
        });
    }
    let built = build_spots_from_spawns(&items, floor_bound, reach, cell_size);
    Ok(JsBuiltSpotsResult {
        spots: built.spots.into_iter().map(convert_built_spot).collect(),
        cell_count: built.cell_count,
        split_floors: built.split_floors,
        joined_fragments: built.joined_fragments,
    })
}

#[napi(object)]
pub struct JsArrivalCandidate {
    pub point_x: f64,
    pub point_y: f64,
    pub anchor_x: f64,
    pub anchor_y: f64,
    pub anchor_z: f64,
}

#[napi]
pub fn bot_ai_plan_spot_arrival_candidates(
    seed: String,
    spot_id: String,
    points_xyz: Float64Array,
    cell_size: f64,
) -> Vec<JsArrivalCandidate> {
    arrival_candidates(&seed, &spot_id, points_xyz.as_ref(), cell_size)
        .into_iter()
        .map(|c| JsArrivalCandidate {
            point_x: c.point_x,
            point_y: c.point_y,
            anchor_x: c.anchor_x,
            anchor_y: c.anchor_y,
            anchor_z: c.anchor_z,
        })
        .collect()
}

// ============================================================================
// ValueMemo Engine (`BotAiPlanSpotMemo`)
// ============================================================================

#[napi(object)]
pub struct JsSpotValueRow {
    pub kills: f64,
    pub deaths: f64,
    pub exp: f64,
    pub sp: f64,
    pub adena: f64,
    pub drop_loot: f64,
    pub spoil_loot: f64,
    pub loot: f64,
    pub reward_is_npc: bool,
    pub shots: f64,
    pub potions: f64,
    pub stacks: Option<f64>,
    pub load: f64,
    pub busy_share: f64,
    pub production: Option<f64>,
}

impl From<SpotValueRow> for JsSpotValueRow {
    fn from(r: SpotValueRow) -> Self {
        Self {
            kills: r.kills,
            deaths: r.deaths,
            exp: r.exp,
            sp: r.sp,
            adena: r.adena,
            drop_loot: r.drop_loot,
            spoil_loot: r.spoil_loot,
            loot: r.loot,
            reward_is_npc: r.reward_is_npc,
            shots: r.shots,
            potions: r.potions,
            stacks: r.stacks,
            load: r.load,
            busy_share: r.busy_share,
            production: r.production,
        }
    }
}

impl From<&JsSpotValueRow> for SpotValueRow {
    fn from(r: &JsSpotValueRow) -> Self {
        Self {
            kills: r.kills,
            deaths: r.deaths,
            exp: r.exp,
            sp: r.sp,
            adena: r.adena,
            drop_loot: r.drop_loot,
            spoil_loot: r.spoil_loot,
            loot: r.loot,
            reward_is_npc: r.reward_is_npc,
            shots: r.shots,
            potions: r.potions,
            stacks: r.stacks,
            load: r.load,
            busy_share: r.busy_share,
            production: r.production,
        }
    }
}

#[napi(object)]
pub struct JsMemoStoreResult {
    pub slot: u32,
    pub evicted: bool,
}

#[napi]
pub struct BotAiPlanSpotMemo {
    inner: ValueMemo,
}

impl Default for BotAiPlanSpotMemo {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl BotAiPlanSpotMemo {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: ValueMemo::new(MAX_VALUE_MEMO),
        }
    }

    #[napi]
    pub fn size(&self) -> u32 {
        self.inner.size() as u32
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn get_slot(&self, key_int: Option<f64>, key_str: Option<String>) -> Option<u32> {
        self.inner
            .get_slot(opt_f64_to_i64(key_int), key_str.as_deref())
            .map(|s| s as u32)
    }

    #[napi]
    pub fn store(
        &mut self,
        key_int: Option<f64>,
        key_str: Option<String>,
        row: Option<JsSpotValueRow>,
    ) -> JsMemoStoreResult {
        let converted = row.as_ref().map(SpotValueRow::from);
        let (slot, evicted) = self.inner.store(
            opt_f64_to_i64(key_int),
            key_str.as_deref(),
            converted.as_ref(),
        );
        JsMemoStoreResult {
            slot: slot as u32,
            evicted,
        }
    }

    #[napi]
    pub fn row_at(&self, slot: u32) -> Option<JsSpotValueRow> {
        self.inner.row_at(slot as usize).map(JsSpotValueRow::from)
    }

    #[napi]
    pub fn production_at(&self, slot: u32) -> Option<f64> {
        self.inner.production_at(slot as usize)
    }
}

// ============================================================================
// IncomeBasis LRU Cache & Ranking (`BotAiPlanSpotIncomeCache`)
// ============================================================================

#[napi(object)]
pub struct JsRankedIncomeEntry {
    pub index: u32,
    pub income: f64,
    pub held: f64,
}

#[napi]
pub struct BotAiPlanSpotIncomeCache {
    inner: IncomeBaseCache,
}

impl Default for BotAiPlanSpotIncomeCache {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl BotAiPlanSpotIncomeCache {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: IncomeBaseCache::new(MAX_INCOME_BASE_CELLS),
        }
    }

    #[napi]
    pub fn size(&self) -> u32 {
        self.inner.len() as u32
    }

    #[napi]
    pub fn total_cells(&self) -> u32 {
        self.inner.total_cells() as u32
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn has(&self, key: String) -> bool {
        self.inner.has(&key)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn insert(
        &mut self,
        key: String,
        indexes: Uint32Array,
        spot_levels: Float64Array,
        locale_ranks: Uint32Array,
        moneys: Float64Array,
        shots: Float64Array,
        potions: Float64Array,
        shares: Float64Array,
    ) -> Result<u32> {
        let len = indexes.len();
        if spot_levels.len() < len
            || locale_ranks.len() < len
            || moneys.len() < len
            || shots.len() < len
            || potions.len() < len
            || shares.len() < len
        {
            return Err(Error::new(
                Status::InvalidArg,
                "income basis arrays shorter than indexes length",
            ));
        }
        let basis = IncomeBasis {
            indexes: indexes.as_ref().to_vec(),
            spot_levels: spot_levels.as_ref()[..len].to_vec(),
            locale_ranks: locale_ranks.as_ref()[..len].to_vec(),
            moneys: moneys.as_ref()[..len].to_vec(),
            shots: shots.as_ref()[..len].to_vec(),
            potions: potions.as_ref()[..len].to_vec(),
            shares: shares.as_ref()[..len].to_vec(),
        };
        Ok(self.inner.insert(key, basis))
    }

    #[napi]
    pub fn rank(
        &mut self,
        key: String,
        lvl_num: f64,
        min_gap: f64,
        cost_shots: f64,
        cost_potions: f64,
    ) -> Option<Vec<JsRankedIncomeEntry>> {
        self.inner
            .rank(&key, lvl_num, min_gap, cost_shots, cost_potions)
            .map(|list| {
                list.into_iter()
                    .map(|e| JsRankedIncomeEntry {
                        index: e.index,
                        income: e.income,
                        held: e.held,
                    })
                    .collect()
            })
    }
}

// ============================================================================
// FixtureTable Engine (`BotAiPlanSpotFixtureTable`)
// ============================================================================

#[napi(object)]
pub struct JsFixtureFieldLayout {
    pub width: u32,
    pub fields: u32,
    pub num_gaps: u32,
    pub has_gates: bool,
    pub has_gate_shares: bool,
    pub min_gap: u32,
    pub ref_gap: u32,
    pub kph: u32,
    pub busy: u32,
    pub deaths: u32,
    pub exp: u32,
    pub sp: u32,
    pub shots: u32,
    pub potions: u32,
    pub stacks: i32,
    pub fight: i32,
    pub rest: i32,
    pub taken: i32,
    pub spell_taken: i32,
    pub cap: i32,
    pub mix: i32,
    pub gate: i32,
    pub hp_lost: i32,
    pub mp_lost: i32,
}

#[napi(object)]
pub struct JsRoleBandCurves {
    pub kph: Vec<f64>,
    pub fight: Vec<f64>,
    pub exp: Vec<f64>,
    pub busy: Vec<f64>,
    pub deaths: Vec<f64>,
    pub taken: Vec<f64>,
}

#[napi(object)]
pub struct JsFixtureCombatMeta {
    pub token: u32,
    pub row_idx: u32,
    pub kills: f64,
    pub production: Option<f64>,
    pub mask: u32,
    pub masked_mix_key: String,
}

#[napi(object)]
pub struct JsFixtureCycleOut {
    pub kph: f64,
    pub cap: f64,
    pub pull: i32,
    pub fight: f64,
    pub rest: f64,
    pub taken: f64,
    pub spell_taken: f64,
    pub hp_lost: f64,
    pub mp_lost: f64,
    pub deaths: f64,
    pub money: f64,
    pub shots: f64,
    pub potions: f64,
    pub mob_accur: f64,
    pub mob_evasion: f64,
}

#[napi(object)]
pub struct JsFixtureBestExpCandidate {
    pub s: u32,
    pub exp: f64,
    pub production: Option<f64>,
    pub kills: f64,
}

const COMBAT_RING_SIZE: usize = 64;

#[napi]
pub struct BotAiPlanSpotFixtureTable {
    inner: FixtureTable,
    combats: Vec<Option<FixtureCombatOut>>,
    next_token: u32,
}

#[napi]
impl BotAiPlanSpotFixtureTable {
    #[napi(constructor)]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        spot_count: u32,
        role_count: u32,
        max_band: u32,
        band_levels: f64,
        max_level: f64,
        deep_blue_gap: f64,
        spot_levels: Float64Array,
        spot_at10: Float64Array,
        spot_at50: Float64Array,
        spot_fallback_cap: Float64Array,
        spot_accur: Float64Array,
        spot_evasion: Float64Array,
        gaps: Float64Array,
        layout: JsFixtureFieldLayout,
        cells: Int32Array,
        numbers: Float64Array,
        gates: Float64Array,
        gate_shares: Float64Array,
        has_gate: Uint8Array,
        mix: Float64Array,
        mix_start: Int32Array,
        curves: Vec<JsRoleBandCurves>,
    ) -> Result<Self> {
        let rust_layout = FixtureFieldLayout {
            width: layout.width as usize,
            fields: layout.fields as usize,
            num_gaps: layout.num_gaps as usize,
            has_gates: layout.has_gates,
            has_gate_shares: layout.has_gate_shares,
            min_gap: layout.min_gap as usize,
            ref_gap: layout.ref_gap as usize,
            kph: layout.kph as usize,
            busy: layout.busy as usize,
            deaths: layout.deaths as usize,
            exp: layout.exp as usize,
            sp: layout.sp as usize,
            shots: layout.shots as usize,
            potions: layout.potions as usize,
            stacks: layout.stacks as isize,
            fight: layout.fight as isize,
            rest: layout.rest as isize,
            taken: layout.taken as isize,
            spell_taken: layout.spell_taken as isize,
            cap: layout.cap as isize,
            mix: layout.mix as isize,
            gate: layout.gate as isize,
            hp_lost: layout.hp_lost as isize,
            mp_lost: layout.mp_lost as isize,
        };
        let rust_curves: Vec<RoleBandCurves> = curves
            .into_iter()
            .map(|c| RoleBandCurves {
                kph: c.kph,
                fight: c.fight,
                exp: c.exp,
                busy: c.busy,
                deaths: c.deaths,
                taken: c.taken,
            })
            .collect();
        let inner = FixtureTable::new(
            spot_count as usize,
            role_count as usize,
            max_band as usize,
            band_levels,
            max_level,
            deep_blue_gap,
            spot_levels.as_ref().to_vec(),
            spot_at10.as_ref().to_vec(),
            spot_at50.as_ref().to_vec(),
            spot_fallback_cap.as_ref().to_vec(),
            spot_accur.as_ref().to_vec(),
            spot_evasion.as_ref().to_vec(),
            gaps.as_ref().to_vec(),
            rust_layout,
            cells.as_ref().to_vec(),
            numbers.as_ref().to_vec(),
            gates.as_ref().to_vec(),
            gate_shares.as_ref().to_vec(),
            has_gate.as_ref().to_vec(),
            mix.as_ref().to_vec(),
            mix_start.as_ref().to_vec(),
            rust_curves,
        )
        .map_err(|e| Error::new(Status::InvalidArg, e))?;
        Ok(Self {
            inner,
            combats: vec![None; COMBAT_RING_SIZE],
            next_token: 0,
        })
    }

    #[napi]
    pub fn spot_min_gaps(&self) -> Vec<f64> {
        self.inner.spot_min_gaps.clone()
    }

    #[napi]
    pub fn clear_spot_caches(&mut self) {
        self.inner.clear_spot_caches();
    }

    #[napi]
    pub fn set_spot_prod(&mut self, s: u32, prod_id: u32, ids: Float64Array, prods: Float64Array) {
        self.inner
            .set_spot_prod(s as usize, prod_id, ids.as_ref().to_vec(), prods.as_ref().to_vec());
    }

    #[napi]
    pub fn set_species_levels(&mut self, ids: Float64Array, levels: Float64Array) -> Result<()> {
        let mut parsed_ids = Vec::with_capacity(ids.len());
        for &id in ids.as_ref() {
            parsed_ids.push(f64_to_safe_i64(id, "speciesId")?);
        }
        self.inner.set_species_levels(&parsed_ids, levels.as_ref());
        Ok(())
    }

    #[napi]
    pub fn prepare_combat(
        &mut self,
        s: u32,
        r: u32,
        cell_base: u32,
        bot_level: f64,
    ) -> Option<JsFixtureCombatMeta> {
        let c = self
            .inner
            .combat(s as usize, r as usize, cell_base as usize, bot_level)?;
        let masked_mix_key = self.inner.masked_mix_key(c.row_idx, c.mask);
        let token = self.next_token;
        self.next_token = self.next_token.wrapping_add(1);
        let meta = JsFixtureCombatMeta {
            token,
            row_idx: c.row_idx as u32,
            kills: c.kills,
            production: if c.production.is_nan() {
                None
            } else {
                Some(c.production)
            },
            mask: c.mask,
            masked_mix_key,
        };
        self.combats[(token as usize) % COMBAT_RING_SIZE] = Some(c);
        Some(meta)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn finish_value_from_combat(
        &self,
        token: u32,
        exp_rate: f64,
        sp_rate: f64,
        drop_rate: f64,
        has_rewards: bool,
        r_adena: f64,
        r_drop: f64,
        r_spoil: f64,
        r_load: f64,
    ) -> Option<JsSpotValueRow> {
        let c = self.combats.get((token as usize) % COMBAT_RING_SIZE)?.as_ref()?;
        Some(JsSpotValueRow::from(self.inner.value_from_combat(
            c,
            exp_rate,
            sp_rate,
            drop_rate,
            has_rewards,
            r_adena,
            r_drop,
            r_spoil,
            r_load,
        )))
    }

    #[napi]
    pub fn finish_cycle_from_combat(&self, token: u32, row: JsSpotValueRow) -> Option<JsFixtureCycleOut> {
        let c = self.combats.get((token as usize) % COMBAT_RING_SIZE)?.as_ref()?;
        let r = SpotValueRow::from(&row);
        self.inner.cycle_from_combat(c, &r).map(|cy| JsFixtureCycleOut {
            kph: cy.kph,
            cap: cy.cap,
            pull: 1,
            fight: cy.fight,
            rest: cy.rest,
            taken: cy.taken,
            spell_taken: cy.spell_taken,
            hp_lost: cy.hp_lost,
            mp_lost: cy.mp_lost,
            deaths: cy.deaths,
            money: cy.money,
            shots: cy.shots,
            potions: cy.potions,
            mob_accur: cy.mob_accur,
            mob_evasion: cy.mob_evasion,
        })
    }

    #[napi]
    pub fn eval_kills(&mut self, s: u32, r: u32, cell_base: u32, bot_level: f64) -> Option<f64> {
        self.inner
            .kills(s as usize, r as usize, cell_base as usize, bot_level)
    }

    #[napi]
    pub fn reference_level(&self, s: u32, r: u32, cell_base: u32) -> Option<f64> {
        self.inner
            .reference_level(s as usize, r as usize, cell_base as usize)
    }

    #[napi]
    pub fn best_exp_candidates(
        &mut self,
        r: u32,
        cell_base: u32,
        bot_level: f64,
        exp_rate: f64,
    ) -> Vec<JsFixtureBestExpCandidate> {
        let mut out = Vec::new();
        for s in 0..self.inner.spot_count {
            let gap = bot_level - self.inner.spot_levels[s];
            if gap > self.inner.deep_blue_gap || !(gap >= self.inner.spot_min_gaps[s]) {
                continue;
            }
            if let Some(c) = self
                .inner
                .combat(s, r as usize, cell_base as usize, bot_level)
            {
                let exp = c.kills * (c.row_exp * c.exp_ratio * c.gap_factor) * exp_rate;
                out.push(JsFixtureBestExpCandidate {
                    s: s as u32,
                    exp,
                    production: if c.production.is_nan() {
                        None
                    } else {
                        Some(c.production)
                    },
                    kills: c.kills,
                });
            }
        }
        out
    }
}
