//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_population_core::route_spots_errands` (`BotRoute`, `SpotProfiles`,
//! `SpotRecords`, `ColdNpcPlanningCatalog`).

use l2_bot_population_core::route_spots_errands::{
    self, AckResult, ArrivedOutcome, ArrivedUnit, HolderLook, NoteTraceKind, NpcCatItemIn,
    NpcCatOffer, NpcCatRawEntryIn, NpcCatRowIn, RecordGateIn, RecordMetaIn, RepelUnit, SpotRecord,
    SpotRecordsStore, TripOccupationIn, VisibleLook,
};
use napi_derive::napi;

// ---------------------------------------------------------------------------
// SpotRecords (`BotPopSpotRecordsStore`, `bot_pop_spot_rec_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsBotPopVisibleLook {
    pub weapon: f64,
    pub glow: f64,
    pub body: f64,
}

#[napi(object)]
pub struct JsBotPopHolderLook {
    pub look: JsBotPopVisibleLook,
    pub people: u32,
}

#[napi(object)]
pub struct JsBotPopSpotRecRecordIn {
    pub contested: Option<f64>,
    pub holder: Option<JsBotPopHolderLook>,
    pub held_seq: Option<f64>,
}

#[napi(object)]
pub struct JsBotPopSpotRecRecordOut {
    pub contested: u32,
    pub holder: JsBotPopHolderLook,
    pub held_seq: Option<f64>,
}

#[napi(object)]
pub struct JsBotPopSpotRecUnitIn {
    pub member_count: u32,
    pub member_looks: Vec<JsBotPopVisibleLook>,
}

#[napi(object)]
pub struct JsBotPopSpotRecRepelUnitIn {
    pub look: JsBotPopVisibleLook,
    pub people: u32,
    pub caution: Option<f64>,
    pub assertiveness: Option<f64>,
}

#[napi(object)]
pub struct JsBotPopSpotRecAckIn {
    pub character_id: f64,
    pub ok: bool,
    pub proposal_id: Option<String>,
}

#[napi(object)]
pub struct JsBotPopSpotRecNoteOut {
    pub trace_kind: u32,
    pub people: u32,
    pub contested: u32,
}

#[inline]
fn map_look_in(v: JsBotPopVisibleLook) -> VisibleLook {
    VisibleLook {
        weapon: v.weapon,
        glow: v.glow,
        body: v.body,
    }
}

#[inline]
fn map_look_out(v: VisibleLook) -> JsBotPopVisibleLook {
    JsBotPopVisibleLook {
        weapon: v.weapon,
        glow: v.glow,
        body: v.body,
    }
}

fn map_record_in(raw: Option<JsBotPopSpotRecRecordIn>) -> Option<SpotRecord> {
    let r = raw?;
    let contested = match r.contested {
        Some(c) if c.is_finite() && c >= 0.0 => c as u32,
        _ => 0,
    };
    let holder = match r.holder {
        Some(h) => HolderLook {
            look: map_look_in(h.look),
            people: h.people,
        },
        None => HolderLook {
            look: VisibleLook::default(),
            people: 0,
        },
    };
    let held_seq = r
        .held_seq
        .filter(|s| s.is_finite() && *s > 0.0)
        .map(|s| s as u64);
    Some(SpotRecord {
        contested,
        holder,
        held_seq,
    })
}

fn map_record_out(r: SpotRecord) -> JsBotPopSpotRecRecordOut {
    JsBotPopSpotRecRecordOut {
        contested: r.contested,
        holder: JsBotPopHolderLook {
            look: map_look_out(r.holder.look),
            people: r.holder.people,
        },
        held_seq: r.held_seq.map(|s| s as f64),
    }
}

fn map_units_in(units: Vec<JsBotPopSpotRecUnitIn>) -> Vec<ArrivedUnit> {
    units
        .into_iter()
        .map(|u| ArrivedUnit {
            member_count: u.member_count,
            member_looks: u.member_looks.into_iter().map(map_look_in).collect(),
        })
        .collect()
}

#[napi]
#[derive(Default)]
pub struct BotPopSpotRecordsStore {
    inner: SpotRecordsStore,
}

