//! `worker_threads`-safe Node-API bindings for `l2_bot_population_core::pop_party_support`.

use l2_bot_population_core::pop_party_support::{
    self, GlobalChatStore, HelpBotInput, HelpDutyEval, HelpPartyInput, HelpStore,
    JobRegistryCore, RaidBeginInput, RaidEncounterStore, RaidParticipant, RaidRecord,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ============================================================================
// 1. ClanPartyHelp
// ============================================================================

#[napi(object)]
pub struct JsHelpBotInput {
    pub character_id: f64,
    pub level: f64,
    pub phase: String,
    pub is_static_service: bool,
    pub activity: String,
    pub hp: f64,
    pub has_competition_wait: bool,
    pub has_pvp_encounter: bool,
    pub has_travel: bool,
    pub requires_party: bool,
    pub party_need_required: bool,
    pub has_clan_party_objective: bool,
    pub has_equipment_clan_goal: bool,
    pub has_party_request_clan_goal: bool,
    pub party_request_required: bool,
    pub has_party: bool,
}

impl From<JsHelpBotInput> for HelpBotInput {
    fn from(v: JsHelpBotInput) -> Self {
        Self {
            character_id: v.character_id,
            level: v.level,
            phase: v.phase,
            is_static_service: v.is_static_service,
            activity: v.activity,
            hp: v.hp,
            has_competition_wait: v.has_competition_wait,
            has_pvp_encounter: v.has_pvp_encounter,
            has_travel: v.has_travel,
            requires_party: v.requires_party,
            party_need_required: v.party_need_required,
            has_clan_party_objective: v.has_clan_party_objective,
            has_equipment_clan_goal: v.has_equipment_clan_goal,
            has_party_request_clan_goal: v.has_party_request_clan_goal,
            party_request_required: v.party_request_required,
            has_party: v.has_party,
        }
    }
}

#[napi(object)]
pub struct JsHelpPartyInput {
    pub status: String,
    pub member_count: u32,
    pub party_max_size: f64,
    pub has_clan_goal: bool,
    pub has_travel: bool,
    pub has_acquisition_clan_goal: bool,
}

impl From<JsHelpPartyInput> for HelpPartyInput {
    fn from(v: JsHelpPartyInput) -> Self {
        Self {
            status: v.status,
            member_count: v.member_count,
            party_max_size: v.party_max_size,
            has_clan_goal: v.has_clan_goal,
            has_travel: v.has_travel,
            has_acquisition_clan_goal: v.has_acquisition_clan_goal,
        }
    }
}

#[napi(object)]
pub struct JsHelpDutyEval {
    pub clan_id: f64,
    pub clan_goal_key: String,
    pub eligible: bool,
}

#[napi(object)]
pub struct JsHelpDutyTarget {
    pub clan_id: f64,
    pub clan_goal_key: String,
}

#[napi(object)]
pub struct JsHelpStoreCounts {
    pub pending_count: u32,
    pub duty_count: u32,
    pub any_due: bool,
}

impl From<pop_party_support::HelpStoreCounts> for JsHelpStoreCounts {
    fn from(c: pop_party_support::HelpStoreCounts) -> Self {
        Self {
            pending_count: c.pending_count,
            duty_count: c.duty_count,
            any_due: c.any_due,
        }
    }
}

#[napi(object)]
pub struct JsHelpRequestOut {
    pub added: bool,
    pub counts: JsHelpStoreCounts,
}

#[napi(object)]
pub struct JsHelpObserveOut {
    pub woke: bool,
    pub counts: JsHelpStoreCounts,
}

#[napi(object)]
pub struct JsHelpDueEntry {
    pub seq: f64,
    pub character_id: f64,
    pub clan_id: f64,
    pub counts: JsHelpStoreCounts,
}

#[napi(object)]
pub struct JsHelpBeginProcessOut {
    pub entry: Option<JsHelpDueEntry>,
    pub counts: JsHelpStoreCounts,
}

#[napi(object)]
pub struct JsHelpCompleteOut {
    pub dropped_for_max_tries: bool,
    pub counts: JsHelpStoreCounts,
}

#[napi]
pub fn bot_pop_ps_help_available(
    bot: JsHelpBotInput,
    grouped: bool,
    requesting_help: bool,
) -> bool {
    pop_party_support::is_help_available(&bot.into(), grouped, requesting_help)
}

#[napi]
pub fn bot_pop_ps_help_open_party(party: JsHelpPartyInput) -> bool {
    pop_party_support::is_open_help_party(&party.into())
}

#[napi]
pub fn bot_pop_ps_help_safe_spot(
    member_levels: Vec<f64>,
    spot_min_level: f64,
    spot_max_level: f64,
) -> bool {
    pop_party_support::safe_spot_levels(&member_levels, spot_min_level, spot_max_level)
}

#[napi]
pub fn bot_pop_ps_help_rank_candidates(
    requester_id: f64,
    requester_level: f64,
    candidates: Vec<JsHelpBotInput>,
) -> Vec<u32> {
    let core: Vec<HelpBotInput> = candidates.into_iter().map(Into::into).collect();
    pop_party_support::rank_help_candidates(requester_id, requester_level, &core)
}

#[napi]
#[derive(Default)]
pub struct BotPopPsHelpStore {
    inner: HelpStore,
}

#[napi]
impl BotPopPsHelpStore {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: HelpStore::new(),
        }
    }

    #[napi]
    pub fn reset(&mut self) -> JsHelpStoreCounts {
        self.inner.reset().into()
    }

    #[napi]
    pub fn request(&mut self, character_id: f64, clan_id: f64, now: f64) -> JsHelpRequestOut {
        let (added, counts) = self.inner.request(character_id, clan_id, now);
        JsHelpRequestOut {
            added,
            counts: counts.into(),
        }
    }

    #[napi]
    pub fn duty_targets(&self) -> Vec<JsHelpDutyTarget> {
        self.inner
            .duty_targets()
            .into_iter()
            .map(|t| JsHelpDutyTarget {
                clan_id: t.clan_id,
                clan_goal_key: t.clan_goal_key,
            })
            .collect()
    }

    #[napi]
    pub fn observe(
        &mut self,
        character_id: f64,
        clan_id: f64,
        now: f64,
        bot: Option<JsHelpBotInput>,
        open_party: bool,
        raw_duty: Option<JsHelpDutyEval>,
        duty_evals: Vec<JsHelpDutyEval>,
    ) -> JsHelpObserveOut {
        let bot_core = bot.map(HelpBotInput::from);
        let raw_core = raw_duty.map(|d| HelpDutyEval {
            clan_id: d.clan_id,
            clan_goal_key: d.clan_goal_key,
            eligible: d.eligible,
        });
        let evals_core: Vec<HelpDutyEval> = duty_evals
            .into_iter()
            .map(|d| HelpDutyEval {
                clan_id: d.clan_id,
                clan_goal_key: d.clan_goal_key,
                eligible: d.eligible,
            })
            .collect();
        let out = self.inner.observe(
            character_id,
            clan_id,
            now,
            bot_core.as_ref(),
            open_party,
            raw_core.as_ref(),
            &evals_core,
        );
        JsHelpObserveOut {
            woke: out.woke,
            counts: out.counts.into(),
        }
    }

    #[napi]
    pub fn pending_clan_ids(&self) -> Vec<f64> {
        self.inner.pending_clan_ids()
    }

    #[napi]
    pub fn begin_process_one(
        &mut self,
        now: f64,
        listened_clan_ids: Vec<f64>,
        clan_chat_enabled: bool,
    ) -> JsHelpBeginProcessOut {
        let (entry, counts) =
            self.inner
                .begin_process_one(now, &listened_clan_ids, clan_chat_enabled);
        JsHelpBeginProcessOut {
            entry: entry.map(|e| JsHelpDueEntry {
                seq: e.seq,
                character_id: e.character_id,
                clan_id: e.clan_id,
                counts: e.counts.into(),
            }),
            counts: counts.into(),
        }
    }

    #[napi]
    pub fn drop_entry(&mut self, seq: f64) -> JsHelpStoreCounts {
        self.inner.drop_entry(seq).into()
    }

    #[napi]
    pub fn set_plea_context(
        &mut self,
        seq: f64,
        duty_key: Option<String>,
        duty_clan_id: Option<f64>,
        free_ids: Vec<f64>,
        ready: Option<String>,
    ) -> JsHelpStoreCounts {
        self.inner
            .set_plea_context(seq, duty_key, duty_clan_id, &free_ids, ready)
            .into()
    }

    #[napi]
    pub fn complete_plea(&mut self, seq: f64, helped: bool) -> JsHelpCompleteOut {
        let out = self.inner.complete_plea(seq, helped);
        JsHelpCompleteOut {
            dropped_for_max_tries: out.dropped_for_max_tries,
            counts: out.counts.into(),
        }
    }
}

