//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_cold_resolver_core::clan_core_services`.

use l2_cold_resolver_core::clan_core_services as core;
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. ClanCrestService
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsBmpHeaderResult {
    pub ok: bool,
    pub code: Option<String>,
    pub width: u32,
    pub height: u32,
    pub bits_per_pixel: u32,
}

#[napi]
pub fn cold_res_cs_validate_bmp_header(data: Buffer, kind: String) -> JsBmpHeaderResult {
    match core::validate_bmp_header(data.as_ref(), &kind) {
        Ok(info) => JsBmpHeaderResult {
            ok: true,
            code: None,
            width: info.width,
            height: info.height,
            bits_per_pixel: info.bits_per_pixel,
        },
        Err(err) => {
            let code = match err {
                core::BmpHeaderError::UnknownKind => "unknown_kind",
                core::BmpHeaderError::InvalidBmp => "invalid_bmp",
                core::BmpHeaderError::UnexpectedGeometry => "unexpected_geometry",
            };
            JsBmpHeaderResult {
                ok: false,
                code: Some(code.to_string()),
                width: 0,
                height: 0,
                bits_per_pixel: 0,
            }
        }
    }
}

#[napi]
pub fn cold_res_cs_bmp_to_dxt1_dds(data: Buffer) -> Option<Buffer> {
    core::bmp_to_dxt1_dds(data.as_ref()).map(Buffer::from)
}

#[napi]
pub fn cold_res_cs_rgba_to_dxt1_dds(data: Buffer, width: f64, height: f64) -> Result<Buffer> {
    core::rgba_to_dxt1_dds(data.as_ref(), width, height)
        .map(Buffer::from)
        .map_err(|err| match err {
            core::RgbaCrestError::UnexpectedGeometry => Error::new(
                Status::InvalidArg,
                format!("unexpected clan crest geometry: {width}x{height}"),
            ),
            core::RgbaCrestError::UnexpectedPixelBytes => Error::new(
                Status::InvalidArg,
                format!("unexpected clan crest pixel bytes: {}", data.len()),
            ),
        })
}

// ---------------------------------------------------------------------------
// 2. ClanContextAssembler
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsCsGoalTargetInput {
    pub member_id: Option<f64>,
    pub member_name: Option<String>,
    pub item_id: Option<f64>,
    pub item_name: Option<String>,
    pub level: Option<f64>,
}

#[napi(object)]
pub struct JsCsGoalInput {
    pub goal_key: Option<String>,
    pub order_id: Option<f64>,
    pub goal_type: Option<String>,
    pub status: Option<String>,
    pub target: Option<JsCsGoalTargetInput>,
    pub item_id: Option<f64>,
    pub item_name: Option<String>,
    pub progress: Option<f64>,
    pub required: Option<f64>,
    pub plan_kind: Option<String>,
    pub plan_reason_code: Option<String>,
    pub last_reason_code: Option<String>,
    pub catastrophic_failures: Option<f64>,
    pub created_at: Option<f64>,
    pub updated_at: Option<f64>,
}

#[napi(object)]
pub struct JsCsGoalEventInput {
    pub event_type: Option<String>,
    pub goal_type: Option<String>,
    pub order_id: Option<f64>,
    pub plan: Option<String>,
    pub reason_code: Option<String>,
    pub occurred_at: Option<f64>,
    pub payload_json: Option<String>,
    pub payload_goal: Option<JsCsGoalInput>,
}

#[napi(object)]
pub struct JsCsCompactTarget {
    pub member_id: Option<f64>,
    pub member_name: Option<String>,
    pub item_id: Option<f64>,
    pub item_name: Option<String>,
    pub level: Option<f64>,
}

#[napi(object)]
pub struct JsCsCompactGoal {
    pub id: String,
    #[napi(js_name = "type")]
    pub goal_type: String,
    pub status: String,
    pub target: Option<JsCsCompactTarget>,
    pub progress: f64,
    pub required: f64,
    pub plan: String,
    pub reason: String,
    pub failures: f64,
    pub created_at: Option<f64>,
    pub updated_at: Option<f64>,
}