#[napi]
impl BotPopSpotRecordsStore {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: SpotRecordsStore::new(),
        }
    }

    #[napi]
    pub fn note(
        &mut self,
        spot_id: String,
        pressure: f64,
        units: Vec<JsBotPopSpotRecUnitIn>,
    ) -> JsBotPopSpotRecNoteOut {
        let core_units = map_units_in(units);
        let out = self.inner.note(&spot_id, pressure, &core_units);
        JsBotPopSpotRecNoteOut {
            trace_kind: match out.trace_kind {
                NoteTraceKind::None => 0,
                NoteTraceKind::Held => 1,
                NoteTraceKind::Cleared => 2,
            },
            people: out.people,
            contested: out.contested,
        }
    }

    #[napi]
    pub fn heard(&mut self, bot_id: f64, proposal_id: Option<String>) -> bool {
        self.inner.heard(bot_id, proposal_id.as_deref())
    }

    #[napi]
    pub fn acked(&mut self, results: Vec<JsBotPopSpotRecAckIn>) -> u32 {
        let core_results: Vec<AckResult> = results
            .into_iter()
            .map(|r| AckResult {
                character_id: r.character_id,
                ok: r.ok,
                proposal_id: r.proposal_id,
            })
            .collect();
        self.inner.acked(&core_results)
    }

    #[napi]
    pub fn repelled_spots(
        &self,
        bot_id: f64,
        own_spot_id: String,
        look: JsBotPopVisibleLook,
        caution: Option<f64>,
        assertiveness: Option<f64>,
    ) -> Option<Vec<String>> {
        self.inner.repelled_spots(
            bot_id,
            &own_spot_id,
            RepelUnit {
                look: map_look_in(look),
                people: 1,
                caution,
                assertiveness,
            },
        )
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }
}

#[napi]
pub fn bot_pop_spot_rec_arrived(
    record: Option<JsBotPopSpotRecRecordIn>,
    pressure: f64,
    units: Vec<JsBotPopSpotRecUnitIn>,
) -> Option<JsBotPopSpotRecRecordOut> {
    let core_rec = map_record_in(record);
    let core_units = map_units_in(units);
    match route_spots_errands::arrived(core_rec.as_ref(), pressure, &core_units) {
        ArrivedOutcome::Clear => None,
        ArrivedOutcome::Unchanged => core_rec.map(map_record_out),
        ArrivedOutcome::Updated(next) => Some(map_record_out(next)),
    }
}

#[napi]
pub fn bot_pop_spot_rec_repels(
    record: Option<JsBotPopSpotRecRecordIn>,
    unit: JsBotPopSpotRecRepelUnitIn,
) -> bool {
    let core_rec = map_record_in(record);
    route_spots_errands::repels(
        core_rec.as_ref(),
        RepelUnit {
            look: map_look_in(unit.look),
            people: unit.people,
            caution: unit.caution,
            assertiveness: unit.assertiveness,
        },
    )
}

// ---------------------------------------------------------------------------
// ColdNpcPlanningCatalog (`bot_pop_npc_cat_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsBotPopNpcCatItemIn {
    pub self_id: f64,
    pub rank: Option<String>,
    pub slot: f64,
}

#[napi(object)]
pub struct JsBotPopNpcCatRawEntryIn {
    pub town: String,
    pub source_id: f64,
    pub self_id: f64,
    pub price: f64,
}

#[napi(object)]
pub struct JsBotPopNpcCatRowIn {
    pub source_type: Option<String>,
    pub source_id: f64,
    pub town: Option<String>,
    pub self_id: f64,
    pub price: f64,
}

#[napi(object)]
pub struct JsBotPopNpcCatOfferOut {
    pub source_type: String,
    pub source_id: f64,
    pub town: String,
    pub self_id: f64,
    pub price: f64,
    pub available: bool,
}

#[napi(object)]
pub struct JsBotPopNpcCatGroupOut {
    pub self_id: f64,
    pub offers: Vec<JsBotPopNpcCatOfferOut>,
}

#[napi(object)]
pub struct JsBotPopNpcCatGroupedOut {
    pub item_count: u32,
    pub offer_count: u32,
    pub groups: Vec<JsBotPopNpcCatGroupOut>,
}