// ============================================================================
// 2. BackgroundJobRegistry
// ============================================================================

#[napi(object)]
pub struct JsJobSnapshotRow {
    pub name: String,
    pub interval_ms: f64,
    pub offset_ms: f64,
    pub next_due_at: f64,
    pub in_flight: bool,
    pub due: f64,
    pub started: f64,
    pub completed: f64,
    pub skipped: f64,
    pub deferred: f64,
    pub coalesced: f64,
    pub errors: f64,
    pub last_started_at: f64,
    pub last_completed_at: f64,
}

#[napi(object)]
pub struct JsRegistrySnapshot {
    pub running: bool,
    pub started_at: f64,
    pub tick_ms: f64,
    pub registered: u32,
    pub in_flight: u32,
    pub ticks: f64,
    pub due: f64,
    pub started: f64,
    pub completed: f64,
    pub skipped: f64,
    pub deferred: f64,
    pub coalesced: f64,
    pub errors: f64,
    pub jobs: Vec<JsJobSnapshotRow>,
}

#[napi]
pub struct BotPopPsJobRegistry {
    inner: JobRegistryCore,
}

#[napi]
impl BotPopPsJobRegistry {
    #[napi(constructor)]
    pub fn new(tick_ms: f64) -> Self {
        Self {
            inner: JobRegistryCore::new(tick_ms),
        }
    }