#[napi(object)]
pub struct JsCsGoalEpisode {
    pub id: String,
    #[napi(js_name = "type")]
    pub goal_type: String,
    pub target: Option<JsCsCompactTarget>,
    pub started_at: f64,
    pub updated_at: f64,
    pub progress: f64,
    pub required: f64,
    pub plans: Vec<String>,
    pub reasons: Vec<String>,
    pub outcome: String,
}

#[napi(object)]
pub struct JsCsHistoryResult {
    pub current_episode: Option<JsCsGoalEpisode>,
    pub previous_goals: Vec<JsCsGoalEpisode>,
}

#[napi(object)]
pub struct JsCsLearnedConstraint {
    pub plan: String,
    pub reason: String,
    pub count: u32,
    pub latest_at: f64,
}

#[napi(object)]
pub struct JsCsRecentEvent {
    #[napi(js_name = "type")]
    pub event_type: String,
    pub goal: String,
    pub plan: String,
    pub reason: String,
    pub at: f64,
}

#[napi(object)]
pub struct JsCsClanLevelsSummary {
    pub min: f64,
    pub max: f64,
    pub average: f64,
}

#[napi(object)]
pub struct JsCsClanWarehouseSummary {
    pub adena: f64,
    pub item_stacks: u32,
}

#[napi(object)]
pub struct JsCsAssembleBaseResult {
    pub clan_available: u32,
    pub clan_levels: Option<JsCsClanLevelsSummary>,
    pub warehouse: JsCsClanWarehouseSummary,
    pub current_goal: Option<JsCsCompactGoal>,
    pub history: JsCsHistoryResult,
    pub learned_constraints: Vec<JsCsLearnedConstraint>,
    pub recent_meaningful_events: Vec<JsCsRecentEvent>,
}

fn convert_goal_input(g: JsCsGoalInput) -> core::GoalInput {
    core::GoalInput {
        goal_key: g.goal_key.unwrap_or_default(),
        order_id: g.order_id.unwrap_or(0.0),
        goal_type: g.goal_type.unwrap_or_default(),
        status: g.status.unwrap_or_default(),
        target: g.target.map(|t| core::GoalTargetInput {
            member_id: t.member_id.unwrap_or(0.0),
            member_name: t.member_name.unwrap_or_default(),
            item_id: t.item_id.unwrap_or(0.0),
            item_name: t.item_name.unwrap_or_default(),
            level: t.level.unwrap_or(0.0),
        }),
        item_id: g.item_id.unwrap_or(0.0),
        item_name: g.item_name.unwrap_or_default(),
        progress: g.progress.unwrap_or(0.0),
        required: g.required.unwrap_or(0.0),
        plan_kind: g.plan_kind.unwrap_or_default(),
        plan_reason_code: g.plan_reason_code.unwrap_or_default(),
        last_reason_code: g.last_reason_code.unwrap_or_default(),
        catastrophic_failures: g.catastrophic_failures.unwrap_or(0.0),
        created_at: g.created_at.unwrap_or(0.0),
        updated_at: g.updated_at.unwrap_or(0.0),
    }
}

fn convert_events(events: Vec<JsCsGoalEventInput>) -> Vec<core::GoalEventInput> {
    events
        .into_iter()
        .map(|e| core::GoalEventInput {
            event_type: e.event_type.unwrap_or_default(),
            goal_type: e.goal_type.unwrap_or_default(),
            order_id: e.order_id.unwrap_or(0.0),
            plan: e.plan.unwrap_or_default(),
            reason_code: e.reason_code.unwrap_or_default(),
            occurred_at: e.occurred_at.unwrap_or(0.0),
            payload_json: e.payload_json,
            payload_goal: e.payload_goal.map(convert_goal_input),
        })
        .collect()
}