#[inline]
fn map_offer_out(o: NpcCatOffer) -> JsBotPopNpcCatOfferOut {
    JsBotPopNpcCatOfferOut {
        source_type: o.source_type,
        source_id: o.source_id,
        town: o.town,
        self_id: o.self_id,
        price: o.price,
        available: o.available,
    }
}

#[napi]
pub fn bot_pop_npc_cat_build_rows(
    items: Vec<JsBotPopNpcCatItemIn>,
    entries: Vec<JsBotPopNpcCatRawEntryIn>,
) -> Vec<JsBotPopNpcCatOfferOut> {
    let core_items: Vec<NpcCatItemIn> = items
        .into_iter()
        .map(|i| NpcCatItemIn {
            self_id: i.self_id,
            rank: i.rank,
            slot: i.slot,
        })
        .collect();
    let core_entries: Vec<NpcCatRawEntryIn> = entries
        .into_iter()
        .map(|e| NpcCatRawEntryIn {
            town: e.town,
            source_id: e.source_id,
            self_id: e.self_id,
            price: e.price,
        })
        .collect();
    route_spots_errands::build_npc_catalog_rows(&core_items, &core_entries)
        .into_iter()
        .map(map_offer_out)
        .collect()
}

#[napi]
pub fn bot_pop_npc_cat_group_offers(rows: Vec<JsBotPopNpcCatRowIn>) -> JsBotPopNpcCatGroupedOut {
    let core_rows: Vec<NpcCatRowIn> = rows
        .into_iter()
        .map(|r| NpcCatRowIn {
            source_type: r.source_type,
            source_id: r.source_id,
            town: r.town,
            self_id: r.self_id,
            price: r.price,
        })
        .collect();
    let out = route_spots_errands::group_npc_catalog_offers(&core_rows);
    JsBotPopNpcCatGroupedOut {
        item_count: out.item_count,
        offer_count: out.offer_count,
        groups: out
            .groups
            .into_iter()
            .map(|g| JsBotPopNpcCatGroupOut {
                self_id: g.self_id,
                offers: g.offers.into_iter().map(map_offer_out).collect(),
            })
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// SpotProfiles (`bot_pop_spot_prof_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsBotPopSpotProfRewardsOut {
    pub exp: f64,
    pub sp: f64,
    pub adena_min: f64,
    pub adena_max: f64,
}

#[napi(object)]
pub struct JsBotPopSpotProfMobOut {
    pub hp: f64,
    pub damage: f64,
    pub hit_delay_ms: u32,
}

#[napi(object)]
pub struct JsBotPopSpotProfMetricsOut {
    pub avg_level: f64,
    pub spawn_area: Option<f64>,
    pub capacity: Option<f64>,
    pub local_until_level: Option<f64>,
    pub rewards: JsBotPopSpotProfRewardsOut,
    pub mob: JsBotPopSpotProfMobOut,
    pub risk: f64,
}

#[napi]
pub fn bot_pop_spot_prof_metrics(
    min_level: f64,
    raw_avg_level: f64,
    density: f64,
    spawn_area: f64,
    capacity: f64,
    local_until_level: f64,
) -> JsBotPopSpotProfMetricsOut {
    let m = route_spots_errands::spot_profile_metrics(
        min_level,
        raw_avg_level,
        density,
        spawn_area,
        capacity,
        local_until_level,
    );
    JsBotPopSpotProfMetricsOut {
        avg_level: m.avg_level,
        spawn_area: m.spawn_area,
        capacity: m.capacity,
        local_until_level: m.local_until_level,
        rewards: JsBotPopSpotProfRewardsOut {
            exp: m.rewards.exp,
            sp: m.rewards.sp,
            adena_min: m.rewards.adena_min,
            adena_max: m.rewards.adena_max,
        },
        mob: JsBotPopSpotProfMobOut {
            hp: m.mob.hp,
            damage: m.mob.damage,
            hit_delay_ms: m.mob.hit_delay_ms,
        },
        risk: m.risk,
    }
}

#[napi]
pub fn bot_pop_spot_prof_economic_hunt_fits(
    avg_level: f64,
    min_level: f64,
    state_level: f64,
) -> bool {
    route_spots_errands::economic_hunt_spot_fits(avg_level, min_level, state_level)
}

// ---------------------------------------------------------------------------
// BotRoute (`bot_pop_route_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsBotPopRecordGateOut {
    pub material_evacuation: bool,
    pub should_skip: bool,
}