    #[napi]
    pub fn tick_ms(&self) -> f64 {
        self.inner.tick_ms
    }

    #[napi]
    pub fn started_at(&self) -> f64 {
        self.inner.started_at
    }

    #[napi]
    pub fn register(&mut self, name: String, interval_ms: f64, offset_ms: f64) -> Result<()> {
        self.inner
            .register(&name, interval_ms, offset_ms)
            .map_err(Error::from_reason)
    }

    #[napi]
    pub fn start(&mut self, started_at: f64) -> bool {
        self.inner.start(started_at)
    }

    #[napi]
    pub fn stop(&mut self) {
        self.inner.stop();
    }

    #[napi]
    pub fn arm_deadline(&mut self, key: String, due_at: f64) -> f64 {
        self.inner.arm_deadline(key, due_at)
    }

    #[napi]
    pub fn cancel_deadline(&mut self, key: String, expected_token_id: Option<f64>) -> bool {
        self.inner.cancel_deadline(&key, expected_token_id)
    }

    #[napi]
    pub fn begin_tick(&mut self, now: f64, diagnostics: bool) -> Option<bool> {
        self.inner.begin_tick(now, diagnostics)
    }

    #[napi]
    pub fn pop_due_deadline(&mut self, now: f64) -> Option<f64> {
        self.inner.pop_due_deadline(now)
    }

    #[napi]
    pub fn collect_due_jobs(&mut self, now: f64, diagnostics: bool) -> Vec<String> {
        self.inner.collect_due_jobs(now, diagnostics)
    }

    #[napi]
    pub fn finish_job(
        &mut self,
        name: String,
        outcome: u32,
        skipped: bool,
        now: f64,
        diagnostics: bool,
    ) {
        self.inner
            .finish_job(&name, outcome as u8, skipped, now, diagnostics);
    }

    #[napi]
    pub fn record_error(&mut self, diagnostics: bool) {
        self.inner.record_error(diagnostics);
    }

