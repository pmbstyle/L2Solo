//! Quest Service, Declarative Quest Adapter (`l2-quest-core`), `QuestList` (0x63/0x80),
//! and `QuestAbort` (0x64).
//!
//! # Adding Further Quests
//!
//! All pure-data declarative quests from `l2_quest_core::beginner_defs` and
//! `l2_quest_core::low_level_defs` (including Q258 "Bring Wolf Pelts" on Trader Lector)
//! are automatically registered via [`DeclarativeQuestHandler`].
//!
//! To add scripted, mid-level, or profession quests without changing framework code,
//! implement [`QuestHandler`] and push the boxed handler inside `QuestRegistry::build`.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_play_sound, ConsoleParam,
};
use l2_c4_protocol::social_responses::encode_quest_list;
use l2_quest_core::beginner_defs;
use l2_quest_core::beginner_reward::NewbiePolicy;
use l2_quest_core::declarative::{
    self, ActorContext, DeclarativeMeta, DeclarativeQuestDef, NameLookup, QuestOutcome,
    QuestStatus, QuestStepSpec,
};
use l2_quest_core::forest_watch::{self, ForestContext, ForestMeta};
use l2_quest_core::low_level_defs;
use l2_quest_core::registry::disabled_reason;
use l2_clan_core::clan_rules_ext::{
    alliance_is_chest, evaluate_clan_sp_reward, ALLIANCE_DROP_CHANCE, ALLIANCE_HERBS,
    ALLIANCE_NPC_ALTAR, ALLIANCE_NPC_ATHREA, ALLIANCE_NPC_KALIS, ALLIANCE_NPC_RODEMAI,
    ALLIANCE_SP_REWARD, AMBITION_CORPSES, AMBITION_EGGS, AMBITION_GOLEM, AMBITION_ID,
    AMBITION_SP_REWARD, CLAN_QUEST_EXP_REWARD, Q501_KILL_NPCS as CLAN_Q501_KILL_NPCS,
    Q503_KILL_NPCS as CLAN_Q503_KILL_NPCS,
};
use l2_cold_world_core::rewards::{c4_quest_reward_experience, quest_adena_rate, quest_rates};
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::LoadedWorldData;
use crate::persistence::{
    AddItemSpec, CharacterQuestRecord, QuestStepCommitOutcome, QuestStepExtras, WorldStore,
};

use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::send_npc_html;
use super::*;

use super::quest_adapters::QuestHookTarget;

const CONSOLE_EARNED_ADENA: i32 = 52;
const CONSOLE_EARNED_AMOUNT_OF: i32 = 53;
const CONSOLE_EARNED_ITEM: i32 = 54;
const CONSOLE_EARNED_EXP_AND_SP: i32 = 95;
const CONSOLE_PARAM_NUMBER: i32 = 1;
const CONSOLE_PARAM_ITEM: i32 = 3;
pub(super) const MAX_RETALK_DEPTH: usize = 4;

/// Generic quest handler interface so declarative and future scripted quests share one runtime.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement `QuestHandler`",
    label = "expected a `Send + Sync` quest handler (`QuestHandler`)",
    note = "Reuse the declarative quest runtime adapter or implement `QuestHandler: Send + Sync`."
)]
pub(super) trait QuestHandler: Send + Sync {
    fn id(&self) -> i32;
    fn name(&self) -> &str;
    fn npcs(&self) -> &[i32];
    fn start_npcs(&self) -> &[i32];
    fn kill_npcs(&self) -> &[i32];
    fn client_journal(&self) -> bool {
        true
    }
    /// Whether `client_condition_override` needs inventory `item_counts` from storage.
    fn has_client_condition(&self) -> bool {
        false
    }
    /// Optional client journal condition override (e.g. Q420 Little Wing maps cond 3 -> 2).
    fn client_condition_override(
        &self,
        _ctx: &ActorContext,
        _row: &CharacterQuestRecord,
    ) -> Option<i32> {
        None
    }
    /// Optional direct talk executor for rich quest families (`scripted`, `mid_quest`, `second_prof`).
    #[allow(clippy::too_many_arguments)]
    fn run_talk(
        &self,
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _conn_id: u64,
        _char_id: i64,
        _npc_id: i32,
        _outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        None
    }
    /// Optional direct event executor for rich quest families.
    #[allow(clippy::too_many_arguments)]
    fn run_event(
        &self,
        _runtime: &GameRuntime,
        _state: &mut WorldState,
        _conn_id: u64,
        _char_id: i64,
        _npc_id: i32,
        _event: &str,
        _outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        None
    }
    /// Optional direct kill executor for rich quest families.
    #[allow(clippy::too_many_arguments)]
    fn run_kill(
        &self,
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _conn_id: u64,
        _char_id: i64,
        _npc_id: i32,
        _hook: QuestHookTarget,
        _outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        false
    }
    /// Optional direct attack hook executor for rich quest families.
    #[allow(clippy::too_many_arguments)]
    fn run_attack(
        &self,
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _conn_id: u64,
        _char_id: i64,
        _npc_id: i32,
        _hook: QuestHookTarget,
        _outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        false
    }
    /// Optional direct skill-see hook executor for rich quest families.
    #[allow(clippy::too_many_arguments)]
    fn run_skill_see(
        &self,
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _conn_id: u64,
        _char_id: i64,
        _npc_id: i32,
        _hook: QuestHookTarget,
        _outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        false
    }
    /// Optional direct summon-death hook executor for rich quest families.
    #[allow(clippy::too_many_arguments)]
    fn run_summon_death(
        &self,
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _conn_id: u64,
        _char_id: i64,
        _pet_npc_id: i32,
        _hook: QuestHookTarget,
        _outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        false
    }
    /// Optional direct abort executor for rich quest families.
    fn run_abort(
        &self,
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _conn_id: u64,
        _char_id: i64,
        _outbound: &mut Vec<OutboundCmd>,
    ) -> Option<bool> {
        None
    }
    fn can_talk(&self, ctx: &ActorContext, npc_id: i32) -> bool;
    fn can_talk_with_states(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        _quest_states: &[CharacterQuestRecord],
    ) -> bool {
        self.can_talk(ctx, npc_id)
    }
    fn can_talk_with_subclass(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        quest_states: &[CharacterQuestRecord],
        _is_subclass: bool,
    ) -> bool {
        self.can_talk_with_states(ctx, npc_id, quest_states)
    }
    fn event_permits_npc(&self, event: &str, npc_id: i32) -> bool;
    fn on_talk(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        names: &WorldNameLookup<'_>,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome;
    fn on_talk_with_states(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        _quest_states: &[CharacterQuestRecord],
        names: &WorldNameLookup<'_>,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        self.on_talk(ctx, npc_id, names, rng)
    }
    fn on_event(
        &self,
        ctx: &ActorContext,
        event: &str,
        names: &WorldNameLookup<'_>,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome;
    fn on_event_at_npc(
        &self,
        ctx: &ActorContext,
        _npc_id: i32,
        event: &str,
        _quest_states: &[CharacterQuestRecord],
        names: &WorldNameLookup<'_>,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        self.on_event(ctx, event, names, rng)
    }
    fn on_kill(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome;
    /// NPC template ids whose hits trigger `on_attack` (pre-cutover
    /// `QuestService.attackQuests`, e.g. Q230/Q421 second-prof trials).
    fn attack_npcs(&self) -> &[i32] {
        &[]
    }
    /// NPC template ids whose casts trigger `on_skill_see` (`skillQuests`,
    /// e.g. Q216).
    fn skill_npcs(&self) -> &[i32] {
        &[]
    }
    /// Whether `on_summon_death` is dispatched for this handler
    /// (`QuestService.onSummonDeath`).
    fn supports_summon_death(&self) -> bool {
        false
    }
    /// Kill-adjacent quest hook: a player/summon hit on `npc_id` for `damage`.
    fn on_attack(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        damage: i32,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let _ = (ctx, npc_id, damage, rng);
        QuestOutcome::None
    }
    /// Kill-adjacent quest hook: `skill_id` was cast on `npc_id`.
    fn on_skill_see(&self, ctx: &ActorContext, npc_id: i32, skill_id: i32) -> QuestOutcome {
        let _ = (ctx, npc_id, skill_id);
        QuestOutcome::None
    }
    /// Kill-adjacent quest hook: the player's summon/pet `pet_npc_id` died.
    fn on_summon_death(&self, ctx: &ActorContext, pet_npc_id: i32) -> QuestOutcome {
        let _ = (ctx, pet_npc_id);
        QuestOutcome::None
    }
    fn on_abort(&self, ctx: &ActorContext) -> QuestStepSpec;
}

struct DeclarativeQuestHandler {
    def: &'static DeclarativeQuestDef,
    meta: DeclarativeMeta,
}

impl DeclarativeQuestHandler {
    fn new(def: &'static DeclarativeQuestDef) -> Self {
        let meta = declarative::compiled_meta(def);
        Self { def, meta }
    }
}

impl QuestHandler for DeclarativeQuestHandler {
    fn id(&self) -> i32 {
        self.def.id
    }

    fn name(&self) -> &str {
        &self.def.name
    }

    fn npcs(&self) -> &[i32] {
        &self.meta.npcs
    }

    fn start_npcs(&self) -> &[i32] {
        &self.meta.start_npcs
    }

    fn kill_npcs(&self) -> &[i32] {
        &self.meta.kill_npcs
    }

    fn client_condition_override(
        &self,
        _ctx: &ActorContext,
        _row: &CharacterQuestRecord,
    ) -> Option<i32> {
        (self.id() == 325).then_some(1)
    }

    fn can_talk(&self, ctx: &ActorContext, npc_id: i32) -> bool {
        declarative::can_talk_at(self.def, ctx, npc_id)
    }

    fn event_permits_npc(&self, event: &str, npc_id: i32) -> bool {
        declarative::event_npc(self.def, event) == Some(npc_id)
    }

    fn on_talk(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        names: &WorldNameLookup<'_>,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let mut r = rng;
        declarative::on_talk(self.def, ctx, npc_id, names, &mut r)
    }

    fn on_event(
        &self,
        ctx: &ActorContext,
        event: &str,
        names: &WorldNameLookup<'_>,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let mut r = rng;
        declarative::on_event(self.def, ctx, event, names, &mut r)
    }

    fn on_kill(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let mut r = rng;
        declarative::on_kill(self.def, ctx, npc_id, &mut r)
    }

    fn on_abort(&self, ctx: &ActorContext) -> QuestStepSpec {
        declarative::on_abort(self.def, ctx)
    }
}

struct NoopNames;

impl NameLookup for NoopNames {
    fn item_name(&self, id: i32) -> String {
        format!("item {id}")
    }
    fn npc_name(&self, id: i32) -> String {
        format!("NPC {id}")
    }
}

struct ForestWatchHandler {
    id: i32,
    meta: ForestMeta,
}

impl ForestWatchHandler {
    fn new(id: i32) -> Option<Self> {
        let meta = forest_watch::meta(id)?;
        Some(Self { id, meta })
    }

    fn forest_context(
        &self,
        ctx: &ActorContext,
        quest_states: &[CharacterQuestRecord],
    ) -> ForestContext {
        let cond = ctx
            .variables
            .get("cond")
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|n| n.is_finite())
            .map(|n| n as i32)
            .unwrap_or(0);
        let kills = forest_watch::decode_kills_var(
            ctx.variables.get("kills_json").map(String::as_str),
        );
        let prev_completed = self.meta.prev_id.is_some_and(|pid| {
            quest_states
                .iter()
                .any(|r| r.quest_id == pid && r.state == "completed")
        });
        let next_started_or_completed = self.meta.next_id.is_some_and(|nid| {
            quest_states
                .iter()
                .any(|r| r.quest_id == nid && (r.state == "started" || r.state == "completed"))
        });
        ForestContext {
            status: ctx.status,
            cond,
            kills,
            variables: ctx.variables.clone(),
            level: ctx.level,
            quest_adena_rate: ctx.quest_adena_rate,
            unequipped_counts: ctx.unequipped_item_counts.clone(),
            prev_completed,
            next_started_or_completed,
        }
    }
}

impl QuestHandler for ForestWatchHandler {
    fn id(&self) -> i32 {
        self.id
    }

    fn name(&self) -> &str {
        self.meta.name
    }

    fn npcs(&self) -> &[i32] {
        &self.meta.npcs
    }

    fn start_npcs(&self) -> &[i32] {
        &self.meta.start_npcs
    }

    fn kill_npcs(&self) -> &[i32] {
        &self.meta.kill_npcs
    }

    fn client_journal(&self) -> bool {
        false
    }

    fn can_talk(&self, ctx: &ActorContext, npc_id: i32) -> bool {
        let fctx = self.forest_context(ctx, &[]);
        forest_watch::can_talk(self.id, &fctx, npc_id)
    }

    fn can_talk_with_states(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        quest_states: &[CharacterQuestRecord],
    ) -> bool {
        let fctx = self.forest_context(ctx, quest_states);
        forest_watch::can_talk(self.id, &fctx, npc_id)
    }

    fn event_permits_npc(&self, event: &str, npc_id: i32) -> bool {
        forest_watch::event_npcs(self.id, event).contains(&npc_id)
    }

    fn on_talk(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        names: &WorldNameLookup<'_>,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        self.on_talk_with_states(ctx, npc_id, &[], names, rng)
    }

    fn on_talk_with_states(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        quest_states: &[CharacterQuestRecord],
        names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let fctx = self.forest_context(ctx, quest_states);
        match forest_watch::on_talk(self.id, &fctx, npc_id, names) {
            Some(html) => QuestOutcome::HtmlOnly { html },
            None => QuestOutcome::None,
        }
    }

    fn on_event(
        &self,
        ctx: &ActorContext,
        event: &str,
        names: &WorldNameLookup<'_>,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let npc_id = self.meta.start_npcs.first().copied().unwrap_or(0);
        self.on_event_at_npc(ctx, npc_id, event, &[], names, rng)
    }

    fn on_event_at_npc(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        event: &str,
        quest_states: &[CharacterQuestRecord],
        names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let fctx = self.forest_context(ctx, quest_states);
        forest_watch::on_event(self.id, &fctx, npc_id, event, names)
    }

    fn on_kill(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let fctx = self.forest_context(ctx, &[]);
        forest_watch::on_kill(self.id, &fctx, npc_id)
    }

    fn on_abort(&self, ctx: &ActorContext) -> QuestStepSpec {
        let fctx = self.forest_context(ctx, &[]);
        let npc_id = self.meta.npcs.first().copied().unwrap_or(0);
        match forest_watch::on_event(self.id, &fctx, npc_id, "abandon", &NoopNames) {
            QuestOutcome::Abort { step, .. } => step,
            _ => QuestStepSpec {
                takes: Vec::new(),
                gives: Vec::new(),
                exp: 0,
                sp: 0,
                status: QuestStatus::Created,
                variables: BTreeMap::new(),
                beginner_received: None,
            },
        }
    }
}

pub(super) struct WorldNameLookup<'a> {
    pub(super) world_data: &'a LoadedWorldData,
}

impl NameLookup for WorldNameLookup<'_> {
    fn item_name(&self, id: i32) -> String {
        u32::try_from(id)
            .ok()
            .and_then(|uid| self.world_data.item_wire.get(&uid))
            .map(|w| w.name.clone())
            .unwrap_or_else(|| format!("item {id}"))
    }

    fn npc_name(&self, id: i32) -> String {
        u32::try_from(id)
            .ok()
            .and_then(|uid| self.world_data.npc_templates.get(&uid))
            .map(|n| n.name.clone())
            .unwrap_or_else(|| format!("NPC {id}"))
    }
}

#[cfg(test)]
pub(super) mod test_hooks {
    use super::*;
    use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

    pub(crate) const TEST_QUEST_ID: i32 = 990_001;
    pub(crate) const TEST_ATTACK_NPC: i32 = 794;

    static ATTACK_CALLS: AtomicUsize = AtomicUsize::new(0);
    static SKILL_SEE_CALLS: AtomicUsize = AtomicUsize::new(0);
    static SUMMON_DEATH_CALLS: AtomicUsize = AtomicUsize::new(0);
    static ATTACK_DAMAGE: AtomicI32 = AtomicI32::new(0);
    static ATTACK_NPC: AtomicI32 = AtomicI32::new(0);
    static SKILL_ID: AtomicI32 = AtomicI32::new(0);
    static PET_SELF_ID: AtomicI32 = AtomicI32::new(0);
    static HOOK_TEST_LOCK: Mutex<()> = Mutex::new(());

    /// Serializes tests that inspect the shared counters across modules.
    pub(crate) fn lock() -> std::sync::MutexGuard<'static, ()> {
        HOOK_TEST_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn reset() {
        ATTACK_CALLS.store(0, Ordering::SeqCst);
        SKILL_SEE_CALLS.store(0, Ordering::SeqCst);
        SUMMON_DEATH_CALLS.store(0, Ordering::SeqCst);
        ATTACK_DAMAGE.store(0, Ordering::SeqCst);
        ATTACK_NPC.store(0, Ordering::SeqCst);
        SKILL_ID.store(0, Ordering::SeqCst);
        PET_SELF_ID.store(0, Ordering::SeqCst);
    }

    pub(crate) fn attack_calls() -> usize {
        ATTACK_CALLS.load(Ordering::SeqCst)
    }
    pub(crate) fn skill_see_calls() -> usize {
        SKILL_SEE_CALLS.load(Ordering::SeqCst)
    }
    pub(crate) fn summon_death_calls() -> usize {
        SUMMON_DEATH_CALLS.load(Ordering::SeqCst)
    }
    pub(crate) fn attack_damage() -> i32 {
        ATTACK_DAMAGE.load(Ordering::SeqCst)
    }
    pub(crate) fn attack_npc() -> i32 {
        ATTACK_NPC.load(Ordering::SeqCst)
    }
    pub(crate) fn skill_id() -> i32 {
        SKILL_ID.load(Ordering::SeqCst)
    }
    pub(crate) fn pet_self_id() -> i32 {
        PET_SELF_ID.load(Ordering::SeqCst)
    }

    /// Test-only handler verifying the generic hook dispatch; it is only ever
    /// `started` for tests that seed quest id `990001`.
    pub(super) struct TestHookHandler;

    const NO_NPCS: &[i32] = &[];
    const ATTACK_NPCS: &[i32] = &[TEST_ATTACK_NPC];
    const SKILL_NPCS: &[i32] = &[TEST_ATTACK_NPC];

    impl QuestHandler for TestHookHandler {
        fn id(&self) -> i32 {
            TEST_QUEST_ID
        }
        fn name(&self) -> &str {
            "Hook Dispatch Test"
        }
        fn npcs(&self) -> &[i32] {
            NO_NPCS
        }
        fn start_npcs(&self) -> &[i32] {
            NO_NPCS
        }
        fn kill_npcs(&self) -> &[i32] {
            NO_NPCS
        }
        fn client_journal(&self) -> bool {
            false
        }
        fn attack_npcs(&self) -> &[i32] {
            ATTACK_NPCS
        }
        fn skill_npcs(&self) -> &[i32] {
            SKILL_NPCS
        }
        fn supports_summon_death(&self) -> bool {
            true
        }
        fn can_talk(&self, _ctx: &ActorContext, _npc_id: i32) -> bool {
            false
        }
        fn event_permits_npc(&self, _event: &str, _npc_id: i32) -> bool {
            false
        }
        fn on_talk(
            &self,
            _ctx: &ActorContext,
            _npc_id: i32,
            _names: &WorldNameLookup<'_>,
            _rng: &mut dyn FnMut() -> f64,
        ) -> QuestOutcome {
            QuestOutcome::None
        }
        fn on_event(
            &self,
            _ctx: &ActorContext,
            _event: &str,
            _names: &WorldNameLookup<'_>,
            _rng: &mut dyn FnMut() -> f64,
        ) -> QuestOutcome {
            QuestOutcome::None
        }
        fn on_kill(
            &self,
            _ctx: &ActorContext,
            _npc_id: i32,
            _rng: &mut dyn FnMut() -> f64,
        ) -> QuestOutcome {
            QuestOutcome::None
        }
        fn on_attack(
            &self,
            _ctx: &ActorContext,
            npc_id: i32,
            damage: i32,
            _rng: &mut dyn FnMut() -> f64,
        ) -> QuestOutcome {
            ATTACK_CALLS.fetch_add(1, Ordering::SeqCst);
            ATTACK_NPC.store(npc_id, Ordering::SeqCst);
            ATTACK_DAMAGE.store(damage, Ordering::SeqCst);
            QuestOutcome::None
        }
        fn on_skill_see(&self, _ctx: &ActorContext, npc_id: i32, skill_id: i32) -> QuestOutcome {
            let _ = npc_id;
            SKILL_SEE_CALLS.fetch_add(1, Ordering::SeqCst);
            SKILL_ID.store(skill_id, Ordering::SeqCst);
            QuestOutcome::None
        }
        fn on_summon_death(&self, _ctx: &ActorContext, pet_npc_id: i32) -> QuestOutcome {
            SUMMON_DEATH_CALLS.fetch_add(1, Ordering::SeqCst);
            PET_SELF_ID.store(pet_npc_id, Ordering::SeqCst);
            QuestOutcome::None
        }
        fn on_abort(&self, _ctx: &ActorContext) -> QuestStepSpec {
            QuestStepSpec {
                takes: Vec::new(),
                gives: Vec::new(),
                exp: 0,
                sp: 0,
                status: QuestStatus::Created,
                variables: BTreeMap::new(),
                beginner_received: None,
            }
        }
    }
}

/// Clan quest handler for C4 Q501 (Proof of Clan Alliance) and Q503 (Pursuit of Clan Ambition).
/// Both require the character to be the clan leader of a qualifying clan (Lv3+ for Q501,
/// Lv4+ for Q503) and award scaled SP through `evaluate_clan_sp_reward` with zero EXP.
struct ClanQuestHandler {
    quest_id: i32,
}

impl ClanQuestHandler {
    const Q501_ID: i32 = 501;
    const Q503_ID: i32 = AMBITION_ID as i32;
    const Q501_NPCS: [i32; 4] = [
        ALLIANCE_NPC_RODEMAI as i32,
        ALLIANCE_NPC_ALTAR as i32,
        ALLIANCE_NPC_ATHREA as i32,
        ALLIANCE_NPC_KALIS as i32,
    ];
    const Q501_START_NPCS: [i32; 1] = [ALLIANCE_NPC_RODEMAI as i32];
    const Q501_KILL_NPCS: [i32; 8] = [
        CLAN_Q501_KILL_NPCS[0] as i32,
        CLAN_Q501_KILL_NPCS[1] as i32,
        CLAN_Q501_KILL_NPCS[2] as i32,
        CLAN_Q501_KILL_NPCS[3] as i32,
        CLAN_Q501_KILL_NPCS[4] as i32,
        CLAN_Q501_KILL_NPCS[5] as i32,
        CLAN_Q501_KILL_NPCS[6] as i32,
        CLAN_Q501_KILL_NPCS[7] as i32,
    ];
    const Q503_NPCS: [i32; 10] = [7760, 7645, 7764, 7868, 7761, 7762, 7763, 7512, 7766, 7765];
    const Q503_START_NPCS: [i32; 1] = [7760];
    const Q503_KILL_NPCS: [i32; 11] = [
        CLAN_Q503_KILL_NPCS[0] as i32,
        CLAN_Q503_KILL_NPCS[1] as i32,
        CLAN_Q503_KILL_NPCS[2] as i32,
        CLAN_Q503_KILL_NPCS[3] as i32,
        CLAN_Q503_KILL_NPCS[4] as i32,
        CLAN_Q503_KILL_NPCS[5] as i32,
        CLAN_Q503_KILL_NPCS[6] as i32,
        CLAN_Q503_KILL_NPCS[7] as i32,
        CLAN_Q503_KILL_NPCS[8] as i32,
        CLAN_Q503_KILL_NPCS[9] as i32,
        CLAN_Q503_KILL_NPCS[10] as i32,
    ];

    const Q501_ATHREA_HITS_REQUIRED: i32 = 4;

    fn min_clan_level(quest_id: i32) -> Option<i32> {
        match quest_id {
            Self::Q501_ID => Some(3),
            Self::Q503_ID | 504 => Some(4),
            _ => None,
        }
    }

    fn q501_ready_to_finish(ctx: &ActorContext) -> bool {
        ctx.item_counts.get(&3873).copied().unwrap_or(0) >= 1
    }

    fn q501_has_herbs_and_blood(ctx: &ActorContext) -> bool {
        ctx.item_counts.get(&3832).copied().unwrap_or(0) >= 1
            && ctx.item_counts.get(&3833).copied().unwrap_or(0) >= 1
            && ctx.item_counts.get(&3834).copied().unwrap_or(0) >= 1
            && ctx.item_counts.get(&3835).copied().unwrap_or(0) >= 1
    }

    fn q501_athrea_hits(ctx: &ActorContext) -> i32 {
        ctx.variables
            .get("athrea_hits")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(0)
    }

    fn q503_has_eggs(ctx: &ActorContext) -> bool {
        AMBITION_EGGS
            .iter()
            .all(|&(id, need)| ctx.item_counts.get(&(id as i32)).copied().unwrap_or(0) >= need as i64)
    }

    fn q503_has_golem_items(ctx: &ActorContext) -> bool {
        AMBITION_GOLEM
            .iter()
            .all(|&(id, need)| ctx.item_counts.get(&(id as i32)).copied().unwrap_or(0) >= need as i64)
    }

    fn q503_corpse_done_key(corpse_key: &str) -> String {
        format!("{corpse_key}_done")
    }

    fn q503_corpse_done(ctx: &ActorContext, corpse_key: &str) -> bool {
        let key = Self::q503_corpse_done_key(corpse_key);
        ctx.variables.get(&key).map(String::as_str) == Some("1")
    }

    fn step_with(
        ctx: &ActorContext,
        status: QuestStatus,
        cond: &str,
        takes: Vec<(i32, i64)>,
        gives: Vec<(i32, i64)>,
        sp: i64,
    ) -> QuestStepSpec {
        let mut variables = ctx.variables.clone();
        variables.insert("cond".to_string(), cond.to_string());
        QuestStepSpec {
            takes,
            gives,
            exp: CLAN_QUEST_EXP_REWARD,
            sp,
            status,
            variables,
            beginner_received: None,
        }
    }
}

impl QuestHandler for ClanQuestHandler {
    fn id(&self) -> i32 {
        self.quest_id
    }

    fn name(&self) -> &str {
        match self.quest_id {
            Self::Q501_ID => "Proof of Clan Alliance",
            _ => "Pursuit of Clan Ambition",
        }
    }

    fn npcs(&self) -> &[i32] {
        match self.quest_id {
            Self::Q501_ID => &Self::Q501_NPCS,
            _ => &Self::Q503_NPCS,
        }
    }

    fn start_npcs(&self) -> &[i32] {
        match self.quest_id {
            Self::Q501_ID => &Self::Q501_START_NPCS,
            _ => &Self::Q503_START_NPCS,
        }
    }

    fn kill_npcs(&self) -> &[i32] {
        match self.quest_id {
            Self::Q501_ID => &Self::Q501_KILL_NPCS,
            _ => &Self::Q503_KILL_NPCS,
        }
    }

    fn can_talk(&self, ctx: &ActorContext, npc_id: i32) -> bool {
        if !self.npcs().contains(&npc_id) {
            return false;
        }
        match ctx.status {
            QuestStatus::Created => self.start_npcs().contains(&npc_id),
            QuestStatus::Started => true,
            QuestStatus::Completed => false,
        }
    }

    fn event_permits_npc(&self, event: &str, npc_id: i32) -> bool {
        match (self.quest_id, npc_id, event) {
            (Self::Q501_ID, 7756, "start" | "accept" | "complete") => true,
            (Self::Q501_ID, 7757, "pledge") => true,
            (Self::Q501_ID, 7758, "blood") => true,
            (Self::Q501_ID, 7759, "symbols" | "exchange") => true,
            (Self::Q503_ID, 7760, "start" | "accept" | "complete") => true,
            (Self::Q503_ID, 7645, "martien") => true,
            (Self::Q503_ID, 7512, "coin") => true,
            (Self::Q503_ID, 7764, "recipe" | "balthazar") => true,
            (Self::Q503_ID, 7765, "coffer") => true,
            (Self::Q503_ID, 7868, "rodemai") => true,
            (Self::Q503_ID, id, ev) => AMBITION_CORPSES
                .iter()
                .any(|c| c.npc as i32 == id && c.key == ev),
            _ => false,
        }
    }

    fn on_talk(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        match (self.quest_id, ctx.status, npc_id) {
            (Self::Q501_ID, QuestStatus::Created, 7756) => QuestOutcome::HtmlOnly {
                html: "<html><body>Sir Kristof Rodemai:<br>A clan leader of at least level 3 may undertake the Proof of Clan Alliance.<br><a action=\"bypass -h quest 501 accept\">Accept quest</a></body></html>".to_string(),
            },
            (Self::Q501_ID, QuestStatus::Started, 7756) if Self::q501_ready_to_finish(ctx) => {
                QuestOutcome::HtmlOnly {
                    html: "<html><body>Sir Kristof Rodemai:<br>You carry the Voucher of Faith. Present it to receive the Proof of Alliance.<br><a action=\"bypass -h quest 501 complete\">Complete quest</a></body></html>".to_string(),
                }
            }
            (Self::Q501_ID, QuestStatus::Started, 7756) => QuestOutcome::HtmlOnly {
                html: "<html><body>Sir Kristof Rodemai:<br>Speak with Witch Kalis once you have gathered the Herbs of Harit, Vanor, and Oel Mahum, along with Blood of Eva.</body></html>".to_string(),
            },
            (Self::Q501_ID, QuestStatus::Started, 7757) => {
                let symbols = ctx.item_counts.get(&3837).copied().unwrap_or(0);
                if symbols < 3
                    && ctx.item_counts.get(&3872).copied().unwrap_or(0) < 1
                    && !Self::q501_ready_to_finish(ctx)
                {
                    QuestOutcome::HtmlOnly {
                        html: "<html><body>Statue of Offering:<br>Pledge loyalty to receive a Symbol of Loyalty.<br><a action=\"bypass -h quest 501 pledge\">Pledge loyalty</a></body></html>".to_string(),
                    }
                } else {
                    QuestOutcome::HtmlOnly {
                        html: "<html><body>Statue of Offering:<br>Your clan has already gathered the Symbols of Loyalty.</body></html>".to_string(),
                    }
                }
            }
            (Self::Q501_ID, QuestStatus::Started, 7758) => {
                let hits = Self::q501_athrea_hits(ctx);
                if ctx.item_counts.get(&3835).copied().unwrap_or(0) < 1
                    && hits >= Self::Q501_ATHREA_HITS_REQUIRED
                {
                    QuestOutcome::HtmlOnly {
                        html: "<html><body>Athrea:<br>You have passed the trial of the Boxes of Athrea.<br><a action=\"bypass -h quest 501 blood\">Receive Blood of Eva</a></body></html>".to_string(),
                    }
                } else {
                    QuestOutcome::HtmlOnly {
                        html: format!(
                            "<html><body>Athrea:<br>Open the Boxes of Athrea to earn the Blood of Eva ({hits}/{}).</body></html>",
                            Self::Q501_ATHREA_HITS_REQUIRED
                        ),
                    }
                }
            }
            (Self::Q501_ID, QuestStatus::Started, 7759) => {
                if Self::q501_has_herbs_and_blood(ctx) {
                    QuestOutcome::HtmlOnly {
                        html: "<html><body>Witch Kalis:<br>You have all the ingredients.<br><a action=\"bypass -h quest 501 exchange\">Brew Potion and receive Voucher of Faith</a></body></html>".to_string(),
                    }
                } else if ctx.item_counts.get(&3837).copied().unwrap_or(0) >= 3
                    && ctx.item_counts.get(&3872).copied().unwrap_or(0) < 1
                    && !Self::q501_ready_to_finish(ctx)
                {
                    QuestOutcome::HtmlOnly {
                        html: "<html><body>Witch Kalis:<br>Present the three Symbols of Loyalty to receive the Antidote Recipe.<br><a action=\"bypass -h quest 501 symbols\">Offer Symbols of Loyalty</a></body></html>".to_string(),
                    }
                } else {
                    QuestOutcome::HtmlOnly {
                        html: "<html><body>Witch Kalis:<br>Bring me the Herb of Harit, Herb of Vanor, Herb of Oel Mahum, and Blood of Eva.</body></html>".to_string(),
                    }
                }
            }
            (Self::Q503_ID, QuestStatus::Created, 7760) => QuestOutcome::HtmlOnly {
                html: "<html><body>Sir Gustav Athebaldt:<br>A clan leader of at least level 4 may undertake the Pursuit of Clan Ambition.<br><a action=\"bypass -h quest 503 accept\">Accept quest</a></body></html>".to_string(),
            },
            (Self::Q503_ID, QuestStatus::Started, 7760)
                if ctx.item_counts.get(&3869).copied().unwrap_or(0) >= 1 =>
            {
                QuestOutcome::HtmlOnly {
                    html: "<html><body>Sir Gustav Athebaldt:<br>You hold the Scepter of Judgment. Complete the trial for the Seal of Aspiration.<br><a action=\"bypass -h quest 503 complete\">Complete quest</a></body></html>".to_string(),
                }
            }
            (Self::Q503_ID, QuestStatus::Started, 7760) => QuestOutcome::HtmlOnly {
                html: "<html><body>Sir Gustav Athebaldt:<br>Follow my letters to Martien, Balthazar, and Sir Eric Rodemai, then return with the Scepter of Judgment.</body></html>".to_string(),
            },
            (Self::Q503_ID, QuestStatus::Started, 7645) if Self::q503_has_eggs(ctx) => {
                QuestOutcome::HtmlOnly {
                    html: "<html><body>Martien:<br>You have collected the required wyrm and drake eggs.<br><a action=\"bypass -h quest 503 martien\">Deliver eggs</a></body></html>".to_string(),
                }
            }
            (Self::Q503_ID, QuestStatus::Started, 7512)
                if ctx.item_counts.get(&3843).copied().unwrap_or(0) >= 1 =>
            {
                QuestOutcome::HtmlOnly {
                    html: "<html><body>Head Blacksmith Kusto:<br>You carry Kurtz's Brooch of the Magpie.<br><a action=\"bypass -h quest 503 coin\">Exchange for Black Anvil Coin</a></body></html>".to_string(),
                }
            }
            (Self::Q503_ID, QuestStatus::Started, 7764) => {
                let mut links = String::new();
                if ctx.item_counts.get(&3871).copied().unwrap_or(0) >= 1
                    && ctx.item_counts.get(&3838).copied().unwrap_or(0) < 1
                {
                    links.push_str("<br><a action=\"bypass -h quest 503 recipe\">Exchange Black Anvil Coin for Recipe: Titan's Powerstone</a>");
                }
                if Self::q503_has_golem_items(ctx) {
                    links.push_str("<br><a action=\"bypass -h quest 503 balthazar\">Deliver materials</a>");
                }
                if links.is_empty() {
                    QuestOutcome::HtmlOnly {
                        html: "<html><body>Balthazar:<br>Bring me Titan's Powerstones and Nebulite Crystals, or a Black Anvil Coin for the recipe.</body></html>".to_string(),
                    }
                } else {
                    QuestOutcome::HtmlOnly {
                        html: format!("<html><body>Balthazar:<br>How shall we proceed?{links}</body></html>"),
                    }
                }
            }
            (Self::Q503_ID, QuestStatus::Started, 7765)
                if ctx.item_counts.get(&3847).copied().unwrap_or(0) >= 6
                    && ctx.item_counts.get(&3869).copied().unwrap_or(0) < 1 =>
            {
                QuestOutcome::HtmlOnly {
                    html: "<html><body>Imperial Coffer:<br>Insert the six Imperial Keys.<br><a action=\"bypass -h quest 503 coffer\">Open coffer</a></body></html>".to_string(),
                }
            }
            (Self::Q503_ID, QuestStatus::Started, 7766) => QuestOutcome::HtmlOnly {
                html: "<html><body>Cleo:<br>Seek Sir Eric Rodemai and gather six Imperial Keys for the Imperial Coffer.</body></html>".to_string(),
            },
            (Self::Q503_ID, QuestStatus::Started, 7868)
                if ctx.item_counts.get(&3868).copied().unwrap_or(0) >= 1
                    && ctx.item_counts.get(&3869).copied().unwrap_or(0) < 1 =>
            {
                QuestOutcome::HtmlOnly {
                    html: "<html><body>Sir Eric Rodemai:<br>Take the Scepter of Judgment back to Sir Gustav Athebaldt.<br><a action=\"bypass -h quest 503 rodemai\">Receive Scepter of Judgment</a></body></html>".to_string(),
                }
            }
            (Self::Q503_ID, QuestStatus::Started, id) => {
                if let Some(corpse) = AMBITION_CORPSES.iter().find(|c| c.npc as i32 == id) {
                    if !Self::q503_corpse_done(ctx, corpse.key) {
                        QuestOutcome::HtmlOnly {
                            html: format!(
                                "<html><body>Fallen Hunter:<br>Search the body for supplies.<br><a action=\"bypass -h quest 503 {}\">Search corpse</a></body></html>",
                                corpse.key
                            ),
                        }
                    } else {
                        QuestOutcome::HtmlOnly {
                            html: "<html><body>Fallen Hunter:<br>Nothing remains here.</body></html>".to_string(),
                        }
                    }
                } else {
                    QuestOutcome::HtmlOnly {
                        html: "<html><body>You are not currently on this step of the clan quest.</body></html>".to_string(),
                    }
                }
            }
            _ => QuestOutcome::HtmlOnly {
                html: "<html><body>You are not currently on this step of the clan quest.</body></html>".to_string(),
            },
        }
    }

    fn on_event(
        &self,
        ctx: &ActorContext,
        event: &str,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let cur_cond = ctx.variables.get("cond").map(String::as_str).unwrap_or("1");
        match (self.quest_id, ctx.status, event) {
            (Self::Q501_ID, QuestStatus::Created, "accept") => QuestOutcome::ApplyStep {
                step: Self::step_with(ctx, QuestStatus::Started, "1", vec![], vec![], 0),
                sound: Some("ItemSound.quest_accept"),
                html: Some("<html><body>Sir Kristof Rodemai:<br>Seek Witch Kalis and gather the three herbs and Blood of Eva.</body></html>".to_string()),
                retalk: false,
            },
            (Self::Q501_ID, QuestStatus::Started, "pledge")
                if ctx.item_counts.get(&3837).copied().unwrap_or(0) < 3
                    && ctx.item_counts.get(&3872).copied().unwrap_or(0) < 1
                    && !Self::q501_ready_to_finish(ctx) =>
            {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Started,
                        cur_cond,
                        vec![],
                        vec![(3837, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_itemget"),
                    html: Some("<html><body>Statue of Offering:<br>Your pledge is accepted. Take this Symbol of Loyalty.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q501_ID, QuestStatus::Started, "symbols")
                if ctx.item_counts.get(&3837).copied().unwrap_or(0) >= 3
                    && ctx.item_counts.get(&3872).copied().unwrap_or(0) < 1
                    && !Self::q501_ready_to_finish(ctx) =>
            {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Started,
                        cur_cond,
                        vec![(3837, 3)],
                        vec![(3872, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_middle"),
                    html: Some("<html><body>Witch Kalis:<br>Here is the Antidote Recipe. Gather the three herbs and Blood of Eva.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q501_ID, QuestStatus::Started, "blood")
                if ctx.item_counts.get(&3835).copied().unwrap_or(0) < 1
                    && Self::q501_athrea_hits(ctx) >= Self::Q501_ATHREA_HITS_REQUIRED =>
            {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Started,
                        cur_cond,
                        vec![],
                        vec![(3835, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_itemget"),
                    html: Some("<html><body>Athrea:<br>Take this Blood of Eva to Witch Kalis.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q501_ID, QuestStatus::Started, "exchange") if Self::q501_has_herbs_and_blood(ctx) => {
                let mut takes = vec![(3832, 1), (3833, 1), (3834, 1), (3835, 1)];
                if ctx.item_counts.get(&3872).copied().unwrap_or(0) >= 1 {
                    takes.push((3872, 1));
                }
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Started,
                        "2",
                        takes,
                        vec![(3889, 1), (3873, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_middle"),
                    html: Some("<html><body>Witch Kalis:<br>Take this Voucher of Faith back to Sir Kristof Rodemai.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q501_ID, QuestStatus::Started, "complete") if Self::q501_ready_to_finish(ctx) => {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Completed,
                        "0",
                        vec![(3873, 1)],
                        vec![(3874, 1)],
                        i64::from(ALLIANCE_SP_REWARD),
                    ),
                    sound: Some("ItemSound.quest_finish"),
                    html: Some("<html><body>Sir Kristof Rodemai:<br>Your clan has proven its alliance. Take this Proof of Alliance!</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q503_ID, QuestStatus::Created, "accept") => QuestOutcome::ApplyStep {
                step: Self::step_with(
                    ctx,
                    QuestStatus::Started,
                    "1",
                    vec![],
                    vec![(3866, 1)],
                    0,
                ),
                sound: Some("ItemSound.quest_accept"),
                html: Some("<html><body>Sir Gustav Athebaldt:<br>Take my first letter to Martien in Giran.</body></html>".to_string()),
                retalk: false,
            },
            (Self::Q503_ID, QuestStatus::Started, "martien") if Self::q503_has_eggs(ctx) => {
                let mut takes: Vec<(i32, i64)> = AMBITION_EGGS
                    .iter()
                    .map(|&(id, need)| (id as i32, need as i64))
                    .collect();
                if ctx.item_counts.get(&3866).copied().unwrap_or(0) >= 1 {
                    takes.push((3866, 1));
                }
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Started,
                        "2",
                        takes,
                        vec![(3867, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_middle"),
                    html: Some("<html><body>Martien:<br>Well done. Take the second letter onward to Balthazar.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q503_ID, QuestStatus::Started, "coin")
                if ctx.item_counts.get(&3843).copied().unwrap_or(0) >= 1 =>
            {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Started,
                        cur_cond,
                        vec![(3843, 1)],
                        vec![(3871, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_itemget"),
                    html: Some("<html><body>Head Blacksmith Kusto:<br>Accept this Black Anvil Coin in remembrance of Kurtz.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q503_ID, QuestStatus::Started, "recipe")
                if ctx.item_counts.get(&3871).copied().unwrap_or(0) >= 1
                    && ctx.item_counts.get(&3838).copied().unwrap_or(0) < 1 =>
            {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Started,
                        cur_cond,
                        vec![(3871, 1)],
                        vec![(3838, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_itemget"),
                    html: Some("<html><body>Balthazar:<br>Take this Recipe: Titan's Powerstone.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q503_ID, QuestStatus::Started, "balthazar") if Self::q503_has_golem_items(ctx) => {
                let mut takes: Vec<(i32, i64)> = AMBITION_GOLEM
                    .iter()
                    .map(|&(id, need)| (id as i32, need as i64))
                    .collect();
                if ctx.item_counts.get(&3867).copied().unwrap_or(0) >= 1 {
                    takes.push((3867, 1));
                }
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Started,
                        "3",
                        takes,
                        vec![(3868, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_middle"),
                    html: Some("<html><body>Balthazar:<br>Deliver this third letter to Sir Eric Rodemai.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q503_ID, QuestStatus::Started, "coffer")
                if ctx.item_counts.get(&3847).copied().unwrap_or(0) >= 6
                    && ctx.item_counts.get(&3869).copied().unwrap_or(0) < 1 =>
            {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Started,
                        "4",
                        vec![(3847, 6)],
                        vec![(3869, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_middle"),
                    html: Some("<html><body>Imperial Coffer:<br>You recover the Scepter of Judgment.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q503_ID, QuestStatus::Started, "rodemai")
                if ctx.item_counts.get(&3868).copied().unwrap_or(0) >= 1
                    && ctx.item_counts.get(&3869).copied().unwrap_or(0) < 1 =>
            {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Started,
                        "4",
                        vec![(3868, 1)],
                        vec![(3869, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_middle"),
                    html: Some("<html><body>Sir Eric Rodemai:<br>Bring this Scepter of Judgment back to Sir Gustav Athebaldt.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q503_ID, QuestStatus::Started, "complete")
                if ctx.item_counts.get(&3869).copied().unwrap_or(0) >= 1 =>
            {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        ctx,
                        QuestStatus::Completed,
                        "0",
                        vec![(3869, 1)],
                        vec![(3870, 1)],
                        i64::from(AMBITION_SP_REWARD),
                    ),
                    sound: Some("ItemSound.quest_finish"),
                    html: Some("<html><body>Sir Gustav Athebaldt:<br>Your clan is worthy of ambition. Accept this Seal of Aspiration!</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q503_ID, QuestStatus::Started, ev) => {
                let Some(corpse) = AMBITION_CORPSES.iter().find(|c| c.key == ev) else {
                    return QuestOutcome::None;
                };
                if Self::q503_corpse_done(ctx, corpse.key) {
                    return QuestOutcome::None;
                }
                let gives: Vec<(i32, i64)> = corpse
                    .give
                    .iter()
                    .map(|&(id, amt)| (id as i32, i64::from(amt)))
                    .collect();
                let mut step = Self::step_with(ctx, QuestStatus::Started, cur_cond, vec![], gives, 0);
                step.variables
                    .insert(Self::q503_corpse_done_key(corpse.key), "1".to_string());
                QuestOutcome::ApplyStep {
                    step,
                    sound: Some("ItemSound.quest_itemget"),
                    html: Some("<html><body>Fallen Hunter:<br>You recovered what remained on the body.</body></html>".to_string()),
                    retalk: false,
                }
            }
            _ => QuestOutcome::None,
        }
    }

    fn on_kill(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        if ctx.status != QuestStatus::Started {
            return QuestOutcome::None;
        }
        let cur_cond = ctx.variables.get("cond").map(String::as_str).unwrap_or("1");
        match self.quest_id {
            Self::Q501_ID => {
                if alliance_is_chest(f64::from(npc_id)) {
                    if ctx.item_counts.get(&3835).copied().unwrap_or(0) >= 1 {
                        return QuestOutcome::None;
                    }
                    let hits = Self::q501_athrea_hits(ctx);
                    if hits >= Self::Q501_ATHREA_HITS_REQUIRED {
                        return QuestOutcome::None;
                    }
                    let mut step =
                        Self::step_with(ctx, QuestStatus::Started, cur_cond, vec![], vec![], 0);
                    step.variables
                        .insert("athrea_hits".to_string(), (hits + 1).to_string());
                    return QuestOutcome::ApplyStep {
                        step,
                        sound: Some("ItemSound.quest_itemget"),
                        html: None,
                        retalk: false,
                    };
                }
                let Some(herb) = ALLIANCE_HERBS.iter().find(|h| h.npc_id as i32 == npc_id) else {
                    return QuestOutcome::None;
                };
                if ctx.item_counts.get(&(herb.item_id as i32)).copied().unwrap_or(0) >= 1 {
                    return QuestOutcome::None;
                }
                if rng() < ALLIANCE_DROP_CHANCE {
                    QuestOutcome::ApplyStep {
                        step: Self::step_with(
                            ctx,
                            QuestStatus::Started,
                            cur_cond,
                            vec![],
                            vec![(herb.item_id as i32, 1)],
                            0,
                        ),
                        sound: Some("ItemSound.quest_itemget"),
                        html: None,
                        retalk: false,
                    }
                } else {
                    QuestOutcome::None
                }
            }
            Self::Q503_ID => {
                let (item_id, cap, chance) = match npc_id {
                    137 => (3841, 10, 0.5),
                    243 | 282 => (3842, 10, 0.5),
                    285 => {
                        if ctx.item_counts.get(&3839).copied().unwrap_or(0) < 10 {
                            (3839, 10, 0.5)
                        } else {
                            (3841, 10, 0.5)
                        }
                    }
                    5178 => (3840, 10, 1.0),
                    654 | 656 => {
                        if ctx.item_counts.get(&3846).copied().unwrap_or(0) < 10 {
                            (3846, 10, 0.5)
                        } else {
                            (3844, 10, 0.5)
                        }
                    }
                    668 => (3846, 10, 0.5),
                    5179 | 5180 | 5181 => (3847, 6, 0.5),
                    _ => return QuestOutcome::None,
                };
                if ctx.item_counts.get(&item_id).copied().unwrap_or(0) >= cap {
                    return QuestOutcome::None;
                }
                if rng() < chance {
                    QuestOutcome::ApplyStep {
                        step: Self::step_with(
                            ctx,
                            QuestStatus::Started,
                            cur_cond,
                            vec![],
                            vec![(item_id, 1)],
                            0,
                        ),
                        sound: Some("ItemSound.quest_itemget"),
                        html: None,
                        retalk: false,
                    }
                } else {
                    QuestOutcome::None
                }
            }
            _ => QuestOutcome::None,
        }
    }

    fn on_abort(&self, _ctx: &ActorContext) -> QuestStepSpec {
        QuestStepSpec {
            takes: Vec::new(),
            gives: Vec::new(),
            exp: 0,
            sp: 0,
            status: QuestStatus::Created,
            variables: BTreeMap::new(),
            beginner_received: None,
        }
    }
}

/// Checks whether `char_id` is the leader of a clan meeting the minimum level for Q501/Q503/Q504.
fn check_clan_quest_eligibility(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    quest_id: i32,
) -> Result<(), &'static str> {
    let Some(min_level) = ClanQuestHandler::min_clan_level(quest_id) else {
        return Ok(());
    };
    let Ok(st) = store.lock() else {
        return Err("store_unavailable");
    };
    let Some(ch) = st.character_by_id(char_id) else {
        return Err("no_character");
    };
    if ch.clan_id == 0 {
        return Err("no_clan");
    }
    let Some(clan) = st.clan_by_id(ch.clan_id) else {
        return Err("no_clan");
    };
    if clan.leader_id != char_id {
        return Err("not_leader");
    }
    if clan.level < min_level {
        return Err("clan_level_too_low");
    }
    Ok(())
}

/// Resets `Q505` to `created` (emitting `QuestList 0x80`) when it is currently `started`.
pub(super) fn complete_q505_if_started(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let row = state
        .sessions
        .get(&conn_id)
        .and_then(|s| quest_record(&s.quest_states, 505).cloned());
    if !row.as_ref().is_some_and(|r| r.state == "started") {
        return;
    }
    let step = QuestStepSpec {
        takes: Vec::new(),
        gives: Vec::new(),
        exp: 0,
        sp: 0,
        status: QuestStatus::Created,
        variables: BTreeMap::new(),
        beginner_received: None,
    };
    if !apply_step_and_notify(
        world_data,
        store,
        state,
        conn_id,
        char_id,
        505,
        row.as_ref(),
        &step,
        None,
        outbound,
    ) {
        eprintln!("l2-server: warning: Q505 completion step failed for char {char_id}");
        return;
    }
    let ql = state.sessions.get(&conn_id).map(|sess| {
        let active = active_quest_entries_with_store(store, char_id, &sess.quest_states);
        encode_quest_list(&active)
    });
    if let Some(pkt) = ql {
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

/// Returns whether `Q507` already holds non-zero origin village return coordinates.
pub(super) fn has_q507_oracle_return(state: &WorldState, conn_id: u64) -> bool {
    let Some(row) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| quest_record(&s.quest_states, 507))
    else {
        return false;
    };
    let set = row
        .variables
        .get("oracle_return_set")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0);
    let rx = row
        .variables
        .get("oracle_return_x")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0);
    let ry = row
        .variables
        .get("oracle_return_y")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0);
    let rz = row
        .variables
        .get("oracle_return_z")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0);
    set != 0 && (rx != 0 || ry != 0 || rz != 0)
}

/// Persists the player's pre-teleport town coordinates on `Q507` so any Festival Guide
/// can return them to the exact origin village.
pub(super) fn record_q507_oracle_return(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    x: i32,
    y: i32,
    z: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    if x == 0 && y == 0 && z == 0 {
        return;
    }
    let (prev_state, prev_vars) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| quest_record(&s.quest_states, 507))
        .map(|r| (r.state.clone(), r.variables.clone()))
        .unwrap_or_else(|| ("created".to_owned(), BTreeMap::new()));
    let mut next_vars = prev_vars.clone();
    next_vars.insert("oracle_return_set".to_owned(), "1".to_owned());
    next_vars.insert("oracle_return_x".to_owned(), x.to_string());
    next_vars.insert("oracle_return_y".to_owned(), y.to_string());
    next_vars.insert("oracle_return_z".to_owned(), z.to_string());
    next_vars.entry("cond".to_owned()).or_insert_with(|| "1".to_owned());
    let max_level = state.sim.config.general.max_level.max(1);
    let committed = match store.lock() {
        Ok(mut db) => match db.apply_quest_step(
            char_id,
            507,
            &prev_state,
            &prev_vars,
            "started",
            &next_vars,
            &[],
            &[],
            0,
            0,
            None,
            max_level,
        ) {
            Ok(outcome) => Some(outcome),
            Err(err) => {
                eprintln!(
                    "l2-server: warning: Q507 failed to record oracle return for char {char_id}: {err}"
                );
                None
            }
        },
        Err(err) => {
            eprintln!(
                "l2-server: warning: Q507 store mutex poisoned recording oracle return for char {char_id}: {err}"
            );
            None
        }
    };
    if let Some(outcome) = committed {
        let ql = state.sessions.get_mut(&conn_id).map(|sess| {
            upsert_session_quest(&mut sess.quest_states, 507, outcome.state, outcome.variables);
            let active = active_quest_entries_with_store(store, char_id, &sess.quest_states);
            encode_quest_list(&active)
        });
        if let Some(pkt) = ql {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
    }
}

/// Read-only snapshot of quests registered in the production `QuestRegistry`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisteredQuestSummary {
    pub quest_ids: Vec<i32>,
    pub contract_ids: Vec<i32>,
}

/// Returns the sorted quest ids and recipe-contract ids (`1007..=1013`)
/// registered in the production `QuestRegistry`.
pub fn registered_quest_summary() -> RegisteredQuestSummary {
    let reg = QuestRegistry::global();
    let mut quest_ids: Vec<i32> = reg.by_id.keys().copied().collect();
    quest_ids.sort_unstable();
    let contract_ids: Vec<i32> = quest_ids
        .iter()
        .copied()
        .filter(|id| (1007..=1013).contains(id))
        .collect();
    RegisteredQuestSummary {
        quest_ids,
        contract_ids,
    }
}

/// Returns `true` when the production `QuestRegistry` has a live handler
/// registered for `quest_id`.
pub fn registered_has_quest(quest_id: i32) -> bool {
    QuestRegistry::global().by_id.contains_key(&quest_id)
}

/// Returns `true` when `QuestRegistry::global().by_npc[npc_id]` routes to the
/// handler for `quest_id` (real NPC talk-link dispatch, not just `by_id`).
pub fn registered_handles_npc_for_quest(quest_id: i32, npc_id: i32) -> bool {
    let reg = QuestRegistry::global();
    reg.by_npc.get(&npc_id).is_some_and(|indices| {
        indices
            .iter()
            .any(|&idx| reg.handlers[idx].id() == quest_id)
    })
}

/// Probes the real `ForestWatchHandler::forest_context` builder with non-default inputs.
pub(super) fn probe_forest_watch_context() -> Result<Vec<&'static str>, String> {
    let handler = ForestWatchHandler::new(1003)
        .ok_or_else(|| "ForestWatchHandler(1003) missing".to_string())?;
    let mut vars = BTreeMap::new();
    vars.insert("cond".to_string(), "2".to_string());
    vars.insert("kills_json".to_string(), "[5]".to_string());
    let mut unequipped = HashMap::new();
    unequipped.insert(57, 42);
    let actor = ActorContext {
        status: QuestStatus::Started,
        level: 70,
        race: 0,
        class_id: 0,
        variables: vars,
        item_counts: HashMap::new(),
        unequipped_item_counts: unequipped,
        quest_adena_rate: 1.0,
        newbie_flag: 0,
        newbie_shots_received: 0,
        newbie_policy: l2_quest_core::beginner_reward::NewbiePolicy::parse(""),
    };
    let states = vec![
        CharacterQuestRecord {
            quest_id: 1002,
            state: "completed".to_string(),
            variables: BTreeMap::new(),
        },
        CharacterQuestRecord {
            quest_id: 1004,
            state: "started".to_string(),
            variables: BTreeMap::new(),
        },
    ];
    let fctx = handler.forest_context(&actor, &states);
    let mut out = Vec::new();
    if fctx.kills == vec![5] {
        out.push("kills");
    }
    if fctx.prev_completed {
        out.push("prev_completed");
    }
    if fctx.next_started_or_completed {
        out.push("next_started_or_completed");
    }
    if fctx.unequipped_counts.get(&57).copied() == Some(42) {
        out.push("unequipped_counts");
    }
    Ok(out)
}

/// Returns sorted NPC template ids mapped to `quest_id` in
/// `QuestRegistry::global().by_npc`.
pub fn registered_npc_ids_for_quest(quest_id: i32) -> Vec<i32> {
    let reg = QuestRegistry::global();
    let mut npcs: Vec<i32> = reg
        .by_npc
        .iter()
        .filter(|(_, indices)| {
            indices
                .iter()
                .any(|&idx| reg.handlers[idx].id() == quest_id)
        })
        .map(|(&npc_id, _)| npc_id)
        .collect();
    npcs.sort_unstable();
    npcs
}

struct QuestRegistry {
    handlers: Vec<Box<dyn QuestHandler>>,
    by_id: HashMap<i32, usize>,
    by_npc: HashMap<i32, Vec<usize>>,
    by_kill_npc: HashMap<i32, Vec<usize>>,
    by_attack_npc: HashMap<i32, Vec<usize>>,
    by_skill_npc: HashMap<i32, Vec<usize>>,
    summon_death: Vec<usize>,
}

impl QuestRegistry {
    fn build() -> Self {
        let mut handlers: Vec<Box<dyn QuestHandler>> = Vec::new();
        for def in beginner_defs::definitions()
            .iter()
            .chain(low_level_defs::definitions().iter())
        {
            if let Err(err) = l2_quest_core::declarative::validate(def) {
                eprintln!("[quests] skipping invalid declarative quest {}: {err}", def.id);
                continue;
            }
            if disabled_reason(def.id).is_some() {
                continue;
            }
            handlers.push(Box::new(DeclarativeQuestHandler::new(def)));
        }
        for ch in forest_watch::CHAPTERS {
            if disabled_reason(ch.id).is_some() {
                continue;
            }
            if let Some(handler) = ForestWatchHandler::new(ch.id) {
                handlers.push(Box::new(handler));
            }
        }
        handlers.push(Box::new(ClanQuestHandler {
            quest_id: ClanQuestHandler::Q501_ID,
        }));
        handlers.push(Box::new(ClanQuestHandler {
            quest_id: ClanQuestHandler::Q503_ID,
        }));
        handlers.extend(super::quest_adapters::build_family_handlers());
        {
            let mut contract_npcs: Vec<i32> = handlers
                .iter()
                .filter(|h| (1007..=1013).contains(&h.id()))
                .flat_map(|h| h.npcs().iter().copied())
                .collect();
            contract_npcs.sort_unstable();
            contract_npcs.dedup();
            let mut expected: Vec<i32> =
                l2_quest_core::recipe_contract::ACTIVE_CONTRACT_NPC_IDS.to_vec();
            expected.sort_unstable();
            expected.dedup();
            assert_eq!(
                contract_npcs, expected,
                "recipe contract NPC set drifted from l2_quest_core::recipe_contract::ACTIVE_CONTRACT_NPC_IDS"
            );
        }
        #[cfg(test)]
        handlers.push(Box::new(test_hooks::TestHookHandler));

        let mut by_id = HashMap::with_capacity(handlers.len());
        let mut by_npc: HashMap<i32, Vec<usize>> = HashMap::new();
        let mut by_kill_npc: HashMap<i32, Vec<usize>> = HashMap::new();
        let mut by_attack_npc: HashMap<i32, Vec<usize>> = HashMap::new();
        let mut by_skill_npc: HashMap<i32, Vec<usize>> = HashMap::new();
        let mut summon_death: Vec<usize> = Vec::new();
        for (idx, h) in handlers.iter().enumerate() {
            by_id.insert(h.id(), idx);
            for &npc_id in h.npcs() {
                let list = by_npc.entry(npc_id).or_default();
                if !list.contains(&idx) {
                    list.push(idx);
                }
            }
            for &npc_id in h.kill_npcs() {
                let list = by_kill_npc.entry(npc_id).or_default();
                if !list.contains(&idx) {
                    list.push(idx);
                }
            }
            for &npc_id in h.attack_npcs() {
                let list = by_attack_npc.entry(npc_id).or_default();
                if !list.contains(&idx) {
                    list.push(idx);
                }
            }
            for &npc_id in h.skill_npcs() {
                let list = by_skill_npc.entry(npc_id).or_default();
                if !list.contains(&idx) {
                    list.push(idx);
                }
            }
            if h.supports_summon_death() {
                summon_death.push(idx);
            }
        }

        Self {
            handlers,
            by_id,
            by_npc,
            by_kill_npc,
            by_attack_npc,
            by_skill_npc,
            summon_death,
        }
    }

    fn global() -> &'static Self {
        static REGISTRY: OnceLock<QuestRegistry> = OnceLock::new();
        REGISTRY.get_or_init(Self::build)
    }

    fn get(&self, id: i32) -> Option<&dyn QuestHandler> {
        self.by_id.get(&id).map(|&idx| self.handlers[idx].as_ref())
    }


    fn for_npc(&self, npc_id: i32) -> impl Iterator<Item = &dyn QuestHandler> {
        self.by_npc
            .get(&npc_id)
            .into_iter()
            .flat_map(|v| v.iter())
            .map(|&idx| self.handlers[idx].as_ref())
    }

    fn for_kill_npc(&self, npc_id: i32) -> impl Iterator<Item = &dyn QuestHandler> {
        self.by_kill_npc
            .get(&npc_id)
            .into_iter()
            .flat_map(|v| v.iter())
            .map(|&idx| self.handlers[idx].as_ref())
    }

    fn for_attack_npc(&self, npc_id: i32) -> impl Iterator<Item = &dyn QuestHandler> {
        self.by_attack_npc
            .get(&npc_id)
            .into_iter()
            .flat_map(|v| v.iter())
            .map(|&idx| self.handlers[idx].as_ref())
    }

    fn for_skill_npc(&self, npc_id: i32) -> impl Iterator<Item = &dyn QuestHandler> {
        self.by_skill_npc
            .get(&npc_id)
            .into_iter()
            .flat_map(|v| v.iter())
            .map(|&idx| self.handlers[idx].as_ref())
    }

    fn summon_death_handlers(&self) -> impl Iterator<Item = &dyn QuestHandler> {
        self.summon_death
            .iter()
            .map(|&idx| self.handlers[idx].as_ref())
    }
}

#[inline]
pub(super) fn handles_npc(npc_self_id: u32) -> bool {
    let Ok(npc_id) = i32::try_from(npc_self_id) else {
        return false;
    };
    QuestRegistry::global().by_npc.contains_key(&npc_id)
}

fn ensure_quests_loaded(
    store: &Arc<Mutex<WorldStore>>,
    session: &mut ConnSession,
) -> Option<i64> {
    let char_id = session.actor.as_ref()?.char_id;
    if session.quest_states_loaded {
        return Some(char_id);
    }
    let rows = {
        let Ok(st) = store.lock() else {
            return None;
        };
        st.quests_for_character(char_id).ok()?
    };
    session.quest_states = rows;
    session.quest_states_loaded = true;
    Some(char_id)
}

pub(super) fn quest_record<'a>(
    quest_states: &'a [CharacterQuestRecord],
    quest_id: i32,
) -> Option<&'a CharacterQuestRecord> {
    quest_states.iter().find(|r| r.quest_id == quest_id)
}

pub(super) fn upsert_session_quest(
    quest_states: &mut Vec<CharacterQuestRecord>,
    quest_id: i32,
    state: String,
    variables: BTreeMap<String, String>,
) {
    if let Some(row) = quest_states.iter_mut().find(|r| r.quest_id == quest_id) {
        row.state = state;
        row.variables = variables;
    } else {
        quest_states.push(CharacterQuestRecord {
            quest_id,
            state,
            variables,
        });
    }
}

fn parse_cond_var(variables: &BTreeMap<String, String>) -> i32 {
    variables
        .get("cond")
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|n| n.is_finite())
        .map(|n| n as i32)
        .unwrap_or(0)
}

pub(super) fn quest_cond(row: &CharacterQuestRecord) -> i32 {
    parse_cond_var(&row.variables)
}

fn active_quest_entries(quest_states: &[CharacterQuestRecord]) -> Vec<i32> {
    active_quest_entries_with_items(quest_states, &HashMap::new())
}

fn active_quest_entries_with_items(
    quest_states: &[CharacterQuestRecord],
    item_counts: &HashMap<i32, i64>,
) -> Vec<i32> {
    let reg = QuestRegistry::global();
    let mut entries = Vec::new();
    for row in quest_states {
        let handler = reg.get(row.quest_id);
        let override_cond = handler.and_then(|h| {
            let ctx = ActorContext {
                status: QuestStatus::parse(&row.state),
                variables: row.variables.clone(),
                level: 0,
                race: 0,
                class_id: 0,
                newbie_flag: -1,
                newbie_shots_received: 0,
                newbie_policy: NewbiePolicy::Strict,
                quest_adena_rate: 1.0,
                item_counts: item_counts.clone(),
                unequipped_item_counts: HashMap::new(),
            };
            h.client_condition_override(&ctx, row)
        });
        let outcome = l2_quest_core::runtime_rules::evaluate_journal_entry(
            row.state == "started",
            handler.is_some(),
            handler.is_some_and(|h| h.client_journal()),
            quest_cond(row),
            override_cond,
        );
        if outcome.visible {
            entries.push(row.quest_id);
            entries.push(outcome.condition);
        }
    }
    entries
}

fn active_quest_entries_with_store(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    quest_states: &[CharacterQuestRecord],
) -> Vec<i32> {
    let reg = QuestRegistry::global();
    let needs_items = quest_states.iter().any(|row| {
        row.state == "started"
            && reg
                .get(row.quest_id)
                .is_some_and(|h| h.has_client_condition())
    });
    if !needs_items {
        return active_quest_entries(quest_states);
    }
    let mut item_counts: HashMap<i32, i64> = HashMap::new();
    if let Ok(st) = store.lock() {
        if let Some(ch) = st.character_by_id(char_id) {
            for it in &ch.items {
                if it.amount <= 0 {
                    continue;
                }
                if let Ok(sid) = i32::try_from(it.self_id) {
                    *item_counts.entry(sid).or_insert(0) += it.amount;
                }
            }
        }
    }
    active_quest_entries_with_items(quest_states, &item_counts)
}

pub(super) fn build_actor_context(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    row: Option<&CharacterQuestRecord>,
    quest_adena: f64,
) -> Option<ActorContext> {
    let Ok(st) = store.lock() else {
        return None;
    };
    let ch = st.character_by_id(char_id)?;
    let (newbie_flag, newbie_shots_received, newbie_policy) = st
        .character_newbie_state(char_id)
        .unwrap_or((-1, 0, NewbiePolicy::Strict));

    let mut item_counts: HashMap<i32, i64> = HashMap::new();
    let mut unequipped_item_counts: HashMap<i32, i64> = HashMap::new();
    for it in &ch.items {
        if it.amount <= 0 {
            continue;
        }
        let Ok(sid) = i32::try_from(it.self_id) else {
            continue;
        };
        *item_counts.entry(sid).or_insert(0) += it.amount;
        if !it.equipped {
            *unequipped_item_counts.entry(sid).or_insert(0) += it.amount;
        }
    }

    Some(ActorContext {
        status: row
            .map(|r| QuestStatus::parse(&r.state))
            .unwrap_or(QuestStatus::Created),
        variables: row.map(|r| r.variables.clone()).unwrap_or_default(),
        level: ch.level,
        race: ch.race,
        class_id: ch.class_id,
        newbie_flag,
        newbie_shots_received,
        newbie_policy,
        quest_adena_rate: quest_adena,
        item_counts,
        unequipped_item_counts,
    })
}

/// Effective quest Adena rate (`ProgressionRates.questAdena`):
/// `preset * numberOr(questAdenaRate ?? questRewardRate, 1)`.
pub(super) fn effective_quest_adena_rate(general: &crate::config::GeneralConfig) -> f64 {
    quest_adena_rate(
        &general.progression_preset,
        general.quest_reward_rate,
        general.quest_adena_rate,
    )
}

fn check_subclass_quest_gate(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    quest_id: i32,
) -> Option<&'static str> {
    if !matches!(quest_id, 70..=100 | 241 | 242 | 246 | 247) {
        return None;
    }
    let on_subclass = match store.lock() {
        Ok(st) => st.active_subclass_index(char_id) != 0,
        Err(e) => {
            eprintln!(
                "l2-server: warning: store mutex poisoned checking subclass gate for Q{quest_id} char {char_id}: {e}"
            );
            return Some("<html><body>Unable to verify your class state right now.</body></html>");
        }
    };
    if matches!(quest_id, 241 | 242 | 246 | 247) && !on_subclass {
        return Some("<html><body>Possessor of a Precious Soul requires an active subclass.</body></html>");
    }
    if matches!(quest_id, 70..=100) && on_subclass {
        return Some("<html><body>Third-profession Saga trials may only be undertaken on your main class.</body></html>");
    }
    None
}

fn talk_quests_for_npc<'a>(
    npc_id: i32,
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    quest_states: &[CharacterQuestRecord],
    quest_adena: f64,
) -> Vec<&'a dyn QuestHandler> {
    let reg = QuestRegistry::global();
    let mut out = Vec::new();
    let on_subclass = store
        .lock()
        .map(|st| st.active_subclass_index(char_id) != 0)
        .unwrap_or_else(|e| {
            eprintln!("l2-server: warning: store mutex poisoned reading subclass index for char {char_id}: {e}");
            false
        });
    for handler in reg.for_npc(npc_id) {
        if check_subclass_quest_gate(store, char_id, handler.id()).is_some() {
            continue;
        }
        let row = quest_record(quest_states, handler.id());
        let is_started = row.is_some_and(|r| r.state == "started");
        if !is_started && check_clan_quest_eligibility(store, char_id, handler.id()).is_err() {
            continue;
        }
        let is_completed = row.is_some_and(|r| r.state == "completed");
        if !is_started && !is_completed && !handler.start_npcs().contains(&npc_id) {
            continue;
        }
        let Some(ctx) = build_actor_context(store, char_id, row, quest_adena) else {
            continue;
        };
        if handler.can_talk_with_subclass(&ctx, npc_id, quest_states, on_subclass) {
            out.push(handler);
        }
    }
    out
}

pub(super) fn transmit_item_received(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    self_id: u32,
    amount: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let count = amount.clamp(0, i64::from(i32::MAX)) as i32;
    if count <= 0 {
        return;
    }
    let pkt = if self_id == ADENA_ITEM_ID {
        encode_console_text(
            CONSOLE_EARNED_ADENA,
            &[ConsoleParam::Int {
                kind: CONSOLE_PARAM_NUMBER,
                value: count,
            }],
        )
    } else if count > 1 {
        encode_console_text(
            CONSOLE_EARNED_AMOUNT_OF,
            &[
                ConsoleParam::Int {
                    kind: CONSOLE_PARAM_ITEM,
                    value: self_id as i32,
                },
                ConsoleParam::Int {
                    kind: CONSOLE_PARAM_NUMBER,
                    value: count,
                },
            ],
        )
    } else {
        encode_console_text(
            CONSOLE_EARNED_ITEM,
            &[ConsoleParam::Int {
                kind: CONSOLE_PARAM_ITEM,
                value: self_id as i32,
            }],
        )
    };
    queue_send(sessions, conn_id, &pkt, outbound);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_step_and_notify(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    quest_id: i32,
    expected_row: Option<&CharacterQuestRecord>,
    step: &QuestStepSpec,
    sound: Option<&str>,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    apply_step_with_pk_and_notify(
        world_data,
        store,
        state,
        conn_id,
        char_id,
        quest_id,
        expected_row,
        step,
        None,
        sound,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_step_with_pk_and_notify(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    quest_id: i32,
    expected_row: Option<&CharacterQuestRecord>,
    step: &QuestStepSpec,
    pk_cas: Option<(i32, i32)>,
    sound: Option<&str>,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let extras = QuestStepExtras {
        pk_cas,
        ..Default::default()
    };
    apply_step_with_extras_and_notify(
        world_data,
        store,
        state,
        conn_id,
        char_id,
        quest_id,
        expected_row,
        step,
        &extras,
        sound,
        outbound,
    )
    .is_ok()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_step_with_extras_and_notify(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    quest_id: i32,
    expected_row: Option<&CharacterQuestRecord>,
    step: &QuestStepSpec,
    extras: &QuestStepExtras,
    sound: Option<&str>,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<QuestStepCommitOutcome, String> {
    let expected_state = expected_row
        .map(|r| r.state.as_str())
        .unwrap_or("created");
    let expected_vars = expected_row
        .map(|r| r.variables.clone())
        .unwrap_or_default();

    let mut takes = Vec::with_capacity(step.takes.len());
    for &(sid, amt) in &step.takes {
        if amt > 0 {
            if let Ok(uid) = u32::try_from(sid) {
                takes.push((uid, amt));
            }
        }
    }

    let mut gives = Vec::with_capacity(step.gives.len());
    for &(sid, amt) in &step.gives {
        let uid = u32::try_from(sid).map_err(|_| "invalid_reward_item".to_string())?;
        let wire = world_data
            .item_wire
            .get(&uid)
            .ok_or_else(|| "missing_reward_item".to_string())?;
        let (rows, per_row_amount, _) =
            l2_quest_core::runtime_rules::expand_item_give_rows(wire.stackable, amt)
                .ok_or_else(|| "invalid_reward_amount".to_string())?;
        for _ in 0..rows {
            gives.push(AddItemSpec {
                self_id: uid,
                name: wire.name.clone(),
                amount: per_row_amount,
                enchant: 0,
                slot: wire.slot as i32,
                stackable: wire.stackable,
            });
        }
    }

    // `QuestStep.apply` reward scaling: quest EXP/SP use the progression preset
    // x `questExpRate`/`questSpRate` (falling back to `questRewardRate`), and quest
    // EXP also takes the actor's `expMul` (Expertise grade penalty) before the
    // DB transaction applies the effective max-level/content cap.
    let now_ms = state.wall_clock.now_ms();
    let class_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.class_id))
        .unwrap_or(0);
    let exp_mul = match super::progression::load_actor_record_for_refresh(
        store, state, conn_id, char_id,
    ) {
        Some(ch_before) => {
            super::progression::actor_exp_mul(world_data, state, conn_id, &ch_before, now_ms)
        }
        None => 1.0,
    };
    let general = &state.sim.config.general;
    let (quest_exp_rate, quest_sp_rate) = quest_rates(
        &general.progression_preset,
        general.quest_reward_rate,
        general.quest_exp_rate,
        general.quest_sp_rate,
    );
    let (scaled_exp, scaled_sp) = if matches!(quest_id, 501 | 503) && step.sp > 0 {
        let sp_before = {
            let st = store.lock().map_err(|_| "store_unavailable".to_string())?;
            st.character_by_id(char_id).map(|c| c.sp).unwrap_or(0)
        };
        let clan_out = evaluate_clan_sp_reward(i64::from(quest_id), quest_sp_rate, sp_before)
            .ok_or_else(|| "clan_sp_overflow".to_string())?;
        (clan_out.exp_granted, clan_out.reward)
    } else {
        c4_quest_reward_experience(step.exp, step.sp, quest_exp_rate, quest_sp_rate, exp_mul)
    };
    // JS `QuestStep.apply` emits the earned-exp ConsoleText and refreshes UserInfo
    // whenever the raw step requests EXP/SP (`exp || sp`), even if configured
    // rates scale the award to 0/0.
    let reward_requested = step.exp != 0 || step.sp != 0;
    let max_level = state.sim.config.effective_max_level();
    let outcome = {
        let mut st = store.lock().map_err(|_| "store_unavailable".to_string())?;
        st.apply_quest_step_with_extras(
            char_id,
            quest_id,
            expected_state,
            &expected_vars,
            step.status.as_str(),
            &step.variables,
            &takes,
            &gives,
            scaled_exp,
            scaled_sp,
            step.beginner_received,
            max_level,
            extras,
        )
        .map_err(|e| e.to_string())
    };
    let outcome = match outcome {
        Ok(ok) => ok,
        Err(err) => {
            if err == "quest limit reached" {
                let msg = format!(
                    "You may only undertake up to {} quests at a time.",
                    l2_quest_core::runtime_rules::MAX_ACTIVE_QUESTS
                );
                let name = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.actor.as_ref())
                    .map(|a| a.name.clone())
                    .unwrap_or_default();
                let speak = l2_c4_protocol::game_responses::encode_speak(
                    char_id as i32,
                    CHAT_ALL,
                    &name,
                    &msg,
                );
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &speak, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            return Err(err);
        }
    };

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        upsert_session_quest(
            &mut session.quest_states,
            quest_id,
            outcome.state.clone(),
            outcome.variables.clone(),
        );
        if !extras.delete_recipes.is_empty() {
            session
                .dwarven_recipes
                .retain(|r| !extras.delete_recipes.contains(r));
            session
                .common_recipes
                .retain(|r| !extras.delete_recipes.contains(r));
        }
    }

    let prev_cond = expected_row.map(quest_cond).unwrap_or(0);
    let next_cond = parse_cond_var(&outcome.variables);
    if outcome.state == "started"
        && next_cond != prev_cond
        && should_emit_quest_mark(quest_id, next_cond)
    {
        super::GameRuntime::send_ex_show_quest_mark(state, conn_id, quest_id, outbound);
    }

    if let Some(sound_name) = sound {
        let pkt = encode_play_sound(sound_name);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    if outcome.items_changed {
        refresh_actor_equipment_and_stats(
            world_data,
            store,
            state,
            conn_id,
            false,
            false,
            true,
            outbound,
        );
    }

    for &(sid, amt) in &step.gives {
        if let Ok(uid) = u32::try_from(sid) {
            transmit_item_received(&mut state.sessions, conn_id, uid, amt, outbound);
        }
    }
    if let Some((ref spec, _, _)) = extras.pet_give {
        transmit_item_received(&mut state.sessions, conn_id, spec.self_id, spec.amount, outbound);
    }
    if let Some((_, _, ref strider_spec, _, _, _, _)) = extras.pet_evolve {
        transmit_item_received(
            &mut state.sessions,
            conn_id,
            strider_spec.self_id,
            strider_spec.amount,
            outbound,
        );
    }

    if let Some(target_class_id) = extras.promote_class_to {
        if outcome.exp_sp_changed || reward_requested {
            let pkt = encode_console_text(
                CONSOLE_EARNED_EXP_AND_SP,
                &[
                    ConsoleParam::Int {
                        kind: CONSOLE_PARAM_NUMBER,
                        value: outcome.granted_exp.clamp(0, i64::from(i32::MAX)) as i32,
                    },
                    ConsoleParam::Int {
                        kind: CONSOLE_PARAM_NUMBER,
                        value: outcome.granted_sp.clamp(0, i64::from(i32::MAX)) as i32,
                    },
                ],
            );
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
        if outcome.level > outcome.level_before {
            let _ = super::progression::apply_level_up_sequence(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                target_class_id,
                outcome.level,
                outbound,
            );
        } else {
            let _ = super::admin::refresh_character_class_skills(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                target_class_id,
                outcome.level,
                outbound,
            );
            let social = encode_social_action(char_id as i32, 15);
            broadcast_to_player_and_viewers(state, conn_id, &social, outbound);
        }
    } else if outcome.exp_sp_changed || reward_requested {
        let pkt = encode_console_text(
            CONSOLE_EARNED_EXP_AND_SP,
            &[
                ConsoleParam::Int {
                    kind: CONSOLE_PARAM_NUMBER,
                    value: outcome.granted_exp.clamp(0, i64::from(i32::MAX)) as i32,
                },
                ConsoleParam::Int {
                    kind: CONSOLE_PARAM_NUMBER,
                    value: outcome.granted_sp.clamp(0, i64::from(i32::MAX)) as i32,
                },
            ],
        );
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        // JS `LevelUp`: award skills, refill vitals, SocialAction 15,
        // ConsoleText 96, SkillsList, shortcut refresh, ExStorageMaxCount.
        if outcome.level > outcome.level_before {
            let _ = super::progression::apply_level_up_sequence(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                class_id,
                outcome.level,
                outbound,
            );
        } else {
            super::progression::send_exp_change_actor_refresh(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                now_ms,
                outbound,
            );
        }
    } else if extras.pk_cas.is_some() {
        super::progression::send_exp_change_actor_refresh(
            world_data,
            store,
            state,
            conn_id,
            char_id,
            now_ms,
            outbound,
        );
    }

    Ok(outcome)
}

/// Quest `(id, cond)` transitions that emit C4 `ExShowQuestMark` (`0xfe:0x001a`).
///
/// Only NPC dialogue advance steps emit the mark; initial accept (`cond=1`),
/// monster-kill drops, and completion do not. Conditions match this codebase's
/// state machines:
/// - Q6: `2` (Baulro), `3` (Sir Collin).
/// - Q7: `2` (Ariel), `3` (Asterios).
/// - Q8: `3` (Harne; Roselyn's `cond=2` does not emit a mark).
/// - Q9: `2` (Tanapi).
/// - Q10: `2` (Reed), `3` (Gerald), `4` (Reed).
/// - Q18: `2` (Daisy).
/// - Q31: `2` (Corpse of a Dwarf), `3` (Abercrombie), `4..=7` (Monuments 1..4).
/// - Q35: `2` (Felton), `4` (Ellie; `cond=3` is a kill-drop advance).
/// - Q36: `3` (Ferris; `cond=2` is a kill-drop advance).
/// - Q241 (16-step state machine vs 21-step C4 progression): `2` (Gabrielle),
///   `3` (Gilmore), `5` (Talien; Kantabilon accept + claw kills share `cond=5`),
///   `6` (Kantabilon), `7` (Talien), `8` (Stedmiel), `9` (Talien), `10` (Virgil),
///   `11` (Ogmar; Rahorakti accept + moss kills share `cond=11`), `12` (Rahorakti),
///   `13` (Kasandra), `14` (Virgil), `15` (Caradine), `16` (Noel reagents turn-in).
///   `cond=4` (Baraham kill drop) does not emit a mark.
/// - Q246 (4-step state machine vs 6-step C4 progression): `2` (Ossian start;
///   Pilgrim/Judge drops stay on `cond=2`), `3` (Ossian Barakiel directive;
///   Barakiel drop stays on `cond=3`), `4` (Ossian Relic Box).
fn should_emit_quest_mark(quest_id: i32, next_cond: i32) -> bool {
    matches!(
        (quest_id, next_cond),
        (6, 2 | 3)
            | (7, 2 | 3)
            | (8, 3)
            | (9, 2)
            | (10, 2 | 3 | 4)
            | (18, 2)
            | (31, 2..=7)
            | (35, 2 | 4)
            | (36, 3)
            | (241, 2 | 3 | 5..=16)
            | (246, 2..=4)
    )
}

#[allow(clippy::too_many_arguments)]
fn execute_quest_outcome(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    handler: &dyn QuestHandler,
    npc_self_id: i32,
    outcome: QuestOutcome,
    retalk_depth: usize,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<String> {
    match outcome {
        QuestOutcome::None => None,
        QuestOutcome::HtmlOnly { html } => Some(html),
        QuestOutcome::Abort { step, html } => {
            let expected = state
                .sessions
                .get(&conn_id)
                .and_then(|s| quest_record(&s.quest_states, handler.id()).cloned());
            if !apply_step_and_notify(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                handler.id(),
                expected.as_ref(),
                &step,
                None,
                outbound,
            ) {
                return None;
            }
            html
        }
        QuestOutcome::ApplyStep {
            step,
            sound,
            html,
            retalk,
        } => {
            let expected = state
                .sessions
                .get(&conn_id)
                .and_then(|s| quest_record(&s.quest_states, handler.id()).cloned());
            let prev_cond = expected.as_ref().map(quest_cond).unwrap_or(0);
            if !apply_step_and_notify(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                handler.id(),
                expected.as_ref(),
                &step,
                sound,
                outbound,
            ) {
                return None;
            }
            let next_cond = state
                .sessions
                .get(&conn_id)
                .and_then(|s| quest_record(&s.quest_states, handler.id()).map(quest_cond))
                .unwrap_or(0);
            if retalk && retalk_depth < MAX_RETALK_DEPTH && next_cond != prev_cond {
                return run_talk_for_quest(
                    world_data,
                    store,
                    state,
                    conn_id,
                    char_id,
                    handler,
                    npc_self_id,
                    retalk_depth + 1,
                    outbound,
                );
            }
            html
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_talk_for_quest(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    handler: &dyn QuestHandler,
    npc_self_id: i32,
    retalk_depth: usize,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<String> {
    if let Some(direct) = handler.run_talk(world_data, store, state, conn_id, char_id, npc_self_id, outbound) {
        return direct;
    }
    let quest_states = state
        .sessions
        .get(&conn_id)
        .map(|s| s.quest_states.clone())
        .unwrap_or_default();
    let row = quest_record(&quest_states, handler.id()).cloned();
    let ctx = build_actor_context(
        store,
        char_id,
        row.as_ref(),
        effective_quest_adena_rate(&state.sim.config.general),
    )?;
    let names = WorldNameLookup { world_data };
    let mut rng = || state.npc_world.rng.next_f64();
    let outcome = handler.on_talk_with_states(&ctx, npc_self_id, &quest_states, &names, &mut rng);
    execute_quest_outcome(
        world_data,
        store,
        state,
        conn_id,
        char_id,
        handler,
        npc_self_id,
        outcome,
        retalk_depth,
        outbound,
    )
}

/// Returns `true` when `npc_self_id` currently has an active or offerable quest dialog
/// for `conn_id` (`QuestService.hasTalk`).
pub(super) fn has_talk(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_self_id: u32,
) -> bool {
    let Ok(npc_id) = i32::try_from(npc_self_id) else {
        return false;
    };
    let quest_adena = effective_quest_adena_rate(&state.sim.config.general);
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return false;
    };
    if session.phase != ConnPhase::InWorld {
        return false;
    }
    let Some(char_id) = ensure_quests_loaded(store, session) else {
        return false;
    };
    !talk_quests_for_npc(npc_id, store, char_id, &session.quest_states, quest_adena).is_empty()
}

/// Returns `true` when `conn_id` currently has an in-progress (`"started"`)
/// quest bound to `npc_self_id` that can be talked directly without triggering
/// ineligible start refusals or completed-quest messages.
pub(super) fn has_started_quest_at_npc(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_self_id: u32,
) -> bool {
    let Ok(npc_id) = i32::try_from(npc_self_id) else {
        return false;
    };
    let quest_adena = effective_quest_adena_rate(&state.sim.config.general);
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return false;
    };
    if session.phase != ConnPhase::InWorld {
        return false;
    }
    let Some(char_id) = ensure_quests_loaded(store, session) else {
        return false;
    };
    let reg = QuestRegistry::global();
    let on_subclass = store
        .lock()
        .map(|st| st.active_subclass_index(char_id) != 0)
        .unwrap_or_else(|e| {
            eprintln!("l2-server: warning: store mutex poisoned reading subclass index for char {char_id}: {e}");
            false
        });
    for handler in reg.for_npc(npc_id) {
        if check_subclass_quest_gate(store, char_id, handler.id()).is_some() {
            continue;
        }
        let Some(row) = quest_record(&session.quest_states, handler.id()) else {
            continue;
        };
        if row.state != "started" {
            continue;
        }
        let Some(ctx) = build_actor_context(store, char_id, Some(row), quest_adena) else {
            continue;
        };
        if handler.can_talk_with_subclass(&ctx, npc_id, &session.quest_states, on_subclass) {
            return true;
        }
    }
    false
}

/// Runs quest talk resolution for `npc_self_id` (`QuestService.onTalk`).
/// Returns `true` when a quest dialog was sent to the client.
pub(super) fn on_talk(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_self_id: u32,
    npc_object_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Ok(npc_id) = i32::try_from(npc_self_id) else {
        return false;
    };
    let quest_adena = effective_quest_adena_rate(&state.sim.config.general);
    let (char_id, before_active, talk_quests) = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return false;
        };
        if session.phase != ConnPhase::InWorld {
            return false;
        }
        let Some(char_id) = ensure_quests_loaded(store, session) else {
            return false;
        };
        let before = active_quest_entries_with_store(store, char_id, &session.quest_states);
        let list = talk_quests_for_npc(npc_id, store, char_id, &session.quest_states, quest_adena);
        (char_id, before, list)
    };

    if talk_quests.is_empty() {
        return false;
    }

    let (selected, show_alternatives, choices): (&dyn QuestHandler, bool, Vec<&dyn QuestHandler>) = {
        let sess = state.sessions.get(&conn_id).unwrap();
        let candidates: Vec<l2_quest_core::runtime_rules::TalkCandidate> = talk_quests
            .iter()
            .map(|h| {
                let row = quest_record(&sess.quest_states, h.id());
                l2_quest_core::runtime_rules::TalkCandidate {
                    id: i64::from(h.id()),
                    started: row.is_some_and(|r| r.state == "started"),
                    completed: row.is_some_and(|r| r.state == "completed"),
                }
            })
            .collect();
        let outcome = l2_quest_core::runtime_rules::select_quest_talk(&candidates, None);
        let sel = outcome
            .selected
            .and_then(|id| talk_quests.iter().copied().find(|h| i64::from(h.id()) == id))
            .unwrap_or(talk_quests[0]);
        let ch = talk_quests
            .iter()
            .copied()
            .filter(|h| {
                !quest_record(&sess.quest_states, h.id()).is_some_and(|r| r.state == "completed")
            })
            .collect();
        (sel, outcome.alternatives_shown, ch)
    };

    if show_alternatives {
        let links: String = choices
            .iter()
            .map(|q| {
                format!(
                    r#"<a action="bypass -h quest {} show_quest">{}</a><br>"#,
                    q.id(),
                    q.name()
                )
            })
            .collect();
        let html = format!("<html><body>Available quests:<br><br>{links}</body></html>");
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }

    let Some(mut html) = run_talk_for_quest(
        world_data,
        store,
        state,
        conn_id,
        char_id,
        selected,
        npc_id,
        0,
        outbound,
    ) else {
        return false;
    };

    let alternatives: Vec<&dyn QuestHandler> = choices
        .into_iter()
        .filter(|c| c.id() != selected.id())
        .collect();
    if !alternatives.is_empty() {
        let extra: String = alternatives
            .iter()
            .map(|c| format!(r#"<a action="bypass -h quest {} show_quest">{}</a><br>"#, c.id(), c.name()))
            .collect();
        html = super::npc_dialog::inject_before_body_end(&html, &format!("<br>Other quests:<br>{extra}</body>"));
    }

    let after_active = state
        .sessions
        .get(&conn_id)
        .map(|s| active_quest_entries_with_store(store, char_id, &s.quest_states))
        .unwrap_or_default();
    if after_active != before_active {
        let ql = encode_quest_list(&after_active);
        queue_send(&mut state.sessions, conn_id, &ql, outbound);
    }

    send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

/// Handles `bypass -h quest <questId> <event>` (`QuestService.onEvent`).
pub(super) fn handle_bypass_quest(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(quest_id) = parts.get(1).and_then(|s| s.parse::<i32>().ok()) else {
        return;
    };
    let Some(event_name) = parts.get(2).copied().filter(|s| !s.is_empty()) else {
        return;
    };

    let (char_id, talk, before_active) = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        if session.phase != ConnPhase::InWorld {
            return;
        }
        let Some(char_id) = ensure_quests_loaded(&runtime.store, session) else {
            return;
        };
        let Some(talk) = session.active_npc_talk.clone() else {
            return;
        };
        let before = active_quest_entries_with_store(&runtime.store, char_id, &session.quest_states);
        (char_id, talk, before)
    };

    let Ok(npc_id) = i32::try_from(talk.self_id) else {
        return;
    };
    let Some(handler) = QuestRegistry::global().get(quest_id) else {
        return;
    };
    let npc_in_quest = handler.npcs().contains(&npc_id);
    if !npc_in_quest {
        return;
    }
    let q_started = state
        .sessions
        .get(&conn_id)
        .and_then(|s| quest_record(&s.quest_states, quest_id))
        .is_some_and(|r| r.state == "started");
    if event_name != "quit" && !(event_name == "show_quest" && q_started) {
        if let Err(reason) = check_clan_quest_eligibility(&runtime.store, char_id, quest_id) {
            let msg = match reason {
                "not_leader" => "<html><body>Only a clan leader may undertake or complete this clan quest.</body></html>",
                "clan_level_too_low" => "<html><body>Your clan level is too low for this clan quest.</body></html>",
                _ => "<html><body>You must lead a qualifying clan to undertake this clan quest.</body></html>",
            };
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, msg, outbound);
            return;
        }
    }
    if quest_id == 505 && event_name == "finish" {
        if !q_started {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let submitted = super::seven_signs::submit_festival_offerings_from_quest(
            runtime,
            state,
            conn_id,
            char_id,
            talk.object_id,
            talk.self_id,
            outbound,
        );
        if submitted {
            complete_q505_if_started(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                char_id,
                outbound,
            );
        }
        return;
    }

    if let Some(msg) = check_subclass_quest_gate(&runtime.store, char_id, quest_id) {
        send_npc_html(&mut state.sessions, conn_id, talk.object_id, msg, outbound);
        return;
    }

    let html_opt = if event_name == "show_quest" {
        let on_subclass = runtime
            .store
            .lock()
            .map(|st| st.active_subclass_index(char_id) != 0)
            .unwrap_or_else(|e| {
                eprintln!(
                    "l2-server: warning: store mutex poisoned reading subclass index for char {char_id}: {e}"
                );
                false
            });
        let can_show = {
            let sess = state.sessions.get(&conn_id).unwrap();
            let row = quest_record(&sess.quest_states, quest_id);
            build_actor_context(
                &runtime.store,
                char_id,
                row,
                effective_quest_adena_rate(&state.sim.config.general),
            )
            .is_some_and(|ctx| {
                handler.can_talk_with_subclass(&ctx, npc_id, &sess.quest_states, on_subclass)
            })
        };
        if !l2_quest_core::runtime_rules::check_quest_bypass_gate(
            npc_in_quest,
            true,
            can_show,
            true,
            true,
        ) {
            None
        } else {
            run_talk_for_quest(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                char_id,
                handler,
                npc_id,
                0,
                outbound,
            )
        }
    } else if l2_quest_core::runtime_rules::check_quest_bypass_gate(
        npc_in_quest,
        handler.event_permits_npc(event_name, npc_id),
        true,
        true,
        true,
    ) {
        if let Some(direct) = handler.run_event(runtime, state, conn_id, char_id, npc_id, event_name, outbound) {
            direct
        } else {
            let quest_states = state
                .sessions
                .get(&conn_id)
                .map(|s| s.quest_states.clone())
                .unwrap_or_default();
            let row = quest_record(&quest_states, quest_id).cloned();
            if let Some(ctx) = build_actor_context(
                &runtime.store,
                char_id,
                row.as_ref(),
                effective_quest_adena_rate(&state.sim.config.general),
            ) {
                let names = WorldNameLookup {
                    world_data: &runtime.world_data,
                };
                let mut rng = || state.npc_world.rng.next_f64();
                let outcome =
                    handler.on_event_at_npc(&ctx, npc_id, event_name, &quest_states, &names, &mut rng);
                execute_quest_outcome(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    char_id,
                    handler,
                    npc_id,
                    outcome,
                    0,
                    outbound,
                )
            } else {
                None
            }
        }
    } else {
        None
    };

    let Some(html) = html_opt else {
        return;
    };

    let after_active = state
        .sessions
        .get(&conn_id)
        .map(|s| active_quest_entries_with_store(&runtime.store, char_id, &s.quest_states))
        .unwrap_or_default();
    if after_active != before_active {
        let ql = encode_quest_list(&after_active);
        queue_send(&mut state.sessions, conn_id, &ql, outbound);
    }

    send_npc_html(
        &mut state.sessions,
        conn_id,
        talk.object_id,
        &html,
        outbound,
    );
}

/// Kill-progress hook (`QuestService.onKill`) for all registered hunting quests.
#[allow(clippy::too_many_arguments)]
pub(super) fn on_npc_kill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_self_id: u32,
    hook: QuestHookTarget,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Ok(npc_id) = i32::try_from(npc_self_id) else {
        return;
    };
    let (char_id, before_active, active_kill_ids) = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        if session.phase != ConnPhase::InWorld {
            return;
        }
        let Some(char_id) = ensure_quests_loaded(store, session) else {
            return;
        };
        let before = active_quest_entries_with_store(store, char_id, &session.quest_states);
        let ids: Vec<i32> = QuestRegistry::global()
            .for_kill_npc(npc_id)
            .filter(|h| {
                quest_record(&session.quest_states, h.id()).is_some_and(|r| r.state == "started")
            })
            .map(|h| h.id())
            .collect();
        (char_id, before, ids)
    };

    for qid in active_kill_ids {
        if check_subclass_quest_gate(store, char_id, qid).is_some() {
            continue;
        }
        let Some(handler) = QuestRegistry::global().get(qid) else {
            continue;
        };
        if handler.run_kill(world_data, store, state, conn_id, char_id, npc_id, hook, outbound) {
            continue;
        }
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, qid).cloned());
        let Some(ctx) = build_actor_context(
            store,
            char_id,
            row.as_ref(),
            effective_quest_adena_rate(&state.sim.config.general),
        ) else {
            continue;
        };
        let mut rng = || state.npc_world.rng.next_f64();
        let outcome = handler.on_kill(&ctx, npc_id, &mut rng);
        let _ = execute_quest_outcome(
            world_data,
            store,
            state,
            conn_id,
            char_id,
            handler,
            npc_id,
            outcome,
            0,
            outbound,
        );
    }

    let after_active = state
        .sessions
        .get(&conn_id)
        .map(|s| active_quest_entries_with_store(store, char_id, &s.quest_states))
        .unwrap_or_default();
    if after_active != before_active {
        let ql = encode_quest_list(&after_active);
        queue_send(&mut state.sessions, conn_id, &ql, outbound);
    }

    // Q350 Soul Crystal absorption on death: ONLY when primed by skill 2096 on this mob,
    // within TTL, eligible under Normal (last-hitter only) vs Boss (primed participants) rules,
    // and player has Q350 started or carries an unequipped eligible Soul Crystal.
    // Check eligibility BEFORE consuming the prime entry (so Boss primers are not wasted).
    if l2_quest_core::soul_crystal::is_soul_crystal_mob(npc_id)
        && let Some(npc_obj_id) = hook.npc_object_id
    {
        let q350_started = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, 350))
            .is_some_and(|r| r.state == "started");
        let has_crystal = !eligible_soul_crystals(store, char_id).is_empty();
        let now_ms = state.wall_clock.now_ms();
        if (q350_started || has_crystal)
            && take_soul_crystal_prime_for_kill(
                state,
                npc_obj_id,
                npc_id,
                char_id,
                hook.is_party_credit,
                now_ms,
            )
        {
            let _ = apply_soul_crystal_absorption(
                world_data, store, state, conn_id, npc_id, outbound,
            );
        }
    }
}

/// Dispatches incoming NPC skill hits onto players (e.g. Q367 Catherok `1035` shock `4072`).
#[allow(clippy::too_many_arguments)]
pub(super) fn on_npc_skill_hit_player(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_self_id: u32,
    skill_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Ok(npc_id) = i32::try_from(npc_self_id) else {
        return;
    };
    let (char_id, before_active, row) = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        if session.phase != ConnPhase::InWorld {
            return;
        }
        let Some(char_id) = ensure_quests_loaded(store, session) else {
            return;
        };
        let Some(row) = quest_record(&session.quest_states, 367)
            .filter(|r| r.state == "started")
            .cloned()
        else {
            return;
        };
        let before = active_quest_entries_with_store(store, char_id, &session.quest_states);
        (char_id, before, row)
    };
    if check_subclass_quest_gate(store, char_id, 367).is_some() {
        return;
    }
    if QuestRegistry::global().get(367).is_none() {
        return;
    }
    let Some(ctx) = build_actor_context(
        store,
        char_id,
        Some(&row),
        effective_quest_adena_rate(&state.sim.config.general),
    ) else {
        return;
    };
    let mctx = l2_quest_core::mid_quest::MidQuestContext {
        status: QuestStatus::Started,
        level: ctx.level,
        variables: ctx.variables,
        item_counts: ctx.item_counts,
        ..Default::default()
    };
    let mut rng = || state.npc_world.rng.next_f64();
    let m_out = l2_quest_core::mid_quest::on_incoming_npc_skill(
        367, &mctx, npc_id, skill_id, &mut rng,
    );
    if m_out.actions.is_empty() {
        return;
    }
    let _ = super::quest_adapters::run_mid_quest_outcome(
        world_data, store, state, conn_id, char_id, 367, m_out, outbound,
    );
    sync_quest_list_after_hook(store, char_id, state, conn_id, &before_active, outbound);
}

const SOUL_CRYSTAL_PRIME_TTL_MS: u64 = 5 * 60_000;

/// Records that `char_id` primed `npc_object_id` with Soul Crystal skill `2096` at `<= 50%` HP.
pub(super) fn prime_soul_crystal_target(
    state: &mut WorldState,
    npc_object_id: u32,
    npc_self_id: i32,
    char_id: i64,
    now_ms: u64,
) {
    let entry = state
        .npc_world
        .soul_crystal_primes
        .entry(npc_object_id)
        .or_insert_with(|| super::npc_world::SoulCrystalPrimeEntry {
            npc_self_id,
            primed_at_ms: now_ms,
            primers: HashSet::new(),
        });
    if entry.npc_self_id != npc_self_id
        || now_ms.saturating_sub(entry.primed_at_ms) >= SOUL_CRYSTAL_PRIME_TTL_MS
    {
        entry.npc_self_id = npc_self_id;
        entry.primers.clear();
    }
    entry.primed_at_ms = now_ms;
    entry.primers.insert(char_id);
}

/// Consumes priming eligibility on mob death (enforcing TTL): `Normal` mobs credit the
/// last-hitter only; `Boss` targets allow each primed player once.
fn take_soul_crystal_prime_for_kill(
    state: &mut WorldState,
    npc_object_id: u32,
    npc_self_id: i32,
    char_id: i64,
    is_party_credit: bool,
    now_ms: u64,
) -> bool {
    use l2_quest_core::soul_crystal::{soul_crystal_rule, SoulCrystalTargetRule};
    let Some(rule) = soul_crystal_rule(npc_self_id) else {
        return false;
    };
    let map = &mut state.npc_world.soul_crystal_primes;
    if let Some(entry) = map.get(&npc_object_id)
        && (entry.npc_self_id != npc_self_id
            || now_ms.saturating_sub(entry.primed_at_ms) >= SOUL_CRYSTAL_PRIME_TTL_MS)
    {
        map.remove(&npc_object_id);
        return false;
    }
    match rule {
        SoulCrystalTargetRule::Normal { .. } => {
            if is_party_credit {
                return false;
            }
            let Some(entry) = map.remove(&npc_object_id) else {
                return false;
            };
            entry.primers.contains(&char_id)
        }
        SoulCrystalTargetRule::Boss { .. } => {
            let Some(entry) = map.get_mut(&npc_object_id) else {
                return false;
            };
            let hit = entry.primers.remove(&char_id);
            if entry.primers.is_empty() {
                map.remove(&npc_object_id);
            }
            hit
        }
    }
}

/// Lists unequipped, non-zero-amount Soul Crystals in a player's inventory.
pub(super) fn eligible_soul_crystals(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
) -> Vec<(i32, i64)> {
    let Ok(st) = store.lock() else {
        return Vec::new();
    };
    st.character_by_id(char_id)
        .map(|ch| {
            ch.items
                .iter()
                .filter(|it| {
                    !it.equipped
                        && it.amount > 0
                        && l2_quest_core::soul_crystal::lookup_soul_crystal(it.self_id as i32)
                            .is_some()
                })
                .map(|it| (it.self_id as i32, it.amount))
                .collect()
        })
        .unwrap_or_default()
}

/// Applies a resolved Soul Crystal outcome to SQLite, failing closed (`Unable` + sysmsg `975`)
/// when `WorldStore::exchange_items` returns an error.
fn finalize_soul_crystal_outcome(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    outcome: l2_quest_core::soul_crystal::SoulCrystalOutcome,
    outbound: &mut Vec<OutboundCmd>,
) -> l2_quest_core::soul_crystal::SoulCrystalOutcome {
    use l2_quest_core::soul_crystal::{SoulCrystalOutcome, SYSMSG_SOUL_CRYSTAL_UNABLE};
    match outcome {
        SoulCrystalOutcome::Upgraded {
            old_item_id,
            new_item_id,
            sysmsg_id,
        } => {
            let swap_res = store.lock().map_err(|e| std::io::Error::other(e.to_string())).and_then(
                |mut st| {
                    let wire = world_data.item_wire.get(&(new_item_id as u32));
                    let add_spec = [crate::persistence::AddItemSpec {
                        self_id: new_item_id as u32,
                        name: wire
                            .map(|w| w.name.clone())
                            .unwrap_or_else(|| format!("Soul Crystal {new_item_id}")),
                        amount: 1,
                        enchant: 0,
                        slot: wire.map(|w| w.slot as i32).unwrap_or(0),
                        stackable: false,
                    }];
                    st.exchange_items(char_id, &[(old_item_id as u32, 1)], &add_spec)
                },
            );
            match swap_res {
                Ok(_) => {
                    super::items::refresh_actor_equipment_and_stats(
                        world_data, store, state, conn_id, true, false, true, outbound,
                    );
                    let pkt = encode_console_text(sysmsg_id, &[]);
                    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                    outcome
                }
                Err(err) => {
                    eprintln!(
                        "l2-server: warning: Soul Crystal upgrade swap failed for char {char_id} ({old_item_id}->{new_item_id}): {err}"
                    );
                    let pkt = encode_console_text(SYSMSG_SOUL_CRYSTAL_UNABLE, &[]);
                    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                    SoulCrystalOutcome::Unable {
                        sysmsg_id: SYSMSG_SOUL_CRYSTAL_UNABLE,
                    }
                }
            }
        }
        SoulCrystalOutcome::Broken {
            old_item_id,
            sysmsg_id,
        } => {
            let swap_res = store
                .lock()
                .map_err(|e| std::io::Error::other(e.to_string()))
                .and_then(|mut st| st.exchange_items(char_id, &[(old_item_id as u32, 1)], &[]));
            match swap_res {
                Ok(_) => {
                    super::items::refresh_actor_equipment_and_stats(
                        world_data, store, state, conn_id, true, false, true, outbound,
                    );
                    let pkt = encode_console_text(sysmsg_id, &[]);
                    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                    outcome
                }
                Err(err) => {
                    eprintln!(
                        "l2-server: warning: Soul Crystal shatter swap failed for char {char_id} ({old_item_id}): {err}"
                    );
                    let pkt = encode_console_text(SYSMSG_SOUL_CRYSTAL_UNABLE, &[]);
                    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                    SoulCrystalOutcome::Unable {
                        sysmsg_id: SYSMSG_SOUL_CRYSTAL_UNABLE,
                    }
                }
            }
        }
        SoulCrystalOutcome::Refused { sysmsg_id }
        | SoulCrystalOutcome::Resonated { sysmsg_id }
        | SoulCrystalOutcome::Unable { sysmsg_id } => {
            let pkt = encode_console_text(sysmsg_id, &[]);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            outcome
        }
    }
}

/// Executes Chronicle 4 Soul Crystal absorption (`Q350` / skill `2096`) against `npc_id`,
/// atomically swapping or shattering the carried crystal and sending the C4 system message.
pub(super) fn apply_soul_crystal_absorption(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> l2_quest_core::soul_crystal::SoulCrystalOutcome {
    use l2_quest_core::soul_crystal::{
        resolve_soul_crystal_absorption, SoulCrystalOutcome, SYSMSG_SOUL_CRYSTAL_UNABLE,
    };
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return SoulCrystalOutcome::Unable {
            sysmsg_id: SYSMSG_SOUL_CRYSTAL_UNABLE,
        };
    };
    let carried = eligible_soul_crystals(store, char_id);
    if carried.is_empty() {
        return SoulCrystalOutcome::Unable {
            sysmsg_id: SYSMSG_SOUL_CRYSTAL_UNABLE,
        };
    }
    let roll = state.npc_world.rng.next_f64() * 100.0;
    let outcome = resolve_soul_crystal_absorption(npc_id, &carried, roll);
    finalize_soul_crystal_outcome(world_data, store, state, conn_id, char_id, outcome, outbound)
}

/// Cleans up temporary personal quest spawns owned by a disconnecting character.
pub(super) fn on_session_removed(
    state: &mut WorldState,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    super::npc_world::clear_quest_spawns_for_owner(state, char_id, None, None, outbound);
}

/// Resolves the connection whose actor owns `attacker_id` for quest hooks:
/// direct player hits use the player's session, summon/pet hits credit the
/// summon's owner session (`QuestService.onAttack`: `actor.ownerSession || session`).
pub(super) fn quest_session_for_attacker(state: &WorldState, attacker_id: u32) -> Option<u64> {
    let attacker_char_id = i64::from(attacker_id);
    let owner_char_id = if state.char_to_conn.contains_key(&attacker_char_id) {
        attacker_char_id
    } else {
        state
            .npc_world
            .summons
            .get(&attacker_id)
            .map(|summon| summon.owner_char_id)?
    };
    let &conn_id = state.char_to_conn.get(&owner_char_id)?;
    let session = state.sessions.get(&conn_id)?;
    if session.phase != ConnPhase::InWorld || session.actor.is_none() {
        return None;
    }
    Some(conn_id)
}

fn sync_quest_list_after_hook(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    state: &mut WorldState,
    conn_id: u64,
    before_active: &[i32],
    outbound: &mut Vec<OutboundCmd>,
) {
    let after_active = state
        .sessions
        .get(&conn_id)
        .map(|s| active_quest_entries_with_store(store, char_id, &s.quest_states))
        .unwrap_or_default();
    if after_active.as_slice() != before_active {
        let ql = encode_quest_list(&after_active);
        queue_send(&mut state.sessions, conn_id, &ql, outbound);
    }
}

/// Kill-adjacent quest hook `QuestService.onAttack`: delivers a hit on an NPC
/// (resolved damage before death state changes) to active quests whose
/// `attackNpcs` include `npc_self_id`. Callers pass the ownership-resolved
/// connection returned by `quest_session_for_attacker`.
#[allow(clippy::too_many_arguments)]
pub(super) fn on_npc_attacked(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_self_id: u32,
    hook: QuestHookTarget,
    outbound: &mut Vec<OutboundCmd>,
) {
    let damage = hook.damage;
    let Ok(npc_id) = i32::try_from(npc_self_id) else {
        return;
    };
    let (char_id, before_active, handler_ids) = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        if session.phase != ConnPhase::InWorld {
            return;
        }
        let Some(char_id) = ensure_quests_loaded(store, session) else {
            return;
        };
        let before = active_quest_entries_with_store(store, char_id, &session.quest_states);
        let ids: Vec<i32> = QuestRegistry::global()
            .for_attack_npc(npc_id)
            .filter(|h| {
                quest_record(&session.quest_states, h.id())
                    .is_some_and(|r| r.state == "started")
            })
            .map(|h| h.id())
            .collect();
        (char_id, before, ids)
    };

    for qid in handler_ids {
        let Some(handler) = QuestRegistry::global().get(qid) else {
            continue;
        };
        if handler.run_attack(world_data, store, state, conn_id, char_id, npc_id, hook, outbound) {
            continue;
        }
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, qid).cloned());
        let Some(ctx) = build_actor_context(
            store,
            char_id,
            row.as_ref(),
            effective_quest_adena_rate(&state.sim.config.general),
        ) else {
            continue;
        };
        let mut rng = || state.npc_world.rng.next_f64();
        let outcome = handler.on_attack(&ctx, npc_id, damage, &mut rng);
        let _ = execute_quest_outcome(
            world_data, store, state, conn_id, char_id, handler, npc_id, outcome, 0, outbound,
        );
    }
    sync_quest_list_after_hook(store, char_id, state, conn_id, &before_active, outbound);
}

/// Kill-adjacent quest hook `QuestService.onSkillSee`: delivers a skill cast
/// on a live NPC to active quests whose `skillNpcs` include `npc_self_id`.
/// Currently invoked by the Spoil/Spoil Festival landing (the pre-cutover
/// caller set; Q216 reads it).
#[allow(clippy::too_many_arguments)]
pub(super) fn on_skill_see(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_self_id: u32,
    hook: QuestHookTarget,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Ok(npc_id) = i32::try_from(npc_self_id) else {
        return;
    };
    let skill_id_i32 = hook.skill_id;
    let (char_id, before_active, handler_ids) = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        if session.phase != ConnPhase::InWorld {
            return;
        }
        let Some(char_id) = ensure_quests_loaded(store, session) else {
            return;
        };
        let before = active_quest_entries_with_store(store, char_id, &session.quest_states);
        let ids: Vec<i32> = QuestRegistry::global()
            .for_skill_npc(npc_id)
            .filter(|h| {
                quest_record(&session.quest_states, h.id())
                    .is_some_and(|r| r.state == "started")
            })
            .map(|h| h.id())
            .collect();
        (char_id, before, ids)
    };

    for qid in handler_ids {
        let Some(handler) = QuestRegistry::global().get(qid) else {
            continue;
        };
        if handler.run_skill_see(world_data, store, state, conn_id, char_id, npc_id, hook, outbound) {
            continue;
        }
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, qid).cloned());
        let Some(ctx) = build_actor_context(
            store,
            char_id,
            row.as_ref(),
            effective_quest_adena_rate(&state.sim.config.general),
        ) else {
            continue;
        };
        let outcome = handler.on_skill_see(&ctx, npc_id, skill_id_i32);
        let _ = execute_quest_outcome(
            world_data, store, state, conn_id, char_id, handler, npc_id, outcome, 0, outbound,
        );
    }
    sync_quest_list_after_hook(store, char_id, state, conn_id, &before_active, outbound);
}

/// Kill-adjacent quest hook `QuestService.onSummonDeath`: reports a dead
/// summon/pet to every active handler that implements the hook. The pet
/// template id is passed to handlers, and `pet_object_id` is forwarded as
/// both `npc_object_id` and `source_id` so handlers that lock a summon by
/// world object id (e.g. Q230) match the dying summon.
#[allow(clippy::too_many_arguments)]
pub(super) fn on_summon_death(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    pet_self_id: u32,
    pet_object_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Ok(pet_id) = i32::try_from(pet_self_id) else {
        return;
    };
    let (char_id, before_active, handler_ids) = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        if session.phase != ConnPhase::InWorld {
            return;
        }
        let Some(char_id) = ensure_quests_loaded(store, session) else {
            return;
        };
        let before = active_quest_entries_with_store(store, char_id, &session.quest_states);
        let ids: Vec<i32> = QuestRegistry::global()
            .summon_death_handlers()
            .filter(|h| {
                quest_record(&session.quest_states, h.id())
                    .is_some_and(|r| r.state == "started")
            })
            .map(|h| h.id())
            .collect();
        (char_id, before, ids)
    };

    for qid in handler_ids {
        let Some(handler) = QuestRegistry::global().get(qid) else {
            continue;
        };
        let hook = QuestHookTarget {
            npc_object_id: Some(pet_object_id),
            source_id: Some(pet_object_id),
            damage: 0,
            skill_id: 0,
            is_party_credit: false,
        };
        if handler.run_summon_death(world_data, store, state, conn_id, char_id, pet_id, hook, outbound) {
            continue;
        }
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, qid).cloned());
        let Some(ctx) = build_actor_context(
            store,
            char_id,
            row.as_ref(),
            effective_quest_adena_rate(&state.sim.config.general),
        ) else {
            continue;
        };
        let outcome = handler.on_summon_death(&ctx, pet_id);
        let _ = execute_quest_outcome(
            world_data, store, state, conn_id, char_id, handler, pet_id, outcome, 0, outbound,
        );
    }
    sync_quest_list_after_hook(store, char_id, state, conn_id, &before_active, outbound);
}

impl GameRuntime {
    /// Handles `QuestList` (opcode `0x63` -> `QuestList` `0x80`).
    pub(super) fn on_quest_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let entries = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return;
            };
            if session.phase != ConnPhase::InWorld || session.actor.is_none() {
                return;
            }
            if let Some(char_id) = ensure_quests_loaded(&self.store, session) {
                active_quest_entries_with_store(&self.store, char_id, &session.quest_states)
            } else {
                Vec::new()
            }
        };
        let pkt = encode_quest_list(&entries);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `QuestAbort` (opcode `0x64` -> `onAbort` + `QuestList` `0x80`).
    pub(super) fn on_quest_abort(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        quest_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let (char_id, row_opt) = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return;
            };
            if session.phase != ConnPhase::InWorld || session.actor.is_none() {
                return;
            }
            let Some(char_id) = ensure_quests_loaded(&self.store, session) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let row = quest_record(&session.quest_states, quest_id).cloned();
            (char_id, row)
        };

        let (should_abort, _, _) = l2_quest_core::runtime_rules::abort_dispatch_decision(
            row_opt.is_some(),
            row_opt.as_ref().is_some_and(|r| r.state == "started"),
            true,
        );
        if should_abort {
            if let Some(row) = row_opt.as_ref() {
                if let Some(handler) = QuestRegistry::global().get(quest_id) {
                    let cas_ok = if let Some(direct_ok) = handler.run_abort(
                        &self.world_data,
                        &self.store,
                        state,
                        conn_id,
                        char_id,
                        outbound,
                    ) {
                        direct_ok
                    } else if let Some(ctx) = build_actor_context(
                        &self.store,
                        char_id,
                        Some(row),
                        effective_quest_adena_rate(&state.sim.config.general),
                    ) {
                        let abort_step = handler.on_abort(&ctx);
                        apply_step_and_notify(
                            &self.world_data,
                            &self.store,
                            state,
                            conn_id,
                            char_id,
                            quest_id,
                            Some(row),
                            &abort_step,
                            None,
                            outbound,
                        )
                    } else {
                        true
                    };
                    let (_, action_failed, _) =
                        l2_quest_core::runtime_rules::abort_dispatch_decision(
                            true, true, cas_ok,
                        );
                    if action_failed {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    }
                }
            }
        }

        let entries = state
            .sessions
            .get(&conn_id)
            .map(|s| active_quest_entries_with_store(&self.store, char_id, &s.quest_states))
            .unwrap_or_default();
        let pkt = encode_quest_list(&entries);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use l2_c4_protocol::PacketReader;

    static QUEST_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = QUEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_quest_test_{tag}_{}_{}",
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn setup_quest_runtime(level: i32) -> (LocalTempDir, GameRuntime, u64, i64, u32) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new("quest");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };

        let mut st_lock = runtime.state.lock().unwrap();
        let lector_tmpl = Arc::clone(runtime.world_data.npc_templates.get(&7001).expect("Lector"));
        let lector_id = st_lock.npc_world.allocate_id();
        st_lock.npc_world.npcs.insert(
            lector_id,
            NpcInstance {
                id: lector_id,
                template: lector_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
            show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );

        let char_id = {
            let mut db = runtime.store.lock().unwrap();
            db.create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "QuestHero".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level,
                hp: 80.0,
                max_hp: 80.0,
                mp: 30.0,
                max_mp: 30.0,
                cp: 32.0,
                max_cp: 32.0,
                loc_x: -86360,
                loc_y: 243267,
                loc_z: -3717,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap()
            .id
        };

        let (_, view) = {
            let db = runtime.store.lock().unwrap();
            let ch = db.character_by_id(char_id).unwrap();
            build_user_info_and_view(&ch, &runtime.world_data, 0)
        };
        let conn_id = 1u64;
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some("headless_1".to_string());
        sess.selected_char_id = Some(char_id);
        sess.actor = Some(view);
        sess.active_npc_talk = Some(super::super::npc_dialog::ActiveNpcTalk {
            self_id: 7001,
            object_id: lector_id,
            name: "Lector".to_string(),
            title: "Weapons Trader".to_string(),
        });
        st_lock.sessions.insert(conn_id, sess);
        drop(st_lock);
        (temp, runtime, conn_id, char_id, lector_id)
    }

    fn packets_from(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    fn adena_amount(runtime: &GameRuntime, char_id: i64) -> i64 {
        runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|item| item.self_id == 57)
            .map(|item| item.amount)
            .sum()
    }

    fn give_stackable_item(
        runtime: &GameRuntime,
        char_id: i64,
        self_id: u32,
        name: &str,
        amount: i64,
    ) {
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id,
                    name: name.to_string(),
                    amount,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
    }

    fn turn_in_q303(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
    ) -> Vec<Vec<u8>> {
        give_stackable_item(runtime, char_id, 963, "Arrowhead", 10);
        let mut start_out = Vec::new();
        runtime.on_html_link(state, conn_id, "quest 303 start", &mut start_out);
        let mut out = Vec::new();
        runtime.on_html_link(state, conn_id, "quest 303 show_quest", &mut out);
        packets_from(&out)
    }

    fn parse_quest_list(pkt: &[u8]) -> Vec<(i32, i32)> {
        assert_eq!(pkt[0], 0x80);
        let mut r = PacketReader::new(pkt);
        let count = r.read_h().unwrap() as usize;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push((r.read_d().unwrap(), r.read_d().unwrap()));
        }
        out
    }

    #[test]
    fn q258_accept_list_persist_and_abort_matches_c4_wire_and_reclaims_quest_items() {
        let (_temp, runtime, conn_id, char_id, _) = setup_quest_runtime(5);
        let mut state = runtime.state.lock().unwrap();

        // 1. Open Lector quest dialog via `html 7001-quest` -> offers Q258 accept link.
        let mut out_talk = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "html 7001-quest", &mut out_talk);
        let talk_pkts = packets_from(&out_talk);
        assert_eq!(
            talk_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x0f, 0x25]
        );
        let mut hr = PacketReader::new(&talk_pkts[0]);
        let _ = hr.read_d().unwrap();
        let html = hr.read_s().unwrap();
        assert!(html.contains(r#"bypass -h quest 258 start"#));

        // 2. Accept Q258 -> QuestList (0x80), PlaySound, NpcHtml (0x0f), ActionFailed (0x25).
        let mut out_accept = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "quest 258 start", &mut out_accept);
        let accept_pkts = packets_from(&out_accept);
        assert!(accept_pkts.iter().any(|p| p[0] == 0x80));
        assert!(accept_pkts.iter().any(|p| p[0] == 0x0f));
        assert_eq!(accept_pkts.last().unwrap()[0], 0x25);

        // 3. Explicit QuestList (0x63) returns [(258, 1)] and SQLite has row.
        let mut out_ql1 = Vec::new();
        runtime.on_quest_list(&mut state, conn_id, &mut out_ql1);
        let ql1 = packets_from(&out_ql1);
        assert_eq!(parse_quest_list(&ql1[0]), vec![(258, 1)]);
        {
            let db = runtime.store.lock().unwrap();
            let rows = db.quests_for_character(char_id).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].quest_id, 258);
            assert_eq!(rows[0].state, "started");
            assert_eq!(rows[0].variables.get("cond").map(String::as_str), Some("1"));
        }

        // Grant 3 Wolf Pelts (702) and verify QuestAbort reclaims them and removes Q258 from QuestList.
        {
            let mut db = runtime.store.lock().unwrap();
            db.add_item(
                char_id,
                AddItemSpec {
                    self_id: 702,
                    name: "Wolf Pelt".to_string(),
                    amount: 3,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        let mut out_abort = Vec::new();
        runtime.on_quest_abort(&mut state, conn_id, 258, &mut out_abort);
        let abort_pkts = packets_from(&out_abort);
        let ql2 = abort_pkts.iter().find(|p| p[0] == 0x80).expect("QuestList");
        assert!(parse_quest_list(ql2).is_empty());
        {
            let db = runtime.store.lock().unwrap();
            let ch = db.character_by_id(char_id).unwrap();
            assert!(ch.items.iter().all(|it| it.self_id != 702));
            let rows = db.quests_for_character(char_id).unwrap();
            assert_eq!(rows[0].state, "created");
        }
    }

    // Generic hook dispatch for onAttack / onSkillSee / onSummonDeath.
    // The test-only handler (quest 990001) records each hook invocation; it is
    // registered only in test builds and only runs when a session has the quest
    // marked `started`, so production/other tests are unaffected.
    #[test]
    fn quest_hook_dispatch_runs_on_attack_skill_see_and_summon_death() {
        let _guard = super::test_hooks::lock();
        super::test_hooks::reset();
        let (_temp, runtime, conn_id, _char_id, _) = setup_quest_runtime(5);
        let world_data = Arc::clone(&runtime.world_data);
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();

        // Negative control: with no started quest, every hook is a no-op.
        on_npc_attacked(&world_data, &runtime.store, &mut state, conn_id, 794, QuestHookTarget { npc_object_id: None, source_id: None, damage: 25, skill_id: 0, is_party_credit: false }, &mut out);
        on_skill_see(&world_data, &runtime.store, &mut state, conn_id, 794, QuestHookTarget { npc_object_id: None, source_id: None, damage: 0, skill_id: 254, is_party_credit: false }, &mut out);
        on_summon_death(&world_data, &runtime.store, &mut state, conn_id, 12006, 1, &mut out);
        assert_eq!(super::test_hooks::attack_calls(), 0);
        assert_eq!(super::test_hooks::skill_see_calls(), 0);
        assert_eq!(super::test_hooks::summon_death_calls(), 0);
        assert!(out.is_empty());

        // Start the test-only hook quest.
        {
            let session = state.sessions.get_mut(&conn_id).unwrap();
            session.quest_states.push(CharacterQuestRecord {
                quest_id: super::test_hooks::TEST_QUEST_ID,
                state: "started".to_string(),
                variables: BTreeMap::new(),
            });
            session.quest_states_loaded = true;
        }

        // onAttack: damage and npc self id reach the handler.
        out.clear();
        on_npc_attacked(&world_data, &runtime.store, &mut state, conn_id, 794, QuestHookTarget { npc_object_id: None, source_id: None, damage: 25, skill_id: 0, is_party_credit: false }, &mut out);
        assert_eq!(super::test_hooks::attack_calls(), 1);
        assert_eq!(super::test_hooks::attack_npc(), 794);
        assert_eq!(super::test_hooks::attack_damage(), 25);
        assert!(out.is_empty(), "None outcome emits no packets");

        // onSkillSee: skill id reaches the handler.
        on_skill_see(&world_data, &runtime.store, &mut state, conn_id, 794, QuestHookTarget { npc_object_id: None, source_id: None, damage: 0, skill_id: 254, is_party_credit: false }, &mut out);
        assert_eq!(super::test_hooks::skill_see_calls(), 1);
        assert_eq!(super::test_hooks::skill_id(), 254);

        // onSummonDeath: generic fallback receives pet self id. Real Q230
        // summon-death object-id matching through `SecondProfQuestHandler` is
        // verified in `q230_summon_death_matches_locked_pet_object_id_through_hook_adapter`.
        on_summon_death(&world_data, &runtime.store, &mut state, conn_id, 12006, 1, &mut out);
        assert_eq!(super::test_hooks::summon_death_calls(), 1);
        assert_eq!(super::test_hooks::pet_self_id(), 12006);

        // Negative control: a non-matching NPC id does not dispatch onAttack.
        on_npc_attacked(&world_data, &runtime.store, &mut state, conn_id, 7001, QuestHookTarget { npc_object_id: None, source_id: None, damage: 25, skill_id: 0, is_party_credit: false }, &mut out);
        on_skill_see(&world_data, &runtime.store, &mut state, conn_id, 7001, QuestHookTarget { npc_object_id: None, source_id: None, damage: 0, skill_id: 254, is_party_credit: false }, &mut out);
        assert_eq!(super::test_hooks::attack_calls(), 1);
        assert_eq!(super::test_hooks::skill_see_calls(), 1);
    }

    #[test]
    fn q230_summon_death_matches_locked_pet_object_id_through_hook_adapter() {
        use super::super::npc_world::QuestOwnedSpawn;
        use super::super::summon::{SummonControlMode, SummonState};
        use l2_hot_world_core::{EntitySpec, FLAG_ALIVE, FLAG_NPC};

        let (_temp, runtime, conn_id, char_id, _) = setup_quest_runtime(40);
        let world_data = Arc::clone(&runtime.world_data);
        let player_id = char_id as u32;
        let duel_tmpl = Arc::clone(
            world_data
                .npc_templates
                .get(&5102)
                .expect("Q230 duel mob 5102 template"),
        );
        let mut summon_tmpl = (*duel_tmpl).clone();
        summon_tmpl.self_id = 12006;
        summon_tmpl.kind = "Summon".to_string();
        summon_tmpl.max_hp = 100.0;
        let summon_tmpl = Arc::new(summon_tmpl);

        let spawn_duel_mob = |state: &mut WorldState| -> u32 {
            let oid = state.npc_world.allocate_id();
            state.npc_world.npcs.insert(
                oid,
                NpcInstance {
                    id: oid,
                    template: Arc::clone(&duel_tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    show_summon_animation: false,
                    state_attack: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: 0,
                    home_y: 0,
                    home_z: 0,
                },
            );
            state.npc_world.quest_spawns.insert(
                oid,
                QuestOwnedSpawn {
                    owner_char_id: char_id,
                    quest_id: 230,
                    template_id: 5102,
                    despawn_at_ms: u64::MAX,
                },
            );
            state
                .hot_world
                .upsert_entity(EntitySpec {
                    entity_id: oid,
                    flags: FLAG_ALIVE | FLAG_NPC,
                    hp: 5000.0,
                    max_hp: 5000.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    hp_regen: 0.0,
                    mp_regen: 0.0,
                    cp_regen: 0.0,
                    x: 10.0,
                    y: 0.0,
                    z: 0.0,
                    move_speed: 100.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
            state.aoi_grid.upsert(oid, 10.0, 0.0);
            oid
        };

        let spawn_summon = |state: &mut WorldState| -> u32 {
            let oid = state.npc_world.allocate_id();
            state.npc_world.npcs.insert(
                oid,
                NpcInstance {
                    id: oid,
                    template: Arc::clone(&summon_tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    show_summon_animation: false,
                    state_attack: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: 0,
                    home_y: 0,
                    home_z: 0,
                },
            );
            state.npc_world.summons.insert(
                oid,
                SummonState::new_servitor(
                    char_id,
                    0,
                    SummonControlMode::Follow,
                    true,
                    60_000,
                    60_000,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                ),
            );
            state
                .hot_world
                .upsert_entity(EntitySpec {
                    entity_id: oid,
                    flags: FLAG_ALIVE | FLAG_NPC,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 10.0,
                    max_mp: 10.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    hp_regen: 0.0,
                    mp_regen: 0.0,
                    cp_regen: 0.0,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    move_speed: 100.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
            state.aoi_grid.upsert(oid, 0.0, 0.0);
            oid
        };

        let item_amt = |item_id: u32| -> i64 {
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|it| it.self_id == item_id)
                .map(|it| it.amount)
                .sum()
        };

        let mut state = runtime.state.lock().unwrap();
        let t0 = state.wall_clock.now_ms();
        state.char_to_conn.insert(char_id, conn_id);
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE,
                hp: 500.0,
                max_hp: 500.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 100.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.aoi_grid.upsert(player_id, 0.0, 0.0);

        let duel_mob_oid = spawn_duel_mob(&mut state);
        let pet_a_oid = spawn_summon(&mut state);
        let pet_b_oid = spawn_summon(&mut state);
        state.npc_world.owner_to_summon.insert(char_id, pet_a_oid);

        state.sessions.get_mut(&conn_id).unwrap().quest_states_loaded = true;
        let mut init_vars = BTreeMap::new();
        init_vars.insert("cond".to_string(), "1".to_string());
        init_vars.insert("duel".to_string(), "1".to_string());
        init_vars.insert("pet".to_string(), "0".to_string());
        let mut out = Vec::new();
        assert!(apply_step_and_notify(
            &world_data,
            &runtime.store,
            &mut state,
            conn_id,
            char_id,
            230,
            None,
            &QuestStepSpec {
                takes: Vec::new(),
                gives: vec![(3360, 1)],
                exp: 0,
                sp: 0,
                status: QuestStatus::Started,
                variables: init_vars,
                beginner_received: None,
            },
            None,
            &mut out,
        ));
        // Negative control 1: unattacked duel (pet = 0) ignores summon death (real id and 0).
        on_summon_death(&world_data, &runtime.store, &mut state, conn_id, 12006, pet_a_oid, &mut out);
        on_summon_death(&world_data, &runtime.store, &mut state, conn_id, 12006, 0, &mut out);
        {
            let rec = quest_record(&state.sessions[&conn_id].quest_states, 230).unwrap();
            assert_eq!(rec.variables.get("duel").map(String::as_str), Some("1"));
            assert_eq!(rec.variables.get("pet").map(String::as_str), Some("0"));
        }
        assert_eq!(item_amt(3360), 1);
        assert_eq!(item_amt(3363), 0);
        assert!(state.npc_world.quest_spawns.contains_key(&duel_mob_oid));

        // Lock pet_a_oid through the real combat damage hook -> quest_adapters -> q230_on_attack.
        super::super::combat::apply_damage_with_stats(
            &world_data,
            &runtime.store,
            &mut state,
            pet_a_oid,
            duel_mob_oid,
            25,
            t0,
            &mut out,
        );
        {
            let rec = quest_record(&state.sessions[&conn_id].quest_states, 230).unwrap();
            assert_eq!(rec.variables.get("duel").map(String::as_str), Some("1"));
            assert_eq!(rec.variables.get("pet").map(String::as_str), Some(pet_a_oid.to_string()).as_deref());
        }
        assert_eq!(item_amt(3360), 0);
        assert_eq!(item_amt(3361), 1);

        // Negative control 2: killing a different summon (pet_b_oid) does not advance Q230.
        super::super::combat::apply_damage_with_stats(
            &world_data,
            &runtime.store,
            &mut state,
            player_id,
            pet_b_oid,
            500,
            t0 + 100,
            &mut out,
        );
        assert!(state.npc_world.npcs[&pet_b_oid].dead);
        {
            let rec = quest_record(&state.sessions[&conn_id].quest_states, 230).unwrap();
            assert_eq!(rec.variables.get("duel").map(String::as_str), Some("1"));
            assert_eq!(rec.variables.get("pet").map(String::as_str), Some(pet_a_oid.to_string()).as_deref());
        }
        assert_eq!(item_amt(3361), 1);
        assert_eq!(item_amt(3363), 0);
        assert!(state.npc_world.quest_spawns.contains_key(&duel_mob_oid));

        // Positive control: killing the locked summon (pet_a_oid) flows through combat ->
        // on_summon_death -> SecondProfQuestHandler(230) -> crystal 3363 and resets duel/pet/spawn.
        super::super::combat::apply_damage_with_stats(
            &world_data,
            &runtime.store,
            &mut state,
            player_id,
            pet_a_oid,
            500,
            t0 + 200,
            &mut out,
        );
        assert!(state.npc_world.npcs[&pet_a_oid].dead);
        {
            let rec = quest_record(&state.sessions[&conn_id].quest_states, 230).unwrap();
            assert_eq!(rec.variables.get("duel").map(String::as_str), Some("0"));
            assert_eq!(rec.variables.get("pet").map(String::as_str), Some("0"));
        }
        assert_eq!(item_amt(3361), 0);
        assert_eq!(item_amt(3363), 1);
        assert!(!state.npc_world.quest_spawns.contains_key(&duel_mob_oid));

        // Negative control 3: attacking a locked duel with a different summon forfeits (crystal 3362),
        // and a subsequent summon death after duel reset does not grant crystal 3363.
        let duel_mob_2_oid = spawn_duel_mob(&mut state);
        let pet_c_oid = spawn_summon(&mut state);
        let pet_d_oid = spawn_summon(&mut state);
        state.npc_world.owner_to_summon.insert(char_id, pet_c_oid);
        let prev_row = quest_record(&state.sessions[&conn_id].quest_states, 230)
            .cloned()
            .expect("Q230 row");
        let mut reset_vars = prev_row.variables.clone();
        reset_vars.insert("duel".to_string(), "1".to_string());
        reset_vars.insert("pet".to_string(), pet_c_oid.to_string());
        assert!(apply_step_and_notify(
            &world_data,
            &runtime.store,
            &mut state,
            conn_id,
            char_id,
            230,
            Some(&prev_row),
            &QuestStepSpec {
                takes: Vec::new(),
                gives: vec![(3361, 1)],
                exp: 0,
                sp: 0,
                status: QuestStatus::Started,
                variables: reset_vars,
                beginner_received: None,
            },
            None,
            &mut out,
        ));
        super::super::combat::apply_damage_with_stats(
            &world_data,
            &runtime.store,
            &mut state,
            pet_d_oid,
            duel_mob_2_oid,
            25,
            t0 + 300,
            &mut out,
        );
        {
            let rec = quest_record(&state.sessions[&conn_id].quest_states, 230).unwrap();
            assert_eq!(rec.variables.get("duel").map(String::as_str), Some("0"));
            assert_eq!(rec.variables.get("pet").map(String::as_str), Some("0"));
        }
        assert_eq!(item_amt(3361), 0);
        assert_eq!(item_amt(3362), 1);
        assert_eq!(item_amt(3363), 0);
        assert!(!state.npc_world.quest_spawns.contains_key(&duel_mob_2_oid));
        on_summon_death(&world_data, &runtime.store, &mut state, conn_id, 12006, pet_c_oid, &mut out);
        assert_eq!(item_amt(3362), 1);
        assert_eq!(item_amt(3363), 0);
    }

    #[test]
    fn q258_rejects_underleveled_accept_and_wrong_npc() {
        let (_temp, runtime, conn_id, _, _) = setup_quest_runtime(1);
        let mut state = runtime.state.lock().unwrap();

        // Level 1 cannot start Q258 (minLevel = 3).
        let mut out_low = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "quest 258 start", &mut out_low);
        assert!(packets_from(&out_low).is_empty());

        // Wrong NPC (7005) cannot handle Q258 event.
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.active_npc_talk.as_mut().unwrap().self_id = 7005;
        }
        let mut out_wrong_npc = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "quest 258 start", &mut out_wrong_npc);
        assert!(packets_from(&out_wrong_npc).is_empty());
    }

    #[test]
    fn quest_exp_award_respects_effective_content_cap() {
        let (_temp, runtime, conn_id, char_id, _) = setup_quest_runtime(39);
        let max_allowed_40 = runtime.world_data.static_world.experience().levels[40] - 1;
        let mut state = runtime.state.lock().unwrap();
        state.sim.config.general.max_level = 50;
        state.sim.config.progression.content_cap = Some(40);
        let step = QuestStepSpec {
            takes: Vec::new(),
            gives: Vec::new(),
            exp: 10_000_000_000,
            sp: 5,
            status: QuestStatus::Started,
            variables: std::collections::BTreeMap::new(),
            beginner_received: None,
        };
        let mut out = Vec::new();
        assert!(apply_step_and_notify(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            char_id,
            999,
            None,
            &step,
            None,
            &mut out,
        ));
        drop(state);
        let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!(ch.level, 40, "quest EXP must stop at contentCap 40");
        assert_eq!(
            ch.exp as u64, max_allowed_40,
            "quest EXP clamps to maximumAllowedExperience(40)"
        );
        assert_eq!(ch.sp, 5, "SP still granted under an EXP cap");
    }

    #[test]
    fn quest_award_does_not_downgrade_over_cap_character() {
        let (_temp, runtime, conn_id, char_id, _) = setup_quest_runtime(60);
        let levels = runtime.world_data.static_world.experience().levels.clone();
        let exp_at_60 = levels[59];
        runtime
            .store
            .lock()
            .unwrap()
            .record_experience(char_id, 60, exp_at_60 as i64, 0, true)
            .unwrap();
        let mut state = runtime.state.lock().unwrap();
        state.sim.config.general.max_level = 50;
        state.sim.config.progression.content_cap = Some(40);
        let step = QuestStepSpec {
            takes: Vec::new(),
            gives: Vec::new(),
            exp: 0,
            sp: 5,
            status: QuestStatus::Started,
            variables: std::collections::BTreeMap::new(),
            beginner_received: None,
        };
        let mut out = Vec::new();
        assert!(apply_step_and_notify(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            char_id,
            999,
            None,
            &step,
            None,
            &mut out,
        ));
        drop(state);
        let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!(ch.level, 60, "SP-only quest must not downgrade level 60");
        assert_eq!(ch.exp as u64, exp_at_60, "over-cap EXP must be preserved");
        assert_eq!(ch.sp, 5);
    }

    fn console_text_params(pkts: &[Vec<u8>], wanted_id: i32) -> Option<Vec<i32>> {
        for pkt in pkts {
            if pkt[0] != 0x64 {
                continue;
            }
            let mut r = PacketReader::new(pkt);
            if r.read_d().ok()? != wanted_id {
                continue;
            }
            let count = r.read_d().ok()?;
            let mut params = Vec::new();
            for _ in 0..count.max(0) {
                let kind = r.read_d().ok()?;
                assert_eq!(kind, 1, "expected numeric ConsoleText params");
                params.push(r.read_d().ok()?);
            }
            return Some(params);
        }
        None
    }

    #[test]
    fn quest_exp_scales_by_preset_rates_and_exp_mul() {
        let (_temp, runtime, conn_id, char_id, _) = setup_quest_runtime(39);
        // Equip D-grade boots with no Expertise passive -> C4 grade penalty expMul 0.22.
        let equipped_item_id = {
            let mut db = runtime.store.lock().unwrap();
            let items = db
                .add_item(
                    char_id,
                    AddItemSpec {
                        self_id: 40,
                        name: "Leather Boots".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 12,
                        stackable: false,
                    },
                )
                .unwrap();
            let item_id = items[0].id;
            db.apply_equip_changes(
                char_id,
                &[crate::persistence::EquipStateChange {
                    item_id,
                    equipped: true,
                    slot: 12,
                }],
            )
            .unwrap();
            item_id
        };
        let (exp_before, sp_before, level_before) = {
            let db = runtime.store.lock().unwrap();
            let ch = db.character_by_id(char_id).unwrap();
            (ch.exp, ch.sp, ch.level)
        };

        let mut state = runtime.state.lock().unwrap();
        state.sim.config.general.progression_preset = "x10".to_string();
        state.sim.config.general.quest_reward_rate = 2.0;
        state.sim.config.general.quest_exp_rate = Some(3.0);
        state.sim.config.general.quest_sp_rate = Some(4.0);
        let step = QuestStepSpec {
            takes: Vec::new(),
            gives: Vec::new(),
            exp: 1_000,
            sp: 10,
            status: QuestStatus::Started,
            variables: std::collections::BTreeMap::new(),
            beginner_received: None,
        };
        let mut out = Vec::new();
        assert!(apply_step_and_notify(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            char_id,
            999,
            None,
            &step,
            None,
            &mut out,
        ));
        drop(state);
        let pkts = packets_from(&out);
        // questExp = preset 10 * questExpRate 3.0 = 30; expMul 0.22 applies to both EXP and SP:
        // round(1000 * 30 * 0.22) = 6600; questSp = 10 * 4.0 = 40 -> round(10 * 40 * 0.22) = 88.
        assert_eq!(
            console_text_params(&pkts, 95),
            Some(vec![6_600, 88]),
            "ConsoleText 95 must carry the scaled quest EXP/SP"
        );
        let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!(ch.exp, exp_before + 6_600);
        assert_eq!(ch.sp, sp_before + 88);
        assert_eq!(ch.level, level_before);

        // Negative control: remove the grade-penalized equipment -> expMul 1.0,
        // so the same step grants 1000 * 30 = 30000 EXP and 10 * 40 = 400 SP.
        {
            let mut db = runtime.store.lock().unwrap();
            db.apply_equip_changes(
                char_id,
                &[crate::persistence::EquipStateChange {
                    item_id: equipped_item_id,
                    equipped: false,
                    slot: 0,
                }],
            )
            .unwrap();
        }
        let mut state = runtime.state.lock().unwrap();
        let step2 = QuestStepSpec {
            takes: Vec::new(),
            gives: Vec::new(),
            exp: 1_000,
            sp: 10,
            status: QuestStatus::Started,
            variables: std::collections::BTreeMap::new(),
            beginner_received: None,
        };
        let mut out2 = Vec::new();
        assert!(apply_step_and_notify(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            char_id,
            998,
            None,
            &step2,
            None,
            &mut out2,
        ));
        drop(state);
        let pkts2 = packets_from(&out2);
        assert_eq!(
            console_text_params(&pkts2, 95),
            Some(vec![30_000, 400]),
            "without a grade penalty expMul is 1.0"
        );
        let ch2 = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!(ch2.exp, exp_before + 6_600 + 30_000);
        assert_eq!(ch2.sp, sp_before + 88 + 400);
    }

    #[test]
    fn quest_level_up_awards_skills_fills_vitals_and_emits_levelup_packets() {
        let (_temp, runtime, conn_id, char_id, _) = setup_quest_runtime(14);
        {
            let mut db = runtime.store.lock().unwrap();
            db.record_experience(char_id, 14, 253_500, 0, true).unwrap();
        }
        let mut state = runtime.state.lock().unwrap();
        // This test verifies autoLearnSkills=true skill grants on quest level-up.
        state.sim.config.general.auto_learn_skills = true;
        let step = QuestStepSpec {
            takes: Vec::new(),
            gives: Vec::new(),
            exp: 2_000,
            sp: 0,
            status: QuestStatus::Started,
            variables: std::collections::BTreeMap::new(),
            beginner_received: None,
        };
        let mut out = Vec::new();
        assert!(apply_step_and_notify(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            char_id,
            999,
            None,
            &step,
            None,
            &mut out,
        ));
        drop(state);

        let pkts = packets_from(&out);
        // Level-up packet sequence: ConsoleText 95, SocialAction(15), ConsoleText 96,
        // UserInfo, SkillsList, full StatusUpdate.
        assert_eq!(
            console_text_params(&pkts, 95),
            Some(vec![2_000, 0]),
            "earned EXP/SP ConsoleText"
        );
        assert!(
            pkts.iter().any(|p| {
                if p[0] != 0x2d {
                    return false;
                }
                let mut r = PacketReader::new(p);
                r.read_d().ok() == Some(char_id as i32) && r.read_d().ok() == Some(15)
            }),
            "SocialAction 15 level-up animation"
        );
        assert!(
            console_text_params(&pkts, 96).is_some(),
            "ConsoleText 96 level-up caption"
        );
        assert!(pkts.iter().any(|p| p[0] == 0x04), "UserInfo refresh");
        assert!(pkts.iter().any(|p| p[0] == 0x0e), "full StatusUpdate");
        let skills_pkt = pkts
            .iter()
            .find(|p| p[0] == 0x58)
            .expect("SkillsList (0x58) after level-up");
        let mut sr = PacketReader::new(skills_pkt);
        let count = sr.read_d().unwrap() as usize;
        let mut skills = std::collections::HashMap::new();
        for _ in 0..count {
            let passive = sr.read_d().unwrap();
            let level = sr.read_d().unwrap();
            let id = sr.read_d().unwrap();
            skills.insert(id, (level, passive));
        }
        // C4 Level 15 Human Fighter tree awards.
        for (id, expected_level) in [(3, 9), (16, 9), (56, 9), (141, 3), (142, 5)] {
            assert_eq!(
                skills.get(&id).map(|&(lv, _)| lv),
                Some(expected_level),
                "SkillsList must carry L15 skill {id}"
            );
        }

        let db = runtime.store.lock().unwrap();
        let ch = db.character_by_id(char_id).unwrap();
        assert_eq!(ch.level, 15, "253500 + 2000 EXP reaches C4 level 15");
        assert_eq!(ch.exp, 255_500);
        assert_eq!(ch.hp, ch.max_hp, "level-up fills HP (fillupVitals)");
        assert_eq!(ch.mp, ch.max_mp, "level-up fills MP (fillupVitals)");
        assert!(ch.max_hp > 80.0, "max HP grows with the level");
        let db_skills: std::collections::HashMap<i32, i32> = db
            .skills_for_character(char_id)
            .into_iter()
            .map(|(id, lv, _)| (id, lv))
            .collect();
        for (id, expected_level) in [(3, 9), (16, 9), (56, 9), (141, 3), (142, 5)] {
            assert_eq!(
                db_skills.get(&id).copied(),
                Some(expected_level),
                "level-up must persist L15 skill {id}"
            );
        }
    }

    #[test]
    fn q303_quest_reward_scaling_and_levelup_over_request_packets() {
        let (_temp, runtime, conn_id, char_id, _) = setup_quest_runtime(14);
        {
            let mut db = runtime.store.lock().unwrap();
            db.record_experience(char_id, 14, 253_500, 0, true).unwrap();
            db.add_item(
                char_id,
                AddItemSpec {
                    self_id: 963,
                    name: "Arrowhead".to_string(),
                    amount: 10,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        let mut state = runtime.state.lock().unwrap();
        state
            .sessions
            .get_mut(&conn_id)
            .unwrap()
            .active_npc_talk
            .as_mut()
            .unwrap()
            .self_id = 7029;
        state.sim.config.general.progression_preset = "x10".to_string();
        state.sim.config.general.quest_reward_rate = 3.0;
        // This test verifies autoLearnSkills=true skill grants on quest level-up.
        state.sim.config.general.auto_learn_skills = true;
        let mut start_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "quest 303 start", &mut start_out);
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .quests_for_character(char_id)
                .unwrap()
                .iter()
                .any(|row| row.quest_id == 303 && row.state == "started"),
            "Q303 must start through the real bypass handler"
        );

        let mut out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "quest 303 show_quest", &mut out);
        drop(state);

        let pkts = packets_from(&out);
        // Raw Q303 reward EXP 2000 * preset x10 * questRewardRate 3.0 = 60000.
        assert_eq!(
            console_text_params(&pkts, 95),
            Some(vec![60_000, 0]),
            "Q303 turn-in must emit scaled ConsoleText 95 [60000, 0]"
        );
        assert!(
            pkts.iter().any(|p| {
                if p[0] != 0x2d {
                    return false;
                }
                let mut r = PacketReader::new(p);
                r.read_d().ok() == Some(char_id as i32) && r.read_d().ok() == Some(15)
            }),
            "level-up SocialAction 15"
        );
        assert!(
            console_text_params(&pkts, 96).is_some(),
            "level-up ConsoleText 96"
        );
        assert!(pkts.iter().any(|p| p[0] == 0x04), "UserInfo refresh");
        assert!(pkts.iter().any(|p| p[0] == 0x0e), "full StatusUpdate");
        let skills_pkt = pkts
            .iter()
            .find(|p| p[0] == 0x58)
            .expect("SkillsList after quest level-up");
        let mut sr = PacketReader::new(skills_pkt);
        let count = sr.read_d().unwrap() as usize;
        let mut skills = std::collections::HashMap::new();
        for _ in 0..count {
            let passive = sr.read_d().unwrap();
            let level = sr.read_d().unwrap();
            let id = sr.read_d().unwrap();
            skills.insert(id, (level, passive));
        }
        for (id, expected_level) in [(3, 9), (16, 9), (56, 9), (141, 3), (142, 5)] {
            assert_eq!(
                skills.get(&id).map(|&(lv, _)| lv),
                Some(expected_level),
                "SkillsList must contain Level 15 skill {id}"
            );
        }
        let db = runtime.store.lock().unwrap();
        let ch = db.character_by_id(char_id).unwrap();
        assert_eq!(
            (ch.level, ch.exp),
            (15, 313_500),
            "253500 + 60000 EXP must resolve C4 level 15"
        );
        assert_eq!(ch.hp, ch.max_hp, "level-up fills HP");
        assert_eq!(ch.mp, ch.max_mp, "level-up fills MP");
        assert!(
            ch.items.iter().all(|item| item.self_id != 963),
            "Q303 turn-in consumes the 10 arrowheads"
        );
        let adena: i64 = ch
            .items
            .iter()
            .filter(|item| item.self_id == 57)
            .map(|item| item.amount)
            .sum();
        assert_eq!(
            adena, 30_000,
            "Q303 authored 1000 Adena * preset x10 * questRewardRate 3.0 = 30000"
        );
    }

    #[test]
    fn q303_quest_adena_override_and_x1_negative_control() {
        let (_temp, runtime, conn_id, char_id, _) = setup_quest_runtime(14);
        let mut state = runtime.state.lock().unwrap();
        state
            .sessions
            .get_mut(&conn_id)
            .unwrap()
            .active_npc_talk
            .as_mut()
            .unwrap()
            .self_id = 7029;
        state.sim.config.general.progression_preset = "x10".to_string();
        state.sim.config.general.quest_reward_rate = 3.0;
        state.sim.config.general.quest_adena_rate = Some(2.0);
        let _ = turn_in_q303(&runtime, &mut state, conn_id, char_id);
        drop(state);
        assert_eq!(
            adena_amount(&runtime, char_id),
            20_000,
            "questAdenaRate 2.0 overrides questRewardRate 3.0: floor(1000 * 10 * 2)"
        );

        // Repeat the quest with x1 / questRewardRate 1.0 and questAdenaRate
        // cleared: the fallback is 1.0, so the authored 1000 Adena is unscaled.
        let mut state = runtime.state.lock().unwrap();
        state.sim.config.general.progression_preset = "x1".to_string();
        state.sim.config.general.quest_reward_rate = 1.0;
        state.sim.config.general.quest_adena_rate = None;
        let _ = turn_in_q303(&runtime, &mut state, conn_id, char_id);
        drop(state);
        assert_eq!(
            adena_amount(&runtime, char_id),
            21_000,
            "x1/rate 1 adds the authored 1000 Adena as a negative control"
        );
    }

    #[test]
    fn q325_show_quest_bypass_rejects_unstarted_non_start_npc() {
        let (_temp, runtime, conn_id, char_id, _) = setup_quest_runtime(15);
        let mut state = runtime.state.lock().unwrap();
        {
            let sess = state.sessions.get_mut(&conn_id).unwrap();
            sess.actor.as_mut().unwrap().level = 20;
            sess.active_npc_talk.as_mut().unwrap().self_id = 7434;
        }
        // Negative control: forged show_quest at non-start NPC 7434 while unstarted.
        let mut bad_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "quest 325 show_quest", &mut bad_out);
        assert!(
            bad_out.is_empty(),
            "unstarted Q325 show_quest at non-start NPC 7434 must produce no HTML"
        );
        // Positive control: show_quest at start NPC 7336 opens Q325 accept dialog.
        state
            .sessions
            .get_mut(&conn_id)
            .unwrap()
            .active_npc_talk
            .as_mut()
            .unwrap()
            .self_id = 7336;
        let mut ok_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "quest 325 show_quest", &mut ok_out);
        assert!(
            !ok_out.is_empty(),
            "unstarted Q325 show_quest at start NPC 7336 must return accept dialog"
        );
        drop(state);
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .quests_for_character(char_id)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn q257_bonus_adena_scales_with_preset_and_quest_reward_rate() {
        let (_temp, runtime, conn_id, char_id, _) = setup_quest_runtime(6);
        // Q257 cashout with 10 Wolf Pelts: 10 * price 10 = 100 plus the
        // 10-item bonus 1000 = 1100 authored Adena.
        give_stackable_item(&runtime, char_id, 752, "Wolf Pelt", 10);
        let mut state = runtime.state.lock().unwrap();
        state
            .sessions
            .get_mut(&conn_id)
            .unwrap()
            .active_npc_talk
            .as_mut()
            .unwrap()
            .self_id = 7039;
        state.sim.config.general.progression_preset = "x10".to_string();
        state.sim.config.general.quest_reward_rate = 3.0;
        let mut start_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "quest 257 start", &mut start_out);
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .quests_for_character(char_id)
                .unwrap()
                .iter()
                .any(|row| row.quest_id == 257 && row.state == "started"),
            "Q257 must start through the real bypass handler"
        );
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "quest 257 show_quest", &mut out);
        drop(state);
        assert_eq!(
            adena_amount(&runtime, char_id),
            33_000,
            "Q257 1100 authored Adena (100 sale + 1000 bonus) * x10 * rate 3.0 = 33000"
        );
        let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert!(
            ch.items.iter().all(|item| item.self_id != 752),
            "Q257 turn-in consumes the 10 Wolf Pelts"
        );
    }

    #[test]
    fn quest_zero_rate_still_emits_95_and_user_info() {
        let (_temp, runtime, conn_id, char_id, _) = setup_quest_runtime(39);
        let (exp_before, sp_before) = {
            let db = runtime.store.lock().unwrap();
            let ch = db.character_by_id(char_id).unwrap();
            (ch.exp, ch.sp)
        };
        let mut state = runtime.state.lock().unwrap();
        state.sim.config.general.quest_reward_rate = 0.0;
        let step = QuestStepSpec {
            takes: Vec::new(),
            gives: Vec::new(),
            exp: 2_000,
            sp: 10,
            status: QuestStatus::Started,
            variables: std::collections::BTreeMap::new(),
            beginner_received: None,
        };
        let mut out = Vec::new();
        assert!(apply_step_and_notify(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            char_id,
            999,
            None,
            &step,
            None,
            &mut out,
        ));
        drop(state);
        let pkts = packets_from(&out);
        // JS QuestStep emits ConsoleText 95 and refreshes UserInfo whenever the raw
        // step requests EXP/SP, even when configured rates scale both to zero.
        assert_eq!(
            console_text_params(&pkts, 95),
            Some(vec![0, 0]),
            "zero-rate quest reward must still emit ConsoleText 95 [0, 0]"
        );
        assert!(pkts.iter().any(|p| p[0] == 0x04), "UserInfo refresh");
        assert!(
            !pkts.iter().any(|p| p[0] == 0x2d),
            "zero-rate reward must not emit a level-up SocialAction"
        );
        let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!((ch.exp, ch.sp), (exp_before, sp_before));
    }

    #[test]
    fn forest_watch_chain_registered_talk_event_kill_and_abort() {
        let reg = QuestRegistry::global();
        for id in 1002..=1006 {
            assert!(reg.get(id).is_some(), "Q{id} must be registered in QuestRegistry");
        }
        assert!(handles_npc(l2_quest_core::forest_watch::MATHIAS as u32));

        // Negative control: Lv64 cannot start Q1002.
        let (_t64, rt64, conn64, char64, obj64) = setup_quest_runtime(64);
        {
            let mut st = rt64.state.lock().unwrap();
            let mut out = Vec::new();
            assert!(!on_talk(
                &rt64.world_data,
                &rt64.store,
                &mut st,
                conn64,
                l2_quest_core::forest_watch::MATHIAS as u32,
                obj64,
                &mut out,
            ));
            let _ = char64;
        }

        // Positive flow: Lv65 talks Mathias (8340), starts Q1002, advances Ilyana -> Sirius to complete.
        let (_t65, rt65, conn65, char65, obj65) = setup_quest_runtime(65);
        let mut st = rt65.state.lock().unwrap();
        let mut out = Vec::new();
        assert!(on_talk(
            &rt65.world_data,
            &rt65.store,
            &mut st,
            conn65,
            l2_quest_core::forest_watch::MATHIAS as u32,
            obj65,
            &mut out,
        ));
        st.sessions.get_mut(&conn65).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            object_id: obj65,
            self_id: l2_quest_core::forest_watch::MATHIAS as u32,
            name: "Mathias".to_string(),
            title: String::new(),
        });
        out.clear();
        handle_bypass_quest(&rt65, &mut st, conn65, &["quest", "1002", "start"], &mut out);
        assert_eq!(
            quest_record(&st.sessions[&conn65].quest_states, 1002).unwrap().state,
            "started"
        );

        // Wrong NPC cannot advance stage 1 (requires Ilyana 8320).
        out.clear();
        handle_bypass_quest(&rt65, &mut st, conn65, &["quest", "1002", "advance"], &mut out);
        assert_eq!(
            quest_record(&st.sessions[&conn65].quest_states, 1002)
                .unwrap()
                .variables
                .get("cond")
                .map(String::as_str),
            Some("1")
        );

        // Ilyana advances cond 1 -> 2, Sirius completes Q1002.
        st.sessions.get_mut(&conn65).unwrap().active_npc_talk.as_mut().unwrap().self_id =
            l2_quest_core::forest_watch::ILYANA as u32;
        out.clear();
        handle_bypass_quest(&rt65, &mut st, conn65, &["quest", "1002", "advance"], &mut out);
        assert_eq!(
            quest_record(&st.sessions[&conn65].quest_states, 1002)
                .unwrap()
                .variables
                .get("cond")
                .map(String::as_str),
            Some("2")
        );
        st.sessions.get_mut(&conn65).unwrap().active_npc_talk.as_mut().unwrap().self_id =
            l2_quest_core::forest_watch::SIRIUS as u32;
        out.clear();
        handle_bypass_quest(&rt65, &mut st, conn65, &["quest", "1002", "advance"], &mut out);
        assert_eq!(
            quest_record(&st.sessions[&conn65].quest_states, 1002).unwrap().state,
            "completed"
        );

        // Q1003 now unlocked at Sirius: start, record kill 1551, then abort cleanly.
        out.clear();
        handle_bypass_quest(&rt65, &mut st, conn65, &["quest", "1003", "start"], &mut out);
        assert_eq!(
            quest_record(&st.sessions[&conn65].quest_states, 1003).unwrap().state,
            "started"
        );
        out.clear();
        on_npc_kill(&rt65.world_data, &rt65.store, &mut st, conn65, 1551, QuestHookTarget::none(), &mut out);
        let kills = l2_quest_core::forest_watch::decode_kills_var(
            quest_record(&st.sessions[&conn65].quest_states, 1003)
                .unwrap()
                .variables
                .get("kills_json")
                .map(String::as_str),
        );
        assert_eq!(kills, vec![1]);

        out.clear();
        handle_bypass_quest(&rt65, &mut st, conn65, &["quest", "1003", "abandon"], &mut out);
        let row_after = quest_record(&st.sessions[&conn65].quest_states, 1003).unwrap();
        assert_eq!(row_after.state, "created");
        assert!(!row_after.variables.contains_key("cond"));
        assert!(!row_after.variables.contains_key("kills_json"));
        assert!(
            row_after.variables.keys().all(|k| k == "revision"),
            "abort must clear quest variables except persistence revision, got {:?}",
            row_after.variables
        );
        let _ = char65;
    }

    #[test]
    fn clan_quests_q501_and_q503_enforce_clan_gates_and_award_scaled_sp_without_exp() {
        let (_dir, runtime, conn_id, char_id, _) = setup_quest_runtime(60);
        let mut st = runtime.state.lock().unwrap();
        st.sim.config.general.progression_preset = "x1".to_string();
        // Fractional rate verifies floor rounding (120_000 * 1.000012 = 120_001.44 -> 120_001).
        st.sim.config.general.quest_reward_rate = 1.000012;
        st.sim.config.general.quest_sp_rate = None;

        // Negative control: clanless character cannot accept Q501.
        st.sessions.get_mut(&conn_id).unwrap().active_npc_talk =
            Some(super::npc_dialog::ActiveNpcTalk {
                self_id: 7756,
                object_id: 5001,
                name: "Sir Kristof Rodemai".to_string(),
                title: String::new(),
            });
        let mut out = Vec::new();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "501", "accept"], &mut out);
        assert!(quest_record(&st.sessions[&conn_id].quest_states, 501).is_none());

        // Create clan at Lv2: still rejected for Q501 (needs Lv3+).
        let clan_id = {
            let mut store = runtime.store.lock().unwrap();
            let clan = store.create_clan("QuestClan", char_id).unwrap();
            store.set_clan_level(clan.id, 2).unwrap();
            clan.id
        };
        st.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_id = clan_id;
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "501", "accept"], &mut out);
        assert!(quest_record(&st.sessions[&conn_id].quest_states, 501).is_none());

        // Raise to Lv3 -> Q501 accepted, Voucher of Faith turned in -> Proof of Alliance + scaled SP (zero EXP).
        runtime.store.lock().unwrap().set_clan_level(clan_id, 3).unwrap();
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "501", "accept"], &mut out);
        assert_eq!(
            quest_record(&st.sessions[&conn_id].quest_states, 501).unwrap().state,
            "started"
        );
        let (exp_before, sp_before) = {
            let mut store = runtime.store.lock().unwrap();
            store
                .add_item(
                    char_id,
                    AddItemSpec {
                        self_id: 3873,
                        name: "Voucher of Faith".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            let ch = store.character_by_id(char_id).unwrap();
            (ch.exp, ch.sp)
        };
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "501", "complete"], &mut out);
        let expected_501 = evaluate_clan_sp_reward(501, 1.000012, sp_before).unwrap();
        assert_eq!(expected_501.reward, 120_001, "floor truncation must discard fractional SP");
        {
            let store = runtime.store.lock().unwrap();
            let ch = store.character_by_id(char_id).unwrap();
            assert_eq!(ch.exp, exp_before, "Q501 must award zero EXP");
            assert_eq!(ch.sp, expected_501.sp_after, "Q501 must award scaled SP via floor rounding");
            assert!(ch.items.iter().any(|i| i.self_id == 3874), "Proof of Alliance granted");
        }

        // Q503 negative control: Lv3 clan rejected.
        st.sessions.get_mut(&conn_id).unwrap().active_npc_talk =
            Some(super::npc_dialog::ActiveNpcTalk {
                self_id: 7760,
                object_id: 5003,
                name: "Sir Gustav Athebaldt".to_string(),
                title: String::new(),
            });
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "accept"], &mut out);
        assert!(quest_record(&st.sessions[&conn_id].quest_states, 503).is_none());

        // Q503 positive control: Lv4 clan completes and receives Seal of Aspiration + scaled SP.
        runtime.store.lock().unwrap().set_clan_level(clan_id, 4).unwrap();
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "accept"], &mut out);
        let (exp_before_503, sp_before_503) = {
            let mut store = runtime.store.lock().unwrap();
            store
                .add_item(
                    char_id,
                    AddItemSpec {
                        self_id: 3869,
                        name: "Scepter of Judgment".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            let ch = store.character_by_id(char_id).unwrap();
            (ch.exp, ch.sp)
        };
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "complete"], &mut out);
        let expected_503 = evaluate_clan_sp_reward(503, 1.000012, sp_before_503).unwrap();
        // IEEE 754: 250_000.0 * 1.000012 = 250_002.99999999997 -> floor = 250_002.
        assert_eq!(expected_503.reward, 250_002, "floor truncation must discard fractional SP");
        {
            let store = runtime.store.lock().unwrap();
            let ch = store.character_by_id(char_id).unwrap();
            assert_eq!(ch.exp, exp_before_503, "Q503 must award zero EXP");
            assert_eq!(ch.sp, expected_503.sp_after, "Q503 must award scaled SP via floor rounding");
            assert!(ch.items.iter().any(|i| i.self_id == 3870), "Seal of Aspiration granted");
        }
    }

    #[test]
    fn clan_quests_q501_and_q503_intermediate_drops_and_exchanges() {
        let (_dir, runtime, conn_id, char_id, _) = setup_quest_runtime(60);
        let mut st = runtime.state.lock().unwrap();
        let clan_id = {
            let mut store = runtime.store.lock().unwrap();
            let clan = store.create_clan("InterQuest", char_id).unwrap();
            store.set_clan_level(clan.id, 4).unwrap();
            clan.id
        };
        st.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_id = clan_id;

        let talk_as = |st: &mut WorldState, self_id: u32, name: &str| {
            st.sessions.get_mut(&conn_id).unwrap().active_npc_talk =
                Some(super::npc_dialog::ActiveNpcTalk {
                    self_id,
                    object_id: 6000 + self_id,
                    name: name.to_string(),
                    title: String::new(),
                });
        };
        let item_count = |store: &Arc<Mutex<WorldStore>>, item_id: u32| -> i64 {
            let s = store.lock().unwrap();
            s.character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == item_id)
                .map(|i| i.amount)
                .sum()
        };

        // Q501: accept -> pledge 3x 3837 at Statue (7757) -> exchange for 3872 at Kalis (7759)
        // -> kill 4 Athrea boxes (5173..=5176) -> receive 3835 from Athrea (7758)
        // -> grant 3 herbs (via kill handler) -> exchange for 3889 + 3873 at Kalis (7759).
        let mut out = Vec::new();
        talk_as(&mut st, 7756, "Sir Kristof Rodemai");
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "501", "accept"], &mut out);
        assert_eq!(quest_record(&st.sessions[&conn_id].quest_states, 501).unwrap().state, "started");

        talk_as(&mut st, 7757, "Statue Of Offering");
        for expected in 1..=4i64 {
            out.clear();
            handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "501", "pledge"], &mut out);
            assert_eq!(
                item_count(&runtime.store, 3837),
                expected.min(3),
                "Symbol of Loyalty (3837) must cap at 3"
            );
        }

        talk_as(&mut st, 7759, "Kalis");
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "501", "symbols"], &mut out);
        assert_eq!(item_count(&runtime.store, 3837), 0, "3x 3837 consumed by Kalis");
        assert_eq!(item_count(&runtime.store, 3872), 1, "Antidote Recipe (3872) granted");

        // Negative control: Athrea refuses Blood of Eva (3835) before 4 box kills.
        talk_as(&mut st, 7758, "Athrea");
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "501", "blood"], &mut out);
        assert_eq!(item_count(&runtime.store, 3835), 0);

        // Drive 4 real Box of Athrea kills (5173..=5176) through runtime `on_npc_kill`.
        for (idx, chest_npc) in [5173u32, 5174, 5175, 5176].into_iter().enumerate() {
            out.clear();
            on_npc_kill(
                &runtime.world_data,
                &runtime.store,
                &mut st,
                conn_id,
                chest_npc,
                QuestHookTarget::none(),
                &mut out,
            );
            let want = (idx + 1).to_string();
            assert_eq!(
                quest_record(&st.sessions[&conn_id].quest_states, 501)
                    .unwrap()
                    .variables
                    .get("athrea_hits")
                    .map(String::as_str),
                Some(want.as_str()),
                "chest {chest_npc} must increment athrea_hits to {want}"
            );
        }
        // Boundary control: 5th chest kill must not increment past 4.
        out.clear();
        on_npc_kill(
            &runtime.world_data,
            &runtime.store,
            &mut st,
            conn_id,
            5177,
            QuestHookTarget::none(),
            &mut out,
        );
        assert_eq!(
            quest_record(&st.sessions[&conn_id].quest_states, 501)
                .unwrap()
                .variables
                .get("athrea_hits")
                .map(String::as_str),
            Some("4"),
            "athrea_hits must cap at 4"
        );
        // Unit-level negative controls: chest on_kill returns None at athrea_hits == 4 or 3835 >= 1.
        let q501 = ClanQuestHandler {
            quest_id: ClanQuestHandler::Q501_ID,
        };
        let mut always_zero = || 0.0_f64;
        let mut ctx501 = ActorContext {
            level: 60,
            class_id: 0,
            race: 0,
            status: QuestStatus::Started,
            variables: BTreeMap::from([
                ("cond".to_string(), "1".to_string()),
                ("athrea_hits".to_string(), "4".to_string()),
            ]),
            item_counts: std::collections::HashMap::new(),
            unequipped_item_counts: std::collections::HashMap::new(),
            newbie_flag: 0,
            newbie_shots_received: 0,
            newbie_policy: NewbiePolicy::Strict,
            quest_adena_rate: 1.0,
        };
        assert!(matches!(q501.on_kill(&ctx501, 5173, &mut always_zero), QuestOutcome::None));
        ctx501.variables.insert("athrea_hits".to_string(), "1".to_string());
        ctx501.item_counts.insert(3835, 1);
        assert!(matches!(q501.on_kill(&ctx501, 5173, &mut always_zero), QuestOutcome::None));

        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "501", "blood"], &mut out);
        assert_eq!(item_count(&runtime.store, 3835), 1, "Blood of Eva (3835) granted by Athrea");
        for &(id, name) in &[
            (3832u32, "Herb of Harit"),
            (3833, "Herb of Vanor"),
            (3834, "Herb of Oel Mahum"),
        ] {
            runtime
                .store
                .lock()
                .unwrap()
                .add_item(
                    char_id,
                    AddItemSpec {
                        self_id: id,
                        name: name.to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
        }
        talk_as(&mut st, 7759, "Kalis");
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "501", "exchange"], &mut out);
        assert_eq!(item_count(&runtime.store, 3835), 0, "Blood of Eva consumed");
        assert_eq!(item_count(&runtime.store, 3872), 0, "Antidote Recipe consumed");
        assert_eq!(item_count(&runtime.store, 3889), 1, "Potion of Recovery (3889) granted");
        assert_eq!(item_count(&runtime.store, 3873), 1, "Voucher of Faith (3873) granted");

        // Q503: accept -> corpses Fritz (7761), Lutz (7762), Kurtz (7763) yield 3839, 3840, 3843
        // -> Kusto (7512) trades 3843 -> 3871 -> Balthazar (7764) trades 3871 -> 3838 (recipe)
        // -> mob drops cover 282 (3842), 285 (3839), 5178 (3840), 654 (3846/3844), 5179 (3847)
        // -> Coffer (7765) trades 6x 3847 -> 3869.
        talk_as(&mut st, 7760, "Sir Gustav Athebaldt");
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "accept"], &mut out);
        assert_eq!(quest_record(&st.sessions[&conn_id].quest_states, 503).unwrap().state, "started");

        // Negative control: wrong-NPC bypass ("fritz" while talking to Lutz 7762) must be ignored.
        talk_as(&mut st, 7762, "Corpse Of Lutz");
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "fritz"], &mut out);
        assert_eq!(item_count(&runtime.store, 3840), 0, "wrong-NPC corpse bypass must fail");

        for (npc_id, name, ev) in [
            (7761u32, "Corpse Of Fritz", "fritz"),
            (7762, "Corpse Of Lutz", "lutz"),
            (7763, "Corpse Of Kurtz", "kurtz"),
        ] {
            talk_as(&mut st, npc_id, name);
            out.clear();
            handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", ev], &mut out);
        }
        assert_eq!(item_count(&runtime.store, 3840), 6, "Blitz Wyrm Eggs from Fritz+Lutz");
        assert_eq!(item_count(&runtime.store, 3839), 10, "Mist Drake Eggs from Lutz+Kurtz");
        assert_eq!(item_count(&runtime.store, 3843), 1, "Brooch of the Magpie from Kurtz");

        // Negative control: re-searching Fritz corpse must not duplicate eggs.
        talk_as(&mut st, 7761, "Corpse Of Fritz");
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "fritz"], &mut out);
        assert_eq!(item_count(&runtime.store, 3840), 6, "corpse loot is one-time");

        talk_as(&mut st, 7512, "Kusto");
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "coin"], &mut out);
        assert_eq!(item_count(&runtime.store, 3843), 0, "Brooch consumed by Kusto");
        assert_eq!(item_count(&runtime.store, 3871), 1, "Black Anvil Coin granted by Kusto");

        talk_as(&mut st, 7764, "Balthazar");
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "recipe"], &mut out);
        assert_eq!(item_count(&runtime.store, 3871), 0, "Black Anvil Coin consumed by Balthazar");
        assert_eq!(item_count(&runtime.store, 3838), 1, "Recipe: Titan's Powerstone (3838) granted");

        // Negative control: "recipe" while already holding 3838 must not consume another 3871.
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 3871,
                    name: "Black Anvil Coin".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "recipe"], &mut out);
        assert_eq!(item_count(&runtime.store, 3871), 1, "coin must not be consumed when holding 3838");
        assert_eq!(item_count(&runtime.store, 3838), 1, "must not duplicate recipe 3838");

        // Verify Q503 mob drop table for 282, 285, 5178, 654 (fallback to 3844), and 5179.
        let q503 = ClanQuestHandler {
            quest_id: ClanQuestHandler::Q503_ID,
        };
        let base_ctx = ActorContext {
            level: 60,
            class_id: 0,
            race: 0,
            status: QuestStatus::Started,
            variables: BTreeMap::from([("cond".to_string(), "1".to_string())]),
            item_counts: std::collections::HashMap::new(),
            unequipped_item_counts: std::collections::HashMap::new(),
            newbie_flag: 0,
            newbie_shots_received: 0,
            newbie_policy: NewbiePolicy::Strict,
            quest_adena_rate: 1.0,
        };
        for (mob, want_item) in [(282, 3842), (285, 3839), (5178, 3840), (654, 3846), (5179, 3847)] {
            let QuestOutcome::ApplyStep { step, .. } = q503.on_kill(&base_ctx, mob, &mut always_zero) else {
                panic!("expected drop from mob {mob}");
            };
            assert_eq!(step.gives, vec![(want_item, 1)], "mob {mob} must drop {want_item}");
        }
        let mut ctx_neb = base_ctx.clone();
        ctx_neb.item_counts.insert(3846, 10);
        let QuestOutcome::ApplyStep { step: neb_step, .. } = q503.on_kill(&ctx_neb, 654, &mut always_zero) else {
            panic!("expected Nebulite Crystal (3844) once 3846 is capped");
        };
        assert_eq!(neb_step.gives, vec![(3844, 1)]);
        // Boundary control: Drake (285) falls back to 3841 once 3839 is capped at 10.
        let mut ctx_drake = base_ctx.clone();
        ctx_drake.item_counts.insert(3839, 10);
        let QuestOutcome::ApplyStep { step: drake_step, .. } = q503.on_kill(&ctx_drake, 285, &mut always_zero) else {
            panic!("expected Drake Egg (3841) once 3839 is capped");
        };
        assert_eq!(drake_step.gives, vec![(3841, 1)]);

        // Imperial Coffer (7765): negative control with 5 keys (< 6), then positive with 6 keys -> 3869.
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 3847,
                    name: "Imperial Key".to_string(),
                    amount: 5,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        talk_as(&mut st, 7765, "Imperial Coffer");
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "coffer"], &mut out);
        assert_eq!(item_count(&runtime.store, 3847), 5, "5 keys must not be consumed");
        assert_eq!(item_count(&runtime.store, 3869), 0, "5 keys must not open coffer");
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 3847,
                    name: "Imperial Key".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "coffer"], &mut out);
        assert_eq!(item_count(&runtime.store, 3847), 0, "6x Imperial Key consumed");
        assert_eq!(item_count(&runtime.store, 3869), 1, "Scepter of Judgment granted by Coffer");

        // Negative control: "rodemai" while already holding 3869 must not consume 3868 or duplicate 3869.
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 3868,
                    name: "Gustav's 3rd Letter".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        talk_as(&mut st, 7868, "Sir Eric Rodemai");
        out.clear();
        handle_bypass_quest(&runtime, &mut st, conn_id, &["quest", "503", "rodemai"], &mut out);
        assert_eq!(item_count(&runtime.store, 3868), 1, "letter 3868 must not be consumed when holding 3869");
        assert_eq!(item_count(&runtime.store, 3869), 1, "must not duplicate scepter 3869");
        assert!(
            l2_clan_core::clan_rules_ext::Q503_REWARD_ITEMS.contains(&3838),
            "non-consumed recipe 3838 must be exported in Q503_REWARD_ITEMS"
        );
    }

    #[test]
    fn journal_entries_and_abort_gate_positive_and_negative_controls() {
        // Positive control: started registered quest with client_journal=true appears with cond.
        let mut vars_2 = std::collections::BTreeMap::new();
        vars_2.insert("cond".to_string(), "2".to_string());
        let mut vars_1 = std::collections::BTreeMap::new();
        vars_1.insert("cond".to_string(), "1".to_string());
        let started = CharacterQuestRecord {
            quest_id: 258,
            state: "started".to_string(),
            variables: vars_2.clone(),
        };
        let completed = CharacterQuestRecord {
            quest_id: 258,
            state: "completed".to_string(),
            variables: vars_2,
        };
        let unregistered = CharacterQuestRecord {
            quest_id: 999999,
            state: "started".to_string(),
            variables: vars_1,
        };
        let entries = active_quest_entries(&[started, completed, unregistered]);
        assert_eq!(entries, vec![258, 2]);

        // Override condition takes precedence in evaluate_journal_entry.
        let overridden = l2_quest_core::runtime_rules::evaluate_journal_entry(
            true,
            true,
            true,
            2,
            Some(99),
        );
        assert!(overridden.visible);
        assert_eq!(overridden.condition, 99);

        // Negative control: hidden journal flag suppresses visibility.
        let hidden = l2_quest_core::runtime_rules::evaluate_journal_entry(
            true,
            true,
            false,
            2,
            None,
        );
        assert!(!hidden.visible);

        // Tutorial quests (201..=208, 255) and internal Seven Signs oracle-return tracker (507)
        // are absent from NA/EN C4 656 questname-e.dat: keep in runtime/DB, hide from QuestList (0x80).
        // Normal NA/EN C4 quests (e.g. Q258) remain visible.
        let reg = QuestRegistry::global();
        let mut hidden_records = Vec::new();
        for qid in [201, 202, 203, 204, 205, 206, 207, 208, 255, 507] {
            let h = reg.get(qid).unwrap_or_else(|| panic!("internal quest {qid} registered"));
            assert!(!h.client_journal(), "internal quest {qid} must be hidden from QuestList (0x80)");
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "1".to_string());
            hidden_records.push(CharacterQuestRecord {
                quest_id: qid,
                state: "started".to_string(),
                variables: vars,
            });
        }
        assert!(active_quest_entries(&hidden_records).is_empty());
        assert_eq!(hidden_records.len(), 10);
        assert!(reg.get(258).expect("Q258 registered").client_journal());
        let mut q258_vars = BTreeMap::new();
        q258_vars.insert("cond".to_string(), "1".to_string());
        hidden_records.push(CharacterQuestRecord {
            quest_id: 258,
            state: "started".to_string(),
            variables: q258_vars,
        });
        assert_eq!(active_quest_entries(&hidden_records), vec![258, 1]);

        // Abort gate handler contract: missing / non-started / CAS fail / custom / fallback.
        let empty = std::collections::BTreeMap::new();
        let empty_vars = std::collections::BTreeMap::new();
        let mut receipts = std::collections::BTreeMap::new();
        receipts.insert("reward:a".to_string(), "1".to_string());
        let counter_keys = vec!["completions".to_string(), "cashouts".to_string()];

        let missing = l2_quest_core::runtime_rules::evaluate_quest_abort_gate(
            true, false, true, false, &empty, &empty, &receipts, &empty_vars, 3, 2, &counter_keys,
        );
        assert!(!missing.ok && missing.missing_quest && missing.state_unchanged && missing.quest_list_sent);
        assert_eq!(missing.kept_receipt_vars, receipts);
        assert_eq!((missing.kept_completions, missing.kept_cashouts), (3, 2));

        let nonstarted = l2_quest_core::runtime_rules::evaluate_quest_abort_gate(
            false, false, true, true, &empty, &empty, &receipts, &empty_vars, 3, 2, &counter_keys,
        );
        assert!(!nonstarted.ok && !nonstarted.missing_quest && nonstarted.state_unchanged && nonstarted.quest_list_sent);
        assert_eq!(nonstarted.kept_receipt_vars, receipts);
        assert_eq!((nonstarted.kept_completions, nonstarted.kept_cashouts), (3, 2));

        let cas_fail = l2_quest_core::runtime_rules::evaluate_quest_abort_gate(
            false, true, false, true, &empty, &empty, &receipts, &empty_vars, 3, 2, &counter_keys,
        );
        assert!(!cas_fail.ok && cas_fail.action_failed && !cas_fail.quest_list_sent);
        assert_eq!(cas_fail.kept_receipt_vars, receipts);
        assert_eq!((cas_fail.kept_completions, cas_fail.kept_cashouts), (3, 2));

        let mut held = std::collections::BTreeMap::new();
        held.insert(123, 2);
        let mut equipped = std::collections::BTreeMap::new();
        equipped.insert(789, 1);
        let mut state_vars = std::collections::BTreeMap::new();
        state_vars.insert("cond".to_string(), "2".to_string());

        let custom = l2_quest_core::runtime_rules::evaluate_quest_abort_gate(
            false, true, true, true, &held, &equipped, &receipts, &state_vars, 3, 2, &counter_keys,
        );
        assert!(custom.ok && custom.handler == "custom");
        assert_eq!(custom.kept_receipt_vars, receipts);
        assert_eq!((custom.kept_completions, custom.kept_cashouts), (3, 2));
        assert_eq!(custom.dropped_vars, vec!["cond"]);

        let fallback = l2_quest_core::runtime_rules::evaluate_quest_abort_gate(
            false, true, true, false, &held, &equipped, &receipts, &empty_vars, 3, 2, &counter_keys,
        );
        assert!(fallback.ok && fallback.handler == "fallback");
        assert_eq!(fallback.status, Some(QuestStatus::Created));
        assert_eq!(fallback.taken.get(&123), Some(&2));
        assert_eq!(fallback.equipped_retained.get(&789), Some(&1));
        assert!(fallback.kept_receipt_vars.is_empty());
        assert_eq!((fallback.kept_completions, fallback.kept_cashouts), (0, 0));
        assert_eq!(fallback.dropped_vars, vec!["cashouts", "completions", "reward:a"]);
    }

    #[test]
    fn registry_activates_all_c4_quests_with_zero_disabled() {
        let reg = QuestRegistry::global();
        let active_ids: std::collections::BTreeSet<i32> = reg
            .by_id
            .keys()
            .copied()
            .filter(|&id| id != test_hooks::TEST_QUEST_ID)
            .collect();
        assert!(
            l2_quest_core::registry::DISABLED_QUEST_REASONS.is_empty(),
            "expected zero disabled C4 quests, got {:?}",
            l2_quest_core::registry::DISABLED_QUEST_REASONS
        );
        assert_eq!(
            active_ids.len(),
            317,
            "expected all 317 active quests registered in QuestRegistry, got {}",
            active_ids.len()
        );

        // Zero disabled quests registered.
        for &(disabled_id, _) in l2_quest_core::registry::DISABLED_QUEST_REASONS {
            assert!(
                !active_ids.contains(&disabled_id),
                "disabled quest Q{disabled_id} must not be registered"
            );
        }

        // Exact per-family reachability counts:
        // 5 beginner + 36 low-level + 82 scripted + 145 mid + 25 second-prof + 5 forest + 7 recipe + 5 recipe_a + 4 recipe_s + 1 third-prof + 2 clan = 317
        let beginner: usize = l2_quest_core::beginner_defs::definitions()
            .iter()
            .filter(|d| active_ids.contains(&d.id))
            .count();
        let low_level: usize = l2_quest_core::low_level_defs::definitions()
            .iter()
            .filter(|d| active_ids.contains(&d.id))
            .count();
        let scripted: usize = l2_quest_core::scripted::all_ids()
            .into_iter()
            .filter(|id| active_ids.contains(id))
            .count();
        let mid: usize = l2_quest_core::mid_quest::all_ids()
            .into_iter()
            .filter(|id| active_ids.contains(id))
            .count();
        let second_prof: usize = l2_quest_core::second_prof::all_ids()
            .into_iter()
            .filter(|id| active_ids.contains(id))
            .count();
        let forest: usize = l2_quest_core::forest_watch::CHAPTERS
            .iter()
            .filter(|c| active_ids.contains(&c.id))
            .count();
        let recipe: usize = (1007..=1013).filter(|id| active_ids.contains(id)).count();
        let recipe_a: usize = l2_quest_core::recipe_quests_a::IDS
            .iter()
            .filter(|id| active_ids.contains(id))
            .count();
        let recipe_s: usize = l2_quest_core::recipe_quests_s::all_ids()
            .iter()
            .filter(|id| active_ids.contains(id))
            .count();
        let third_prof = usize::from(active_ids.contains(&1001));
        let clan = usize::from(active_ids.contains(&501)) + usize::from(active_ids.contains(&503));
        assert_eq!(
            (beginner, low_level, scripted, mid, second_prof, forest, recipe, recipe_a, recipe_s, third_prof, clan),
            (5, 36, 82, 145, 25, 5, 7, 5, 4, 1, 2),
            "per-family active quest counts mismatch"
        );

        // Representative NPCs across every family must be exposed by handles_npc.
        for npc_id in [
            7029u32, 7141, 7010, 7417, 7115, 7731, 7648, 7103, 8340, 7862, 7844, 7515, 8147, 90002,
            7070, 7756,
            7753, 7864, 8522, 8570, 8434, 8442, 7909, 7629, 7009, 7008, 7598,
            7381, 7620, 8521, 8537, 8554, 8683, 12561,
            8538, 8453, 8454, 8543, 8544, 8545, 8546, 8547, 8584, 8267,
        ] {
            assert!(handles_npc(npc_id), "handles_npc({npc_id}) must be true");
        }
    }

    #[test]
    fn scripted_quests_q003_q401_and_q402_execute_live_runtime_transitions() {
        // 1. Q003 (Dark Elf, Lv16) accepts -> completes -> receives Scroll: Enchant Armor D (956).
        let (_d0, rt0, conn0, char0, obj0) = setup_quest_runtime(16);
        {
            let mut st_db = rt0.store.lock().unwrap();
            let _ = st_db.update_class_and_vitals(char0, 31, 200.0, 200.0, 100.0, 100.0);
            st_db.conn_execute_for_test(&format!("UPDATE characters SET race = 2 WHERE id = {char0}"));
        }
        {
            let mut st = rt0.state.lock().unwrap();
            st.sessions.get_mut(&conn0).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj0,
                self_id: 7141,
                name: "Talloth".to_string(),
                title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rt0, &mut st, conn0, &["quest", "3", "start"], &mut out);
            assert_eq!(quest_record(&st.sessions[&conn0].quest_states, 3).unwrap().state, "started");
            // Give the 3 ritual ingredients and advance to cond 2 (normally set when all 3 drop).
            {
                let mut db = rt0.store.lock().unwrap();
                for iid in [1081u32, 1082, 1083] {
                    let wire = rt0.world_data.item_wire.get(&iid).unwrap().clone();
                    db.add_item(char0, AddItemSpec {
                        self_id: iid, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: wire.stackable,
                    }).unwrap();
                }
                let prev_row = quest_record(&st.sessions[&conn0].quest_states, 3).unwrap().clone();
                let mut next_vars = prev_row.variables.clone();
                next_vars.insert("cond".to_string(), "2".to_string());
                let res = db.apply_quest_step(char0, 3, &prev_row.state, &prev_row.variables, "started", &next_vars, &[], &[], 0, 0, None, 78).unwrap();
                upsert_session_quest(&mut st.sessions.get_mut(&conn0).unwrap().quest_states, 3, res.state, res.variables);
            }
            out.clear();
            assert!(on_talk(&rt0.world_data, &rt0.store, &mut st, conn0, 7141, obj0, &mut out));
            let row = quest_record(&st.sessions[&conn0].quest_states, 3).unwrap();
            assert_eq!(row.state, "completed");
            let scroll_count: i64 = rt0.store.lock().unwrap().character_by_id(char0).unwrap()
                .items.iter().filter(|it| it.self_id == 956).map(|it| it.amount).sum();
            assert_eq!(scroll_count, 1, "Q003 must grant item 956");
        }

        // 2. Q401 (Path to Warrior): under-level negative control vs Lv20 on_talk promotion + 3200 EXP / 1500 SP.
        let (_d1, rt1, conn1, char1, obj1) = setup_quest_runtime(19);
        {
            let mut db = rt1.store.lock().unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "5".to_string());
            db.apply_quest_step(char1, 401, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
            for (iid, amt) in [(1142u32, 1i64), (1144u32, 20i64)] {
                let wire = rt1.world_data.item_wire.get(&iid).unwrap().clone();
                db.add_item(char1, AddItemSpec {
                    self_id: iid, name: wire.name, amount: amt, enchant: 0, slot: wire.slot as i32, stackable: wire.stackable,
                }).unwrap();
            }
        }
        {
            let mut st = rt1.state.lock().unwrap();
            st.sim.config.general.progression_preset = "x1".to_string();
            st.sim.config.general.quest_reward_rate = 1.0;
            st.sim.config.general.quest_exp_rate = None;
            st.sim.config.general.quest_sp_rate = None;
            let mut out = Vec::new();
            // C4: Q401 awards Medallion of Warrior (1145) + 3200 EXP / 1500 SP at Lv19 without auto-promoting.
            let ch_before = rt1.store.lock().unwrap().character_by_id(char1).unwrap();
            let exp_before = ch_before.exp;
            let sp_before = ch_before.sp;
            assert!(on_talk(&rt1.world_data, &rt1.store, &mut st, conn1, 7010, obj1, &mut out));
            let ch_after = rt1.store.lock().unwrap().character_by_id(char1).unwrap();
            assert_eq!(ch_after.class_id, 0, "Q401 turn-in must leave class promotion to a Grand Master");
            assert!(ch_after.items.iter().any(|it| it.self_id == 1145 && it.amount == 1));
            assert!(!ch_after.items.iter().any(|it| it.self_id == 1144));
            assert_eq!(ch_after.exp - exp_before, 3200);
            assert_eq!(ch_after.sp - sp_before, 1500);
        }

        // 3. Q402 (Path to Knight): 3 coins finish event -> 3200 EXP / 1500 SP + Sword of Ritual (1161) + Knight (4).
        let (_d2, rt2, conn2, char2, obj2) = setup_quest_runtime(20);
        {
            let mut db = rt2.store.lock().unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "1".to_string());
            db.apply_quest_step(char2, 402, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
            for iid in [1271u32, 1162, 1163, 1164] {
                let wire = rt2.world_data.item_wire.get(&iid).unwrap().clone();
                db.add_item(char2, AddItemSpec {
                    self_id: iid, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: wire.stackable,
                }).unwrap();
            }
        }
        {
            let mut st = rt2.state.lock().unwrap();
            st.sim.config.general.progression_preset = "x1".to_string();
            st.sim.config.general.quest_reward_rate = 1.0;
            st.sim.config.general.quest_exp_rate = None;
            st.sim.config.general.quest_sp_rate = None;
            let (exp0, sp0) = {
                let db = rt2.store.lock().unwrap();
                let ch = db.character_by_id(char2).unwrap();
                (ch.exp, ch.sp)
            };
            st.sessions.get_mut(&conn2).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj2,
                self_id: 7417,
                name: "Sir Klaus Vasper".to_string(),
                title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rt2, &mut st, conn2, &["quest", "402", "finish"], &mut out);
            let db = rt2.store.lock().unwrap();
            let ch = db.character_by_id(char2).unwrap();
            assert_eq!(ch.class_id, 0, "Q402 finish must leave class promotion to a Grand Master");
            assert_eq!(ch.exp - exp0, 3200);
            assert_eq!(ch.sp - sp0, 1500);
            assert!(ch.items.iter().any(|it| it.self_id == 1161));
        }

        // Negative control: Q402 with fewer than 3 distinct coins must not promote or complete.
        let (_d3, rt3, conn3, char3, obj3) = setup_quest_runtime(20);
        {
            let mut db = rt3.store.lock().unwrap();
            db.update_class_and_vitals(char3, 0, 500.0, 500.0, 200.0, 200.0).unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "1".to_string());
            db.apply_quest_step(char3, 402, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
            for iid in [1271u32, 1162, 1163] {
                let wire = rt3.world_data.item_wire.get(&iid).unwrap().clone();
                db.add_item(char3, AddItemSpec {
                    self_id: iid, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: wire.stackable,
                }).unwrap();
            }
        }
        {
            let mut st = rt3.state.lock().unwrap();
            st.sessions.get_mut(&conn3).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj3, self_id: 7417, name: "Sir Klaus Vasper".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rt3, &mut st, conn3, &["quest", "402", "finish"], &mut out);
            let ch = rt3.store.lock().unwrap().character_by_id(char3).unwrap();
            assert_eq!(ch.class_id, 0, "Q402 with only 2 coins must not promote");
            assert_eq!(quest_record(&st.sessions[&conn3].quest_states, 402).unwrap().state, "started");
        }
    }

    #[test]
    fn mid_second_prof_recipe_and_third_prof_adapters_enforce_contracts() {
        // 1. Mid Q422 atomic PK decrement + mismatched PK negative control.
        let (_dm, rtm, connm, charm, objm) = setup_quest_runtime(40);
        {
            let mut db = rtm.store.lock().unwrap();
            db.update_character_pvp_pk_karma(charm, 0, 10, 0).unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "16".to_string());
            vars.insert("level".to_string(), "40".to_string());
            db.apply_quest_step(charm, 422, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
            let wire = rtm.world_data.item_wire.get(&4425).unwrap().clone();
            db.add_item(charm, AddItemSpec {
                self_id: 4425, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: false,
            }).unwrap();
            let manacles_id = db.character_by_id(charm).unwrap().items.iter().find(|it| it.self_id == 4425).unwrap().id;
            db.save_pet_data(&crate::persistence::PetDataRecord {
                object_id: manacles_id,
                npc_id: 12564, level: 42, exp: 0, sp: 0, hp: 500.0, mp: 100.0, fed: 100, dead: false, lost_exp: 0, name: "Sin Eater".to_string(), inventory: Vec::new(),
            }).unwrap();
        }
        {
            let mut st = rtm.state.lock().unwrap();
            st.sessions.get_mut(&connm).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: objm, self_id: 7981, name: "Black Judge".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rtm, &mut st, connm, &["quest", "422", "repent"], &mut out);
            let pk_after = rtm.store.lock().unwrap().character_by_id(charm).unwrap().pk;
            assert!(pk_after < 10, "Q422 repent must atomically reduce PK count, got {pk_after}");
        }
        // Negative control: mismatched DB PK count must fail CAS without completing or changing PK.
        let (_dm2, rtm2, connm2, charm2, objm2) = setup_quest_runtime(40);
        {
            let mut db = rtm2.store.lock().unwrap();
            db.update_character_pvp_pk_karma(charm2, 0, 10, 0).unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "16".to_string());
            vars.insert("level".to_string(), "40".to_string());
            db.apply_quest_step(charm2, 422, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
            let wire = rtm2.world_data.item_wire.get(&4425).unwrap().clone();
            db.add_item(charm2, AddItemSpec {
                self_id: 4425, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: false,
            }).unwrap();
            let manacles_id = db.character_by_id(charm2).unwrap().items.iter().find(|it| it.self_id == 4425).unwrap().id;
            db.save_pet_data(&crate::persistence::PetDataRecord {
                object_id: manacles_id, npc_id: 12564, level: 42, exp: 0, sp: 0, hp: 500.0, mp: 100.0, fed: 100, dead: false, lost_exp: 0, name: "Sin Eater".to_string(), inventory: Vec::new(),
            }).unwrap();
        }
        {
            let mut st = rtm2.state.lock().unwrap();
            let _ = ensure_quests_loaded(&rtm2.store, st.sessions.get_mut(&connm2).unwrap());
            let row = st.sessions[&connm2].quest_states.iter().find(|r| r.quest_id == 422).cloned().expect("Q422 row must be loaded");
            let mut next_vars = row.variables.clone();
            next_vars.insert("cond".to_string(), "17".to_string());
            let step = QuestStepSpec {
                status: QuestStatus::Completed,
                variables: next_vars,
                takes: vec![],
                gives: vec![],
                exp: 0,
                sp: 0,
                beginner_received: None,
            };
            let extras = QuestStepExtras {
                pk_cas: Some((99, 98)),
                ..Default::default()
            };
            let mut out = Vec::new();
            let err = apply_step_with_extras_and_notify(
                &rtm2.world_data, &rtm2.store, &mut st, connm2, charm2, 422, Some(&row), &step, &extras, None, &mut out,
            )
            .expect_err("Q422 PK CAS mismatch must fail");
            assert!(
                err.contains("character pk count changed concurrently"),
                "expected PK CAS error, got: {err}"
            );
            let db = rtm2.store.lock().unwrap();
            assert_eq!(db.character_by_id(charm2).unwrap().pk, 10);
            assert_eq!(
                db.quests_for_character(charm2).unwrap().iter().find(|r| r.quest_id == 422).unwrap().state,
                "started"
            );
            let _ = objm2;
        }

        // 2. SecondProf Q420 client_condition override (cond 3 -> journal condition 2; cond 2 unchanged)
        //    and Q228 item-dependent client_condition override via active_quest_entries_with_items.
        let row420 = CharacterQuestRecord {
            quest_id: 420,
            state: "started".to_string(),
            variables: [("cond".to_string(), "3".to_string())].into_iter().collect(),
        };
        assert_eq!(active_quest_entries(&[row420]), vec![420, 2]);
        let row420_c2 = CharacterQuestRecord {
            quest_id: 420,
            state: "started".to_string(),
            variables: [("cond".to_string(), "2".to_string())].into_iter().collect(),
        };
        assert_eq!(active_quest_entries(&[row420_c2]), vec![420, 2]);
        let row228 = CharacterQuestRecord {
            quest_id: 228,
            state: "started".to_string(),
            variables: [("cond".to_string(), "3".to_string())].into_iter().collect(),
        };
        assert_eq!(active_quest_entries_with_items(&[row228.clone()], &HashMap::new()), vec![228, 3]);
        let q228_items: HashMap<i32, i64> = [(2844, 1), (2845, 1), (2846, 1)].into_iter().collect();
        assert_eq!(active_quest_entries_with_items(&[row228], &q228_items), vec![228, 4]);
        let row228_c4 = CharacterQuestRecord {
            quest_id: 228,
            state: "started".to_string(),
            variables: [
                ("cond".to_string(), "4".to_string()),
                ("elements".to_string(), "1".to_string()),
            ]
            .into_iter()
            .collect(),
        };
        assert_eq!(active_quest_entries_with_items(&[row228_c4.clone()], &HashMap::new()), vec![228, 5]);
        let q228_tones: HashMap<i32, i64> = [(2856, 1), (2857, 1), (2858, 1), (2859, 1)].into_iter().collect();
        assert_eq!(active_quest_entries_with_items(&[row228_c4], &q228_tones), vec![228, 6]);

        // 3. SecondProf Q216 on_skill_see grants Spoil beads once per mob instance.
        let (_ds, rts, conns, chars, _objs) = setup_quest_runtime(40);
        {
            let mut db = rts.store.lock().unwrap();
            db.update_class_and_vitals(chars, 54, 1000.0, 1000.0, 400.0, 400.0).unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "5".to_string());
            vars.insert("pinter".to_string(), "1".to_string());
            db.apply_quest_step(chars, 216, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
            for iid in [3122u32, 3135] {
                let wire = rts.world_data.item_wire.get(&iid).unwrap().clone();
                db.add_item(chars, AddItemSpec {
                    self_id: iid, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: wire.stackable,
                }).unwrap();
            }
        }
        {
            let mut st = rts.state.lock().unwrap();
            let ant_oid = 991_001u32;
            let tmpl = rts.world_data.npc_templates.get(&79).unwrap().clone();
            st.npc_world.npcs.insert(ant_oid, NpcInstance {
                id: ant_oid, template: tmpl, blueprint: None, head: 0, dead: false,
                state_run: false, state_attack: false, show_summon_animation: false, combat: None,
                spoil: Some(NpcSpoilState { spoiled: true, swept: false, spoiler_id: chars, spoiled_at_ms: 1 }),
                sown: None, home_x: 0, home_y: 0, home_z: 0,
            });
            let hook = QuestHookTarget { npc_object_id: Some(ant_oid), source_id: None, damage: 0, skill_id: 254, is_party_credit: false };
            let mut out = Vec::new();
            on_skill_see(&rts.world_data, &rts.store, &mut st, conns, 79, hook, &mut out);
            let beads_1: i64 = rts.store.lock().unwrap().character_by_id(chars).unwrap()
                .items.iter().filter(|it| it.self_id == 3136).map(|it| it.amount).sum();
            assert_eq!(beads_1, 5, "Q216 first Spoil on ant must grant 5 beads");
            // Second Spoil on the SAME mob instance must NOT grant extra beads.
            on_skill_see(&rts.world_data, &rts.store, &mut st, conns, 79, hook, &mut out);
            let beads_2: i64 = rts.store.lock().unwrap().character_by_id(chars).unwrap()
                .items.iter().filter(|it| it.self_id == 3136).map(|it| it.amount).sum();
            assert_eq!(beads_2, 5, "Q216 second Spoil on same mob must not double-grant beads");
        }

        // 4. RecipeContract Q1007 rejects party kill credit; Q1012 accepts party kill credit.
        let (_dr, rtr, connr, _charr, objr) = setup_quest_runtime(65);
        {
            let mut st = rtr.state.lock().unwrap();
            st.sessions.get_mut(&connr).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: objr, self_id: 7862, name: "Oltlin".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rtr, &mut st, connr, &["quest", "1007", "start"], &mut out);
            assert_eq!(quest_record(&st.sessions[&connr].quest_states, 1007).unwrap().state, "started");
            // Party kill must NOT advance Q1007.
            let party_hook = QuestHookTarget { npc_object_id: None, source_id: None, damage: 0, skill_id: 0, is_party_credit: true };
            on_npc_kill(&rtr.world_data, &rtr.store, &mut st, connr, 672, party_hook, &mut out);
            assert!(quest_record(&st.sessions[&connr].quest_states, 1007).unwrap().variables.get("kills_json").is_none());
            // Direct kill MUST advance Q1007.
            let direct_hook = QuestHookTarget { is_party_credit: false, ..party_hook };
            on_npc_kill(&rtr.world_data, &rtr.store, &mut st, connr, 672, direct_hook, &mut out);
            assert_eq!(
                quest_record(&st.sessions[&connr].quest_states, 1007).unwrap().variables.get("kills_json").map(String::as_str),
                Some("[1]")
            );
            // Q1012 (party_kill_credit = true) MUST advance on party kill credit.
            st.sessions.get_mut(&connr).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: objr, self_id: 90002, name: "Mara".to_string(), title: String::new(),
            });
            handle_bypass_quest(&rtr, &mut st, connr, &["quest", "1012", "start"], &mut out);
            assert_eq!(quest_record(&st.sessions[&connr].quest_states, 1012).unwrap().state, "started");
            on_npc_kill(&rtr.world_data, &rtr.store, &mut st, connr, 647, party_hook, &mut out);
            assert_eq!(
                quest_record(&st.sessions[&connr].quest_states, 1012).unwrap().variables.get("kills_json").map(String::as_str),
                Some("[1]")
            );
        }

        // 5. ThirdProfession Q1001 Lv76 Gladiator (2) -> Duelist (88) promotion.
        let (_dt, rtt, connt, chart, objt) = setup_quest_runtime(76);
        {
            let mut db = rtt.store.lock().unwrap();
            db.update_class_and_vitals(chart, 2, 2000.0, 2000.0, 800.0, 800.0).unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "2".to_string());
            vars.insert("kills".to_string(), "6".to_string());
            vars.insert("targetClassId".to_string(), "88".to_string());
            db.apply_quest_step(chart, 1001, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
        }
        {
            let mut st = rtt.state.lock().unwrap();
            st.sessions.get_mut(&connt).unwrap().actor.as_mut().unwrap().class_id = 2;
            st.sessions.get_mut(&connt).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: objt, self_id: 7070, name: "High Priest".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rtt, &mut st, connt, &["quest", "1001", "finish"], &mut out);
            assert_eq!(rtt.store.lock().unwrap().character_by_id(chart).unwrap().class_id, 88);
            assert_eq!(quest_record(&st.sessions[&connt].quest_states, 1001).unwrap().state, "completed");
        }
        // Negative control: Q1001 invalid targetClassId must not complete or corrupt classId.
        let (_dt2, rtt2, connt2, chart2, objt2) = setup_quest_runtime(76);
        {
            let mut db = rtt2.store.lock().unwrap();
            db.update_class_and_vitals(chart2, 2, 2000.0, 2000.0, 800.0, 800.0).unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "2".to_string());
            vars.insert("kills".to_string(), "6".to_string());
            vars.insert("targetClassId".to_string(), "9999".to_string());
            db.apply_quest_step(chart2, 1001, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
        }
        {
            let mut st = rtt2.state.lock().unwrap();
            st.sessions.get_mut(&connt2).unwrap().actor.as_mut().unwrap().class_id = 2;
            st.sessions.get_mut(&connt2).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: objt2, self_id: 7070, name: "High Priest".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rtt2, &mut st, connt2, &["quest", "1001", "finish"], &mut out);
            assert_eq!(rtt2.store.lock().unwrap().character_by_id(chart2).unwrap().class_id, 2);
            assert_eq!(quest_record(&st.sessions[&connt2].quest_states, 1001).unwrap().state, "started");
        }

        // 6. Q275 personal quest spawn + disconnect cleanup.
        let (_dp, rtp, _connp, charp, _objp) = setup_quest_runtime(15);
        {
            let mut st = rtp.state.lock().unwrap();
            let mut out = Vec::new();
            let spawned = super::npc_world::spawn_quest_npc(
                &rtp.world_data, &mut st, charp, 275, 5043, 100, 200, 0, 60_000, &mut out,
            )
            .expect("spawn Q275 personal npc");
            assert!(st.npc_world.has_living_quest_spawn(charp, 275, 5043));
            assert!(st.npc_world.is_quest_spawn_owned_by(spawned, charp, 275));
            assert!(!st.npc_world.is_quest_spawn_owned_by(spawned, charp + 1, 275));
            let now_ms = st.wall_clock.now_ms();
            assert!(st.npc_world.is_quest_spawn_visible_to(spawned, charp, now_ms));
            assert!(!st.npc_world.is_quest_spawn_visible_to(spawned, charp + 1, now_ms));
            assert!(!st.npc_world.is_quest_spawn_visible_to(spawned, charp, now_ms + 60_000));
            // Owner at (100, 200, 0) receives spawn packet; non-owner at same coords does not.
            let bystander_id = charp + 1;
            let bystander_conn = _connp + 1;
            let mut bystander_session = ConnSession::new([0u8; 8]);
            bystander_session.phase = ConnPhase::InWorld;
            st.sessions.insert(bystander_conn, bystander_session);
            st.char_to_conn.insert(charp, _connp);
            st.char_to_conn.insert(bystander_id, bystander_conn);
            let _ = st.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
                entity_id: charp as u32,
                flags: l2_hot_world_core::FLAG_ALIVE,
                hp: 100.0, max_hp: 100.0, mp: 100.0, max_mp: 100.0,
                cp: 0.0, max_cp: 0.0, hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
                x: 100.0, y: 200.0, z: 0.0, move_speed: 120.0,
                aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
            });
            st.aoi_grid.upsert(charp as u32, 100.0, 200.0);
            let _ = st.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
                entity_id: bystander_id as u32,
                flags: l2_hot_world_core::FLAG_ALIVE,
                hp: 100.0, max_hp: 100.0, mp: 100.0, max_mp: 100.0,
                cp: 0.0, max_cp: 0.0, hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
                x: 100.0, y: 200.0, z: 0.0, move_speed: 120.0,
                aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
            });
            st.aoi_grid.upsert(bystander_id as u32, 100.0, 200.0);
            let mut vis_out = Vec::new();
            super::aoi::refresh_all_aoi(&mut st, 2500.0, false, &mut vis_out);
            assert!(
                st.sessions[&_connp].known_npcs.contains(&spawned),
                "owner must see personal quest spawn via AOI"
            );
            assert!(
                !st.sessions[&bystander_conn].known_npcs.contains(&spawned),
                "non-owner must not see personal quest spawn via AOI"
            );
            if let Some(os) = st.sessions.get_mut(&_connp) {
                os.known_npcs.remove(&spawned);
            }
            super::aoi::notify_npc_spawned_to_nearby(&mut st, spawned, 100.0, 200.0, 2500.0, false, &mut vis_out);
            assert!(
                st.sessions[&_connp].known_npcs.contains(&spawned),
                "owner must receive personal quest spawn broadcast"
            );
            assert!(
                !st.sessions[&bystander_conn].known_npcs.contains(&spawned),
                "non-owner must not receive personal quest spawn broadcast"
            );
            st.char_to_conn.remove(&bystander_id);
            st.sessions.remove(&bystander_conn);
            let _ = st.hot_world.remove_entity(bystander_id as u32);
            st.aoi_grid.remove(bystander_id as u32);
            on_session_removed(&mut st, charp, &mut out);
            assert!(!st.npc_world.has_living_quest_spawn(charp, 275, 5043));
            assert!(st.npc_world.quest_spawns.is_empty());
        }

        // 7. Q419 Wolf Quiz loaded from data/Pets/c4-wolf-quiz.json + atomic CompleteWolfQuest
        //    (positive grant + CAS failure negative control).
        let quiz = l2_quest_core::mid_quest::wolf_quiz_data()
            .expect("c4-wolf-quiz.json must be initialized by LoadedWorldData::load_from_dir");
        assert!(quiz.questions.len() >= 10, "wolf quiz must contain at least 10 questions");
        let q10_ids: Vec<i32> = quiz.questions.iter().take(10).map(|q| q.id).collect();
        let last_q = quiz.questions.iter().find(|q| q.id == q10_ids[9]).unwrap();
        let right_idx = last_q.answers.iter().position(|a| a.correct).unwrap();
        let quiz_csv = format!(
            "[{}]",
            q10_ids
                .iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(",")
        );
        let ans_event = format!("answer_9_{}_{}", last_q.id, right_idx);
        let (_dw, rtw, connw, charw, objw) = setup_quest_runtime(20);
        {
            let mut db = rtw.store.lock().unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "3".to_string());
            vars.insert("answers".to_string(), "9".to_string());
            vars.insert("quiz".to_string(), quiz_csv.clone());
            db.apply_quest_step(charw, 419, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
        }
        {
            let mut st = rtw.state.lock().unwrap();
            st.sessions.get_mut(&connw).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: objw, self_id: 7731, name: "Martin".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rtw, &mut st, connw, &["quest", "419", &ans_event], &mut out);
            let db = rtw.store.lock().unwrap();
            let ch = db.character_by_id(charw).unwrap();
            let collar = ch.items.iter().find(|it| it.self_id == 2375).expect("Q419 must grant Wolf Collar 2375");
            let pd = db.load_pet_data(collar.id).unwrap().expect("Wolf Collar must carry pet_data");
            assert_eq!(pd.npc_id, 12077);
            assert_eq!(quest_record(&st.sessions[&connw].quest_states, 419).unwrap().state, "completed");
        }
        // Negative control: stale Q419 quest row must fail CAS without granting a Wolf Collar.
        let (_dw2, rtw2, connw2, charw2, objw2) = setup_quest_runtime(20);
        {
            let mut db = rtw2.store.lock().unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "3".to_string());
            vars.insert("answers".to_string(), "9".to_string());
            vars.insert("quiz".to_string(), quiz_csv);
            db.apply_quest_step(charw2, 419, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
        }
        {
            let mut st = rtw2.state.lock().unwrap();
            let _ = ensure_quests_loaded(&rtw2.store, st.sessions.get_mut(&connw2).unwrap());
            let mut db = rtw2.store.lock().unwrap();
            // Simulate concurrent DB change leaving session cache stale.
            let stale_vars = db.quests_for_character(charw2).unwrap().into_iter().find(|r| r.quest_id == 419).unwrap().variables;
            let mut newer = stale_vars.clone();
            newer.insert("cond".to_string(), "2".to_string());
            db.apply_quest_step(charw2, 419, "started", &stale_vars, "started", &newer, &[], &[], 0, 0, None, 78).unwrap();
            drop(db);
            st.sessions.get_mut(&connw2).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: objw2, self_id: 7731, name: "Martin".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rtw2, &mut st, connw2, &["quest", "419", &ans_event], &mut out);
            let db = rtw2.store.lock().unwrap();
            let ch = db.character_by_id(charw2).unwrap();
            assert!(!ch.items.iter().any(|it| it.self_id == 2375), "Q419 CAS failure must not grant Wolf Collar");
            let q419_row = db.quests_for_character(charw2).unwrap().into_iter().find(|r| r.quest_id == 419).unwrap();
            assert_eq!(q419_row.state, "started");
            assert_eq!(q419_row.variables.get("cond").map(String::as_str), Some("2"));
        }

        // 8. Q421 Little Wing PetEvolve: hatchling 3500 -> strider bugle 4422 + pet_data.
        let (_de, rte, conne, chare, obje) = setup_quest_runtime(55);
        let hatch_item_id = {
            let mut db = rte.store.lock().unwrap();
            let wire = rte.world_data.item_wire.get(&3500).unwrap().clone();
            db.add_item(chare, AddItemSpec {
                self_id: 3500, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: false,
            }).unwrap();
            let hid = db.character_by_id(chare).unwrap().items.iter().find(|it| it.self_id == 3500).unwrap().id;
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "3".to_string());
            vars.insert("trees".to_string(), "15".to_string());
            vars.insert("controlId".to_string(), hid.to_string());
            db.apply_quest_step(chare, 421, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
            db.save_pet_data(&crate::persistence::PetDataRecord {
                object_id: hid, npc_id: 12311, level: 55, exp: 1234, sp: 55, hp: 900.0, mp: 200.0, fed: 100, dead: false, lost_exp: 0, name: "Draco".to_string(), inventory: vec![crate::persistence::PetInventoryItemRecord { id: 901, self_id: 3913, name: "Hatchling's Scale Mail".to_string(), amount: 1, enchant: 0, equipped: true }],
            }).unwrap();
            hid
        };
        {
            let mut st = rte.state.lock().unwrap();
            let pet_oid = 991_002u32;
            let tmpl = rte.world_data.npc_templates.get(&12311).cloned().unwrap_or_else(|| {
                let mut t = rte.world_data.npc_templates.values().next().unwrap().as_ref().clone();
                t.self_id = 12311;
                Arc::new(t)
            });
            st.npc_world.npcs.insert(pet_oid, NpcInstance {
                id: pet_oid, template: tmpl, blueprint: None, head: 0, dead: false,
                state_run: false, state_attack: false, show_summon_animation: false, combat: None,
                spoil: None, sown: None, home_x: 0, home_y: 0, home_z: 0,
            });
            let _ = st.hot_world.upsert_entity(EntitySpec {
                entity_id: pet_oid, flags: FLAG_ALIVE, hp: 900.0, max_hp: 900.0, mp: 200.0, max_mp: 200.0,
                cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
                x: 0.0, y: 0.0, z: 0.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
            });
            let mut pet_state = crate::game_server::summon::SummonState::new_servitor(
                chare,
                0,
                crate::game_server::summon::SummonControlMode::Follow,
                true,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            );
            pet_state.is_pet = true;
            pet_state.control_item_id = Some(hatch_item_id);
            pet_state.pet_level = 55;
            pet_state.pet_exp = 1234;
            pet_state.pet_sp = 55;
            pet_state.pet_fed = 100;
            pet_state.pet_max_fed = 100;
            pet_state.pet_name = "Draco".to_string();
            pet_state.pet_inventory = vec![crate::persistence::PetInventoryItemRecord {
                id: 901, self_id: 3913, name: "Hatchling's Scale Mail".to_string(),
                amount: 1, enchant: 0, equipped: true,
            }];
            st.npc_world.summons.insert(pet_oid, pet_state);
            st.npc_world.owner_to_summon.insert(chare, pet_oid);
            st.sessions.get_mut(&conne).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obje, self_id: 7747, name: "Cronos".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rte, &mut st, conne, &["quest", "421", "evolve"], &mut out);
            let db = rte.store.lock().unwrap();
            let ch = db.character_by_id(chare).unwrap();
            assert!(!ch.items.iter().any(|it| it.self_id == 3500), "Q421 must consume hatchling flute 3500");
            let bugle = ch.items.iter().find(|it| it.self_id == 4422).expect("Q421 must grant strider bugle 4422");
            let pd = db.load_pet_data(bugle.id).unwrap().expect("strider bugle must carry pet_data");
            assert_eq!(pd.npc_id, 12526);
            assert_eq!(pd.name, "Draco");
            let expected_fed = rte
                .world_data
                .pet_catalog
                .stats_for(12526, 55)
                .map(|s| s.max_feed)
                .unwrap_or(100);
            assert_eq!(pd.fed, expected_fed, "Q421 evolved strider must start at full max_feed");
            assert_eq!(pd.inventory.len(), 1);
            assert!(!pd.inventory[0].equipped, "Q421 evolution must unequip Hatchling gear so it is never stranded");
            assert!(st.npc_world.active_summon_for_owner(chare).is_none());
        }
        // Negative control 1: Q421 CAS failure must preserve hatchling flute 3500 and pet_data intact.
        let (_de2, rte2, conne2, chare2, obje2) = setup_quest_runtime(55);
        let hatch_item_id2 = {
            let mut db = rte2.store.lock().unwrap();
            let wire = rte2.world_data.item_wire.get(&3500).unwrap().clone();
            db.add_item(chare2, AddItemSpec {
                self_id: 3500, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: false,
            }).unwrap();
            let hid = db.character_by_id(chare2).unwrap().items.iter().find(|it| it.self_id == 3500).unwrap().id;
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "3".to_string());
            vars.insert("trees".to_string(), "15".to_string());
            vars.insert("controlId".to_string(), hid.to_string());
            db.apply_quest_step(chare2, 421, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
            db.save_pet_data(&crate::persistence::PetDataRecord {
                object_id: hid, npc_id: 12311, level: 55, exp: 1234, sp: 55, hp: 900.0, mp: 200.0, fed: 100, dead: false, lost_exp: 0, name: "KeepMe".to_string(), inventory: Vec::new(),
            }).unwrap();
            hid
        };
        {
            let mut st = rte2.state.lock().unwrap();
            let pet_oid = 991_003u32;
            let tmpl = rte2.world_data.npc_templates.get(&12311).cloned().unwrap_or_else(|| {
                let mut t = rte2.world_data.npc_templates.values().next().unwrap().as_ref().clone();
                t.self_id = 12311;
                Arc::new(t)
            });
            st.npc_world.npcs.insert(pet_oid, NpcInstance {
                id: pet_oid, template: tmpl, blueprint: None, head: 0, dead: false,
                state_run: false, state_attack: false, show_summon_animation: false, combat: None,
                spoil: None, sown: None, home_x: 0, home_y: 0, home_z: 0,
            });
            let _ = st.hot_world.upsert_entity(EntitySpec {
                entity_id: pet_oid, flags: FLAG_ALIVE, hp: 900.0, max_hp: 900.0, mp: 200.0, max_mp: 200.0,
                cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
                x: 0.0, y: 0.0, z: 0.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
            });
            let mut pet_state = crate::game_server::summon::SummonState::new_servitor(
                chare2, 0, crate::game_server::summon::SummonControlMode::Follow, true,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            );
            pet_state.is_pet = true;
            pet_state.control_item_id = Some(hatch_item_id2);
            pet_state.pet_level = 55;
            pet_state.pet_name = "KeepMe".to_string();
            st.npc_world.summons.insert(pet_oid, pet_state);
            st.npc_world.owner_to_summon.insert(chare2, pet_oid);
            // Force CAS mismatch by bumping quest revision in DB while leaving session stale.
            {
                let _ = ensure_quests_loaded(&rte2.store, st.sessions.get_mut(&conne2).unwrap());
                let mut db = rte2.store.lock().unwrap();
                let stale_vars = db.quests_for_character(chare2).unwrap().into_iter().find(|r| r.quest_id == 421).unwrap().variables;
                db.apply_quest_step(chare2, 421, "started", &stale_vars, "started", &stale_vars, &[], &[], 0, 0, None, 78).unwrap();
            }
            st.sessions.get_mut(&conne2).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obje2, self_id: 7747, name: "Cronos".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rte2, &mut st, conne2, &["quest", "421", "evolve"], &mut out);
            let db = rte2.store.lock().unwrap();
            let ch = db.character_by_id(chare2).unwrap();
            assert!(ch.items.iter().any(|it| it.id == hatch_item_id2 && it.self_id == 3500), "Q421 CAS failure must preserve hatchling flute 3500");
            assert!(!ch.items.iter().any(|it| it.self_id == 4422), "Q421 CAS failure must not grant strider bugle");
            assert_eq!(db.load_pet_data(hatch_item_id2).unwrap().expect("hatchling pet_data must survive").name, "KeepMe");
            assert_eq!(st.npc_world.active_summon_for_owner(chare2), Some(pet_oid));
        }
        // Negative control 2: wrong controlId and level < 55 must be refused.
        let (_de3, rte3, conne3, chare3, obje3) = setup_quest_runtime(55);
        let hatch_item_id3 = {
            let mut db = rte3.store.lock().unwrap();
            let wire = rte3.world_data.item_wire.get(&3500).unwrap().clone();
            db.add_item(chare3, AddItemSpec {
                self_id: 3500, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: false,
            }).unwrap();
            let hid = db.character_by_id(chare3).unwrap().items.iter().find(|it| it.self_id == 3500).unwrap().id;
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "3".to_string());
            vars.insert("trees".to_string(), "15".to_string());
            vars.insert("controlId".to_string(), (hid + 999).to_string());
            db.apply_quest_step(chare3, 421, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
            db.save_pet_data(&crate::persistence::PetDataRecord {
                object_id: hid, npc_id: 12311, level: 54, exp: 1234, sp: 55, hp: 900.0, mp: 200.0, fed: 100, dead: false, lost_exp: 0, name: "TooYoung".to_string(), inventory: Vec::new(),
            }).unwrap();
            hid
        };
        {
            let mut st = rte3.state.lock().unwrap();
            let pet_oid = 991_004u32;
            let tmpl = rte3.world_data.npc_templates.get(&12311).cloned().unwrap_or_else(|| {
                let mut t = rte3.world_data.npc_templates.values().next().unwrap().as_ref().clone();
                t.self_id = 12311;
                Arc::new(t)
            });
            st.npc_world.npcs.insert(pet_oid, NpcInstance {
                id: pet_oid, template: tmpl, blueprint: None, head: 0, dead: false,
                state_run: false, state_attack: false, show_summon_animation: false, combat: None,
                spoil: None, sown: None, home_x: 0, home_y: 0, home_z: 0,
            });
            let _ = st.hot_world.upsert_entity(EntitySpec {
                entity_id: pet_oid, flags: FLAG_ALIVE, hp: 900.0, max_hp: 900.0, mp: 200.0, max_mp: 200.0,
                cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
                x: 0.0, y: 0.0, z: 0.0, move_speed: 120.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
            });
            let mut pet_state = crate::game_server::summon::SummonState::new_servitor(
                chare3, 0, crate::game_server::summon::SummonControlMode::Follow, true,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            );
            pet_state.is_pet = true;
            pet_state.control_item_id = Some(hatch_item_id3);
            pet_state.pet_level = 54;
            pet_state.pet_name = "TooYoung".to_string();
            st.npc_world.summons.insert(pet_oid, pet_state);
            st.npc_world.owner_to_summon.insert(chare3, pet_oid);
            st.sessions.get_mut(&conne3).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obje3, self_id: 7747, name: "Cronos".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rte3, &mut st, conne3, &["quest", "421", "evolve"], &mut out);
            let db = rte3.store.lock().unwrap();
            assert!(!db.character_by_id(chare3).unwrap().items.iter().any(|it| it.self_id == 4422), "lv54 hatchling must not evolve");
            // Bump pet level to 55 while leaving controlId mismatched: must still refuse!
            st.npc_world.summons.get_mut(&pet_oid).unwrap().pet_level = 55;
            drop(db);
            {
                let mut db = rte3.store.lock().unwrap();
                db.save_pet_data(&crate::persistence::PetDataRecord {
                    object_id: hatch_item_id3, npc_id: 12311, level: 55, exp: 1234, sp: 55, hp: 900.0, mp: 200.0, fed: 100, dead: false, lost_exp: 0, name: "WrongId".to_string(), inventory: Vec::new(),
                }).unwrap();
            }
            handle_bypass_quest(&rte3, &mut st, conne3, &["quest", "421", "evolve"], &mut out);
            let db = rte3.store.lock().unwrap();
            assert!(!db.character_by_id(chare3).unwrap().items.iter().any(|it| it.self_id == 4422), "mismatched controlId must not evolve");
        }
    }

    #[test]
    fn all_16_reenabled_quests_have_live_npcs_spawns_and_progress_end_to_end() {
        const REENABLED_QUESTS: &[i32] = &[
            11, 12, 13, 14, 15, 16, 17, 18, 19, 31, 32, 33, 35, 37, 38, 39,
        ];
        assert!(
            l2_quest_core::registry::DISABLED_QUEST_REASONS.is_empty(),
            "DISABLED_QUEST_REASONS must be empty"
        );

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
        let reg = QuestRegistry::global();

        let mut spawned_live: HashSet<u32> = HashSet::new();
        for area in &world.npc_spawns {
            let has_bounds = area.bounds.len() >= 3;
            for sp in &area.spawns {
                if sp.total > 0 && (!sp.coords.is_empty() || has_bounds) {
                    spawned_live.insert(sp.self_id);
                }
            }
        }

        for &qid in REENABLED_QUESTS {
            assert!(
                l2_quest_core::registry::disabled_reason(qid).is_none(),
                "Q{qid} must not be disabled"
            );
            assert!(
                reg.by_id.contains_key(&qid),
                "Q{qid} must be registered in QuestRegistry"
            );
            let meta = l2_quest_core::scripted::meta(qid)
                .unwrap_or_else(|| panic!("missing scripted meta for Q{qid}"));
            assert!(!meta.npcs.is_empty(), "Q{qid} must declare NPCs");
            for &nid in meta.npcs.iter().chain(meta.kill_npcs.iter()) {
                let uid = u32::try_from(nid).expect("positive npc id");
                assert!(
                    world.npc_templates.contains_key(&uid),
                    "Q{qid} references missing NPC template {uid}"
                );
                assert!(
                    spawned_live.contains(&uid),
                    "Q{qid} references unspawned NPC/mob {uid}"
                );
            }
        }

        // Negative control: Lv 73 cannot start Q11 (min_level 74) at Cadmon (8296),
        // and Lv 59 cannot start Q15 (min_level 60) at Vladimir (8302).
        {
            let (_tmp, rt, conn_id, char_id, obj_id) = setup_quest_runtime(73);
            let mut st = rt.state.lock().unwrap();
            st.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj_id,
                self_id: 8296,
                name: "Cadmon".to_string(),
                title: "Guard".to_string(),
            });
            let mut out = Vec::new();
            rt.on_html_link(&mut st, conn_id, "quest 11 start", &mut out);
            let db = rt.store.lock().unwrap();
            assert!(
                db.quests_for_character(char_id).unwrap().is_empty(),
                "Lv 73 must not accept Lv 74+ Q11"
            );
        }
        {
            let (_tmp, rt, conn_id, char_id, obj_id) = setup_quest_runtime(59);
            let mut st = rt.state.lock().unwrap();
            st.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj_id,
                self_id: 8302,
                name: "Vladimir".to_string(),
                title: "Trader".to_string(),
            });
            let mut out = Vec::new();
            rt.on_html_link(&mut st, conn_id, "quest 15 start", &mut out);
            let db = rt.store.lock().unwrap();
            assert!(
                db.quests_for_character(char_id).unwrap().is_empty(),
                "Lv 59 must not accept Lv 60+ Q15"
            );
        }

        // End-to-end playthrough 1: full completion of Q15 (Sweet Whispers)
        // Vladimir (8302) -> Mysterious Necromancer (8518) -> Hierarch (8517) -> +60,217 EXP.
        {
            let (_tmp, rt, conn_id, char_id, obj_id) = setup_quest_runtime(60);
            let exp_before = rt.store.lock().unwrap().character_by_id(char_id).unwrap().exp;
            let mut st = rt.state.lock().unwrap();
            let mut out = Vec::new();
            for &(npc_id, name, cmd) in &[
                (8302u32, "Vladimir", "quest 15 start"),
                (8518, "Mysterious Necromancer", "quest 15 message"),
                (8517, "Hierarch", "quest 15 reward"),
            ] {
                st.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                    object_id: obj_id,
                    self_id: npc_id,
                    name: name.to_string(),
                    title: String::new(),
                });
                out.clear();
                rt.on_html_link(&mut st, conn_id, cmd, &mut out);
            }
            let db = rt.store.lock().unwrap();
            let ch = db.character_by_id(char_id).unwrap();
            assert!(
                db.quests_for_character(char_id)
                    .unwrap()
                    .iter()
                    .any(|r| r.quest_id == 15 && r.state == "completed"),
                "Q15 did not complete at Hierarch (8517)"
            );
            assert_eq!(
                ch.exp - exp_before,
                60_217,
                "Q15 must award exact C4 60,217 EXP"
            );
        }

        // End-to-end playthrough 2: Q11 (Cadmon 8296), Q32 (Maximilian 7120), Q37 (Alexis 7842) start cleanly.
        for &(qid, level, npc_id, name) in &[
            (11, 74, 8296u32, "Cadmon"),
            (32, 45, 7120u32, "Maximilian"),
            (37, 60, 7842u32, "Alexis"),
        ] {
            let (_tmp, rt, conn_id, char_id, obj_id) = setup_quest_runtime(level);
            let mut st = rt.state.lock().unwrap();
            st.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj_id,
                self_id: npc_id,
                name: name.to_string(),
                title: String::new(),
            });
            let mut out = Vec::new();
            let cmd = format!("quest {qid} start");
            rt.on_html_link(&mut st, conn_id, &cmd, &mut out);
            assert!(
                rt.store
                    .lock()
                    .unwrap()
                    .quests_for_character(char_id)
                    .unwrap()
                    .iter()
                    .any(|r| r.quest_id == qid
                        && r.state == "started"
                        && r.variables.get("cond").map(String::as_str) == Some("1")),
                "Q{qid} did not start at {name} ({npc_id})"
            );
        }

        // End-to-end playthrough 3: Q39 (Red-Eyed Invaders: Babenco 7334 -> Bathis 7332 -> cond 2).
        {
            let (_tmp, rt, conn_id, char_id, obj_id) = setup_quest_runtime(20);
            let mut st = rt.state.lock().unwrap();
            let mut out = Vec::new();
            for &(npc_id, name, cmd) in &[
                (7334u32, "Babenco", "quest 39 start"),
                (7332, "Bathis", "quest 39 bathis"),
            ] {
                st.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                    object_id: obj_id,
                    self_id: npc_id,
                    name: name.to_string(),
                    title: String::new(),
                });
                out.clear();
                rt.on_html_link(&mut st, conn_id, cmd, &mut out);
            }
            assert!(
                rt.store
                    .lock()
                    .unwrap()
                    .quests_for_character(char_id)
                    .unwrap()
                    .iter()
                    .any(|r| r.quest_id == 39 && r.variables.get("cond").map(String::as_str) == Some("2")),
                "Q39 did not progress through Babenco/Bathis to cond 2"
            );
        }
    }

    #[test]
    fn all_html_files_have_valid_bypasses_and_resolvable_html_targets() {
        fn collect_all_html_files(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("read html dir") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    collect_all_html_files(&path, out);
                } else if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
                {
                    out.push(path);
                }
            }
        }

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let html_root = data_dir.join("Html");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");

        let mut files = Vec::new();
        collect_all_html_files(&html_root, &mut files);
        files.sort();
        assert!(
            files.len() >= 322,
            "expected at least 322 HTML files under data/Html, found {}",
            files.len()
        );

        let mut unknown_verbs: Vec<String> = Vec::new();
        let mut broken_html_targets: Vec<String> = Vec::new();
        let mut total_bypasses = 0usize;

        for file in &files {
            let rel = file
                .strip_prefix(&html_root)
                .unwrap_or(file)
                .to_string_lossy()
                .replace('\\', "/");
            let content = std::fs::read_to_string(file)
                .unwrap_or_else(|e| panic!("failed reading {rel}: {e}"));
            let lower = content.to_ascii_lowercase();
            let mut pos = 0usize;
            while let Some(found) = lower[pos..].find("action=\"bypass ") {
                let val_start = pos + found + "action=\"bypass ".len();
                let Some(end_rel) = content[val_start..].find('"') else {
                    break;
                };
                let raw_bypass = content[val_start..val_start + end_rel].trim();
                pos = val_start + end_rel + 1;
                total_bypasses += 1;

                let cmd_str = raw_bypass
                    .strip_prefix("-h ")
                    .or_else(|| raw_bypass.strip_prefix("-H "))
                    .unwrap_or(raw_bypass)
                    .trim();
                let mut parts = cmd_str.split_whitespace();
                let verb = parts.next().unwrap_or("");
                if super::super::npc_dialog::BypassCommand::parse(verb).is_none() {
                    unknown_verbs.push(format!("{rel}: `{raw_bypass}` (unknown verb `{verb}`)"));
                    continue;
                }
                if verb == "html" {
                    let Some(target) = parts.next() else {
                        broken_html_targets.push(format!("{rel}: `{raw_bypass}` (missing html target)"));
                        continue;
                    };
                    let is_dynamic_quest = target
                        .strip_suffix("-quest")
                        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()));
                    if !is_dynamic_quest {
                        if !super::super::npc_dialog::is_safe_html_target(target)
                            || !world.html_pages.contains_key(target)
                        {
                            broken_html_targets.push(format!(
                                "{rel}: `{raw_bypass}` (unresolved html target `{target}`)"
                            ));
                        }
                    }
                }
            }
        }

        assert!(
            total_bypasses > 500,
            "expected > 500 bypass links across data/Html, parsed {total_bypasses}"
        );
        assert!(
            unknown_verbs.is_empty(),
            "unknown/unhandled bypass verbs in data/Html ({}):\n{}",
            unknown_verbs.len(),
            unknown_verbs.join("\n")
        );
        assert!(
            broken_html_targets.is_empty(),
            "broken `html <path>` bypass targets in data/Html ({}):\n{}",
            broken_html_targets.len(),
            broken_html_targets.join("\n")
        );
    }

    #[test]
    fn high_quests_saga_noblesse_and_fishing_live_runtime_controls() {
        // 1. Q70 Saga of the Phoenix Knight atomically promotes Lv76 Paladin (5) -> Phoenix Knight (90)
        //    with full rewards (5M Adena, 2,299,404 EXP, Book of Giants 6622) and refuses active subclass.
        let (_d0, rt0, conn0, char0, obj0) = setup_quest_runtime(76);
        let exp_before = {
            let mut db = rt0.store.lock().unwrap();
            db.update_class_and_vitals(char0, 5, 2500.0, 2500.0, 1200.0, 1200.0).unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "11".to_string());
            let _ = db.apply_quest_step(char0, 70, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
            db.character_by_id(char0).unwrap().exp
        };
        {
            let mut st = rt0.state.lock().unwrap();
            let s = st.sessions.get_mut(&conn0).unwrap();
            s.quest_states_loaded = false;
            s.active_npc_talk = Some(ActiveNpcTalk { object_id: obj0, self_id: 7849, name: "Sedrick".to_string(), title: String::new() });
            let mut out = Vec::new();
            handle_bypass_quest(&rt0, &mut st, conn0, &["quest", "70", "finish"], &mut out);
            assert_eq!(quest_record(&st.sessions[&conn0].quest_states, 70).unwrap().state, "completed");
            let db = rt0.store.lock().unwrap();
            let ch = db.character_by_id(char0).unwrap();
            assert_eq!(ch.class_id, 90, "Q70 completion must promote Paladin (5) -> Phoenix Knight (90)");
            let bog: i64 = ch.items.iter().filter(|it| it.self_id == 6622).map(|it| it.amount).sum();
            assert_eq!(bog, 1, "Q70 must award Secret Book of Giants (6622)");
            let adena: i64 = ch.items.iter().filter(|it| it.self_id == 57).map(|it| it.amount).sum();
            assert_eq!(adena, 5_000_000, "Q70 must award 5,000,000 Adena");
            assert_eq!(ch.exp - exp_before, 2_299_404, "Q70 must award 2,299,404 EXP");
        }
        // Negative control: Q70 refuses active subclass on finish (cond=11), hides started quest from Sedrick (7849),
        // and keeps class_id + cond unchanged while emitting refusal HTML.
        let (_d0s, rt0s, conn0s, char0s, obj0s) = setup_quest_runtime(76);
        {
            let mut db = rt0s.store.lock().unwrap();
            db.update_class_and_vitals(char0s, 5, 2500.0, 2500.0, 1200.0, 1200.0).unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "11".to_string());
            let _ = db.apply_quest_step(char0s, 70, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
        }
        {
            let mut st = rt0s.state.lock().unwrap();
            assert!(
                has_started_quest_at_npc(&rt0s.store, &mut st, conn0s, 7849),
                "has_started_quest_at_npc must return true on main class with started Q70"
            );
            rt0s.store.lock().unwrap().add_subclass_atomic(char0s, 75, 3, 2, 76, 0, 2500.0, 1200.0, 800.0, "[]", &[]).unwrap();
            assert!(
                !has_started_quest_at_npc(&rt0s.store, &mut st, conn0s, 7849),
                "has_started_quest_at_npc must hide started Q70 on active subclass so Sedrick opens Guild Master dialog"
            );
            st.sessions.get_mut(&conn0s).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj0s, self_id: 7849, name: "Sedrick".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rt0s, &mut st, conn0s, &["quest", "70", "finish"], &mut out);
            let rec = quest_record(&st.sessions[&conn0s].quest_states, 70).unwrap();
            assert_eq!(rec.state, "started", "Q70 finish on active subclass must not complete");
            assert_eq!(rec.variables.get("cond").map(String::as_str), Some("11"), "Q70 cond must remain 11");
            assert_eq!(rt0s.store.lock().unwrap().character_by_id(char0s).unwrap().class_id, 2, "Q70 finish on subclass must not promote class");
            let html_texts: Vec<String> = packets_from(&out)
                .into_iter()
                .filter(|p| p.first() == Some(&0x0f) && p.len() >= 7)
                .map(|p| {
                    let units: Vec<u16> = p[5..]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .take_while(|&u| u != 0)
                        .collect();
                    String::from_utf16_lossy(&units)
                })
                .collect();
            assert!(
                html_texts
                    .iter()
                    .any(|h| h.contains("Third-profession Saga trials may only be undertaken on your main class")),
                "Q70 subclass refusal must emit main-class-only refusal HTML, got {html_texts:?}"
            );
        }

        // 2. Q247 negative control: with Caradine's Letter (7679) present, main class MUST be refused on both start and show_quest.
        let (_d1, rt1, conn1, char1, obj1) = setup_quest_runtime(75);
        {
            let mut db = rt1.store.lock().unwrap();
            let wire = rt1.world_data.item_wire.get(&7679).unwrap().clone();
            db.add_item(char1, AddItemSpec {
                self_id: 7679, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: wire.stackable,
            }).unwrap();
        }
        {
            let mut st = rt1.state.lock().unwrap();
            st.sessions.get_mut(&conn1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj1, self_id: 8740, name: "Caradine".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rt1, &mut st, conn1, &["quest", "247", "show_quest"], &mut out);
            let show_htmls: Vec<String> = packets_from(&out)
                .into_iter()
                .filter(|p| p.first() == Some(&0x0f) && p.len() >= 7)
                .map(|p| {
                    let units: Vec<u16> = p[5..]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .take_while(|&u| u != 0)
                        .collect();
                    String::from_utf16_lossy(&units)
                })
                .collect();
            assert!(
                show_htmls
                    .iter()
                    .any(|h| h.contains("Possessor of a Precious Soul requires an active subclass")),
                "Q247 show_quest on main class must emit subclass refusal HTML, got {show_htmls:?}"
            );
            out.clear();
            handle_bypass_quest(&rt1, &mut st, conn1, &["quest", "247", "start"], &mut out);
            assert!(
                quest_record(&st.sessions[&conn1].quest_states, 247).is_none(),
                "Q247 must refuse starting on main class even when holding Caradine's Letter (7679)"
            );
        }

        // 2b. Q247 show_quest positive control on active Lv75 subclass holding Caradine's Letter (7679).
        let (_d1s, rt1s, conn1s, char1s, obj1s) = setup_quest_runtime(75);
        {
            let mut db = rt1s.store.lock().unwrap();
            db.update_class_and_vitals(char1s, 5, 2500.0, 2500.0, 1200.0, 1200.0).unwrap();
            db.add_subclass_atomic(char1s, 75, 3, 2, 75, 0, 2500.0, 1200.0, 800.0, "[]", &[]).unwrap();
            let wire = rt1s.world_data.item_wire.get(&7679).unwrap().clone();
            db.add_item(char1s, AddItemSpec {
                self_id: 7679, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: wire.stackable,
            }).unwrap();
        }
        {
            let mut st = rt1s.state.lock().unwrap();
            st.sessions.get_mut(&conn1s).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj1s, self_id: 8740, name: "Caradine".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rt1s, &mut st, conn1s, &["quest", "247", "show_quest"], &mut out);
            let show_htmls: Vec<String> = packets_from(&out)
                .into_iter()
                .filter(|p| p.first() == Some(&0x0f) && p.len() >= 7)
                .map(|p| {
                    let units: Vec<u16> = p[5..]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .take_while(|&u| u != 0)
                        .collect();
                    String::from_utf16_lossy(&units)
                })
                .collect();
            assert!(
                show_htmls.iter().any(|h| h.contains("Caradine") && !h.contains("requires an active subclass")),
                "Q247 show_quest on active Lv75 subclass with 7679 must render quest dialog, got {show_htmls:?}"
            );
        }

        // 3. Q247 positive control: active Lv75 subclass completes atomically -> Tiara (7694), 93,836 EXP, is_noblesse=1.
        let (_d1p, rt1p, conn1p, char1p, obj1p) = setup_quest_runtime(75);
        let sub_exp_before = {
            let mut db = rt1p.store.lock().unwrap();
            db.update_class_and_vitals(char1p, 5, 2500.0, 2500.0, 1200.0, 1200.0).unwrap();
            db.add_subclass_atomic(char1p, 75, 3, 2, 75, 0, 2500.0, 1200.0, 800.0, "[]", &[]).unwrap();
            let wire = rt1p.world_data.item_wire.get(&7679).unwrap().clone();
            db.add_item(char1p, AddItemSpec {
                self_id: 7679, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: wire.stackable,
            }).unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "1".to_string());
            let _ = db.apply_quest_step(char1p, 247, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
            db.character_by_id(char1p).unwrap().exp
        };
        {
            let mut st = rt1p.state.lock().unwrap();
            let s = st.sessions.get_mut(&conn1p).unwrap();
            s.quest_states_loaded = false;
            s.active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj1p, self_id: 8745, name: "Lady of the Lake".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rt1p, &mut st, conn1p, &["quest", "247", "finish"], &mut out);
            assert_eq!(quest_record(&st.sessions[&conn1p].quest_states, 247).unwrap().state, "completed");
            assert!(st.sim.olympiad.noblesse_chars.contains(&char1p), "Q247 must insert char into noblesse_chars cache");
            let mut db = rt1p.store.lock().unwrap();
            let ch = db.character_by_id(char1p).unwrap();
            let tiara: i64 = ch.items.iter().filter(|it| it.self_id == 7694).map(|it| it.amount).sum();
            assert_eq!(tiara, 1, "Q247 must award exactly 1 Noblesse Tiara (7694)");
            assert_eq!(ch.exp - sub_exp_before, 93_836, "Q247 must award 93,836 EXP");
            let letter: i64 = ch.items.iter().filter(|it| it.self_id == 7679).map(|it| it.amount).sum();
            assert_eq!(letter, 0, "Q247 finish must consume Caradine's Letter (7679)");
            let noble = db.olympiad_noble(char1p).unwrap().expect("Q247 must persist olympiad_nobles row");
            assert!(noble.is_noblesse, "Q247 must persist is_noblesse=1");
            assert_eq!(noble.class_id, 5, "Q247 must record main class id (5), not subclass (2)");
            let sub_skill_ids: std::collections::HashSet<i32> = db
                .skills_for_character(char1p)
                .into_iter()
                .map(|(sid, _, _)| sid)
                .collect();
            for &sid in l2_siege_core::olympiad::NOBLESSE_SKILL_IDS {
                assert!(sub_skill_ids.contains(&sid), "Q247 must grant Noblesse skill {sid} on subclass");
            }
            let main_rec = db.switch_subclass_atomic(char1p, 0, "[]").unwrap();
            assert_eq!(main_rec.class_id, 5);
            let main_skill_ids: std::collections::HashSet<i32> = db
                .skills_for_character(char1p)
                .into_iter()
                .map(|(sid, _, _)| sid)
                .collect();
            for &sid in l2_siege_core::olympiad::NOBLESSE_SKILL_IDS {
                assert!(
                    main_skill_ids.contains(&sid),
                    "switching back to main class must retain Noblesse skill {sid}"
                );
            }
            // Cancel/replace slot 1 while active and verify Noblesse skills survive on both the
            // replaced subclass and after switching back to main class.
            let _ = db.switch_subclass_atomic(char1p, 1, "[]").unwrap();
            let was_active = db
                .cancel_and_replace_subclass_atomic(char1p, 1, 3, 40, 0, 1000.0, 500.0, 400.0, "[]", &[])
                .unwrap();
            assert!(was_active);
            let replaced_skill_ids: std::collections::HashSet<i32> = db
                .skills_for_character(char1p)
                .into_iter()
                .map(|(sid, _, _)| sid)
                .collect();
            for &sid in l2_siege_core::olympiad::NOBLESSE_SKILL_IDS {
                assert!(
                    replaced_skill_ids.contains(&sid),
                    "cancelling/replacing active subclass must retain Noblesse skill {sid}"
                );
            }
            let _ = db.switch_subclass_atomic(char1p, 0, "[]").unwrap();
            let post_cancel_main_skills: std::collections::HashSet<i32> = db
                .skills_for_character(char1p)
                .into_iter()
                .map(|(sid, _, _)| sid)
                .collect();
            for &sid in l2_siege_core::olympiad::NOBLESSE_SKILL_IDS {
                assert!(
                    post_cancel_main_skills.contains(&sid),
                    "main class must retain Noblesse skill {sid} after cancelling subclass slot 1"
                );
            }
        }

        // 4. Q426 Fishing Shot on spawned Fisher Hilgendorf (8578): accept at Lv1, reject 0 fluid,
        //    earn Sweet Fluid (7586) via on_npc_kill on real mob 74 (Androscorpio), exchange -> 40 D shots.
        let (_d2, rt2, conn2, char2, obj2) = setup_quest_runtime(1);
        {
            let mut st = rt2.state.lock().unwrap();
            st.sessions.get_mut(&conn2).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj2, self_id: 8578, name: "Hilgendorf".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rt2, &mut st, conn2, &["quest", "426", "start"], &mut out);
            assert_eq!(quest_record(&st.sessions[&conn2].quest_states, 426).unwrap().state, "started");
            handle_bypass_quest(&rt2, &mut st, conn2, &["quest", "426", "exchange_d"], &mut out);
            assert_eq!(
                rt2.store.lock().unwrap().character_by_id(char2).unwrap().items.iter().filter(|it| it.self_id == 6536).map(|it| it.amount).sum::<i64>(),
                0,
                "Q426 must not grant fishing shots without Sweet Fluid"
            );
            // Q426 Sweet Fluid (7586) uses a probabilistic drop roll (25%), not 100% per kill.
            let mut fluid = 0i64;
            for _ in 0..80 {
                on_npc_kill(&rt2.world_data, &rt2.store, &mut st, conn2, 74, QuestHookTarget::none(), &mut out);
                fluid = rt2.store.lock().unwrap().character_by_id(char2).unwrap().items.iter().filter(|it| it.self_id == 7586).map(|it| it.amount).sum::<i64>();
                if fluid >= 1 {
                    break;
                }
            }
            assert_eq!(
                fluid,
                1,
                "Q426 on_npc_kill on Androscorpio (74) must drop 1 Sweet Fluid (7586) within 80 kills"
            );
            handle_bypass_quest(&rt2, &mut st, conn2, &["quest", "426", "exchange_d"], &mut out);
            assert_eq!(
                rt2.store.lock().unwrap().character_by_id(char2).unwrap().items.iter().filter(|it| it.self_id == 6536).map(|it| it.amount).sum::<i64>(),
                40,
                "Q426 must exchange 1 Sweet Fluid for 40 D-grade Fishing Shots"
            );
        }

        // 5. Q242 free_unicorn dynamically spawns White Unicorn (8747) at Fallen Unicorn (8746) with 120s TTL.
        let (_d3, rt3, conn3, char3, obj3) = setup_quest_runtime(60);
        {
            let mut db = rt3.store.lock().unwrap();
            db.update_class_and_vitals(char3, 5, 2500.0, 2500.0, 1200.0, 1200.0).unwrap();
            db.add_subclass_atomic(char3, 60, 3, 2, 60, 0, 2500.0, 1200.0, 800.0, "[]", &[]).unwrap();
            let wire = rt3.world_data.item_wire.get(&7595).unwrap().clone();
            db.add_item(char3, AddItemSpec {
                self_id: 7595, name: wire.name, amount: 4, enchant: 0, slot: wire.slot as i32, stackable: wire.stackable,
            }).unwrap();
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "9".to_string());
            let _ = db.apply_quest_step(char3, 242, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
        }
        {
            let mut st = rt3.state.lock().unwrap();
            let s = st.sessions.get_mut(&conn3).unwrap();
            s.quest_states_loaded = false;
            s.active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj3, self_id: 8746, name: "Fallen Unicorn".to_string(), title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rt3, &mut st, conn3, &["quest", "242", "free_unicorn"], &mut out);
            assert_eq!(
                quest_record(&st.sessions[&conn3].quest_states, 242).unwrap().variables.get("cond").map(String::as_str),
                Some("10")
            );
            assert!(
                st.npc_world.has_living_quest_spawn(char3, 242, 8747),
                "Q242 free_unicorn must spawn living White Unicorn (8747) in npc_world"
            );
        }

        // 6. Q234 killing Shilen's Messenger Cabrio (10035) dynamically spawns public Coffer of the Dead (8027) (120s TTL).
        let (_d4, rt4, conn4, char4, _obj4) = setup_quest_runtime(75);
        {
            let mut st = rt4.state.lock().unwrap();
            st.char_to_conn.insert(char4, conn4);
            let mut out = Vec::new();
            let cabrio_oid = super::npc_world::spawn_public_temp_npc(
                &rt4.world_data, &mut st, 234, 10035, 180_000, 20_000, -3_000, 0, &mut out,
            )
            .expect("Cabrio template 10035 must exist");
            let attacker_id = u32::try_from(char4).unwrap();
            let now_ms = st.wall_clock.now_ms();
            super::kill_rewards::on_npc_killed(&rt4.world_data, &rt4.store, &mut st, attacker_id, cabrio_oid, now_ms, &mut out);
            let chest_oid = st
                .npc_world
                .quest_spawns
                .iter()
                .find_map(|(&nid, meta)| {
                    (meta.quest_id == 234
                        && meta.template_id == 8027
                        && st.npc_world.npcs.get(&nid).is_some_and(|n| !n.dead))
                    .then_some(nid)
                })
                .expect("killing Cabrio (10035) must spawn living Coffer of the Dead (8027)");
            assert!(st.npc_world.is_quest_spawn_visible_to(chest_oid, char4, now_ms));
            assert!(st.npc_world.is_quest_spawn_visible_to(chest_oid, char4 + 999, now_ms), "boss chest must be public");
            assert!(!st.npc_world.is_quest_spawn_visible_to(chest_oid, char4, now_ms + 120_001), "boss chest must expire after 120s");
            super::npc_world::clear_quest_spawns_for_owner(&mut st, char4, None, None, &mut out);
            assert!(st.npc_world.npcs.contains_key(&chest_oid), "single-player cleanup must not despawn public boss chest");
        }
    }

    #[test]
    fn epic_and_rune_quests_end_to_end_live_db() {
        let item_count = |rt: &GameRuntime, char_id: i64, self_id: u32| -> i64 {
            rt.store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|it| it.self_id == self_id)
                .map(|it| it.amount)
                .sum()
        };
        let register_player = |st: &mut WorldState, conn: u64, ch: i64| {
            st.char_to_conn.insert(ch, conn);
            let _ = st.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
                entity_id: ch as u32,
                flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_REAL_PLAYER,
                hp: 5000.0,
                max_hp: 5000.0,
                mp: 1000.0,
                max_mp: 1000.0,
                cp: 1000.0,
                max_cp: 1000.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
            st.aoi_grid.upsert(ch as u32, 0.0, 0.0);
        };
        let populate_world = |rt: &GameRuntime, st: &mut WorldState| {
            // Spawn the night period deterministically so nocturnal Forest of the Dead mobs
            // (1555, 1560, 1564, 1566) are always present regardless of wall-clock time.
            let count = super::npc_world::spawn_initial_npcs_for_period(
                &rt.world_data,
                &mut st.npc_world,
                &mut st.hot_world,
                &mut st.aoi_grid,
                true,
            );
            assert!(count > 1000, "expected full world NPC spawns loaded, got {count}");
            // Pin deterministic RNG so finite mob drop tests never flake across runs.
            st.npc_world.rng = l2_hot_combat_core::CombatRng::new(0xC402_A100_0001);
        };
        let find_npc = |st: &WorldState, char_id: i64, qid: Option<i32>, template_id: u32| -> u32 {
            // Prefer living personal quest spawn owned by `char_id` when present.
            if let Some(oid) = st.npc_world.quest_spawns.iter().find_map(|(&nid, meta)| {
                (meta.owner_char_id == char_id
                    && qid.is_none_or(|q| meta.quest_id == q)
                    && meta.template_id == template_id
                    && st.npc_world.npcs.get(&nid).is_some_and(|n| !n.dead))
                .then_some(nid)
            }) {
                return oid;
            }
            st.npc_world
                .npcs
                .iter()
                .find_map(|(&nid, n)| {
                    (n.template.self_id == template_id && !n.dead).then_some(nid)
                })
                .unwrap_or_else(|| panic!("no living spawned world NPC/mob for template {template_id}"))
        };
        let find_any_living_mob = |st: &WorldState, template_id: u32| -> Option<u32> {
            st.npc_world
                .npcs
                .iter()
                .find_map(|(&nid, n)| (n.template.self_id == template_id && !n.dead).then_some(nid))
        };
        // Real talk path: relocate player to the actual spawned NPC object, open dialog via
        // `npc_dialog::on_npc_talk` (no fabricated `active_npc_talk`), then send quest bypass.
        let talk_real = |rt: &GameRuntime, st: &mut WorldState, conn: u64, ch: i64, npc_template: u32, qid: i32, ev: &str| {
            let npc_obj = find_npc(st, ch, Some(qid), npc_template);
            let nsnap = st.hot_world.get_entity(npc_obj).expect("npc entity snapshot");
            let _ = st.hot_world.set_position(ch as u32, nsnap.x + 10.0, nsnap.y, nsnap.z);
            let mut out = Vec::new();
            super::npc_dialog::on_npc_talk(&rt.world_data, &rt.store, st, conn, npc_obj, &mut out);
            let active = st.sessions[&conn].active_npc_talk.as_ref().expect("on_npc_talk must populate active_npc_talk");
            assert_eq!(active.object_id, npc_obj);
            assert_eq!(active.self_id, npc_template);
            let qid_s = qid.to_string();
            handle_bypass_quest(rt, st, conn, &["quest", &qid_s, ev], &mut out);
        };
        let kill_real = |rt: &GameRuntime, st: &mut WorldState, ch: i64, npc_obj: u32| {
            let hp = st.hot_world.get_entity(npc_obj).expect("mob snapshot").hp;
            let dmg = (hp.ceil() as i32).max(1) + 1000;
            let now_ms = st.wall_clock.now_ms();
            let mut out = Vec::new();
            super::combat::apply_damage_to_npc(
                st,
                ch as u32,
                npc_obj,
                dmg,
                now_ms,
                &mut out,
                Some((&rt.world_data, &rt.store)),
                false,
                None,
                None,
            );
        };
        let hit_real = |rt: &GameRuntime, st: &mut WorldState, ch: i64, npc_obj: u32, dmg: i32| {
            let now_ms = st.wall_clock.now_ms();
            let mut out = Vec::new();
            super::combat::apply_damage_to_npc(
                st,
                ch as u32,
                npc_obj,
                dmg,
                now_ms,
                &mut out,
                Some((&rt.world_data, &rt.store)),
                false,
                None,
                None,
            );
        };
        let respawn_mob = |st: &mut WorldState, mob_tpl: u32| -> bool {
            let Some(due_ms) = st
                .npc_world
                .pending_respawns
                .iter()
                .filter(|r| r.0.blueprint.template.self_id == mob_tpl)
                .map(|r| r.0.at_ms)
                .min()
            else {
                return false;
            };
            let now_ms = due_ms.max(st.wall_clock.now_ms());
            let aoi = st.npc_world.aoi_radius;
            let show = st.npc_world.show_monster_level;
            let mut out = Vec::new();
            super::npc_world::tick_npc_lifecycle(st, now_ms, aoi, show, &mut out);
            true
        };
        let kill_until_drop = |rt: &GameRuntime, st: &mut WorldState, ch: i64, mob_tpl: u32, item_id: u32, want: i64| {
            let mut killed = 0usize;
            for _ in 0..200 {
                if item_count(rt, ch, item_id) >= want {
                    return;
                }
                let oid = match find_any_living_mob(st, mob_tpl) {
                    Some(oid) => oid,
                    None => {
                        if !respawn_mob(st, mob_tpl) {
                            break;
                        }
                        let Some(oid) = find_any_living_mob(st, mob_tpl) else {
                            break;
                        };
                        oid
                    }
                };
                kill_real(rt, st, ch, oid);
                killed += 1;
            }
            assert!(
                item_count(rt, ch, item_id) >= want,
                "expected item {item_id} >= {want} from mob {mob_tpl} after {killed} real kills"
            );
        };

        // 0. Regression test: `MidQuestAction::SpawnAtNpc` uses the attacked/killed monster's
        // coordinates, NOT a distant town NPC cached in `session.active_npc_talk`.
        {
            let (_d, rt, conn, ch, _obj) = setup_quest_runtime(60);
            let mut st = rt.state.lock().unwrap();
            register_player(&mut st, conn, ch);
            populate_world(&rt, &mut st);
            let gabrielle_oid = find_npc(&st, ch, None, 7753);
            let gsnap = st.hot_world.get_entity(gabrielle_oid).unwrap();
            let _ = st.hot_world.set_position(ch as u32, gsnap.x + 10.0, gsnap.y, gsnap.z);
            let mut out = Vec::new();
            super::npc_dialog::on_npc_talk(&rt.world_data, &rt.store, &mut st, conn, gabrielle_oid, &mut out);
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "337", "start"], &mut out);
            // Kill real Bloody Queen (12079) far away while `active_npc_talk` stays pointing at Gabrielle in Giran!
            let queen_oid = find_any_living_mob(&st, 12079).expect("real spawned Bloody Queen 12079");
            let qsnap = st.hot_world.get_entity(queen_oid).unwrap();
            let dist_from_gabrielle = (qsnap.x - gsnap.x).hypot(qsnap.y - gsnap.y);
            assert!(dist_from_gabrielle > 10_000.0, "Bloody Queen must be far from Giran Gabrielle");
            kill_real(&rt, &mut st, ch, queen_oid);
            let spirit_oid = st
                .npc_world
                .quest_spawns
                .iter()
                .find_map(|(&nid, m)| (m.owner_char_id == ch && m.quest_id == 337 && m.template_id == 5171).then_some(nid))
                .expect("killing real Bloody Queen must spawn Sacrifice of Sacrificed (5171)");
            let ssnap = st.hot_world.get_entity(spirit_oid).unwrap();
            assert!(
                (ssnap.x - qsnap.x).hypot(ssnap.y - qsnap.y) < 120.0,
                "SpawnAtNpc must spawn near monster ({}, {}), got ({}, {})",
                qsnap.x,
                qsnap.y,
                ssnap.x,
                ssnap.y
            );
        }

        // 1. Q21 -> Q22 -> Q23 -> Q24 -> Q25 full chain on real spawned world NPCs & mobs.
        {
            let (_d_low, rt_low, conn_low, ch_low, _obj_low) = setup_quest_runtime(62);
            let mut st = rt_low.state.lock().unwrap();
            populate_world(&rt_low, &mut st);
            talk_real(&rt_low, &mut st, conn_low, ch_low, 8522, 21, "start");
            assert!(quest_record(&st.sessions[&conn_low].quest_states, 21).is_none(), "Q21 must reject Lv62");
        }
        {
            let (_d, rt, conn, ch, _obj) = setup_quest_runtime(66);
            let exp_before = rt.store.lock().unwrap().character_by_id(ch).unwrap().exp;
            let mut st = rt.state.lock().unwrap();
            register_player(&mut st, conn, ch);
            populate_world(&rt, &mut st);
            st.npc_world.last_is_night = Some(false);

            // Negative: Q22 refused before Q21 is completed.
            talk_real(&rt, &mut st, conn, ch, 8334, 22, "start");
            assert!(quest_record(&st.sessions[&conn].quest_states, 22).is_none());

            // Q21 (using real spawned 8522, 8523, dynamic 8524/8525, real 8526, 8349, 8328)
            talk_real(&rt, &mut st, conn, ch, 8522, 21, "start");
            talk_real(&rt, &mut st, conn, ch, 8523, 21, "inspect_stone");
            assert!(st.npc_world.has_living_quest_spawn(ch, 21, 8524));
            talk_real(&rt, &mut st, conn, ch, 8524, 21, "ghost_speak");
            assert!(st.npc_world.has_living_quest_spawn(ch, 21, 8525));
            talk_real(&rt, &mut st, conn, ch, 8525, 21, "page_speak");
            talk_real(&rt, &mut st, conn, ch, 8526, 21, "take_cross");
            talk_real(&rt, &mut st, conn, ch, 8349, 21, "benedict_send");
            talk_real(&rt, &mut st, conn, ch, 8328, 21, "finish");
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 21).unwrap().state, "completed");
            assert_eq!(item_count(&rt, ch, 7141), 1);

            // Q22 (real spawned 1555 kills -> 7142, dynamic 8528, dynamic 8529 via 8531, dynamic 5217 via 8527)
            talk_real(&rt, &mut st, conn, ch, 8334, 22, "start");
            kill_until_drop(&rt, &mut st, ch, 1555, 7142, 1);
            talk_real(&rt, &mut st, conn, ch, 8334, 22, "begin_rite");
            assert!(st.npc_world.has_living_quest_spawn(ch, 22, 8528));
            talk_real(&rt, &mut st, conn, ch, 8528, 22, "priest_done");
            talk_real(&rt, &mut st, conn, ch, 8328, 22, "innocentin_letter");
            talk_real(&rt, &mut st, conn, ch, 8531, 22, "summon_adventurer");
            assert!(st.npc_world.has_living_quest_spawn(ch, 22, 8529));
            talk_real(&rt, &mut st, conn, ch, 8529, 22, "take_jewel");
            talk_real(&rt, &mut st, conn, ch, 8527, 22, "wake_umul");
            let umul_oid = find_npc(&st, ch, Some(22), 5217);
            kill_real(&rt, &mut st, ch, umul_oid);
            assert_eq!(item_count(&rt, ch, 7145), 1);
            talk_real(&rt, &mut st, conn, ch, 8527, 22, "well_clue");
            talk_real(&rt, &mut st, conn, ch, 8530, 22, "take_box");
            talk_real(&rt, &mut st, conn, ch, 8328, 22, "finish");
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 22).unwrap().state, "completed");

            // Q23 (dynamic 8524 spawned by quiz2_ok, retains 7064 diary, awards 350,000 adena)
            talk_real(&rt, &mut st, conn, ch, 8328, 23, "start");
            talk_real(&rt, &mut st, conn, ch, 8526, 23, "open_desk");
            talk_real(&rt, &mut st, conn, ch, 8328, 23, "quiz_wrong");
            assert_eq!(quest_cond(quest_record(&st.sessions[&conn].quest_states, 23).unwrap()), 3);
            talk_real(&rt, &mut st, conn, ch, 8328, 23, "quiz1_ok");
            talk_real(&rt, &mut st, conn, ch, 8328, 23, "quiz2_ok");
            assert!(st.npc_world.has_living_quest_spawn(ch, 23, 8524));
            talk_real(&rt, &mut st, conn, ch, 8524, 23, "ghost_ack");
            talk_real(&rt, &mut st, conn, ch, 8531, 23, "stone_read");
            talk_real(&rt, &mut st, conn, ch, 8389, 23, "dorian_send");
            talk_real(&rt, &mut st, conn, ch, 8386, 23, "violet_ask");
            talk_real(&rt, &mut st, conn, ch, 8530, 23, "take_spear");
            talk_real(&rt, &mut st, conn, ch, 8386, 23, "finish");
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 23).unwrap().state, "completed");
            assert_eq!(item_count(&rt, ch, 7064), 1, "Q23 must retain Lidia's Diary (7064)");
            assert!(item_count(&rt, ch, 57) >= 350_000);

            // Q24 (daytime blocks break_cross and maid_letter; real nocturnal Bone mob kills drop 7151)
            talk_real(&rt, &mut st, conn, ch, 8389, 24, "start");
            talk_real(&rt, &mut st, conn, ch, 8531, 24, "lay_flowers");
            talk_real(&rt, &mut st, conn, ch, 8389, 24, "take_cross");
            talk_real(&rt, &mut st, conn, ch, 8531, 24, "break_cross");
            assert_eq!(item_count(&rt, ch, 7154), 0, "daytime must block Q24 break_cross");
            st.npc_world.last_is_night = Some(true);
            talk_real(&rt, &mut st, conn, ch, 8531, 24, "break_cross");
            assert_eq!(item_count(&rt, ch, 7154), 1);
            talk_real(&rt, &mut st, conn, ch, 8389, 24, "dorian_cross");
            assert!(st.npc_world.has_living_quest_spawn(ch, 24, 8532));
            st.npc_world.last_is_night = Some(false);
            talk_real(&rt, &mut st, conn, ch, 8532, 24, "maid_letter");
            assert_eq!(item_count(&rt, ch, 7065), 0, "daytime must block Q24 maid_letter");
            st.npc_world.last_is_night = Some(true);
            talk_real(&rt, &mut st, conn, ch, 8532, 24, "maid_letter");
            talk_real(&rt, &mut st, conn, ch, 8522, 24, "wizard_hunt");
            let mut bone_kills = 0usize;
            for &mob_tpl in &[1560u32, 1564, 1566] {
                for _ in 0..200 {
                    if item_count(&rt, ch, 7151) >= 1 {
                        break;
                    }
                    let Some(oid) = find_any_living_mob(&st, mob_tpl) else {
                        break;
                    };
                    kill_real(&rt, &mut st, ch, oid);
                    bone_kills += 1;
                }
                if item_count(&rt, ch, 7151) >= 1 {
                    break;
                }
            }
            assert!(item_count(&rt, ch, 7151) >= 1, "expected item 7151 after {bone_kills} nocturnal bone-mob kills");
            talk_real(&rt, &mut st, conn, ch, 8522, 24, "finish");
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 24).unwrap().state, "completed");
            assert_eq!(item_count(&rt, ch, 7156), 1);

            // Q25 (dynamic Triol's Pawn 5218, dynamic Coffin 8536, night-gated Maid ending)
            talk_real(&rt, &mut st, conn, ch, 8349, 25, "start");
            talk_real(&rt, &mut st, conn, ch, 8348, 25, "agripel_key");
            talk_real(&rt, &mut st, conn, ch, 8522, 25, "wizard_desks");
            talk_real(&rt, &mut st, conn, ch, 8535, 25, "spawn_pawn");
            let pawn_oid = find_npc(&st, ch, Some(25), 5218);
            kill_real(&rt, &mut st, ch, pawn_oid);
            assert_eq!(item_count(&rt, ch, 7158), 1);
            talk_real(&rt, &mut st, conn, ch, 8535, 25, "take_contract");
            st.npc_world.last_is_night = Some(false);
            talk_real(&rt, &mut st, conn, ch, 8532, 25, "maid_send_coffin");
            assert_eq!(quest_cond(quest_record(&st.sessions[&conn].quest_states, 25).unwrap()), 5);
            st.npc_world.last_is_night = Some(true);
            talk_real(&rt, &mut st, conn, ch, 8532, 25, "maid_send_coffin");
            assert!(st.npc_world.has_living_quest_spawn(ch, 25, 8536));
            talk_real(&rt, &mut st, conn, ch, 8536, 25, "take_dress");
            st.npc_world.last_is_night = Some(false);
            talk_real(&rt, &mut st, conn, ch, 8532, 25, "finish_maid");
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 25).unwrap().state, "started");
            st.npc_world.last_is_night = Some(true);
            talk_real(&rt, &mut st, conn, ch, 8532, 25, "finish_maid");
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 25).unwrap().state, "completed");
            assert_eq!(item_count(&rt, ch, 7066), 1, "Q25 Maid path must retain Contract (7066)");
            assert_eq!(item_count(&rt, ch, 874), 1);
            assert_eq!(item_count(&rt, ch, 905), 2);
            let exp_after = rt.store.lock().unwrap().character_by_id(ch).unwrap().exp;
            assert!(exp_after >= exp_before + 1_607_062, "Q25 must grant C4 EXP");
        }

        // 2. Q337 Audience with the Land Dragon -> Portal Stone (3865) through real combat & NPC talks.
        {
            let (_d, rt, conn, ch, _obj) = setup_quest_runtime(50);
            let mut st = rt.state.lock().unwrap();
            register_player(&mut st, conn, ch);
            populate_world(&rt, &mut st);
            talk_real(&rt, &mut st, conn, ch, 7753, 337, "start");
            assert_eq!(item_count(&rt, ch, 3852), 1);
            kill_until_drop(&rt, &mut st, ch, 679, 3853, 1);
            kill_until_drop(&rt, &mut st, ch, 680, 3854, 1);
            talk_real(&rt, &mut st, conn, ch, 7720, 337, "kaiena_mark");
            let queen_oid = find_any_living_mob(&st, 12079).expect("Bloody Queen 12079");
            kill_real(&rt, &mut st, ch, queen_oid);
            let spirit_oid = find_npc(&st, ch, Some(337), 5171);
            kill_real(&rt, &mut st, ch, spirit_oid);
            talk_real(&rt, &mut st, conn, ch, 7857, 337, "orven_mark");
            for _ in 0..200 {
                if st.npc_world.has_living_quest_spawn(ch, 337, 5172) {
                    break;
                }
                let oid = match find_any_living_mob(&st, 644) {
                    Some(oid) => oid,
                    None => {
                        if !respawn_mob(&mut st, 644) {
                            break;
                        }
                        let Some(oid) = find_any_living_mob(&st, 644) else {
                            break;
                        };
                        oid
                    }
                };
                kill_real(&rt, &mut st, ch, oid);
            }
            let zealot_oid = find_npc(&st, ch, Some(337), 5172);
            kill_real(&rt, &mut st, ch, zealot_oid);
            talk_real(&rt, &mut st, conn, ch, 7851, 337, "kendra_mark");
            kill_until_drop(&rt, &mut st, ch, 650, 3855, 1);
            kill_until_drop(&rt, &mut st, ch, 649, 3856, 1);
            talk_real(&rt, &mut st, conn, ch, 7705, 337, "chakiris_mark");
            assert_eq!(item_count(&rt, ch, 3864), 4);
            talk_real(&rt, &mut st, conn, ch, 7753, 337, "phase_2");

            // Abyssal Jewel 1 (5165): negative at 100% HP, spawn Mara <= 80%, fragment <= 50%.
            let j1_oid = find_npc(&st, ch, Some(337), 5165);
            let j1_max = st.hot_world.get_entity(j1_oid).unwrap().max_hp.ceil() as i32;
            hit_real(&rt, &mut st, ch, j1_oid, (j1_max / 4).max(1)); // HP 100% -> 75%
            assert!(!st.npc_world.has_living_quest_spawn(ch, 337, 5168), "hit at 100% HP must not spawn Mara yet");
            hit_real(&rt, &mut st, ch, j1_oid, (j1_max / 3).max(1)); // HP 75% -> 42% (spawns Mara!)
            assert!(st.npc_world.has_living_quest_spawn(ch, 337, 5168), "hit at <= 80% HP must spawn Mara");
            assert_eq!(item_count(&rt, ch, 3859), 0, "hit at 75% HP must not grant fragment yet");
            hit_real(&rt, &mut st, ch, j1_oid, 100); // HP 42% -> fragment!
            assert_eq!(item_count(&rt, ch, 3859), 1);
            let mara_oid = find_npc(&st, ch, Some(337), 5168);
            kill_real(&rt, &mut st, ch, mara_oid);
            talk_real(&rt, &mut st, conn, ch, 7498, 337, "moke_mark");

            // Abyssal Jewel 2 (5166)
            let j2_oid = find_npc(&st, ch, Some(337), 5166);
            let j2_max = st.hot_world.get_entity(j2_oid).unwrap().max_hp.ceil() as i32;
            hit_real(&rt, &mut st, ch, j2_oid, (j2_max / 4).max(1));
            hit_real(&rt, &mut st, ch, j2_oid, (j2_max / 3).max(1));
            hit_real(&rt, &mut st, ch, j2_oid, 100);
            assert!(st.npc_world.has_living_quest_spawn(ch, 337, 5169));
            let musfel_oid = find_npc(&st, ch, Some(337), 5169);
            kill_real(&rt, &mut st, ch, musfel_oid);
            talk_real(&rt, &mut st, conn, ch, 7678, 337, "helton_mark");
            talk_real(&rt, &mut st, conn, ch, 7753, 337, "phase_3");
            talk_real(&rt, &mut st, conn, ch, 7754, 337, "gilmore_go");

            // Dragon Valley real Cave Maiden kills -> dynamic Abyssal Jewel 3 (5167) -> fragment 3 -> Portal Stone (3865).
            for _ in 0..200 {
                if st.npc_world.has_living_quest_spawn(ch, 337, 5167) {
                    break;
                }
                let oid = match find_any_living_mob(&st, 134) {
                    Some(oid) => oid,
                    None => {
                        if !respawn_mob(&mut st, 134) {
                            break;
                        }
                        let Some(oid) = find_any_living_mob(&st, 134) else {
                            break;
                        };
                        oid
                    }
                };
                kill_real(&rt, &mut st, ch, oid);
            }
            let j3_oid = find_npc(&st, ch, Some(337), 5167);
            kill_real(&rt, &mut st, ch, j3_oid);
            assert_eq!(item_count(&rt, ch, 3861), 1);
            talk_real(&rt, &mut st, conn, ch, 7755, 337, "finish");
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 337).unwrap().state, "completed");
            assert_eq!(item_count(&rt, ch, 3865), 1, "Q337 must award Portal Stone (3865)");
        }

        // 3. Q348 An Arrogant Search (money branch -> 9 Blooded Fabrics via real combat hits)
        //    + Q234 live Baium attack through `combat::apply_damage_to_npc` on real spawned Baium (12372).
        {
            let (_d, rt, conn, ch, _obj) = setup_quest_runtime(75);
            // Supply store-bought potions (1539 x1, 1831 x5) required by Hanellin's recipe step.
            {
                let mut db = rt.store.lock().unwrap();
                for (iid, qty) in [(1539u32, 1i64), (1831u32, 5i64)] {
                    let wire = rt.world_data.item_wire.get(&iid).unwrap().clone();
                    db.add_item(ch, AddItemSpec {
                        self_id: iid, name: wire.name, amount: qty, enchant: 0, slot: wire.slot as i32, stackable: wire.stackable,
                    }).unwrap();
                }
            }
            let mut st = rt.state.lock().unwrap();
            register_player(&mut st, conn, ch);
            populate_world(&rt, &mut st);
            talk_real(&rt, &mut st, conn, ch, 7864, 348, "start");
            kill_until_drop(&rt, &mut st, ch, 657, 4287, 1);
            talk_real(&rt, &mut st, conn, ch, 7864, 348, "take_letters");
            talk_real(&rt, &mut st, conn, ch, 8001, 348, "claudia_ack");
            talk_real(&rt, &mut st, conn, ch, 7978, 348, "spawn_elberoth");
            let elb_oid = find_npc(&st, ch, Some(348), 5182);
            kill_real(&rt, &mut st, ch, elb_oid);
            talk_real(&rt, &mut st, conn, ch, 7978, 348, "open_ark_2");
            talk_real(&rt, &mut st, conn, ch, 7645, 348, "martien_ack");
            talk_real(&rt, &mut st, conn, ch, 7979, 348, "spawn_shadowfang");
            let sf_oid = find_npc(&st, ch, Some(348), 5183);
            kill_real(&rt, &mut st, ch, sf_oid);
            talk_real(&rt, &mut st, conn, ch, 7979, 348, "open_ark_3");
            talk_real(&rt, &mut st, conn, ch, 7144, 348, "harne_ack");
            talk_real(&rt, &mut st, conn, ch, 7980, 348, "spawn_angel_killer");
            let ak_oid = find_npc(&st, ch, Some(348), 5184);
            kill_real(&rt, &mut st, ch, ak_oid);
            talk_real(&rt, &mut st, conn, ch, 7980, 348, "take_key_1");
            talk_real(&rt, &mut st, conn, ch, 7977, 348, "open_ark_1");
            talk_real(&rt, &mut st, conn, ch, 7864, 348, "deliver_relics");
            talk_real(&rt, &mut st, conn, ch, 7864, 348, "branch_money");
            let plat_oid = find_any_living_mob(&st, 828).expect("real spawned Platinum Tribe Shaman 828");
            for _ in 0..400 {
                if item_count(&rt, ch, 4295) >= 1 {
                    break;
                }
                hit_real(&rt, &mut st, ch, plat_oid, 1);
            }
            assert_eq!(item_count(&rt, ch, 4295), 1);
            talk_real(&rt, &mut st, conn, ch, 7864, 348, "take_nine_fabrics");
            assert_eq!(item_count(&rt, ch, 4294), 9);
            assert!(item_count(&rt, ch, 57) >= 49_000);
            let angel_oid = find_any_living_mob(&st, 830).expect("real spawned Guardian Angel 830");
            for _ in 0..3000 {
                if item_count(&rt, ch, 4294) == 0 {
                    break;
                }
                hit_real(&rt, &mut st, ch, angel_oid, 1);
            }
            assert_eq!(item_count(&rt, ch, 4295), 9, "all 9 White Fabrics must convert to Blooded Fabric (4295)");
            talk_real(&rt, &mut st, conn, ch, 7864, 348, "finish_money");
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 348).unwrap().state, "created");
            assert_eq!(item_count(&rt, ch, 4295), 9, "Blooded Fabrics must persist after Q348 completion");
            let bonus_ids: &[u32] = &[
                1872, 1874, 1879, 1881, 1887, 1888, 4042, 4104, 4105, 4106, 4107, 4108, 4109,
                4110, 4111, 4112, 4113, 4114, 4115, 4117, 4118, 4119, 4120, 4121,
            ];
            assert!(
                bonus_ids.iter().any(|&id| item_count(&rt, ch, id) > 0),
                "Q348 money branch completion must grant one material/part bonus"
            );

            // Q234 live Baium attack hook routed through `combat::apply_damage_to_npc` on real spawned Baium (12372).
            {
                let mut db = rt.store.lock().unwrap();
                let mut vars = BTreeMap::new();
                vars.insert("cond".to_string(), "8".to_string());
                let _ = db.apply_quest_step(ch, 234, "created", &BTreeMap::new(), "started", &vars, &[], &[], 0, 0, None, 78).unwrap();
                let wire = rt.world_data.item_wire.get(&4665).unwrap().clone();
                db.add_item(ch, AddItemSpec {
                    self_id: 4665, name: wire.name, amount: 1, enchant: 0, slot: wire.slot as i32, stackable: wire.stackable,
                }).unwrap();
            }
            st.sessions.get_mut(&conn).unwrap().quest_states_loaded = false;
            let baium_oid = find_any_living_mob(&st, 12372).expect("real spawned Baium 12372");
            hit_real(&rt, &mut st, ch, baium_oid, 50);
            assert_eq!(item_count(&rt, ch, 4665), 0);
            assert_eq!(item_count(&rt, ch, 4673), 1, "attacking real Baium (12372) must yield Red Pipette Knife (4673)");
        }
    }

    #[test]
    fn tutorial_and_fishing_quests_end_to_end_live_db() {
        let item_count = |rt: &GameRuntime, char_id: i64, self_id: u32| -> i64 {
            rt.store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|it| it.self_id == self_id)
                .map(|it| it.amount)
                .sum()
        };
        let char_exp_sp = |rt: &GameRuntime, char_id: i64| -> (i64, i64) {
            let db = rt.store.lock().unwrap();
            let ch = db.character_by_id(char_id).unwrap();
            (ch.exp, ch.sp)
        };
        let last_html = |cmds: &[OutboundCmd]| -> Option<String> {
            cmds.iter().rev().find_map(|c| {
                let OutboundCmd::Send(_, bytes) = c else {
                    return None;
                };
                let body = bytes.get(2..)?;
                if body.first() != Some(&0x0f) || body.len() < 7 {
                    return None;
                }
                let raw = &body[5..];
                let mut u16s = Vec::with_capacity(raw.len() / 2);
                for chunk in raw.chunks_exact(2) {
                    let w = u16::from_le_bytes([chunk[0], chunk[1]]);
                    if w == 0 {
                        break;
                    }
                    u16s.push(w);
                }
                String::from_utf16(&u16s).ok()
            })
        };
        let register_player = |st: &mut WorldState, conn: u64, ch: i64| {
            st.char_to_conn.insert(ch, conn);
            let _ = st.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
                entity_id: ch as u32,
                flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_REAL_PLAYER,
                hp: 5000.0,
                max_hp: 5000.0,
                mp: 1000.0,
                max_mp: 1000.0,
                cp: 1000.0,
                max_cp: 1000.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
            st.aoi_grid.upsert(ch as u32, 0.0, 0.0);
        };
        let populate_world = |rt: &GameRuntime, st: &mut WorldState| {
            let count = super::npc_world::spawn_initial_npcs_for_period(
                &rt.world_data,
                &mut st.npc_world,
                &mut st.hot_world,
                &mut st.aoi_grid,
                false,
            );
            assert!(count > 1000, "expected full world NPC spawns loaded, got {count}");
            st.npc_world.rng = l2_hot_combat_core::CombatRng::new(0xC402_A200_0001);
        };
        let find_npc = |st: &WorldState, template_id: u32| -> u32 {
            st.npc_world
                .npcs
                .iter()
                .find_map(|(&nid, n)| (n.template.self_id == template_id && !n.dead).then_some(nid))
                .unwrap_or_else(|| panic!("no living spawned world NPC/mob for template {template_id}"))
        };
        let npc_dist = |st: &WorldState, a_tpl: u32, b_tpl: u32| -> f32 {
            let a = st.hot_world.get_entity(find_npc(st, a_tpl)).unwrap();
            let b = st.hot_world.get_entity(find_npc(st, b_tpl)).unwrap();
            (a.x - b.x).hypot(a.y - b.y)
        };
        let find_any_living_mob = |st: &WorldState, template_id: u32| -> Option<u32> {
            st.npc_world
                .npcs
                .iter()
                .find_map(|(&nid, n)| (n.template.self_id == template_id && !n.dead).then_some(nid))
        };
        // Follow real player flow: on_npc_talk -> decode 0x0f -> follow `<npc>-quest` ->
        // follow `quest <qid> show_quest` from menu -> verify exact event link -> click it.
        let open_quest_menu = |rt: &GameRuntime, st: &mut WorldState, conn: u64, ch: i64, npc_template: u32| -> String {
            let npc_obj = find_npc(st, npc_template);
            let nsnap = st.hot_world.get_entity(npc_obj).expect("npc entity snapshot");
            let _ = st.hot_world.set_position(ch as u32, nsnap.x + 10.0, nsnap.y, nsnap.z);
            let mut out = Vec::new();
            super::npc_dialog::on_npc_talk(&rt.world_data, &rt.store, st, conn, npc_obj, &mut out);
            let mut html = last_html(&out).expect("on_npc_talk must send NpcHtmlMessage (0x0f)");
            let quest_btn = format!("bypass -h html {npc_template}-quest");
            if html.contains(&quest_btn) {
                out.clear();
                rt.on_html_link(st, conn, &format!("html {npc_template}-quest"), &mut out);
                if let Some(next) = last_html(&out) {
                    html = next;
                }
            } else {
                // Non-core-service NPCs with a started quest route directly to QuestDirect.
                assert!(
                    html.contains("bypass -h quest "),
                    "NPC {npc_template} greeting HTML must expose {quest_btn} or direct quest dialog, got: {html}"
                );
            }
            html
        };
        let talk_real = |rt: &GameRuntime, st: &mut WorldState, conn: u64, ch: i64, npc_template: u32, qid: i32, ev: &str| -> String {
            let mut html = open_quest_menu(rt, st, conn, ch, npc_template);
            let action_link = format!("bypass -h quest {qid} {ev}");
            let show_link = format!("bypass -h quest {qid} show_quest");
            if html.contains("Available quests:") {
                assert!(
                    html.contains(&show_link),
                    "NPC {npc_template} quest menu must contain {show_link}, got: {html}"
                );
                assert!(
                    !html.contains(&format!("bypass -h quest {qid} start")),
                    "Available quests menu must route via show_quest instead of blind start: {html}"
                );
                let mut out = Vec::new();
                rt.on_html_link(st, conn, &format!("quest {qid} show_quest"), &mut out);
                html = last_html(&out).expect("show_quest must render briefing HTML");
            } else if !html.contains(&action_link) && html.contains(&show_link) {
                let mut out = Vec::new();
                rt.on_html_link(st, conn, &format!("quest {qid} show_quest"), &mut out);
                html = last_html(&out).expect("Other quests show_quest must render briefing HTML");
            }
            assert!(
                html.contains(&action_link),
                "Q{qid} dialog at NPC {npc_template} must render {action_link}, got: {html}"
            );
            let mut out = Vec::new();
            rt.on_html_link(st, conn, &format!("quest {qid} {ev}"), &mut out);
            last_html(&out).unwrap_or_default()
        };
        let kill_real = |rt: &GameRuntime, st: &mut WorldState, ch: i64, npc_obj: u32| {
            let hp = st.hot_world.get_entity(npc_obj).expect("mob snapshot").hp;
            let dmg = (hp.ceil() as i32).max(1) + 1000;
            let now_ms = st.wall_clock.now_ms();
            let mut out = Vec::new();
            super::combat::apply_damage_to_npc(
                st,
                ch as u32,
                npc_obj,
                dmg,
                now_ms,
                &mut out,
                Some((&rt.world_data, &rt.store)),
                false,
                None,
                None,
            );
        };
        let respawn_mob = |st: &mut WorldState, mob_tpl: u32| -> bool {
            let Some(due_ms) = st
                .npc_world
                .pending_respawns
                .iter()
                .filter(|r| r.0.blueprint.template.self_id == mob_tpl)
                .map(|r| r.0.at_ms)
                .min()
            else {
                return false;
            };
            let now_ms = due_ms.max(st.wall_clock.now_ms());
            let aoi = st.npc_world.aoi_radius;
            let show = st.npc_world.show_monster_level;
            let mut out = Vec::new();
            super::npc_world::tick_npc_lifecycle(st, now_ms, aoi, show, &mut out);
            true
        };
        let kill_until_drop = |rt: &GameRuntime, st: &mut WorldState, ch: i64, mob_tpl: u32, item_id: u32, want: i64| {
            let mut killed = 0usize;
            for _ in 0..600 {
                if item_count(rt, ch, item_id) >= want {
                    return;
                }
                let oid = match find_any_living_mob(st, mob_tpl) {
                    Some(oid) => oid,
                    None => {
                        if !respawn_mob(st, mob_tpl) {
                            break;
                        }
                        let Some(oid) = find_any_living_mob(st, mob_tpl) else {
                            break;
                        };
                        oid
                    }
                };
                kill_real(rt, st, ch, oid);
                killed += 1;
            }
            assert!(
                item_count(rt, ch, item_id) >= want,
                "expected item {item_id} >= {want} from mob {mob_tpl} after {killed} real kills"
            );
        };
        let find_peaceful_fish_seed = |fish_lvl: i32| -> u64 {
            for seed in 1u64..1000 {
                let mut rng = l2_hot_combat_core::CombatRng::new(seed);
                let _ = rng.next_f64(); // pump/reel rng
                let ambush_roll = rng.next_f64();
                if l2_items_core::fishing::roll_fishing_monster_spawn(fish_lvl, ambush_roll).is_none() {
                    return seed;
                }
            }
            panic!("could not find non-ambush fishing seed");
        };
        let catch_chest_via_fishing = |rt: &GameRuntime, st: &mut WorldState, conn: u64, ch: i64, lure_id: u32, fish_lvl: i32| {
            let wz = rt.world_data.water_zones[0];
            let (wx, wy, wz_z) = (
                ((wz.min_x + wz.max_x) / 2) as f32,
                ((wz.min_y + wz.max_y) / 2) as f32,
                ((wz.min_z + wz.max_z) / 2) as f32,
            );
            let _ = st.hot_world.set_position(ch as u32, wx, wy, wz_z);
            {
                let sess = st.sessions.get_mut(&conn).unwrap();
                sess.known_skills.insert(l2_items_core::fishing::SKILL_FISHING, (fish_lvl, false));
                sess.known_skills.insert(l2_items_core::fishing::SKILL_PUMPING, (1, false));
                sess.equipped_lure_item_id = Some(lure_id as i32);
            }
            let now_ms = st.wall_clock.now_ms();
            let mut out = Vec::new();
            assert!(super::fishing::handle_fishing_skill(
                &rt.world_data,
                &rt.store,
                st,
                conn,
                l2_items_core::fishing::SKILL_FISHING,
                &mut out,
            ));
            {
                let active = st.sessions.get_mut(&conn).unwrap().fishing.as_mut().expect("cast must open ActiveFishingSession");
                assert_eq!(active.lure_item_id, lure_id, "ActiveFishingSession must retain cast lure_item_id");
                active.fight.phase = l2_items_core::fishing::FishingPhase::Fighting;
                active.fight.behavior = l2_items_core::fishing::FishBehavior::Resting;
                active.fight.hp = 1;
            }
            let active_fish_lvl = st.sessions[&conn].fishing.as_ref().unwrap().fight.fish_level;
            st.npc_world.rng = l2_hot_combat_core::CombatRng::new(find_peaceful_fish_seed(active_fish_lvl));
            out.clear();
            assert!(super::fishing::handle_fight_action(
                &rt.world_data,
                &rt.store,
                st,
                conn,
                l2_items_core::fishing::SKILL_PUMPING,
                1,
                now_ms,
                &mut out,
            ));
        };

        // 1. All 4 Special Bait -> Bait Chest pairs (Q50/27, Q51/28, Q52/29, Q53/30)
        //    with Fisher can_talk gating, REAL fishing.rs chest catches (zero give_item chest seeding),
        //    and abort preservation check for unopened chest 7614.
        let (_df_low, rtf_low, connf_low, chf_low, _) = setup_quest_runtime(26);
        {
            let mut st = rtf_low.state.lock().unwrap();
            register_player(&mut st, connf_low, chf_low);
            populate_world(&rtf_low, &mut st);
            let menu = open_quest_menu(&rtf_low, &mut st, connf_low, chf_low, 8570);
            assert!(!menu.contains("quest 50 "), "Lv26 must not see Q50 in Lanosco's quest menu: {menu}");
            assert!(!menu.contains("quest 27 "), "Lv26 must not see Q27 in Lanosco's quest menu: {menu}");
        }
        let (_df, rtf, connf, chf, _) = setup_quest_runtime(60);
        {
            let mut db = rtf.store.lock().unwrap();
            let created = db
                .add_item(
                    chf,
                    AddItemSpec {
                        self_id: 6530,
                        name: "Albatross Rod".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 7,
                        stackable: false,
                    },
                )
                .unwrap();
            db.set_item_equip_state(chf, created[0].id, true, 7).unwrap();
            drop(db);

            let mut st = rtf.state.lock().unwrap();
            if let Some(a) = st.sessions.get_mut(&connf).and_then(|s| s.actor.as_mut()) {
                a.paperdoll[7] = PaperdollSlot {
                    id: 900_001,
                    self_id: 6530,
                    enchant: 0,
                };
            }
            register_player(&mut st, connf, chf);
            populate_world(&rtf, &mut st);

            // Q27..Q30 must NOT appear in Fisher menus before Q50..Q53 are completed.
            for (chest_q, fisher_tpl) in [(27, 8570u32), (28, 8572), (29, 8574), (30, 8577)] {
                let menu = open_quest_menu(&rtf, &mut st, connf, chf, fisher_tpl);
                assert!(
                    !menu.contains(&format!("quest {chest_q} ")),
                    "Q{chest_q} must be hidden before special bait prereq, got: {menu}"
                );
            }

            for (bait_q, chest_q, fisher_tpl, recipient_tpl, mob_tpl, drop_id, lure_id, chest_id, inner_id, reward_id) in [
                (50, 27, 8570u32, 8434u32, 1026u32, 7621u32, 7610u32, 7614u32, 7625u32, 880u32),
                (51, 28, 8572u32, 8442u32, 552u32, 7622u32, 7611u32, 7615u32, 7626u32, 881u32),
                (52, 29, 8574u32, 7909u32, 573u32, 7623u32, 7612u32, 7616u32, 7627u32, 2455u32),
                (53, 30, 8577u32, 7629u32, 670u32, 7624u32, 7613u32, 7617u32, 7628u32, 916u32),
            ] {
                talk_real(&rtf, &mut st, connf, chf, fisher_tpl, bait_q, "start");
                kill_until_drop(&rtf, &mut st, chf, mob_tpl, drop_id, 100);
                talk_real(&rtf, &mut st, connf, chf, fisher_tpl, bait_q, "finish");
                assert_eq!(quest_record(&st.sessions[&connf].quest_states, bait_q).unwrap().state, "completed");
                assert_eq!(item_count(&rtf, chf, drop_id), 0);
                assert_eq!(item_count(&rtf, chf, lure_id), 4, "Q{bait_q} must award 4 lures");

                talk_real(&rtf, &mut st, connf, chf, fisher_tpl, chest_q, "start");
                catch_chest_via_fishing(&rtf, &mut st, connf, chf, lure_id, 16);
                assert_eq!(item_count(&rtf, chf, lure_id), 3, "casting special lure {lure_id} must consume 1 lure");
                assert_eq!(item_count(&rtf, chf, chest_id), 1, "fishing with lure {lure_id} must catch chest {chest_id}");

                // Abort check on Q27: aborting must preserve the unopened chest 7614.
                if chest_q == 27 {
                    let mut out = Vec::new();
                    rtf.on_quest_abort(&mut st, connf, chest_q, &mut out);
                    assert_eq!(item_count(&rtf, chf, chest_id), 1, "aborting Q27 must preserve unopened chest 7614");
                    talk_real(&rtf, &mut st, connf, chf, fisher_tpl, chest_q, "start");
                }

                talk_real(&rtf, &mut st, connf, chf, fisher_tpl, chest_q, "open_chest");
                assert_eq!(item_count(&rtf, chf, chest_id), 0);
                assert_eq!(item_count(&rtf, chf, inner_id), 1);
                talk_real(&rtf, &mut st, connf, chf, recipient_tpl, chest_q, "finish");
                assert_eq!(quest_record(&st.sessions[&connf].quest_states, chest_q).unwrap().state, "completed");
                assert_eq!(item_count(&rtf, chf, inner_id), 0);
                assert_eq!(item_count(&rtf, chf, reward_id), 1, "Q{chest_q} must award item {reward_id}");
            }
        }

        // 2. Tutorial NPC village-proximity assertions + Human Fighter Q201/Q207/Q208/Q255 +
        //    Elf Q203, Dark Elf Q204, Orc Q205 (0 items/EXP/SP), Dwarf Q206 end-to-end.
        let (_dt, rtt, connt, cht, _) = setup_quest_runtime(1);
        let (exp0, sp0) = char_exp_sp(&rtt, cht);
        {
            let mut st = rtt.state.lock().unwrap();
            register_player(&mut st, connt, cht);
            populate_world(&rtt, &mut st);

            // Verify every race's Helper and Guide are actually spawned in that race's village.
            assert!(npc_dist(&st, 7009, 7008) < 200.0, "Human F helper 7009 must be beside Roien 7008");
            assert!(npc_dist(&st, 7019, 7017) < 200.0, "Human M helper 7019 must be beside Gallint 7017");
            assert!(npc_dist(&st, 7400, 7370) < 200.0, "Elf helper 7400 must be beside Nerupa 7370");
            assert!(npc_dist(&st, 7131, 7129) < 200.0, "Dark Elf helper 7131 must be beside Mitraell 7129");
            assert!(npc_dist(&st, 7575, 7565) < 12_000.0, "Orc helper 7575 must be in Orc Village near Kakai 7565");
            assert!(npc_dist(&st, 7602, 7565) < 3_000.0, "Orc guide 7602 (Tanai) must be near Kakai 7565");
            assert!(npc_dist(&st, 7530, 7528) < 200.0, "Dwarf helper 7530 must be beside Laferon 7528");
            assert!(npc_dist(&st, 7601, 7528) < 10_000.0, "Dwarf guide 7601 (Gullin) must be near Laferon 7528");

            // Q208 clicked via real Quest menu at Lv 1 shows level-6 refusal without claim link.
            let menu_g = open_quest_menu(&rtt, &mut st, connt, cht, 7598);
            let h208 = if menu_g.contains("Available quests:") {
                assert!(menu_g.contains("bypass -h quest 208 show_quest"));
                let mut out_208 = Vec::new();
                rtt.on_html_link(&mut st, connt, "quest 208 show_quest", &mut out_208);
                last_html(&out_208).unwrap()
            } else {
                menu_g
            };
            assert!(
                h208.contains("level 6") && !h208.contains("bypass -h quest 208 claim"),
                "Lv1 Q208 must refuse without offering claim: {h208}"
            );
            assert!(quest_record(&st.sessions[&connt].quest_states, 208).is_none());

            // Q201 full loop with real Gremlin (5198) kill & exact EXP/SP assertion
            talk_real(&rtt, &mut st, connt, cht, 7009, 201, "start");
            kill_until_drop(&rtt, &mut st, cht, 5198, 6353, 1);

            // Start Q255 too while holding 6353, then abort Q255 and confirm 6353 is NOT wiped!
            talk_real(&rtt, &mut st, connt, cht, 7009, 255, "start");
            assert_eq!(item_count(&rtt, cht, 6353), 1);
            let mut abort_out = Vec::new();
            rtt.on_quest_abort(&mut st, connt, 255, &mut abort_out);
            assert_eq!(item_count(&rtt, cht, 6353), 1, "aborting Q255 must preserve shared Blue Gemstone 6353");

            talk_real(&rtt, &mut st, connt, cht, 7009, 201, "deliver_gem");
            assert_eq!(item_count(&rtt, cht, 1067), 1);
            talk_real(&rtt, &mut st, connt, cht, 7008, 201, "finish");
            assert_eq!(quest_record(&st.sessions[&connt].quest_states, 201).unwrap().state, "completed");
            assert_eq!(item_count(&rtt, cht, 5789), 200);
            let (exp1, sp1) = char_exp_sp(&rtt, cht);
            assert!(exp1 >= exp0 + 100 && sp1 >= sp0 + 50, "Q201 must award >= 100 EXP and 50 SP (including Gremlin kill EXP)");
            let (exp_after_201, sp_after_201) = (exp1, sp1);

            // Q207 clicked via real Quest menu (show_quest -> briefing -> claim)
            talk_real(&rtt, &mut st, connt, cht, 7009, 207, "claim");
            assert_eq!(quest_record(&st.sessions[&connt].quest_states, 207).unwrap().state, "completed");
            assert_eq!(item_count(&rtt, cht, 5588), 1);
            assert_eq!(char_exp_sp(&rtt, cht), (exp_after_201, sp_after_201), "Q207 must award 0 EXP/SP");

            // Q255 unified tutorial full loop with real Gremlin (5198) kill & exact elder EXP/SP delta
            talk_real(&rtt, &mut st, connt, cht, 7009, 255, "start");
            kill_until_drop(&rtt, &mut st, cht, 5198, 6353, 1);
            talk_real(&rtt, &mut st, connt, cht, 7009, 255, "deliver_gem");
            let (exp_pre_elder, sp_pre_elder) = char_exp_sp(&rtt, cht);
            talk_real(&rtt, &mut st, connt, cht, 7008, 255, "elder_turnin");
            let (exp_post_elder, sp_post_elder) = char_exp_sp(&rtt, cht);
            assert_eq!(exp_post_elder - exp_pre_elder, 100, "Q255 elder_turnin must award exact 100 EXP");
            assert_eq!(sp_post_elder - sp_pre_elder, 50, "Q255 elder_turnin must award exact 50 SP");
            assert_eq!(item_count(&rtt, cht, 1060), 100);
            talk_real(&rtt, &mut st, connt, cht, 7598, 255, "finish");
            assert_eq!(quest_record(&st.sessions[&connt].quest_states, 255).unwrap().state, "completed");
        }

        // Q208 positive control via real Quest menu at Lv 6 (exact 0 EXP/SP, 200 Soulshots)
        let (_dt6, rtt6, connt6, cht6, _) = setup_quest_runtime(6);
        {
            let (e0, s0) = char_exp_sp(&rtt6, cht6);
            let mut st = rtt6.state.lock().unwrap();
            register_player(&mut st, connt6, cht6);
            populate_world(&rtt6, &mut st);
            talk_real(&rtt6, &mut st, connt6, cht6, 7598, 208, "claim");
            assert_eq!(quest_record(&st.sessions[&connt6].quest_states, 208).unwrap().state, "completed");
            assert_eq!(item_count(&rtt6, cht6, 5789), 200);
            assert_eq!(char_exp_sp(&rtt6, cht6), (e0, s0));
        }

        // Q203 (Elf), Q204 (Dark Elf), Q205 (Orc), Q206 (Dwarf) race routing through corrected NPC IDs
        for (race, class_id, qid, helper, elder, guide, token, expect_shot, expect_exp, expect_sp) in [
            (1, 18, 203, 7400u32, 7370u32, 7599u32, Some(1069u32), Some((5789u32, 200i64)), 100i64, 50i64),
            (2, 38, 204, 7131u32, 7129u32, 7600u32, Some(1070u32), Some((5790u32, 100i64)), 100i64, 50i64),
            (3, 44, 205, 7575u32, 7565u32, 7602u32, None, None, 0i64, 0i64),
            (4, 53, 206, 7530u32, 7528u32, 7601u32, Some(1498u32), Some((5789u32, 200i64)), 100i64, 50i64),
        ] {
            let (_dr, rtr, connr, chr, _) = setup_quest_runtime(1);
            {
                let mut db = rtr.store.lock().unwrap();
                db.update_class_and_vitals(chr, class_id, 200.0, 200.0, 100.0, 100.0).unwrap();
                db.conn_execute_for_test(&format!("UPDATE characters SET race = {race} WHERE id = {chr}"));
            }
            let (e0, s0) = char_exp_sp(&rtr, chr);
            let mut st = rtr.state.lock().unwrap();
            if let Some(a) = st.sessions.get_mut(&connr).and_then(|s| s.actor.as_mut()) {
                a.class_id = class_id;
            }
            register_player(&mut st, connr, chr);
            populate_world(&rtr, &mut st);
            talk_real(&rtr, &mut st, connr, chr, helper, qid, "start");
            if let Some(tok) = token {
                assert_eq!(item_count(&rtr, chr, tok), 1, "Q{qid} must grant token {tok}");
            } else {
                talk_real(&rtr, &mut st, connr, chr, guide, qid, "guide_ack");
            }
            talk_real(&rtr, &mut st, connr, chr, elder, qid, "finish");
            assert_eq!(quest_record(&st.sessions[&connr].quest_states, qid).unwrap().state, "completed");
            if let Some((sid, qty)) = expect_shot {
                assert_eq!(item_count(&rtr, chr, sid), qty, "Q{qid} shot reward mismatch");
            }
            let (e1, s1) = char_exp_sp(&rtr, chr);
            assert_eq!((e1 - e0, s1 - s0), (expect_exp, expect_sp), "Q{qid} EXP/SP delta mismatch");
        }
    }

    #[test]
    fn endgame_quests_live_db() {
        let item_count = |rt: &GameRuntime, char_id: i64, self_id: u32| -> i64 {
            rt.store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|it| it.self_id == self_id)
                .map(|it| it.amount)
                .sum()
        };
        let last_html = |cmds: &[OutboundCmd]| -> Option<String> {
            cmds.iter().rev().find_map(|c| {
                let OutboundCmd::Send(_, bytes) = c else {
                    return None;
                };
                let body = bytes.get(2..)?;
                if body.first() != Some(&0x0f) || body.len() < 7 {
                    return None;
                }
                let raw = &body[5..];
                let mut u16s = Vec::with_capacity(raw.len() / 2);
                for chunk in raw.chunks_exact(2) {
                    let w = u16::from_le_bytes([chunk[0], chunk[1]]);
                    if w == 0 {
                        break;
                    }
                    u16s.push(w);
                }
                String::from_utf16(&u16s).ok()
            })
        };
        let register_player = |st: &mut WorldState, conn: u64, ch: i64| {
            st.char_to_conn.insert(ch, conn);
            let _ = st.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
                entity_id: ch as u32,
                flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_REAL_PLAYER,
                hp: 5000.0,
                max_hp: 5000.0,
                mp: 1000.0,
                max_mp: 1000.0,
                cp: 1000.0,
                max_cp: 1000.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
            st.aoi_grid.upsert(ch as u32, 0.0, 0.0);
        };
        let populate_world = |rt: &GameRuntime, st: &mut WorldState| {
            let count = super::npc_world::spawn_initial_npcs_for_period(
                &rt.world_data,
                &mut st.npc_world,
                &mut st.hot_world,
                &mut st.aoi_grid,
                false,
            );
            assert!(count > 1000, "expected full world NPC spawns loaded, got {count}");
            st.npc_world.rng = l2_hot_combat_core::CombatRng::new(0xC402_A300_0001);
        };
        let find_npc = |st: &WorldState, template_id: u32| -> u32 {
            st.npc_world
                .npcs
                .iter()
                .find_map(|(&nid, n)| (n.template.self_id == template_id && !n.dead).then_some(nid))
                .unwrap_or_else(|| panic!("expected spawned live NPC template {template_id}"))
        };
        let find_any_living_mob = |st: &WorldState, template_id: u32| -> Option<u32> {
            st.npc_world
                .npcs
                .iter()
                .find_map(|(&nid, n)| (n.template.self_id == template_id && !n.dead).then_some(nid))
        };
        let open_quest_menu = |rt: &GameRuntime, st: &mut WorldState, conn: u64, ch: i64, npc_template: u32| -> String {
            let npc_obj = find_npc(st, npc_template);
            let nsnap = st.hot_world.get_entity(npc_obj).expect("npc entity snapshot");
            let _ = st.hot_world.set_position(ch as u32, nsnap.x + 10.0, nsnap.y, nsnap.z);
            let mut out = Vec::new();
            super::npc_dialog::on_npc_talk(&rt.world_data, &rt.store, st, conn, npc_obj, &mut out);
            let mut html = last_html(&out).expect("on_npc_talk must send NpcHtmlMessage (0x0f)");
            let quest_btn = format!("bypass -h html {npc_template}-quest");
            if html.contains(&quest_btn) {
                out.clear();
                rt.on_html_link(st, conn, &format!("html {npc_template}-quest"), &mut out);
                if let Some(next) = last_html(&out) {
                    html = next;
                }
            } else {
                assert!(
                    html.contains("bypass -h quest "),
                    "NPC {npc_template} greeting HTML must expose {quest_btn} or direct quest dialog, got: {html}"
                );
            }
            html
        };
        let talk_real = |rt: &GameRuntime, st: &mut WorldState, conn: u64, ch: i64, npc_template: u32, qid: i32, ev: &str| -> String {
            let mut html = open_quest_menu(rt, st, conn, ch, npc_template);
            let action_link = format!("bypass -h quest {qid} {ev}");
            let show_link = format!("bypass -h quest {qid} show_quest");
            if html.contains("Available quests:") || (!html.contains(&action_link) && html.contains(&show_link)) {
                assert!(
                    html.contains(&show_link),
                    "NPC {npc_template} quest menu must contain {show_link}, got: {html}"
                );
                let mut out = Vec::new();
                rt.on_html_link(st, conn, &format!("quest {qid} show_quest"), &mut out);
                html = last_html(&out).expect("show_quest must render briefing HTML");
            }
            assert!(
                html.contains(&action_link),
                "Q{qid} dialog at NPC {npc_template} must render {action_link}, got: {html}"
            );
            let mut out = Vec::new();
            rt.on_html_link(st, conn, &format!("quest {qid} {ev}"), &mut out);
            last_html(&out).unwrap_or_default()
        };
        let kill_real = |rt: &GameRuntime, st: &mut WorldState, ch: i64, npc_obj: u32| {
            let hp = st.hot_world.get_entity(npc_obj).expect("mob snapshot").hp;
            let dmg = (hp.ceil() as i32).max(1) + 1000;
            let now_ms = st.wall_clock.now_ms();
            let mut out = Vec::new();
            super::combat::apply_damage_to_npc(
                st,
                ch as u32,
                npc_obj,
                dmg,
                now_ms,
                &mut out,
                Some((&rt.world_data, &rt.store)),
                false,
                None,
                None,
            );
        };
        let respawn_mob = |st: &mut WorldState, mob_tpl: u32| -> bool {
            let Some(due_ms) = st
                .npc_world
                .pending_respawns
                .iter()
                .filter(|r| r.0.blueprint.template.self_id == mob_tpl)
                .map(|r| r.0.at_ms)
                .min()
            else {
                return false;
            };
            let now_ms = due_ms.max(st.wall_clock.now_ms());
            let aoi = st.npc_world.aoi_radius;
            let show = st.npc_world.show_monster_level;
            let mut out = Vec::new();
            super::npc_world::tick_npc_lifecycle(st, now_ms, aoi, show, &mut out);
            true
        };
        let kill_until_drop = |rt: &GameRuntime, st: &mut WorldState, ch: i64, mob_tpl: u32, item_id: u32, want: i64| {
            let mut killed = 0usize;
            for _ in 0..800 {
                if item_count(rt, ch, item_id) >= want {
                    return;
                }
                let oid = match find_any_living_mob(st, mob_tpl) {
                    Some(oid) => oid,
                    None => {
                        if !respawn_mob(st, mob_tpl) {
                            break;
                        }
                        let Some(oid) = find_any_living_mob(st, mob_tpl) else {
                            break;
                        };
                        oid
                    }
                };
                kill_real(rt, st, ch, oid);
                killed += 1;
            }
            assert!(
                item_count(rt, ch, item_id) >= want,
                "expected item {item_id} >= {want} from mob {mob_tpl} after {killed} real kills"
            );
        };

        // 1. Q504 clan-leader Lv4+ eligibility gate + full live run via spawned Messenger (12561).
        {
            let (_d, rt, conn, ch, _) = setup_quest_runtime(60);
            let mut st = rt.state.lock().unwrap();
            register_player(&mut st, conn, ch);
            populate_world(&rt, &mut st);
            assert_eq!(check_clan_quest_eligibility(&rt.store, ch, 504), Err("no_clan"));
            assert!(
                !open_quest_menu(&rt, &mut st, conn, ch, 12561).contains("quest 504 "),
                "clanless player must not see Q504 in Messenger 12561 quest menu"
            );
            let clan = rt.store.lock().unwrap().create_clan("BanditTest", ch).unwrap();
            assert_eq!(
                check_clan_quest_eligibility(&rt.store, ch, 504),
                Err("clan_level_too_low")
            );
            assert!(
                !open_quest_menu(&rt, &mut st, conn, ch, 12561).contains("quest 504 "),
                "Lv0 clan leader must not see Q504 in Messenger 12561 quest menu"
            );
            rt.store
                .lock()
                .unwrap()
                .conn_execute_for_test(&format!("UPDATE clans SET level = 4 WHERE id = {}", clan.id));
            assert_eq!(check_clan_quest_eligibility(&rt.store, ch, 504), Ok(()));
            talk_real(&rt, &mut st, conn, ch, 12561, 504, "start");
            assert_eq!(item_count(&rt, ch, 4333), 1, "Q504 start must grant Contest Certificate 4333");
            kill_until_drop(&rt, &mut st, ch, 570, 4332, 30);
            talk_real(&rt, &mut st, conn, ch, 12561, 504, "finish");
            assert_eq!(item_count(&rt, ch, 4332), 0);
            assert_eq!(item_count(&rt, ch, 5009), 1, "Q504 finish must grant Trophy of Alliance 5009");

            // Abort preserves Trophy of Alliance (5009), and a former leader can still `quit`.
            let mut out = Vec::new();
            rt.on_quest_abort(&mut st, conn, 504, &mut out);
            assert_eq!(item_count(&rt, ch, 5009), 1, "aborting Q504 must preserve Trophy 5009");
            // Restart Q504 legitimately without Trophy 5009, then demote clan level to 1 and quit via real NPC HTML dialog.
            let _ = rt.store.lock().unwrap().consume_item_atomic(ch, 5009, 1);
            talk_real(&rt, &mut st, conn, ch, 12561, 504, "start");
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 504).unwrap().state, "started");
            rt.store
                .lock()
                .unwrap()
                .conn_execute_for_test(&format!("UPDATE clans SET level = 1 WHERE id = {}", clan.id));
            talk_real(&rt, &mut st, conn, ch, 12561, 504, "quit");
            assert!(
                quest_record(&st.sessions[&conn].quest_states, 504).is_none_or(|r| r.state != "started"),
                "former leader must still be able to quit a started Q504 via live NPC dialog"
            );
        }

        // 1b. Q505 (real Festival 5901 credit + non-destructive quit) and Q507 (real priest travel -> return).
        {
            let (_d, rt, conn, ch, _) = setup_quest_runtime(30);
            let (blue_req, _, _) = l2_siege_core::seven_signs::festival_stone_counts(0).unwrap();
            rt.store
                .lock()
                .unwrap()
                .add_item(
                    ch,
                    AddItemSpec {
                        self_id: l2_siege_core::seven_signs::SEAL_STONE_BLUE,
                        name: "Blue Seal Stone".to_owned(),
                        amount: blue_req,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            let mut st = rt.state.lock().unwrap();
            register_player(&mut st, conn, ch);
            st.sim.config.seven_signs.enabled = true;
            st.sim.config.seven_signs.festival_min_players = 1;
            st.sim.config.seven_signs.phase_minutes = 0;
            let now = st.epoch_now_ms();
            st.sim.seven_signs.initialized = true;
            st.sim.seven_signs.db_hydrated = true;
            st.sim.seven_signs.cycle = 1;
            st.sim.seven_signs.start_ms = now - 25 * l2_siege_core::seven_signs::MINUTE_MS;
            st.sim.seven_signs.next_ms = now + 100 * l2_siege_core::seven_signs::MINUTE_MS;
            st.sim.seven_signs.period = super::seven_signs::SSQ_COMPETE;
            st.sim.seven_signs.players.insert(
                ch,
                super::seven_signs::SsqPlayer {
                    side: l2_siege_core::seven_signs::SIDE_DAWN,
                    seal: 1,
                    ..Default::default()
                },
            );
            st.sim.parties.insert_test_party(ch, 0, &[(ch, "EndgameHero")]);
            // Spawn Dawn Novice Festival Guide (8127) and Dawn Priest (8078)
            let guide_oid = 950_001u32;
            let priest_oid = 950_002u32;
            let make_ssq_npc = |st: &mut WorldState, oid: u32, self_id: u32, name: &str, x: f32, y: f32, z: f32| {
                let tmpl = rt
                    .world_data
                    .npc_templates
                    .get(&self_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        let mut t = (**rt.world_data.npc_templates.values().next().unwrap()).clone();
                        t.self_id = self_id;
                        t.name = name.to_owned();
                        Arc::new(t)
                    });
                st.hot_world
                    .upsert_entity(l2_hot_world_core::EntitySpec {
                        entity_id: oid,
                        flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                        hp: 1000.0,
                        max_hp: 1000.0,
                        mp: 100.0,
                        max_mp: 100.0,
                        cp: 0.0,
                        max_cp: 0.0,
                        hp_regen: 1.0,
                        mp_regen: 1.0,
                        cp_regen: 0.0,
                        x,
                        y,
                        z,
                        move_speed: 0.0,
                        aggro_radius: 0.0,
                        aggro_eligible_at_ms: 0,
                        lod_tier: 0,
                    })
                    .unwrap();
                st.npc_world.npcs.insert(
                    oid,
                    super::npc_world::NpcInstance {
                        id: oid,
                        template: tmpl,
                        blueprint: None,
                        head: 0,
                        dead: false,
                        state_run: false,
                        show_summon_animation: false,
                        state_attack: false,
                        combat: None,
                        spoil: None,
                        sown: None,
                        home_x: x as i32,
                        home_y: y as i32,
                        home_z: z as i32,
                    },
                );
            };
            make_ssq_npc(&mut st, guide_oid, 8127, "Festival Guide", -80_000.0, 150_000.0, -3_040.0);
            make_ssq_npc(&mut st, priest_oid, 8078, "Priest of Dawn", -80_555.0, 150_387.0, -3_040.0);
            st.hot_world.set_position(ch as u32, -80_010.0, 150_000.0, -3_040.0);
            st.sessions.get_mut(&conn).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: guide_oid,
                self_id: 8127,
                name: "Festival Guide".to_owned(),
                title: String::new(),
            });
            let mut out = Vec::new();
            super::seven_signs::seven_signs_bypass(
                &rt,
                &mut st,
                conn,
                &["seven-signs", "festival", "register", "6360"],
                &mut out,
            );
            let round_key = format!("{}-0", l2_siege_core::seven_signs::SIDE_DAWN);
            assert!(
                st.sim.seven_signs.festival_rounds.contains_key(round_key.as_str()),
                "festival register failed: {:?}",
                last_html(&out)
            );
            let fest_mob = st.sim.seven_signs.festival_rounds[round_key.as_str()].spawned_npcs[0];
            let fsnap = st.hot_world.get_entity(fest_mob).unwrap();
            st.hot_world.set_position(ch as u32, fsnap.x + 10.0, fsnap.y, fsnap.z);
            kill_real(&rt, &mut st, ch, fest_mob);
            st.hot_world.set_position(ch as u32, -80_010.0, 150_000.0, -3_040.0);
            let earned = item_count(&rt, ch, 5901);
            assert!(earned > 0, "killing real Festival wave mob must award Blood Offerings (5901)");
            // Accept Q505, verify quit does NOT destroy 5901, verify unstarted/dead/busy finish are rejected,
            // then valid submit credits real Festival score and resets Q505 to created!
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "505", "start"], &mut out);
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "505", "quit"], &mut out);
            assert_eq!(item_count(&rt, ch, 5901), earned, "Q505 quit must preserve Festival 5901");
            // Unstarted finish must fail without touching 5901
            out.clear();
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "505", "finish"], &mut out);
            assert_eq!(item_count(&rt, ch, 5901), earned, "unstarted Q505 finish must preserve 5901");
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "505", "start"], &mut out);
            // Dead player finish must fail without touching 5901
            let saved_flags = st.hot_world.get_entity(ch as u32).unwrap().flags;
            let _ = st.hot_world.set_flags(ch as u32, saved_flags & !l2_hot_world_core::FLAG_ALIVE);
            out.clear();
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "505", "finish"], &mut out);
            assert_eq!(item_count(&rt, ch, 5901), earned, "dead player Q505 finish must preserve 5901");
            let _ = st.hot_world.set_flags(ch as u32, saved_flags);
            // Busy (private store) player finish must fail without touching 5901
            if let Some(a) = st.sessions.get_mut(&conn).and_then(|s| s.actor.as_mut()) {
                a.private_store_type = 1;
            }
            out.clear();
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "505", "finish"], &mut out);
            assert_eq!(item_count(&rt, ch, 5901), earned, "busy player Q505 finish must preserve 5901");
            if let Some(a) = st.sessions.get_mut(&conn).and_then(|s| s.actor.as_mut()) {
                a.private_store_type = 0;
            }
            // Valid submit through Q505's real rendered HTML (on_npc_talk -> 8127-quest -> show_quest -> finish)
            // credits real Festival score, resets Q505 to created, and emits QuestList (0x80)!
            let mut q505_html = open_quest_menu(&rt, &mut st, conn, ch, 8127);
            if q505_html.contains("bypass -h quest 505 show_quest") {
                out.clear();
                rt.on_html_link(&mut st, conn, "quest 505 show_quest", &mut out);
                q505_html = last_html(&out).unwrap_or_default();
            }
            assert!(
                q505_html.contains("bypass -h quest 505 finish"),
                "Q505 dialog must expose finish link, got: {q505_html}"
            );
            out.clear();
            rt.on_html_link(&mut st, conn, "quest 505 finish", &mut out);
            assert!(
                out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, bytes) if bytes.get(2) == Some(&0x80))),
                "Q505 finish must emit QuestList (0x80)"
            );
            assert_eq!(item_count(&rt, ch, 5901), 0, "Q505 finish must delegate to Festival submit-score");
            assert_eq!(
                st.sim.seven_signs.festival_rounds[round_key.as_str()].score,
                earned,
                "Q505 finish must credit real Festival score"
            );
            assert_eq!(
                quest_record(&st.sessions[&conn].quest_states, 505).unwrap().state,
                "created",
                "Q505 must reset to created after successful offering submission"
            );
            // Also verify seven-signs festival submit-score resets started Q505 and emits QuestList (0x80).
            let fest_mob_2 = st.sim.seven_signs.festival_rounds[round_key.as_str()].spawned_npcs[1];
            let fsnap2 = st.hot_world.get_entity(fest_mob_2).unwrap();
            st.hot_world.set_position(ch as u32, fsnap2.x + 10.0, fsnap2.y, fsnap2.z);
            kill_real(&rt, &mut st, ch, fest_mob_2);
            st.hot_world.set_position(ch as u32, -80_010.0, 150_000.0, -3_040.0);
            let earned_2 = item_count(&rt, ch, 5901);
            assert!(earned_2 > 0);
            talk_real(&rt, &mut st, conn, ch, 8127, 505, "start");
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 505).unwrap().state, "started");
            out.clear();
            super::seven_signs::seven_signs_bypass(
                &rt,
                &mut st,
                conn,
                &["seven-signs", "festival", "submit-score"],
                &mut out,
            );
            assert!(
                out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, bytes) if bytes.get(2) == Some(&0x80))),
                "seven-signs festival submit-score resetting Q505 must emit QuestList (0x80)"
            );
            assert_eq!(
                quest_record(&st.sessions[&conn].quest_states, 505).unwrap().state,
                "created"
            );
            assert_eq!(item_count(&rt, ch, 5901), 0);
            assert_eq!(
                st.sim.seven_signs.festival_rounds[round_key.as_str()].score,
                earned + earned_2
            );

            // Q507: real priest travel during Seal Validation records exact origin (and emits 0x80),
            // chained second tp preserves original origin, return_village brings player back.
            st.sim.seven_signs.period = super::seven_signs::SSQ_VALIDATE;
            st.sim.seven_signs.winner = l2_siege_core::seven_signs::SIDE_DAWN;
            let dest_price = rt.world_data.seven_signs_catalog.priest_travel_for(8078)[0].price;
            let dest_price_1 = rt.world_data.seven_signs_catalog.priest_travel_for(8078)[1].price;
            rt.store
                .lock()
                .unwrap()
                .add_item(
                    ch,
                    AddItemSpec {
                        self_id: l2_siege_core::seven_signs::ANCIENT_ADENA,
                        name: "Ancient Adena".to_owned(),
                        amount: dest_price + dest_price_1,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            let (orig_x, orig_y, orig_z) = (-80_540.0f32, 150_380.0f32, -3_040.0f32);
            st.hot_world.set_position(ch as u32, orig_x, orig_y, orig_z);
            st.sessions.get_mut(&conn).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: priest_oid,
                self_id: 8078,
                name: "Priest of Dawn".to_owned(),
                title: String::new(),
            });
            out.clear();
            super::seven_signs::seven_signs_bypass(
                &rt,
                &mut st,
                conn,
                &["seven-signs", "tp", "0"],
                &mut out,
            );
            let after_travel = st.hot_world.get_entity(ch as u32).unwrap();
            assert!((after_travel.x - orig_x).hypot(after_travel.y - orig_y) > 500.0);
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 507).unwrap().state, "started");
            // Q507 stays internal in runtime/DB, and the emitted QuestList (0x80) wire packet
            // must omit questId 507 so NA/EN C4 656 clients never receive an unknown journal entry.
            let ql_pkt = out
                .iter()
                .find_map(|cmd| match cmd {
                    OutboundCmd::Send(_, bytes) if bytes.get(2) == Some(&0x80) => Some(bytes),
                    _ => None,
                })
                .expect("Q507 oracle return recording must still emit QuestList (0x80)");
            let ql_count = u16::from_le_bytes([ql_pkt[3], ql_pkt[4]]) as usize;
            let mut wire_quest_ids = Vec::with_capacity(ql_count);
            for i in 0..ql_count {
                let off = 5 + i * 8;
                wire_quest_ids.push(i32::from_le_bytes([
                    ql_pkt[off],
                    ql_pkt[off + 1],
                    ql_pkt[off + 2],
                    ql_pkt[off + 3],
                ]));
            }
            assert!(
                !wire_quest_ids.contains(&507),
                "QuestList (0x80) wire packet must not leak NA/EN-absent Q507: {wire_quest_ids:?}"
            );
            // Chain a second tp from non-village location: original village must be preserved!
            st.hot_world.set_position(ch as u32, -80_560.0, 150_390.0, -3_040.0);
            out.clear();
            super::seven_signs::seven_signs_bypass(
                &rt,
                &mut st,
                conn,
                &["seven-signs", "tp", "1"],
                &mut out,
            );
            let q507_row = quest_record(&st.sessions[&conn].quest_states, 507).unwrap();
            assert_eq!(q507_row.variables.get("oracle_return_x").map(String::as_str), Some("-80540"));
            assert_eq!(q507_row.variables.get("oracle_return_y").map(String::as_str), Some("150380"));
            st.sessions.get_mut(&conn).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: guide_oid,
                self_id: 8127,
                name: "Festival Guide".to_owned(),
                title: String::new(),
            });
            out.clear();
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "507", "return_village"], &mut out);
            let back = st.hot_world.get_entity(ch as u32).unwrap();
            assert!((back.x - orig_x).abs() < 2.0 && (back.y - orig_y).abs() < 2.0);
            assert_eq!(quest_record(&st.sessions[&conn].quest_states, 507).unwrap().state, "created");
        }

        // 2. Q171 (Acts of Evil) full real-world NPC + combat chain.
        let (_d171, rt171, conn171, ch171, _) = setup_quest_runtime(30);
        {
            let mut st = rt171.state.lock().unwrap();
            register_player(&mut st, conn171, ch171);
            populate_world(&rt171, &mut st);
            let adena0 = item_count(&rt171, ch171, 57);
            talk_real(&rt171, &mut st, conn171, ch171, 7381, 171, "start");
            talk_real(&rt171, &mut st, conn171, ch171, 7207, 171, "arodin_accept");
            kill_until_drop(&rt171, &mut st, ch171, 496, 4239, 20);
            talk_real(&rt171, &mut st, conn171, ch171, 7420, 171, "tyra_deliver");
            talk_real(&rt171, &mut st, conn171, ch171, 7207, 171, "arodin_bill");
            talk_real(&rt171, &mut st, conn171, ch171, 7381, 171, "alvah_reports");
            for rep in [4241u32, 4242, 4243, 4244] {
                kill_until_drop(&rt171, &mut st, ch171, 62, rep, 1);
            }
            talk_real(&rt171, &mut st, conn171, ch171, 7381, 171, "alvah_contract");
            kill_until_drop(&rt171, &mut st, ch171, 438, 4245, 1);
            kill_until_drop(&rt171, &mut st, ch171, 438, 4246, 1);
            talk_real(&rt171, &mut st, conn171, ch171, 7381, 171, "alvah_neti");
            talk_real(&rt171, &mut st, conn171, ch171, 7425, 171, "neti_cert");
            talk_real(&rt171, &mut st, conn171, ch171, 7437, 171, "rolento_box");
            talk_real(&rt171, &mut st, conn171, ch171, 7617, 171, "burai_heads");
            kill_until_drop(&rt171, &mut st, ch171, 66, 4249, 30);
            talk_real(&rt171, &mut st, conn171, ch171, 7617, 171, "burai_reward");
            assert_eq!(item_count(&rt171, ch171, 57) - adena0, 8_000, "Burai must pay 8,000 adena");
            talk_real(&rt171, &mut st, conn171, ch171, 7381, 171, "finish");
            assert_eq!(quest_record(&st.sessions[&conn171].quest_states, 171).unwrap().state, "completed");
            assert_eq!(item_count(&rt171, ch171, 57) - adena0, 98_000, "Q171 total adena must be 98,000");
        }

        // 3. Q299 (Gather Ingredients for Pie) full real-world NPC + combat chain.
        let (_d299, rt299, conn299, ch299, _) = setup_quest_runtime(36);
        {
            let mut st = rt299.state.lock().unwrap();
            register_player(&mut st, conn299, ch299);
            populate_world(&rt299, &mut st);
            let adena0 = item_count(&rt299, ch299, 57);
            talk_real(&rt299, &mut st, conn299, ch299, 7620, 299, "start");
            kill_until_drop(&rt299, &mut st, ch299, 935, 7138, 100);
            talk_real(&rt299, &mut st, conn299, ch299, 7620, 299, "turnin_honey");
            talk_real(&rt299, &mut st, conn299, ch299, 7063, 299, "get_spice");
            talk_real(&rt299, &mut st, conn299, ch299, 7620, 299, "turnin_spice");
            talk_real(&rt299, &mut st, conn299, ch299, 7466, 299, "get_fruit");
            talk_real(&rt299, &mut st, conn299, ch299, 7620, 299, "finish");
            assert_eq!(item_count(&rt299, ch299, 7136), 0);
            let got_any_reward = (item_count(&rt299, ch299, 57) - adena0 == 25_000)
                || [1865u32, 1870, 1869, 1871]
                    .iter()
                    .any(|&id| item_count(&rt299, ch299, id) >= 50);
            assert!(got_any_reward, "Q299 must grant one of the 5 C4 pie rewards");
        }

        // 4. Q20/Q631 level gating + Q631 real-world hunt & reward + Q603/Q604/Q625 gates.
        let (_d64, rt64, conn64, ch64, _) = setup_quest_runtime(64);
        {
            let mut st = rt64.state.lock().unwrap();
            register_player(&mut st, conn64, ch64);
            populate_world(&rt64, &mut st);
            let menu = open_quest_menu(&rt64, &mut st, conn64, ch64, 8537);
            assert!(!menu.contains("quest 20 "), "Lv64 must not see Q20 at Tunatun");
            assert!(!menu.contains("quest 631 "), "Lv64 must not see Q631 at Tunatun");
            let menu_argos = open_quest_menu(&rt64, &mut st, conn64, ch64, 8683);
            assert!(!menu_argos.contains("quest 603 "), "Lv64 must not see Q603 at Eye of Argos");
            assert!(!menu_argos.contains("quest 604 "), "Lv64 must not see Q604 at Eye of Argos");
            let menu_jeremy = open_quest_menu(&rt64, &mut st, conn64, ch64, 8521);
            assert!(!menu_jeremy.contains("quest 625 "), "Lv64 must not see Q625 at Jeremy");
        }
        let (_d75, rt75, conn75, ch75, _) = setup_quest_runtime(75);
        {
            let mut st = rt75.state.lock().unwrap();
            register_player(&mut st, conn75, ch75);
            populate_world(&rt75, &mut st);
            // Q20 full live flow: accept -> kill real Alpen Kookaburra (1451) for 7185 -> turn in for 68,500 adena.
            let adena20 = item_count(&rt75, ch75, 57);
            talk_real(&rt75, &mut st, conn75, ch75, 8537, 20, "start");
            kill_until_drop(&rt75, &mut st, ch75, 1451, 7185, 1);
            talk_real(&rt75, &mut st, conn75, ch75, 8537, 20, "finish");
            assert_eq!(quest_record(&st.sessions[&conn75].quest_states, 20).unwrap().state, "completed");
            assert_eq!(item_count(&rt75, ch75, 57) - adena20, 68_500, "Q20 must pay 68,500 adena");

            // Q603 full live flow: 8683 -> real spawned tablets 8548..=8552 -> 200x 7190 from 1297 -> 7192.
            assert!(!open_quest_menu(&rt75, &mut st, conn75, ch75, 8683).contains("quest 604 "));
            talk_real(&rt75, &mut st, conn75, ch75, 8683, 603, "start");
            for (idx, npc_tpl) in (1..=5).zip(8548u32..=8552) {
                talk_real(&rt75, &mut st, conn75, ch75, npc_tpl, 603, &format!("tablet_{idx}"));
            }
            assert_eq!(item_count(&rt75, ch75, 7191), 5);
            talk_real(&rt75, &mut st, conn75, ch75, 8683, 603, "turnin_crystals");
            kill_until_drop(&rt75, &mut st, ch75, 1297, 7190, 200);
            talk_real(&rt75, &mut st, conn75, ch75, 8683, 603, "finish");
            assert_eq!(item_count(&rt75, ch75, 7192), 1, "Q603 must grant Unfinished Summon Crystal 7192");

            // Q604: (a) duplicate spawn while alive refused, (b) vanished/killed boss blocks free re-summon,
            // (c) quit + fresh Q603 -> Q604 -> kill 10290 -> 5x dye works cleanly.
            talk_real(&rt75, &mut st, conn75, ch75, 8683, 604, "start");
            assert_eq!(item_count(&rt75, ch75, 7193), 1);
            talk_real(&rt75, &mut st, conn75, ch75, 8541, 604, "summon_daimon");
            assert!(st.npc_world.has_living_quest_spawn(ch75, 604, 10290));
            // Duplicate spawn while alive refused
            let mut dup_out = Vec::new();
            handle_bypass_quest(&rt75, &mut st, conn75, &["quest", "604", "summon_daimon"], &mut dup_out);
            let live_count_604 = st
                .npc_world
                .quest_spawns
                .values()
                .filter(|m| m.owner_char_id == ch75 && m.quest_id == 604 && m.template_id == 10290)
                .count();
            assert_eq!(live_count_604, 1, "Q604 must not spawn duplicate Daimon while alive");
            // Simulate unpartied kill/despawn -> no free re-summon at cond=2; quit works cleanly.
            super::npc_world::clear_quest_spawns_for_owner(&mut st, ch75, Some(604), Some(10290), &mut Vec::new());
            assert!(!st.npc_world.has_living_quest_spawn(ch75, 604, 10290));
            dup_out.clear();
            handle_bypass_quest(&rt75, &mut st, conn75, &["quest", "604", "summon_daimon"], &mut dup_out);
            assert!(!st.npc_world.has_living_quest_spawn(ch75, 604, 10290), "Q604 must refuse free re-summon at cond=2");
            talk_real(&rt75, &mut st, conn75, ch75, 8541, 604, "quit");
            assert!(quest_record(&st.sessions[&conn75].quest_states, 604).is_none_or(|r| r.state != "started"));
            // Re-run Q603 -> Q604 -> summon -> kill -> 5x dye.
            talk_real(&rt75, &mut st, conn75, ch75, 8683, 603, "start");
            for (idx, npc_tpl) in (1..=5).zip(8548u32..=8552) {
                talk_real(&rt75, &mut st, conn75, ch75, npc_tpl, 603, &format!("tablet_{idx}"));
            }
            talk_real(&rt75, &mut st, conn75, ch75, 8683, 603, "turnin_crystals");
            kill_until_drop(&rt75, &mut st, ch75, 1297, 7190, 200);
            talk_real(&rt75, &mut st, conn75, ch75, 8683, 603, "finish");
            talk_real(&rt75, &mut st, conn75, ch75, 8683, 604, "start");
            talk_real(&rt75, &mut st, conn75, ch75, 8541, 604, "summon_daimon");
            let daimon_oid = st
                .npc_world
                .quest_spawns
                .iter()
                .find_map(|(&nid, m)| (m.owner_char_id == ch75 && m.quest_id == 604 && m.template_id == 10290).then_some(nid))
                .expect("summoned Daimon 10290");
            kill_real(&rt75, &mut st, ch75, daimon_oid);
            assert_eq!(item_count(&rt75, ch75, 7194), 1);
            talk_real(&rt75, &mut st, conn75, ch75, 8683, 604, "finish");
            assert!((4595u32..=4600).any(|id| item_count(&rt75, ch75, id) == 5), "Q604 must award 5 Greater Dyes");

            // Q624 (prereq) -> Q625: (a) duplicate refused, (b) vanished boss refuses free re-summon,
            // (c) quit + fresh Q624 -> Q625 -> kill 10296 -> 5x dye works cleanly.
            assert!(!open_quest_menu(&rt75, &mut st, conn75, ch75, 8521).contains("quest 625 "));
            talk_real(&rt75, &mut st, conn75, ch75, 8521, 624, "start");
            kill_until_drop(&rt75, &mut st, ch75, 1314, 7203, 50);
            kill_until_drop(&rt75, &mut st, ch75, 1317, 7204, 50);
            kill_until_drop(&rt75, &mut st, ch75, 1319, 7202, 50);
            talk_real(&rt75, &mut st, conn75, ch75, 8521, 624, "reward");
            assert_eq!(item_count(&rt75, ch75, 7205), 1, "Q624 must grant Soy Sauce Jar 7205");
            talk_real(&rt75, &mut st, conn75, ch75, 8521, 625, "start");
            talk_real(&rt75, &mut st, conn75, ch75, 8542, 625, "place_food");
            assert!(st.npc_world.has_living_quest_spawn(ch75, 625, 10296));
            dup_out.clear();
            handle_bypass_quest(&rt75, &mut st, conn75, &["quest", "625", "place_food"], &mut dup_out);
            let live_count_625 = st
                .npc_world
                .quest_spawns
                .values()
                .filter(|m| m.owner_char_id == ch75 && m.quest_id == 625 && m.template_id == 10296)
                .count();
            assert_eq!(live_count_625, 1, "Q625 must not spawn duplicate Bumbalump while alive");
            super::npc_world::clear_quest_spawns_for_owner(&mut st, ch75, Some(625), Some(10296), &mut Vec::new());
            dup_out.clear();
            handle_bypass_quest(&rt75, &mut st, conn75, &["quest", "625", "place_food"], &mut dup_out);
            assert!(!st.npc_world.has_living_quest_spawn(ch75, 625, 10296), "Q625 must refuse free re-summon at cond=2");
            talk_real(&rt75, &mut st, conn75, ch75, 8542, 625, "quit");
            talk_real(&rt75, &mut st, conn75, ch75, 8521, 624, "start");
            kill_until_drop(&rt75, &mut st, ch75, 1314, 7203, 50);
            kill_until_drop(&rt75, &mut st, ch75, 1317, 7204, 50);
            kill_until_drop(&rt75, &mut st, ch75, 1319, 7202, 50);
            talk_real(&rt75, &mut st, conn75, ch75, 8521, 624, "reward");
            talk_real(&rt75, &mut st, conn75, ch75, 8521, 625, "start");
            talk_real(&rt75, &mut st, conn75, ch75, 8542, 625, "place_food");
            let bump_oid = st
                .npc_world
                .quest_spawns
                .iter()
                .find_map(|(&nid, m)| (m.owner_char_id == ch75 && m.quest_id == 625 && m.template_id == 10296).then_some(nid))
                .expect("summoned Bumbalump 10296");
            kill_real(&rt75, &mut st, ch75, bump_oid);
            assert_eq!(item_count(&rt75, ch75, 7210), 1);
            talk_real(&rt75, &mut st, conn75, ch75, 8521, 625, "finish");
            assert!((4589u32..=4594).any(|id| item_count(&rt75, ch75, id) == 5), "Q625 must award 5 Greater Dyes");

            // Q628 full live flow: real spawned 8554 -> 100x 7248 -> Recruit (7246) -> 100x 7248 + 100x 7249 -> Soldier (7247) -> quit strips 7247.
            talk_real(&rt75, &mut st, conn75, ch75, 8554, 628, "start");
            kill_until_drop(&rt75, &mut st, ch75, 1512, 7248, 100);
            talk_real(&rt75, &mut st, conn75, ch75, 8554, 628, "promote_recruit");
            assert_eq!(item_count(&rt75, ch75, 7246), 1);
            kill_until_drop(&rt75, &mut st, ch75, 1512, 7248, 100);
            kill_until_drop(&rt75, &mut st, ch75, 1517, 7249, 100);
            talk_real(&rt75, &mut st, conn75, ch75, 8554, 628, "promote_soldier");
            assert_eq!(item_count(&rt75, ch75, 7247), 1);
            talk_real(&rt75, &mut st, conn75, ch75, 8554, 628, "quit");
            assert_eq!(item_count(&rt75, ch75, 7247), 0, "Q628 quit must match on_abort and strip badge 7247");

            // Q631 full real-world hunt on spawned Alpen Kookaburra (1451) + Enria turn-in.
            talk_real(&rt75, &mut st, conn75, ch75, 8537, 631, "start");
            kill_until_drop(&rt75, &mut st, ch75, 1451, 7546, 120);
            talk_real(&rt75, &mut st, conn75, ch75, 8537, 631, "reward_enria");
            assert_eq!(item_count(&rt75, ch75, 7546), 0);
            assert_eq!(item_count(&rt75, ch75, 4042), 10, "Q631 reward_enria must grant 10 Enria");
        }
    }

    #[test]
    fn f1_soul_crystal_q350_q359_q386_q627_q296_q631_q20_and_q367_e2e() {
        use l2_quest_core::beast_farm::{resolve_beast_feed, BeastEvolution, SpiceKind, BEAST_FARM_ELDER_TEMPLATES};
        use l2_quest_core::soul_crystal::{
            SoulCrystalOutcome, SOUL_CRYSTAL_MOBS, SYSMSG_SOUL_CRYSTAL_ABSORBED,
            SYSMSG_SOUL_CRYSTAL_RESONATED, SYSMSG_SOUL_CRYSTAL_UNABLE,
        };

        let reg = QuestRegistry::global();
        // Verify Q350, Q359..Q386, Q296, Q627, Q631, Q20 registrations and key C4 fixes.
        let q350 = reg.get(350).expect("Q350 registered");
        assert_eq!(q350.kill_npcs().len(), SOUL_CRYSTAL_MOBS.len());
        assert_eq!(q350.kill_npcs().len(), 109);
        assert!(reg.get(296).unwrap().kill_npcs().contains(&394));
        assert!(reg.get(348).unwrap().kill_npcs().contains(&860));
        assert!(reg.get(365).unwrap().kill_npcs().contains(&1629));
        assert!(reg.get(365).unwrap().kill_npcs().contains(&1630));
        assert!(reg.get(381).unwrap().kill_npcs().contains(&5316));
        assert!(reg.get(384).unwrap().kill_npcs().contains(&281));
        assert!(reg.get(386).unwrap().kill_npcs().contains(&1258));
        assert!(reg.get(386).unwrap().kill_npcs().contains(&1259));
        assert!(reg.get(501).unwrap().kill_npcs().contains(&5173));
        assert!(reg.get(503).unwrap().kill_npcs().contains(&282));
        assert!(reg.get(503).unwrap().kill_npcs().contains(&285));
        assert!(reg.get(367).unwrap().attack_npcs().is_empty(), "Q367 must not charge on outgoing player hits");
        for &elder in BEAST_FARM_ELDER_TEMPLATES {
            assert!(reg.get(631).unwrap().kill_npcs().contains(&elder));
        }
        assert!(reg.get(20).is_some() && reg.get(627).is_some());
        for qid in [359, 360, 365, 366, 367, 368, 371, 374, 381, 382, 383, 384, 386] {
            assert!(reg.get(qid).is_some(), "missing Q{qid}");
        }
        // Verify Beast Farm spice evolution covers Q20/Q631 paths.
        assert_eq!(
            resolve_beast_feed(1451, SpiceKind::Golden, 0.0, 0.0),
            BeastEvolution::Evolve { next_npc_id: 1452, tamed: false }
        );
        assert_eq!(
            resolve_beast_feed(1460, SpiceKind::Golden, 0.0, 0.1),
            BeastEvolution::Evolve { next_npc_id: 12783, tamed: true }
        );

        // Verify Soul Crystal absorption runtime path: upgrade/break/refuse, ineligible mob, and resonance.
        let item_count = |rt: &GameRuntime, char_id: i64, self_id: u32| -> i64 {
            rt.store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|it| it.self_id == self_id)
                .map(|it| it.amount)
                .sum()
        };
        let register_player = |st: &mut WorldState, conn: u64, ch: i64| {
            st.char_to_conn.insert(ch, conn);
            let _ = st.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
                entity_id: ch as u32,
                flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_REAL_PLAYER,
                hp: 5000.0,
                max_hp: 5000.0,
                mp: 1000.0,
                max_mp: 1000.0,
                cp: 1000.0,
                max_cp: 1000.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
            st.aoi_grid.upsert(ch as u32, 0.0, 0.0);
        };
        let (_tmp, rt, conn_id, char_id, _) = setup_quest_runtime(50);
        {
            let mut db = rt.store.lock().unwrap();
            db.add_item(
                char_id,
                AddItemSpec {
                    self_id: 4629,
                    name: "Red Soul Crystal - Stage 0".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap();
        }
        let mut st = rt.state.lock().unwrap();
        register_player(&mut st, conn_id, char_id);
        let mut upgraded = false;
        let mut out = Vec::new();
        // Exercise deterministic rolls until we verify the real SQLite swap 4629 -> 4630.
        for seed in 0u64..16 {
            out.clear();
            st.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            let outcome =
                apply_soul_crystal_absorption(&rt.world_data, &rt.store, &mut st, conn_id, 588, &mut out);
            match outcome {
                SoulCrystalOutcome::Upgraded {
                    old_item_id,
                    new_item_id,
                    sysmsg_id,
                } => {
                    assert_eq!((old_item_id, new_item_id, sysmsg_id), (4629, 4630, SYSMSG_SOUL_CRYSTAL_ABSORBED));
                    assert_eq!(item_count(&rt, char_id, 4629), 0);
                    assert_eq!(item_count(&rt, char_id, 4630), 1);
                    upgraded = true;
                    break;
                }
                SoulCrystalOutcome::Broken { old_item_id, .. } => {
                    assert_eq!(old_item_id, 4629);
                    assert_eq!(item_count(&rt, char_id, 4629), 0);
                    rt.store
                        .lock()
                        .unwrap()
                        .add_item(
                            char_id,
                            AddItemSpec {
                                self_id: 4629,
                                name: "Red Soul Crystal - Stage 0".to_string(),
                                amount: 1,
                                enchant: 0,
                                slot: 0,
                                stackable: false,
                            },
                        )
                        .unwrap();
                }
                SoulCrystalOutcome::Refused { .. } => {}
                other => panic!("unexpected outcome on eligible mob 588: {other:?}"),
            }
        }
        assert!(upgraded, "expected at least one Soul Crystal upgrade across deterministic seeds");
        // Ineligible mob (12001) returns Unable without consuming crystal 4630.
        let mut out2 = Vec::new();
        let unable = apply_soul_crystal_absorption(&rt.world_data, &rt.store, &mut st, conn_id, 12001, &mut out2);
        assert_eq!(unable, SoulCrystalOutcome::Unable { sysmsg_id: SYSMSG_SOUL_CRYSTAL_UNABLE });
        assert_eq!(item_count(&rt, char_id, 4630), 1);
        // Carrying two crystals triggers resonance without consuming either.
        {
            let mut db = rt.store.lock().unwrap();
            db.add_item(
                char_id,
                AddItemSpec {
                    self_id: 4640,
                    name: "Green Soul Crystal - Stage 0".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap();
        }
        let mut out3 = Vec::new();
        let res = apply_soul_crystal_absorption(&rt.world_data, &rt.store, &mut st, conn_id, 588, &mut out3);
        assert_eq!(res, SoulCrystalOutcome::Resonated { sysmsg_id: SYSMSG_SOUL_CRYSTAL_RESONATED });
        assert_eq!(item_count(&rt, char_id, 4630), 1);
        assert_eq!(item_count(&rt, char_id, 4640), 1);

        // Negative control: DB exchange_items Err fails closed as Unable (975), never Upgraded.
        let mut out_err = Vec::new();
        let failed = finalize_soul_crystal_outcome(
            &rt.world_data,
            &rt.store,
            &mut st,
            conn_id,
            char_id,
            SoulCrystalOutcome::Upgraded {
                old_item_id: 4629,
                new_item_id: 4630,
                sysmsg_id: SYSMSG_SOUL_CRYSTAL_ABSORBED,
            },
            &mut out_err,
        );
        assert_eq!(failed, SoulCrystalOutcome::Unable { sysmsg_id: SYSMSG_SOUL_CRYSTAL_UNABLE });
        assert!(packets_from(&out_err).iter().any(|b| b.first() == Some(&0x64) && i32::from_le_bytes(b[1..5].try_into().unwrap()) == SYSMSG_SOUL_CRYSTAL_UNABLE));

        // Negative controls for death-only priming: unprimed kill and Normal-mob party credit do NOT roll.
        let unprimed_obj = 777001u32;
        let mut out_unprimed = Vec::new();
        on_npc_kill(
            &rt.world_data,
            &rt.store,
            &mut st,
            conn_id,
            588,
            QuestHookTarget {
                npc_object_id: Some(unprimed_obj),
                source_id: Some(char_id as u32),
                damage: 0,
                skill_id: 0,
                is_party_credit: false,
            },
            &mut out_unprimed,
        );
        assert_eq!(item_count(&rt, char_id, 4630), 1, "unprimed kill must not absorb");

        let primed_obj = 777002u32;
        prime_soul_crystal_target(&mut st, primed_obj, 588, char_id, 100_000);
        assert!(!take_soul_crystal_prime_for_kill(&mut st, primed_obj, 588, char_id, true, 101_000), "Normal mob must ignore party credit");
        assert!(take_soul_crystal_prime_for_kill(&mut st, primed_obj, 588, char_id, false, 101_000), "Normal mob must credit primed last-hitter once");
        assert!(!take_soul_crystal_prime_for_kill(&mut st, primed_obj, 588, char_id, false, 101_000), "prime must be consumed on death");

        // Negative control: expired priming entry must be rejected and dropped on TTL boundary.
        let expired_obj = 777003u32;
        prime_soul_crystal_target(&mut st, expired_obj, 588, char_id, 100_000);
        assert!(
            !take_soul_crystal_prime_for_kill(
                &mut st,
                expired_obj,
                588,
                char_id,
                false,
                100_000 + SOUL_CRYSTAL_PRIME_TTL_MS,
            ),
            "expired Soul Crystal prime must not absorb"
        );
        assert!(!st.npc_world.soul_crystal_primes.contains_key(&expired_obj));

        // Cleanup check: remove_npc_runtime_state drops priming state.
        let removed_obj = 777004u32;
        prime_soul_crystal_target(&mut st, removed_obj, 588, char_id, 100_000);
        st.npc_world.remove_npc_runtime_state(removed_obj);
        assert!(!st.npc_world.soul_crystal_primes.contains_key(&removed_obj));

        // Verify Q605 betrayal downgrade: tier 3 -> Started cond=3 with tier-2 mark; tier 1 -> Created.
        let mut mctx_t3 = l2_quest_core::mid_quest::MidQuestContext {
            status: QuestStatus::Started,
            level: 75,
            item_counts: [(7213, 1)].into_iter().collect(),
            variables: [("cond".to_string(), "4".to_string())].into_iter().collect(),
            ..Default::default()
        };
        let mut rng_det = || 0.0;
        let down3 = l2_quest_core::mid_quest::on_kill(605, &mctx_t3, 1324, &mut rng_det);
        assert!(
            down3.actions.iter().any(|a| matches!(
                a,
                l2_quest_core::mid_quest::MidQuestAction::ApplyStep(s)
                    if s.status == QuestStatus::Started
                        && s.takes == vec![(7213, 1)]
                        && s.gives == vec![(7212, 1)]
                        && s.variables.get("cond").map(String::as_str) == Some("3")
            )),
            "Q605 tier-3 betrayal must downgrade to Started cond=3 with mark 7212: {:?}",
            down3.actions
        );
        mctx_t3.item_counts = [(7211, 1)].into_iter().collect();
        let down1 = l2_quest_core::mid_quest::on_kill(605, &mctx_t3, 1324, &mut rng_det);
        assert!(
            down1.actions.iter().any(|a| matches!(
                a,
                l2_quest_core::mid_quest::MidQuestAction::ApplyStep(s)
                    if s.status == QuestStatus::Created
                        && s.takes == vec![(7211, 1)]
                        && s.gives.is_empty()
            )),
            "Q605 tier-1 betrayal must reset to Created: {:?}",
            down1.actions
        );
    }

    #[test]
    fn quest_list_0x80_omits_non_na_quests_and_maps_valid_conditions() {
        use l2_c4_protocol::wire::PacketReader;

        let mut rows: Vec<CharacterQuestRecord> = Vec::new();
        // Custom/internal quests that must never appear in NA C4 656 QuestList (0x80).
        for qid in (1001..=1013).chain(201..=208).chain([255, 507]) {
            rows.push(CharacterQuestRecord {
                quest_id: qid,
                state: "started".to_string(),
                variables: [("cond".to_string(), "1".to_string())].into_iter().collect(),
            });
        }
        // Valid NA quests that must appear.
        rows.push(CharacterQuestRecord {
            quest_id: 258,
            state: "started".to_string(),
            variables: [("cond".to_string(), "1".to_string())].into_iter().collect(),
        });
        rows.push(CharacterQuestRecord {
            quest_id: 231,
            state: "started".to_string(),
            variables: [("cond".to_string(), "3".to_string())].into_iter().collect(),
        });
        rows.push(CharacterQuestRecord {
            quest_id: 231,
            state: "started".to_string(),
            variables: [("cond".to_string(), "17".to_string())].into_iter().collect(),
        });

        let entries = active_quest_entries(&rows);
        assert_eq!(entries, vec![258, 1, 231, 1, 231, 2]);

        let pkt = encode_quest_list(&entries);
        let mut r = PacketReader::new(&pkt);
        assert_eq!(pkt[0], 0x80);
        let count = r.read_h().unwrap();
        assert_eq!(count, 3);
        let mut decoded = Vec::new();
        for _ in 0..count {
            decoded.push((r.read_d().unwrap(), r.read_d().unwrap()));
        }
        assert_eq!(decoded, vec![(258, 1), (231, 1), (231, 2)]);
        // Trailing quest-item count (chbhb layout) must be present and zero.
        assert_eq!(r.read_h().unwrap(), 0);
        for hidden in (1001..=1013).chain(201..=208).chain([255, 507]) {
            assert!(
                !decoded.iter().any(|(id, _)| *id == hidden),
                "Q{hidden} must be omitted from QuestList (0x80)"
            );
        }

        // Verify MidQuest & Scripted client_condition overrides emit only NA C4 656 progress IDs.
        let allowed_q171 = 1..=11;
        for cond in 1..=13 {
            let row = CharacterQuestRecord {
                quest_id: 171,
                state: "started".to_string(),
                variables: [("cond".to_string(), cond.to_string())].into_iter().collect(),
            };
            let out = active_quest_entries(&[row]);
            assert_eq!(out.len(), 2);
            assert!(allowed_q171.contains(&out[1]), "Q171 cond {cond} -> {}", out[1]);
        }
        assert_eq!(
            active_quest_entries(&[CharacterQuestRecord {
                quest_id: 171,
                state: "started".to_string(),
                variables: [("cond".to_string(), "12".to_string())].into_iter().collect(),
            }]),
            vec![171, 10]
        );
        assert_eq!(
            active_quest_entries(&[CharacterQuestRecord {
                quest_id: 171,
                state: "started".to_string(),
                variables: [("cond".to_string(), "13".to_string())].into_iter().collect(),
            }]),
            vec![171, 11]
        );

        for cond in 1..=8 {
            let row = CharacterQuestRecord {
                quest_id: 344,
                state: "started".to_string(),
                variables: [("cond".to_string(), cond.to_string())].into_iter().collect(),
            };
            let out = active_quest_entries(&[row]);
            assert!(matches!(out[1], 1 | 2), "Q344 cond {cond} -> {}", out[1]);
        }
        assert_eq!(
            active_quest_entries(&[CharacterQuestRecord {
                quest_id: 344,
                state: "started".to_string(),
                variables: [("cond".to_string(), "4".to_string())].into_iter().collect(),
            }]),
            vec![344, 2]
        );

        let allowed_q345 = [1, 2, 3, 6, 7];
        for (cond, spirit) in [(1, 0), (2, 0), (3, 0), (6, 0), (7, 0), (8, 1), (8, 3)] {
            let row = CharacterQuestRecord {
                quest_id: 345,
                state: "started".to_string(),
                variables: [
                    ("cond".to_string(), cond.to_string()),
                    ("spirit".to_string(), spirit.to_string()),
                ]
                .into_iter()
                .collect(),
            };
            let out = active_quest_entries(&[row]);
            assert!(
                allowed_q345.contains(&out[1]),
                "Q345 cond {cond} spirit {spirit} -> {}",
                out[1]
            );
        }

        for cond in 1..=2 {
            let row = CharacterQuestRecord {
                quest_id: 325,
                state: "started".to_string(),
                variables: [("cond".to_string(), cond.to_string())].into_iter().collect(),
            };
            assert_eq!(active_quest_entries(&[row]), vec![325, 1]);
        }
        for cond in 1..=2 {
            let row = CharacterQuestRecord {
                quest_id: 408,
                state: "started".to_string(),
                variables: [("cond".to_string(), cond.to_string())].into_iter().collect(),
            };
            assert_eq!(active_quest_entries(&[row]), vec![408, 1]);
        }
        for cond in 1..=2 {
            let row = CharacterQuestRecord {
                quest_id: 504,
                state: "started".to_string(),
                variables: [("cond".to_string(), cond.to_string())].into_iter().collect(),
            };
            assert_eq!(active_quest_entries(&[row]), vec![504, 1]);
        }

        // Verify SecondProf multi-step progress maps produce distinct valid NA C4 656 steps.
        let q218_out: Vec<i32> = (1..=18)
            .map(|c| {
                active_quest_entries_with_items(
                    &[CharacterQuestRecord {
                        quest_id: 218,
                        state: "started".to_string(),
                        variables: [("cond".to_string(), c.to_string())].into_iter().collect(),
                    }],
                    &HashMap::new(),
                )[1]
            })
            .collect();
        assert!(q218_out.iter().all(|v| (1..=21).contains(v)));
        assert_eq!(q218_out.first().copied(), Some(1));
        assert_eq!(q218_out.last().copied(), Some(21));

        let q225_out: Vec<i32> = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 18, 20, 21, 22]
            .into_iter()
            .map(|c| {
                active_quest_entries_with_items(
                    &[CharacterQuestRecord {
                        quest_id: 225,
                        state: "started".to_string(),
                        variables: [("cond".to_string(), c.to_string())].into_iter().collect(),
                    }],
                    &HashMap::new(),
                )[1]
            })
            .collect();
        assert!(q225_out.iter().all(|v| (1..=19).contains(v)));
        assert_eq!(&q225_out[14..], &[16, 17, 18, 19]);
    }

    #[test]
    fn recipe_quests_a_adapter_matrix_and_coexistence() {
        let give = |rt: &GameRuntime, char_id: i64, self_id: u32, amount: i64| {
            let mut db = rt.store.lock().unwrap();
            let wire = rt.world_data.item_wire.get(&self_id).unwrap().clone();
            db.add_item(
                char_id,
                AddItemSpec {
                    self_id,
                    name: wire.name,
                    amount,
                    enchant: 0,
                    slot: wire.slot as i32,
                    stackable: wire.stackable,
                },
            )
            .unwrap();
        };
        let count_of = |rt: &GameRuntime, char_id: i64, self_id: u32| -> i64 {
            rt.store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|it| it.self_id == self_id)
                .map(|it| it.amount)
                .sum()
        };
        let set_talk = |st: &mut WorldState, conn: u64, obj: u32, npc: u32, name: &str| {
            st.sessions.get_mut(&conn).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                object_id: obj,
                self_id: npc,
                name: name.to_string(),
                title: String::new(),
            });
        };

        // 1. Coexistence checks: Q358/Q1007 (7862), Q372/Q1008 (7844), Q374/Q375/Q1009 (7515).
        let (_d, rt, conn, char_id, obj) = setup_quest_runtime(65);
        give(&rt, char_id, 5887, 1); // Mysterious Stone from Q374
        give(&rt, char_id, 5892, 1); // Intermediate Dictionary from Q376
        {
            let mut st = rt.state.lock().unwrap();
            for (npc, expected) in [
                (7862i32, &[358i32, 1007][..]),
                (7844, &[372, 1008]),
                (7515, &[374, 375, 1009]),
                (8147, &[376, 377]),
            ] {
                let ids: Vec<i32> = talk_quests_for_npc(
                    npc,
                    &rt.store,
                    char_id,
                    &st.sessions[&conn].quest_states,
                    1.0,
                )
                .into_iter()
                .map(|h| h.id())
                .collect();
                for &q in expected {
                    assert!(ids.contains(&q), "NPC {npc} missing Q{q} in {ids:?}");
                }
            }

            // 2. Q372 multi-NPC turn-ins (Walderal, Claudia, Desmond, Holly, Patrin) + QuestList cond=2.
            let mut out = Vec::new();
            set_talk(&mut st, conn, obj, 7844, "Walderal");
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "372", "start"], &mut out);
            assert_eq!(
                active_quest_entries_with_store(&rt.store, char_id, &st.sessions[&conn].quest_states),
                vec![372, 1]
            );
            for id in 5989..=6001u32 {
                give(&rt, char_id, id, 1);
            }
            // Negative control: wrong NPC cannot execute rev_seals or bp_dc.
            set_talk(&mut st, conn, obj, 7839, "Holly");
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "372", "bp_dc"], &mut out);
            assert_eq!(count_of(&rt, char_id, 5989), 1);

            set_talk(&mut st, conn, obj, 7844, "Walderal");
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "372", "bp_dc"], &mut out);
            assert_eq!(count_of(&rt, char_id, 5989), 0);
            let dc_rewards: i64 = [5496u32, 5508, 5525, 5368, 5392, 5426]
                .iter()
                .map(|&id| count_of(&rt, char_id, id))
                .sum();
            assert!(dc_rewards >= 1, "expected Dark Crystal reward from Walderal");

            for id in 5972..=5978u32 {
                give(&rt, char_id, id, 1);
            }
            set_talk(&mut st, conn, obj, 8001, "Claudia Athebalt");
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "372", "rev_seals"], &mut out);
            assert_eq!(count_of(&rt, char_id, 5972), 0);
            assert!(count_of(&rt, char_id, 57) >= 4_000);

            for id in 5972..=5978u32 {
                give(&rt, char_id, id, 1);
            }
            set_talk(&mut st, conn, obj, 7855, "Desmond");
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "372", "rev_seals"], &mut out);
            assert_eq!(count_of(&rt, char_id, 5972), 0);
            assert!(count_of(&rt, char_id, 57) >= 8_000);

            for id in 5984..=5988u32 {
                give(&rt, char_id, id, 1);
            }
            set_talk(&mut st, conn, obj, 7839, "Holly");
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "372", "genealogy"], &mut out);
            assert_eq!(count_of(&rt, char_id, 5984), 0);
            assert!(count_of(&rt, char_id, 57) >= 12_000);

            for id in 5979..=5983u32 {
                give(&rt, char_id, id, 1);
            }
            set_talk(&mut st, conn, obj, 7929, "Patrin");
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "372", "ancient_epic"], &mut out);
            assert_eq!(count_of(&rt, char_id, 5979), 0);
            assert!(count_of(&rt, char_id, 57) >= 16_000);

            // 3. Q375 start/turn-in/abort preserving 5887 and emitting cond=1 only.
            set_talk(&mut st, conn, obj, 7515, "Manakia");
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "375", "start"], &mut out);
            give(&rt, char_id, 5888, 100);
            give(&rt, char_id, 5889, 100);
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "375", "finish"], &mut out);
            assert_eq!(count_of(&rt, char_id, 5888), 0);
            assert_eq!(count_of(&rt, char_id, 5889), 0);
            assert_eq!(count_of(&rt, char_id, 5887), 1, "Q375 finish must keep Mysterious Stone");
            let robe_recs: i64 = [5348u32, 5350, 5352].iter().map(|&id| count_of(&rt, char_id, id)).sum();
            assert_eq!(robe_recs, 1, "Q375 finish must grant 1 A-grade robe recipe");
            give(&rt, char_id, 5888, 5);
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "375", "quit"], &mut out);
            assert_eq!(count_of(&rt, char_id, 5888), 0);
            assert_eq!(count_of(&rt, char_id, 5887), 1, "Q375 quit must preserve Mysterious Stone");

            // 4. Q376 Cliff translate_book (5890 -> 5892, cond=3) + all 4 book exchanges.
            set_talk(&mut st, conn, obj, 8147, "Sobling");
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "376", "start"], &mut out);
            give(&rt, char_id, 5890, 1);
            set_talk(&mut st, conn, obj, 7182, "Cliff");
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "376", "translate_book"], &mut out);
            assert_eq!(count_of(&rt, char_id, 5890), 0);
            assert_eq!(count_of(&rt, char_id, 5892), 1);
            let entries_376 =
                active_quest_entries_with_store(&rt.store, char_id, &st.sessions[&conn].quest_states);
            assert!(
                entries_376.chunks_exact(2).any(|p| p == [376, 3]),
                "Q376 must emit cond=3 after Cliff translation: {entries_376:?}"
            );
            set_talk(&mut st, conn, obj, 8147, "Sobling");
            for (ev, chs, rews) in [
                ("book_med", 5937..=5941u32, &[5346u32, 5354][..]),
                ("book_arch", 5932..=5936, &[5332, 5334]),
                ("book_golem", 5922..=5926, &[5416, 5418]),
                ("book_magic", 5927..=5931, &[5424, 5340]),
            ] {
                for id in chs {
                    give(&rt, char_id, id, 1);
                }
                handle_bypass_quest(&rt, &mut st, conn, &["quest", "376", ev], &mut out);
                let got: i64 = rews.iter().map(|&id| count_of(&rt, char_id, id)).sum();
                assert_eq!(got, 1, "Q376 {ev} must grant 1 recipe");
            }

            // 5. Q377 start -> both books -> armor recipes -> abort keeps 5892.
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "377", "start"], &mut out);
            for (ev, chs, rews) in [
                ("book_sci", 5945..=5949u32, &[5336u32, 5338][..]),
                ("book_culture", 5950..=5954, &[5420, 5422]),
            ] {
                for id in chs {
                    give(&rt, char_id, id, 1);
                }
                handle_bypass_quest(&rt, &mut st, conn, &["quest", "377", ev], &mut out);
                let got: i64 = rews.iter().map(|&id| count_of(&rt, char_id, id)).sum();
                assert_eq!(got, 1, "Q377 {ev} must grant 1 recipe");
            }
            handle_bypass_quest(&rt, &mut st, conn, &["quest", "377", "quit"], &mut out);
            assert_eq!(count_of(&rt, char_id, 5892), 1, "Q377 quit must preserve Intermediate Dict");
        }
    }

    #[test]
    fn recipe_quests_s_live_runtime_flows_and_na_conds() {
        let (_d, rt, conn, ch, _obj) = setup_quest_runtime(75);
        let mut st = rt.state.lock().unwrap();
        let aid = ch as u32;
        st.sessions.get_mut(&conn).unwrap().actor.as_mut().unwrap().level = 75;
        let _ = st.hot_world.set_position(aid, 181_611.0, -75_293.0, -2_728.0);
        // Reuse production template catalog + world spawns for Imperial Tomb / Hot Springs / Sepulcher checks.
        let mut spawned_mobs: Vec<(u32, u32)> = Vec::new();
        for sid in [1432u32, 12976, 10339, 10342, 10346, 10349] {
            let oid = super::npc_world::spawn_admin_npc(
                &rt.world_data,
                &mut st,
                sid,
                181_611,
                -75_293,
                -2_728,
                0,
                &mut Vec::new(),
            )
            .unwrap_or_else(|| panic!("template {sid} must spawn"));
            spawned_mobs.push((sid, oid));
        }
        let open_q = |st: &mut WorldState, npc_id: u32| -> String {
            let oid = spawned_mobs.first().map(|&(_, o)| o).unwrap_or(1);
            let name = rt
                .world_data
                .npc_templates
                .get(&npc_id)
                .map(|t| t.name.clone())
                .unwrap_or_default();
            st.sessions.get_mut(&conn).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: npc_id,
                object_id: oid,
                name,
                title: String::new(),
            });
            let mut out = Vec::new();
            on_talk(&rt.world_data, &rt.store, st, conn, npc_id, oid, &mut out);
            out.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(_, frame) => {
                        let body = unframe_body(frame).ok()?;
                        if body.first().copied() != Some(0x0f) {
                            return None;
                        }
                        let mut r = PacketReader::new(body);
                        let _ = r.read_d().ok()?;
                        r.read_s().ok()
                    }
                    _ => None,
                })
                .next_back()
                .unwrap_or_default()
        };
        let talk_ev = |st: &mut WorldState, npc_id: u32, qid: i32, ev: &str| {
            let oid = spawned_mobs.first().map(|&(_, o)| o).unwrap_or(1);
            let name = rt
                .world_data
                .npc_templates
                .get(&npc_id)
                .map(|t| t.name.clone())
                .unwrap_or_default();
            st.sessions.get_mut(&conn).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: npc_id,
                object_id: oid,
                name,
                title: String::new(),
            });
            let mut out = Vec::new();
            let qid_s = qid.to_string();
            handle_bypass_quest(&rt, st, conn, &["quest", &qid_s, ev], &mut out);
        };
        let item_qty = |iid: u32| -> i64 {
            rt.store
                .lock()
                .unwrap()
                .character_by_id(ch)
                .unwrap()
                .items
                .iter()
                .filter(|it| it.self_id == iid)
                .map(|it| it.amount)
                .sum()
        };
        let kill_sid = |st: &mut WorldState, sid: u32| {
            let oid = super::npc_world::spawn_admin_npc(
                &rt.world_data,
                st,
                sid,
                181_611,
                -75_293,
                -2_728,
                0,
                &mut Vec::new(),
            )
            .expect("spawn mob");
            let hook = QuestHookTarget {
                npc_object_id: Some(oid),
                source_id: Some(aid),
                damage: 100,
                skill_id: 0,
                is_party_credit: false,
            };
            on_npc_kill(&rt.world_data, &rt.store, st, conn, sid, hook, &mut Vec::new());
        };

        // Q619: full unseeded 1000-relic kill loop via real 1432 kills -> S-grade weapon 60% recipe.
        assert!(open_q(&mut st, 8538).contains("quest 619 "));
        talk_ev(&mut st, 8538, 619, "start");
        for _ in 0..1200 {
            if item_qty(7254) >= 1_000 {
                break;
            }
            kill_sid(&mut st, 1432);
        }
        assert!(item_qty(7254) >= 1_000, "Q619 real 1432 kills must reach 1000 Broken Relic Parts");
        talk_ev(&mut st, 8538, 619, "reward");
        let rec_619: i64 = l2_quest_core::recipe_quests_s::S_WEAPON_RECIPES_60
            .iter()
            .map(|&(id, _)| item_qty(id as u32))
            .sum();
        assert_eq!(rec_619, 1, "Q619 must award 1 S-grade weapon 60% recipe");

        // Q620: accept at 8453, real Halisha boss kills grant 4 goblets once (never double),
        // real Sepulcher mob 12976 drops Sealed Box, turn-in grants Antique Brooch + cond=2.
        assert!(open_q(&mut st, 8453).contains("quest 620 "));
        talk_ev(&mut st, 8453, 620, "start");
        for boss_sid in [10339u32, 10342, 10346, 10349] {
            kill_sid(&mut st, boss_sid);
            kill_sid(&mut st, boss_sid);
        }
        for g in 7256u32..=7259 {
            assert_eq!(item_qty(g), 1, "Q620 must grant goblet {g} exactly once");
        }
        for _ in 0..20 {
            if item_qty(7255) >= 1 {
                break;
            }
            kill_sid(&mut st, 12976);
        }
        assert!(item_qty(7255) >= 1, "Q620 must drop Sealed Box (7255) from 12976");
        talk_ev(&mut st, 8453, 620, "goblets");
        assert_eq!(item_qty(7262), 1, "Q620 must award Antique Brooch (7262)");
        let rows = active_quest_entries(&st.sessions[&conn].quest_states);
        assert!(rows.chunks_exact(2).any(|p| p == [620, 2]), "Q620 must emit cond=2");
        talk_ev(&mut st, 8454, 620, "open_box");
        assert_eq!(item_qty(7255), 0);

        // Verify Q620 & Q619 client_condition_override match NA C4 656 progress IDs.
        for qid in [619, 620, 621, 622] {
            let h = QuestRegistry::global().get(qid).expect("registered");
            assert!(h.client_journal(), "Q{qid} must appear in QuestList (0x80)");
        }

        // Q621 & Q622 coexistence and full chain through Jeremy, customers, Valentine & Lietta.
        assert!(open_q(&mut st, 8521).contains("quest 621 "));
        assert!(open_q(&mut st, 8521).contains("quest 622 "));
        talk_ev(&mut st, 8521, 621, "start");
        for npc in [8543u32, 8544, 8545, 8546, 8547] {
            talk_ev(&mut st, npc, 621, "deliver");
        }
        talk_ev(&mut st, 8521, 621, "deliver_fees");
        let after_fees = active_quest_entries(&st.sessions[&conn].quest_states);
        assert!(
            after_fees.chunks_exact(2).any(|p| p == [621, 6]),
            "Q621 internal cond=7 must emit NA C4 cond=6"
        );
        talk_ev(&mut st, 8584, 621, "reward");
        assert!(quest_record(&st.sessions[&conn].quest_states, 621)
            .is_some_and(|r| r.state == "created"));

        talk_ev(&mut st, 8521, 622, "start");
        for npc in [8547u32, 8546, 8545, 8544, 8543] {
            talk_ev(&mut st, npc, 622, "deliver");
        }
        talk_ev(&mut st, 8521, 622, "deliver_fees");
        let after_fees_622 = active_quest_entries(&st.sessions[&conn].quest_states);
        assert!(
            after_fees_622.chunks_exact(2).any(|p| p == [622, 6]),
            "Q622 internal cond=7 must emit NA C4 cond=6"
        );
        talk_ev(&mut st, 8267, 622, "reward");
        assert!(quest_record(&st.sessions[&conn].quest_states, 622)
            .is_some_and(|r| r.state == "created"));
    }

    #[test]
    fn ex_show_quest_mark_emits_only_on_matching_started_advances() {
        assert!(should_emit_quest_mark(6, 2));
        assert!(should_emit_quest_mark(6, 3));
        assert!(!should_emit_quest_mark(6, 1), "initial accept must not emit quest mark");
        assert!(!should_emit_quest_mark(8, 2), "Q8 Roselyn step must not emit quest mark");
        assert!(!should_emit_quest_mark(35, 3), "Q35 kill-drop advance must not emit quest mark");
        assert!(!should_emit_quest_mark(36, 2), "Q36 kill-drop advance must not emit quest mark");
        assert!(!should_emit_quest_mark(258, 2), "non-mark quest must not emit quest mark");

        let extract_marks = |conn_id: u64, out: &[OutboundCmd]| -> Vec<i32> {
            out.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(target, frame) if *target == conn_id => {
                        let b = unframe_body(frame).ok()?;
                        if b.len() >= 7 && b[0] == 0xfe && b[1] == 0x1a && b[2] == 0x00 {
                            Some(i32::from_le_bytes([b[3], b[4], b[5], b[6]]))
                        } else {
                            None
                        }
                    }
                    _ => None,
                })
                .collect()
        };

        let (_tmp, rt, conn, _ch, _obj) = setup_quest_runtime(3);
        let mut st = rt.state.lock().unwrap();
        let talk_ev = |st: &mut WorldState, npc_id: u32, qid: i32, ev: &str| -> Vec<OutboundCmd> {
            let name = rt
                .world_data
                .npc_templates
                .get(&npc_id)
                .map(|t| t.name.clone())
                .unwrap_or_default();
            st.sessions.get_mut(&conn).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: npc_id,
                object_id: 1,
                name,
                title: String::new(),
            });
            let mut out = Vec::new();
            handle_bypass_quest(&rt, st, conn, &["quest", &qid.to_string(), ev], &mut out);
            out
        };

        // Negative control: Q258 start emits no ExShowQuestMark.
        let q258_out = talk_ev(&mut st, 7001, 258, "start");
        assert!(
            quest_record(&st.sessions[&conn].quest_states, 258)
                .is_some_and(|r| r.state == "started"),
            "Q258 precondition must be started"
        );
        assert!(extract_marks(conn, &q258_out).is_empty(), "Q258 must not emit 0xfe:0x1a");

        // Negative control: Q6 accept (cond 0 -> 1) emits no ExShowQuestMark.
        let q6_start = talk_ev(&mut st, 7006, 6, "start");
        assert!(
            quest_record(&st.sessions[&conn].quest_states, 6)
                .is_some_and(|r| r.state == "started" && quest_cond(r) == 1),
            "Q6 precondition must be started at cond=1"
        );
        assert!(extract_marks(conn, &q6_start).is_empty(), "Q6 cond=1 must not emit 0xfe:0x1a");

        // Positive controls: Q6 cond 1 -> 2 (Baulro 7033) and 2 -> 3 (Sir Collin 7311) emit 0xfe:0x1a(6).
        let q6_c2 = talk_ev(&mut st, 7033, 6, "letter");
        assert_eq!(extract_marks(conn, &q6_c2), vec![6], "Q6 cond=2 must emit ExShowQuestMark(6)");
        let q6_c3 = talk_ev(&mut st, 7311, 6, "deliver");
        assert_eq!(extract_marks(conn, &q6_c3), vec![6], "Q6 cond=3 must emit ExShowQuestMark(6)");

        // Negative control: Q6 completion emits no ExShowQuestMark.
        let q6_done = talk_ev(&mut st, 7006, 6, "reward");
        assert!(
            quest_record(&st.sessions[&conn].quest_states, 6)
                .is_some_and(|r| r.state == "completed"),
            "Q6 precondition must be completed"
        );
        assert!(extract_marks(conn, &q6_done).is_empty(), "Q6 completion must not emit 0xfe:0x1a");
        drop(st);

        // Drive Q241 and Q246 through real QuestHandler::run_event / run_kill ->
        // apply_step_with_extras_and_notify on an active Lv65 subclass.
        let (_tmp2, rt2, conn2, ch2, _obj2) = setup_quest_runtime(75);
        rt2.store
            .lock()
            .unwrap()
            .add_subclass_atomic(ch2, 75, 3, 2, 65, 0, 2500.0, 1200.0, 800.0, "[]", &[])
            .unwrap();
        let add_item = |self_id: u32, amount: i64| {
            let wire = rt2.world_data.item_wire.get(&self_id).unwrap().clone();
            rt2.store
                .lock()
                .unwrap()
                .add_item(
                    ch2,
                    AddItemSpec {
                        self_id,
                        name: wire.name,
                        amount,
                        enchant: 0,
                        slot: wire.slot as i32,
                        stackable: wire.stackable,
                    },
                )
                .unwrap();
        };
        let mut st2 = rt2.state.lock().unwrap();
        let run_ev = |st: &mut WorldState, qid: i32, npc_id: u32, ev: &str| -> Vec<OutboundCmd> {
            let name = rt2
                .world_data
                .npc_templates
                .get(&npc_id)
                .map(|t| t.name.clone())
                .unwrap_or_default();
            st.sessions.get_mut(&conn2).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: npc_id,
                object_id: 1,
                name,
                title: String::new(),
            });
            let handler = QuestRegistry::global().get(qid).expect("registered");
            let mut out = Vec::new();
            let res = handler.run_event(&rt2, st, conn2, ch2, npc_id as i32, ev, &mut out);
            assert!(res.is_some(), "Q{qid} event {ev} at npc {npc_id} must run");
            out
        };
        let run_kill = |st: &mut WorldState, qid: i32, mob_id: i32| -> Vec<OutboundCmd> {
            let handler = QuestRegistry::global().get(qid).expect("registered");
            let mut out = Vec::new();
            let ran = handler.run_kill(
                &rt2.world_data,
                &rt2.store,
                st,
                conn2,
                ch2,
                mob_id,
                QuestHookTarget {
                    npc_object_id: None,
                    source_id: None,
                    damage: 0,
                    skill_id: 0,
                    is_party_credit: false,
                },
                &mut out,
            );
            assert!(ran, "Q{qid} kill of mob {mob_id} must run");
            out
        };
        let assert_cond = |st: &WorldState, qid: i32, want: i32| {
            let row = quest_record(&st.sessions[&conn2].quest_states, qid)
                .unwrap_or_else(|| panic!("Q{qid} row missing"));
            assert_eq!(row.state, "started", "Q{qid} must be started");
            assert_eq!(quest_cond(row), want, "Q{qid} cond mismatch");
        };

        // Q241 full compressed 16-cond transition chain.
        let out = run_ev(&mut st2, 241, 8739, "start");
        assert_cond(&st2, 241, 1);
        assert!(extract_marks(conn2, &out).is_empty(), "Q241 accept (cond=1) must not emit mark");

        let out = run_ev(&mut st2, 241, 7753, "gabrielle");
        assert_cond(&st2, 241, 2);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=2 (Gabrielle)");

        let out = run_ev(&mut st2, 241, 7754, "gilmore");
        assert_cond(&st2, 241, 3);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=3 (Gilmore)");

        let out = run_kill(&mut st2, 241, 5113); // Baraham -> Legend of Seventeen, cond 3 -> 4
        assert_cond(&st2, 241, 4);
        assert!(extract_marks(conn2, &out).is_empty(), "Q241 cond=4 (Baraham drop) must not emit mark");

        let out = run_ev(&mut st2, 241, 8739, "talien_legend");
        assert_cond(&st2, 241, 5);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=5 (Talien legend)");

        for i in 0..10 {
            let out = run_kill(&mut st2, 241, 244); // Malruk Succubus -> claw stays cond=5
            assert_cond(&st2, 241, 5);
            assert!(extract_marks(conn2, &out).is_empty(), "Q241 claw drop #{i} must not emit mark");
        }
        let out = run_ev(&mut st2, 241, 8042, "kantabilon_crystal");
        assert_cond(&st2, 241, 6);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=6 (Kantabilon)");

        let out = run_ev(&mut st2, 241, 8739, "talien_crystal");
        assert_cond(&st2, 241, 7);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=7 (Talien crystal)");

        let out = run_ev(&mut st2, 241, 7692, "stedmiel_book");
        assert_cond(&st2, 241, 8);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=8 (Stedmiel)");

        let out = run_ev(&mut st2, 241, 8739, "talien_poetry");
        assert_cond(&st2, 241, 9);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=9 (Talien poetry)");

        let out = run_ev(&mut st2, 241, 8742, "virgil_start");
        assert_cond(&st2, 241, 10);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=10 (Virgil)");

        let out = run_ev(&mut st2, 241, 8744, "ogmar");
        assert_cond(&st2, 241, 11);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=11 (Ogmar)");

        for i in 0..5 {
            let out = run_kill(&mut st2, 241, 1508); // Splinter Stakato -> moss stays cond=11
            assert_cond(&st2, 241, 11);
            assert!(extract_marks(conn2, &out).is_empty(), "Q241 moss drop #{i} must not emit mark");
        }
        let out = run_ev(&mut st2, 241, 8336, "rahorakti_med");
        assert_cond(&st2, 241, 12);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=12 (Rahorakti)");

        let out = run_ev(&mut st2, 241, 8743, "kasandra_heal");
        assert_cond(&st2, 241, 13);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=13 (Kasandra)");

        let out = run_ev(&mut st2, 241, 8742, "virgil_caradine");
        assert_cond(&st2, 241, 14);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=14 (Virgil -> Caradine)");

        let out = run_ev(&mut st2, 241, 8740, "caradine_noel");
        assert_cond(&st2, 241, 15);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=15 (Caradine -> Noel)");

        // Grant non-quest crafting reagents required by Noel (5 Lunargent, 1 Hellfire Oil).
        add_item(6029, 5);
        add_item(6033, 1);
        let out = run_ev(&mut st2, 241, 8272, "noel_supply");
        assert_cond(&st2, 241, 16);
        assert_eq!(extract_marks(conn2, &out), vec![241], "Q241 cond=16 (Noel reagents)");

        let out = run_ev(&mut st2, 241, 8740, "finish");
        assert!(
            quest_record(&st2.sessions[&conn2].quest_states, 241)
                .is_some_and(|r| r.state == "completed"),
            "Q241 must be completed"
        );
        assert!(extract_marks(conn2, &out).is_empty(), "Q241 completion must not emit mark");

        // Q246 full compressed 4-cond transition chain (prereq: Caradine's Letter 7678).
        add_item(7678, 1);
        let out = run_ev(&mut st2, 246, 8740, "start");
        assert_cond(&st2, 246, 1);
        assert!(extract_marks(conn2, &out).is_empty(), "Q246 accept (cond=1) must not emit mark");

        let out = run_ev(&mut st2, 246, 8741, "ossian_start");
        assert_cond(&st2, 246, 2);
        assert_eq!(extract_marks(conn2, &out), vec![246], "Q246 cond=2 (Ossian start)");

        let out = run_kill(&mut st2, 246, 1541); // Pilgrim -> Waterbinder stays cond=2
        assert_cond(&st2, 246, 2);
        assert!(extract_marks(conn2, &out).is_empty(), "Q246 Waterbinder drop must not emit mark");
        let out = run_kill(&mut st2, 246, 1544); // Judge -> EverGreen stays cond=2
        assert_cond(&st2, 246, 2);
        assert!(extract_marks(conn2, &out).is_empty(), "Q246 EverGreen drop must not emit mark");

        let out = run_ev(&mut st2, 246, 8741, "ossian_barakiel");
        assert_cond(&st2, 246, 3);
        assert_eq!(extract_marks(conn2, &out), vec![246], "Q246 cond=3 (Ossian Barakiel)");

        let out = run_kill(&mut st2, 246, 10325); // Barakiel -> Rain Song stays cond=3
        assert_cond(&st2, 246, 3);
        assert!(extract_marks(conn2, &out).is_empty(), "Q246 Rain Song drop must not emit mark");

        let out = run_ev(&mut st2, 246, 8741, "ossian_box");
        assert_cond(&st2, 246, 4);
        assert_eq!(extract_marks(conn2, &out), vec![246], "Q246 cond=4 (Ossian Relic Box)");

        let out = run_ev(&mut st2, 246, 7721, "finish");
        assert!(
            quest_record(&st2.sessions[&conn2].quest_states, 246)
                .is_some_and(|r| r.state == "completed"),
            "Q246 must be completed"
        );
        assert!(extract_marks(conn2, &out).is_empty(), "Q246 completion must not emit mark");

        // Verify padded/decimal cond strings parse consistently between prev_cond and next_cond.
        let mut out = Vec::new();
        let step_padded = |cond: &str| QuestStepSpec {
            status: QuestStatus::Started,
            variables: [("cond".to_string(), cond.to_string())].into_iter().collect(),
            takes: vec![],
            gives: vec![],
            exp: 0,
            sp: 0,
            beginner_received: None,
        };
        let row_init = apply_step_with_extras_and_notify(
            &rt2.world_data,
            &rt2.store,
            &mut st2,
            conn2,
            ch2,
            10,
            None,
            &step_padded("2"),
            &QuestStepExtras::default(),
            None,
            &mut out,
        )
        .unwrap();
        assert_eq!(extract_marks(conn2, &out), vec![10]);
        let row_rec = CharacterQuestRecord {
            quest_id: 10,
            state: row_init.state,
            variables: row_init.variables,
        };
        out.clear();
        let row_ws = apply_step_with_extras_and_notify(
            &rt2.world_data,
            &rt2.store,
            &mut st2,
            conn2,
            ch2,
            10,
            Some(&row_rec),
            &step_padded(" 3 "),
            &QuestStepExtras::default(),
            None,
            &mut out,
        )
        .unwrap();
        assert_eq!(extract_marks(conn2, &out), vec![10], "padded cond ' 3 ' must match next_cond=3");
        let row_rec2 = CharacterQuestRecord {
            quest_id: 10,
            state: row_ws.state,
            variables: row_ws.variables,
        };
        out.clear();
        apply_step_with_extras_and_notify(
            &rt2.world_data,
            &rt2.store,
            &mut st2,
            conn2,
            ch2,
            10,
            Some(&row_rec2),
            &step_padded(" 3.0 "),
            &QuestStepExtras::default(),
            None,
            &mut out,
        )
        .unwrap();
        assert!(extract_marks(conn2, &out).is_empty(), "' 3 ' -> ' 3.0 ' must not re-emit mark");
    }
}