fn map_target(t: core::CompactTarget) -> JsCsCompactTarget {
    JsCsCompactTarget {
        member_id: t.member_id,
        member_name: t.member_name,
        item_id: t.item_id,
        item_name: t.item_name,
        level: t.level,
    }
}

fn map_episode(ep: core::GoalEpisode) -> JsCsGoalEpisode {
    JsCsGoalEpisode {
        id: ep.id,
        goal_type: ep.goal_type,
        target: ep.target.map(map_target),
        started_at: ep.started_at,
        updated_at: ep.updated_at,
        progress: ep.progress,
        required: ep.required,
        plans: ep.plans,
        reasons: ep.reasons,
        outcome: ep.outcome,
    }
}

fn map_history(h: core::HistoryResult) -> JsCsHistoryResult {
    JsCsHistoryResult {
        current_episode: h.current_episode.map(map_episode),
        previous_goals: h.previous_goals.into_iter().map(map_episode).collect(),
    }
}

fn map_constraints(items: Vec<core::LearnedConstraint>) -> Vec<JsCsLearnedConstraint> {
    items
        .into_iter()
        .map(|c| JsCsLearnedConstraint {
            plan: c.plan,
            reason: c.reason,
            count: c.count,
            latest_at: c.latest_at,
        })
        .collect()
}

#[napi]
pub fn cold_res_cs_history_from_events(
    events: Vec<JsCsGoalEventInput>,
    current_goal: Option<JsCsGoalInput>,
) -> JsCsHistoryResult {
    let core_events = convert_events(events);
    let core_goal = current_goal.map(convert_goal_input);
    map_history(core::history_from_events(&core_events, core_goal.as_ref()))
}

#[napi]
pub fn cold_res_cs_learned_constraints(
    events: Vec<JsCsGoalEventInput>,
) -> Vec<JsCsLearnedConstraint> {
    let core_events = convert_events(events);
    map_constraints(core::learned_constraints(&core_events))
}

#[napi]
pub fn cold_res_cs_assemble_context_base(
    events: Vec<JsCsGoalEventInput>,
    current_goal: Option<JsCsGoalInput>,
    member_levels: Float64Array,
    member_is_cold_free: Vec<bool>,
    warehouse_self_ids: Float64Array,
    warehouse_amounts: Float64Array,
) -> JsCsAssembleBaseResult {
    let core_events = convert_events(events);
    let core_goal = current_goal.map(convert_goal_input);
    let base = core::assemble_context_base(
        &core_events,
        core_goal.as_ref(),
        member_levels.as_ref(),
        &member_is_cold_free,
        warehouse_self_ids.as_ref(),
        warehouse_amounts.as_ref(),
    );

    JsCsAssembleBaseResult {
        clan_available: base.clan_available,
        clan_levels: base.clan_levels.map(|l| JsCsClanLevelsSummary {
            min: l.min,
            max: l.max,
            average: l.average,
        }),
        warehouse: JsCsClanWarehouseSummary {
            adena: base.warehouse.adena,
            item_stacks: base.warehouse.item_stacks,
        },
        current_goal: base.current_goal.map(|g| JsCsCompactGoal {
            id: g.id,
            goal_type: g.goal_type,
            status: g.status,
            target: g.target.map(map_target),
            progress: g.progress,
            required: g.required,
            plan: g.plan,
            reason: g.reason,
            failures: g.failures,
            created_at: g.created_at,
            updated_at: g.updated_at,
        }),
        history: map_history(base.history),
        learned_constraints: map_constraints(base.learned_constraints),
        recent_meaningful_events: base
            .recent_meaningful_events
            .into_iter()
            .map(|e| JsCsRecentEvent {
                event_type: e.event_type,
                goal: e.goal,
                plan: e.plan,
                reason: e.reason,
                at: e.at,
            })
            .collect(),
    }
}