    #[napi]
    pub fn snapshot(&self) -> JsRegistrySnapshot {
        let s = self.inner.snapshot();
        JsRegistrySnapshot {
            running: s.running,
            started_at: s.started_at,
            tick_ms: s.tick_ms,
            registered: s.registered,
            in_flight: s.in_flight,
            ticks: s.metrics.ticks,
            due: s.metrics.due,
            started: s.metrics.started,
            completed: s.metrics.completed,
            skipped: s.metrics.skipped,
            deferred: s.metrics.deferred,
            coalesced: s.metrics.coalesced,
            errors: s.metrics.errors,
            jobs: s
                .jobs
                .into_iter()
                .map(|j| JsJobSnapshotRow {
                    name: j.name,
                    interval_ms: j.interval_ms,
                    offset_ms: j.offset_ms,
                    next_due_at: j.next_due_at,
                    in_flight: j.in_flight,
                    due: j.due,
                    started: j.started,
                    completed: j.completed,
                    skipped: j.skipped,
                    deferred: j.deferred,
                    coalesced: j.coalesced,
                    errors: j.errors,
                    last_started_at: j.last_started_at,
                    last_completed_at: j.last_completed_at,
                })
                .collect(),
        }
    }
}

// ============================================================================
// 3. ColdRaidEncounter
// ============================================================================

#[napi(object)]
pub struct JsRaidParticipant {
    pub party_id: String,
    pub at: f64,
}

#[napi(object)]
pub struct JsRaidRecord {
    pub version: u32,
    pub key: String,
    pub boss_template_id: f64,
    pub raid_instance_id: Option<String>,
    pub status: String,
    pub hp: Option<f64>,
    pub has_max_hp: bool,
    pub max_hp: Option<f64>,
    pub participants: Option<Vec<JsRaidParticipant>>,
    pub combat_participant_ids: Option<Vec<f64>>,
    pub revision: f64,
    pub updated_at: f64,
    pub winner_party_id: Option<String>,
    pub defeated_at: Option<f64>,
    pub external_engaged: bool,
    pub reset_at: Option<f64>,
    pub remaining_hp_ratio: Option<f64>,
    pub failure_reason: Option<String>,
    pub failed_at: Option<f64>,
    pub has_failed_party_id: bool,
    pub failed_party_id: Option<String>,
}

impl From<JsRaidRecord> for RaidRecord {
    fn from(r: JsRaidRecord) -> Self {
        Self {
            version: r.version,
            key: r.key,
            boss_template_id: r.boss_template_id,
            raid_instance_id: r.raid_instance_id,
            status: r.status,
            hp: r.hp,
            has_max_hp: r.has_max_hp,
            max_hp: r.max_hp,
            participants: r.participants.map(|list| {
                list.into_iter()
                    .map(|p| RaidParticipant {
                        party_id: p.party_id,
                        at: p.at,
                    })
                    .collect()
            }),
            combat_participant_ids: r.combat_participant_ids,
            revision: r.revision,
            updated_at: r.updated_at,
            winner_party_id: r.winner_party_id,
            defeated_at: r.defeated_at,
            external_engaged: r.external_engaged,
            reset_at: r.reset_at,
            remaining_hp_ratio: r.remaining_hp_ratio,
            failure_reason: r.failure_reason,
            failed_at: r.failed_at,
            has_failed_party_id: r.has_failed_party_id,
            failed_party_id: r.failed_party_id,
        }
    }
}

impl From<RaidRecord> for JsRaidRecord {
    fn from(r: RaidRecord) -> Self {
        Self {
            version: r.version,
            key: r.key,
            boss_template_id: r.boss_template_id,
            raid_instance_id: r.raid_instance_id,
            status: r.status,
            hp: r.hp,
            has_max_hp: r.has_max_hp,
            max_hp: r.max_hp,
            participants: r.participants.map(|list| {
                list.into_iter()
                    .map(|p| JsRaidParticipant {
                        party_id: p.party_id,
                        at: p.at,
                    })
                    .collect()
            }),
            combat_participant_ids: r.combat_participant_ids,
            revision: r.revision,
            updated_at: r.updated_at,
            winner_party_id: r.winner_party_id,
            defeated_at: r.defeated_at,
            external_engaged: r.external_engaged,
            reset_at: r.reset_at,
            remaining_hp_ratio: r.remaining_hp_ratio,
            failure_reason: r.failure_reason,
            failed_at: r.failed_at,
            has_failed_party_id: r.has_failed_party_id,
            failed_party_id: r.failed_party_id,
        }
    }
}

