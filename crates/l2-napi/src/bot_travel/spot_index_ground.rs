//! Thin, `worker_threads`-safe Node-API bindings for `l2_bot_travel_core::spot_index_ground`.

use l2_bot_travel_core::spot_index_ground::{
    self, BotSpotIndex as CoreSpotIndex, BotSpotNpcWeights as CoreSpotNpcWeights,
    BotSpotOccupancyIndex as CoreOccupancyIndex, GearMark, GearQuote, GroundEquipItem,
    SpotIndexRowIn, SpotJoinIn, SpotPiece,
};
use napi_derive::napi;

// ============================================================================
// 1. SpotOccupancyIndex (`BotSpotOccupancyIndex` + `bot_spot_occ_*`)
// ============================================================================

#[napi(object)]
pub struct JsOccSize {
    pub owners: u32,
    pub physical: u32,
}

#[napi(object)]
pub struct JsOccRemovedPlace {
    pub spot_id: Option<String>,
}

#[napi]
pub struct BotSpotOccupancyIndex {
    inner: CoreOccupancyIndex,
}

impl Default for BotSpotOccupancyIndex {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl BotSpotOccupancyIndex {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: CoreOccupancyIndex::new(),
        }
    }

    #[napi]
    pub fn bump(&mut self, spot_id: Option<String>) {
        self.inner.bump(spot_id.as_deref());
    }

    #[napi]
    pub fn spot_version(&self, spot_id: Option<String>) -> f64 {
        self.inner.spot_version(spot_id.as_deref())
    }

    #[napi]
    pub fn set_empty_place(&mut self, key: String) {
        self.inner.set_empty_place(key);
    }

    #[napi]
    pub fn update_state(
        &mut self,
        key: String,
        activity: Option<String>,
        travel_spot_id: Option<String>,
        spot_id: Option<String>,
    ) {
        self.inner.update_state(
            key,
            activity.as_deref(),
            travel_spot_id.as_deref(),
            spot_id.as_deref(),
        );
    }

    #[napi]
    pub fn remove_place(&mut self, key: String, moved: bool) -> Option<JsOccRemovedPlace> {
        self.inner
            .remove_place(&key, moved)
            .map(|spot_id| JsOccRemovedPlace { spot_id })
    }

    #[napi]
    pub fn physical_size(&self, spot_id: Option<String>, exclude_key: Option<String>) -> u32 {
        self.inner
            .physical_size(spot_id.as_deref(), exclude_key.as_deref())
    }

    #[napi]
    pub fn physical_count(
        &self,
        spot_id: Option<String>,
        exclude_key: Option<String>,
        exclude_keys: Option<Vec<String>>,
        standing_only: bool,
    ) -> u32 {
        self.inner.physical_count(
            spot_id.as_deref(),
            exclude_key.as_deref(),
            exclude_keys.as_deref(),
            standing_only,
        )
    }

    #[napi]
    pub fn member_keys(&self, spot_id: Option<String>) -> Vec<String> {
        self.inner.member_keys(spot_id.as_deref())
    }

    #[napi]
    pub fn spot_ids(&self) -> Vec<String> {
        self.inner.spot_ids()
    }

    #[napi]
    pub fn size(&self) -> JsOccSize {
        JsOccSize {
            owners: self.inner.owners_size(),
            physical: self.inner.physical_spots_size(),
        }
    }

    #[napi]
    pub fn owners_size(&self) -> u32 {
        self.inner.owners_size()
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn hunters_on(&self, spot_id: Option<String>, exclude_key: Option<String>) -> u32 {
        self.inner
            .hunters_on(spot_id.as_deref(), exclude_key.as_deref())
    }

    #[napi]
    pub fn hunters_on_state(
        &self,
        spot_id: Option<String>,
        character_id: Option<String>,
        name: Option<String>,
        generated_index: Option<String>,
    ) -> u32 {
        let key = spot_index_ground::occ_state_key(
            character_id.as_deref(),
            name.as_deref(),
            generated_index.as_deref(),
        );
        self.inner.hunters_on(spot_id.as_deref(), Some(&key))
    }
}

#[napi]
pub fn bot_spot_occ_state_key(
    character_id: Option<String>,
    name: Option<String>,
    generated_index: Option<String>,
) -> String {
    spot_index_ground::occ_state_key(
        character_id.as_deref(),
        name.as_deref(),
        generated_index.as_deref(),
    )
}