#[napi(object)]
pub struct JsBotPopRecordMetaOut {
    pub mode: String,
    pub region_name: String,
    pub reason: String,
    pub cause: Option<String>,
}

#[napi]
pub fn bot_pop_route_is_outleveled_ground(
    max_level: f64,
    avg_level: f64,
    bot_level: f64,
    deep_blue_gap: f64,
) -> bool {
    route_spots_errands::is_outleveled_ground(max_level, avg_level, bot_level, deep_blue_gap)
}

#[napi]
pub fn bot_pop_route_occupation_holds(
    leaf_activity: Option<String>,
    ground_id: Option<String>,
    is_excluded: bool,
    empty_ground: Option<String>,
    held_spot_id: Option<String>,
    outleveled: bool,
) -> bool {
    route_spots_errands::occupation_holds(
        leaf_activity.as_deref(),
        ground_id.as_deref(),
        is_excluded,
        empty_ground.as_deref(),
        held_spot_id.as_deref(),
        outleveled,
    )
}

#[napi]
pub fn bot_pop_route_no_hunt_here(
    ground_id: Option<String>,
    is_excluded: bool,
    empty_ground: Option<String>,
) -> bool {
    route_spots_errands::no_hunt_here(
        ground_id.as_deref(),
        is_excluded,
        empty_ground.as_deref(),
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_pop_route_record_gate(
    party_route: bool,
    selected_id: String,
    current_id: Option<String>,
    party_spot_id: Option<String>,
    repairing_party_position: bool,
    chosen_material_route: bool,
    is_craft_objective: bool,
    shared_spot_id: Option<String>,
) -> JsBotPopRecordGateOut {
    let out = route_spots_errands::record_gate(&RecordGateIn {
        party_route,
        selected_id,
        current_id,
        party_spot_id,
        repairing_party_position,
        chosen_material_route,
        is_craft_objective,
        shared_spot_id,
    });
    JsBotPopRecordGateOut {
        material_evacuation: out.material_evacuation,
        should_skip: out.should_skip,
    }
}

#[napi]
pub fn bot_pop_route_record_meta(
    party_route: bool,
    selected_name: Option<String>,
    state_region: Option<String>,
    unsafe_ground: bool,
    has_spot_backoff: bool,
    active_equipment_plan: bool,
    repairing_party_position: bool,
) -> JsBotPopRecordMetaOut {
    let out = route_spots_errands::record_meta(&RecordMetaIn {
        party_route,
        selected_name,
        state_region,
        unsafe_ground,
        has_spot_backoff,
        active_equipment_plan,
        repairing_party_position,
    });
    JsBotPopRecordMetaOut {
        mode: out.mode,
        region_name: out.region_name,
        reason: out.reason,
        cause: out.cause,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_pop_route_trip_occupation_holds(
    held_occupation: Option<String>,
    leaf_activity: Option<String>,
    leaf_id: Option<String>,
    ground_id: Option<String>,
    ground_excluded: bool,
    empty_ground: Option<String>,
    held_spot_id: Option<String>,
    ground_max_level: f64,
    ground_avg_level: f64,
    bot_level: f64,
    deep_blue_gap: f64,
) -> bool {
    route_spots_errands::trip_occupation_holds(&TripOccupationIn {
        held_occupation,
        leaf_activity,
        leaf_id,
        ground_id,
        ground_excluded,
        empty_ground,
        held_spot_id,
        ground_max_level,
        ground_avg_level,
        bot_level,
        deep_blue_gap,
    })
}

#[napi]
pub fn bot_pop_route_trip_should_ask_empty(
    ground_id: Option<String>,
    ground_excluded: bool,
    empty_ground: Option<String>,
    ground_max_level: f64,
    ground_avg_level: f64,
    bot_level: f64,
    deep_blue_gap: f64,
) -> bool {
    route_spots_errands::trip_should_ask_empty(
        ground_id.as_deref(),
        ground_excluded,
        empty_ground.as_deref(),
        ground_max_level,
        ground_avg_level,
        bot_level,
        deep_blue_gap,
    )
}