#[napi(object)]
pub struct JsRaidBeginInput {
    pub boss_template_id: f64,
    pub target_npc_id: f64,
    pub instance_id: Option<String>,
    pub world_unavailable: bool,
    pub external_engaged: bool,
    pub timestamp: f64,
    pub authoritative: Option<JsRaidRecord>,
    pub party_snapshot: Option<JsRaidRecord>,
}

#[napi(object)]
pub struct JsRaidBeginOut {
    pub record: JsRaidRecord,
    pub payload_action: u32,
}

#[napi(object)]
pub struct JsRaidRecordOut {
    pub record: JsRaidRecord,
    pub mutates_payload: bool,
    pub clear_payload: bool,
}

#[napi(object)]
pub struct JsRaidFailOut {
    pub failed: JsRaidRecord,
    pub clear_stored_payload: bool,
}

#[napi(object)]
pub struct JsRaidAckOut {
    pub key: String,
    pub committed: bool,
}

#[napi]
pub fn bot_pop_ps_raid_key_for(spot_boss_template_id: f64, target_npc_id: f64) -> Option<String> {
    pop_party_support::raid_key_for(spot_boss_template_id, target_npc_id)
}

#[napi]
#[derive(Default)]
pub struct BotPopPsRaidEncounterStore {
    inner: RaidEncounterStore,
}

#[napi]
impl BotPopPsRaidEncounterStore {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: RaidEncounterStore::new(),
        }
    }

    #[napi]
    pub fn reset(&mut self) {
        self.inner.reset();
    }

    #[napi]
    pub fn begin(
        &mut self,
        draft_id: Option<String>,
        input: JsRaidBeginInput,
    ) -> Option<JsRaidBeginOut> {
        let core_in = RaidBeginInput {
            boss_template_id: input.boss_template_id,
            target_npc_id: input.target_npc_id,
            instance_id: input.instance_id,
            world_unavailable: input.world_unavailable,
            external_engaged: input.external_engaged,
            timestamp: input.timestamp,
            authoritative: input.authoritative.map(Into::into),
            party_snapshot: input.party_snapshot.map(Into::into),
        };
        self.inner
            .begin(draft_id.as_deref(), &core_in)
            .map(|out| JsRaidBeginOut {
                record: out.record.into(),
                payload_action: out.payload_action as u32,
            })
    }

    #[napi]
    pub fn record(
        &mut self,
        draft_id: Option<String>,
        party_id: String,
        shared: JsRaidRecord,
        won: bool,
        encounter_hp: f64,
        encounter_max_hp: f64,
        debug_remaining_hp: f64,
        timestamp: f64,
        participant_ids: Vec<f64>,
    ) -> Option<JsRaidRecordOut> {
        let core_shared: RaidRecord = shared.into();
        self.inner
            .record(
                draft_id.as_deref(),
                &party_id,
                &core_shared,
                won,
                encounter_hp,
                encounter_max_hp,
                debug_remaining_hp,
                timestamp,
                &participant_ids,
            )
            .map(|out| JsRaidRecordOut {
                record: out.record.into(),
                mutates_payload: out.mutates_payload,
                clear_payload: out.clear_payload,
            })
    }

    #[napi]
    pub fn fail(
        &mut self,
        draft_id: Option<String>,
        party_id: Option<String>,
        shared: JsRaidRecord,
        encounter_mob_max_hp: f64,
        timestamp: f64,
        reason: String,
    ) -> Option<JsRaidFailOut> {
        let core_shared: RaidRecord = shared.into();
        self.inner
            .fail(
                draft_id.as_deref(),
                party_id.as_deref(),
                &core_shared,
                encounter_mob_max_hp,
                timestamp,
                &reason,
            )
            .map(|out| JsRaidFailOut {
                failed: out.failed.into(),
                clear_stored_payload: out.clear_stored_payload,
            })
    }

    #[napi]
    pub fn stage_begin(&mut self, key: String, id: String, member_ids: Vec<f64>) -> Result<bool> {
        self.inner
            .stage_begin(&key, &id, &member_ids)
            .map_err(Error::from_reason)
    }

    #[napi]
    pub fn stage_snapshot(&self, id: String, key: String) -> Option<JsRaidRecord> {
        self.inner.stage_snapshot(&id, &key).map(Into::into)
    }

    #[napi]
    pub fn abort(&mut self, id: String) -> Option<String> {
        self.inner.abort(&id)
    }

    #[napi]
    pub fn acknowledge(
        &mut self,
        id: String,
        character_id: f64,
        ok: bool,
    ) -> Option<JsRaidAckOut> {
        self.inner
            .acknowledge(&id, character_id, ok)
            .map(|(key, committed)| JsRaidAckOut { key, committed })
    }
}

