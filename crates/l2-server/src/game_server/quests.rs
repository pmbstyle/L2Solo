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
    evaluate_clan_sp_reward, ALLIANCE_DROP_CHANCE, ALLIANCE_HERBS, ALLIANCE_NPC_KALIS,
    ALLIANCE_NPC_RODEMAI, ALLIANCE_SP_REWARD, AMBITION_EGGS, AMBITION_GOLEM, AMBITION_ID,
    AMBITION_KILL_NPCS, AMBITION_SP_REWARD, CLAN_QUEST_EXP_REWARD,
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
    const Q501_NPCS: [i32; 2] = [ALLIANCE_NPC_RODEMAI as i32, ALLIANCE_NPC_KALIS as i32];
    const Q501_START_NPCS: [i32; 1] = [ALLIANCE_NPC_RODEMAI as i32];
    const Q501_KILL_NPCS: [i32; 3] = [
        ALLIANCE_HERBS[0].npc_id as i32,
        ALLIANCE_HERBS[1].npc_id as i32,
        ALLIANCE_HERBS[2].npc_id as i32,
    ];
    const Q503_NPCS: [i32; 4] = [7760, 7645, 7764, 7868];
    const Q503_START_NPCS: [i32; 1] = [7760];
    const Q503_KILL_NPCS: [i32; 9] = [
        AMBITION_KILL_NPCS[0] as i32,
        AMBITION_KILL_NPCS[1] as i32,
        AMBITION_KILL_NPCS[2] as i32,
        AMBITION_KILL_NPCS[3] as i32,
        AMBITION_KILL_NPCS[4] as i32,
        AMBITION_KILL_NPCS[5] as i32,
        AMBITION_KILL_NPCS[6] as i32,
        AMBITION_KILL_NPCS[7] as i32,
        AMBITION_KILL_NPCS[8] as i32,
    ];

    fn min_clan_level(quest_id: i32) -> Option<i32> {
        match quest_id {
            Self::Q501_ID => Some(3),
            Self::Q503_ID => Some(4),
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

    fn step_with(
        status: QuestStatus,
        cond: &str,
        takes: Vec<(i32, i64)>,
        gives: Vec<(i32, i64)>,
        sp: i64,
    ) -> QuestStepSpec {
        let mut variables = BTreeMap::new();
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
            (Self::Q501_ID, 7759, "exchange") => true,
            (Self::Q503_ID, 7760, "start" | "accept" | "complete") => true,
            (Self::Q503_ID, 7645, "martien") => true,
            (Self::Q503_ID, 7764, "balthazar") => true,
            (Self::Q503_ID, 7868, "rodemai") => true,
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
            (Self::Q501_ID, QuestStatus::Started, 7759) => {
                if Self::q501_has_herbs_and_blood(ctx) {
                    QuestOutcome::HtmlOnly {
                        html: "<html><body>Witch Kalis:<br>You have all the ingredients.<br><a action=\"bypass -h quest 501 exchange\">Brew Potion and receive Voucher of Faith</a></body></html>".to_string(),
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
                html: "<html><body>Sir Gustav Athebaldt:<br>Follow my letters to Martien, Balthazar, and Sir Kristof Rodemai, then return with the Scepter of Judgment.</body></html>".to_string(),
            },
            (Self::Q503_ID, QuestStatus::Started, 7645) if Self::q503_has_eggs(ctx) => {
                QuestOutcome::HtmlOnly {
                    html: "<html><body>Martien:<br>You have collected the required wyrm and drake eggs.<br><a action=\"bypass -h quest 503 martien\">Deliver eggs</a></body></html>".to_string(),
                }
            }
            (Self::Q503_ID, QuestStatus::Started, 7764) if Self::q503_has_golem_items(ctx) => {
                QuestOutcome::HtmlOnly {
                    html: "<html><body>Balthazar:<br>You have the Titan's Powerstones and Nebulite Crystals.<br><a action=\"bypass -h quest 503 balthazar\">Deliver materials</a></body></html>".to_string(),
                }
            }
            (Self::Q503_ID, QuestStatus::Started, 7868)
                if ctx.item_counts.get(&3868).copied().unwrap_or(0) >= 1 =>
            {
                QuestOutcome::HtmlOnly {
                    html: "<html><body>Sir Kristof Rodemai:<br>Take the Scepter of Judgment back to Sir Gustav Athebaldt.<br><a action=\"bypass -h quest 503 rodemai\">Receive Scepter of Judgment</a></body></html>".to_string(),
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
        match (self.quest_id, ctx.status, event) {
            (Self::Q501_ID, QuestStatus::Created, "accept") => QuestOutcome::ApplyStep {
                step: Self::step_with(QuestStatus::Started, "1", vec![], vec![], 0),
                sound: Some("ItemSound.quest_accept"),
                html: Some("<html><body>Sir Kristof Rodemai:<br>Seek Witch Kalis and gather the three herbs and Blood of Eva.</body></html>".to_string()),
                retalk: false,
            },
            (Self::Q501_ID, QuestStatus::Started, "exchange") if Self::q501_has_herbs_and_blood(ctx) => {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        QuestStatus::Started,
                        "2",
                        vec![(3832, 1), (3833, 1), (3834, 1), (3835, 1)],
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
                        QuestStatus::Started,
                        "3",
                        takes,
                        vec![(3868, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_middle"),
                    html: Some("<html><body>Balthazar:<br>Deliver this third letter to Sir Kristof Rodemai.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q503_ID, QuestStatus::Started, "rodemai")
                if ctx.item_counts.get(&3868).copied().unwrap_or(0) >= 1 =>
            {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
                        QuestStatus::Started,
                        "4",
                        vec![(3868, 1)],
                        vec![(3869, 1)],
                        0,
                    ),
                    sound: Some("ItemSound.quest_middle"),
                    html: Some("<html><body>Sir Kristof Rodemai:<br>Bring this Scepter of Judgment back to Sir Gustav Athebaldt.</body></html>".to_string()),
                    retalk: false,
                }
            }
            (Self::Q503_ID, QuestStatus::Started, "complete")
                if ctx.item_counts.get(&3869).copied().unwrap_or(0) >= 1 =>
            {
                QuestOutcome::ApplyStep {
                    step: Self::step_with(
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
        match self.quest_id {
            Self::Q501_ID => {
                let Some(herb) = ALLIANCE_HERBS.iter().find(|h| h.npc_id as i32 == npc_id) else {
                    return QuestOutcome::None;
                };
                if ctx.item_counts.get(&(herb.item_id as i32)).copied().unwrap_or(0) >= 1 {
                    return QuestOutcome::None;
                }
                if rng() < ALLIANCE_DROP_CHANCE {
                    QuestOutcome::ApplyStep {
                        step: Self::step_with(
                            QuestStatus::Started,
                            ctx.variables.get("cond").map(String::as_str).unwrap_or("1"),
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
                let drop = match npc_id {
                    137 => Some((3841, 10)),
                    243 => Some((3842, 10)),
                    654 | 656 | 668 => Some((3846, 10)),
                    _ => None,
                };
                let Some((item_id, cap)) = drop else {
                    return QuestOutcome::None;
                };
                if ctx.item_counts.get(&item_id).copied().unwrap_or(0) >= cap {
                    return QuestOutcome::None;
                }
                if rng() < 0.5 {
                    QuestOutcome::ApplyStep {
                        step: Self::step_with(
                            QuestStatus::Started,
                            ctx.variables.get("cond").map(String::as_str).unwrap_or("1"),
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

/// Checks whether `char_id` is the leader of a clan meeting the minimum level for Q501/Q503.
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

pub(super) fn quest_cond(row: &CharacterQuestRecord) -> i32 {
    row.variables
        .get("cond")
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|n| n.is_finite())
        .map(|n| n as i32)
        .unwrap_or(0)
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

fn talk_quests_for_npc<'a>(
    npc_id: i32,
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    quest_states: &[CharacterQuestRecord],
    quest_adena: f64,
) -> Vec<&'a dyn QuestHandler> {
    let reg = QuestRegistry::global();
    let mut out = Vec::new();
    for handler in reg.for_npc(npc_id) {
        let row = quest_record(quest_states, handler.id());
        let is_started = row.is_some_and(|r| r.state == "started");
        let is_completed = row.is_some_and(|r| r.state == "completed");
        if !is_started && !is_completed && !handler.start_npcs().contains(&npc_id) {
            continue;
        }
        let Some(ctx) = build_actor_context(store, char_id, row, quest_adena) else {
            continue;
        };
        if handler.can_talk_with_states(&ctx, npc_id, quest_states) {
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
    for handler in reg.for_npc(npc_id) {
        let Some(row) = quest_record(&session.quest_states, handler.id()) else {
            continue;
        };
        if row.state != "started" {
            continue;
        }
        let Some(ctx) = build_actor_context(store, char_id, Some(row), quest_adena) else {
            continue;
        };
        if handler.can_talk_with_states(&ctx, npc_id, &session.quest_states) {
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
        let links: String = {
            let sess = state.sessions.get(&conn_id).unwrap();
            choices
                .iter()
                .map(|q| {
                    let ev = if quest_record(&sess.quest_states, q.id())
                        .is_some_and(|r| r.state == "started")
                    {
                        "show_quest"
                    } else {
                        "start"
                    };
                    format!(
                        r#"<a action="bypass -h quest {} {ev}">{}</a><br>"#,
                        q.id(),
                        q.name()
                    )
                })
                .collect()
        };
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
    if let Err(reason) = check_clan_quest_eligibility(&runtime.store, char_id, quest_id) {
        let msg = match reason {
            "not_leader" => "<html><body>Only a clan leader may undertake or complete this clan quest.</body></html>",
            "clan_level_too_low" => "<html><body>Your clan level is too low for this clan quest.</body></html>",
            _ => "<html><body>You must lead a qualifying clan to undertake this clan quest.</body></html>",
        };
        send_npc_html(&mut state.sessions, conn_id, talk.object_id, msg, outbound);
        return;
    }

    let html_opt = if event_name == "show_quest" {
        let can_show = {
            let sess = state.sessions.get(&conn_id).unwrap();
            let row = quest_record(&sess.quest_states, quest_id);
            build_actor_context(
                &runtime.store,
                char_id,
                row,
                effective_quest_adena_rate(&state.sim.config.general),
            )
                .is_some_and(|ctx| handler.can_talk_with_states(&ctx, npc_id, &sess.quest_states))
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
/// template id is passed to handlers; the world object id is kept for future
/// spawn-ownership checks.
#[allow(clippy::too_many_arguments)]
pub(super) fn on_summon_death(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    pet_self_id: u32,
    _pet_object_id: u32,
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
            npc_object_id: Some(_pet_object_id),
            source_id: None,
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

        // onSummonDeath: pet self id reaches the handler.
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
    fn registry_activates_all_190_c4_quests_with_zero_disabled() {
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
            190,
            "expected all 190 active quests registered in QuestRegistry, got {}",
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
        // 5 beginner + 36 low-level + 82 scripted + 27 mid + 25 second-prof + 5 forest + 7 recipe + 1 third-prof + 2 clan = 190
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
        let third_prof = usize::from(active_ids.contains(&1001));
        let clan = usize::from(active_ids.contains(&501)) + usize::from(active_ids.contains(&503));
        assert_eq!(
            (beginner, low_level, scripted, mid, second_prof, forest, recipe, third_prof, clan),
            (5, 36, 82, 27, 25, 5, 7, 1, 2),
            "per-family active quest counts mismatch"
        );

        // Representative NPCs across every family must be exposed by handles_npc.
        for npc_id in [7029u32, 7141, 7010, 7417, 7115, 7731, 7648, 7103, 8340, 7862, 90002, 7070, 7756] {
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
        assert_eq!(active_quest_entries_with_items(&[row228], &q228_items), vec![228, 5]);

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
}