#[napi]
pub fn bot_spot_occ_occupied_spot_id(
    activity: Option<String>,
    travel_spot_id: Option<String>,
    spot_id: Option<String>,
) -> Option<String> {
    spot_index_ground::occ_occupied_spot_id(
        activity.as_deref(),
        travel_spot_id.as_deref(),
        spot_id.as_deref(),
    )
}

// ============================================================================
// 2. SpotIndex (`BotSpotIndex`, `BotSpotNpcWeights`, `bot_spot_index_*`)
// ============================================================================

#[napi(object)]
pub struct JsSpotPiece {
    pub cell: Option<String>,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

impl From<JsSpotPiece> for SpotPiece {
    fn from(p: JsSpotPiece) -> Self {
        Self {
            cell: p.cell,
            low: p.low,
            high: p.high,
        }
    }
}

impl From<SpotPiece> for JsSpotPiece {
    fn from(p: SpotPiece) -> Self {
        Self {
            cell: p.cell,
            low: p.low,
            high: p.high,
        }
    }
}

#[napi(object)]
pub struct JsSpotJoinIn {
    pub id: Option<String>,
    pub piece: JsSpotPiece,
}

#[napi(object)]
pub struct JsSpotIndexRowIn {
    pub id: String,
    pub raid_boss: bool,
    pub floor: Option<JsSpotPiece>,
    pub joins: Vec<JsSpotJoinIn>,
    pub npc_self_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsSpotIdEntry {
    pub id: String,
    pub ordinal: u32,
}

#[napi]
pub struct BotSpotIndex {
    inner: CoreSpotIndex,
}

#[napi]
impl BotSpotIndex {
    #[napi(constructor)]
    pub fn new(rows: Vec<JsSpotIndexRowIn>) -> Self {
        let converted: Vec<SpotIndexRowIn> = rows
            .into_iter()
            .map(|r| SpotIndexRowIn {
                id: r.id,
                raid_boss: r.raid_boss,
                floor: r.floor.map(Into::into),
                joins: r
                    .joins
                    .into_iter()
                    .map(|j| SpotJoinIn {
                        id: j.id,
                        piece: j.piece.into(),
                    })
                    .collect(),
                npc_self_ids: r.npc_self_ids,
            })
            .collect();
        Self {
            inner: CoreSpotIndex::build(&converted),
        }
    }

    #[napi]
    pub fn spot_by_id(&self, spot_id: String) -> Option<u32> {
        self.inner.spot_by_id(&spot_id)
    }

    #[napi]
    pub fn id_entries(&self) -> Vec<JsSpotIdEntry> {
        self.inner
            .id_entries()
            .iter()
            .map(|(id, ord)| JsSpotIdEntry {
                id: id.clone(),
                ordinal: *ord,
            })
            .collect()
    }

    #[napi]
    pub fn spot_at(&self, cell: String, z: Option<f64>) -> Option<u32> {
        self.inner.spot_at(&cell, z)
    }

    #[napi]
    pub fn spots_for_npc(&self, npc_id: f64) -> Vec<u32> {
        self.inner.spots_for_npc(npc_id)
    }
}

#[napi(object)]
pub struct JsNpcWeightEntryIn {
    pub self_id: f64,
    pub count: f64,
}

#[napi(object)]
pub struct JsNpcWeightsOut {
    pub count: f64,
    pub total_count: f64,
}

#[napi(object)]
pub struct JsNpcWeightEntryOut {
    pub self_id: f64,
    pub count: f64,
}

#[napi(object)]
pub struct JsNpcWeightsSummaryOut {
    pub total_count: f64,
    pub entries: Vec<JsNpcWeightEntryOut>,
}

#[napi]
pub struct BotSpotNpcWeights {
    inner: CoreSpotNpcWeights,
}

#[napi]
impl BotSpotNpcWeights {
    #[napi(constructor)]
    pub fn new(entries: Vec<JsNpcWeightEntryIn>) -> Self {
        let pairs: Vec<(f64, f64)> = entries.into_iter().map(|e| (e.self_id, e.count)).collect();
        Self {
            inner: CoreSpotNpcWeights::build(&pairs),
        }
    }

    #[napi]
    pub fn query(&self, npc_id: f64) -> JsNpcWeightsOut {
        let (count, total_count) = self.inner.query(npc_id);
        JsNpcWeightsOut { count, total_count }
    }