// ============================================================================
// 4. BotGlobalChat
// ============================================================================

#[napi(object)]
pub struct JsChatSendCheck {
    pub ok: bool,
    pub last_text: Option<String>,
}

#[napi(object)]
pub struct JsChatCommitOut {
    pub text: String,
    pub next_global_at: f64,
}

#[napi]
#[derive(Default)]
pub struct BotPopPsGlobalChatStore {
    inner: GlobalChatStore,
}

#[napi]
impl BotPopPsGlobalChatStore {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: GlobalChatStore::new(),
        }
    }

    #[napi]
    pub fn reset(&mut self) {
        self.inner.reset();
    }

    #[napi]
    pub fn available(
        &mut self,
        id: f64,
        topic: String,
        now: f64,
        reaction_global_open: bool,
        budget_can_reply: bool,
        topic_interval_ms: f64,
    ) -> bool {
        self.inner.available(
            id,
            &topic,
            now,
            reaction_global_open,
            budget_can_reply,
            topic_interval_ms,
        )
    }

    #[napi]
    pub fn filter_ambient_topics(
        &mut self,
        id: f64,
        topics: Vec<String>,
        now: f64,
        reaction_global_open: bool,
        budget_can_reply: bool,
        topic_interval_ms: f64,
    ) -> Vec<String> {
        self.inner.filter_ambient_topics(
            id,
            &topics,
            now,
            reaction_global_open,
            budget_can_reply,
            topic_interval_ms,
        )
    }

    #[napi]
    pub fn speaker_available(&self, id: f64, now: f64, budget_can_reply: bool) -> bool {
        self.inner.speaker_available(id, now, budget_can_reply)
    }

    #[napi]
    pub fn record_reply(&mut self, id: f64, topic: String, now: f64, min_interval_ms: f64) -> f64 {
        self.inner.record_reply(id, &topic, now, min_interval_ms)
    }

    #[napi]
    pub fn begin_send(
        &mut self,
        id: f64,
        topic: String,
        now: f64,
        reaction_global_open: bool,
        budget_can_reply: bool,
        topic_interval_ms: f64,
    ) -> JsChatSendCheck {
        let out = self.inner.begin_send(
            id,
            &topic,
            now,
            reaction_global_open,
            budget_can_reply,
            topic_interval_ms,
        );
        JsChatSendCheck {
            ok: out.ok,
            last_text: out.last_text,
        }
    }

    #[napi]
    pub fn commit_send(
        &mut self,
        id: f64,
        topic: String,
        templates: Vec<String>,
        voice_line: Option<String>,
        now: f64,
        min_interval_ms: f64,
        rand_pick: f64,
        rand_jitter: f64,
    ) -> JsChatCommitOut {
        let out = self.inner.commit_send(
            id,
            &topic,
            &templates,
            voice_line.as_deref(),
            now,
            min_interval_ms,
            rand_pick,
            rand_jitter,
        );
        JsChatCommitOut {
            text: out.text,
            next_global_at: out.next_global_at,
        }
    }
}