    #[napi]
    pub fn summary(&self) -> JsNpcWeightsSummaryOut {
        let (total_count, entries) = self.inner.entries();
        JsNpcWeightsSummaryOut {
            total_count,
            entries: entries
                .into_iter()
                .map(|(self_id, count)| JsNpcWeightEntryOut { self_id, count })
                .collect(),
        }
    }
}

#[napi]
pub fn bot_spot_index_pieces_of(
    spot_id: String,
    floor: Option<JsSpotPiece>,
    joins: Vec<JsSpotPiece>,
) -> Vec<JsSpotPiece> {
    let floor_core = floor.map(SpotPiece::from);
    let joins_core: Vec<SpotPiece> = joins.into_iter().map(SpotPiece::from).collect();
    spot_index_ground::pieces_of(&spot_id, floor_core.as_ref(), &joins_core)
        .into_iter()
        .map(JsSpotPiece::from)
        .collect()
}

#[napi]
pub fn bot_spot_index_covers(
    spot_id: String,
    floor: Option<JsSpotPiece>,
    joins: Vec<JsSpotPiece>,
    cell: String,
    z: Option<f64>,
) -> bool {
    let floor_core = floor.map(SpotPiece::from);
    let joins_core: Vec<SpotPiece> = joins.into_iter().map(SpotPiece::from).collect();
    spot_index_ground::covers(&spot_id, floor_core.as_ref(), &joins_core, &cell, z)
}

// ============================================================================
// 3. BotHuntingGroundPolicy (`bot_hunting_ground_*`)
// ============================================================================

#[napi(object)]
pub struct JsGroundNameFacts {
    pub dangerous: bool,
    pub deep_party: bool,
    pub configured_grade: Option<u32>,
}

#[napi(object)]
pub struct JsGroundEquipItem {
    pub kind: String,
    pub rank: String,
    pub slot: f64,
}

#[napi(object)]
pub struct JsGroundEvaluation {
    pub allowed: bool,
    pub requires_party: bool,
    pub grouped: bool,
    pub exceptional_solo_ready: bool,
    pub reason: String,
}

#[napi]
pub fn bot_hunting_ground_dangerous_solo_tags() -> Vec<String> {
    spot_index_ground::DANGEROUS_SOLO_TAGS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

#[napi]
pub fn bot_hunting_ground_name_facts(identity: String) -> JsGroundNameFacts {
    let f = spot_index_ground::ground_name_facts(&identity);
    JsGroundNameFacts {
        dangerous: f.dangerous,
        deep_party: f.deep_party,
        configured_grade: f.configured_grade,
    }
}

#[napi]
pub fn bot_hunting_ground_is_dangerous(tags: Vec<String>, identity: String) -> bool {
    spot_index_ground::ground_is_dangerous(&tags, &identity)
}

#[napi]
pub fn bot_hunting_ground_is_party(
    mode: Option<String>,
    opt_party: Option<bool>,
    has_party_id: bool,
    activity: Option<String>,
) -> bool {
    spot_index_ground::ground_is_party(
        mode.as_deref(),
        opt_party,
        has_party_id,
        activity.as_deref(),
    )
}

#[napi]
pub fn bot_hunting_ground_has_exceptional_solo_readiness(
    spot_min_level: Option<f64>,
    spot_avg_level: Option<f64>,
    spot_max_level: Option<f64>,
    level: Option<f64>,
    deep_party: bool,
    configured_grade: Option<u32>,
    equipped: Vec<JsGroundEquipItem>,
) -> bool {
    let eq: Vec<GroundEquipItem> = equipped
        .into_iter()
        .map(|i| GroundEquipItem {
            kind: i.kind,
            rank: i.rank,
            slot: i.slot,
        })
        .collect();
    spot_index_ground::has_exceptional_solo_readiness_with_facts(
        spot_min_level,
        spot_avg_level,
        spot_max_level,
        level,
        deep_party,
        configured_grade,
        &eq,
    )
}

#[napi]
pub fn bot_hunting_ground_evaluate(
    requires_party: bool,
    grouped: bool,
    exceptional_solo_ready: bool,
    admission_denied: bool,
) -> JsGroundEvaluation {
    let ev = spot_index_ground::ground_evaluate(
        requires_party,
        grouped,
        exceptional_solo_ready,
        admission_denied,
    );
    JsGroundEvaluation {
        allowed: ev.allowed,
        requires_party: ev.requires_party,
        grouped: ev.grouped,
        exceptional_solo_ready: ev.exceptional_solo_ready,
        reason: ev.reason.to_string(),
    }
}

// ============================================================================
// 4. BotClassPolicy (`bot_class_policy_*`)
// ============================================================================

#[napi(object)]
pub struct JsClassProfileComputeOut {
    pub supported: bool,
    pub mana_reserve: f64,
    pub purpose: String,
}

#[napi(object)]
pub struct JsOffensivePrefOut {
    pub score: f64,
    pub reasons: Vec<String>,
}

#[napi]
pub fn bot_class_policy_has_learned_skill(
    class_id: Option<f64>,
    skill_id: f64,
    level: f64,
) -> bool {
    spot_index_ground::has_learned_skill(class_id, skill_id, level)
}

#[napi]
pub fn bot_class_policy_mode_for(
    context_mode: Option<String>,
    opt_party: Option<bool>,
    has_party_id: bool,
    party_companion: Option<bool>,
    hot_bg_alone: Option<bool>,
    pvp: Option<bool>,
) -> String {
    spot_index_ground::mode_for(
        context_mode.as_deref(),
        opt_party,
        has_party_id,
        party_companion,
        hot_bg_alone,
        pvp,
    )
    .to_string()
}

#[napi]
pub fn bot_class_policy_profile_compute(
    class_id: Option<f64>,
    role: String,
    mode: String,
    is_summoner: bool,
    has_recharge: bool,
) -> JsClassProfileComputeOut {
    let out = spot_index_ground::profile_compute(class_id, &role, &mode, is_summoner, has_recharge);
    JsClassProfileComputeOut {
        supported: out.supported,
        mana_reserve: out.mana_reserve,
        purpose: out.purpose,
    }
}

#[napi]
pub fn bot_class_policy_reserve_ratio(role: Option<String>) -> f64 {
    spot_index_ground::reserve_ratio(role.as_deref())
}

#[napi]
pub fn bot_class_policy_offensive_mp_reserve(
    supported: bool,
    mana_reserve: f64,
    role: Option<String>,
    pvp: bool,
) -> f64 {
    spot_index_ground::offensive_mp_reserve(supported, mana_reserve, role.as_deref(), pvp)
}

#[napi]
pub fn bot_class_policy_offensive_preference(
    mode: String,
    purpose: String,
    is_drain: bool,
    missing_hp: f64,
    has_living_servitor: bool,
    consumed_mp: f64,
) -> JsOffensivePrefOut {
    let out = spot_index_ground::offensive_preference(
        &mode,
        &purpose,
        is_drain,
        missing_hp,
        has_living_servitor,
        consumed_mp,
    );
    JsOffensivePrefOut {
        score: out.score,
        reasons: out.reasons,
    }
}

#[napi]
pub fn bot_class_policy_buff_useful(
    class_id: Option<f64>,
    role: String,
    effect: Option<String>,
    weapon_kind: Option<String>,
) -> Option<bool> {
    spot_index_ground::buff_useful(class_id, &role, effect.as_deref(), weapon_kind.as_deref())
}

// ============================================================================
// 5. GearMarks (`bot_gear_marks_*`)
// ============================================================================

#[napi(object)]
pub struct JsGearMarksConstants {
    pub max_marks: u32,
    pub max_quotes: u32,
    pub lifetime: Vec<String>,
    pub quote_lifetime: Vec<String>,
}

#[napi(object)]
pub struct JsGearQuote {
    pub town: String,
    pub price: f64,
}

#[napi(object)]
pub struct JsGearQuoteIn {
    pub town: Option<String>,
    pub price: Option<f64>,
}

#[napi(object)]
pub struct JsGearMark {
    pub key: f64,
    pub town: Option<String>,
    pub price: Option<f64>,
}

impl From<JsGearMark> for GearMark {
    fn from(m: JsGearMark) -> Self {
        Self {
            key: m.key,
            town: m.town,
            price: m.price,
        }
    }
}

impl From<GearMark> for JsGearMark {
    fn from(m: GearMark) -> Self {
        Self {
            key: m.key,
            town: m.town,
            price: m.price,
        }
    }
}

#[napi(object)]
pub struct JsWithMarkOut {
    pub gear_marks: Vec<JsGearMark>,
    pub quote: Option<bool>,
    pub dropped_events: Vec<String>,
}

#[napi(object)]
pub struct JsForgetOut {
    pub gear_marks: Option<Vec<JsGearMark>>,
    pub forgot: Option<u32>,
    pub quote: Option<bool>,
}

#[napi(object)]
pub struct JsGearQuoteMark {
    pub key: f64,
    pub town: String,
    pub price: f64,
}

#[napi]
pub fn bot_gear_marks_constants() -> JsGearMarksConstants {
    JsGearMarksConstants {
        max_marks: spot_index_ground::MAX_GEAR_MARKS as u32,
        max_quotes: spot_index_ground::MAX_GEAR_QUOTES as u32,
        lifetime: spot_index_ground::GEAR_MARK_LIFETIME
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        quote_lifetime: spot_index_ground::GEAR_QUOTE_LIFETIME
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
    }
}

#[napi]
pub fn bot_gear_marks_errand_key(
    item_id: Option<f64>,
    product_id: Option<f64>,
    recipe_id: Option<f64>,
) -> Option<f64> {
    spot_index_ground::gear_errand_key(item_id, product_id, recipe_id)
}

#[napi]
pub fn bot_gear_marks_quote_of(town: Option<String>, price: Option<f64>) -> Option<JsGearQuote> {
    spot_index_ground::gear_quote_of(town.as_deref(), price).map(|q| JsGearQuote {
        town: q.town,
        price: q.price,
    })
}

#[napi]
pub fn bot_gear_marks_seller_refused(reason: Option<String>) -> bool {
    spot_index_ground::gear_seller_refused(reason.as_deref())
}

#[napi]
pub fn bot_gear_marks_quote_refused(reason: Option<String>) -> bool {
    spot_index_ground::gear_quote_refused(reason.as_deref())
}

#[napi]
pub fn bot_gear_marks_buy_refusal(code: Option<String>, writer_refused: bool) -> String {
    spot_index_ground::gear_buy_refusal(code.as_deref(), writer_refused).to_string()
}

#[napi]
pub fn bot_gear_marks_with_mark(
    marks: Vec<JsGearMark>,
    key: Option<f64>,
    quote: Option<JsGearQuoteIn>,
) -> Option<JsWithMarkOut> {
    let core_marks: Vec<GearMark> = marks.into_iter().map(GearMark::from).collect();
    let core_quote = match quote {
        None => None,
        Some(q) => {
            let town = q.town?;
            Some(GearQuote {
                town,
                price: q.price.unwrap_or(f64::NAN),
            })
        }
    };
    spot_index_ground::gear_with_mark(&core_marks, key, core_quote.as_ref()).map(|out| {
        JsWithMarkOut {
            gear_marks: out.gear_marks.into_iter().map(JsGearMark::from).collect(),
            quote: out.quote,
            dropped_events: out
                .dropped_events
                .into_iter()
                .map(|s| s.to_string())
                .collect(),
        }
    })
}

#[napi]
pub fn bot_gear_marks_marked(marks: Vec<JsGearMark>, key: Option<f64>) -> bool {
    let core_marks: Vec<GearMark> = marks.into_iter().map(GearMark::from).collect();
    spot_index_ground::gear_marked(&core_marks, key)
}

#[napi]
pub fn bot_gear_marks_refused(
    marks: Vec<JsGearMark>,
    offer_self_id: f64,
    offer_town: Option<String>,
    offer_price: f64,
) -> bool {
    let core_marks: Vec<GearMark> = marks.into_iter().map(GearMark::from).collect();
    spot_index_ground::gear_refused(&core_marks, offer_self_id, offer_town.as_deref(), offer_price)
}

#[napi]
pub fn bot_gear_marks_forget(marks: Vec<JsGearMark>) -> JsForgetOut {
    let core_marks: Vec<GearMark> = marks.into_iter().map(GearMark::from).collect();
    let out = spot_index_ground::gear_forget(&core_marks);
    JsForgetOut {
        gear_marks: out
            .gear_marks
            .map(|v| v.into_iter().map(JsGearMark::from).collect()),
        forgot: out.forgot,
        quote: out.quote,
    }
}

#[napi]
pub fn bot_gear_marks_forget_quotes(marks: Vec<JsGearMark>) -> JsForgetOut {
    let core_marks: Vec<GearMark> = marks.into_iter().map(GearMark::from).collect();
    let out = spot_index_ground::gear_forget_quotes(&core_marks);
    JsForgetOut {
        gear_marks: out
            .gear_marks
            .map(|v| v.into_iter().map(JsGearMark::from).collect()),
        forgot: out.forgot,
        quote: out.quote,
    }
}

#[napi]
pub fn bot_gear_marks_keys(marks: Vec<JsGearMark>) -> Vec<f64> {
    let core_marks: Vec<GearMark> = marks.into_iter().map(GearMark::from).collect();
    spot_index_ground::gear_keys(&core_marks)
}

#[napi]
pub fn bot_gear_marks_quotes(marks: Vec<JsGearMark>) -> Vec<JsGearQuoteMark> {
    let core_marks: Vec<GearMark> = marks.into_iter().map(GearMark::from).collect();
    spot_index_ground::gear_quotes(&core_marks)
        .into_iter()
        .map(|q| JsGearQuoteMark {
            key: q.key,
            town: q.town,
            price: q.price,
        })
        .collect()
}
