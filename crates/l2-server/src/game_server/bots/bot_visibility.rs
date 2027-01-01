//! Hot living-world bot visibility: cached bot actor views, AoI sync, and
//! player-facing bot broadcasts (movement, stores, combat, death/revive).

use std::collections::HashMap;

use l2_c4_protocol::economy_responses::{
    encode_private_store_list_buy, encode_private_store_list_sell, PS_LIST_BUY_F64_STRIDE,
    PS_LIST_SELL_F64_STRIDE,
};
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_attack, encode_console_text, encode_die, encode_join_party,
    encode_magic_skill_launched, encode_move_to_location, encode_private_store_buy_msg,
    encode_private_store_msg, encode_recipe_shop_msg, encode_revive, encode_skill_started,
    encode_social_action, encode_speak, encode_stop_move, encode_teleport_to_location,
    ConsoleParam,
};
use l2_c4_protocol::social_responses::encode_relation_changed;
use l2_c4_protocol::wire::js_num_to_wire_i32;
use l2_hot_combat_core::{
    attack_times, calc_skill_hit_time, calc_skill_mp_cost, calc_skill_reuse_ms, distance_2d,
    is_facing, is_within_range, magic_critical_rate, position_context, resolve_magic_skill_hit,
    resolve_melee_hit, DamageTrait, MagicSkillAttacker, MagicSkillDefender, MeleeAttacker,
    MeleeDefender, PvpDamageKind,
};
use l2_hot_world_core::{EntitySpec, FLAG_ALIVE, FLAG_BOT};
use l2_skills_core::skill_rules::{resolve_rule, SkillSemantic};
use l2_spot_eval_core::town_ways::flat_dist;
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::LoadedWorldData;
use crate::persistence::{AddItemSpec, CharacterRecord, ItemRecord, WorldStore};

use super::living_world::{BotState, LivingWorld, SimClan};
use crate::game_server::*;

/// Extra distance beyond the AoI radius where a bot is kept hot, so a player
/// walking toward a bot receives its CharInfo the moment it enters the view.
pub(super) const BOT_AOI_MARGIN: f64 = 768.0;
/// Maximum 3D distance from a triggering hunting party member for atomic AoI
/// co-promotion into `hot_world` + `aoi_grid` (matches C4 party range).
const PARTY_AOI_COPROMOTE_RADIUS: f64 = 1500.0;
/// How long a slain bot stays down before reviving in place.
pub(super) const BOT_REVIVE_MS: u64 = 8_000;
/// Delay between taking damage and the bot retaliating swing.
const BOT_RETALIATE_DELAY_MS: u64 = 250;
/// Stop retaliating when no damage has landed for this long.
const BOT_RETALIATE_IDLE_MS: u64 = 12_000;
/// Re-check interval while a bot target is out of attack range.
const BOT_RETALIATE_RECHECK_MS: u64 = 350;
/// Maximum distance for opening or buying from a bot merchant window
/// (matches the 150-unit player store interaction range).
const BOT_STORE_INTERACT_RANGE: f64 = 150.0;
/// `SystemMessage` text id used for player-facing trade notifications.
const SYSMSG_S1_S2: i32 = 614;

/// What a player `Action` click on a visible bot should do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::game_server) enum BotClick {
    Selected,
    Attack,
    StoreOpened,
    Rejected,
}

/// Visibility state owned by `LivingWorld` so no existing `WorldState`
/// construction sites (tests included) need new fields.
#[derive(Default)]
pub(in crate::game_server) struct BotVisibility {
    /// Bots currently registered in `hot_world` + `aoi_grid` because a player
    /// is near them. This map is the authoritative tracked-bot set.
    tracked: HashMap<i64, BotTrack>,
    /// Cached per-bot actor view built from the persisted `CharacterRecord`
    /// (real equipment, title, clan, speeds). Rebuilt only when level or clan
    /// changes, never per tick or per packet.
    views: HashMap<i64, BotActorView>,
    /// Bots that recently took player damage and are retaliating.
    retaliation: HashMap<i64, BotRetaliation>,
    /// Active hot PvE combat state for AoI-visible hunting bots.
    pub(super) pve: HashMap<i64, super::hot_bot_combat::BotPveState>,
    /// Bots currently executing a hot bot-only party follow leg owned by `hot_bot_combat`.
    party_follow: std::collections::HashSet<i64>,
    /// Next epoch-ms timestamp when a party companion may run geodata A* fallback.
    pub(super) companion_next_path_ms: HashMap<i64, i64>,
    /// Party companions that joined while on a town/shopping errand and owe a one-time
    /// `CHAT_PARTY` prompt asking the human player to handle town runs.
    pub(super) companion_pending_errand: std::collections::HashSet<i64>,
    /// Active buff/song/dance entries tracked on hot bot companions (monotonic ms)
    /// so party buffers/bards refresh missing/expiring buffs instead of spamming.
    pub(super) companion_buffs: HashMap<i64, Vec<l2_bot_party_core::support_revival::SupportEffectEntry>>,
    /// Scratch set reused by `refresh_all_aoi` to avoid per-refresh allocs.
    pub(super) scratch_desired_bots: std::collections::HashSet<i64>,
    pub(super) scratch_arrived_bots: Vec<i64>,
    pub(super) scratch_departed_bots: Vec<i64>,
    pub(super) scratch_pve_ids: Vec<i64>,
    pub(super) pve_cursor: usize,
}

impl BotVisibility {
    pub(super) fn is_tracked(&self, bot_id: i64) -> bool {
        self.tracked.contains_key(&bot_id)
    }

    pub(super) fn tracked_is_empty(&self) -> bool {
        self.tracked.is_empty()
    }

    pub(super) fn tracked_len(&self) -> usize {
        self.tracked.len()
    }

    #[cfg(test)]
    pub(super) fn tracked_bot_ids(&self) -> Vec<i64> {
        let mut ids: Vec<i64> = self.tracked.keys().copied().collect();
        // Deterministic ordering so RNG draws and mob target selection never depend on HashMap hash seed.
        ids.sort_unstable();
        ids
    }

    pub(super) fn take_sorted_tracked_ids_buf(&mut self) -> Vec<i64> {
        let mut ids = std::mem::take(&mut self.scratch_pve_ids);
        ids.clear();
        ids.extend(self.tracked.keys().copied());
        // Deterministic ordering so RNG draws and mob target selection never depend on HashMap hash seed.
        ids.sort_unstable();
        ids
    }

    pub(super) fn restore_sorted_tracked_ids_buf(&mut self, buf: Vec<i64>) {
        self.scratch_pve_ids = buf;
    }

    pub(super) fn is_retaliating(&self, bot_id: i64) -> bool {
        self.retaliation.contains_key(&bot_id)
    }

    pub(super) fn is_pve_active(&self, bot_id: i64) -> bool {
        self.pve.get(&bot_id).is_some_and(|p| p.is_controlling())
    }

    pub(super) fn is_party_follow_active(&self, bot_id: i64) -> bool {
        self.party_follow.contains(&bot_id)
    }

    pub(super) fn is_hot_movement_owned(&self, bot_id: i64) -> bool {
        self.is_pve_active(bot_id) || self.is_party_follow_active(bot_id)
    }

    pub(super) fn set_party_follow_active(&mut self, bot_id: i64, active: bool) {
        if active {
            self.party_follow.insert(bot_id);
        } else {
            self.party_follow.remove(&bot_id);
        }
    }

    pub(super) fn clear_party_follow_active(&mut self, bot_id: i64) -> bool {
        self.party_follow.remove(&bot_id)
    }

    pub(super) fn mark_bot_revived(&mut self, bot_id: i64) {
        if let Some(track) = self.tracked.get_mut(&bot_id) {
            track.was_dead = false;
            track.last_target = None;
            track.cp = track.max_cp;
        }
        self.party_follow.remove(&bot_id);
    }

    pub(super) fn invalidate_view(&mut self, bot_id: i64) {
        self.views.remove(&bot_id);
    }

    #[cfg(test)]
    pub(super) fn set_retaliation_next_action_for_test(&mut self, bot_id: i64, next_action_ms: u64) {
        if let Some(entry) = self.retaliation.get_mut(&bot_id) {
            entry.next_action_ms = next_action_ms;
        }
    }

    #[cfg(test)]
    pub(super) fn set_view_skill_range_for_test(&mut self, bot_id: i64, range: f64) {
        if let Some(v) = self.views.get_mut(&bot_id) {
            if let Some(s) = v.skill.as_mut() {
                s.range = range;
            }
        }
    }

    pub(super) fn view_pve_snapshot(&self, bot_id: i64) -> Option<BotPveActorSnap> {
        let v = self.views.get(&bot_id)?;
        Some(BotPveActorSnap {
            class_id: u32::try_from(v.view.class_id).unwrap_or(0),
            level: v.view.level,
            radius: v.view.radius,
            run_speed: v.view.run_speed,
            cast_spd: v.view.cast_spd,
            p_atk: v.view.combat.p_atk,
            p_atk_rnd: v.view.combat.p_atk_rnd,
            m_atk: v.view.combat.m_atk,
            p_def: v.view.combat.p_def,
            accur: v.view.combat.accur,
            crit_rate: v.view.combat.crit_rate,
            crit_damage_mul: v.view.combat.crit_damage_mul,
            crit_damage_add: v.view.combat.crit_damage_add,
            m_crit_rate_mul: v.view.combat.m_crit_rate_mul,
            m_crit_rate_add: v.view.combat.m_crit_rate_add,
            wit: v.view.combat.wit,
            atk_spd: v.view.combat.atk_spd,
            reuse_delay: v.view.combat.reuse_delay,
            attack_range: v.view.combat.attack_range,
            weapon_kind: v.view.combat.weapon_kind,
            weapon_grade_flag: v.weapon_grade_flag,
            skill: v.skill,
        })
    }

    pub(super) fn view_damage_modifiers(
        &self,
        bot_id: i64,
    ) -> Option<&l2_hot_combat_core::DamageModifierStats> {
        self.views.get(&bot_id).map(|v| &v.view.combat.damage_modifiers)
    }

    pub(super) fn view_support_skills(&self, bot_id: i64) -> Option<&BotSupportSkills> {
        self.views.get(&bot_id).map(|v| &v.support_skills)
    }

    pub(super) fn view_run_speed(&self, bot_id: i64) -> Option<i32> {
        self.views
            .get(&bot_id)
            .map(|v| v.view.run_speed)
            .filter(|&spd| spd > 0)
    }

    pub(super) fn set_tracked_pos_and_target(
        &mut self,
        bot_id: i64,
        pos: (i32, i32, i32),
        target: Option<(i32, i32, i32)>,
        head: i32,
    ) {
        if let Some(track) = self.tracked.get_mut(&bot_id) {
            track.last_pos = Some(pos);
            track.last_target = target;
            track.head = head;
        }
    }

    pub(super) fn set_tracked_pos_and_head(
        &mut self,
        bot_id: i64,
        pos: (i32, i32, i32),
        head: i32,
    ) {
        if let Some(track) = self.tracked.get_mut(&bot_id) {
            track.last_pos = Some(pos);
            track.head = head;
        }
    }

    pub(super) fn tracked_head(&self, bot_id: i64) -> i32 {
        self.tracked.get(&bot_id).map_or(0, |t| t.head)
    }

    pub(super) fn set_tracked_head(&mut self, bot_id: i64, head: i32) {
        if let Some(track) = self.tracked.get_mut(&bot_id) {
            track.head = head;
        }
    }

    pub(super) fn take_tracked_target(&mut self, bot_id: i64) -> bool {
        self.tracked
            .get_mut(&bot_id)
            .is_some_and(|t| t.last_target.take().is_some())
    }

    pub(super) fn set_tracked_cp(&mut self, bot_id: i64, cp: f64, max_cp: f64) {
        if let Some(track) = self.tracked.get_mut(&bot_id) {
            track.cp = cp;
            track.max_cp = max_cp;
        }
    }

    #[cfg(test)]
    pub(super) fn tracked_cp(&self, bot_id: i64) -> Option<(f64, f64)> {
        self.tracked.get(&bot_id).map(|t| (t.cp, t.max_cp))
    }

    #[cfg(test)]
    pub(super) fn tracked_last_target(&self, bot_id: i64) -> Option<(i32, i32, i32)> {
        self.tracked.get(&bot_id).and_then(|t| t.last_target)
    }

    #[cfg(test)]
    pub(super) fn insert_test_tracked(&mut self, bot_id: i64) {
        self.tracked.insert(
            bot_id,
            BotTrack {
                last_target: None,
                last_pos: None,
                last_store: None,
                was_dead: false,
                head: 0,
                cp: 0.0,
                max_cp: 0.0,
                last_geo_snap_epoch: 0,
            },
        );
    }

    #[cfg(test)]
    pub(super) fn insert_test_view(&mut self, bot_id: i64, view: BotActorView) {
        self.views.insert(bot_id, view);
    }

    #[cfg(test)]
    pub(super) fn insert_test_retaliation(
        &mut self,
        bot_id: i64,
        attacker_char_id: i64,
        next_action_ms: u64,
        expires_at_ms: u64,
    ) {
        self.retaliation.insert(
            bot_id,
            BotRetaliation {
                attacker_char_id,
                next_action_ms,
                expires_at_ms,
                pending: None,
            },
        );
    }

    pub(super) fn clear(&mut self) {
        self.tracked.clear();
        self.views.clear();
        self.retaliation.clear();
        self.pve.clear();
        self.party_follow.clear();
        self.companion_next_path_ms.clear();
        self.companion_pending_errand.clear();
        self.companion_buffs.clear();
        self.scratch_desired_bots.clear();
        self.scratch_arrived_bots.clear();
        self.scratch_departed_bots.clear();
    }
}

/// Cached karma of a visible bot view (0 when untracked).
pub(super) fn bot_view_karma(state: &WorldState, bot_id: i64) -> i32 {
    state
        .sim
        .living
        .bot_visibility
        .view_karma_opt(bot_id)
        .unwrap_or(0)
}

impl BotVisibility {
    pub(super) fn view_karma_opt(&self, bot_id: i64) -> Option<i32> {
        self.views.get(&bot_id).map(|view| view.view.karma)
    }
}

struct BotTrack {
    /// Last destination sent as `MoveToLocation`; `None` while stopped.
    last_target: Option<(i32, i32, i32)>,
    last_pos: Option<(i32, i32, i32)>,
    last_store: Option<(u8, String)>,
    was_dead: bool,
    head: i32,
    cp: f64,
    max_cp: f64,
    last_geo_snap_epoch: u32,
}

/// One bot's persisted inputs fetched in a single locked batch for view rebuild.
struct BotViewSource {
    idx: usize,
    character: Option<CharacterRecord>,
    skills: Vec<(i32, i32, bool)>,
}

#[derive(Clone)]
pub(super) struct BotActorView {
    pub view: PlayerActorView,
    pub weapon_grade_flag: u8,
    pub skill: Option<BotCombatSkill>,
    pub support_skills: BotSupportSkills,
}

#[derive(Clone, Default)]
pub(super) struct BotSupportSkills {
    pub heals: Vec<BotSupportSkill>,
    pub buffs: Vec<BotSupportSkill>,
    pub resurrects: Vec<BotSupportSkill>,
}

#[derive(Clone)]
pub(super) struct BotSupportSkill {
    pub skill_id: u32,
    pub level: i32,
    pub skill_type: String,
    pub is_party: bool,
    pub effect: Option<String>,
    pub effect_type: String,
    pub stack_family: Option<String>,
    pub stack_order: f64,
    pub is_dance: bool,
    pub stat_keys: Vec<String>,
    pub duration_ms: f64,
    pub power: f64,
    pub mana_heal_percent: f64,
    pub base_hit_time: f64,
    pub static_hit_time: bool,
    pub base_reuse: f64,
    pub static_reuse: bool,
    pub mp_cost: f64,
    pub range: f64,
    pub aura_radius: f64,
}

#[derive(Clone, Copy)]
pub(super) struct BotPveActorSnap {
    pub class_id: u32,
    pub level: i32,
    pub radius: f64,
    pub run_speed: i32,
    pub cast_spd: i32,
    pub p_atk: f64,
    pub p_atk_rnd: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub accur: f64,
    pub crit_rate: f64,
    pub crit_damage_mul: f64,
    pub crit_damage_add: f64,
    pub m_crit_rate_mul: f64,
    pub m_crit_rate_add: f64,
    pub wit: i32,
    pub atk_spd: i32,
    pub reuse_delay: f64,
    pub attack_range: f64,
    pub weapon_kind: l2_hot_combat_core::WeaponKind,
    pub weapon_grade_flag: u8,
    pub skill: Option<BotCombatSkill>,
}

#[derive(Clone, Copy)]
pub(super) struct BotCombatSkill {
    pub skill_id: u32,
    pub level: i32,
    pub magic: bool,
    /// Semantic trait used by `HitRules.targetModifier` (elemental weakness
    /// for magic skills, bow/dagger trait for physical ones).
    pub trait_kind: DamageTrait,
    pub power: f64,
    pub magic_level: f64,
    pub level_depend: f64,
    pub rolls_magic: bool,
    pub base_hit_time: f64,
    pub static_hit_time: bool,
    pub base_reuse: f64,
    pub static_reuse: bool,
    pub mp_cost: f64,
    pub range: f64,
}

#[derive(Clone)]
struct BotPendingSkill {
    /// Snapshotted caster target id, name and defensive stats at cast start so
    /// a second attacker cannot retarget the launch or damage mid-cast.
    target_id: u32,
    attacker_char_id: i64,
    attacker_name: String,
    target_level: i32,
    target_m_def: f64,
    land_at_ms: u64,
    skill_id: u32,
    level: i32,
    trait_kind: DamageTrait,
    power: f64,
    magic_level: f64,
    level_depend: f64,
    rolls_magic: bool,
}

struct BotRetaliation {
    attacker_char_id: i64,
    next_action_ms: u64,
    expires_at_ms: u64,
    pending: Option<BotPendingSkill>,
}

/// Melee defender view of a bot target for the player combat path.
#[derive(Clone, Copy)]
pub(in crate::game_server) struct BotMeleeTarget {
    pub dead: bool,
    pub p_def: f64,
    pub evasion: f64,
    pub shield_p_def: f64,
    pub shield_rate: f64,
    pub dex: i32,
    pub head: i32,
}

fn encode_store_msg(bot_id: i32, store_type: u8, title: &str) -> Vec<u8> {
    match store_type {
        3 => encode_private_store_buy_msg(bot_id, title),
        5 => encode_recipe_shop_msg(bot_id, title),
        _ => encode_private_store_msg(bot_id, title),
    }
}

fn store_type_for_bot(bot: &BotState) -> u8 {
    bot_store_state(bot).map_or(0, |(t, _)| t)
}

pub(super) fn bot_store_state(bot: &BotState) -> Option<(u8, String)> {
    if let Some(shop) = &bot.afk_shop {
        if shop.lines.iter().any(|l| l.count > 0) {
            return Some((shop.store_type, shop.title.clone()));
        }
        return None;
    }
    if bot.activity == "crafting" {
        if let Some(craft_shop) = bot
            .extra_stats
            .get("craftShop")
            .and_then(serde_json::Value::as_object)
        {
            if craft_shop
                .get("open")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true)
            {
                let title = craft_shop
                    .get("title")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("Craft");
                return Some((5, title.to_string()));
            }
        }
    }
    let title = bot.merchant_title.as_ref()?;
    if super::living_world::market_stock_for_bot(bot) <= 0 {
        return None;
    }
    Some((1, title.clone()))
}

fn bot_store_revision(bot: &BotState) -> u64 {
    bot.afk_shop
        .as_ref()
        .map_or_else(|| bot.market_revision.max(1), |s| s.revision.max(1))
}

fn bot_wants_move(bot: &BotState) -> bool {
    !bot.dead
        && bot.activity != "merchant"
        && bot.afk_shop.is_none()
        && bot_store_state(bot).is_none()
        && (bot.activity == "party_companion"
            || ((bot.phase == "hot" || bot.activity == "siege")
                && bot.move_ends_ms > bot.move_started_ms))
        && (bot.loc_x, bot.loc_y) != (bot.target_x, bot.target_y)
}

const BOT_ARRIVAL_STOP_RADIUS: f64 = 16.0;
const COMPANION_MOVE_RETARGET_MIN_DIST: f64 = 24.0;

/// Leg a bot is actively walking, or `None` when it stands at its target.
/// Treat `BOT_ARRIVAL_STOP_RADIUS` as arrived and close with StopMove without
/// swallowing legitimate 17..64-unit legs.
fn bot_move_leg(bot: &BotState) -> Option<(i32, i32, i32)> {
    if !bot_wants_move(bot) {
        return None;
    }
    if bot.route.is_empty()
        && flat_dist(
            f64::from(bot.loc_x),
            f64::from(bot.loc_y),
            f64::from(bot.target_x),
            f64::from(bot.target_y),
        ) <= BOT_ARRIVAL_STOP_RADIUS
    {
        return None;
    }
    Some((bot.target_x, bot.target_y, bot.target_z))
}

/// Immediately emits `MoveToLocation (0x01)` or `StopMove (0x47)` for a party
/// companion follow step so viewers never wait for the 1 Hz visibility sync.
pub(super) fn sync_companion_move_event(
    state: &mut WorldState,
    bot_id: i64,
    event: super::CompanionMoveEvent,
    outbound: &mut Vec<OutboundCmd>,
) {
    match event {
        super::CompanionMoveEvent::None => {}
        super::CompanionMoveEvent::Move {
            from,
            target,
            pos,
            head,
        } => {
            let (should_emit, orig) = match state
                .sim
                .living
                .bot_visibility
                .tracked
                .get(&bot_id)
            {
                Some(t) => match t.last_target {
                    None => (true, from),
                    Some(prev) => {
                        let moved_enough = flat_dist(
                            f64::from(prev.0),
                            f64::from(prev.1),
                            f64::from(target.0),
                            f64::from(target.1),
                        ) >= COMPANION_MOVE_RETARGET_MIN_DIST
                            || (i64::from(target.2) - i64::from(prev.2)).abs() >= 32;
                        let reached_prev = prev != target
                            && flat_dist(
                                f64::from(from.0),
                                f64::from(from.1),
                                f64::from(prev.0),
                                f64::from(prev.1),
                            ) <= 16.0;
                        // Already running on the client: use post-step `pos` so retargeting
                        // doesn't jump backward by one tick step; when already at `prev`,
                        // start the short catch-up leg from `from`.
                        let orig = if reached_prev { from } else { pos };
                        (moved_enough || reached_prev, orig)
                    }
                },
                None => (false, from),
            };
            if should_emit {
                let pkt = encode_move_to_location(
                    bot_id as i32,
                    target.0,
                    target.1,
                    target.2,
                    orig.0,
                    orig.1,
                    orig.2,
                );
                broadcast_bot_packet_in_state(state, bot_id, &pkt, outbound);
                state
                    .sim
                    .living
                    .bot_visibility
                    .set_tracked_pos_and_target(bot_id, pos, Some(target), head);
            } else {
                state
                    .sim
                    .living
                    .bot_visibility
                    .set_tracked_pos_and_head(bot_id, pos, head);
            }
        }
        super::CompanionMoveEvent::Stop { pos, head } => {
            if state.sim.living.bot_visibility.take_tracked_target(bot_id) {
                let pkt = encode_stop_move(bot_id as i32, pos.0, pos.1, pos.2, head);
                broadcast_bot_packet_in_state(state, bot_id, &pkt, outbound);
            }
            state
                .sim
                .living
                .bot_visibility
                .set_tracked_pos_and_head(bot_id, pos, head);
        }
    }
}

/// Re-implementation of the private `skills` helper: magic level rolls apply
/// to offensive non-blow magic skills.
fn rolls_magic_level(semantic: &SkillSemantic, magic: bool) -> bool {
    let offensive = semantic.target != "self" && semantic.effect_type.as_deref() != Some("buff");
    magic
        && offensive
        && semantic.skill_type != "blow"
        && !matches!(
            semantic.skill_type.as_str(),
            "effect" | "damageEffect" | "cancel" | "bane" | "aggroRemove" | "aggroReduceChar"
        )
}

/// Threshold (ms) separating core spammable attack skills from long-cooldown
/// finishers (`Shadow Spark`/`Solar Spark` 30s, `Vortex` 60s, elemental combos 3600s).
const BOT_CORE_SKILL_MAX_REUSE_MS: f64 = 20_000.0;

/// Epic raid-boss jewels that must never be seeded onto newly generated bots.
const EPIC_BOSS_JEWEL_IDS: &[u32] = &[6656, 6657, 6658, 6659, 6660, 6661, 6662];

const BOT_HUNT_GEAR_JSON: &str = include_str!("../../../../../data/Bots/hunt/gear.json");

#[derive(serde::Deserialize)]
struct BotHuntGearFile {
    classes: Vec<BotHuntGearClassRow>,
}

#[derive(serde::Deserialize)]
struct BotHuntGearClassRow {
    #[serde(rename = "classId")]
    class_id: u32,
    #[serde(rename = "weaponTiers")]
    weapon_tiers: Vec<(String, Vec<u32>)>,
    #[serde(rename = "armourTiers")]
    armour_tiers: Vec<(String, Vec<u32>)>,
}

struct BotHuntGearTiers {
    weapons: HashMap<String, Vec<u32>>,
    armour: HashMap<String, Vec<u32>>,
}

fn bot_hunt_gear_table() -> &'static HashMap<u32, BotHuntGearTiers> {
    static TABLE: std::sync::OnceLock<HashMap<u32, BotHuntGearTiers>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let parsed: BotHuntGearFile =
            serde_json::from_str(BOT_HUNT_GEAR_JSON).expect("valid data/Bots/hunt/gear.json");
        let mut by_class: HashMap<u32, BotHuntGearTiers> = HashMap::new();
        for row in parsed.classes {
            by_class
                .entry(row.class_id)
                .or_insert_with(|| BotHuntGearTiers {
                    weapons: row.weapon_tiers.into_iter().collect(),
                    armour: row.armour_tiers.into_iter().collect(),
                });
        }
        by_class
    })
}

/// Selects canonical C4 weapon + armor tier keys from `data/Bots/hunt/gear.json`
/// for a seeded bot at `level >= 20`. Returns `None` for Lv 1–19 starters.
fn grade_tier_keys_for_level(level: i32) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match level {
        ..=19 => None,
        20..=29 => Some((&["d-low", "d-top"], &["d-full", "d-body"])),
        30..=39 => Some((&["d-top", "d-low"], &["d-full", "d-body"])),
        40..=45 => Some((&["c-low", "c-top"], &["c-full", "c-body"])),
        46..=51 => Some((&["c-top", "c-low"], &["c-full", "c-body"])),
        52..=56 => Some((&["b-low", "b-top"], &["b-full", "b-body"])),
        57..=60 => Some((&["b-top", "b-low"], &["b-full", "b-body"])),
        61..=67 => Some((&["a-low", "a-top"], &["a-full", "a-body"])),
        68..=75 => Some((&["a-top", "a-low"], &["a-full", "a-body"])),
        76.. => Some((&["s-top", "s-low"], &["s-full", "s-body"])),
    }
}

/// Returns canonical C4 starter or grade-appropriate equipment specs for a bot
/// of `(class_id, level)`, validated against `world.item_wire` and `static_world`.
/// Lv 1–19 bots keep starter items; Lv 20+ bots receive D/C/B/A/S-grade gear
/// matching their class, falling back to starter items if the loaded dataset
/// lacks full item definitions (e.g. minimal unit-test fixtures).
pub(super) fn bot_grade_gear_specs(
    world: &LoadedWorldData,
    class_id: u32,
    level: i32,
) -> Vec<crate::data_loader::StarterItemSpec> {
    let Some((weapon_keys, armour_keys)) = grade_tier_keys_for_level(level) else {
        return world.starter_items_for_class(class_id).to_vec();
    };
    let table = bot_hunt_gear_table();
    let tier = super::living_world::class_lineage(class_id)
        .into_iter()
        .rev()
        .find_map(|cid| table.get(&cid));
    let Some(tier) = tier else {
        return world.starter_items_for_class(class_id).to_vec();
    };

    let pick_first_valid = |map: &HashMap<String, Vec<u32>>, keys: &[&str]| -> Vec<u32> {
        for &key in keys {
            if let Some(ids) = map.get(key) {
                let valid: Vec<u32> = ids
                    .iter()
                    .copied()
                    .filter(|id| {
                        !EPIC_BOSS_JEWEL_IDS.contains(id)
                            && world.item_wire.contains_key(id)
                            && world.static_world.get_item_meta(*id).is_some()
                    })
                    .collect();
                if !valid.is_empty() {
                    return valid;
                }
            }
        }
        Vec::new()
    };

    let weapon_ids = pick_first_valid(&tier.weapons, weapon_keys);
    let armour_ids = pick_first_valid(&tier.armour, armour_keys);
    let has_body = armour_ids.iter().any(|id| {
        world
            .item_wire
            .get(id)
            .is_some_and(|w| w.slot == 10 || w.slot == 15)
    });
    if weapon_ids.is_empty() || !has_body {
        return world.starter_items_for_class(class_id).to_vec();
    }

    let has_two_handed = weapon_ids.iter().any(|id| {
        world.item_wire.get(id).is_some_and(|w| w.slot == 14)
            && world
                .static_world
                .get_item_meta(*id)
                .is_some_and(|m| m.kind.starts_with("Weapon."))
    });
    let mut used_slots = std::collections::HashSet::new();
    let mut specs = Vec::with_capacity(weapon_ids.len() + armour_ids.len());
    for id in weapon_ids.into_iter().chain(armour_ids) {
        let Some(wire) = world.item_wire.get(&id) else {
            continue;
        };
        if has_two_handed && wire.slot == 8 {
            continue;
        }
        if wire.slot != 0 && !used_slots.insert(wire.slot) {
            continue;
        }
        specs.push(crate::data_loader::StarterItemSpec {
            self_id: id,
            name: wire.name.clone(),
            amount: 1,
            equipped: true,
        });
    }
    if specs.is_empty() {
        world.starter_items_for_class(class_id).to_vec()
    } else {
        specs
    }
}

fn starter_fallback_items(world: &LoadedWorldData, class_id: u32, level: i32) -> Vec<ItemRecord> {
    let specs = bot_grade_gear_specs(world, class_id, level);
    if specs.is_empty() {
        return Vec::new();
    }
    let has_two_handed = specs.iter().any(|spec| {
        spec.equipped
            && world
                .item_wire
                .get(&spec.self_id)
                .is_some_and(|w| w.slot == 14)
            && world
                .static_world
                .get_item_meta(spec.self_id)
                .is_some_and(|m| m.kind.starts_with("Weapon."))
    });
    let mut items = Vec::new();
    for (idx, spec) in specs.iter().enumerate() {
        if !spec.equipped {
            continue;
        }
        let wire = world.item_wire.get(&spec.self_id);
        let slot = wire.map(|w| w.slot as i32).unwrap_or(0);
        if has_two_handed && slot == 8 {
            continue;
        }
        items.push(ItemRecord {
            id: (idx as i64) + 1,
            self_id: spec.self_id,
            name: spec.name.clone(),
            amount: 1,
            enchant: 0,
            equipped: true,
            slot,
            class1: wire.map(|w| w.class1).unwrap_or(0),
            class2: wire.map(|w| w.class2).unwrap_or(0),
        });
    }
    items
}

/// Collects all eligible passive skills across the bot's full C4 class lineage
/// up to `level`, keeping the highest rank per skill id.
fn class_passive_skills(world: &LoadedWorldData, class_id: u32, level: i32) -> Vec<(u32, i32)> {
    let cap_level = level.max(1);
    let mut best_by_id: HashMap<u32, i32> = HashMap::new();
    for cid in super::living_world::class_lineage(class_id) {
        for skill in world.base_skills_for_class(cid) {
            if skill.passive {
                best_by_id
                    .entry(skill.self_id)
                    .and_modify(|cur| *cur = (*cur).max(skill.level))
                    .or_insert(skill.level);
            }
        }
        let Some(entries) = world.skill_trees.get(&cid) else {
            continue;
        };
        for entry in entries {
            let Some(def) = world.skill_def(entry.self_id) else {
                continue;
            };
            if !def.passive {
                continue;
            }
            let Some(tree_level) = entry
                .levels
                .iter()
                .filter(|lv| lv.p_level <= cap_level)
                .max_by_key(|lv| lv.level)
            else {
                continue;
            };
            let Some(resolved) = def.resolve_level(tree_level.level) else {
                continue;
            };
            best_by_id
                .entry(entry.self_id)
                .and_modify(|cur| *cur = (*cur).max(resolved))
                .or_insert(resolved);
        }
    }
    let mut out: Vec<(u32, i32)> = best_by_id.into_iter().collect();
    out.sort_unstable_by_key(|&(id, _)| id);
    out
}

fn fallback_character(bot: &BotState, world: &LoadedWorldData) -> CharacterRecord {
    let passive_skills = class_passive_skills(world, bot.class_id, bot.level);
    let (face, hair, hair_color) =
        super::bot_visuals::deterministic_bot_appearance(bot.id, bot.sex);
    CharacterRecord {
        id: bot.id,
        username: bot.account.clone(),
        name: bot.name.clone(),
        title: String::new(),
        class_id: bot.class_id as i32,
        race: bot.race,
        sex: bot.sex,
        face,
        hair,
        hair_color,
        level: bot.level.max(1),
        exp: bot.exp,
        sp: bot.sp,
        hp: bot.hp,
        max_hp: bot.max_hp,
        mp: bot.mp,
        max_mp: bot.max_mp,
        cp: 0.0,
        max_cp: 0.0,
        loc_x: bot.loc_x,
        loc_y: bot.loc_y,
        loc_z: bot.loc_z,
        head: 0,
        pvp: 0,
        pk: 0,
        karma: 0,
        eval_score: 0,
        rec_remain: 0,
        clan_id: bot.clan_id,
        clan_privileges: 0,
        clan_crest_id: 0,
        clan_large_crest_id: 0,
        clan_ally_id: 0,
        clan_ally_crest_id: 0,
        clan_leader_id: 0,
        clan_join_expiry_time: 0,
        clan_create_expiry_time: 0,
        items: starter_fallback_items(world, bot.class_id, bot.level),
        passive_skills,
    }
}

#[derive(Clone, Copy)]
struct BotCombatSkillCandidate {
    skill: BotCombatSkill,
    single_target: bool,
}

fn is_mystic_class(class_id: u32) -> bool {
    matches!(
        super::living_world::class_lineage(class_id).first().copied(),
        Some(10 | 25 | 38 | 49)
    )
}

fn bot_skill_rank(
    cand: BotCombatSkillCandidate,
    is_mystic: bool,
    p_level: i32,
) -> (bool, bool, bool, bool, i64, i64, i32, i32) {
    let skill = cand.skill;
    let core_cd = skill.base_reuse < BOT_CORE_SKILL_MAX_REUSE_MS;
    let role_match = skill.magic == is_mystic;
    let ranged_core = !skill.magic || skill.range >= 400.0;
    let cycle_s = skill.base_reuse.max(skill.base_hit_time).max(1_000.0) / 1_000.0;
    let dps_milli = ((skill.power / cycle_s) * 1_000.0).round() as i64;
    // Within core spammable skills (<20s reuse), rank by power first so higher-tier
    // class nukes (e.g. Necromancer Vampiric Claw pwr 72..108, magic_level 52..74)
    // beat outdated 1st-prof nukes (Blaze pwr 44, magic_level 35), while equal-power
    // nukes (Hurricane 6s vs Vampiric Claw 12s) break ties by sustainable DPS.
    (
        core_cd,
        role_match,
        ranged_core,
        cand.single_target,
        skill.power.round() as i64,
        dps_milli,
        p_level,
        skill.level,
    )
}

/// Builds an unconditional primary PvE bot combat skill from one known/eligible
/// skill id and level, enforcing C4 target-race, seed, reagent, charge, and
/// weapon/shield compatibility gates.
fn offensive_skill_from(
    world: &LoadedWorldData,
    self_id: i32,
    level: i32,
    gear: Option<&super::super::skill_requirements::GearRequirementContext>,
) -> Option<BotCombatSkillCandidate> {
    let skill_id = u32::try_from(self_id).ok()?;
    let def = world.skill_def(skill_id)?;
    if def.passive {
        return None;
    }
    let level_def = def.resolve_level_def(level)?;
    let semantic = resolve_rule(
        self_id,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    if semantic.not_used_in_c4
        || semantic.target != "enemy"
        || !matches!(
            semantic.skill_type.as_str(),
            "damage" | "damageEffect" | "drain" | "fatal"
        )
    {
        return None;
    }
    // Exclude target-race-restricted skills (e.g. Disrupt Undead 1031, Might of
    // Heaven 1028, Holy Strike 49) from unconditional PvE primary attack.
    if semantic.undead_only {
        return None;
    }
    // Exclude elemental-seed combos (1288..=1294) and special conditional skills
    // (HP%-gated, siege/clan-leader/night-gated).
    if semantic.condition.is_some_and(|c| {
        !c.elemental_seeds.is_empty()
            || c.actor_hp_percent_at_most.is_some()
            || c.clan_leader == Some(true)
            || c.siege_attacker == Some(true)
            || c.night == Some(true)
    }) {
        return None;
    }
    // Exclude reagent/item-consuming skills (e.g. Death Spike 1148 requiring
    // Cursed Bone 2508) when bots do not carry/consume reagents in hot PvE.
    if level_def.item_id > 0 || semantic.item_consume_id.is_some_and(|id| id > 0.0) {
        return None;
    }
    // Exclude charge-spending skills that require pre-built sonic/force charges.
    if semantic
        .requires
        .is_some_and(|r| r.charges.is_some_and(|c| c > 0))
    {
        return None;
    }
    let magic = semantic.is_magic.unwrap_or(def.spell);
    let range = semantic
        .cast_range
        .unwrap_or(f64::from(def.distance))
        .max(0.0);
    if matches!(semantic.source_target.as_deref(), Some("aura")) || range <= 0.0 {
        return None;
    }
    if !magic
        && let (Some(req), Some(gear)) = (semantic.requires.as_ref(), gear)
    {
        if let Some(mask) = req.weapons_allowed
            && mask != 0
            && (mask & gear.weapon_mask) == 0
        {
            return None;
        }
        if !req.weapon_kinds.is_empty()
            && !req
                .weapon_kinds
                .iter()
                .any(|wk| wk.eq_ignore_ascii_case(&gear.weapon_kind))
        {
            return None;
        }
        if (req.shield == Some(true) || req.item_kind == Some("shield")) && !gear.has_shield {
            return None;
        }
    }
    let base_hit_time = semantic.hit_time.unwrap_or(f64::from(def.hit_time));
    let base_reuse = semantic
        .reuse_time
        .or_else(|| level_def.reuse.map(f64::from))
        .unwrap_or(f64::from(def.reuse));
    let mp_cost = calc_skill_mp_cost(semantic.mp_consume.unwrap_or(level_def.mp), 1.0, 1.0);
    let single_target = !matches!(
        semantic.source_target.as_deref(),
        Some("area" | "aura" | "fan" | "front_area")
    );
    Some(BotCombatSkillCandidate {
        skill: BotCombatSkill {
            skill_id,
            level: level_def.level,
            magic,
            trait_kind: DamageTrait::from_trait_name(&semantic.trait_name),
            power: semantic.power.unwrap_or(level_def.power),
            magic_level: semantic.magic_level.unwrap_or(0.0),
            level_depend: semantic.level_depend.unwrap_or(0.0),
            rolls_magic: rolls_magic_level(&semantic, magic),
            base_hit_time,
            static_hit_time: semantic.static_hit_time,
            base_reuse,
            static_reuse: semantic.static_reuse,
            mp_cost,
            range,
        },
        single_target,
    })
}

/// Derives the best unconditional PvE class-tree offensive skill across the
/// bot's full C4 class lineage up to `level`, preferring spammable core nukes
/// (`base_reuse < 20_000 ms`) ranked by sustainable DPS over long-cooldown finishers.
fn class_offensive_skill(
    world: &LoadedWorldData,
    class_id: u32,
    level: i32,
    gear: Option<&super::super::skill_requirements::GearRequirementContext>,
) -> Option<BotCombatSkillCandidate> {
    let cap_level = level.max(1);
    let is_mystic = is_mystic_class(class_id);
    let mut best: Option<(i32, BotCombatSkillCandidate)> = None;
    for cid in super::living_world::class_lineage(class_id) {
        let Some(entries) = world.skill_trees.get(&cid) else {
            continue;
        };
        for entry in entries {
            let Some(tree_level) = entry
                .levels
                .iter()
                .filter(|lv| lv.p_level <= cap_level)
                .max_by_key(|lv| lv.level)
            else {
                continue;
            };
            let Some(cand) =
                offensive_skill_from(world, entry.self_id as i32, tree_level.level, gear)
            else {
                continue;
            };
            if !is_mystic && cand.skill.magic {
                continue;
            }
            let rank = bot_skill_rank(cand, is_mystic, tree_level.p_level);
            let better = best.as_ref().is_none_or(|&(cur_p, current)| {
                rank > bot_skill_rank(current, is_mystic, cur_p)
            });
            if better {
                best = Some((tree_level.p_level, cand));
            }
        }
    }
    best.map(|(_, cand)| cand)
}

fn pick_bot_combat_skill(
    world: &LoadedWorldData,
    skills: &[(i32, i32, bool)],
    bot: &BotState,
    gear: Option<&super::super::skill_requirements::GearRequirementContext>,
) -> Option<BotCombatSkill> {
    let is_mystic = is_mystic_class(bot.class_id);
    let mut best = class_offensive_skill(world, bot.class_id, bot.level, gear);
    for &(self_id, level, passive) in skills {
        if passive {
            continue;
        }
        let Some(cand) = offensive_skill_from(world, self_id, level, gear) else {
            continue;
        };
        if !is_mystic && cand.skill.magic {
            continue;
        }
        let rank = bot_skill_rank(cand, is_mystic, bot.level);
        let better = best
            .as_ref()
            .is_none_or(|&current| rank > bot_skill_rank(current, is_mystic, bot.level));
        if better {
            best = Some(cand);
        }
    }
    best.map(|cand| cand.skill)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SupportSkillKind {
    Heal,
    Buff,
    Resurrect,
}

fn support_skill_from(
    world: &LoadedWorldData,
    self_id: i32,
    level: i32,
) -> Option<(SupportSkillKind, BotSupportSkill)> {
    let skill_id = u32::try_from(self_id).ok()?;
    let def = world.skill_def(skill_id)?;
    if def.passive {
        return None;
    }
    let level_def = def.resolve_level_def(level)?;
    let semantic = resolve_rule(
        self_id,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    if semantic.not_used_in_c4
        || semantic.operate_type.as_deref() == Some("toggle")
        || semantic.condition.is_some()
        || level_def.item_id > 0
        || semantic.item_consume_id.is_some_and(|id| id > 0.0)
        || semantic.hp_consume.is_some_and(|hp| hp > 0.0)
    {
        return None;
    }
    let is_resurrect = l2_bot_party_core::support_revival::party_revival_is_resurrection_skill(
        def.passive,
        Some(semantic.skill_type.as_str()),
        Some(semantic.target.as_str()),
    );
    // Classify buffs ahead of heals so hybrid `healPercent` party buffs (e.g.
    // Chant of Victory 1363, Body of Avatar 1311) apply their buff effects and
    // respect refresh/non-spam tracking instead of looping as pure heals.
    let is_buff = !is_resurrect
        && l2_bot_party_core::support_revival::support_plan_is_support_skill(
            def.passive,
            Some(semantic.skill_type.as_str()),
            semantic.hp_consume.unwrap_or(0.0),
            semantic.effect_type.as_deref(),
            semantic.effect.as_deref(),
            Some(semantic.target.as_str()),
            &[],
        );
    let is_heal = !is_resurrect
        && !is_buff
        && matches!(
            semantic.skill_type.as_str(),
            "heal" | "healPercent" | "healStatic"
        )
        && matches!(semantic.target.as_str(), "friendly" | "ally" | "party");
    let kind = if is_resurrect {
        SupportSkillKind::Resurrect
    } else if is_buff {
        SupportSkillKind::Buff
    } else if is_heal {
        SupportSkillKind::Heal
    } else {
        return None;
    };
    let mp_cost = semantic
        .mp_consume
        .unwrap_or_else(|| level_def.mp.max(0.0))
        + semantic.mp_initial_consume.unwrap_or(0.0);
    let range = semantic
        .cast_range
        .unwrap_or(f64::from(def.distance))
        .max(0.0);
    let aura_radius = semantic.radius.max(0.0);
    let is_party = semantic.target == "party"
        || l2_bot_party_core::support_revival::support_plan_is_party_music(
            semantic.is_dance,
            semantic.effect.as_deref(),
        );
    let raw_dur = semantic
        .duration_ms
        .or(semantic.seed_duration_ms)
        .unwrap_or(f64::from(def.buff));
    let duration_ms = if raw_dur > 0.0 {
        raw_dur
    } else if l2_bot_party_core::support_revival::support_plan_is_party_music(
        semantic.is_dance,
        semantic.effect.as_deref(),
    ) {
        120_000.0
    } else {
        1_200_000.0
    };
    let mut stat_keys: Vec<String> = Vec::new();
    let mut stat_refs: Vec<(&str, f64)> = Vec::new();
    for (k, v) in &semantic.stats {
        if let l2_skills_core::skill_rules::StatValue::Num(n) = v {
            if n.is_finite() {
                stat_keys.push(k.clone());
                stat_refs.push((k.as_str(), *n));
            }
        }
    }
    let stack_family = semantic.stack_family.clone();
    let stack_order = l2_hot_combat_core::resolve_effect_stack_order(
        semantic.stack_order,
        stack_family.as_deref(),
        &stat_refs,
        level_def.level.max(1),
    );
    let base_hit_time = semantic.hit_time.unwrap_or(f64::from(def.hit_time.max(0)));
    let base_reuse = semantic
        .reuse_time
        .unwrap_or(f64::from(def.reuse.max(0)));
    let power = semantic
        .heal_power
        .or(semantic.power)
        .unwrap_or(level_def.power)
        .max(0.0);
    let skill = BotSupportSkill {
        skill_id,
        level: level_def.level,
        skill_type: semantic.skill_type,
        is_party,
        effect: semantic.effect,
        effect_type: semantic.effect_type.unwrap_or_else(|| "buff".to_string()),
        stack_family,
        stack_order,
        is_dance: semantic.is_dance,
        stat_keys,
        duration_ms,
        power,
        mana_heal_percent: semantic.mana_heal_percent.unwrap_or(0.0),
        base_hit_time,
        static_hit_time: semantic.static_hit_time,
        base_reuse,
        static_reuse: semantic.static_reuse,
        mp_cost: mp_cost.max(0.0),
        range,
        aura_radius,
    };
    Some((kind, skill))
}

fn build_bot_support_skills(
    world: &LoadedWorldData,
    skills: &[(i32, i32, bool)],
    bot: &BotState,
) -> BotSupportSkills {
    let cap_level = bot.level.max(1);
    let mut best_heal: HashMap<u32, BotSupportSkill> = HashMap::new();
    let mut best_buff: HashMap<u32, BotSupportSkill> = HashMap::new();
    let mut best_resurrect: HashMap<u32, BotSupportSkill> = HashMap::new();
    let mut consider = |self_id: i32, level: i32| {
        let Some((kind, sk)) = support_skill_from(world, self_id, level) else {
            return;
        };
        let target_map = match kind {
            SupportSkillKind::Heal => &mut best_heal,
            SupportSkillKind::Buff => &mut best_buff,
            SupportSkillKind::Resurrect => &mut best_resurrect,
        };
        target_map
            .entry(sk.skill_id)
            .and_modify(|cur| {
                if sk.level > cur.level {
                    *cur = sk.clone();
                }
            })
            .or_insert(sk);
    };
    for cid in super::living_world::class_lineage(bot.class_id) {
        for base in world.base_skills_for_class(cid) {
            if !base.passive {
                consider(base.self_id as i32, base.level);
            }
        }
        if let Some(entries) = world.skill_trees.get(&cid) {
            for entry in entries {
                if let Some(tree_level) = entry
                    .levels
                    .iter()
                    .filter(|lv| lv.p_level <= cap_level)
                    .max_by_key(|lv| lv.level)
                {
                    consider(entry.self_id as i32, tree_level.level);
                }
            }
        }
    }
    for &(self_id, level, passive) in skills {
        if !passive {
            consider(self_id, level);
        }
    }
    let mut heals: Vec<BotSupportSkill> = best_heal.into_values().collect();
    heals.sort_by_key(|s| s.skill_id);
    let mut buffs: Vec<BotSupportSkill> = best_buff.into_values().collect();
    buffs.sort_by_key(|s| s.skill_id);
    let mut resurrects: Vec<BotSupportSkill> = best_resurrect.into_values().collect();
    resurrects.sort_by_key(|s| s.skill_id);
    BotSupportSkills {
        heals,
        buffs,
        resurrects,
    }
}

fn build_bot_view_from(
    bot: &BotState,
    world: &LoadedWorldData,
    db_char: Option<CharacterRecord>,
    skills: &[(i32, i32, bool)],
) -> BotActorView {
    let mut ch = db_char.unwrap_or_else(|| fallback_character(bot, world));
    ch.level = bot.level.max(1);
    ch.class_id = i32::try_from(bot.class_id).unwrap_or(ch.class_id);
    // Merge all eligible class-lineage passives up to the bot's current level
    // (keeping max level per skill id) so promoted/leveled bots gain passives
    // even without persisted `skills` rows.
    let mut passive_map: HashMap<u32, i32> = ch.passive_skills.into_iter().collect();
    for (sid, lv) in class_passive_skills(world, bot.class_id, bot.level) {
        passive_map
            .entry(sid)
            .and_modify(|cur| *cur = (*cur).max(lv))
            .or_insert(lv);
    }
    let mut merged_passives: Vec<(u32, i32)> = passive_map.into_iter().collect();
    merged_passives.sort_unstable_by_key(|&(id, _)| id);
    ch.passive_skills = merged_passives;
    if ch.clan_id != bot.clan_id {
        // The persisted clan display fields belong to the old clan; never leak
        // its crest/ally ids after the hot bot moves to a different clan.
        ch.clan_id = bot.clan_id;
        ch.clan_crest_id = 0;
        ch.clan_large_crest_id = 0;
        ch.clan_ally_id = 0;
        ch.clan_ally_crest_id = 0;
        ch.clan_leader_id = 0;
    }
    // Native-created bots without persisted equipment fall back to starter gear
    // (Lv 1–19) or canonical C4 grade gear (Lv 20+) so the client renders a real character.
    if !ch.items.iter().any(|it| it.equipped) {
        ch.items = starter_fallback_items(world, bot.class_id, bot.level);
    }
    let (_, mut view) = build_user_info_and_view_with_stats(&ch, world, 0, true);
    view.private_store_type = 0;
    view.seated = false;
    view.abnormal_mask = 0;
    let weapon_grade_flag = super::super::shots::actor_weapon_grade_flag(world, &view);
    let gear = super::super::skill_requirements::GearRequirementContext::from_actor(world, &view);
    let skill = pick_bot_combat_skill(world, skills, bot, Some(&gear));
    let support_skills = build_bot_support_skills(world, skills, bot);
    BotActorView {
        view,
        weapon_grade_flag,
        skill,
        support_skills,
    }
}

#[cfg(test)]
fn build_bot_view(bot: &BotState, world: &LoadedWorldData, store: &WorldStore) -> BotActorView {
    let db_char = store.character_by_id(bot.id);
    let skills = store.skills_for_character(bot.id);
    build_bot_view_from(bot, world, db_char, &skills)
}

pub(super) fn build_bot_view_no_store(bot: &BotState, world: &LoadedWorldData) -> BotActorView {
    build_bot_view_from(bot, world, None, &[])
}

fn bot_target_radius(state: &WorldState, bot_id: i64) -> f64 {
    state
        .sim
        .living
        .bot_visibility
        .views
        .get(&bot_id)
        .map(|v| v.view.radius)
        .unwrap_or(9.0)
}

fn bot_entity(bot_id: i64) -> Option<u32> {
    u32::try_from(bot_id).ok()
}

pub(super) fn is_bot_id(state: &WorldState, entity_id: u32) -> bool {
    let id = i64::from(entity_id);
    // A bot-account character that logged into the game is a live real player:
    // never treat it as a bot actor (avoids overwriting its entity/CharInfo).
    state.sim.living.by_id.contains_key(&id) && !state.char_to_conn.contains_key(&id)
}

/// Full-stat target/PvP modifier snapshot of a cached hot bot view.
pub(super) fn bot_damage_modifiers(
    state: &WorldState,
    bot_id: u32,
) -> Option<l2_hot_combat_core::DamageModifierStats> {
    state
        .sim
        .living
        .bot_visibility
        .views
        .get(&i64::from(bot_id))
        .map(|cached| cached.view.combat.damage_modifiers)
}

/// Sends `payload` to every in-world player whose `known_bots` includes `bot_id`.
pub(super) fn broadcast_bot_packet(
    sessions: &mut HashMap<u64, ConnSession>,
    bot_id: i64,
    payload: &[u8],
    outbound: &mut Vec<OutboundCmd>,
) {
    for (&conn_id, session) in sessions.iter_mut() {
        if session.phase != ConnPhase::InWorld
            || session.pending_appear.is_some()
            || !session.known_bots.contains(&bot_id)
        {
            continue;
        }
        if let Some(framed) = session.frame_outbound(payload) {
            outbound.push(OutboundCmd::Send(conn_id, framed));
        }
    }
}

#[cfg(test)]
pub(in crate::game_server) fn seed_bot_with_tracked_cp_for_test(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    bot_id: u32,
    level: i32,
    hp: f64,
    max_hp: f64,
    stale_snapshot_cp: f32,
    tracked_cp: f64,
) {
    let bot_i64 = i64::from(bot_id);
    let _ = state.hot_world.upsert_entity(EntitySpec {
        entity_id: bot_id,
        flags: FLAG_ALIVE | FLAG_BOT,
        hp: hp as f32,
        max_hp: max_hp as f32,
        mp: 500.0,
        max_mp: 500.0,
        cp: stale_snapshot_cp,
        max_cp: tracked_cp as f32,
        hp_regen: 0.0,
        mp_regen: 0.0,
        cp_regen: 0.0,
        x: -90450.0,
        y: 248250.0,
        z: -3568.0,
        move_speed: 0.0,
        aggro_radius: 0.0,
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    });
    let mut bot = tests::make_test_bot(world_data, 0, -90450, 248250, -3568);
    bot.id = bot_i64;
    bot.level = level;
    bot.hp = hp;
    bot.max_hp = max_hp;
    bot.dead = false;
    let idx = state.sim.living.bots.len();
    state.sim.living.bots.push(bot);
    state.sim.living.by_id.insert(bot_i64, idx);
    state.sim.living.bot_visibility.tracked.insert(
        bot_i64,
        BotTrack {
            last_target: None,
            last_pos: Some((-90450, 248250, -3568)),
            last_store: None,
            was_dead: false,
            head: 0,
            cp: tracked_cp,
            max_cp: tracked_cp,
            last_geo_snap_epoch: 0,
        },
    );
}

pub(in crate::game_server) fn bot_tracked_cp(state: &WorldState, bot_id: i64) -> Option<f64> {
    state
        .sim
        .living
        .bot_visibility
        .tracked
        .get(&bot_id)
        .map(|t| t.cp)
}

pub(super) fn set_bot_vitals_and_broadcast(
    state: &mut WorldState,
    idx: usize,
    bot_id: i64,
    new_hp: f64,
    new_cp: f64,
    status_pkt: &[u8],
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(bot) = state.sim.living.bots.get_mut(idx) {
        bot.hp = new_hp.min(bot.max_hp);
    }
    if let Some(track) = state.sim.living.bot_visibility.tracked.get_mut(&bot_id) {
        track.cp = new_cp;
    }
    broadcast_bot_packet_in_state(state, bot_id, status_pkt, outbound);
}

pub(super) fn broadcast_bot_packet_in_state(
    state: &mut WorldState,
    bot_id: i64,
    payload: &[u8],
    outbound: &mut Vec<OutboundCmd>,
) {
    broadcast_bot_packet(&mut state.sessions, bot_id, payload, outbound);
}

/// Drops every combat/target reference a session holds for `bot_id`.
pub(super) fn clear_bot_target_refs(session: &mut ConnSession, bot_id: i64) {
    if session.target_id == Some(bot_id as i32) {
        session.target_id = None;
    }
    let Some(entity) = bot_entity(bot_id) else {
        return;
    };
    if session
        .player_approach
        .is_some_and(|a| a.target_id == entity)
    {
        session.player_approach = None;
    }
    if session
        .skill_approach
        .is_some_and(|a| a.target_id == entity)
    {
        session.skill_approach = None;
    }
    if session.combat.auto_target_id == Some(entity) {
        session.combat.auto_target_id = None;
    }
    if session.combat.repeat_target_id == Some(entity) {
        session.combat.repeat_target_id = None;
    }
    if session
        .combat
        .pending_hit
        .is_some_and(|h| h.target_id == entity)
    {
        session.combat.clear_pending_hits();
    }
}

/// Returns `(out_war, in_war)` between `viewer_clan_id` and `bot_clan_id`
/// across both bot `SimClan::at_war_with` and `WorldSim::player_clan_wars`.
pub(in crate::game_server) fn bot_clan_war_directions(
    clans: &[SimClan],
    player_clan_wars: &HashSet<(i64, i64)>,
    viewer_clan_id: i64,
    bot_clan_id: i64,
) -> (bool, bool) {
    if bot_clan_id == 0 || viewer_clan_id == 0 || viewer_clan_id == bot_clan_id {
        return (false, false);
    }
    let out_war = clans
        .iter()
        .find(|c| c.id == viewer_clan_id)
        .is_some_and(|c| c.at_war_with.contains(&bot_clan_id))
        || player_clan_wars.contains(&(viewer_clan_id, bot_clan_id));
    let in_war = clans
        .iter()
        .find(|c| c.id == bot_clan_id)
        .is_some_and(|c| c.at_war_with.contains(&viewer_clan_id))
        || player_clan_wars.contains(&(bot_clan_id, viewer_clan_id));
    (out_war, in_war)
}

fn relation_changed_from(
    clans: &[SimClan],
    player_clan_wars: &HashSet<(i64, i64)>,
    bots: &[BotState],
    by_id: &HashMap<i64, usize>,
    views: &HashMap<i64, BotActorView>,
    viewer_clan_id: i64,
    bot_id: i64,
) -> Vec<u8> {
    let Some(&idx) = by_id.get(&bot_id) else {
        return encode_relation_changed(bot_id as i32, 0, 0, 0, 0);
    };
    let bot = &bots[idx];
    let bot_karma = views.get(&bot_id).map(|v| v.view.karma).unwrap_or(0);
    let bot_pvp = views.get(&bot_id).map(|v| v.view.pvp_flag).unwrap_or(0);
    let clan_leader = bot.clan_id != 0
        && clans
            .iter()
            .find(|c| c.id == bot.clan_id)
            .is_some_and(|c| c.leader_id == bot_id);
    let (out_war, in_war) =
        bot_clan_war_directions(clans, player_clan_wars, viewer_clan_id, bot.clan_id);
    let (war_bits, war_attackable, _) =
        l2_clan_core::lifecycle::clan_war_relation_bits(out_war, in_war);
    let mut relation = l2_c4_rules_core::pvp::compute_relation_mask(
        l2_c4_rules_core::pvp::RelationMaskInput {
            clan: bot.clan_id != 0,
            clan_leader,
            ..Default::default()
        },
    )
    .mask as i32;
    relation |= war_bits as i32;
    let auto_attackable = i32::from(
        war_attackable
            || l2_c4_rules_core::pvp::is_auto_attackable(
                l2_c4_rules_core::pvp::AutoAttackableInput {
                    mutual_war: out_war && in_war,
                    karma: bot_karma,
                    pvp_flag: bot_pvp,
                    ..Default::default()
                },
            ),
    );
    encode_relation_changed(bot_id as i32, relation, auto_attackable, bot_karma, bot_pvp)
}

fn relation_changed_packet(state: &WorldState, viewer_clan_id: i64, bot_id: i64) -> Vec<u8> {
    let living = &state.sim.living;
    relation_changed_from(
        &living.clans,
        &state.sim.player_clan_wars,
        &living.bots,
        &living.by_id,
        &living.bot_visibility.views,
        viewer_clan_id,
        bot_id,
    )
}

/// Whether a viewer may auto-attack a bot: positive karma or a declared clan
/// war. Mirrors the RelationChanged auto-attackable bit; neutral bots require
/// an explicit Ctrl/force attack.
pub(super) fn bot_relation_attackable(
    state: &WorldState,
    viewer_clan_id: i64,
    bot_id: i64,
) -> bool {
    let living = &state.sim.living;
    let Some(&idx) = living.by_id.get(&bot_id) else {
        return false;
    };
    let bot = &living.bots[idx];
    let bot_karma = living
        .bot_visibility
        .views
        .get(&bot_id)
        .map(|v| v.view.karma)
        .unwrap_or(0);
    if bot_karma > 0 {
        return true;
    }
    let same_clan = viewer_clan_id != 0 && bot.clan_id != 0 && viewer_clan_id == bot.clan_id;
    let (_, can_hostile) = l2_party_core::evaluate_non_hostility(&l2_party_core::NonHostilityContext {
        same_clan,
        ..Default::default()
    });
    let (out_war, in_war) = bot_clan_war_directions(
        &living.clans,
        &state.sim.player_clan_wars,
        viewer_clan_id,
        bot.clan_id,
    );
    let (_, war_attackable, _) = l2_clan_core::lifecycle::clan_war_relation_bits(out_war, in_war);
    can_hostile && war_attackable
}

fn bot_char_info_from(
    bots: &[BotState],
    by_id: &HashMap<i64, usize>,
    views: &HashMap<i64, BotActorView>,
    hot_world: &l2_hot_world_core::HotWorldEngine,
    bot_id: i64,
    is_noble: bool,
    is_hero: bool,
) -> Option<Vec<u8>> {
    let &idx = by_id.get(&bot_id)?;
    let bot = &bots[idx];
    let cached = views.get(&bot_id)?;
    let mut view = cached.view.clone();
    view.clan_id = bot.clan_id;
    view.private_store_type = store_type_for_bot(bot);
    view.seated = bot_store_state(bot).is_some();
    view.abnormal_mask = 0;
    view.is_noble = is_noble;
    view.is_hero = is_hero;
    let entity = bot_entity(bot_id)?;
    let snap = hot_world.get_entity(entity);
    let (x, y, z) = snap
        .map(|s| {
            (
                f64_to_i32(f64::from(s.x)),
                f64_to_i32(f64::from(s.y)),
                f64_to_i32(f64::from(s.z)),
            )
        })
        .unwrap_or((bot.loc_x, bot.loc_y, bot.loc_z));
    let is_dead = bot.dead || snap.is_some_and(|s| (s.flags & FLAG_ALIVE) == 0) || bot.hp <= 0.0;
    Some(build_char_info_packet(&view, x, y, z, is_dead))
}

/// Builds bot `CharInfo (0x03)` from the cached equipment/title/clan view plus
/// live position, dead state, and persisted/runtime Noblesse & Hero flags.
pub(super) fn bot_char_info_packet(state: &WorldState, bot_id: i64) -> Option<Vec<u8>> {
    let living = &state.sim.living;
    let (is_noble, is_hero) = crate::game_server::olympiad::actor_noble_hero_flags(state, bot_id);
    bot_char_info_from(
        &living.bots,
        &living.by_id,
        &living.bot_visibility.views,
        &state.hot_world,
        bot_id,
        is_noble,
        is_hero,
    )
}

/// Sends a refreshed `CharInfo` (and per-viewer `RelationChanged`) to every
/// player who currently knows `bot_id`: used after a bot's cached view is
/// rebuilt (clan/level change) or its merchant state closes.
fn broadcast_bot_refresh(state: &mut WorldState, bot_id: i64, outbound: &mut Vec<OutboundCmd>) {
    let Some(char_info) = bot_char_info_packet(state, bot_id) else {
        return;
    };
    let viewers: Vec<(u64, i64)> = state
        .sessions
        .iter()
        .filter_map(|(&conn_id, session)| {
            if session.phase != ConnPhase::InWorld || !session.known_bots.contains(&bot_id) {
                return None;
            }
            session.actor.as_ref().map(|actor| (conn_id, actor.clan_id))
        })
        .collect();
    for (conn_id, viewer_clan) in viewers {
        let relation = relation_changed_packet(state, viewer_clan, bot_id);
        queue_send(&mut state.sessions, conn_id, &char_info, outbound);
        queue_send(&mut state.sessions, conn_id, &relation, outbound);
    }
}

/// Updates a hot bot's clan id in `LivingWorld`. Clearing to `0` wipes cached
/// clan/ally crest fields and broadcasts immediately; switching to a non-zero
/// clan invalidates the cached view so `sync_visible_bots` rebuilds fresh
/// crest/ally fields from SQLite and broadcasts updated `CharInfo` +
/// `RelationChanged`.
pub(super) fn refresh_bot_clan_view(
    state: &mut WorldState,
    bot_id: i64,
    clan_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(&idx) = state.sim.living.by_id.get(&bot_id) {
        state.sim.living.bots[idx].clan_id = clan_id;
    }
    if clan_id == 0 {
        if let Some(view) = state.sim.living.bot_visibility.views.get_mut(&bot_id) {
            view.view.clan_id = 0;
            view.view.clan_crest_id = 0;
            view.view.clan_large_crest_id = 0;
            view.view.clan_ally_id = 0;
            view.view.clan_ally_crest_id = 0;
        }
        broadcast_bot_refresh(state, bot_id, outbound);
    } else {
        state.sim.living.bot_visibility.invalidate_view(bot_id);
    }
}

/// Returns `true` when `bot_id` is a visible, alive, non-merchant hot bot
/// eligible for a player-to-bot gift/item trade session.
pub(super) fn is_bot_trade_eligible(state: &WorldState, conn_id: u64, bot_id: i64) -> bool {
    let known = state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.known_bots.contains(&bot_id));
    if !known || !bot_alive_for_combat(state, bot_id as u32) {
        return false;
    }
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        return false;
    };
    let bot = &state.sim.living.bots[idx];
    if bot.afk_shop.is_some() || bot.merchant_title.is_some() || bot.activity == "merchant" || bot_store_state(bot).is_some() {
        return false;
    }
    !state
        .sessions
        .iter()
        .any(|(&cid, s)| cid != conn_id && s.active_trade.as_ref().is_some_and(|t| t.partner_char_id == bot_id))
}

/// Checks whether a visible hot bot can join a player's party.
pub(super) fn check_bot_party_eligible(
    state: &WorldState,
    conn_id: u64,
    bot_id: i64,
) -> Result<(String, i32, i32), &'static str> {
    let known = state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.known_bots.contains(&bot_id));
    if !known {
        return Err("I can't join a party right now.");
    }
    if !bot_alive_for_combat(state, bot_id as u32) {
        return Err("I'm dead right now.");
    }
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        return Err("I can't join a party right now.");
    };
    let bot = &state.sim.living.bots[idx];
    if bot.afk_shop.is_some() || bot.merchant_title.is_some() || bot.activity == "merchant" || bot_store_state(bot).is_some() {
        return Err("I'm busy running my shop right now.");
    }
    if bot.activity == "olympiad" || super::cold_olympiad::is_hvb_bot_active(state, bot_id) {
        return Err("I can't join a party right now.");
    }
    if bot.party_id.is_some() || state.sim.parties.group_for_char(bot_id).is_some() {
        return Err("I'm already in a party.");
    }
    Ok((bot.name.clone(), bot.level.max(1), i32::try_from(bot.class_id).unwrap_or(0)))
}

/// Builds the full-vitals `StatusUpdate (0x0e)` for a bot actor.
pub(super) fn bot_vitals_packet(state: &WorldState, bot_id: i64) -> Option<Vec<u8>> {
    let living = &state.sim.living;
    let &idx = living.by_id.get(&bot_id)?;
    let bot = &living.bots[idx];
    let entity = bot_entity(bot_id)?;
    let snap = state.hot_world.get_entity(entity);
    let (hp, max_hp, mp, max_mp) = snap
        .map(|s| {
            (
                f64::from(s.hp),
                f64::from(s.max_hp),
                f64::from(s.mp),
                f64::from(s.max_mp),
            )
        })
        .unwrap_or((bot.hp, bot.max_hp, bot.mp, bot.max_mp));
    let (cp, max_cp) = living
        .bot_visibility
        .tracked
        .get(&bot_id)
        .map(|t| (t.cp, t.max_cp))
        .unwrap_or((0.0, 0.0));
    Some(build_vitals_status_update(
        bot_id as i32,
        hp,
        max_hp,
        mp,
        max_mp,
        cp,
        max_cp,
    ))
}

/// Packets a newly visible bot sends to one player, in C4 order:
/// `CharInfo`, vitals `StatusUpdate`, `RelationChanged`, private store message,
/// then `MoveToLocation` when the bot is already walking.
pub(super) fn queue_bot_arrival(
    state: &mut WorldState,
    conn_id: u64,
    bot_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(char_info) = bot_char_info_packet(state, bot_id) else {
        return;
    };
    let Some(vitals) = bot_vitals_packet(state, bot_id) else {
        return;
    };
    let viewer_clan = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
        .unwrap_or(0);
    let relation = relation_changed_packet(state, viewer_clan, bot_id);
    let store_pkt = {
        let living = &state.sim.living;
        living.by_id.get(&bot_id).and_then(|&idx| {
            let bot = &living.bots[idx];
            bot_store_state(bot)
                .map(|(store_type, title)| encode_store_msg(bot_id as i32, store_type, &title))
        })
    };
    let move_pkt = {
        let living = &state.sim.living;
        living.by_id.get(&bot_id).and_then(|&idx| {
            let bot = &living.bots[idx];
            bot_move_leg(bot).map(|target| {
                encode_move_to_location(
                    bot_id as i32,
                    target.0,
                    target.1,
                    target.2,
                    bot.loc_x,
                    bot.loc_y,
                    bot.loc_z,
                )
            })
        })
    };
    queue_send(&mut state.sessions, conn_id, &char_info, outbound);
    queue_send(&mut state.sessions, conn_id, &vitals, outbound);
    queue_send(&mut state.sessions, conn_id, &relation, outbound);
    if let Some(pkt) = store_pkt {
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
    if let Some(pkt) = move_pkt {
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

struct BotAliveSnapshot {
    x: f64,
    y: f64,
    z: f64,
    radius: f64,
    dead: bool,
}

fn bot_alive_snapshot(state: &WorldState, bot_id: i64) -> Option<BotAliveSnapshot> {
    if state.char_to_conn.contains_key(&bot_id) {
        return None;
    }
    let living = &state.sim.living;
    let &idx = living.by_id.get(&bot_id)?;
    let bot = &living.bots[idx];
    let entity = bot_entity(bot_id)?;
    let snap = state.hot_world.get_entity(entity)?;
    Some(BotAliveSnapshot {
        x: f64::from(snap.x),
        y: f64::from(snap.y),
        z: f64::from(snap.z),
        radius: bot_target_radius(state, bot_id),
        dead: bot.dead || (snap.flags & FLAG_ALIVE) == 0,
    })
}

/// `(dead, radius, x, y, z)` for a tracked bot attack target.
pub(super) fn bot_attack_target(
    state: &WorldState,
    bot_id: u32,
) -> Option<(bool, f64, f64, f64, f64)> {
    let snap = bot_alive_snapshot(state, i64::from(bot_id))?;
    Some((snap.dead, snap.radius, snap.x, snap.y, snap.z))
}

/// Target radius for approach logic (bot first, then NPC).
pub(super) fn approach_target_radius(state: &WorldState, target_id: u32) -> Option<f64> {
    if crate::game_server::arena::is_arena_opponent(state, target_id) {
        return Some(crate::game_server::arena::ARENA_OPPONENT_RADIUS);
    }
    let target_i64 = i64::from(target_id);
    if is_bot_id(state, target_id) {
        Some(bot_target_radius(state, target_i64))
    } else {
        state
            .npc_world
            .npcs
            .get(&target_id)
            .map(|n| n.template.radius)
    }
}

/// `(snapshot, dead, radius)` for combat approach / chained auto-attack lookups.
pub(super) fn approach_target_info(
    state: &WorldState,
    target_id: u32,
) -> Option<(l2_hot_world_core::EntitySnapshot, bool, f64)> {
    let bot_id = i64::from(target_id);
    if let Some(&idx) = state.sim.living.by_id.get(&bot_id) {
        let snap = state.hot_world.get_entity(target_id)?;
        let dead = state.sim.living.bots[idx].dead || (snap.flags & FLAG_ALIVE) == 0;
        Some((snap, dead, bot_target_radius(state, bot_id)))
    } else {
        None
    }
}

/// Melee defender metadata for a bot target (player melee swing path).
pub(super) fn bot_reflect_dam(state: &WorldState, bot_id: u32) -> Option<f64> {
    let bot_i64 = i64::from(bot_id);
    if state.char_to_conn.contains_key(&bot_i64) {
        return None;
    }
    state
        .sim
        .living
        .bot_visibility
        .views
        .get(&bot_i64)
        .map(|cached| cached.view.combat.reflect_dam.max(0.0))
}

pub(super) fn bot_melee_target(state: &WorldState, bot_id: u32) -> Option<BotMeleeTarget> {
    let bot_i64 = i64::from(bot_id);
    if state.char_to_conn.contains_key(&bot_i64) {
        return None;
    }
    let living = &state.sim.living;
    let &idx = living.by_id.get(&bot_i64)?;
    let cached = living.bot_visibility.views.get(&bot_i64)?;
    let snap = state.hot_world.get_entity(bot_id)?;
    let dead = living.bots[idx].dead || (snap.flags & FLAG_ALIVE) == 0;
    let head = living
        .bot_visibility
        .tracked
        .get(&bot_i64)
        .map(|t| t.head)
        .unwrap_or(0);
    Some(BotMeleeTarget {
        dead,
        p_def: cached.view.combat.p_def,
        evasion: cached.view.combat.evasion,
        shield_p_def: cached.view.combat.shield_p_def,
        shield_rate: cached.view.combat.shield_rate,
        dex: cached.view.combat.dex,
        head,
    })
}

pub(super) fn bot_alive_for_combat(state: &WorldState, bot_id: u32) -> bool {
    bot_alive_snapshot(state, i64::from(bot_id)).is_some_and(|s| !s.dead)
}

/// `(x, y, z, radius)` for a live bot targeted by a player skill.
pub(super) fn bot_skill_target(state: &WorldState, bot_id: u32) -> Option<(f64, f64, f64, f64)> {
    let snap = bot_alive_snapshot(state, i64::from(bot_id))?;
    if snap.dead {
        return None;
    }
    Some((snap.x, snap.y, snap.z, snap.radius))
}

/// `(level, m_def, p_def)` for a live bot targeted by a player skill, read from
/// the cached real-gear actor view.
pub(super) fn bot_skill_defender(state: &WorldState, bot_id: u32) -> Option<(i32, f64, f64)> {
    let bot_i64 = i64::from(bot_id);
    if state.char_to_conn.contains_key(&bot_i64) {
        return None;
    }
    let living = &state.sim.living;
    let &idx = living.by_id.get(&bot_i64)?;
    let cached = living.bot_visibility.views.get(&bot_i64)?;
    Some((
        living.bots[idx].level,
        cached.view.combat.m_def,
        cached.view.combat.p_def,
    ))
}

/// Applies player (or other actor) damage to a bot, broadcasts vitals/death,
/// and records retaliation against a real player attacker.
pub(super) fn apply_damage_to_bot(
    state: &mut WorldState,
    attacker_id: u32,
    bot_id: u32,
    damage: i32,
    _now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
    refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
    pre_attack: Option<(u32, u32, &[u8])>,
) -> i32 {
    let bot_i64 = i64::from(bot_id);
    if state.char_to_conn.contains_key(&bot_i64) {
        return 0;
    }
    let Some(&idx) = state.sim.living.by_id.get(&bot_i64) else {
        return 0;
    };
    if state.sim.living.bots[idx].dead {
        return 0;
    }
    let Some(snap) = state.hot_world.get_entity(bot_id) else {
        return 0;
    };
    if (snap.flags & FLAG_ALIVE) == 0 {
        return 0;
    }
    let epoch_now = state.epoch_now_ms().max(0) as u64;
    let dmg = f64::from(damage.max(0));
    let attacker_playable =
        attacker_id != bot_id && state.char_to_conn.contains_key(&i64::from(attacker_id));
    let (cp_now, max_cp) = state
        .sim
        .living
        .bot_visibility
        .tracked
        .get(&bot_i64)
        .map(|t| (t.cp, t.max_cp))
        .unwrap_or((f64::from(snap.cp), f64::from(snap.max_cp)));
    let cp_absorbed = if attacker_playable && cp_now > 0.0 {
        dmg.min(cp_now)
    } else {
        0.0
    };
    let new_cp = (cp_now - cp_absorbed).max(0.0);
    let hp_dmg = (dmg - cp_absorbed).max(0.0);
    let old_hp = f64::from(snap.hp);
    let new_hp = (old_hp - hp_dmg).max(0.0);
    let hp_lost = (old_hp - new_hp).max(0.0).round() as i32;
    if let Some(bot) = state.sim.living.bots.get_mut(idx) {
        bot.hp = new_hp.min(bot.max_hp);
    }
    if let Some(track) = state.sim.living.bot_visibility.tracked.get_mut(&bot_i64) {
        track.cp = new_cp;
    }
    let _ = state.hot_world.set_vitals(
        bot_id,
        new_hp as f32,
        snap.max_hp,
        snap.mp,
        snap.max_mp,
        new_cp as f32,
        max_cp as f32,
    );
    let status_pkt = build_vitals_status_update(
        bot_id as i32,
        new_hp,
        f64::from(snap.max_hp),
        f64::from(snap.mp),
        f64::from(snap.max_mp),
        new_cp,
        max_cp,
    );
    if hp_lost > 0 || cp_absorbed > 0.0 {
        crate::game_server::combat::emit_pre_attack(state, pre_attack, outbound);
    }
    broadcast_bot_packet_in_state(state, bot_i64, &status_pkt, outbound);
    if new_hp <= 0.0 {
        let respawn_at = epoch_now.saturating_add(BOT_REVIVE_MS);
        if let Some(bot) = state.sim.living.bots.get_mut(idx) {
            bot.dead = true;
            bot.respawn_at_ms = respawn_at as i64;
            bot.hp = 0.0;
            bot.deaths = bot.deaths.saturating_add(1);
            // Do not let cold resolution catch up on the dead period.
            super::living_world::reset_bot_resolve_window(bot, epoch_now as i64);
        }
        let _ = state.hot_world.set_flags(
            bot_id,
            snap.flags & !(FLAG_ALIVE | l2_hot_world_core::FLAG_COMBAT),
        );
        let _ = state.hot_world.set_vitals(
            bot_id,
            0.0,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            0.0,
            max_cp as f32,
        );
        if let Some(track) = state.sim.living.bot_visibility.tracked.get_mut(&bot_i64) {
            track.cp = 0.0;
            track.was_dead = true;
            track.last_target = None;
        }
        state.sim.living.bot_visibility.retaliation.remove(&bot_i64);
        state.sim.living.bot_visibility.pve.remove(&bot_i64);
        state.sim.living.bot_visibility.party_follow.remove(&bot_i64);
        state.sim.living.bot_visibility.companion_buffs.remove(&bot_i64);
        for session in state.sessions.values_mut() {
            clear_bot_target_refs(session, bot_i64);
        }
        if let Some((world_data, store)) = refresh {
            if attacker_playable {
                crate::game_server::pvp::on_bot_killed(
                    world_data, store, state, attacker_id, bot_id, outbound,
                );
            }
        }
        let die_pkt = encode_die(bot_id as i32, false, false, false, false);
        broadcast_bot_packet_in_state(state, bot_i64, &die_pkt, outbound);
        return hp_lost;
    }
    if attacker_playable {
        notify_bot_attacked(state, bot_id, attacker_id, outbound);
    }
    hp_lost
}

/// Clears any in-flight PvE/living-world movement leg and tracked target on
/// `bot_id`, optionally broadcasting `StopMove (0x47)` when the bot was moving.
#[allow(clippy::too_many_arguments)]
pub(super) fn clear_bot_leg_and_stop(
    state: &mut WorldState,
    bot_id: i64,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
    epoch_now: u64,
    emit_stop: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut had_moving_target = false;
    if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
        if pve.clear_last_move_target() {
            had_moving_target = true;
        }
    }
    if state.sim.living.bot_visibility.take_tracked_target(bot_id) {
        had_moving_target = true;
    }
    state
        .sim
        .living
        .bot_visibility
        .clear_party_follow_active(bot_id);
    // Always snap bot target and move timestamps to current position so
    // sync_visible_bots never re-broadcasts a stale MoveToLocation (20 Hz oscillation)
    // and LivingWorld never continues an abandoned PvE leg.
    if let Some(&idx) = state.sim.living.by_id.get(&bot_id) {
        if let Some(bot) = state.sim.living.bots.get_mut(idx) {
            if (bot.target_x, bot.target_y, bot.target_z) != (x, y, z)
                || bot.move_ends_ms > bot.move_started_ms
                || !bot.route.is_empty()
            {
                bot.target_x = x;
                bot.target_y = y;
                bot.target_z = z;
                bot.move_from = (x, y, z);
                bot.move_started_ms = epoch_now as i64;
                bot.move_ends_ms = epoch_now as i64;
                bot.route.clear();
            }
        }
    }
    if emit_stop && had_moving_target {
        let pkt = encode_stop_move(bot_id as i32, x, y, z, head);
        broadcast_bot_packet_in_state(state, bot_id, &pkt, outbound);
    }
}

/// Marks a bot as fighting back against a real player attacker.
pub(super) fn notify_bot_attacked(
    state: &mut WorldState,
    bot_id: u32,
    attacker_player_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let bot_i64 = i64::from(bot_id);
    let attacker_i64 = i64::from(attacker_player_id);
    if !crate::game_server::arena::check_arena_interaction(state, attacker_player_id, bot_id).0 {
        return;
    }
    if attacker_i64 == bot_i64
        || state.char_to_conn.contains_key(&bot_i64)
        || !state.char_to_conn.contains_key(&attacker_i64)
    {
        return;
    }
    let Some(&idx) = state.sim.living.by_id.get(&bot_i64) else {
        return;
    };
    let bot_dead = state.sim.living.bots[idx].dead;
    let is_merchant = {
        let b = &state.sim.living.bots[idx];
        b.afk_shop.is_some() || b.merchant_title.is_some() || bot_store_state(b).is_some()
    };
    if bot_dead
        || is_merchant
        || !state
            .sim
            .living
            .bot_visibility
            .tracked
            .contains_key(&bot_i64)
    {
        return;
    }
    let epoch_now = state.epoch_now_ms().max(0) as u64;
    let entry = state
        .sim
        .living
        .bot_visibility
        .retaliation
        .entry(bot_i64)
        .or_insert_with(|| BotRetaliation {
            attacker_char_id: attacker_i64,
            next_action_ms: epoch_now.saturating_add(BOT_RETALIATE_DELAY_MS),
            expires_at_ms: epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS),
            pending: None,
        });
    entry.attacker_char_id = attacker_i64;
    entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
    let (bx, by, bz) = {
        let b = &state.sim.living.bots[idx];
        (b.loc_x, b.loc_y, b.loc_z)
    };
    let head = state
        .sim
        .living
        .bot_visibility
        .tracked
        .get(&bot_i64)
        .map_or(0, |t| t.head);
    let alive = state
        .hot_world
        .get_entity(bot_id)
        .map_or(!bot_dead, |e| (e.flags & FLAG_ALIVE) != 0);
    clear_bot_leg_and_stop(state, bot_i64, bx, by, bz, head, epoch_now, alive, outbound);
    state.sim.living.bot_visibility.pve.remove(&bot_i64);
}

/// Advances bot retaliations every tick. Bounded by the number of bots that
/// recently took player damage (`retaliation` map), never by total bot count.
#[cfg(test)]
pub(super) fn tick_bot_combat(state: &mut WorldState, outbound: &mut Vec<OutboundCmd>) {
    tick_bot_combat_inner(None, state, outbound);
}

/// Production entry point: bot retaliation damage goes through the
/// stats-aware player damage path so HP-percent conditional stats refresh
/// when a hit crosses a threshold.
pub(super) fn tick_bot_combat_with_stats(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    outbound: &mut Vec<OutboundCmd>,
) {
    tick_bot_combat_inner(Some((world_data, store)), state, outbound);
    let epoch_now = state.epoch_now_ms().max(0) as u64;
    let wall_now = state.now_ms();
    super::hot_bot_combat::tick_bot_pve_combat(
        world_data, store, state, epoch_now, wall_now, outbound,
    );
}

fn tick_bot_combat_inner(
    refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
    state: &mut WorldState,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.sim.living.bot_visibility.retaliation.is_empty() {
        return;
    }
    let epoch_now = state.epoch_now_ms().max(0) as u64;
    let wall_now = state.now_ms();
    let bot_ids: Vec<i64> = state
        .sim
        .living
        .bot_visibility
        .retaliation
        .keys()
        .copied()
        .collect();
    for bot_id in bot_ids {
        tick_single_bot_retaliation(refresh, state, bot_id, epoch_now, wall_now, outbound);
    }
}

fn apply_bot_damage(
    refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
    state: &mut WorldState,
    attacker_id: u32,
    target_id: u32,
    damage: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    if let Some((world_data, store)) = refresh {
        crate::game_server::combat::apply_damage_with_stats(
            world_data,
            store,
            state,
            attacker_id,
            target_id,
            damage,
            now_ms,
            outbound,
        )
    } else {
        crate::game_server::combat::apply_damage(state, attacker_id, target_id, damage, now_ms, outbound)
    }
}

fn drop_retaliation(state: &mut WorldState, bot_id: i64) {
    state.sim.living.bot_visibility.retaliation.remove(&bot_id);
}

fn tick_single_bot_retaliation(
    refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
    state: &mut WorldState,
    bot_id: i64,
    epoch_now: u64,
    wall_now: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(entry) = state.sim.living.bot_visibility.retaliation.get(&bot_id) else {
        return;
    };
    let attacker_i64 = entry.attacker_char_id;
    let next_action_ms = entry.next_action_ms;
    let expires_at_ms = entry.expires_at_ms;
    let pending = entry.pending.clone();
    if epoch_now >= expires_at_ms {
        drop_retaliation(state, bot_id);
        return;
    }
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        drop_retaliation(state, bot_id);
        return;
    };
    if state.sim.living.bots[idx].dead
        || state.char_to_conn.contains_key(&bot_id)
        || !state
            .sim
            .living
            .bot_visibility
            .tracked
            .contains_key(&bot_id)
    {
        drop_retaliation(state, bot_id);
        return;
    }
    // Active H-vs-B Olympiad bots are driven exclusively by
    // `cold_olympiad::tick_human_vs_bot_matches` once inside the stadium.
    if super::cold_olympiad::is_hvb_bot_in_stadium(state, bot_id) {
        drop_retaliation(state, bot_id);
        return;
    }
    let Some(entity) = bot_entity(bot_id) else {
        drop_retaliation(state, bot_id);
        return;
    };
    let Some(bot_snap) = state.hot_world.get_entity(entity) else {
        drop_retaliation(state, bot_id);
        return;
    };
    if (bot_snap.flags & FLAG_ALIVE) == 0 {
        drop_retaliation(state, bot_id);
        return;
    }
    // Pending magic skill launch. Resolve the snapshotted caster and target
    // stats captured at cast start; another attacker hitting the bot mid-cast
    // only changes who the *next* swing targets.
    if let Some(pending) = pending {
        if epoch_now < pending.land_at_ms {
            return;
        }
        let target_valid = state
            .char_to_conn
            .get(&pending.attacker_char_id)
            .copied()
            .is_some_and(|conn| {
                state.sessions.get(&conn).is_some_and(|s| {
                    s.phase == ConnPhase::InWorld
                        && s.known_bots.contains(&bot_id)
                        && s.actor.as_ref().is_some_and(|a| {
                            a.char_id == pending.attacker_char_id && a.name == pending.attacker_name
                        })
                })
            })
            && state
                .hot_world
                .get_entity(pending.target_id)
                .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
        if !target_valid {
            if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
                entry.pending = None;
                entry.next_action_ms = entry
                    .next_action_ms
                    .max(epoch_now.saturating_add(BOT_RETALIATE_RECHECK_MS));
                entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
            }
            return;
        }
        let Some(cached) = state.sim.living.bot_visibility.views.get(&bot_id).cloned() else {
            drop_retaliation(state, bot_id);
            return;
        };
        // Attack.prepareSkillDamage(bot, target, magic): hitModifier (target
        // elemental weakness) * C4WeaponSA.pvpMultiplier(bot, target, 'magic').
        let Some(target_terms) =
            crate::game_server::damage_modifiers::target_hit_terms(state, pending.target_id, wall_now)
        else {
            drop_retaliation(state, bot_id);
            return;
        };
        let modifier = crate::game_server::damage_modifiers::combined_damage_modifier(
            true,
            true,
            pending.trait_kind,
            cached.view.combat.weapon_kind,
            true,
            PvpDamageKind::Magic,
            &cached.view.combat.damage_modifiers,
            &target_terms,
        );
        let m_crit_rate = magic_critical_rate(
            cached.view.combat.m_crit_rate_mul,
            cached.view.combat.m_crit_rate_add,
            cached.view.combat.wit,
            cached.view.combat.weapon_kind.is_armed(),
        );
        let outcome = resolve_magic_skill_hit(
            &MagicSkillAttacker {
                level: cached.view.level,
                m_atk: cached.view.combat.m_atk,
                m_crit_rate,
                spiritshot: false,
                blessed_spiritshot: false,
            },
            &MagicSkillDefender {
                level: pending.target_level,
                m_def: pending.target_m_def,
            },
            pending.power,
            pending.magic_level,
            pending.level_depend,
            pending.rolls_magic,
            modifier,
            &mut state.npc_world.rng,
        );
        let launched_pkt = encode_magic_skill_launched(
            bot_id as i32,
            pending.skill_id as i32,
            pending.level,
            &[pending.target_id as i32],
        );
        broadcast_bot_packet_in_state(state, bot_id, &launched_pkt, outbound);
        if outcome.damage > 0 {
            apply_bot_damage(
                refresh,
                state,
                entity,
                pending.target_id,
                outcome.damage,
                wall_now,
                outbound,
            );
        }
        if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
            entry.pending = None;
            entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
        }
        return;
    }
    let Some(&attacker_conn) = state.char_to_conn.get(&attacker_i64) else {
        drop_retaliation(state, bot_id);
        return;
    };
    let attacker_info = state.sessions.get(&attacker_conn).and_then(|s| {
        if s.phase != ConnPhase::InWorld || !s.known_bots.contains(&bot_id) {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let snap = state.hot_world.get_entity(actor.char_id as u32)?;
        if (snap.flags & FLAG_ALIVE) == 0 {
            return None;
        }
        Some((
            actor.char_id as u32,
            actor.name.clone(),
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(snap.z),
            actor.head,
            actor.radius,
            actor.level,
            actor.combat.p_def,
            actor.combat.evasion,
            actor.combat.shield_p_def,
            actor.combat.shield_rate,
            actor.combat.shield_def_angle,
            actor.combat.dex,
            actor.combat.m_def,
            f64::from(snap.max_hp),
        ))
    });
    let Some((
        attacker_id,
        attacker_name,
        ax,
        ay,
        az,
        attacker_head,
        attacker_radius,
        attacker_level,
        attacker_p_def,
        attacker_evasion,
        attacker_shield_p_def,
        attacker_shield_rate,
        attacker_shield_def_angle,
        attacker_dex,
        attacker_m_def,
        attacker_max_hp,
    )) = attacker_info
    else {
        drop_retaliation(state, bot_id);
        return;
    };
    if epoch_now < next_action_ms {
        return;
    }
    let Some(cached) = state.sim.living.bot_visibility.views.get(&bot_id).cloned() else {
        drop_retaliation(state, bot_id);
        return;
    };
    let bx = f64::from(bot_snap.x);
    let by = f64::from(bot_snap.y);
    let bz = f64::from(bot_snap.z);
    let bot_radius = cached.view.radius;
    let dist = distance_2d(bx, by, ax, ay);
    // Magic skill cast when the bot has an offensive spell and enough MP.
    if let Some(skill) = cached.skill.clone() {
        if skill.magic
            && dist <= skill.range.max(0.0) + 1.0
            && f64::from(bot_snap.mp) >= skill.mp_cost
        {
            let speed = f64::from(cached.view.cast_spd);
            let hit_time = calc_skill_hit_time(
                skill.base_hit_time,
                speed,
                true,
                false,
                skill.static_hit_time,
            );
            let reuse_ms =
                calc_skill_reuse_ms(skill.base_reuse, speed, skill.static_reuse, 1.0, 1.0);
            let hit_time_wire = js_num_to_wire_i32(hit_time);
            let reuse_wire = reuse_ms.min(i32::MAX as u64) as i32;
            let started_pkt = encode_skill_started(
                bot_id as i32,
                attacker_id as i32,
                skill.skill_id as i32,
                skill.level,
                hit_time_wire,
                reuse_wire,
                f64_to_i32(bx),
                f64_to_i32(by),
                f64_to_i32(bz),
            );
            broadcast_bot_packet_in_state(state, bot_id, &started_pkt, outbound);
            let hit_time_ms = hit_time.round().max(0.0) as u64;
            let new_mp = (f64::from(bot_snap.mp) - skill.mp_cost).max(0.0);
            if let Some(bot) = state.sim.living.bots.get_mut(idx) {
                bot.mp = new_mp.min(bot.max_mp);
            }
            let _ = state.hot_world.set_vitals(
                entity,
                bot_snap.hp,
                bot_snap.max_hp,
                new_mp as f32,
                bot_snap.max_mp,
                bot_snap.cp,
                bot_snap.max_cp,
            );
            let land_at_ms = epoch_now.saturating_add(hit_time_ms);
            // Reuse delay runs from cast start and may outlast the hit time.
            let next_action_ms = land_at_ms.max(epoch_now.saturating_add(reuse_ms));
            if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
                entry.pending = Some(BotPendingSkill {
                    target_id: attacker_id,
                    attacker_char_id: i64::from(attacker_id),
                    attacker_name,
                    target_level: attacker_level,
                    target_m_def: attacker_m_def,
                    land_at_ms,
                    skill_id: skill.skill_id,
                    level: skill.level,
                    trait_kind: skill.trait_kind,
                    power: skill.power,
                    magic_level: skill.magic_level,
                    level_depend: skill.level_depend,
                    rolls_magic: skill.rolls_magic,
                });
                entry.next_action_ms = next_action_ms;
                entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
            }
            return;
        }
    }
    if !is_within_range(
        bx,
        by,
        bot_radius,
        ax,
        ay,
        attacker_radius,
        cached.view.combat.attack_range,
    ) {
        if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
            entry.next_action_ms = epoch_now.saturating_add(BOT_RETALIATE_RECHECK_MS);
            entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
        }
        return;
    }
    // Melee retaliation swing.
    let head = compute_l2_heading(ax - bx, ay - by, 0);
    if let Some(track) = state.sim.living.bot_visibility.tracked.get_mut(&bot_id) {
        track.head = head;
    }
    let timing = attack_times(
        f64::from(cached.view.combat.atk_spd),
        cached.view.combat.weapon_kind.is_bow(),
        cached.view.combat.reuse_delay,
        1.0,
    );
    let pos_ctx = position_context(
        bx,
        by,
        ax,
        ay,
        attacker_head,
        crate::game_server::stat_sources::is_game_night_now(),
    );
    let facing = is_facing(
        ax,
        ay,
        attacker_head,
        bx,
        by,
        attacker_shield_def_angle,
    );
    // Attack.prepareMeleeHit(bot, player): hitModifier(weapon/undead/race) *
    // pvpPhysDmg, since both the bot and the hot player are playable actors.
    let Some(target_terms) =
        crate::game_server::damage_modifiers::target_hit_terms(state, attacker_id, wall_now)
    else {
        if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
            entry.next_action_ms = epoch_now.saturating_add(BOT_RETALIATE_RECHECK_MS);
        }
        return;
    };
    let modifier = crate::game_server::damage_modifiers::combined_damage_modifier(
        false,
        false,
        DamageTrait::None,
        cached.view.combat.weapon_kind,
        true,
        PvpDamageKind::Melee,
        &cached.view.combat.damage_modifiers,
        &target_terms,
    );
    let (critical_anger, anger_hp_cost, _) = l2_hot_combat_core::critical_anger_proc(
        cached.view.equipped_weapon_self_id(),
        f64::from(bot_snap.hp),
    );
    let attacker = MeleeAttacker {
        p_atk: cached.view.combat.p_atk,
        p_atk_rnd: cached.view.combat.p_atk_rnd,
        accur: cached.view.combat.accur,
        crit_rate: cached.view.combat.crit_rate,
        crit_damage_mul: cached.view.combat.crit_damage_mul,
        crit_damage_add: cached.view.combat.crit_damage_add,
        // Pre-cutover bots attack through Attack.prepareMeleeHit, which passes
        // WeaponSA.criticalAnger(actor): Stormbringer 4681 adds 248 while the
        // bot's HP is above 12 and deducts 12 HP on a landed crit.
        critical_anger,
        bow: cached.view.combat.weapon_kind.is_bow(),
        soulshot: false,
        soulshot_grade_flag: 0,
    };
    let defender = MeleeDefender {
        p_def: attacker_p_def,
        evasion: attacker_evasion,
        shield_p_def: attacker_shield_p_def,
        shield_rate: attacker_shield_rate,
        dex: attacker_dex,
        max_hp: attacker_max_hp,
        reflect_pct: crate::game_server::combat::reflect_dam_for_entity(state, attacker_id, wall_now),
    };
    let outcome = resolve_melee_hit(
        &attacker,
        &defender,
        pos_ctx,
        bz - az,
        facing,
        modifier,
        &mut state.npc_world.rng,
    );
    let atk_pkt = encode_attack(
        bot_id as i32,
        attacker_id as i32,
        outcome.damage,
        outcome.flags,
        f64_to_i32(bx),
        f64_to_i32(by),
        f64_to_i32(bz),
        &[],
    );
    broadcast_bot_packet_in_state(state, bot_id, &atk_pkt, outbound);
    if outcome.landed && (outcome.damage > 0 || outcome.reflected > 0) {
        if outcome.critical && anger_hp_cost > 0.0 && f64::from(bot_snap.hp) > anger_hp_cost {
            let new_hp = (f64::from(bot_snap.hp) - anger_hp_cost).max(1.0) as f32;
            if new_hp < bot_snap.hp {
                if let Some(bot) = state.sim.living.bots.get_mut(idx) {
                    bot.hp = f64::from(new_hp).min(bot.max_hp);
                }
                let _ = state.hot_world.set_vitals(
                    entity,
                    new_hp,
                    bot_snap.max_hp,
                    bot_snap.mp,
                    bot_snap.max_mp,
                    bot_snap.cp,
                    bot_snap.max_cp,
                );
                let status_pkt = build_vitals_status_update(
                    entity as i32,
                    f64::from(new_hp),
                    f64::from(bot_snap.max_hp),
                    f64::from(bot_snap.mp),
                    f64::from(bot_snap.max_mp),
                    f64::from(bot_snap.cp),
                    f64::from(bot_snap.max_cp),
                );
                broadcast_bot_packet_in_state(state, bot_id, &status_pkt, outbound);
            }
        }
        if outcome.damage > 0 {
            apply_bot_damage(
                refresh,
                state,
                entity,
                attacker_id,
                outcome.damage,
                wall_now,
                outbound,
            );
        }
        if outcome.reflected > 0 {
            if let Some((world_data, store)) = refresh {
                if state
                    .hot_world
                    .get_entity(entity)
                    .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
                {
                    crate::game_server::combat::apply_damage_with_stats(
                        world_data,
                        store,
                        state,
                        attacker_id,
                        entity,
                        outcome.reflected,
                        wall_now,
                        outbound,
                    );
                }
            }
        }
    }
    let cycle_ms = timing.cycle_ms.round().max(1.0) as u64;
    if let Some(entry) = state.sim.living.bot_visibility.retaliation.get_mut(&bot_id) {
        entry.next_action_ms = epoch_now.saturating_add(cycle_ms);
        entry.expires_at_ms = epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS);
    }
}

fn should_track_bot(bot: &BotState, players: &[(f64, f64)], watch_sq: f64, aoi_sq: f64) -> bool {
    if players.is_empty() {
        return false;
    }
    if bot.activity == "party_companion" {
        return true;
    }
    let bx = f64::from(bot.loc_x);
    let by = f64::from(bot.loc_y);
    let mut nearest_sq = f64::INFINITY;
    for &(px, py) in players {
        let dx = bx - px;
        let dy = by - py;
        let sq = dx * dx + dy * dy;
        if sq < nearest_sq {
            nearest_sq = sq;
        }
    }
    // Bots inside the client view are always eligible; bots in the approach
    // margin are only kept hot when the living-world flashlight already did.
    nearest_sq <= watch_sq && (bot.phase == "hot" || nearest_sq <= aoi_sq)
}

fn is_party_copromote_eligible(bot: &BotState) -> bool {
    !bot.dead
        && bot.activity != "dead"
        && bot.party_id.is_some()
        && bot.activity != "party_companion"
        && !super::living_world::is_non_hunting_town_activity(&bot.activity)
        && bot.afk_shop.is_none()
        && bot.merchant_title.is_none()
        && bot_store_state(bot).is_none()
}

/// Synchronizes hot bots near online players into `hot_world` + `aoi_grid`
/// and emits movement/store/revive packets. Returns `true` when the tracked
/// set or a tracked position changed (the caller then refreshes AoI).
pub(super) fn sync_visible_bots(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    _now_epoch_ms: u64,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let mut players: Vec<(f64, f64)> = Vec::with_capacity(state.char_to_conn.len());
    for &conn_id in state.char_to_conn.values() {
        let Some(session) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.pending_appear.is_none())
        else {
            continue;
        };
        let Some(actor) = session.actor.as_ref() else {
            continue;
        };
        if let Some(snap) = state.hot_world.get_entity(actor.char_id as u32) {
            players.push((f64::from(snap.x), f64::from(snap.y)));
        }
    }
    let WorldState {
        sim,
        hot_world,
        aoi_grid,
        sessions,
        char_to_conn,
        ..
    } = state;
    let olympiad = &sim.olympiad;
    let watch_radius = aoi_radius.max(0.0) + BOT_AOI_MARGIN;
    let watch_sq = watch_radius * watch_radius;
    let aoi_sq = aoi_radius.max(0.0) * aoi_radius.max(0.0);
    // Never mirror a bot-account character that is currently a live player.
    let mut decisions: Vec<bool> = sim
        .living
        .bots
        .iter()
        .map(|bot| {
            !char_to_conn.contains_key(&bot.id) && should_track_bot(bot, &players, watch_sq, aoi_sq)
        })
        .collect();
    // Atomic AoI co-promotion for eligible hunting bot-only parties: single-pass
    // O(N + sum of triggered party sizes) via LivingWorld's O(1) party indexes.
    if !players.is_empty() {
        let mut copromote_triggers: HashMap<&str, Vec<(i32, i32, i32)>> = HashMap::new();
        for (idx, bot) in sim.living.bots.iter().enumerate() {
            if !decisions[idx] || !is_party_copromote_eligible(bot) {
                continue;
            }
            if let Some(pid) = sim.living.party_id_for_bot(bot.id) {
                if bot.party_id.as_deref() == Some(pid) {
                    copromote_triggers
                        .entry(pid)
                        .or_default()
                        .push((bot.loc_x, bot.loc_y, bot.loc_z));
                }
            }
        }
        let copromote_sq = PARTY_AOI_COPROMOTE_RADIUS * PARTY_AOI_COPROMOTE_RADIUS;
        let mut to_promote: Vec<usize> = Vec::new();
        for (pid, anchors) in copromote_triggers {
            let Some(party) = sim.living.party_by_id(pid) else {
                continue;
            };
            for &member_id in &party.members {
                if char_to_conn.contains_key(&member_id) {
                    continue;
                }
                let Some(&m_idx) = sim.living.by_id.get(&member_id) else {
                    continue;
                };
                if decisions[m_idx] {
                    continue;
                }
                let member = &sim.living.bots[m_idx];
                if !is_party_copromote_eligible(member) || member.party_id.as_deref() != Some(pid)
                {
                    continue;
                }
                let near_trigger = anchors.iter().any(|&(ax, ay, az)| {
                    let dx = f64::from(member.loc_x) - f64::from(ax);
                    let dy = f64::from(member.loc_y) - f64::from(ay);
                    let dz = f64::from(member.loc_z) - f64::from(az);
                    dx * dx + dy * dy + dz * dz < copromote_sq
                });
                if near_trigger {
                    to_promote.push(m_idx);
                }
            }
        }
        for m_idx in to_promote {
            decisions[m_idx] = true;
        }
    }
    let LivingWorld {
        bots,
        by_id,
        clans,
        clan_crest_cache,
        bot_visibility,
        ..
    } = &mut sim.living;
    // Rebuild actor views only for newly tracked or level/clan/class-changed bots.
    let mut rebuild: Vec<usize> = Vec::new();
    for (idx, bot) in bots.iter().enumerate() {
        if !decisions[idx] {
            continue;
        }
        let needs_view = match bot_visibility.views.get(&bot.id) {
            Some(cached) => {
                cached.view.level != bot.level
                    || cached.view.clan_id != bot.clan_id
                    || cached.view.class_id
                        != i32::try_from(bot.class_id).unwrap_or(cached.view.class_id)
                    || clan_crest_cache
                        .get(&bot.clan_id)
                        .is_some_and(|&(crest_id, ally_id, ally_crest_id)| {
                            cached.view.clan_crest_id != crest_id
                                || cached.view.clan_ally_id != ally_id
                                || cached.view.clan_ally_crest_id != ally_crest_id
                        })
            }
            None => true,
        };
        if needs_view {
            rebuild.push(idx);
        }
    }
    // Bots already known to viewers whose view is rebuilt (clan/level/class change)
    // or whose Noblesse/Hero flags flipped get a fresh CharInfo + RelationChanged.
    let mut updated_views: std::collections::HashSet<i64> = std::collections::HashSet::new();
    for &idx in &rebuild {
        let bot = &bots[idx];
        if bot_visibility.tracked.contains_key(&bot.id) {
            updated_views.insert(bot.id);
        }
    }
    for (idx, bot) in bots.iter().enumerate() {
        if !decisions[idx] {
            continue;
        }
        let is_noble = olympiad.noblesse_chars.contains(&bot.id);
        let is_hero = olympiad.active_heroes.contains(&bot.id);
        if let Some(cached) = bot_visibility.views.get_mut(&bot.id) {
            if cached.view.is_noble != is_noble || cached.view.is_hero != is_hero {
                cached.view.is_noble = is_noble;
                cached.view.is_hero = is_hero;
                if bot_visibility.tracked.contains_key(&bot.id) {
                    updated_views.insert(bot.id);
                }
            }
        }
    }
    if !rebuild.is_empty() {
        // Fetch character records + skills in one locked batch, then build the
        // views after releasing the store lock (no per-bot store lock in sync).
        let fetched: Option<Vec<BotViewSource>> = store.lock().ok().map(|st| {
            rebuild
                .iter()
                .map(|&idx| {
                    let bot = &bots[idx];
                    BotViewSource {
                        idx,
                        character: st.character_by_id(bot.id),
                        skills: st.skills_for_character(bot.id),
                    }
                })
                .collect()
        });
        match fetched {
            Some(rows) => {
                for source in rows {
                    let bot = &bots[source.idx];
                    let mut view =
                        build_bot_view_from(bot, world_data, source.character, &source.skills);
                    view.view.is_noble = olympiad.noblesse_chars.contains(&bot.id);
                    view.view.is_hero = olympiad.active_heroes.contains(&bot.id);
                    bot_visibility.views.insert(bot.id, view);
                }
            }
            None => {
                for &idx in &rebuild {
                    let bot = &bots[idx];
                    let mut view = build_bot_view_no_store(bot, world_data);
                    view.view.is_noble = olympiad.noblesse_chars.contains(&bot.id);
                    view.view.is_hero = olympiad.active_heroes.contains(&bot.id);
                    bot_visibility.views.insert(bot.id, view);
                }
            }
        }
    }
    let mut changed = false;
    let mut reset_follow_bots: Vec<usize> = Vec::new();
    for (idx, bot) in bots.iter().enumerate() {
        let should = decisions[idx];
        let bot_id = bot.id;
        let Ok(entity) = u32::try_from(bot_id) else {
            continue;
        };
        if !should {
            if bot_visibility.tracked.remove(&bot_id).is_some() {
                bot_visibility.retaliation.remove(&bot_id);
                bot_visibility.pve.remove(&bot_id);
                bot_visibility.party_follow.remove(&bot_id);
                bot_visibility.companion_next_path_ms.remove(&bot_id);
                bot_visibility.companion_pending_errand.remove(&bot_id);
                bot_visibility.companion_buffs.remove(&bot_id);
                // A live player (bot account logged in) owns the hot entity and
                // AoI entry; only remove entities that this layer created.
                if !char_to_conn.contains_key(&bot_id) {
                    hot_world.remove_entity(entity);
                    aoi_grid.remove(entity);
                }
                changed = true;
            }
            continue;
        }
        let (_, _, max_cp) = world_data.vitals_for(bot.class_id, bot.level.max(1) as u32);
        let pos = (bot.loc_x, bot.loc_y, bot.loc_z);
        if let std::collections::hash_map::Entry::Vacant(entry) =
            bot_visibility.tracked.entry(bot_id)
        {
            let alive = !bot.dead;
            if !alive {
                bot_visibility.party_follow.remove(&bot_id);
            }
            let flags = FLAG_BOT | if alive { FLAG_ALIVE } else { 0 };
            let spec = EntitySpec {
                entity_id: entity,
                flags,
                hp: bot.hp.max(0.0) as f32,
                max_hp: bot.max_hp.max(1.0) as f32,
                mp: bot.mp.max(0.0) as f32,
                max_mp: bot.max_mp.max(1.0) as f32,
                cp: if alive { max_cp as f32 } else { 0.0 },
                max_cp: max_cp as f32,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: bot.loc_x as f32,
                y: bot.loc_y as f32,
                z: bot.loc_z as f32,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            };
            if hot_world.upsert_entity(spec).is_err() {
                continue;
            }
            aoi_grid.upsert(entity, f64::from(bot.loc_x), f64::from(bot.loc_y));
            let head = compute_l2_heading(
                f64::from(bot.target_x - bot.loc_x),
                f64::from(bot.target_y - bot.loc_y),
                0,
            );
            let store_state = bot_store_state(bot);
            // The arrival packet already carries MoveToLocation for a walking
            // bot, so remember the leg to avoid a duplicate broadcast.
            let initial_target = bot_move_leg(bot);
            entry.insert(BotTrack {
                last_target: initial_target,
                last_pos: Some(pos),
                last_store: store_state,
                was_dead: bot.dead,
                head,
                cp: if alive { max_cp } else { 0.0 },
                max_cp,
                last_geo_snap_epoch: bot.geo_snap_epoch,
            });
            changed = true;
            continue;
        }
        // Existing tracked bot: refresh position, vitals, flags and events.
        let (
            last_target,
            last_pos,
            was_dead,
            mut head,
            mut cp,
            mut max_cp_tracked,
            last_geo_snap_epoch,
        ) = {
            let track = &bot_visibility.tracked[&bot_id];
            (
                track.last_target,
                track.last_pos,
                track.was_dead,
                track.head,
                track.cp,
                track.max_cp,
                track.last_geo_snap_epoch,
            )
        };
        // Track max CP changes (level-up/class change) so the StatusUpdate and
        // hot entity stay in sync; full CP follows a raised cap.
        if (max_cp - max_cp_tracked).abs() > f64::EPSILON {
            let was_full = (cp - max_cp_tracked).abs() <= f64::EPSILON;
            max_cp_tracked = max_cp;
            cp = if was_full { max_cp } else { cp.min(max_cp) };
        }
        let snap = hot_world.get_entity(entity);
        let alive = !bot.dead;
        let reviving = was_dead && alive;
        let want_flags = FLAG_BOT | if alive { FLAG_ALIVE } else { 0 };
        if let Some(snap) = snap {
            if (snap.flags & (FLAG_ALIVE | FLAG_BOT)) != (want_flags & (FLAG_ALIVE | FLAG_BOT)) {
                let _ = hot_world.set_flags(entity, want_flags);
            }
            if last_pos != Some(pos) {
                let _ = hot_world.set_position(
                    entity,
                    bot.loc_x as f32,
                    bot.loc_y as f32,
                    bot.loc_z as f32,
                );
                aoi_grid.upsert(entity, f64::from(bot.loc_x), f64::from(bot.loc_y));
                changed = true;
            }
            let want_hp = if alive {
                bot.hp.max(0.0).min(bot.max_hp) as f32
            } else {
                0.0
            };
            let want_mp = bot.mp.max(0.0).min(bot.max_mp) as f32;
            let want_cp = if alive {
                if reviving {
                    max_cp_tracked as f32
                } else {
                    cp.min(max_cp_tracked) as f32
                }
            } else {
                0.0
            };
            if snap.hp != want_hp
                || snap.mp != want_mp
                || snap.cp != want_cp
                || snap.max_hp != bot.max_hp.max(1.0) as f32
                || snap.max_mp != bot.max_mp.max(1.0) as f32
            {
                let _ = hot_world.set_vitals(
                    entity,
                    want_hp,
                    bot.max_hp.max(1.0) as f32,
                    want_mp,
                    bot.max_mp.max(1.0) as f32,
                    want_cp,
                    max_cp_tracked as f32,
                );
            }
        }
        // Revive transition observed from living-world state.
        if was_dead && alive {
            let revive_pkt = encode_revive(bot_id as i32);
            let social_pkt = encode_social_action(bot_id as i32, 9);
            let vitals_pkt = build_vitals_status_update(
                bot_id as i32,
                bot.hp.min(bot.max_hp),
                bot.max_hp,
                bot.mp.min(bot.max_mp),
                bot.max_mp,
                max_cp_tracked,
                max_cp_tracked,
            );
            broadcast_bot_packet(sessions, bot_id, &revive_pkt, outbound);
            broadcast_bot_packet(sessions, bot_id, &social_pkt, outbound);
            broadcast_bot_packet(sessions, bot_id, &vitals_pkt, outbound);
            if let Some(track) = bot_visibility.tracked.get_mut(&bot_id) {
                track.last_target = None;
                track.was_dead = false;
                track.cp = track.max_cp;
            }
            cp = max_cp_tracked;
            changed = true;
        }
        // Late geodata stand-point snap after the bot was already visible to
        // viewers: emit TeleportToLocation (0x28) so clients never drift silently.
        let geo_snapped = bot.geo_snap_epoch != last_geo_snap_epoch;
        let had_party_follow = if geo_snapped {
            if let Some(pve) = bot_visibility.pve.get_mut(&bot_id) {
                pve.clear_route_and_move_target();
            }
            bot_visibility.companion_next_path_ms.remove(&bot_id);
            bot_visibility.party_follow.remove(&bot_id)
        } else {
            false
        };
        if !alive {
            bot_visibility.party_follow.remove(&bot_id);
        }
        if geo_snapped && alive {
            let tp_pkt = encode_teleport_to_location(
                bot_id as i32,
                bot.loc_x,
                bot.loc_y,
                bot.loc_z,
                false,
            );
            broadcast_bot_packet(sessions, bot_id, &tp_pkt, outbound);
            if let Some(track) = bot_visibility.tracked.get_mut(&bot_id) {
                track.last_target = None;
                track.last_geo_snap_epoch = bot.geo_snap_epoch;
            }
            changed = true;
        } else if geo_snapped {
            if let Some(track) = bot_visibility.tracked.get_mut(&bot_id) {
                track.last_geo_snap_epoch = bot.geo_snap_epoch;
            }
        }
        if had_party_follow {
            reset_follow_bots.push(idx);
        }
        // Movement leg changes (MoveToLocation / StopMove). Active PvE bots and
        // bot-only party follow legs are driven exclusively by `hot_bot_combat`,
        // and party companions are driven immediately by
        // `sync_companion_move_event`, so do not override them with stale 1 Hz
        // StopMove / retarget snaps.
        let movement_owned = bot_visibility.is_hot_movement_owned(bot_id);
        let companion_owned = bot.activity == "party_companion";
        let eff_last_target = if geo_snapped { None } else { last_target };
        let leg = bot_move_leg(bot);
        if !movement_owned && !companion_owned && !had_party_follow {
            if let Some(target) = leg.filter(|target| eff_last_target != Some(*target)) {
                let pkt = encode_move_to_location(
                    bot_id as i32,
                    target.0,
                    target.1,
                    target.2,
                    bot.loc_x,
                    bot.loc_y,
                    bot.loc_z,
                );
                broadcast_bot_packet(sessions, bot_id, &pkt, outbound);
                head = compute_l2_heading(
                    f64::from(target.0 - bot.loc_x),
                    f64::from(target.1 - bot.loc_y),
                    head,
                );
                if let Some(track) = bot_visibility.tracked.get_mut(&bot_id) {
                    track.last_target = Some(target);
                    track.head = head;
                }
            } else if leg.is_none() && eff_last_target.is_some() {
                if !bot.dead {
                    // Close at the exact target when the bot reached it; otherwise
                    // stop where it stands (e.g. a merchant that never walks).
                    let at_target = bot.activity != "merchant"
                        && bot.route.is_empty()
                        && flat_dist(
                            f64::from(bot.loc_x),
                            f64::from(bot.loc_y),
                            f64::from(bot.target_x),
                            f64::from(bot.target_y),
                        ) <= BOT_ARRIVAL_STOP_RADIUS;
                    let (stop_x, stop_y, stop_z) = if at_target {
                        (bot.target_x, bot.target_y, bot.target_z)
                    } else {
                        (bot.loc_x, bot.loc_y, bot.loc_z)
                    };
                    let pkt = encode_stop_move(bot_id as i32, stop_x, stop_y, stop_z, head);
                    broadcast_bot_packet(sessions, bot_id, &pkt, outbound);
                }
                if let Some(track) = bot_visibility.tracked.get_mut(&bot_id) {
                    track.last_target = None;
                }
            }
        }
        // Private store title/type changes (borrow cached store state; zero String clone when unchanged).
        let store_state = bot_store_state(bot);
        let mut pending_store_msg: Option<Vec<u8>> = None;
        let (store_changed, had_last_store, store_type_changed) = {
            let last_store = &bot_visibility.tracked[&bot_id].last_store;
            let changed = *last_store != store_state;
            let had = last_store.is_some();
            let type_changed =
                last_store.as_ref().map(|(t, _)| *t) != store_state.as_ref().map(|(t, _)| *t);
            (changed, had, type_changed)
        };
        if store_changed {
            if had_last_store && store_type_changed {
                // Shop closed or switched type (e.g. sell -> buy/craft): close open
                // buyer windows so stale trade requests are rejected cleanly.
                for session in sessions.values_mut() {
                    if session
                        .active_merchant_trade
                        .is_some_and(|t| t.merchant_char_id == bot_id)
                    {
                        session.active_merchant_trade = None;
                    }
                }
            }
            if let Some((store_type, title)) = &store_state {
                // Defer PrivateStoreMsg until after CharInfo (0x03) so the client
                // updates privateStoreType before applying the store title.
                pending_store_msg = Some(encode_store_msg(bot_id as i32, *store_type, title));
                updated_views.insert(bot_id);
            } else if had_last_store {
                updated_views.insert(bot_id);
            }
            if let Some(track) = bot_visibility.tracked.get_mut(&bot_id) {
                track.last_store = store_state;
            }
        }
        if updated_views.contains(&bot_id) {
            let is_noble = olympiad.noblesse_chars.contains(&bot_id);
            let is_hero = olympiad.active_heroes.contains(&bot_id);
            if let Some(ci) = bot_char_info_from(
                bots,
                by_id,
                &bot_visibility.views,
                hot_world,
                bot_id,
                is_noble,
                is_hero,
            ) {
                let viewers: Vec<(u64, i64)> = sessions
                    .iter()
                    .filter_map(|(&viewer_conn, session)| {
                        if session.phase != ConnPhase::InWorld
                            || session.pending_appear.is_some()
                            || !session.known_bots.contains(&bot_id)
                        {
                            return None;
                        }
                        session
                            .actor
                            .as_ref()
                            .map(|actor| (viewer_conn, actor.clan_id))
                    })
                    .collect();
                for (viewer_conn, viewer_clan) in viewers {
                    let relation = relation_changed_from(
                        clans,
                        &sim.player_clan_wars,
                        bots,
                        by_id,
                        &bot_visibility.views,
                        viewer_clan,
                        bot_id,
                    );
                    queue_send(sessions, viewer_conn, &ci, outbound);
                    queue_send(sessions, viewer_conn, &relation, outbound);
                }
            }
            changed = true;
        }
        if let Some(pkt) = pending_store_msg {
            broadcast_bot_packet(sessions, bot_id, &pkt, outbound);
        }
        if let Some(track) = bot_visibility.tracked.get_mut(&bot_id) {
            track.last_pos = Some(pos);
            track.max_cp = max_cp_tracked;
            if alive {
                track.cp = cp;
            }
        }
    }
    for idx in reset_follow_bots {
        let bot = &mut bots[idx];
        bot.target_x = bot.loc_x;
        bot.target_y = bot.loc_y;
        bot.target_z = bot.loc_z;
        bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
        bot.move_ends_ms = bot.move_started_ms;
        bot.route.clear();
    }
    {
        let tracked = &bot_visibility.tracked;
        bot_visibility
            .retaliation
            .retain(|id, _| tracked.contains_key(id));
    }
    changed
}

pub(super) fn find_known_bot_by_name(state: &WorldState, conn_id: u64, name: &str) -> Option<i64> {
    let session = state.sessions.get(&conn_id)?;
    let living = &state.sim.living;
    for &bot_id in &session.known_bots {
        if let Some(&idx) = living.by_id.get(&bot_id) {
            if living.bots[idx].name.eq_ignore_ascii_case(name.trim()) {
                return Some(bot_id);
            }
        }
    }
    None
}

fn total_adena(items: &[ItemRecord]) -> i64 {
    items
        .iter()
        .filter(|it| it.self_id == ADENA_ITEM_ID && !it.equipped && it.amount > 0)
        .map(|it| it.amount)
        .fold(0i64, i64::saturating_add)
}

fn clear_bot_trade(state: &mut WorldState, conn_id: u64) {
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.active_merchant_trade = None;
    }
}

/// Clears bot-store trade windows that went stale: the bot left AoI, died,
/// closed its store (sold out / revision bump), or the buyer walked out of the
/// 150-unit range. Bounded by the number of open trades.
pub(super) fn tick_bot_trades(state: &mut WorldState) {
    let mut stale: Vec<u64> = Vec::new();
    for (&conn_id, session) in &state.sessions {
        let Some(trade) = session.active_merchant_trade else {
            continue;
        };
        let seller_id = trade.merchant_char_id;
        if !state.sim.living.by_id.contains_key(&seller_id)
            || state.char_to_conn.contains_key(&seller_id)
        {
            // Real-player seller trade: handled by the player store path.
            continue;
        }
        let is_stale = match session.actor.as_ref() {
            None => true,
            Some(actor) => {
                !session.known_bots.contains(&seller_id)
                    || !state.sim.living.bot_visibility.is_tracked(seller_id)
                    || state.sim.living.by_id.get(&seller_id).is_none_or(|&idx| {
                        let bot = &state.sim.living.bots[idx];
                        let Some((store_type, _)) = bot_store_state(bot) else {
                            return true;
                        };
                        (store_type != 1 && store_type != 3)
                            || bot.dead
                            || (store_type == 3 && trade.package_sale)
                            || (store_type == 1
                                && bot
                                    .afk_shop
                                    .as_ref()
                                    .map_or(trade.package_sale, |s| trade.package_sale != s.package_sale))
                            || trade.revision != bot_store_revision(bot)
                    })
                    || state
                        .hot_world
                        .get_entity(actor.char_id as u32)
                        .is_none_or(|snap| (snap.flags & FLAG_ALIVE) == 0)
                    || state
                        .hot_world
                        .get_entity(seller_id as u32)
                        .is_none_or(|snap| (snap.flags & FLAG_ALIVE) == 0)
                    || match (
                        state.hot_world.get_entity(actor.char_id as u32),
                        state.hot_world.get_entity(seller_id as u32),
                    ) {
                        (Some(bsnap), Some(ssnap)) => {
                            let dx = f64::from(bsnap.x) - f64::from(ssnap.x);
                            let dy = f64::from(bsnap.y) - f64::from(ssnap.y);
                            let dz = f64::from(bsnap.z) - f64::from(ssnap.z);
                            (dx * dx + dy * dy + dz * dz)
                                > (BOT_STORE_INTERACT_RANGE * BOT_STORE_INTERACT_RANGE)
                        }
                        _ => true,
                    }
            }
        };
        if is_stale {
            stale.push(conn_id);
        }
    }
    for conn_id in stale {
        clear_bot_trade(state, conn_id);
    }
}

/// Opens a bot merchant native sell-store window for a player second-click.
fn open_bot_store(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    bot_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let fail = encode_action_failed();
    let Some((buyer_id, buyer_store_type)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let a = s.actor.as_ref()?;
        Some((a.char_id, a.private_store_type))
    }) else {
        return false;
    };
    if buyer_store_type != crate::game_server::private_store::PRIVATE_STORE_NONE {
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return true;
    }
    let Some(buyer_entity) = bot_entity(buyer_id) else {
        return false;
    };
    let Some(bsnap) = state.hot_world.get_entity(buyer_entity) else {
        return false;
    };
    if (bsnap.flags & FLAG_ALIVE) == 0 {
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return true;
    }
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        return false;
    };
    let bot = state.sim.living.bots[idx].clone();
    let Some((store_type, title)) = bot_store_state(&bot) else {
        return false;
    };
    if store_type != 1 && store_type != 3 {
        return false;
    }
    let Some(bot_entity_id) = bot_entity(bot_id) else {
        return false;
    };
    let Some(ssnap) = state.hot_world.get_entity(bot_entity_id) else {
        return false;
    };
    if (ssnap.flags & FLAG_ALIVE) == 0 || bot.dead {
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return true;
    }
    let dx = f64::from(bsnap.x) - f64::from(ssnap.x);
    let dy = f64::from(bsnap.y) - f64::from(ssnap.y);
    let dz = f64::from(bsnap.z) - f64::from(ssnap.z);
    if (dx * dx + dy * dy + dz * dz) > (BOT_STORE_INTERACT_RANGE * BOT_STORE_INTERACT_RANGE) {
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return true;
    }
    if let Some(afk_shop) = &bot.afk_shop {
        let revision = afk_shop.revision.max(1);
        if afk_shop.store_type == 3 {
            let (visitor_items, locked) = store
                .lock()
                .ok()
                .and_then(|st| {
                    let ch = st.character_by_id(buyer_id)?;
                    let locked: std::collections::HashSet<i64> = ch
                        .items
                        .iter()
                        .filter(|it| {
                            crate::game_server::summon::is_pet_control_item_locked(state, &st, buyer_id, it.id)
                        })
                        .map(|it| it.id)
                        .collect();
                    Some((ch.items, locked))
                })
                .unwrap_or_default();
            let mut rows = Vec::with_capacity(afk_shop.lines.len() * PS_LIST_BUY_F64_STRIDE);
            for wanted in &afk_shop.lines {
                if wanted.count <= 0 {
                    continue;
                }
                let matched = visitor_items.iter().find(|it| {
                    let kind = world_data
                        .static_world
                        .get_item_meta(it.self_id)
                        .map(|m| m.kind.as_str());
                    it.self_id == wanted.self_id
                        && it.amount > 0
                        && wanted.enchant >= 0
                        && i32::from(it.enchant) == wanted.enchant
                        && !l2_items_core::store_craft::is_restricted_store_item_with_pet(
                            it.self_id,
                            it.amount,
                            it.equipped,
                            i32::from(it.class2),
                            kind,
                            locked.contains(&it.id),
                        )
                        && !crate::game_server::olympiad::is_hero_weapon_untradeable(it.self_id)
                });
                let obj_id = matched.map_or(0i64, |it| it.id);
                let wire = world_data.item_wire.get(&wanted.self_id);
                let body_part = wire.map_or(0.0, |w| {
                    if (w.class1 == 0 || w.class1 == 1) && w.slot < 31 {
                        f64::from(1u32 << w.slot)
                    } else {
                        0.0
                    }
                });
                let class2 = wire.map_or(0.0, |w| f64::from(w.class2));
                let ref_price = wire.map_or(0.0, |w| w.price);
                rows.push(obj_id as f64);
                rows.push(f64::from(wanted.self_id));
                rows.push(f64::from(wanted.enchant));
                rows.push(wanted.count as f64);
                rows.push(ref_price);
                rows.push(body_part);
                rows.push(class2);
                rows.push(wanted.price as f64);
            }
            if rows.is_empty() {
                return false;
            }
            let merchant_adena = afk_shop.escrow_adena.max(0).saturating_add(bot.adena.max(0));
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_npc_shop = None;
                session.active_npc_sell_shop = None;
                session.active_merchant_trade = Some(crate::game_server::private_store::ActiveMerchantTrade {
                    merchant_char_id: bot_id,
                    revision,
                    package_sale: false,
                });
            }
            let msg_pkt = encode_private_store_buy_msg(bot_id as i32, &title);
            let list_pkt =
                encode_private_store_list_buy(bot_id as f64, merchant_adena as f64, &rows);
            queue_send(&mut state.sessions, conn_id, &msg_pkt, outbound);
            queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return true;
        }
        let mut rows = Vec::with_capacity(afk_shop.lines.len() * PS_LIST_SELL_F64_STRIDE);
        for line in &afk_shop.lines {
            if line.count <= 0 {
                continue;
            }
            let wire = world_data.item_wire.get(&line.self_id);
            let class2 = wire.map_or(0, |w| w.class2);
            let body_part = wire.map_or(0.0, |w| {
                if (w.class1 == 0 || w.class1 == 1) && w.slot < 31 {
                    f64::from(1u32 << w.slot)
                } else {
                    0.0
                }
            });
            let ref_price = wire.map_or(0.0, |w| w.price);
            let object_id = line.id;
            rows.push(f64::from(class2));
            rows.push(object_id as f64);
            rows.push(f64::from(line.self_id));
            rows.push(line.count as f64);
            rows.push(f64::from(line.enchant.max(0)));
            rows.push(body_part);
            rows.push(line.price as f64);
            rows.push(ref_price);
        }
        if rows.is_empty() {
            return false;
        }
        let buyer_adena = store
            .lock()
            .ok()
            .and_then(|st| st.character_by_id(buyer_id))
            .map(|ch| total_adena(&ch.items))
            .unwrap_or(0);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.active_npc_shop = None;
            session.active_npc_sell_shop = None;
            session.active_merchant_trade = Some(crate::game_server::private_store::ActiveMerchantTrade {
                merchant_char_id: bot_id,
                revision,
                package_sale: afk_shop.package_sale,
            });
        }
        let msg_pkt = encode_private_store_msg(bot_id as i32, &title);
        let list_pkt =
            encode_private_store_list_sell(bot_id as i32, afk_shop.package_sale, buyer_adena as f64, &rows);
        queue_send(&mut state.sessions, conn_id, &msg_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return true;
    }
    let Some(listing) = super::living_world::market_listing_for_bot(world_data, &bot) else {
        return false;
    };
    if listing.count <= 0 {
        return false;
    }
    let wire = world_data.item_wire.get(&listing.self_id);
    let class2 = wire.map(|w| w.class2).unwrap_or(0);
    let ref_price = wire.map(|w| w.price).unwrap_or(0.0);
    let object_id = listing.id;
    let rows = {
        let mut rows = Vec::with_capacity(PS_LIST_SELL_F64_STRIDE);
        rows.push(f64::from(class2));
        rows.push(object_id as f64);
        rows.push(f64::from(listing.self_id));
        rows.push(listing.count as f64);
        rows.push(0.0);
        rows.push(0.0);
        rows.push(listing.price as f64);
        rows.push(ref_price);
        rows
    };
    let buyer_adena = store
        .lock()
        .ok()
        .and_then(|st| st.character_by_id(buyer_id))
        .map(|ch| total_adena(&ch.items))
        .unwrap_or(0);
    let msg_pkt = encode_private_store_msg(bot_id as i32, &title);
    let revision = bot.market_revision.max(1);
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.active_npc_shop = None;
        session.active_npc_sell_shop = None;
        session.active_merchant_trade = Some(crate::game_server::private_store::ActiveMerchantTrade {
            merchant_char_id: bot_id,
            revision,
            package_sale: false,
        });
    }
    queue_send(&mut state.sessions, conn_id, &msg_pkt, outbound);
    let list_pkt = encode_private_store_list_sell(bot_id as i32, false, buyer_adena as f64, &rows);
    queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    true
}

/// Settles a player purchase from a bot merchant sell store (type 1): validates
/// listing/revision/range, debits buyer Adena and adds the item atomically
/// through `WorldStore`, credits bot Adena and decrements its store stock.
#[allow(clippy::too_many_arguments)]
pub(super) fn on_bot_private_store_buy(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    buyer_id: i64,
    buyer_max_load: f64,
    seller_id: i64,
    trade: &crate::game_server::private_store::ActiveMerchantTrade,
    rows_flat: &[i32],
    outbound: &mut Vec<OutboundCmd>,
) {
    let fail = encode_action_failed();
    let reject = |state: &mut WorldState, outbound: &mut Vec<OutboundCmd>| {
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    };
    let Some(&idx) = state.sim.living.by_id.get(&seller_id) else {
        reject(state, outbound);
        return;
    };
    let bot = state.sim.living.bots[idx].clone();
    let Some((store_type, _)) = bot_store_state(&bot) else {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    };
    if store_type != 1
        || bot.dead
        || !state.sim.living.bot_visibility.is_tracked(seller_id)
        || trade.merchant_char_id != seller_id
        || trade.revision != bot_store_revision(&bot)
        || trade.package_sale
            != bot.afk_shop.as_ref().is_some_and(|s| s.package_sale)
        || !state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.known_bots.contains(&seller_id))
    {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    }
    if let Some(afk_shop) = bot.afk_shop.clone().filter(|s| s.store_type == 1) {
        if rows_flat.is_empty()
            || !rows_flat.len().is_multiple_of(3)
            || !l2_items_core::store_craft::store_row_count_allowed(12, (rows_flat.len() / 3) as i64)
        {
            reject(state, outbound);
            return;
        }
        let Some(buyer_entity) = bot_entity(buyer_id) else {
            reject(state, outbound);
            return;
        };
        let Some(seller_entity) = bot_entity(seller_id) else {
            clear_bot_trade(state, conn_id);
            reject(state, outbound);
            return;
        };
        let Some(ssnap) = state.hot_world.get_entity(seller_entity) else {
            clear_bot_trade(state, conn_id);
            reject(state, outbound);
            return;
        };
        let Some(bsnap) = state.hot_world.get_entity(buyer_entity) else {
            reject(state, outbound);
            return;
        };
        if (bsnap.flags & FLAG_ALIVE) == 0 || (ssnap.flags & FLAG_ALIVE) == 0 {
            clear_bot_trade(state, conn_id);
            reject(state, outbound);
            return;
        }
        let dx = f64::from(bsnap.x) - f64::from(ssnap.x);
        let dy = f64::from(bsnap.y) - f64::from(ssnap.y);
        let dz = f64::from(bsnap.z) - f64::from(ssnap.z);
        if (dx * dx + dy * dy + dz * dz) > (BOT_STORE_INTERACT_RANGE * BOT_STORE_INTERACT_RANGE) {
            clear_bot_trade(state, conn_id);
            reject(state, outbound);
            return;
        }
        let mut total: i64 = 0;
        let mut added_mass = 0.0_f64;
        let mut seen_obj = std::collections::HashSet::new();
        let mut line_debits: Vec<(i64, i64)> = Vec::new();
        let mut grants: Vec<AddItemSpec> = Vec::new();
        let mut used_lines: Vec<i64> = afk_shop.lines.iter().map(|l| l.count).collect();
        let mut bought_count_summary: Option<(i64, String)> = None;
        for chunk in rows_flat.chunks_exact(3) {
            let object_id = i64::from(chunk[0]);
            let amount = i64::from(chunk[1]);
            let unit_price = i64::from(chunk[2]);
            if amount < 1 || unit_price < 0 || !seen_obj.insert(object_id) {
                reject(state, outbound);
                return;
            }
            let Some((li, line)) = afk_shop.lines.iter().enumerate().find(|(i, l)| {
                l.id == object_id
                    && l.price == unit_price
                    && used_lines[*i] >= amount
            }) else {
                clear_bot_trade(state, conn_id);
                reject(state, outbound);
                return;
            };
            if line.self_id == 0
                || line.self_id == ADENA_ITEM_ID
                || !(0..=i32::from(i16::MAX)).contains(&line.enchant)
            {
                reject(state, outbound);
                return;
            }
            if afk_shop.package_sale && amount != line.count {
                reject(state, outbound);
                return;
            }
            let Some(sub) = amount
                .checked_mul(unit_price)
                .filter(|&v| v > 0 && v <= i64::from(i32::MAX))
            else {
                reject(state, outbound);
                return;
            };
            let Some(new_total) = total.checked_add(sub).filter(|&v| v <= i64::from(i32::MAX)) else {
                reject(state, outbound);
                return;
            };
            total = new_total;
            used_lines[li] -= amount;
            let wire = world_data.item_wire.get(&line.self_id);
            let stackable = wire.map_or(line.stackable, |w| w.stackable);
            let item_name = wire.map_or_else(|| line.name.clone(), |w| w.name.clone());
            added_mass += wire
                .map(|w| w.mass)
                .filter(|m| m.is_finite() && *m > 0.0)
                .unwrap_or(0.0)
                * (amount as f64);
            line_debits.push((line.id, amount));
            if bought_count_summary.is_none() {
                bought_count_summary = Some((amount, item_name.clone()));
            }
            grants.push(AddItemSpec {
                self_id: line.self_id,
                name: item_name,
                amount,
                enchant: line.enchant.clamp(0, i32::from(i16::MAX)) as i16,
                slot: line.slot,
                stackable,
            });
        }
        let all_empty = used_lines.iter().all(|&c| c <= 0);
        if afk_shop.package_sale && !all_empty {
            reject(state, outbound);
            return;
        }
        let now_ms = state.epoch_now_ms();
        state.sim.living.flush_persist_barrier();
        let new_revision = {
            let Ok(mut guard) = store.lock() else {
                reject(state, outbound);
                return;
            };
            let Some(buyer_ch) = guard.character_by_id(buyer_id) else {
                reject(state, outbound);
                return;
            };
            if total_adena(&buyer_ch.items) < total {
                reject(state, outbound);
                return;
            }
            let current_load: f64 = buyer_ch
                .items
                .iter()
                .map(|it| {
                    let mass = world_data
                        .item_wire
                        .get(&it.self_id)
                        .map(|w| w.mass)
                        .filter(|m| m.is_finite() && *m > 0.0)
                        .unwrap_or(0.0);
                    mass * (it.amount as f64)
                })
                .sum();
            if current_load + added_mass > buyer_max_load + f64::EPSILON {
                reject(state, outbound);
                return;
            }
            match guard.settle_bot_afk_sell_store(
                buyer_id,
                seller_id,
                afk_shop.shop_id,
                afk_shop.revision,
                total,
                &line_debits,
                &grants,
                all_empty,
                now_ms,
            ) {
                Ok(rev) => rev,
                Err(err) => {
                    eprintln!(
                        "[afk-trade] sell settlement failed for shop {} (buyer {buyer_id}): {err}",
                        afk_shop.shop_id
                    );
                    clear_bot_trade(state, conn_id);
                    reject(state, outbound);
                    return;
                }
            }
        };
        if let Some(bot_state) = state.sim.living.bots.get_mut(idx) {
            bot_state.adena = bot_state.adena.saturating_add(total);
            if let Some(shop) = bot_state.afk_shop.as_mut() {
                for (line, &new_count) in shop.lines.iter_mut().zip(used_lines.iter()) {
                    line.count = new_count;
                }
                shop.revision = new_revision;
            }
            if all_empty {
                bot_state.afk_shop = None;
                bot_state.merchant_title = None;
                bot_state.activity = "resting".to_string();
                bot_state.activity_started_ms = now_ms;
                super::living_world::reset_bot_resolve_window(bot_state, now_ms);
            }
        }
        if all_empty {
            state.sim.living.shop_places.release(&format!("afk:{seller_id}"));
        }
        crate::game_server::items::refresh_actor_equipment_and_stats(
            world_data, store, state, conn_id, true, false, true, outbound,
        );
        let summary = if line_debits.len() == 1 {
            let (amt, nm) = bought_count_summary.unwrap_or((0, String::new()));
            format!("Bought {amt}x {nm} from {} for {total} Adena.", bot.name)
        } else {
            format!(
                "Bought {} line(s) from {} for {total} Adena.",
                line_debits.len(),
                bot.name
            )
        };
        let msg = encode_console_text(
            SYSMSG_S1_S2,
            &[ConsoleParam::Text(&summary), ConsoleParam::Text("")],
        );
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
        if all_empty {
            crate::game_server::private_store::clear_viewer_windows(state, seller_id);
            broadcast_bot_refresh(state, seller_id, outbound);
        }
        return;
    }
    let Some(listing) = super::living_world::market_listing_for_bot(world_data, &bot) else {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    };
    if rows_flat.len() != 3 {
        reject(state, outbound);
        return;
    }
    let object_id = i64::from(rows_flat[0]);
    let amount = i64::from(rows_flat[1]);
    let unit_price = i64::from(rows_flat[2]);
    if amount < 1 || unit_price < 0 {
        reject(state, outbound);
        return;
    }
    // Listing changed (object/price/stock) since the window opened: stale trade.
    if object_id != listing.id || unit_price != listing.price || amount > listing.count {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    }
    let Some(total) = amount
        .checked_mul(unit_price)
        .filter(|&v| v > 0 && v <= i64::from(i32::MAX))
    else {
        reject(state, outbound);
        return;
    };
    let Some(buyer_entity) = bot_entity(buyer_id) else {
        reject(state, outbound);
        return;
    };
    let Some(ssnap) = state.hot_world.get_entity(seller_id as u32) else {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    };
    let Some(bsnap) = state.hot_world.get_entity(buyer_entity) else {
        reject(state, outbound);
        return;
    };
    if (bsnap.flags & FLAG_ALIVE) == 0 {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    }
    if (ssnap.flags & FLAG_ALIVE) == 0 {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    }
    let dx = f64::from(bsnap.x) - f64::from(ssnap.x);
    let dy = f64::from(bsnap.y) - f64::from(ssnap.y);
    let dz = f64::from(bsnap.z) - f64::from(ssnap.z);
    if (dx * dx + dy * dy + dz * dz) > (BOT_STORE_INTERACT_RANGE * BOT_STORE_INTERACT_RANGE) {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    }
    let wire = world_data.item_wire.get(&listing.self_id);
    let stackable = wire.is_some_and(|w| w.stackable);
    let item_name = wire
        .map(|w| w.name.clone())
        .unwrap_or_else(|| listing.name.clone());
    let added_mass = wire
        .map(|w| w.mass)
        .filter(|m| m.is_finite() && *m > 0.0)
        .unwrap_or(0.0)
        * (amount as f64);
    // Validate funds and load, then settle Adena debit + item credit atomically
    // enough for the bounded store flow (refund Adena if the item add fails).
    let settlement = {
        let Ok(mut guard) = store.lock() else {
            reject(state, outbound);
            return;
        };
        let Some(buyer_ch) = guard.character_by_id(buyer_id) else {
            reject(state, outbound);
            return;
        };
        if total_adena(&buyer_ch.items) < total {
            reject(state, outbound);
            return;
        }
        let current_load: f64 = buyer_ch
            .items
            .iter()
            .map(|it| {
                let mass = world_data
                    .item_wire
                    .get(&it.self_id)
                    .map(|w| w.mass)
                    .filter(|m| m.is_finite() && *m > 0.0)
                    .unwrap_or(0.0);
                mass * (it.amount as f64)
            })
            .sum();
        if current_load + added_mass > buyer_max_load + f64::EPSILON {
            reject(state, outbound);
            return;
        }
        let adena_rows: Vec<(i64, i64)> = buyer_ch
            .items
            .iter()
            .filter(|it| it.self_id == ADENA_ITEM_ID && !it.equipped && it.amount > 0)
            .map(|it| (it.id, it.amount))
            .collect();
        let mut remaining = total;
        let mut debited: i64 = 0;
        for (row_id, row_amount) in &adena_rows {
            if remaining <= 0 {
                break;
            }
            let take = remaining.min(*row_amount);
            if guard.consume_item(buyer_id, *row_id, take, true).is_err() {
                if debited > 0 {
                    let _ = guard.add_item(
                        buyer_id,
                        AddItemSpec {
                            self_id: ADENA_ITEM_ID,
                            name: "Adena".to_string(),
                            amount: debited,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        },
                    );
                }
                reject(state, outbound);
                return;
            }
            remaining -= take;
            debited += take;
        }
        if remaining > 0 {
            if debited > 0 {
                let _ = guard.add_item(
                    buyer_id,
                    AddItemSpec {
                        self_id: ADENA_ITEM_ID,
                        name: "Adena".to_string(),
                        amount: debited,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                );
            }
            reject(state, outbound);
            return;
        }
        if guard
            .add_item(
                buyer_id,
                AddItemSpec {
                    self_id: listing.self_id,
                    name: item_name,
                    amount,
                    enchant: 0,
                    slot: 0,
                    stackable,
                },
            )
            .is_err()
        {
            let _ = guard.add_item(
                buyer_id,
                AddItemSpec {
                    self_id: ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: total,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            );
            reject(state, outbound);
            return;
        }
        true
    };
    if !settlement {
        return;
    }
    let remaining_stock = listing.count - amount;
    let sold_out = remaining_stock <= 0;
    if let Some(bot_state) = state.sim.living.bots.get_mut(idx) {
        bot_state.adena = bot_state.adena.saturating_add(total);
        bot_state.market_stock = Some(remaining_stock);
        if sold_out {
            bot_state.market_revision = bot_state.market_revision.saturating_add(1);
        }
    }
    crate::game_server::items::refresh_actor_equipment_and_stats(
        world_data, store, state, conn_id, true, false, true, outbound,
    );
    let text = format!(
        "Bought {}x {} from {} for {} Adena.",
        amount, listing.name, bot.name, total
    );
    let msg = encode_console_text(
        SYSMSG_S1_S2,
        &[ConsoleParam::Text(&text), ConsoleParam::Text("")],
    );
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
    if sold_out {
        // Release the synthetic merchant's plaza slot, clear every viewer's stale
        // window, and refresh visible actor state (store closed, standing up).
        state.sim.living.shop_places.release(&format!("bot:{seller_id}"));
        crate::game_server::private_store::clear_viewer_windows(state, seller_id);
        broadcast_bot_refresh(state, seller_id, outbound);
    }
}

/// Settles a player sale into a bot merchant AFK buy store (type 3): validates
/// line quotas/range/escrow/locks, consumes seller items, credits seller Adena,
/// and persists updated line counts and escrow in `afk_trade_shops`.
#[allow(clippy::too_many_arguments)]
pub(super) fn on_bot_private_store_sell(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    seller_id: i64,
    buyer_id: i64,
    trade: &crate::game_server::private_store::ActiveMerchantTrade,
    rows_flat: &[i32],
    outbound: &mut Vec<OutboundCmd>,
) {
    let fail = encode_action_failed();
    let reject = |state: &mut WorldState, outbound: &mut Vec<OutboundCmd>| {
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    };
    let Some(&idx) = state.sim.living.by_id.get(&buyer_id) else {
        reject(state, outbound);
        return;
    };
    let bot = state.sim.living.bots[idx].clone();
    let Some((store_type, _)) = bot_store_state(&bot) else {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    };
    let Some(afk_shop) = bot.afk_shop.clone().filter(|s| s.store_type == 3) else {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    };
    if store_type != 3
        || bot.dead
        || !state.sim.living.bot_visibility.is_tracked(buyer_id)
        || trade.merchant_char_id != buyer_id
        || trade.revision != afk_shop.revision.max(1)
        || trade.package_sale
        || !state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.known_bots.contains(&buyer_id))
    {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    }
    let Some(seller_entity) = bot_entity(seller_id) else {
        reject(state, outbound);
        return;
    };
    let Some(buyer_entity) = bot_entity(buyer_id) else {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    };
    let Some(ssnap) = state.hot_world.get_entity(seller_entity) else {
        reject(state, outbound);
        return;
    };
    let Some(bsnap) = state.hot_world.get_entity(buyer_entity) else {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    };
    if (ssnap.flags & FLAG_ALIVE) == 0 || (bsnap.flags & FLAG_ALIVE) == 0 {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    }
    let dx = f64::from(ssnap.x) - f64::from(bsnap.x);
    let dy = f64::from(ssnap.y) - f64::from(bsnap.y);
    let dz = f64::from(ssnap.z) - f64::from(bsnap.z);
    if (dx * dx + dy * dy + dz * dz) > (BOT_STORE_INTERACT_RANGE * BOT_STORE_INTERACT_RANGE) {
        clear_bot_trade(state, conn_id);
        reject(state, outbound);
        return;
    }
    if rows_flat.is_empty() || !rows_flat.len().is_multiple_of(4) {
        reject(state, outbound);
        return;
    }
    let (seller_items, locked_ids) = {
        let Ok(st) = store.lock() else {
            reject(state, outbound);
            return;
        };
        let Some(ch) = st.character_by_id(seller_id) else {
            reject(state, outbound);
            return;
        };
        let locked: std::collections::HashSet<i64> = ch
            .items
            .iter()
            .filter(|it| crate::game_server::summon::is_pet_control_item_locked(state, &st, seller_id, it.id))
            .map(|it| it.id)
            .collect();
        (ch.items, locked)
    };
    let mut remaining_quotas: Vec<i64> = afk_shop.lines.iter().map(|l| l.count).collect();
    let mut seen_obj = std::collections::HashSet::new();
    let mut sales: Vec<(usize, i64, i64, i64, String)> = Vec::new();
    let mut total: i64 = 0;
    for quad in rows_flat.chunks_exact(4) {
        let object_id = i64::from(quad[0]);
        if quad[1] <= 0 {
            reject(state, outbound);
            return;
        }
        let self_id = quad[1] as u32;
        let amount = i64::from(quad[2]);
        let unit_price = i64::from(quad[3]);
        if amount < 1 || unit_price < 0 || !seen_obj.insert(object_id) {
            reject(state, outbound);
            return;
        }
        let Some(item) = seller_items.iter().find(|it| {
            let kind = world_data
                .static_world
                .get_item_meta(it.self_id)
                .map(|m| m.kind.as_str());
            it.id == object_id
                && it.self_id == self_id
                && it.enchant >= 0
                && it.amount >= amount
                && !l2_items_core::store_craft::is_restricted_store_item_with_pet(
                    it.self_id,
                    it.amount,
                    it.equipped,
                    i32::from(it.class2),
                    kind,
                    locked_ids.contains(&it.id),
                )
                && !crate::game_server::olympiad::is_hero_weapon_untradeable(it.self_id)
        }) else {
            reject(state, outbound);
            return;
        };
        let Some((li, line)) = afk_shop.lines.iter().enumerate().find(|(i, l)| {
            l.self_id == self_id
                && l.enchant >= 0
                && l.enchant == i32::from(item.enchant)
                && l.price == unit_price
                && remaining_quotas[*i] >= amount
        }) else {
            clear_bot_trade(state, conn_id);
            reject(state, outbound);
            return;
        };
        let Some(sub) = amount
            .checked_mul(unit_price)
            .filter(|&v| v > 0 && v <= i64::from(i32::MAX))
        else {
            reject(state, outbound);
            return;
        };
        let Some(new_total) = total.checked_add(sub).filter(|&v| v <= i64::from(i32::MAX)) else {
            reject(state, outbound);
            return;
        };
        total = new_total;
        remaining_quotas[li] -= amount;
        let name = world_data
            .item_wire
            .get(&self_id)
            .map_or_else(|| line.name.clone(), |w| w.name.clone());
        sales.push((li, line.id, object_id, amount, name));
    }
    let from_escrow = total.min(afk_shop.escrow_adena.max(0));
    let from_wallet = total - from_escrow;
    if bot.adena.max(0) < from_wallet {
        reject(state, outbound);
        return;
    }
    let line_debits: Vec<(i64, i64)> = sales.iter().map(|&(_, line_id, _, amount, _)| (line_id, amount)).collect();
    let consumes: Vec<(i64, u32, i16, i64, bool)> = sales
        .iter()
        .filter_map(|&(li, _, object_id, amount, _)| {
            let item = seller_items.iter().find(|it| it.id == object_id)?;
            let stackable = world_data
                .item_wire
                .get(&item.self_id)
                .map_or(afk_shop.lines[li].stackable, |w| w.stackable);
            Some((object_id, item.self_id, item.enchant, amount, stackable))
        })
        .collect();
    if consumes.len() != sales.len() {
        reject(state, outbound);
        return;
    }
    let now_ms = state.epoch_now_ms();
    let all_empty = remaining_quotas.iter().all(|&c| c <= 0);
    let new_escrow = afk_shop.escrow_adena.saturating_sub(from_escrow);
    state.sim.living.flush_persist_barrier();
    let new_revision = {
        let Ok(mut guard) = store.lock() else {
            reject(state, outbound);
            return;
        };
        match guard.settle_bot_afk_buy_store(
            seller_id,
            buyer_id,
            afk_shop.shop_id,
            afk_shop.revision,
            total,
            from_escrow,
            from_wallet,
            &line_debits,
            &consumes,
            all_empty,
            now_ms,
        ) {
            Ok(rev) => rev,
            Err(err) => {
                eprintln!(
                    "[afk-trade] buy settlement failed for shop {} (seller {seller_id}): {err}",
                    afk_shop.shop_id
                );
                clear_bot_trade(state, conn_id);
                reject(state, outbound);
                return;
            }
        }
    };
    if let Some(bot_state) = state.sim.living.bots.get_mut(idx) {
        if from_wallet > 0 {
            bot_state.adena = bot_state.adena.saturating_sub(from_wallet);
        }
        if let Some(shop) = bot_state.afk_shop.as_mut() {
            shop.escrow_adena = new_escrow;
            for (line, &new_count) in shop.lines.iter_mut().zip(remaining_quotas.iter()) {
                line.count = new_count;
            }
            shop.revision = new_revision;
        }
        if all_empty {
            bot_state.afk_shop = None;
            bot_state.merchant_title = None;
            bot_state.activity = "resting".to_string();
            bot_state.activity_started_ms = now_ms;
            super::living_world::reset_bot_resolve_window(bot_state, now_ms);
        }
    }
    if all_empty {
        state.sim.living.shop_places.release(&format!("afk:{buyer_id}"));
    }
    crate::game_server::items::refresh_actor_equipment_and_stats(
        world_data, store, state, conn_id, true, false, true, outbound,
    );
    let summary = if sales.len() == 1 {
        format!(
            "Sold {}x {} to {} for {} Adena.",
            sales[0].3, sales[0].4, bot.name, total
        )
    } else {
        format!(
            "Sold {} line(s) to {} for {} Adena.",
            sales.len(),
            bot.name,
            total
        )
    };
    let msg = encode_console_text(
        SYSMSG_S1_S2,
        &[ConsoleParam::Text(&summary), ConsoleParam::Text("")],
    );
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
    if all_empty {
        crate::game_server::private_store::clear_viewer_windows(state, buyer_id);
        broadcast_bot_refresh(state, buyer_id, outbound);
    }
}

/// Handles a player `Action (0x04)` click whose target is a visible bot.
pub(super) fn handle_bot_click(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    target_id: i32,
    prev_target: Option<i32>,
    outbound: &mut Vec<OutboundCmd>,
) -> BotClick {
    let fail = encode_action_failed();
    let bot_id = i64::from(target_id);
    let Some((player_level, viewer_clan, knows_bot)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let a = s.actor.as_ref()?;
        Some((a.level, a.clan_id, s.known_bots.contains(&bot_id)))
    }) else {
        return BotClick::Rejected;
    };
    if !knows_bot || !state.sim.living.bot_visibility.is_tracked(bot_id) {
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return BotClick::Rejected;
    }
    let Some(entity) = bot_entity(bot_id) else {
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return BotClick::Rejected;
    };
    let bot_info = state.sim.living.by_id.get(&bot_id).map(|&idx| {
        let bot = &state.sim.living.bots[idx];
        // A merchant whose store sold out still opens/answers as a merchant
        // (ActionFailed), rather than falling through to an attack.
        let is_merchant =
            bot.afk_shop.is_some() || bot.merchant_title.is_some() || bot_store_state(bot).is_some();
        (bot.dead, bot.level, is_merchant)
    });
    let Some((bot_dead, bot_level, is_merchant)) = bot_info else {
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return BotClick::Rejected;
    };
    let snap = state.hot_world.get_entity(entity);
    let dead = bot_dead || snap.is_some_and(|s| (s.flags & FLAG_ALIVE) == 0);
    if dead {
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return BotClick::Rejected;
    }
    let same_target = prev_target == Some(target_id);
    let click_target = if is_merchant {
        l2_hot_world_core::PlayerClickTarget::Merchant
    } else {
        l2_hot_world_core::PlayerClickTarget::Bot
    };
    match l2_hot_world_core::evaluate_player_click(
        if same_target { 2 } else { 1 },
        click_target,
        same_target,
        None,
    ) {
        l2_hot_world_core::PlayerClickAction::Select => {
            let lvl_diff = (i64::from(player_level) - i64::from(bot_level))
                .clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
            let sel_pkt = encode_dest_selected(target_id, lvl_diff);
            let relation = relation_changed_packet(state, viewer_clan, bot_id);
            let status_pkt = bot_vitals_packet(state, bot_id);
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.target_id = Some(target_id);
                session.player_approach = None;
                session.skill_approach = None;
            }
            queue_send(&mut state.sessions, conn_id, &sel_pkt, outbound);
            if let Some(pkt) = status_pkt {
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
            queue_send(&mut state.sessions, conn_id, &relation, outbound);
            BotClick::Selected
        }
        l2_hot_world_core::PlayerClickAction::OpenMerchant => {
            if open_bot_store(world_data, store, state, conn_id, bot_id, outbound) {
                BotClick::StoreOpened
            } else {
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                BotClick::Rejected
            }
        }
        l2_hot_world_core::PlayerClickAction::AttackRequest => BotClick::Attack,
        _ => {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            BotClick::Rejected
        }
    }
}

/// Echoes a whisper to a visible bot (bots have no client socket, so the
/// sender sees the delivered `->BotName` echo, matching player whispers).
pub(super) fn whisper_to_visible_bot(
    state: &mut WorldState,
    conn_id: u64,
    speaker_id: i32,
    target_name: &str,
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(bot_id) = find_known_bot_by_name(state, conn_id, target_name) else {
        return false;
    };
    let name = state
        .sim
        .living
        .by_id
        .get(&bot_id)
        .map(|&idx| state.sim.living.bots[idx].name.clone())
        .unwrap_or_else(|| target_name.to_string());
    let echo = encode_speak(speaker_id, CHAT_TELL, &format!("->{name}"), text);
    queue_send(&mut state.sessions, conn_id, &echo, outbound);
    true
}

/// Bot answer to a player party invite: native has no player party state, so
/// the bot declines with `JoinParty(0)` plus a whisper (native C4 feedback).
pub(super) fn on_bot_ask_for_team_up(
    state: &mut WorldState,
    conn_id: u64,
    name: &str,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(bot_id) = find_known_bot_by_name(state, conn_id, name) else {
        return false;
    };
    let Some((bot_name, requester_name)) = state.sessions.get(&conn_id).and_then(|s| {
        let requester = s.actor.as_ref()?.name.clone();
        let living = &state.sim.living;
        let bot_name = living
            .by_id
            .get(&bot_id)
            .map(|&idx| living.bots[idx].name.clone())?;
        Some((bot_name, requester))
    }) else {
        return false;
    };
    let decline = encode_join_party(0);
    queue_send(&mut state.sessions, conn_id, &decline, outbound);
    let tell = encode_speak(
        bot_id as i32,
        CHAT_TELL,
        &format!("->{requester_name}"),
        "I can't join a party right now.",
    );
    queue_send(&mut state.sessions, conn_id, &tell, outbound);
    let _ = bot_name;
    true
}

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(in crate::game_server) fn insert_test_bot_with_cp(
        state: &mut WorldState,
        world: &LoadedWorldData,
        bot_id: i64,
        x: i32,
        y: i32,
        z: i32,
        cp: f64,
        max_cp: f64,
        karma: i32,
        clan_id: i64,
    ) {
        let mut bot = tests::make_test_bot(world, 0, x, y, z);
        bot.id = bot_id;
        bot.clan_id = clan_id;
        let mut view = build_bot_view_no_store(&bot, world);
        view.view.karma = karma;
        view.view.clan_id = clan_id;
        let entity = bot_id as u32;
        state
            .hot_world
            .upsert_entity(l2_hot_world_core::EntitySpec {
                entity_id: entity,
                flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_BOT,
                hp: bot.max_hp as f32,
                max_hp: bot.max_hp as f32,
                mp: bot.max_mp as f32,
                max_mp: bot.max_mp as f32,
                cp: cp as f32,
                max_cp: max_cp as f32,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: x as f32,
                y: y as f32,
                z: z as f32,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.aoi_grid.upsert(entity, f64::from(x), f64::from(y));
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);
        state.sim.living.bot_visibility.views.insert(bot_id, view);
        state.sim.living.bot_visibility.tracked.insert(
            bot_id,
            BotTrack {
                last_target: None,
                last_pos: Some((x, y, z)),
                last_store: None,
                was_dead: false,
                head: 0,
                cp,
                max_cp,
                last_geo_snap_epoch: 0,
            },
        );
    }

#[cfg(test)]
pub(in crate::game_server) mod tests {
    use super::*;
    use l2_c4_protocol::wire::PacketReader;
    use l2_hot_world_core::DEFAULT_SPATIAL_CELL_SIZE;
    use l2_hot_world_core::FLAG_REAL_PLAYER;
    use l2_hot_combat_core::{calc_magic_damage, calc_melee_damage, js_round, CombatRng};
    use l2_sim_clock::WallClock;
    use l2_spatial_core::SpatialGrid2D;
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::persistence::{ItemRecord, NewCharacterSpec, NewItemSpec};

    const PLAYER_ID: i64 = 2_100_000;
    const SECOND_PLAYER_ID: i64 = 2_100_001;
    const BOT_ID: i64 = 2_000_000;

    fn player_view_at(
        world: &LoadedWorldData,
        id: i64,
        name: &str,
        x: i32,
        y: i32,
        z: i32,
    ) -> PlayerActorView {
        player_view_with_items(world, id, name, x, y, z, Vec::new())
    }

    fn gear_item(self_id: u32, slot: i32) -> ItemRecord {
        ItemRecord {
            id: 1,
            self_id,
            name: String::new(),
            amount: 1,
            enchant: 0,
            equipped: true,
            slot,
            class1: 0,
            class2: 0,
        }
    }

    fn player_view_with_items(
        world: &LoadedWorldData,
        id: i64,
        name: &str,
        x: i32,
        y: i32,
        z: i32,
        items: Vec<ItemRecord>,
    ) -> PlayerActorView {
        let ch = CharacterRecord {
            id,
            username: "headless_1".to_string(),
            name: name.to_string(),
            title: String::new(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 5,
            exp: 0,
            sp: 0,
            hp: 500.0,
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 100.0,
            max_cp: 100.0,
            loc_x: x,
            loc_y: y,
            loc_z: z,
            head: 0,
            pvp: 0,
            pk: 0,
            karma: 0,
            eval_score: 0,
            rec_remain: 0,
            clan_id: 0,
            clan_privileges: 0,
            clan_crest_id: 0,
            clan_large_crest_id: 0,
            clan_ally_id: 0,
            clan_ally_crest_id: 0,
            clan_leader_id: 0,
            clan_join_expiry_time: 0,
            clan_create_expiry_time: 0,
            items,
            passive_skills: Vec::new(),
        };
        let (_, view) = build_user_info_and_view_with_stats(&ch, world, 0, true);
        view
    }

    fn player_view(world: &LoadedWorldData, id: i64, name: &str) -> PlayerActorView {
        player_view_at(world, id, name, -71338, 258271, -3104)
    }

    fn temp_store(tag: &str) -> (std::path::PathBuf, Arc<Mutex<WorldStore>>) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("l2_bot_vis_{tag}_{}_{nanos}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let (store, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        (dir, Arc::new(Mutex::new(store)))
    }

    /// Adds a second live player session (for two-attacker combat tests).
    #[allow(clippy::too_many_arguments)]
    fn add_live_player(
        state: &mut WorldState,
        world: &LoadedWorldData,
        char_id: i64,
        conn_id: u64,
        name: &str,
        x: i32,
        y: i32,
        z: i32,
    ) -> PlayerActorView {
        let view = player_view_at(world, char_id, name, x, y, z);
        let entity = char_id as u32;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: entity,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: x as f32,
                y: y as f32,
                z: z as f32,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.aoi_grid.upsert(entity, f64::from(x), f64::from(y));
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view.clone());
        state.sessions.insert(conn_id, session);
        state.char_to_conn.insert(char_id, conn_id);
        view
    }

    fn empty_state(world: &LoadedWorldData) -> WorldState {
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let player_entity = PLAYER_ID as u32;
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_entity,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: -71338.0,
                y: 258271.0,
                z: -3104.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        aoi_grid.upsert(player_entity, -71338.0, 258271.0);
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(player_view(world, PLAYER_ID, "Tester"));
        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(PLAYER_ID, 1u64);
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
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
        state.sim.epoch_origin_ms = 1_000_000;
        state
    }

    fn add_tracked_bot(
        state: &mut WorldState,
        world: &LoadedWorldData,
        x: i32,
        y: i32,
        z: i32,
        skill: Option<BotCombatSkill>,
    ) {
        add_tracked_bot_class(state, world, x, y, z, 0, skill);
    }

    pub(in crate::game_server) fn make_test_bot(world: &LoadedWorldData, class_id: u32, x: i32, y: i32, z: i32) -> BotState {
        let (max_hp, max_mp, _) = world.vitals_for(class_id, 5);
        BotState {
            id: BOT_ID,
            account: "bot_pop_test".to_string(),
            name: "TestBot".to_string(),
            class_id,
            race: 0,
            sex: 0,
            level: 5,
            exp: 0,
            sp: 0,
            adena: 0,
            hp: max_hp,
            max_hp,
            mp: max_mp,
            max_mp,
            home_region: "human".to_string(),
            current_region: "Talking Island".to_string(),
            spot_id: String::new(),
            spot_x: x,
            spot_y: y,
            spot_z: z,
            mob_id: 0,
            mob_name: String::new(),
            mob_level: 1.0,
            mob_exp: 0.0,
            mob_sp: 0.0,
            mob_max_hp: 1.0,
            activity: "hunting".to_string(),
            phase: "hot".to_string(),
            role: "fighter".to_string(),
            loc_x: x,
            loc_y: y,
            loc_z: z,
            target_x: x,
            target_y: y,
            target_z: z,
            kill_progress: 0.0,
            next_resolve_ms: 0,
            last_resolved_ms: 0,
            activity_started_ms: 0,
            clan_id: 0,
            karma: 0,
            pvp: 0,
            party_id: None,
            dead: false,
            respawn_at_ms: 0,
            kills: 0,
            deaths: 0,
            town: "Talking Island".to_string(),
            merchant_title: None,
            market_stock: None,
            market_revision: 1,
            move_started_ms: 0,
            move_ends_ms: 0,
            move_from: (x, y, z),
            move_progress_sample_ms: 0,
            move_progress_loc: (x, y, z),
            move_stalled_samples: 0,
            observing_raid: None,
            route: Vec::new(),
            next_ambient_move_ms: 0,
            needs_geo_snap: false,
            geo_snap_epoch: 0,
            extra_stats: serde_json::Map::new(),
            afk_shop: None,
            afk_shop_backoff_until_ms: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_tracked_bot_class(
        state: &mut WorldState,
        world: &LoadedWorldData,
        x: i32,
        y: i32,
        z: i32,
        class_id: u32,
        skill: Option<BotCombatSkill>,
    ) {
        let bot = make_test_bot(world, class_id, x, y, z);
        let (max_hp, max_mp, max_cp) = (
            bot.max_hp,
            bot.max_mp,
            world.vitals_for(class_id, 5).2.max(0.0),
        );
        let mut view = build_bot_view_no_store(&bot, world);
        if skill.is_some() {
            view.skill = skill;
        }
        let entity = BOT_ID as u32;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: entity,
                flags: FLAG_ALIVE | FLAG_BOT,
                hp: max_hp as f32,
                max_hp: max_hp as f32,
                mp: max_mp as f32,
                max_mp: max_mp as f32,
                cp: max_cp as f32,
                max_cp: max_cp as f32,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: x as f32,
                y: y as f32,
                z: z as f32,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.aoi_grid.upsert(entity, f64::from(x), f64::from(y));
        state.sim.living.by_id.insert(BOT_ID, 0);
        state.sim.living.bots.push(bot);
        state.sim.living.bot_visibility.views.insert(BOT_ID, view);
        state.sim.living.bot_visibility.tracked.insert(
            BOT_ID,
            BotTrack {
                last_target: None,
                last_pos: Some((x, y, z)),
                last_store: None,
                was_dead: false,
                head: 0,
                cp: max_cp,
                max_cp,
                last_geo_snap_epoch: 0,
            },
        );
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_bots
            .insert(BOT_ID);
    }

    fn packets(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn bot_retaliation_melee_attack_damage_death_and_revive_broadcast() {
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71338 + 20, 258271, -3104, None);
        notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
        // Fast-forward the retaliation delay.
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .next_action_ms = 0;
        let mut out = Vec::new();
        tick_bot_combat(&mut state, &mut out);
        let pkts = packets(&out);
        let atk = pkts
            .iter()
            .find(|p| p.first().copied() == Some(0x05))
            .expect("bot retaliation Attack (0x05)");
        let mut r = PacketReader::new(atk);
        assert_eq!(r.read_d().unwrap(), BOT_ID as i32);
        assert_eq!(r.read_d().unwrap(), PLAYER_ID as i32);

        // Player lands the killing blow: StatusUpdate + Die (0x06) to bot viewers.
        let mut out2 = Vec::new();
        let dealt = crate::game_server::combat::apply_damage(
            &mut state,
            PLAYER_ID as u32,
            BOT_ID as u32,
            1_000_000,
            0,
            &mut out2,
        );
        assert!(dealt > 0);
        let pkts2 = packets(&out2);
        assert!(pkts2.iter().any(|p| p.first().copied() == Some(0x0e)
            && PacketReader::new(p).read_d() == Ok(BOT_ID as i32)));
        assert!(pkts2.iter().any(|p| p.first().copied() == Some(0x06)
            && PacketReader::new(p).read_d() == Ok(BOT_ID as i32)));
        assert!(state.sim.living.bots[0].dead);
        assert_eq!(state.sim.living.bots[0].deaths, 1);
        {
            let bot = &state.sim.living.bots[0];
            assert!(
                bot.last_resolved_ms >= 1_000_000
                    && bot.next_resolve_ms
                        == bot.last_resolved_ms + super::super::living_world::RESOLVE_MS,
                "death must reset the cold resolve window: last {} next {}",
                bot.last_resolved_ms,
                bot.next_resolve_ms
            );
        }

        // Living-world revive sets dead=false; the next visibility sync emits
        // Revive (0x07), stand-up SocialAction (0x2d) and refreshed vitals.
        let bot = &mut state.sim.living.bots[0];
        bot.dead = false;
        bot.hp = bot.max_hp;
        bot.mp = bot.max_mp;
        let temp = std::env::temp_dir().join(format!(
            "l2_bot_vis_test_{}_{}",
            std::process::id(),
            state.wall_clock.now_ms()
        ));
        let _ = std::fs::create_dir_all(&temp);
        let (mut store, _) = WorldStore::open(&temp.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::new(LoadedWorldData::minimal_builtin()));
        let store = Arc::new(Mutex::new(store));
        let mut out3 = Vec::new();
        let changed = sync_visible_bots(&world, &store, &mut state, 0, 3200.0, &mut out3);
        assert!(changed || out3.iter().any(|c| matches!(c, OutboundCmd::Send(_, _))));
        let pkts3 = packets(&out3);
        assert!(pkts3.iter().any(|p| p.first().copied() == Some(0x07)
            && PacketReader::new(p).read_d() == Ok(BOT_ID as i32)));
        assert!(pkts3.iter().any(|p| p.first().copied() == Some(0x2d)
            && PacketReader::new(p).read_d() == Ok(BOT_ID as i32)));
        assert!(pkts3.iter().any(|p| p.first().copied() == Some(0x0e)));
        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn bot_retaliation_magic_skill_use_and_launched_damage() {
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        let skill = BotCombatSkill {
            skill_id: 1177,
            level: 1,
            magic: true,
            trait_kind: DamageTrait::None,
            power: 200.0,
            magic_level: 0.0,
            level_depend: 1.0,
            rolls_magic: false,
            base_hit_time: 100.0,
            static_hit_time: true,
            base_reuse: 1000.0,
            static_reuse: true,
            mp_cost: 5.0,
            range: 600.0,
        };
        add_tracked_bot(&mut state, &world, -71338 + 50, 258271, -3104, Some(skill));
        let initial_mp = state.hot_world.get_entity(BOT_ID as u32).unwrap().mp;
        notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .next_action_ms = 0;
        let mut out = Vec::new();
        tick_bot_combat(&mut state, &mut out);
        let pkts = packets(&out);
        let started = pkts
            .iter()
            .find(|p| p.first().copied() == Some(0x48))
            .expect("bot MagicSkillUse (0x48)");
        let mut r = PacketReader::new(started);
        assert_eq!(r.read_d().unwrap(), BOT_ID as i32); // actor
        assert_eq!(r.read_d().unwrap(), PLAYER_ID as i32); // target
        assert_eq!(r.read_d().unwrap(), 1177); // skill id
        let pending = state.sim.living.bot_visibility.retaliation[&BOT_ID]
            .pending
            .clone()
            .expect("pending magic launch");
        assert!(state.hot_world.get_entity(BOT_ID as u32).unwrap().mp < initial_mp);

        // Launch due: MagicSkillLaunched (0x76) + damage StatusUpdate for the player.
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .pending
            .as_mut()
            .unwrap()
            .land_at_ms = 0;
        let _ = pending;
        let mut out2 = Vec::new();
        tick_bot_combat(&mut state, &mut out2);
        let pkts2 = packets(&out2);
        let launched = pkts2
            .iter()
            .find(|p| p.first().copied() == Some(0x76))
            .expect("bot MagicSkillLaunched (0x76)");
        let mut lr = PacketReader::new(launched);
        assert_eq!(lr.read_d().unwrap(), BOT_ID as i32);
        assert_eq!(lr.read_d().unwrap(), 1177);
        assert!(state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get(&BOT_ID)
            .is_some_and(|entry| entry.pending.is_none()));
        assert!(pkts2.iter().any(|p| p.first().copied() == Some(0x0e)
            && PacketReader::new(p).read_d() == Ok(PLAYER_ID as i32)));
    }

    #[test]
    fn aoi_refresh_emits_bot_charinfo_and_deleteob_when_bot_leaves_aoi() {
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71338 + 100, 258271, -3104, None);
        state.sessions.get_mut(&1).unwrap().known_bots.clear();
        let mut out = Vec::new();
        crate::game_server::aoi::refresh_all_aoi(&mut state, 2000.0, true, &mut out);
        let pkts = packets(&out);
        let ci = pkts
            .iter()
            .find(|p| p.first().copied() == Some(0x03))
            .expect("CharInfo for bot arriving in AoI");
        let mut cr = PacketReader::new(ci);
        assert_eq!(cr.read_d().unwrap(), -71338 + 100); // x
        assert_eq!(cr.read_d().unwrap(), 258271); // y
        assert_eq!(cr.read_d().unwrap(), -3104); // z
        cr.read_d().unwrap(); // boat
        assert_eq!(cr.read_d().unwrap(), BOT_ID as i32); // actor
        assert!(state.sessions[&1].known_bots.contains(&BOT_ID));

        // The bot walks out of AoI: moving its hot entity/grid position far
        // away and refreshing must emit DeleteOb and clear target/known state.
        let far_x = -71338 + 6000;
        state
            .hot_world
            .set_position(BOT_ID as u32, far_x as f32, 258271.0, -3104.0);
        state.aoi_grid.upsert(BOT_ID as u32, far_x as f64, 258271.0);
        state.sim.living.bots[0].loc_x = far_x;
        state.sessions.get_mut(&1).unwrap().target_id = Some(BOT_ID as i32);
        let mut out2 = Vec::new();
        crate::game_server::aoi::refresh_all_aoi(&mut state, 2000.0, true, &mut out2);
        let pkts2 = packets(&out2);
        assert!(pkts2.iter().any(|p| {
            p.first().copied() == Some(0x12) && PacketReader::new(p).read_d() == Ok(BOT_ID as i32)
        }));
        assert!(!state.sessions[&1].known_bots.contains(&BOT_ID));
        assert_eq!(state.sessions[&1].target_id, None);
    }

    #[test]
    fn bot_movement_dedupes_legs_and_closes_arrival_with_stop_move() {
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        let x = -71338 + 20;
        let y = 258271;
        let z = -3104;
        add_tracked_bot(&mut state, &world, x, y, z, None);
        let temp = std::env::temp_dir().join(format!("l2_bot_move_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp);
        let (mut store, _) = WorldStore::open(&temp.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::new(LoadedWorldData::minimal_builtin()));
        let store = Arc::new(Mutex::new(store));

        // A walking bot whose leg was already announced as MoveToLocation does
        // not emit a duplicate while the same leg continues.
        let far = (x + 500, y, z);
        {
            let bot = &mut state.sim.living.bots[0];
            bot.target_x = far.0;
            bot.target_y = far.1;
            bot.target_z = far.2;
            bot.move_started_ms = 0;
            bot.move_ends_ms = 1_000;
        }
        state
            .sim
            .living
            .bot_visibility
            .tracked
            .get_mut(&BOT_ID)
            .unwrap()
            .last_target = Some(far);
        let mut out = Vec::new();
        sync_visible_bots(&world, &store, &mut state, 0, 3200.0, &mut out);
        let pkts = packets(&out);
        assert!(
            pkts.iter().all(|p| p.first().copied() != Some(0x01)),
            "no duplicate MoveToLocation for an unchanged leg"
        );
        assert!(pkts.iter().all(|p| p.first().copied() != Some(0x47)));

        // Reaching the stop radius closes the leg with StopMove at the target.
        let near_target = (x + 10, y, z);
        {
            let bot = &mut state.sim.living.bots[0];
            bot.target_x = near_target.0;
            bot.target_y = near_target.1;
            bot.target_z = near_target.2;
        }
        state
            .sim
            .living
            .bot_visibility
            .tracked
            .get_mut(&BOT_ID)
            .unwrap()
            .last_target = Some(near_target);
        let mut out2 = Vec::new();
        sync_visible_bots(&world, &store, &mut state, 0, 3200.0, &mut out2);
        let pkts2 = packets(&out2);
        let stop = pkts2
            .iter()
            .find(|p| p.first().copied() == Some(0x47))
            .expect("StopMove (0x47) when the bot reaches its target");
        let mut sr = PacketReader::new(stop);
        assert_eq!(sr.read_d().unwrap(), BOT_ID as i32);
        assert_eq!(sr.read_d().unwrap(), near_target.0);
        assert_eq!(sr.read_d().unwrap(), near_target.1);
        assert_eq!(sr.read_d().unwrap(), near_target.2);
        assert!(state.sim.living.bot_visibility.tracked[&BOT_ID]
            .last_target
            .is_none());

        // A new target after arriving starts a new leg with MoveToLocation.
        let next = (x + 300, y + 100, z);
        {
            let bot = &mut state.sim.living.bots[0];
            bot.target_x = next.0;
            bot.target_y = next.1;
            bot.target_z = next.2;
        }
        let mut out3 = Vec::new();
        sync_visible_bots(&world, &store, &mut state, 0, 3200.0, &mut out3);
        let pkts3 = packets(&out3);
        let mv = pkts3
            .iter()
            .find(|p| p.first().copied() == Some(0x01))
            .expect("MoveToLocation (0x01) for a new leg");
        let mut mr = PacketReader::new(mv);
        assert_eq!(mr.read_d().unwrap(), BOT_ID as i32);
        assert_eq!(mr.read_d().unwrap(), next.0);
        assert_eq!(mr.read_d().unwrap(), next.1);
        assert_eq!(mr.read_d().unwrap(), next.2);
        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn bot_whisper_and_party_invite_return_player_feedback() {
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71338 + 20, 258271, -3104, None);
        let mut out = Vec::new();
        assert!(whisper_to_visible_bot(
            &mut state,
            1,
            PLAYER_ID as i32,
            "TestBot",
            "hello bot",
            &mut out
        ));
        let pkts = packets(&out);
        let speak = pkts
            .iter()
            .find(|p| p.first().copied() == Some(0x4a))
            .expect("whisper echo Speak (0x4a)");
        let mut r = PacketReader::new(speak);
        assert_eq!(r.read_d().unwrap(), PLAYER_ID as i32);
        assert_eq!(r.read_d().unwrap(), CHAT_TELL);
        assert_eq!(r.read_s().unwrap(), "->TestBot");
        assert_eq!(r.read_s().unwrap(), "hello bot");

        let mut out2 = Vec::new();
        assert!(on_bot_ask_for_team_up(&mut state, 1, "TestBot", &mut out2));
        let pkts2 = packets(&out2);
        let join = pkts2
            .iter()
            .find(|p| p.first().copied() == Some(0x3a))
            .expect("JoinParty (0x3a)");
        let mut jr = PacketReader::new(join);
        assert_eq!(jr.read_d().unwrap(), 0, "bot declines party invite");
        let tell = pkts2
            .iter()
            .find(|p| p.first().copied() == Some(0x4a))
            .expect("bot refusal whisper (0x4a)");
        let mut tr = PacketReader::new(tell);
        assert_eq!(tr.read_d().unwrap(), BOT_ID as i32);
        assert_eq!(tr.read_d().unwrap(), CHAT_TELL);
        assert_eq!(tr.read_s().unwrap(), "->Tester");
    }

    fn synthetic_magic_skill(power: f64, base_reuse: f64, base_hit_time: f64) -> BotCombatSkill {
        BotCombatSkill {
            skill_id: 1177,
            level: 1,
            magic: true,
            trait_kind: DamageTrait::None,
            power,
            magic_level: 0.0,
            level_depend: 1.0,
            rolls_magic: false,
            base_hit_time,
            static_hit_time: true,
            base_reuse,
            static_reuse: true,
            mp_cost: 5.0,
            range: 600.0,
        }
    }

    // Native bots have no persisted skills, so mage bots must derive an
    // offensive class-tree spell and actually emit MagicSkillUse (0x48).
    #[test]
    fn native_mage_bot_without_db_skills_derives_class_magic_skill_and_casts() {
        let world = LoadedWorldData::minimal_builtin();
        let (dir, store) = temp_store("m2");
        let bot = make_test_bot(&world, 10, -71318, 258271, -3104);
        let view = {
            let guard = store.lock().unwrap();
            build_bot_view(&bot, &world, &guard)
        };
        let skill = view.skill.expect("class-tree fallback combat skill");
        assert!(skill.magic, "class 10 fallback should be a magic attack");
        assert_eq!(skill.skill_id, 1177, "expected Wind Strike fallback");

        let mut state = empty_state(&world);
        add_tracked_bot_class(&mut state, &world, -71318, 258271, -3104, 10, None);
        assert!(
            state.sim.living.bot_visibility.views[&BOT_ID]
                .skill
                .as_ref()
                .is_some_and(|s| s.magic),
            "tracked native mage bot should hold a derived magic skill"
        );
        notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .next_action_ms = 0;
        let mut out = Vec::new();
        tick_bot_combat(&mut state, &mut out);
        let pkts = packets(&out);
        let started = pkts
            .iter()
            .find(|p| p.first().copied() == Some(0x48))
            .expect("native mage bot should emit MagicSkillUse (0x48)");
        let mut r = PacketReader::new(started);
        assert_eq!(r.read_d().unwrap(), BOT_ID as i32);
        assert_eq!(r.read_d().unwrap(), PLAYER_ID as i32);
        assert_eq!(r.read_d().unwrap(), 1177);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // next_action_ms = max(land_at, cast_start + reuse) and no immediate recast.
    #[test]
    fn bot_magic_reuse_delay_blocks_immediate_recasi() {
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        add_tracked_bot(
            &mut state,
            &world,
            -71318,
            258271,
            -3104,
            Some(synthetic_magic_skill(100.0, 1000.0, 100.0)),
        );
        notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .next_action_ms = 0;
        let cast_epoch = state.epoch_now_ms().max(0) as u64;
        let mut out = Vec::new();
        tick_bot_combat(&mut state, &mut out);
        let entry = state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get(&BOT_ID)
            .unwrap();
        let pending = entry.pending.clone().expect("magic cast pending");
        assert!(
            pending.land_at_ms <= cast_epoch + 400,
            "100ms static hit time lands quickly (land {}, cast {})",
            pending.land_at_ms,
            cast_epoch
        );
        assert!(
            entry.next_action_ms >= pending.land_at_ms + 500,
            "reuse delay must outlast hit time: next {} land {}",
            entry.next_action_ms,
            pending.land_at_ms
        );
        let next_after_launch = entry.next_action_ms;

        // Deliver the pending spell.
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .pending
            .as_mut()
            .unwrap()
            .land_at_ms = 0;
        let mut out2 = Vec::new();
        tick_bot_combat(&mut state, &mut out2);
        assert!(
            packets(&out2)
                .iter()
                .any(|p| p.first().copied() == Some(0x76)),
            "expected MagicSkillLaunched (0x76)"
        );
        let entry2 = state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get(&BOT_ID)
            .unwrap();
        assert!(entry2.pending.is_none());
        assert_eq!(
            entry2.next_action_ms, next_after_launch,
            "launch must not shorten the reuse cooldown"
        );

        // Still inside reuse: no second MagicSkillUse.
        let mut out3 = Vec::new();
        tick_bot_combat(&mut state, &mut out3);
        assert!(
            packets(&out3)
                .iter()
                .all(|p| p.first().copied() != Some(0x48)),
            "reuse delay must block an immediate recast"
        );
    }

    // Snapshot the pending caster + target stats at cast start so a second
    // attacker cannot make MagicSkillLaunched target A while damage lands on B.
    #[test]
    fn bot_pending_magic_snapshot_keeps_original_caster_after_second_attacker() {
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        let _ = state
            .hot_world
            .set_vitals(PLAYER_ID as u32, 500.0, 500.0, 200.0, 200.0, 0.0, 0.0);
        add_tracked_bot_class(
            &mut state,
            &world,
            -71318,
            258271,
            -3104,
            10,
            Some(synthetic_magic_skill(1000.0, 1000.0, 100.0)),
        );
        let _second = add_live_player(
            &mut state,
            &world,
            SECOND_PLAYER_ID,
            2,
            "Second",
            -71330,
            258271,
            -3104,
        );
        state
            .sessions
            .get_mut(&2)
            .unwrap()
            .known_bots
            .insert(BOT_ID);

        // Player A starts the cast.
        notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .next_action_ms = 0;
        let mut out = Vec::new();
        tick_bot_combat(&mut state, &mut out);
        assert!(
            packets(&out)
                .iter()
                .any(|p| p.first().copied() == Some(0x48)),
            "expected MagicSkillUse (0x48) targeting A"
        );
        let pending = state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get(&BOT_ID)
            .unwrap()
            .pending
            .clone()
            .expect("pending magic cast");
        assert_eq!(pending.attacker_char_id, PLAYER_ID);
        assert_eq!(pending.attacker_name, "Tester");
        assert_eq!(pending.target_level, 5);
        assert!(pending.target_m_def > 0.0, "snapshotted target MDEF");

        // Player B steals aggro before the spell lands.
        notify_bot_attacked(&mut state, BOT_ID as u32, SECOND_PLAYER_ID as u32, &mut Vec::new());
        {
            let entry = state
                .sim
                .living
                .bot_visibility
                .retaliation
                .get(&BOT_ID)
                .unwrap();
            assert_eq!(entry.attacker_char_id, SECOND_PLAYER_ID);
            assert_eq!(
                entry.pending.as_ref().unwrap().attacker_char_id,
                PLAYER_ID,
                "pending cast keeps its snapshotted caster"
            );
        }

        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .pending
            .as_mut()
            .unwrap()
            .land_at_ms = 0;
        let mut out2 = Vec::new();
        tick_bot_combat(&mut state, &mut out2);
        let pkts2 = packets(&out2);
        let launched = pkts2
            .iter()
            .find(|p| p.first().copied() == Some(0x76))
            .expect("MagicSkillLaunched (0x76)");
        let mut lr = PacketReader::new(launched);
        assert_eq!(lr.read_d().unwrap(), BOT_ID as i32);
        assert_eq!(lr.read_d().unwrap(), 1177);
        let _level = lr.read_d().unwrap();
        assert_eq!(lr.read_d().unwrap(), 1, "single launched target");
        assert_eq!(
            lr.read_d().unwrap(),
            PLAYER_ID as i32,
            "MagicSkillLaunched must target snapshot caster A"
        );
        let a_hp = f64::from(state.hot_world.get_entity(PLAYER_ID as u32).unwrap().hp);
        let b_hp = f64::from(
            state
                .hot_world
                .get_entity(SECOND_PLAYER_ID as u32)
                .unwrap()
                .hp,
        );
        assert!(a_hp < 500.0, "snapshot caster A takes the spell: {a_hp}");
        assert_eq!(b_hp, 500.0, "second attacker B must not take the spell");
        assert!(state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get(&BOT_ID)
            .unwrap()
            .pending
            .is_none());
    }

    // A rebuilt view broadcasts CharInfo + RelationChanged to viewers
    // and refreshes tracked max CP (full CP follows a raised cap).
    #[test]
    fn view_rebuild_broadcasts_charinfo_relation_and_updates_max_cp() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");
        let (dir, store) = temp_store("m5");
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71318, 258271, -3104, None);
        let mut warm = Vec::new();
        sync_visible_bots(&world, &store, &mut state, 0, 3200.0, &mut warm);
        let old_max_cp = state.sim.living.bot_visibility.tracked[&BOT_ID].max_cp;
        let new_max_cp = world.vitals_for(0, 20).2;
        assert!(
            new_max_cp > old_max_cp + 1.0,
            "level 20 should raise class-0 max CP (old {old_max_cp}, new {new_max_cp})"
        );
        {
            let bot = &mut state.sim.living.bots[0];
            bot.level = 20;
            let (max_hp, max_mp, _) = world.vitals_for(0, 20);
            bot.max_hp = max_hp;
            bot.hp = max_hp;
            bot.max_mp = max_mp;
            bot.mp = max_mp;
            bot.clan_id = 6_000_001;
        }
        state.sim.living.clans.push(SimClan {
            id: 6_000_001,
            name: "Wave3Clan".to_string(),
            level: 1,
            leader_id: BOT_ID,
            members: vec![BOT_ID],
            founded_at: 0,
            at_war_with: Vec::new(),
        });
        let mut out = Vec::new();
        let changed = sync_visible_bots(&world, &store, &mut state, 0, 3200.0, &mut out);
        assert!(changed, "view rebuild should mark visibility changed");
        let pkts = packets(&out);
        let ci_pos = pkts
            .iter()
            .position(|p| {
                p.first().copied() == Some(0x03) && {
                    let mut r = PacketReader::new(p);
                    let _ = (r.read_d(), r.read_d(), r.read_d(), r.read_d());
                    r.read_d() == Ok(BOT_ID as i32)
                }
            })
            .expect("expected refreshed CharInfo (0x03) for rebuilt bot");
        let rel_pos = pkts
            .iter()
            .position(|p| {
                p.first().copied() == Some(0xce) && {
                    let mut r = PacketReader::new(p);
                    r.read_d() == Ok(BOT_ID as i32) && {
                        let bits = r.read_d().unwrap_or(0);
                        (bits & 0xC0) == 0xC0
                    }
                }
            })
            .expect("expected refreshed RelationChanged (0xce) with leader bits");
        assert!(
            ci_pos < rel_pos,
            "CharInfo must precede RelationChanged on refresh"
        );
        let track = &state.sim.living.bot_visibility.tracked[&BOT_ID];
        assert!(
            (track.max_cp - new_max_cp).abs() < 0.01,
            "tracked max CP updated: {} vs {new_max_cp}",
            track.max_cp
        );
        assert!(
            (track.cp - new_max_cp).abs() < 0.01,
            "full CP follows raised cap: {} vs {new_max_cp}",
            track.cp
        );
        assert_eq!(
            state.sim.living.bot_visibility.views[&BOT_ID].view.level,
            20
        );
        let snap = state.hot_world.get_entity(BOT_ID as u32).unwrap();
        assert!(
            (f64::from(snap.max_cp) - new_max_cp).abs() < 0.1,
            "hot entity max CP refreshed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // A bot-account character logged in as a live player must never be
    // mirrored/overwritten as a bot actor or deleted from AoI.
    #[test]
    fn live_player_with_bot_character_id_is_never_mirrored_as_bot() {
        let world = LoadedWorldData::minimal_builtin();
        let (dir, store) = temp_store("m6");
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71318, 258271, -3104, None);
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_actors
            .insert(BOT_ID);
        state.sessions.get_mut(&1).unwrap().target_id = Some(BOT_ID as i32);
        // The bot character logs in as a real player (overwrites hot entity).
        add_live_player(
            &mut state,
            &world,
            BOT_ID,
            2,
            "NearbyBot",
            -71318,
            258271,
            -3104,
        );
        let mut out = Vec::new();
        let changed = sync_visible_bots(&world, &store, &mut state, 0, 3200.0, &mut out);
        assert!(changed, "untracking the live player should mark change");
        assert!(
            !state.sim.living.bot_visibility.is_tracked(BOT_ID),
            "live player must not be tracked as a bot"
        );
        let snap = state
            .hot_world
            .get_entity(BOT_ID as u32)
            .expect("live player entity remains");
        assert!(
            (snap.flags & FLAG_REAL_PLAYER) != 0 && (snap.flags & FLAG_BOT) == 0,
            "hot entity must stay a real player: flags {}",
            snap.flags
        );
        assert!(!is_bot_id(&state, BOT_ID as u32));
        assert!(
            packets(&out)
                .iter()
                .all(|p| p.first().copied() != Some(0x03)),
            "sync must not emit bot CharInfo for the live player"
        );

        // AoI refresh drops stale bot bookkeeping without DeleteOb or target clear.
        let mut out2 = Vec::new();
        crate::game_server::aoi::refresh_all_aoi(&mut state, 2000.0, true, &mut out2);
        let pkts2 = packets(&out2);
        assert!(
            pkts2.iter().all(|p| !(p.first().copied() == Some(0x12)
                && PacketReader::new(p).read_d() == Ok(BOT_ID as i32))),
            "AoI must not DeleteOb the live player"
        );
        let s1 = state.sessions.get(&1).unwrap();
        assert!(!s1.known_bots.contains(&BOT_ID));
        assert!(s1.known_actors.contains(&BOT_ID));
        assert_eq!(s1.target_id, Some(BOT_ID as i32));

        // Combat damage routes to the live player, not the dormant bot body.
        let bot_hp_before = state.sim.living.bots[0].hp;
        let mut out3 = Vec::new();
        let dealt = crate::game_server::combat::apply_damage(
            &mut state,
            PLAYER_ID as u32,
            BOT_ID as u32,
            50,
            0,
            &mut out3,
        );
        assert!(dealt > 0, "damage should land on the live player");
        assert_eq!(
            state.sim.living.bots[0].hp, bot_hp_before,
            "dormant bot state must not be damaged"
        );
        let live_hp = f64::from(state.hot_world.get_entity(BOT_ID as u32).unwrap().hp);
        assert!(live_hp < 500.0, "live player HP reduced: {live_hp}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Stale bot trades are cleared on range/revision/store-close changes.
    #[test]
    fn bot_trade_clears_when_out_of_range_revision_changes_or_sold_out() {
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71318, 258271, -3104, None);
        {
            let bot = &mut state.sim.living.bots[0];
            bot.merchant_title = Some("WTS".to_string());
            bot.activity = "merchant".to_string();
        }
        let make_trade = || crate::game_server::private_store::ActiveMerchantTrade {
            merchant_char_id: BOT_ID,
            revision: 1,
            package_sale: false,
        };
        state.sessions.get_mut(&1).unwrap().active_merchant_trade = Some(make_trade());
        tick_bot_trades(&mut state);
        assert!(
            state
                .sessions
                .get(&1)
                .unwrap()
                .active_merchant_trade
                .is_some(),
            "in-range trade stays open"
        );

        // Out of the 150-unit range.
        let far_x = -71338 + 1000;
        state
            .hot_world
            .set_position(BOT_ID as u32, far_x as f32, 258271.0, -3104.0);
        state.sim.living.bots[0].loc_x = far_x;
        tick_bot_trades(&mut state);
        assert!(
            state
                .sessions
                .get(&1)
                .unwrap()
                .active_merchant_trade
                .is_none(),
            "out-of-range bot trade must clear"
        );

        // Back in range with a stale revision.
        state
            .hot_world
            .set_position(BOT_ID as u32, -71318.0, 258271.0, -3104.0);
        state.sim.living.bots[0].loc_x = -71318;
        state.sessions.get_mut(&1).unwrap().active_merchant_trade =
            Some(crate::game_server::private_store::ActiveMerchantTrade {
                merchant_char_id: BOT_ID,
                revision: 2,
                package_sale: false,
            });
        tick_bot_trades(&mut state);
        assert!(
            state
                .sessions
                .get(&1)
                .unwrap()
                .active_merchant_trade
                .is_none(),
            "stale revision must clear trade"
        );

        // Sold-out store closes the window even at the same spot.
        state.sessions.get_mut(&1).unwrap().active_merchant_trade = Some(make_trade());
        state.sim.living.bots[0].market_stock = Some(0);
        tick_bot_trades(&mut state);
        assert!(
            state
                .sessions
                .get(&1)
                .unwrap()
                .active_merchant_trade
                .is_none(),
            "sold-out bot store must clear trade"
        );
    }

    // Player offensive skills can target bots; invalid targets must not
    // cancel an existing approach; a landed skill kills the bot.
    #[test]
    fn player_skill_targets_bot_keeps_approach_on_invalid_target_and_kills_bot() {
        let world = LoadedWorldData::minimal_builtin();
        let (dir, store) = temp_store("m1");
        let mut state = empty_state(&world);
        add_tracked_bot_class(&mut state, &world, -71318, 258271, -3104, 10, None);
        {
            let session = state.sessions.get_mut(&1).unwrap();
            session.known_skills.insert(1177, (1, false));
            session.player_approach = Some(crate::game_server::combat::PlayerApproachState {
                target_id: BOT_ID as u32,
                attack_range: 40.0,
                talk: false,
                next_repath_ms: 0,
            });
            session.target_id = Some(999_999);
        }
        let mut out = Vec::new();
        crate::game_server::skills::handle_skill_use_request(
            &world, &store, &mut state, 1, 1177, false, &mut out,
        );
        assert!(
            packets(&out)
                .iter()
                .any(|p| p.first().copied() == Some(0x25)),
            "invalid target should yield ActionFailed"
        );
        let session = state.sessions.get(&1).unwrap();
        assert!(
            session.player_approach.is_some(),
            "invalid skill target must not cancel the existing approach"
        );
        assert_eq!(session.target_id, Some(999_999));

        // Neutral bot target without Ctrl/war/karma must be rejected before any
        // cast starts.
        {
            let session = state.sessions.get_mut(&1).unwrap();
            session.target_id = Some(BOT_ID as i32);
            session.player_approach = None;
        }
        let mut denied = Vec::new();
        crate::game_server::skills::handle_skill_use_request(
            &world, &store, &mut state, 1, 1177, false, &mut denied,
        );
        assert!(
            packets(&denied)
                .iter()
                .any(|p| p.first().copied() == Some(0x25)),
            "neutral bot skill target without ctrl should yield ActionFailed"
        );
        assert!(
            packets(&denied)
                .iter()
                .all(|p| p.first().copied() != Some(0x48)),
            "neutral bot skill target without ctrl must not start a cast"
        );

        // Ctrl-targeted bot starts the cast (0x48).
        let mut out2 = Vec::new();
        crate::game_server::skills::handle_skill_use_request(
            &world, &store, &mut state, 1, 1177, true, &mut out2,
        );
        assert!(
            packets(&out2)
                .iter()
                .any(|p| p.first().copied() == Some(0x48)),
            "ctrl-targeted offensive skill on a known bot should start the cast"
        );

        // Deterministic landed hit kills a low-HP bot.
        state.sim.living.bots[0].hp = 1.0;
        let _ = state.hot_world.set_vitals(
            BOT_ID as u32,
            1.0,
            state.hot_world.get_entity(BOT_ID as u32).unwrap().max_hp,
            state.hot_world.get_entity(BOT_ID as u32).unwrap().mp,
            state.hot_world.get_entity(BOT_ID as u32).unwrap().max_mp,
            state.hot_world.get_entity(BOT_ID as u32).unwrap().cp,
            state.hot_world.get_entity(BOT_ID as u32).unwrap().max_cp,
        );
        {
            let session = state.sessions.get_mut(&1).unwrap();
            session.combat.active_cast = Some(crate::game_server::skills::PlayerActiveCast {
                skill_id: 1177,
                skill_level: 1,
                target_id: BOT_ID as u32,
                magic_skill: true,
                uses_magic_formula: true,
                trait_kind: DamageTrait::None,
                mp_cost: 0.0,
                hp_cost: 0.0,
                power: 500.0,
                base_crit_rate: 0.0,
                magic_level: 0.0,
                level_depend: 1.0,
                rolls_magic_level: false,
                is_enemy_target: true,
                is_damage_skill: true,
                is_effect_skill: false,
                is_spoil: false,
                is_sweep: false,
                is_sow: false,
                is_harvest: false,
                spoil_on_hit: false,
                is_drain_skill: false,
                is_cleanse_skill: false,
                is_create_item_skill: false,
                unlock_door_chance: 0.0,
                landing_kind: crate::game_server::skills::CastLandingKind::None,
                area_radius: 0.0,
                target_is_party: false,
                target_is_ally: false,
                cp_damage_percent: 0.0,
                mana_heal_percent: 0.0,
                recall_where: crate::game_server::skills::RecallWhere::Town,
                over_hit: false,
                hp_link: false,
                turn_back: false,
                remove_target: false,
                is_seed_skill: false,
                is_resurrect_skill: false,
                resurrect_percent: 0.0,
            effect_range: 0.0,
                lethal: None,
                is_summon_skill: false,
                absorb_part: 0.0,
                absorb_abs: 0.0,
                consume_item_id: 0,
                consume_item_count: 0,
                summon_npc_template_id: 0,
                summon_item_id: 0,
                summon_item_count: 0,
                is_corpse_target: false,
                launch_at_ms: None,
                launched: true,
                land_at_ms: 0,
                cool_end_ms: 0,
                landed: false,
                is_aura: false,
                force: false,
                is_item_skill: false,
                weapon_self_id: 0,
            });
        }
        let now_ms = state.wall_clock.now_ms() + 10;
        let mut out3 = Vec::new();
        crate::game_server::skills::tick_player_skill_cast(
            &world,
            &store,
            &mut state,
            1,
            PLAYER_ID as u32,
            true,
            now_ms,
            &mut out3,
        );
        let pkts3 = packets(&out3);
        assert!(
            state.sim.living.bots[0].dead,
            "landed offensive skill should kill the 1-HP bot"
        );
        assert!(
            pkts3.iter().any(|p| p.first().copied() == Some(0x06)),
            "expected Die (0x06) broadcast for the bot"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Bot-store settlement debits buyer Adena, adds the item, credits the
    // bot ledger and decrements stock; buying out the stock closes the window.
    #[test]
    fn bot_store_purchase_settles_buyer_and_bot_ledgers() {
        let world = LoadedWorldData::minimal_builtin();
        let (dir, store) = temp_store("h1-settle");
        let buyer_id = {
            let mut guard = store.lock().unwrap();
            guard.set_world_data(Arc::new(LoadedWorldData::minimal_builtin()));
            guard.ensure_account("headless_1", "pw").unwrap();
            guard
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "Buyer".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 5,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    cp: 100.0,
                    max_cp: 100.0,
                    loc_x: -71338,
                    loc_y: 258271,
                    loc_z: -3104,
                    starter_items: vec![NewItemSpec {
                        self_id: ADENA_ITEM_ID,
                        name: "Adena".to_string(),
                        amount: 10_000_000,
                        equipped: false,
                        slot: 0,
                        class1: 0,
                        class2: 0,
                    }],
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap()
                .id
        };
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71318, 258271, -3104, None);
        {
            let bot = &mut state.sim.living.bots[0];
            bot.merchant_title = Some("WTS".to_string());
            bot.activity = "merchant".to_string();
        }
        let listing =
            super::super::living_world::market_listing_for_bot(&world, &state.sim.living.bots[0])
                .expect("bot merchant listing");
        let _buyer = add_live_player(
            &mut state, &world, buyer_id, 9, "Buyer", -71338, 258271, -3104,
        );
        state
            .sessions
            .get_mut(&9)
            .unwrap()
            .known_bots
            .insert(BOT_ID);
        state.sessions.get_mut(&9).unwrap().active_merchant_trade =
            Some(crate::game_server::private_store::ActiveMerchantTrade {
                merchant_char_id: BOT_ID,
                revision: 1,
                package_sale: false,
            });
        let trade = state
            .sessions
            .get(&9)
            .unwrap()
            .active_merchant_trade
            .unwrap();

        // Buy 1 unit.
        let mut out = Vec::new();
        on_bot_private_store_buy(
            &world,
            &store,
            &mut state,
            9,
            buyer_id,
            100_000.0,
            BOT_ID,
            &trade,
            &[BOT_ID as i32, 1, listing.price as i32],
            &mut out,
        );
        let pkts = packets(&out);
        assert!(
            pkts.iter().any(|p| p.first().copied() == Some(0x04)),
            "UserInfo refresh"
        );
        assert!(
            pkts.iter().any(|p| p.first().copied() == Some(0x1b)),
            "ItemsList refresh"
        );
        assert!(
            pkts.iter().any(|p| p.first().copied() == Some(0x64)),
            "SystemMessage"
        );
        assert_eq!(state.sim.living.bots[0].adena, listing.price);
        assert_eq!(
            state.sim.living.bots[0].market_stock,
            Some(listing.count - 1)
        );
        assert!(
            state
                .sessions
                .get(&9)
                .unwrap()
                .active_merchant_trade
                .is_some(),
            "trade stays open while stock remains"
        );
        {
            let guard = store.lock().unwrap();
            let ch = guard.character_by_id(buyer_id).unwrap();
            let adena: i64 = ch
                .items
                .iter()
                .filter(|it| it.self_id == ADENA_ITEM_ID)
                .map(|it| it.amount)
                .sum();
            assert_eq!(adena, 10_000_000 - listing.price);
            let qty: i64 = ch
                .items
                .iter()
                .filter(|it| it.self_id == listing.self_id)
                .map(|it| it.amount)
                .sum();
            assert_eq!(qty, 1, "bought item inserted");
        }

        // Buy out the remaining stock: bot credited, revision bump, window closed.
        let remaining = listing.count - 1;
        let total2 = remaining * listing.price;
        let trade = state
            .sessions
            .get(&9)
            .unwrap()
            .active_merchant_trade
            .unwrap();
        let mut out2 = Vec::new();
        on_bot_private_store_buy(
            &world,
            &store,
            &mut state,
            9,
            buyer_id,
            100_000.0,
            BOT_ID,
            &trade,
            &[BOT_ID as i32, remaining as i32, listing.price as i32],
            &mut out2,
        );
        assert_eq!(state.sim.living.bots[0].adena, listing.price + total2);
        assert_eq!(state.sim.living.bots[0].market_stock, Some(0));
        assert_eq!(state.sim.living.bots[0].market_revision, 2);
        assert!(
            state
                .sessions
                .get(&9)
                .unwrap()
                .active_merchant_trade
                .is_none(),
            "sold-out must clear the viewer trade"
        );
        {
            let guard = store.lock().unwrap();
            let ch = guard.character_by_id(buyer_id).unwrap();
            let adena: i64 = ch
                .items
                .iter()
                .filter(|it| it.self_id == ADENA_ITEM_ID)
                .map(|it| it.amount)
                .sum();
            assert_eq!(adena, 10_000_000 - listing.price - total2);
            let qty: i64 = ch
                .items
                .iter()
                .filter(|it| it.self_id == listing.self_id)
                .map(|it| it.amount)
                .sum();
            assert_eq!(qty, listing.count, "all bought units in inventory");
        }
        assert!(
            packets(&out2)
                .iter()
                .any(|p| p.first().copied() == Some(0x03)),
            "sold-out refreshes CharInfo for viewers"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn char_info_class_for_actor(pkts: &[Vec<u8>], actor_id: i32) -> Option<i32> {
        for pkt in pkts {
            if pkt.first().copied() != Some(0x03) {
                continue;
            }
            let mut r = PacketReader::new(pkt);
            let _x = r.read_d().ok()?;
            let _y = r.read_d().ok()?;
            let _z = r.read_d().ok()?;
            let _boat = r.read_d().ok()?;
            let id = r.read_d().ok()?;
            if id != actor_id {
                continue;
            }
            let _name = r.read_s().ok()?;
            let _race = r.read_d().ok()?;
            let _sex = r.read_d().ok()?;
            return r.read_d().ok();
        }
        None
    }

    fn empty_runtime(
        world_data: Arc<LoadedWorldData>,
        store: Arc<Mutex<WorldStore>>,
    ) -> crate::game_server::GameRuntime {
        crate::game_server::GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store,
            admissions: crate::auth_server::SessionAdmissionBook::new(),
            state: Mutex::new(empty_state(&world_data)),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), std::sync::Condvar::new()),
            perf: Default::default(),
        }
    }

    fn attacked_or_approaching(state: &WorldState, pkts: &[Vec<u8>]) -> bool {
        state
            .sessions
            .get(&1)
            .is_some_and(|s| s.player_approach.is_some())
            || pkts.iter().any(|p| {
                p.first().copied() == Some(0x05)
                    && PacketReader::new(p).read_d().ok() == Some(PLAYER_ID as i32)
            })
    }

    #[derive(Debug)]
    struct ViewClassCase {
        class_id: i32,
        char_info_class: Option<i32>,
        p_def: f64,
        m_def: f64,
    }

    fn promoted_view_case(
        tag: &str,
        mirror_class_before_sync: bool,
        new_class: u32,
    ) -> ViewClassCase {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");
        let (dir, store) = temp_store(tag);
        let (old_hp, old_mp, _) = world.vitals_for(0, 19);
        let bot_db_id = store
            .lock()
            .unwrap()
            .create_bot_character(
                "bot_pop_test",
                "TestBot",
                0,
                0,
                0,
                19,
                (-71318, 258271, -3104),
                old_hp,
                old_hp,
                old_mp,
                old_mp,
            )
            .expect("create persisted bot character");
        assert_eq!(bot_db_id, BOT_ID);
        let mut state = empty_state(&world);
        {
            let mut bot = make_test_bot(&world, 0, -71318, 258271, -3104);
            bot.level = 19;
            bot.max_hp = old_hp;
            bot.hp = old_hp;
            bot.max_mp = old_mp;
            bot.mp = old_mp;
            bot.role = "dps".to_string();
            state.sim.living.by_id.insert(BOT_ID, 0);
            state.sim.living.bots.push(bot);
        }
        let mut out = Vec::new();
        sync_visible_bots(&world, &store, &mut state, 0, 3200.0, &mut out);
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_bots
            .insert(BOT_ID);

        let (new_hp, new_mp, _) = world.vitals_for(new_class, 20);
        {
            let bot = &mut state.sim.living.bots[0];
            bot.level = 20;
            bot.class_id = new_class;
            bot.role = if new_class == 10 {
                "mage".to_string()
            } else {
                "archer".to_string()
            };
            bot.max_hp = new_hp;
            bot.hp = new_hp;
            bot.max_mp = new_mp;
            bot.mp = new_mp;
        }
        if mirror_class_before_sync {
            store
                .lock()
                .unwrap()
                .update_class_and_vitals(BOT_ID, new_class as i32, new_hp, new_hp, new_mp, new_mp)
                .expect("mirror promoted classId");
        } else {
            assert_eq!(
                store
                    .lock()
                    .unwrap()
                    .character_by_id(BOT_ID)
                    .unwrap()
                    .class_id,
                0,
                "fixture: async persistence has not mirrored classId yet"
            );
        }
        let mut out2 = Vec::new();
        sync_visible_bots(&world, &store, &mut state, 0, 3200.0, &mut out2);
        let view = &state.sim.living.bot_visibility.views[&BOT_ID].view;
        let result = ViewClassCase {
            class_id: view.class_id,
            char_info_class: char_info_class_for_actor(&packets(&out2), BOT_ID as i32),
            p_def: view.combat.p_def,
            m_def: view.combat.m_def,
        };
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    // A hot bot promoted while a player is watching must broadcast its promoted
    // class even before the async bot-life persist mirrors characters.classId.
    #[test]
    fn promoted_hot_bot_view_uses_new_class_before_async_persist() {
        // Positive control: once characters.classId is mirrored, the rebuild is correct.
        let control = promoted_view_case("promoted-control", true, 7);
        assert_eq!(control.class_id, 7);
        assert_eq!(control.char_info_class, Some(7));

        // Tick promotion happens before the async bot-life persist mirrors classId.
        let stale = promoted_view_case("promoted-stale", false, 7);
        assert_eq!(
            stale.char_info_class,
            Some(7),
            "broadcast CharInfo must carry the promoted class"
        );
        assert_eq!(stale.class_id, 7, "rebuilt view must use the bot's promoted class");
        assert_eq!(
            stale.p_def, control.p_def,
            "cached p_def must match the mirrored-class positive control"
        );
        assert_eq!(
            stale.m_def, control.m_def,
            "cached m_def must match the mirrored-class positive control"
        );
    }

    // A class change whose class template stats differ (fighter p_def 80 vs
    // mystic p_def 54) must refresh the cached combat stats before async persist.
    #[test]
    fn class_change_view_refreshes_class_derived_combat_stats() {
        let fighter = promoted_view_case("classstat-fighter", true, 0);
        let control = promoted_view_case("classstat-control", true, 10);
        assert_ne!(
            control.p_def, fighter.p_def,
            "fixture: class 10 and class 0 p_def must differ"
        );
        assert_eq!(control.char_info_class, Some(10));
        let stale = promoted_view_case("classstat-stale", false, 10);
        assert_eq!(stale.class_id, 10);
        assert_eq!(stale.char_info_class, Some(10));
        assert_eq!(
            stale.p_def, control.p_def,
            "cached p_def must follow the live class 10 template, not stale DB class 0"
        );
        assert_eq!(
            stale.m_def, control.m_def,
            "cached m_def must match the mirrored-class positive control"
        );
    }

    // A neutral bot is not auto-attackable: a plain second Action click must not
    // start an attack; a Ctrl-attack (0x0a) may.
    #[test]
    fn neutral_bot_not_attackable_without_ctrl_or_war() {
        let world = LoadedWorldData::minimal_builtin();
        let (dir, store) = temp_store("neutral-attack");
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71318, 258271, -3104, None);
        state.sessions.get_mut(&1).unwrap().target_id = Some(BOT_ID as i32);
        let world_data = Arc::new(world);
        let rt = empty_runtime(Arc::clone(&world_data), Arc::clone(&store));
        let mut out = Vec::new();
        rt.on_action(&mut state, 1, BOT_ID as i32, &mut out);
        let pkts = packets(&out);
        assert!(
            pkts.iter().any(|p| p.first().copied() == Some(0x25)),
            "plain second click on a neutral bot should return ActionFailed"
        );
        assert!(
            state.sessions.get(&1).unwrap().player_approach.is_none(),
            "neutral bot must not start an approach on a plain second click"
        );
        assert!(
            pkts.iter().all(|p| {
                if p.first().copied() != Some(0x05) {
                    return true;
                }
                let mut r = PacketReader::new(p);
                r.read_d().ok() != Some(PLAYER_ID as i32)
            }),
            "neutral bot must not be attacked without ctrl/war/karma"
        );

        // Positive control: the Ctrl-attack path (0x0a, ctrl=true) is allowed.
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.player_approach = None;
            s.skill_approach = None;
            s.combat.reset();
            s.target_id = Some(BOT_ID as i32);
        }
        let mut out2 = Vec::new();
        rt.on_attack_request(&mut state, 1, BOT_ID as i32, true, &mut out2);
        let pkts2 = packets(&out2);
        assert!(
            attacked_or_approaching(&state, &pkts2),
            "ctrl-attack on a neutral bot should attack or approach"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Positive controls: a hostile bot relation (positive karma or a declared
    // clan war) is auto-attackable without Ctrl, matching RelationChanged.
    #[test]
    fn hostile_bot_relation_allows_attack_without_ctrl() {
        // Bot with positive karma.
        {
            let world = LoadedWorldData::minimal_builtin();
            let (dir, store) = temp_store("hostile-karma");
            let mut state = empty_state(&world);
            add_tracked_bot(&mut state, &world, -71318, 258271, -3104, None);
            state
                .sim
                .living
                .bot_visibility
                .views
                .get_mut(&BOT_ID)
                .unwrap()
                .view
                .karma = 5;
            state.sessions.get_mut(&1).unwrap().target_id = Some(BOT_ID as i32);
            let world_data = Arc::new(world);
            let rt = empty_runtime(Arc::clone(&world_data), Arc::clone(&store));
            let mut out = Vec::new();
            rt.on_action(&mut state, 1, BOT_ID as i32, &mut out);
            let pkts = packets(&out);
            assert!(
                attacked_or_approaching(&state, &pkts),
                "positive-karma bot should be attackable on a plain second click"
            );
            assert!(
                pkts.iter().all(|p| p.first().copied() != Some(0x25)),
                "hostile attack must not be rejected with ActionFailed"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }

        // Bot clan at war with the viewer clan.
        {
            let world = LoadedWorldData::minimal_builtin();
            let (dir, store) = temp_store("hostile-war");
            let mut state = empty_state(&world);
            add_tracked_bot(&mut state, &world, -71318, 258271, -3104, None);
            state
                .sessions
                .get_mut(&1)
                .unwrap()
                .actor
                .as_mut()
                .unwrap()
                .clan_id = 100;
            state.sim.living.bots[0].clan_id = 200;
            state.sim.living.clans.push(SimClan {
                id: 200,
                name: "EnemyClan".to_string(),
                level: 1,
                leader_id: BOT_ID,
                members: vec![BOT_ID],
                founded_at: 0,
                at_war_with: vec![100],
            });
            state.sessions.get_mut(&1).unwrap().target_id = Some(BOT_ID as i32);
            let world_data = Arc::new(world);
            let rt = empty_runtime(Arc::clone(&world_data), Arc::clone(&store));
            let mut out = Vec::new();
            // Negative control: incoming-only war (bot clan -> player clan) is not
            // auto-attackable on a plain click (matches RelationChanged auto_attackable=0).
            rt.on_action(&mut state, 1, BOT_ID as i32, &mut out);
            assert!(
                !attacked_or_approaching(&state, &packets(&out)),
                "incoming-only war bot must not be attackable without Ctrl"
            );

            // Positive control: outgoing war (player clan -> bot clan) is auto-attackable.
            state.sim.player_clan_wars.insert((100, 200));
            out.clear();
            rt.on_action(&mut state, 1, BOT_ID as i32, &mut out);
            let pkts = packets(&out);
            assert!(
                attacked_or_approaching(&state, &pkts),
                "clan-war enemy bot should be attackable on a plain second click"
            );
            assert!(
                pkts.iter().all(|p| p.first().copied() != Some(0x25)),
                "hostile attack must not be rejected with ActionFailed"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    // Peace-zone refusal for bot targets (melee + enemy skill).
    fn peace_town_around(
        x: i32,
        y: i32,
        half: i32,
    ) -> l2_world_data::zones::ZoneIndex {
        use l2_world_data::zones::{TownZone, ZoneIndex, ZonePoint};
        ZoneIndex {
            towns: vec![TownZone::new(
                "Test Peace Town".to_string(),
                1,
                true,
                None,
                None,
                false,
                vec![
                    ZonePoint { x: x - half, y: y - half },
                    ZonePoint { x: x + half, y: y - half },
                    ZonePoint { x: x + half, y: y + half },
                    ZonePoint { x: x - half, y: y + half },
                ],
            )],
            peace_zones: Vec::new(),
        }
    }

    fn packets_for(outbound: &[OutboundCmd], conn: u64) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(c, frame) if *c == conn => {
                    unframe_body(frame).ok().map(|b| b.to_vec())
                }
                _ => None,
            })
            .collect()
    }

    fn speak_fields(pkts: &[Vec<u8>]) -> Vec<(i32, i32, String, String)> {
        pkts.iter()
            .filter(|p| p.first().copied() == Some(0x4a))
            .filter_map(|p| {
                let mut r = PacketReader::new(p);
                Some((
                    r.read_d().ok()?,
                    r.read_d().ok()?,
                    r.read_s().ok()?,
                    r.read_s().ok()?,
                ))
            })
            .collect()
    }

    fn relation_fields(pkts: &[Vec<u8>]) -> Vec<(i32, i32, i32, i32, i32)> {
        pkts.iter()
            .filter(|p| p.first().copied() == Some(0xce))
            .filter_map(|p| {
                let mut r = PacketReader::new(p);
                Some((
                    r.read_d().ok()?,
                    r.read_d().ok()?,
                    r.read_d().ok()?,
                    r.read_d().ok()?,
                    r.read_d().ok()?,
                ))
            })
            .collect()
    }

    #[test]
    fn peace_zone_refuses_bot_attack_and_enemy_skill_with_speak() {
        let mut world = LoadedWorldData::minimal_builtin();
        world.zones = peace_town_around(-71338, 258271, 200);
        let (_dir, store) = temp_store("peace-refuse");
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71318, 258271, -3104, None);
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_skills
            .insert(1177, (1, false));
        state.sessions.get_mut(&1).unwrap().target_id = Some(BOT_ID as i32);
        let world_data = Arc::new(world);
        let rt = empty_runtime(Arc::clone(&world_data), Arc::clone(&store));

        // Ctrl-attack inside a peace zone: C4 Speak refusal, no swing/approach,
        // no ActionFailed and no PvP flag.
        let mut out = Vec::new();
        rt.on_attack_request(&mut state, 1, BOT_ID as i32, true, &mut out);
        let pkts = packets(&out);
        let speaks = speak_fields(&pkts);
        assert_eq!(
            speaks.len(),
            1,
            "expected one peace-zone Speak, ops: {:?}",
            pkts.iter().map(|p| p[0]).collect::<Vec<_>>()
        );
        assert_eq!(speaks[0].0, PLAYER_ID as i32);
        assert_eq!(speaks[0].1, 0, "Say2 kind 0");
        assert_eq!(speaks[0].3, "You cannot attack players in a peace zone.");
        assert!(!attacked_or_approaching(&state, &pkts));
        assert!(!pkts.iter().any(|p| p.first().copied() == Some(0x25)));
        assert_eq!(state.sessions.get(&1).unwrap().pvp_flag_until_ms, 0);

        // Enemy skill inside a peace zone: Speak only, no SkillStarted/cast.
        out.clear();
        crate::game_server::skills::handle_skill_use_request(
            &rt.world_data,
            &rt.store,
            &mut state,
            1,
            1177,
            true,
            &mut out,
        );
        let skill_pkts = packets(&out);
        assert_eq!(
            speak_fields(&skill_pkts).len(),
            1,
            "enemy skill in peace zone must Speak: {:?}",
            skill_pkts.iter().map(|p| p[0]).collect::<Vec<_>>()
        );
        assert!(skill_pkts.iter().all(|p| p.first().copied() != Some(0x48)));
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // Neutral bot without Ctrl: permission gate fails first -> ActionFailed
        // only (no peace-zone Speak), matching AttackExec's check order.
        out.clear();
        rt.on_attack_request(&mut state, 1, BOT_ID as i32, false, &mut out);
        let pkts = packets(&out);
        assert!(speak_fields(&pkts).is_empty());
        assert!(pkts.iter().any(|p| p.first().copied() == Some(0x25)));

        // Positive control outside any zone: Ctrl-attack and skill cast work.
        let world = LoadedWorldData::minimal_builtin();
        let (_dir2, store2) = temp_store("peace-control");
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71318, 258271, -3104, None);
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_skills
            .insert(1177, (1, false));
        state.sessions.get_mut(&1).unwrap().target_id = Some(BOT_ID as i32);
        let world_data = Arc::new(world);
        let rt = empty_runtime(Arc::clone(&world_data), Arc::clone(&store2));
        let mut out = Vec::new();
        rt.on_attack_request(&mut state, 1, BOT_ID as i32, true, &mut out);
        let pkts = packets(&out);
        assert!(speak_fields(&pkts).is_empty());
        assert!(attacked_or_approaching(&state, &pkts));
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.player_approach = None;
            s.combat.reset();
        }
        out.clear();
        crate::game_server::skills::handle_skill_use_request(
            &rt.world_data,
            &rt.store,
            &mut state,
            1,
            1177,
            true,
            &mut out,
        );
        assert!(packets(&out).iter().any(|p| p.first().copied() == Some(0x48)));
    }

    // Attacking a bot flags the player for 15 s (UserInfo / CharInfo /
    // RelationChanged), the flag expires, and killing a neutral bot applies the
    // C4 PK + karma tally and persists it.
    #[test]
    fn bot_attack_pvp_flag_expiry_and_kill_karma_tally() {
        let world = LoadedWorldData::minimal_builtin();
        let (dir, store) = temp_store("pvp-flag");
        let char_id = {
            let mut guard = store.lock().unwrap();
            guard.set_world_data(Arc::new(LoadedWorldData::minimal_builtin()));
            guard.ensure_account("headless_1", "pw").unwrap();
            // The first DB character id is 2_000_000 (the tracked bot id), so
            // allocate a dummy first and use the second id for the attacker.
            guard
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "DummyAlt".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 1,
                    hp: 80.0,
                    max_hp: 80.0,
                    mp: 30.0,
                    max_mp: 30.0,
                    cp: 32.0,
                    max_cp: 32.0,
                    loc_x: -71328,
                    loc_y: 258271,
                    loc_z: -3104,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            guard
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "PvpTester".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 5,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    cp: 100.0,
                    max_cp: 100.0,
                    loc_x: -71328,
                    loc_y: 258271,
                    loc_z: -3104,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap()
                .id
        };
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71318, 258271, -3104, None);
        add_live_player(
            &mut state,
            &world,
            char_id,
            2,
            "PvpTester",
            -71328,
            258271,
            -3104,
        );
        state.sessions.get_mut(&2).unwrap().known_bots.insert(BOT_ID);
        state.sessions.get_mut(&1).unwrap().known_actors.insert(char_id);
        state.sessions.get_mut(&2).unwrap().known_actors.insert(PLAYER_ID);
        let world_data = Arc::new(world);
        let rt = empty_runtime(Arc::clone(&world_data), Arc::clone(&store));

        let t0 = state.wall_clock.now_ms();
        let mut out = Vec::new();
        rt.on_attack_request(&mut state, 2, BOT_ID as i32, true, &mut out);
        let self_pkts = packets_for(&out, 2);
        assert!(
            self_pkts
                .iter()
                .any(|p| p.first().copied() == Some(0x05)),
            "Attack packet expected: {:?}",
            self_pkts.iter().map(|p| p[0]).collect::<Vec<_>>()
        );
        assert!(
            self_pkts.iter().any(|p| p.first().copied() == Some(0x04)),
            "self UserInfo after PvP flag: {:?}",
            self_pkts.iter().map(|p| p[0]).collect::<Vec<_>>()
        );
        let viewer_pkts = packets_for(&out, 1);
        assert!(
            viewer_pkts
                .iter()
                .any(|p| p.first().copied() == Some(0x03)),
            "viewer CharInfo after PvP flag: {:?}",
            viewer_pkts.iter().map(|p| p[0]).collect::<Vec<_>>()
        );
        let rels = relation_fields(&viewer_pkts);
        assert!(
            rels.iter().any(|&(id, _, auto, karma, pvp)| {
                id == char_id as i32 && auto == 1 && karma == 0 && pvp == 1
            }),
            "viewer RelationChanged must carry pvp_flag=1/auto=1: {rels:?}"
        );
        let t_after_attack = state.wall_clock.now_ms();
        let pvp_until = {
            let session = state.sessions.get(&2).unwrap();
            assert_eq!(session.actor.as_ref().unwrap().pvp_flag, 1);
            assert!(
                session.pvp_flag_until_ms >= t0 + l2_c4_rules_core::pvp::PVP_FLAG_MS
                    && session.pvp_flag_until_ms
                        <= t_after_attack + l2_c4_rules_core::pvp::PVP_FLAG_MS,
                "pvp_flag_until_ms={} out of [{}, {}]",
                session.pvp_flag_until_ms,
                t0 + l2_c4_rules_core::pvp::PVP_FLAG_MS,
                t_after_attack + l2_c4_rules_core::pvp::PVP_FLAG_MS
            );
            session.pvp_flag_until_ms
        };

        // Stop the swing so the expiry tick cannot immediately re-flag.
        {
            let s = state.sessions.get_mut(&2).unwrap();
            s.combat.auto_target_id = None;
            s.combat.repeat_target_id = None;
            s.combat.swing_end_ms = 0;
            s.combat.clear_pending_hits();
        }
        // Negative control: 1 ms before expiry the flag remains active.
        out.clear();
        crate::game_server::combat::tick_combat(
            &rt.world_data,
            &rt.store,
            &mut state,
            pvp_until - 1,
            &mut out,
        );
        assert_ne!(
            state.sessions.get(&2).unwrap().actor.as_ref().unwrap().pvp_flag,
            0,
            "PvP flag must remain active 1 ms before expiry"
        );
        assert_eq!(state.sessions.get(&2).unwrap().pvp_flag_until_ms, pvp_until);

        // Positive control: at exact expiry timestamp the 20 s PvP flag clears.
        out.clear();
        crate::game_server::combat::tick_combat(
            &rt.world_data,
            &rt.store,
            &mut state,
            pvp_until,
            &mut out,
        );
        assert_eq!(
            state.sessions.get(&2).unwrap().actor.as_ref().unwrap().pvp_flag,
            0,
            "20 s PvP flag must expire"
        );
        assert_eq!(state.sessions.get(&2).unwrap().pvp_flag_until_ms, 0);
        let self_pkts = packets_for(&out, 2);
        assert!(self_pkts.iter().any(|p| p.first().copied() == Some(0x04)));
        let viewer_pkts = packets_for(&out, 1);
        assert!(viewer_pkts.iter().any(|p| p.first().copied() == Some(0x03)));
        let rels = relation_fields(&viewer_pkts);
        assert!(
            rels.iter()
                .any(|&(id, _, auto, karma, pvp)| id == char_id as i32 && auto == 0 && karma == 0 && pvp == 0),
            "expiry RelationChanged must clear pvp/auto: {rels:?}"
        );

        // Clan war does not suppress the PvP flag: pre-cutover `PvpFlag.attack`
        // only suppresses Siege.Runtime enemies/arena restrictions, while
        // `PvpRules.flagsAttacker` gates on the target's karma alone.
        {
            let session = state.sessions.get_mut(&2).unwrap();
            session.actor.as_mut().unwrap().clan_id = 100;
            session.target_id = Some(BOT_ID as i32);
        }
        state.sim.living.bots[0].clan_id = 200;
        state.sim.living.clans.push(SimClan {
            id: 200,
            name: "EnemyClan".to_string(),
            level: 1,
            leader_id: BOT_ID,
            members: vec![BOT_ID],
            founded_at: 0,
            at_war_with: vec![100],
        });
        out.clear();
        rt.on_attack_request(&mut state, 2, BOT_ID as i32, true, &mut out);
        let clan_pkts = packets_for(&out, 2);
        assert!(
            clan_pkts.iter().any(|p| p.first().copied() == Some(0x05)),
            "clan-war bot attack should start a swing: {:?}",
            clan_pkts.iter().map(|p| p[0]).collect::<Vec<_>>()
        );
        {
            let session = state.sessions.get(&2).unwrap();
            assert_eq!(
                session.actor.as_ref().unwrap().pvp_flag,
                1,
                "clan-war attack must still set the attacker's PvP flag"
            );
            assert!(session.pvp_flag_until_ms > t0);
        }
        let viewer_pkts = packets_for(&out, 1);
        let rels = relation_fields(&viewer_pkts);
        assert!(
            rels.iter().any(|&(id, _, auto, karma, pvp)| {
                id == char_id as i32 && auto == 1 && karma == 0 && pvp == 1
            }),
            "clan-war RelationChanged must carry pvp_flag=1: {rels:?}"
        );
        // Reset the war/clan setup and stop the swing before the kill tally.
        {
            let session = state.sessions.get_mut(&2).unwrap();
            session.actor.as_mut().unwrap().clan_id = 0;
            session.actor.as_mut().unwrap().pvp_flag = 0;
            session.pvp_flag_until_ms = 0;
            session.combat.auto_target_id = None;
            session.combat.repeat_target_id = None;
            session.combat.swing_end_ms = 0;
            session.combat.clear_pending_hits();
        }
        state.sim.living.bots[0].clan_id = 0;
        state.sim.living.clans.clear();

        // Kill the neutral bot: PK +1, karma 240 (Lv5 killer vs Lv5 bot).
        out.clear();
        crate::game_server::combat::apply_damage_with_stats(
            &rt.world_data,
            &rt.store,
            &mut state,
            char_id as u32,
            BOT_ID as u32,
            100_000,
            pvp_until + 100,
            &mut out,
        );
        assert!(state.sim.living.bots[0].dead);
        {
            let db = store.lock().unwrap();
            let ch = db.character_by_id(char_id).unwrap();
            assert_eq!(
                (ch.pvp, ch.pk, ch.karma),
                (0, 1, 240),
                "neutral bot kill must persist PK + karma"
            );
        }
        {
            let session = state.sessions.get(&2).unwrap();
            assert_eq!(session.actor.as_ref().unwrap().karma, 240);
            assert_eq!(session.actor.as_ref().unwrap().pvp_flag, 0);
        }
        let viewer_pkts = packets_for(&out, 1);
        assert!(viewer_pkts.iter().any(|p| p.first().copied() == Some(0x03)));
        let rels = relation_fields(&viewer_pkts);
        assert!(
            rels.iter().any(|&(id, _, auto, karma, pvp)| {
                id == char_id as i32 && auto == 1 && karma == 240 && pvp == 0
            }),
            "killer RelationChanged must expose karma 240 + auto-attackable: {rels:?}"
        );
        assert!(packets(&out).iter().any(|p| p.first() == Some(&0x06)), "bot Die packet");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bot retaliation melee reads the cached view's crit-damage stats
    /// (`Attack.prepareMeleeHit`-shaped) and applies the matched pCritDamageMul/
    /// Add from the full stat snapshot. This case uses the default non-4681
    /// weapon, so Critical Anger does not apply; see the 4681 test below.
    #[test]
    fn bot_melee_uses_cached_view_crit_damage_modifiers() {
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71338 + 20, 258271, -3104, None);
        {
            let view = &mut state
                .sim
                .living
                .bot_visibility
                .views
                .get_mut(&BOT_ID)
                .unwrap()
                .view;
            view.combat.crit_rate = 500.0;
            view.combat.crit_damage_mul = 1.5;
            view.combat.crit_damage_add = 100.0;
        }
        let bot_stats = state
            .sim
            .living
            .bot_visibility
            .views
            .get(&BOT_ID)
            .unwrap()
            .view
            .combat;
        let defender_p_def = state
            .sessions
            .get(&1)
            .unwrap()
            .actor
            .as_ref()
            .unwrap()
            .combat
            .p_def;
        let seed = (1u64..100_000)
            .find(|&candidate| {
                let mut rng = l2_hot_combat_core::CombatRng::new(candidate);
                let hit = rng.next_f64();
                let _perfect = rng.next_f64();
                let _block = rng.next_f64();
                let crit = rng.next_f64();
                hit < 0.2 && crit * 1000.0 < bot_stats.crit_rate
            })
            .expect("deterministic bot melee crit seed");
        notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .next_action_ms = 0;
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
        let mut out = Vec::new();
        tick_bot_combat(&mut state, &mut out);
        let pkts = packets(&out);
        let atk = pkts
            .iter()
            .find(|p| p.first().copied() == Some(0x05))
            .expect("bot retaliation Attack (0x05)");
        let mut r = PacketReader::new(atk);
        assert_eq!(r.read_d().unwrap(), BOT_ID as i32);
        assert_eq!(r.read_d().unwrap(), PLAYER_ID as i32);
        let damage = r.read_d().unwrap();
        let flags = r.read_c().unwrap();
        assert_ne!(flags & l2_hot_combat_core::HITFLAG_CRIT, 0, "bot melee crit flag");
        let mut rng = l2_hot_combat_core::CombatRng::new(seed);
        let _hit = rng.next_f64();
        let _perfect = rng.next_f64();
        let _block = rng.next_f64();
        let _crit = rng.next_f64();
        let spread = rng.next_f64();
        let expected = l2_hot_combat_core::js_round(l2_hot_combat_core::calc_melee_damage(
            bot_stats.p_atk,
            bot_stats.p_atk_rnd,
            defender_p_def,
            true,
            false,
            0.0,
            1.5,
            100.0,
            spread,
        ))
        .max(0.0) as i32;
        assert_eq!(
            damage, expected,
            "bot melee must use cached view pCritDamageMul/Add; non-4681 weapon adds no Critical Anger"
        );
        let no_mods = l2_hot_combat_core::js_round(l2_hot_combat_core::calc_melee_damage(
            bot_stats.p_atk,
            bot_stats.p_atk_rnd,
            defender_p_def,
            true,
            false,
            0.0,
            1.0,
            0.0,
            spread,
        ))
        .max(0.0) as i32;
        assert!(damage > no_mods, "cached view crit mods must raise the bot crit");
    }

    /// Pre-cutover bots attack through Attack.prepareMeleeHit, which passes
    /// WeaponSA.criticalAnger(actor). Hot bot melee computes Critical Anger from
    /// the cached view's equipped weapon id (Stormbringer 4681) and the bot's
    /// live hot-world HP (> 12 adds 248; HP <= 12 adds 0).
    #[test]
    fn bot_melee_applies_critical_anger_from_equipped_weapon() {
        let world = LoadedWorldData::minimal_builtin();
        let run = |hp_override: Option<f32>| -> (f64, i32) {
            let mut state = empty_state(&world);
            add_tracked_bot(&mut state, &world, -71338 + 20, 258271, -3104, None);
            {
                let view = &mut state
                    .sim
                    .living
                    .bot_visibility
                    .views
                    .get_mut(&BOT_ID)
                    .unwrap()
                    .view;
                view.paperdoll[7].self_id = 4681;
                view.paperdoll[14].self_id = 0;
                view.paperdoll[7].enchant = 0;
                view.combat.crit_rate = 500.0;
                view.combat.crit_damage_mul = 1.0;
                view.combat.crit_damage_add = 0.0;
            }
            if let Some(hp) = hp_override {
                let snap = state.hot_world.get_entity(BOT_ID as u32).unwrap();
                if let Some(bot) = state.sim.living.bots.iter_mut().find(|b| b.id == BOT_ID) {
                    bot.hp = f64::from(hp).min(bot.max_hp);
                }
                let _ = state.hot_world.set_vitals(
                    BOT_ID as u32,
                    hp,
                    snap.max_hp,
                    snap.mp,
                    snap.max_mp,
                    snap.cp,
                    snap.max_cp,
                );
            }
            let bot_hp = f64::from(state.hot_world.get_entity(BOT_ID as u32).unwrap().hp);
            let bot_stats = state
                .sim
                .living
                .bot_visibility
                .views
                .get(&BOT_ID)
                .unwrap()
                .view
                .combat;
            let defender_p_def = state
                .sessions
                .get(&1)
                .unwrap()
                .actor
                .as_ref()
                .unwrap()
                .combat
                .p_def;
            let seed = (1u64..100_000)
                .find(|&candidate| {
                    let mut rng = l2_hot_combat_core::CombatRng::new(candidate);
                    let hit = rng.next_f64();
                    let _perfect = rng.next_f64();
                    let _block = rng.next_f64();
                    let crit = rng.next_f64();
                    hit < 0.2 && crit * 1000.0 < bot_stats.crit_rate
                })
                .expect("deterministic bot melee crit seed");
            notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
            state
                .sim
                .living
                .bot_visibility
                .retaliation
                .get_mut(&BOT_ID)
                .unwrap()
                .next_action_ms = 0;
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            let mut out = Vec::new();
            tick_bot_combat(&mut state, &mut out);
            let pkts = packets(&out);
            let atk = pkts
                .iter()
                .find(|p| p.first().copied() == Some(0x05))
                .expect("bot retaliation Attack (0x05)");
            let mut r = PacketReader::new(atk);
            assert_eq!(r.read_d().unwrap(), BOT_ID as i32);
            assert_eq!(r.read_d().unwrap(), PLAYER_ID as i32);
            let damage = r.read_d().unwrap();
            let flags = r.read_c().unwrap();
            assert_ne!(flags & l2_hot_combat_core::HITFLAG_CRIT, 0, "bot melee crit flag");
            let mut rng = l2_hot_combat_core::CombatRng::new(seed);
            let _hit = rng.next_f64();
            let _perfect = rng.next_f64();
            let _block = rng.next_f64();
            let _crit = rng.next_f64();
            let spread = rng.next_f64();
            let anger = l2_hot_combat_core::critical_anger_add(4681, bot_hp);
            let expected = l2_hot_combat_core::js_round(l2_hot_combat_core::calc_melee_damage(
                bot_stats.p_atk,
                bot_stats.p_atk_rnd,
                defender_p_def,
                true,
                false,
                0.0,
                1.0,
                anger,
                spread,
            ))
            .max(0.0) as i32;
            assert_eq!(
                damage, expected,
                "bot melee Critical Anger at HP {bot_hp}: expected add {anger}"
            );
            let after_hp = f64::from(state.hot_world.get_entity(BOT_ID as u32).unwrap().hp);
            let sim_hp = state
                .sim
                .living
                .bots
                .iter()
                .find(|b| b.id == BOT_ID)
                .unwrap()
                .hp;
            let expected_after = if anger > 0.0 && bot_hp > 12.0 {
                (bot_hp - 12.0).max(1.0)
            } else {
                bot_hp
            };
            assert!(
                (after_hp - expected_after).abs() < 1e-3,
                "bot Stormbringer HP cost mismatch (before={bot_hp}, after={after_hp}, expected={expected_after})"
            );
            assert!(
                (sim_hp - expected_after).abs() < 1e-3,
                "bot cold-sim HP desync after Stormbringer cost (sim_hp={sim_hp}, expected={expected_after})"
            );
            let has_bot_status_update = pkts.iter().any(|p| {
                p.first().copied() == Some(0x0e)
                    && p.len() >= 5
                    && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == BOT_ID as i32
            });
            assert_eq!(
                has_bot_status_update,
                anger > 0.0 && bot_hp > 12.0,
                "bot StatusUpdate must be broadcast iff Stormbringer HP cost applied"
            );
            (bot_hp, damage)
        };

        let (high_hp, high_damage) = run(None);
        assert!(high_hp > 12.0, "default bot HP is above the 12-HP gate: {high_hp}");
        assert_eq!(
            l2_hot_combat_core::critical_anger_add(4681, high_hp),
            248.0
        );
        let (low_hp, low_damage) = run(Some(10.0));
        assert!(low_hp <= 12.0, "low-HP bot world: {low_hp}");
        assert_eq!(
            l2_hot_combat_core::critical_anger_add(4681, low_hp),
            0.0
        );
        assert!(
            high_damage > low_damage,
            "4681 bot crit at HP {high_hp} ({high_damage}) must outdamage HP {low_hp} ({low_damage})"
        );
    }

    /// Bot melee position_context passes the current GameTime night flag; the
    /// same first roll lands by day and misses at night. NPC melee night wiring
    /// uses the same shared helper and is inspection-only (see gap report).
    #[test]
    fn bot_melee_night_penalty_applies_to_hit_chance() {
        let world = LoadedWorldData::minimal_builtin();
        let run = |night: bool| -> (bool, i32) {
            let mut state = empty_state(&world);
            add_tracked_bot(&mut state, &world, -71338 + 20, 258271, -3104, None);
            let bot_stats = state
                .sim
                .living
                .bot_visibility
                .views
                .get(&BOT_ID)
                .unwrap()
                .view
                .combat;
            let (player_evasion, player_head) = {
                let actor = state.sessions.get(&1).unwrap().actor.as_ref().unwrap();
                (actor.combat.evasion, actor.head)
            };
            let bot_snap = state.hot_world.get_entity(BOT_ID as u32).unwrap();
            let player_snap = state.hot_world.get_entity(PLAYER_ID as u32).unwrap();
            let day_ctx = l2_hot_combat_core::position_context(
                f64::from(bot_snap.x),
                f64::from(bot_snap.y),
                f64::from(player_snap.x),
                f64::from(player_snap.y),
                player_head,
                false,
            );
            let night_ctx = l2_hot_combat_core::position_context(
                f64::from(bot_snap.x),
                f64::from(bot_snap.y),
                f64::from(player_snap.x),
                f64::from(player_snap.y),
                player_head,
                true,
            );
            let day_chance = l2_hot_combat_core::hit_chance(bot_stats.accur, player_evasion, day_ctx, 0.0);
            let night_chance = l2_hot_combat_core::hit_chance(bot_stats.accur, player_evasion, night_ctx, 0.0);
            assert!(
                (day_chance - night_chance).abs() < 1e-12,
                "C4 has no global night hit penalty: day {day_chance} night {night_chance}"
            );
            let seed = (1u64..100_000)
                .find(|&candidate| {
                    let mut rng = l2_hot_combat_core::CombatRng::new(candidate);
                    let roll = rng.next_f64();
                    roll > 0.85 && roll < day_chance
                })
                .expect("deterministic day-and-night hit seed");
            notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
            state
                .sim
                .living
                .bot_visibility
                .retaliation
                .get_mut(&BOT_ID)
                .unwrap()
                .next_action_ms = 0;
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            let mut out = Vec::new();
            tick_bot_combat(&mut state, &mut out);
            let pkts = packets(&out);
            let atk = pkts
                .iter()
                .find(|p| p.first().copied() == Some(0x05))
                .expect("bot retaliation Attack (0x05)");
            let mut r = PacketReader::new(atk);
            assert_eq!(r.read_d().unwrap(), BOT_ID as i32);
            assert_eq!(r.read_d().unwrap(), PLAYER_ID as i32);
            let damage = r.read_d().unwrap();
            let flags = r.read_c().unwrap();
            let landed = flags & l2_hot_combat_core::HITFLAG_MISS == 0;
            let _ = night;
            (landed, damage)
        };

        let day_guard = crate::game_server::stat_sources::force_game_night_for_test(false);
        let (day_landed, day_damage) = run(false);
        drop(day_guard);
        let (night_landed, night_damage) = {
            let _night_guard = crate::game_server::stat_sources::force_game_night_for_test(true);
            run(true)
        };
        assert!(day_landed && day_damage > 0, "day bot melee lands ({day_landed}, {day_damage})");
        assert!(night_landed && night_damage > 0, "no global night penalty on bot melee ({night_landed}, {night_damage})");
    }

    /// Bot magic critical reads mCritRateMul from the cached view; the same
    /// seed crits with x4 (Wild Magic-shaped) but not at the base rate.
    #[test]
    fn bot_magic_uses_cached_view_mcrit_rate_modifiers() {
        let world = LoadedWorldData::minimal_builtin();
        let mut probe_state = empty_state(&world);
        add_tracked_bot(&mut probe_state, &world, -71338 + 50, 258271, -3104, None);
        let (wit, armed) = {
            let view = &probe_state
                .sim
                .living
                .bot_visibility
                .views
                .get(&BOT_ID)
                .unwrap()
                .view;
            (view.combat.wit, view.combat.weapon_kind.is_armed())
        };
        let base_rate = l2_hot_combat_core::magic_critical_rate(1.0, 0.0, wit, armed);
        let x4_rate = l2_hot_combat_core::magic_critical_rate(4.0, 0.0, wit, armed);
        let seed = (1u64..100_000)
            .find(|&candidate| {
                let mut rng = l2_hot_combat_core::CombatRng::new(candidate);
                let crit = rng.next_f64();
                crit * 1000.0 >= base_rate && crit * 1000.0 < x4_rate
            })
            .expect("deterministic bot magic crit seed");
        let run = |mult: f64| -> (f64, i32) {
            let mut state = empty_state(&world);
            let skill = BotCombatSkill {
                skill_id: 1177,
                level: 1,
                magic: true,
                trait_kind: l2_hot_combat_core::DamageTrait::None,
                power: 5.0,
                magic_level: 0.0,
                level_depend: 1.0,
                rolls_magic: false,
                base_hit_time: 100.0,
                static_hit_time: true,
                base_reuse: 1000.0,
                static_reuse: true,
                mp_cost: 5.0,
                range: 600.0,
            };
            add_tracked_bot(&mut state, &world, -71338 + 50, 258271, -3104, Some(skill));
            let target_m_def = state
                .sessions
                .get(&1)
                .unwrap()
                .actor
                .as_ref()
                .unwrap()
                .combat
                .m_def;
            let (m_atk, wit, armed) = {
                let view = &mut state
                    .sim
                    .living
                    .bot_visibility
                    .views
                    .get_mut(&BOT_ID)
                    .unwrap()
                    .view;
                view.combat.m_crit_rate_mul = mult;
                (
                    view.combat.m_atk,
                    view.combat.wit,
                    view.combat.weapon_kind.is_armed(),
                )
            };
            let rate = l2_hot_combat_core::magic_critical_rate(mult, 0.0, wit, armed);
            notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
            state
                .sim
                .living
                .bot_visibility
                .retaliation
                .get_mut(&BOT_ID)
                .unwrap()
                .next_action_ms = 0;
            let mut out = Vec::new();
            tick_bot_combat(&mut state, &mut out);
            {
                let pending = state
                    .sim
                    .living
                    .bot_visibility
                    .retaliation
                    .get_mut(&BOT_ID)
                    .unwrap()
                    .pending
                    .as_mut()
                    .expect("bot magic pending launch");
                pending.land_at_ms = 0;
            }
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(seed);
            let before = state.hot_world.get_entity(PLAYER_ID as u32).unwrap();
            let before_total = f64::from(before.hp) + f64::from(before.cp);
            let mut out2 = Vec::new();
            tick_bot_combat(&mut state, &mut out2);
            let after = state.hot_world.get_entity(PLAYER_ID as u32).unwrap();
            let dealt = (before_total - (f64::from(after.hp) + f64::from(after.cp))).round() as i32;
            let mut rng = l2_hot_combat_core::CombatRng::new(seed);
            let roll = rng.next_f64();
            let critical = rate > roll * 1000.0;
            assert_eq!(critical, mult > 1.0, "seed crits only under the x4 multiplier");
            let expected = l2_hot_combat_core::js_round(l2_hot_combat_core::calc_magic_damage(
                m_atk,
                5.0,
                target_m_def,
                false,
                false,
                critical,
            ))
            .max(0.0) as i32;
            assert_eq!(dealt, expected, "bot magic crit damage mult={mult} rate={rate}");
            (rate, dealt)
        };
        let (base_rate, plain) = run(1.0);
        let (buff_rate, buffed) = run(4.0);
        assert!((buff_rate - base_rate * 4.0).abs() < 1e-9);
        assert!(buffed > plain * 3, "x4 crit {buffed} vs plain {plain}");
    }

    fn real_world_data() -> Arc<LoadedWorldData> {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut world = LoadedWorldData::load_from_dir(&data_dir).expect("real C4 data");
        // The bot tests stand at the Talking Island starter point, which is a
        // peace zone in the real world data; clear zones so PvP flag/peace
        // refusal does not mask the damage-modifier behavior under test.
        world.zones = l2_world_data::zones::ZoneIndex::default();
        Arc::new(world)
    }

    fn attack_packet_fields(pkts: &[Vec<u8>]) -> Option<(i32, i32, i32, u8)> {
        let pkt = pkts.iter().find(|p| p.first().copied() == Some(0x05))?;
        let mut r = PacketReader::new(pkt);
        assert_eq!(r.opcode(), Some(0x05));
        Some((
            r.read_d().unwrap(),
            r.read_d().unwrap(),
            r.read_d().unwrap(),
            r.read_c().unwrap(),
        ))
    }

    fn actor_hit_damage(pkts: &[Vec<u8>]) -> Option<i32> {
        for pkt in pkts.iter().filter(|p| p.first().copied() == Some(0x64)) {
            let mut r = PacketReader::new(pkt);
            assert_eq!(r.opcode(), Some(0x64));
            let caption = r.read_d().unwrap();
            let count = r.read_d().unwrap();
            if caption != 35 || count < 1 {
                continue;
            }
            let kind = r.read_d().unwrap();
            let value = r.read_d().unwrap();
            if kind == 1 {
                return Some(value);
            }
        }
        None
    }

    fn started_hit_time(pkts: &[Vec<u8>]) -> i32 {
        let pkt = pkts
            .iter()
            .find(|p| p.first().copied() == Some(0x48))
            .expect("SkillStarted (0x48)");
        let mut r = PacketReader::new(pkt);
        assert_eq!(r.opcode(), Some(0x48));
        let _actor = r.read_d().unwrap();
        let _target = r.read_d().unwrap();
        let _skill = r.read_d().unwrap();
        let _level = r.read_d().unwrap();
        r.read_d().unwrap()
    }

    /// Picks a seed whose melee roll order (hit, perfect, block, crit, spread)
    /// lands a non-critical hit and returns the spread roll.
    fn non_crit_melee_seed(crit_rate: f64) -> (u64, f64) {
        (1u64..500_000)
            .find_map(|seed| {
                let mut rng = CombatRng::new(seed);
                let r0 = rng.next_f64();
                let _r1 = rng.next_f64();
                let _r2 = rng.next_f64();
                let r3 = rng.next_f64();
                let r4 = rng.next_f64();
                (r0 < 0.3 && r3 * 1000.0 >= crit_rate).then_some((seed, r4))
            })
            .expect("non-crit melee seed")
    }

    /// Player carrying a PvP SA weapon (6602 Demon Splinter - Focus: pvp* 1.05)
    /// applies the PvP stat to melee and magic hits on a playable bot target.
    #[test]
    fn player_melee_and_magic_pvp_multipliers_apply_to_bots() {
        let world_data = real_world_data();
        let (dir, store) = temp_store("pvp-modifiers");
        let mut state = empty_state(&world_data);
        add_tracked_bot_class(&mut state, &world_data, -71318, 258271, -3104, 0, None);
        let view = player_view_with_items(
            &world_data,
            PLAYER_ID,
            "Tester",
            -71338,
            258271,
            -3104,
            vec![gear_item(6602, 7)],
        );
        assert!(
            (view.combat.damage_modifiers.pvp_phys_dmg_mul - 1.05).abs() < 1e-9,
            "Focus SA pvpPhysDmg: {}",
            view.combat.damage_modifiers.pvp_phys_dmg_mul
        );
        assert!((view.combat.damage_modifiers.pvp_magical_dmg_mul - 1.05).abs() < 1e-9);
        state.sessions.get_mut(&1).unwrap().actor = Some(view);
        let rt = empty_runtime(Arc::clone(&world_data), Arc::clone(&store));
        let stats = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().combat;

        // Normal melee vs a playable bot: modifier is pvpPhysDmg 1.05 (bot has
        // no weapon/element weakness).
        let bot = bot_melee_target(&state, BOT_ID as u32).expect("bot target");
        assert_eq!(bot.shield_rate, 0.0, "test bot has no shield");
        let (seed, spread) = non_crit_melee_seed(stats.crit_rate);
        state.npc_world.rng = CombatRng::new(seed);
        let mut out = Vec::new();
        rt.on_attack_request(&mut state, 1, BOT_ID as i32, true, &mut out);
        let pkts = packets(&out);
        let (src, dst, damage, flags) =
            attack_packet_fields(&pkts).expect("player melee Attack (0x05)");
        assert_eq!((src, dst), (PLAYER_ID as i32, BOT_ID as i32));
        assert_eq!(flags & l2_hot_combat_core::HITFLAG_CRIT, 0);
        let per_hit_p_atk = if stats.weapon_kind.is_dual_hit() {
            stats.p_atk * 0.5
        } else {
            stats.p_atk
        };
        let expected = js_round(calc_melee_damage(
            per_hit_p_atk,
            stats.p_atk_rnd,
            bot.p_def,
            false,
            false,
            0.0,
            1.0,
            0.0,
            spread,
        ) * 1.05) as i32;
        assert_eq!(damage, expected, "player melee vs bot applies pvpPhysDmg 1.05 (per-hit half P.Atk on dual/dualfist)");
        let without_pvp = js_round(calc_melee_damage(
            per_hit_p_atk,
            stats.p_atk_rnd,
            bot.p_def,
            false,
            false,
            0.0,
            1.0,
            0.0,
            spread,
        )) as i32;
        assert_ne!(damage, without_pvp, "1.05 PvP bonus must change the damage");

        // Magic skill vs the same playable bot: pvpMagicalDmg 1.05, still no
        // target elemental weakness (fire trait on a neutral bot).
        {
            let session = state.sessions.get_mut(&1).unwrap();
            // Finish the previous melee swing state so the skill request is not
            // rejected as mid-swing.
            session.combat.reset();
            session.player_approach = None;
            session.known_skills.insert(1181, (1, false));
            session.target_id = Some(BOT_ID as i32);
        }
        let mut out = Vec::new();
        crate::game_server::skills::handle_skill_use_request(
            &world_data,
            &store,
            &mut state,
            1,
            1181,
            true,
            &mut out,
        );
        let pkts = packets(&out);
        let hit_ms = started_hit_time(&pkts);
        let cast = state
            .sessions
            .get(&1)
            .unwrap()
            .combat
            .active_cast
            .clone()
            .expect("Flame Strike cast snapshot");
        assert!(cast.magic_skill);
        let (_, target_m_def, _) =
            bot_skill_defender(&state, BOT_ID as u32).expect("bot skill defender");
        let m_crit_rate = magic_critical_rate(
            1.0,
            0.0,
            stats.wit,
            stats.weapon_kind.is_armed(),
        );
        let seed = (1u64..500_000)
            .find(|&seed| {
                let mut rng = CombatRng::new(seed);
                let r0 = rng.next_f64();
                let _r1 = rng.next_f64();
                let r2 = rng.next_f64();
                r0 < 0.9 && r2 * 1000.0 >= m_crit_rate
            })
            .expect("magic hit seed");
        state.npc_world.rng = CombatRng::new(seed);
        let now = state.wall_clock.now_ms();
        let mut out = Vec::new();
        crate::game_server::combat::tick_combat(
            &world_data,
            &store,
            &mut state,
            now + hit_ms.max(0) as u64 + 50,
            &mut out,
        );
        let pkts = packets(&out);
        let damage = actor_hit_damage(&pkts)
            .unwrap_or_else(|| panic!("actor hit damage expected, got {:?}", pkts.iter().map(|p| p[0]).collect::<Vec<_>>()));
        let raw = calc_magic_damage(stats.m_atk, cast.power, target_m_def, false, false, false);
        assert_eq!(
            damage,
            js_round(raw * 1.05) as i32,
            "player magic vs bot applies pvpMagicalDmg 1.05"
        );
        assert_ne!(
            damage,
            js_round(raw) as i32,
            "1.05 PvP bonus must change the magic damage"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A bot equipped with PvP stats applies them to its melee and magic
    /// retaliation against a playable player target.
    #[test]
    fn bot_melee_and_magic_apply_pvp_multiplier_to_players() {
        // --- Bot melee retaliation vs player: pvpPhysDmg 1.05 ---
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71338 + 20, 258271, -3104, None);
        {
            let cached = state
                .sim
                .living
                .bot_visibility
                .views
                .get_mut(&BOT_ID)
                .expect("bot cached view");
            cached.view.combat.damage_modifiers.pvp_phys_dmg_mul = 1.05;
            cached.view.combat.damage_modifiers.pvp_magical_dmg_mul = 1.05;
            // Raise the cached melee attack so the 1.05x PvP multiplier is
            // observable after integer rounding (the minimal class-0 starter
            // swing is only ~7 damage against the test player).
            cached.view.combat.p_atk = 500.0;
            cached.view.combat.p_atk_rnd = 0.0;
        }
        assert!(state.hot_world.set_vitals(
            PLAYER_ID as u32,
            100_000.0,
            100_000.0,
            200.0,
            200.0,
            0.0,
            0.0
        ));
        let bot_combat = state
            .sim
            .living
            .bot_visibility
            .views
            .get(&BOT_ID)
            .unwrap()
            .view
            .combat;
        let player_combat = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().combat;
        notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .next_action_ms = 0;
        let (seed, spread) = non_crit_melee_seed(bot_combat.crit_rate);
        state.npc_world.rng = CombatRng::new(seed);
        let mut out = Vec::new();
        tick_bot_combat(&mut state, &mut out);
        let pkts = packets(&out);
        let (src, dst, damage, flags) =
            attack_packet_fields(&pkts).expect("bot melee Attack (0x05)");
        assert_eq!((src, dst), (BOT_ID as i32, PLAYER_ID as i32));
        assert_eq!(flags & l2_hot_combat_core::HITFLAG_CRIT, 0);
        let expected = js_round(calc_melee_damage(
            bot_combat.p_atk,
            bot_combat.p_atk_rnd,
            player_combat.p_def,
            false,
            false,
            0.0,
            1.0,
            0.0,
            spread,
        ) * 1.05) as i32;
        assert_eq!(damage, expected, "bot melee vs player applies pvpPhysDmg 1.05");
        let without_pvp = js_round(calc_melee_damage(
            bot_combat.p_atk,
            bot_combat.p_atk_rnd,
            player_combat.p_def,
            false,
            false,
            0.0,
            1.0,
            0.0,
            spread,
        )) as i32;
        assert_ne!(damage, without_pvp);

        // --- Bot magic retaliation vs player: pvpMagicalDmg 1.05 ---
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        let skill = synthetic_magic_skill(200.0, 1000.0, 100.0);
        add_tracked_bot(&mut state, &world, -71338 + 50, 258271, -3104, Some(skill));
        {
            let cached = state
                .sim
                .living
                .bot_visibility
                .views
                .get_mut(&BOT_ID)
                .expect("bot cached view");
            cached.view.combat.damage_modifiers.pvp_magical_dmg_mul = 1.05;
        }
        assert!(state.hot_world.set_vitals(
            PLAYER_ID as u32,
            100_000.0,
            100_000.0,
            200.0,
            200.0,
            0.0,
            0.0
        ));
        let bot_combat = state
            .sim
            .living
            .bot_visibility
            .views
            .get(&BOT_ID)
            .unwrap()
            .view
            .combat;
        let player_combat = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().combat;
        notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .next_action_ms = 0;
        let mut out = Vec::new();
        tick_bot_combat(&mut state, &mut out);
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .pending
            .as_mut()
            .unwrap()
            .land_at_ms = 0;
        let m_crit_rate = magic_critical_rate(
            1.0,
            0.0,
            bot_combat.wit,
            bot_combat.weapon_kind.is_armed(),
        );
        let seed = (1u64..500_000)
            .find(|&seed| {
                let mut rng = CombatRng::new(seed);
                let r0 = rng.next_f64();
                r0 * 1000.0 >= m_crit_rate
            })
            .expect("non-crit magic seed");
        state.npc_world.rng = CombatRng::new(seed);
        let hp_before = state.hot_world.get_entity(PLAYER_ID as u32).unwrap().hp;
        let mut out = Vec::new();
        tick_bot_combat(&mut state, &mut out);
        let hp_after = state.hot_world.get_entity(PLAYER_ID as u32).unwrap().hp;
        let damage = (hp_before - hp_after).round() as i32;
        let raw = calc_magic_damage(bot_combat.m_atk, 200.0, player_combat.m_def, false, false, false);
        assert_eq!(
            damage,
            js_round(raw * 1.05) as i32,
            "bot magic vs player applies pvpMagicalDmg 1.05"
        );
        assert_ne!(damage, js_round(raw) as i32);
    }

    #[test]
    fn bot_relation_changed_emits_directional_clan_war_bits() {
        let world = real_world_data();
        let mut bot = make_test_bot(&world, 0, 0, 0, 0);
        bot.id = 9001;
        bot.clan_id = 200;
        let bots = vec![bot];
        let mut by_id = HashMap::new();
        by_id.insert(9001, 0usize);
        let views = HashMap::new();
        let mut clans = vec![SimClan {
            id: 200,
            name: "EnemyClan".to_string(),
            level: 3,
            leader_id: 9002,
            members: vec![9001, 9002],
            founded_at: 0,
            at_war_with: vec![100],
        }];
        let mut player_clan_wars = HashSet::new();
        let read_rel_aa = |pkt: &[u8]| -> (i32, i32) {
            assert_eq!(pkt[0], 0xce);
            (
                i32::from_le_bytes(pkt[5..9].try_into().unwrap()),
                i32::from_le_bytes(pkt[9..13].try_into().unwrap()),
            )
        };
        // Incoming-only war (bot clan -> viewer clan): no 1-sided/mutual war bit, not auto-attackable.
        let (inc_rel, inc_aa) = read_rel_aa(&relation_changed_from(
            &clans,
            &player_clan_wars,
            &bots,
            &by_id,
            &views,
            100,
            9001,
        ));
        assert_eq!(inc_rel & 0x18000, 0, "incoming-only must not set war bits");
        assert_eq!(inc_aa, 0, "incoming-only must not be auto-attackable");

        // Mutual war (viewer also declared via player_clan_wars): both 0x10000 and 0x08000 set.
        player_clan_wars.insert((100, 200));
        let (mut_rel, mut_aa) = read_rel_aa(&relation_changed_from(
            &clans,
            &player_clan_wars,
            &bots,
            &by_id,
            &views,
            100,
            9001,
        ));
        assert_eq!(mut_rel & 0x18000, 0x18000);
        assert_eq!(mut_aa, 1);

        // Outgoing-only war (viewer -> bot clan only): 0x10000 set, auto-attackable = 1.
        clans[0].at_war_with.clear();
        let (out_rel, out_aa) = read_rel_aa(&relation_changed_from(
            &clans,
            &player_clan_wars,
            &bots,
            &by_id,
            &views,
            100,
            9001,
        ));
        assert_eq!(out_rel & 0x18000, 0x10000);
        assert_eq!(out_aa, 1);
    }

    #[test]
    fn crafting_bot_with_open_craft_shop_advertises_recipe_shop_msg() {
        let world = LoadedWorldData::minimal_builtin();
        let mut bot = make_test_bot(&world, 56, 81820, 148080, -3466);
        bot.activity = "crafting".to_string();
        bot.target_x = 82000;
        bot.target_y = 148200;
        bot.move_started_ms = 0;
        bot.move_ends_ms = 1_000;
        bot.extra_stats.insert(
            "craftShop".to_string(),
            serde_json::json!({ "town": "Giran", "open": true, "title": "OracleCraft" }),
        );
        assert_eq!(bot_store_state(&bot), Some((5, "OracleCraft".to_string())));
        assert_eq!(store_type_for_bot(&bot), 5);
        assert!(!bot_wants_move(&bot), "seated crafter must not walk");
        let pkt = encode_store_msg(bot.id as i32, 5, "OracleCraft");
        assert_eq!(pkt[0], 0xdb, "type-5 craft shop must encode RecipeShopMsg (0xdb)");

        // Negative control: closed craftShop does not advertise or block movement.
        bot.extra_stats.insert(
            "craftShop".to_string(),
            serde_json::json!({ "town": "Giran", "open": false, "title": "Closed" }),
        );
        assert_eq!(bot_store_state(&bot), None);
        assert_eq!(store_type_for_bot(&bot), 0);
        assert!(bot_wants_move(&bot));
        bot.move_ends_ms = 0;
        assert!(!bot_wants_move(&bot), "unapproved leg (move_ends_ms == move_started_ms) must not broadcast");
        bot.activity = "party_companion".to_string();
        assert!(bot_wants_move(&bot), "party_companion stays eligible even without move_ends_ms > move_started_ms");
    }

    #[test]
    fn visible_bot_store_open_refreshes_char_info_and_unchanged_store_does_not() {
        struct DropDir(std::path::PathBuf);
        impl Drop for DropDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        fn extract_opcodes(cmds: &[OutboundCmd]) -> Vec<u8> {
            cmds.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(_, pkt) => {
                        crate::game_server::unframe_body(pkt).ok().and_then(|b| b.first().copied())
                    }
                    _ => None,
                })
                .collect()
        }

        fn decode_char_info_store_type(cmds: &[OutboundCmd]) -> Option<u8> {
            cmds.iter().find_map(|cmd| match cmd {
                OutboundCmd::Send(9, pkt) => {
                    let body = crate::game_server::unframe_body(pkt).ok()?;
                    if body.first().copied() != Some(0x03) {
                        return None;
                    }
                    // CharInfo layout: opcode (1) + x,y,z,heading,actor_id (20) -> name at 21.
                    let mut pos = 21usize;
                    while pos + 1 < body.len() && !(body[pos] == 0 && body[pos + 1] == 0) {
                        pos += 2;
                    }
                    let after_name = pos + 2;
                    let mut tpos = after_name + 156;
                    while tpos + 1 < body.len() && !(body[tpos] == 0 && body[tpos + 1] == 0) {
                        tpos += 2;
                    }
                    let p_off = tpos + 2 + 26;
                    body.get(p_off).copied()
                }
                _ => None,
            })
        }

        let world = LoadedWorldData::minimal_builtin();
        let (dir, store) = temp_store("store-open-charinfo");
        let _dir_guard = DropDir(dir.clone());
        let db_path = dir.join("world.sqlite");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute("INSERT OR IGNORE INTO accounts (username, password) VALUES ('headless-account-vis-open', 'pw')", []).unwrap();
            conn.execute(
                "INSERT INTO characters (id, username, name, level, classId, race, sex, face, hair, hairColor, locX, locY, locZ, hp, maxHp, mp, maxMp, exp, sp)
                 VALUES (?1, 'headless-account-vis-open', 'headless-char-vis-open', 40, 56, 4, 0, 0, 0, 0, 81820, 148080, -3466, 900, 900, 400, 400, 15422851, 0)",
                [BOT_ID],
            )
            .unwrap();
        }
        let player_id = {
            let mut guard = store.lock().unwrap();
            guard.set_world_data(Arc::new(LoadedWorldData::minimal_builtin()));
            guard.ensure_account("headless_1", "pw").unwrap();
            guard
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "Observer".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 5,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    cp: 100.0,
                    max_cp: 100.0,
                    loc_x: 81800,
                    loc_y: 148080,
                    loc_z: -3466,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap()
        };
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, 81820, 148080, -3466, None);
        state.sim.living.bots[0].activity = "idle".to_string();
        state.sim.living.bots[0].merchant_title = None;
        state.sim.living.bots[0].afk_shop = None;
        let _viewer = add_live_player(
            &mut state, &world, player_id.id, 9, "Observer", 81800, 148080, -3466,
        );
        state.sessions.get_mut(&9).unwrap().known_bots.insert(BOT_ID);

        // Initial sync seeds last_store = None.
        let mut out = Vec::new();
        sync_visible_bots(&world, &store, &mut state, 1_000, 2_000.0, &mut out);
        out.clear();

        // Negative control (None -> None): emits neither CharInfo nor PrivateStoreMsg.
        sync_visible_bots(&world, &store, &mut state, 2_000, 2_000.0, &mut out);
        let unchanged_ops = extract_opcodes(&out);
        assert!(
            !unchanged_ops.contains(&0x03) && !unchanged_ops.contains(&0x9c),
            "unchanged store (None -> None) must not emit CharInfo or PrivateStoreMsg, got {unchanged_ops:?}"
        );

        // Positive control (None -> Some(1)): CharInfo (0x03) with privateStoreType=1
        // MUST precede PrivateStoreMsg (0x9c).
        state.sim.living.bots[0].activity = "merchant".to_string();
        state.sim.living.bots[0].merchant_title = Some("LiveOpen".to_string());
        state.sim.living.bots[0].afk_shop = Some(super::super::living_world::AfkBotShop {
            shop_id: 77,
            store_type: 1,
            title: "LiveOpen".to_string(),
            package_sale: false,
            escrow_adena: 0,
            revision: 1,
            lines: vec![crate::persistence::AfkTradeLineRow {
                id: 1,
                shop_id: 77,
                source_object_id: None,
                self_id: 1463,
                name: "Soulshot: D-Grade".to_string(),
                count: 10,
                initial_count: 10,
                price: 15,
                enchant: 0,
                slot: 0,
                stackable: true,
            }],
        });
        sync_visible_bots(&world, &store, &mut state, 3_000, 2_000.0, &mut out);
        let open_ops = extract_opcodes(&out);
        let ci_pos = open_ops.iter().position(|&op| op == 0x03);
        let msg_pos = open_ops.iter().position(|&op| op == 0x9c);
        assert!(
            matches!((ci_pos, msg_pos), (Some(c), Some(m)) if c < m),
            "CharInfo (0x03) must precede PrivateStoreMsg (0x9c), got ops={open_ops:?}"
        );
        assert_eq!(
            decode_char_info_store_type(&out),
            Some(1),
            "opening sell store must refresh CharInfo (0x03) with privateStoreType=1 (ops={open_ops:?})"
        );
        out.clear();

        // Negative control (Some(1) -> Some(1)): unchanged open store emits neither 0x03 nor 0x9c.
        sync_visible_bots(&world, &store, &mut state, 3_500, 2_000.0, &mut out);
        let steady_ops = extract_opcodes(&out);
        assert!(
            !steady_ops.contains(&0x03) && !steady_ops.contains(&0x9c),
            "unchanged open store (Some -> Some) must not re-emit CharInfo or PrivateStoreMsg, got {steady_ops:?}"
        );
        out.clear();

        // Positive control (Some(1) -> Some(3)): clears active_merchant_trade, sends
        // CharInfo (0x03, privateStoreType=3) before PrivateStoreBuyMsg (0xb9).
        state.sessions.get_mut(&9).unwrap().active_merchant_trade =
            Some(crate::game_server::private_store::ActiveMerchantTrade {
                merchant_char_id: BOT_ID,
                revision: 1,
                package_sale: false,
            });
        state.sim.living.bots[0].merchant_title = Some("LiveBuy".to_string());
        if let Some(shop) = state.sim.living.bots[0].afk_shop.as_mut() {
            shop.store_type = 3;
            shop.title = "LiveBuy".to_string();
        }
        sync_visible_bots(&world, &store, &mut state, 4_000, 2_000.0, &mut out);
        assert!(
            state.sessions.get(&9).unwrap().active_merchant_trade.is_none(),
            "store-type switch (1 -> 3) must clear open active_merchant_trade"
        );
        let switch_ops = extract_opcodes(&out);
        let switch_ci = switch_ops.iter().position(|&op| op == 0x03);
        let switch_buy = switch_ops.iter().position(|&op| op == 0xb9);
        assert!(
            matches!((switch_ci, switch_buy), (Some(c), Some(b)) if c < b),
            "CharInfo (0x03) must precede PrivateStoreBuyMsg (0xb9), got ops={switch_ops:?}"
        );
        assert_eq!(
            decode_char_info_store_type(&out),
            Some(3),
            "switching to buy store must refresh CharInfo (0x03) with privateStoreType=3 (ops={switch_ops:?})"
        );
    }

    #[test]
    fn afk_trade_shop_type1_and_type3_advertise_open_and_settle() {
        struct DropDir(std::path::PathBuf);
        impl Drop for DropDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        fn extract_opcodes(cmds: &[OutboundCmd]) -> Vec<u8> {
            cmds.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(_, packet) => {
                        crate::game_server::unframe_body(packet).ok().and_then(|b| b.first().copied())
                    }
                    _ => None,
                })
                .collect()
        }

        let world = LoadedWorldData::minimal_builtin();
        let (dir, store) = temp_store("afk-type1-type3");
        let _dir_guard = DropDir(dir.clone());
        let db_path = dir.join("world.sqlite");
        let _bot_owner_id = {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute("INSERT OR IGNORE INTO accounts (username, password) VALUES ('bot_afk_vis_1', 'pw')", []).unwrap();
            conn.execute(
                "INSERT INTO characters (id, username, name, level, classId, race, sex, face, hair, hairColor, locX, locY, locZ, hp, maxHp, mp, maxMp, exp, sp)
                 VALUES (?1, 'bot_afk_vis_1', 'AfkVisBot', 40, 56, 4, 0, 0, 0, 0, 81220, 147900, -3466, 900, 900, 400, 400, 15422851, 0)",
                [BOT_ID],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO bot_life_state (characterId, accountName, characterName, level, exp, sp, adena, homeRegion, currentRegion, spotId, activity, phase, locX, locY, locZ, hp, maxHp, mp, maxMp, statsJson, updatedAt)
                 VALUES (?1, 'bot_afk_vis_1', 'AfkVisBot', 40, 15422851, 0, 0, 'dwarf', 'Giran', 's', 'merchant', 'hot', 81220, 147900, -3466, 900, 900, 400, 400, '{}', 10000000)",
                [BOT_ID],
            )
            .unwrap();
            BOT_ID
        };
        let player_id = {
            let mut guard = store.lock().unwrap();
            guard.set_world_data(Arc::new(LoadedWorldData::minimal_builtin()));
            guard.ensure_account("headless_1", "pw").unwrap();
            guard
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "Visitor".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 5,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    cp: 100.0,
                    max_cp: 100.0,
                    loc_x: 81200,
                    loc_y: 147900,
                    loc_z: -3466,
                    starter_items: vec![
                        NewItemSpec {
                            self_id: ADENA_ITEM_ID,
                            name: "Adena".to_string(),
                            amount: 50_000,
                            equipped: false,
                            slot: 0,
                            class1: 0,
                            class2: 0,
                        },
                        NewItemSpec {
                            self_id: 1864,
                            name: "Stem".to_string(),
                            amount: 10,
                            equipped: false,
                            slot: 0,
                            class1: 3,
                            class2: 0,
                        },
                    ],
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap()
                .id
        };
        let now = 10_000_000i64;
        let (sell_shop_id, sell_line1_id, sell_line2_id) = {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, 1, 'active', 'AfkSell', 'Giran', 81220, 147900, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'shop', 0)",
                rusqlite::params![BOT_ID, now],
            )
            .unwrap();
            let sid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, sourceObjectId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, 9001, 1865, 'Varnish', 5, 5, 200, 0, 0, 1, ?2, ?2)",
                rusqlite::params![sid, now],
            )
            .unwrap();
            let l1 = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, sourceObjectId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, 9002, 1866, 'Suede', 4, 4, 100, 0, 0, 1, ?2, ?2)",
                rusqlite::params![sid, now],
            )
            .unwrap();
            let l2 = conn.last_insert_rowid();
            (sid, l1, l2)
        };

        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, 81220, 147900, -3466, None);
        let _visitor = add_live_player(
            &mut state, &world, player_id, 9, "Visitor", 81200, 147900, -3466,
        );
        state.sessions.get_mut(&9).unwrap().known_bots.insert(BOT_ID);

        // --- Type 1 (sell store): 0x9c + 0x9b + multi-line atomic buy settlement ---
        {
            let bot = &mut state.sim.living.bots[0];
            bot.activity = "merchant".to_string();
            bot.afk_shop = Some(super::super::living_world::AfkBotShop {
                shop_id: sell_shop_id,
                store_type: 1,
                title: "AfkSell".to_string(),
                package_sale: false,
                escrow_adena: 0,
                revision: 1,
                lines: vec![
                    crate::persistence::AfkTradeLineRow {
                        id: sell_line1_id,
                        shop_id: sell_shop_id,
                        source_object_id: None,
                        self_id: 1865,
                        name: "Varnish".to_string(),
                        count: 5,
                        initial_count: 5,
                        price: 200,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                    crate::persistence::AfkTradeLineRow {
                        id: sell_line2_id,
                        shop_id: sell_shop_id,
                        // Intentionally equals sell_line1_id to verify wire object_id uses unique line.id.
                        source_object_id: Some(sell_line1_id),
                        self_id: 1866,
                        name: "Suede".to_string(),
                        count: 4,
                        initial_count: 4,
                        price: 100,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                ],
            });
        }
        assert_eq!(store_type_for_bot(&state.sim.living.bots[0]), 1);
        let mut out = Vec::new();
        assert!(open_bot_store(&world, &store, &mut state, 9, BOT_ID, &mut out));
        let opcodes = extract_opcodes(&out);
        assert!(opcodes.contains(&0x9c), "sell store must emit 0x9c: {opcodes:?}");
        assert!(opcodes.contains(&0x9b), "sell store must emit 0x9b: {opcodes:?}");
        // Decode 0x9b payload directly so wire object_id uses unique line.id (not colliding source_object_id).
        let wire_obj_ids: Vec<i32> = out
            .iter()
            .find_map(|cmd| match cmd {
                OutboundCmd::Send(_, packet) => {
                    let body = crate::game_server::unframe_body(packet).ok()?;
                    if body.first().copied() != Some(0x9b) || body.len() < 17 {
                        return None;
                    }
                    let count = i32::from_le_bytes(body[13..17].try_into().ok()?) as usize;
                    let mut ids = Vec::with_capacity(count);
                    for i in 0..count {
                        let base = 17 + i * 34;
                        if base + 8 > body.len() {
                            return None;
                        }
                        ids.push(i32::from_le_bytes(body[base + 4..base + 8].try_into().ok()?));
                    }
                    Some(ids)
                }
                _ => None,
            })
            .expect("must decode 0x9b PrivateStoreListSell rows");
        let s1 = sell_line1_id as i32;
        let s2 = sell_line2_id as i32;
        assert_eq!(
            wire_obj_ids,
            vec![s1, s2],
            "0x9b must emit distinct afk_trade_lines.id values, not colliding source_object_id"
        );
        let trade = state.sessions.get(&9).unwrap().active_merchant_trade.unwrap();

        // Negative controls on type-1 sell store: duplicate object_id & wrong price.
        let mut bad_dup = Vec::new();
        on_bot_private_store_buy(
            &world, &store, &mut state, 9, player_id, 100_000.0, BOT_ID, &trade,
            &[wire_obj_ids[0], 1, 200, wire_obj_ids[0], 1, 200], &mut bad_dup,
        );
        assert!(extract_opcodes(&bad_dup).contains(&0x25), "duplicate object_id must be rejected");
        let mut bad_price = Vec::new();
        on_bot_private_store_buy(
            &world, &store, &mut state, 9, player_id, 100_000.0, BOT_ID, &trade,
            &[wire_obj_ids[0], 1, 199], &mut bad_price,
        );
        assert!(extract_opcodes(&bad_price).contains(&0x25), "wrong price must be rejected");

        // Re-open after negative clear and execute valid 2-line buy (total = 2*200 + 3*100 = 700).
        let mut out_reopen = Vec::new();
        assert!(open_bot_store(&world, &store, &mut state, 9, BOT_ID, &mut out_reopen));
        let trade = state.sessions.get(&9).unwrap().active_merchant_trade.unwrap();
        let mut buy_out = Vec::new();
        on_bot_private_store_buy(
            &world, &store, &mut state, 9, player_id, 100_000.0, BOT_ID, &trade,
            &[wire_obj_ids[0], 2, 200, wire_obj_ids[1], 3, 100], &mut buy_out,
        );
        assert!(!extract_opcodes(&buy_out).contains(&0x25), "valid buy must not emit ActionFailed");
        let shop_after_buy = state.sim.living.bots[0].afk_shop.as_ref().unwrap();
        assert_eq!(shop_after_buy.lines[0].count, 3);
        assert_eq!(shop_after_buy.lines[1].count, 1);
        assert_eq!(shop_after_buy.revision, 2, "multi-line buy must bump revision exactly once");
        assert_eq!(state.sim.living.bots[0].adena, 700);
        // Verify SQLite state matches runtime exactly.
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            let (db_rev, db_status): (i64, String) = conn
                .query_row("SELECT revision, status FROM afk_trade_shops WHERE id = ?1", [sell_shop_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            assert_eq!(db_rev, 2, "SQLite revision must match runtime (single +1)");
            assert_eq!(db_status, "active");
            let c1: i64 = conn.query_row("SELECT count FROM afk_trade_lines WHERE id = ?1", [sell_line1_id], |r| r.get(0)).unwrap();
            let c2: i64 = conn.query_row("SELECT count FROM afk_trade_lines WHERE id = ?1", [sell_line2_id], |r| r.get(0)).unwrap();
            assert_eq!((c1, c2), (3, 1));
        }
        let buyer_adena = store
            .lock()
            .unwrap()
            .character_by_id(player_id)
            .unwrap()
            .items
            .iter()
            .filter(|it| it.self_id == ADENA_ITEM_ID)
            .map(|it| it.amount)
            .sum::<i64>();
        assert_eq!(buyer_adena, 49_300);

        // Package-sale negative control (partial buy fails) + positive control (full package succeeds).
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute("UPDATE afk_trade_shops SET packageSale = 1 WHERE id = ?1", [sell_shop_id]).unwrap();
            let shop = state.sim.living.bots[0].afk_shop.as_mut().unwrap();
            shop.package_sale = true;
        }
        let mut out_pkg = Vec::new();
        assert!(open_bot_store(&world, &store, &mut state, 9, BOT_ID, &mut out_pkg));
        let trade_pkg = state.sessions.get(&9).unwrap().active_merchant_trade.unwrap();
        let mut bad_pkg = Vec::new();
        on_bot_private_store_buy(
            &world, &store, &mut state, 9, player_id, 100_000.0, BOT_ID, &trade_pkg,
            &[s1, 1, 200], &mut bad_pkg,
        );
        assert!(extract_opcodes(&bad_pkg).contains(&0x25), "partial package_sale buy must fail");
        let mut out_pkg_ok = Vec::new();
        assert!(open_bot_store(&world, &store, &mut state, 9, BOT_ID, &mut out_pkg_ok));
        let trade_pkg_ok = state.sessions.get(&9).unwrap().active_merchant_trade.unwrap();
        state.sim.living.shop_places.init_town("Giran", &[81220, 147900, -3466]).unwrap();
        state.sim.living.shop_places.occupy(&format!("afk:{BOT_ID}"), "Giran", 81220.0, 147900.0);
        assert_eq!(state.sim.living.shop_places.free_count("Giran"), 0);
        let mut good_pkg = Vec::new();
        on_bot_private_store_buy(
            &world, &store, &mut state, 9, player_id, 100_000.0, BOT_ID, &trade_pkg_ok,
            &[s1, 3, 200, s2, 1, 100], &mut good_pkg,
        );
        assert!(!extract_opcodes(&good_pkg).contains(&0x25), "full package_sale buy must succeed");
        assert_eq!(state.sim.living.shop_places.free_count("Giran"), 1, "filled type-1 shop must release plaza slot");
        assert!(state.sim.living.bots[0].afk_shop.is_none(), "sold-out package shop must clear afk_shop");
        assert_eq!(state.sim.living.bots[0].activity, "resting", "sold-out package shop must transition to resting");
        assert_eq!(bot_store_state(&state.sim.living.bots[0]), None, "sold-out package shop must close");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            let (st_str, closed_at): (String, Option<i64>) = conn
                .query_row("SELECT status, closedAt FROM afk_trade_shops WHERE id = ?1", [sell_shop_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            let act: String = conn
                .query_row("SELECT activity FROM bot_life_state WHERE characterId = ?1", [BOT_ID], |r| r.get(0))
                .unwrap();
            assert_eq!(st_str, "filled");
            assert!(closed_at.is_some());
            assert_eq!(act, "resting");
        }

        // --- Type 3 (buy store): 0xb9 + 0xb8 + atomic sell settlement ---
        let (buy_shop_id, buy_line_id) = {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute("UPDATE afk_trade_shops SET status = 'closed' WHERE id = ?1", [sell_shop_id]).unwrap();
            conn.execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, 3, 'active', 'AfkBuy', 'Giran', 81220, 147900, -3466, 0, '{}', 0, 1000, 1, ?2, ?2, 'shop', 0)",
                rusqlite::params![BOT_ID, now],
            )
            .unwrap();
            let sid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, 1864, 'Stem', 4, 4, 150, 0, 0, 1, ?2, ?2)",
                rusqlite::params![sid, now],
            )
            .unwrap();
            (sid, conn.last_insert_rowid())
        };
        {
            let bot = &mut state.sim.living.bots[0];
            bot.activity = "merchant".to_string();
            bot.adena = 100;
            bot.afk_shop = Some(super::super::living_world::AfkBotShop {
                shop_id: buy_shop_id,
                store_type: 3,
                title: "AfkBuy".to_string(),
                package_sale: false,
                escrow_adena: 1000,
                revision: 1,
                lines: vec![crate::persistence::AfkTradeLineRow {
                    id: buy_line_id,
                    shop_id: buy_shop_id,
                    source_object_id: None,
                    self_id: 1864,
                    name: "Stem".to_string(),
                    count: 4,
                    initial_count: 4,
                    price: 150,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                }],
            });
        }
        assert_eq!(store_type_for_bot(&state.sim.living.bots[0]), 3);
        let mut out_buy = Vec::new();
        assert!(open_bot_store(&world, &store, &mut state, 9, BOT_ID, &mut out_buy));
        let opcodes_buy = extract_opcodes(&out_buy);
        assert!(opcodes_buy.contains(&0xb9), "buy store must emit 0xb9: {opcodes_buy:?}");
        assert!(opcodes_buy.contains(&0xb8), "buy store must emit 0xb8: {opcodes_buy:?}");
        let stem_obj_id = store
            .lock()
            .unwrap()
            .character_by_id(player_id)
            .unwrap()
            .items
            .into_iter()
            .find(|it| it.self_id == 1864)
            .unwrap()
            .id;
        let trade_buy = state.sessions.get(&9).unwrap().active_merchant_trade.unwrap();

        // Negative control: selling more than line quota fails.
        let mut bad_qty = Vec::new();
        on_bot_private_store_sell(
            &world, &store, &mut state, 9, player_id, BOT_ID, &trade_buy,
            &[stem_obj_id as i32, 1864, 5, 150], &mut bad_qty,
        );
        assert!(extract_opcodes(&bad_qty).contains(&0x25), "exceeding buy quota must fail");

        let mut out_buy2 = Vec::new();
        assert!(open_bot_store(&world, &store, &mut state, 9, BOT_ID, &mut out_buy2));
        let trade_buy2 = state.sessions.get(&9).unwrap().active_merchant_trade.unwrap();
        state.sim.living.shop_places.occupy(&format!("afk:{BOT_ID}"), "Giran", 81220.0, 147900.0);
        assert_eq!(state.sim.living.shop_places.free_count("Giran"), 0);
        let mut sell_out = Vec::new();
        on_bot_private_store_sell(
            &world, &store, &mut state, 9, player_id, BOT_ID, &trade_buy2,
            &[stem_obj_id as i32, 1864, 4, 150], &mut sell_out,
        );
        assert!(!extract_opcodes(&sell_out).contains(&0x25), "valid sell must not emit ActionFailed");
        assert_eq!(state.sim.living.shop_places.free_count("Giran"), 1, "filled shop must release plaza slot");
        assert!(state.sim.living.bots[0].afk_shop.is_none(), "filled shop must clear afk_shop");
        assert_eq!(state.sim.living.bots[0].activity, "resting", "filled shop must transition out of merchant");
        assert_eq!(bot_store_state(&state.sim.living.bots[0]), None, "filled shop must close");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            let (db_rev, db_status, db_escrow, closed_at): (i64, String, i64, Option<i64>) = conn
                .query_row(
                    "SELECT revision, status, escrowAdena, closedAt FROM afk_trade_shops WHERE id = ?1",
                    [buy_shop_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .unwrap();
            let act: String = conn
                .query_row("SELECT activity FROM bot_life_state WHERE characterId = ?1", [BOT_ID], |r| r.get(0))
                .unwrap();
            assert_eq!((db_rev, db_status.as_str(), db_escrow), (2, "filled", 400));
            assert!(closed_at.is_some());
            assert_eq!(act, "resting");
        }
        let seller_adena = store
            .lock()
            .unwrap()
            .character_by_id(player_id)
            .unwrap()
            .items
            .iter()
            .filter(|it| it.self_id == ADENA_ITEM_ID)
            .map(|it| it.amount)
            .sum::<i64>();
        assert_eq!(seller_adena, 49_200, "seller Adena must increase by 600 after type-3 buy-store sale");
    }

    #[test]
    fn bot_melee_retaliation_respects_player_shield_def_angle() {
        let world = LoadedWorldData::minimal_builtin();
        let run_behind = |shield_def_angle: f64| -> u8 {
            let mut state = empty_state(&world);
            // Place player at (-71338, 258271) facing +X (head=0) and bot behind at -20 on X.
            add_tracked_bot(&mut state, &world, -71338 - 20, 258271, -3104, None);
            {
                let cached = state.sim.living.bot_visibility.views.get_mut(&BOT_ID).unwrap();
                cached.view.combat.p_atk = 500.0;
                cached.view.combat.p_atk_rnd = 0.0;
            }
            {
                let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
                a.head = 0;
                a.combat.shield_rate = 100.0;
                a.combat.shield_p_def = 200.0;
                a.combat.shield_def_angle = shield_def_angle;
            }
            assert!(state.hot_world.set_vitals(PLAYER_ID as u32, 100_000.0, 100_000.0, 200.0, 200.0, 0.0, 0.0));
            notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut Vec::new());
            state.sim.living.bot_visibility.retaliation.get_mut(&BOT_ID).unwrap().next_action_ms = 0;
            // Find a seed that hits (no miss), does not crit, and succeeds normal shield block (not perfect).
            let seed = (1u64..100_000)
                .find(|&s| {
                    let mut r = CombatRng::new(s);
                    let _hit = r.next_f64();
                    let blk = r.next_f64();
                    let perf = r.next_f64();
                    blk < 0.99 && perf > 0.5
                })
                .expect("block seed");
            state.npc_world.rng = CombatRng::new(seed);
            let mut out = Vec::new();
            tick_bot_combat(&mut state, &mut out);
            let pkts = packets(&out);
            let (_, _, _, flags) = attack_packet_fields(&pkts).expect("bot melee Attack (0x05)");
            flags
        };
        let default_flags = run_behind(l2_hot_combat_core::DEFAULT_SHIELD_DEFENCE_ANGLE);
        assert_eq!(
            default_flags & l2_hot_combat_core::HITFLAG_SHLD,
            0,
            "default 120-degree shield angle must NOT block bot attacking from behind"
        );
        let aegis_flags = run_behind(360.0);
        assert_ne!(
            aegis_flags & l2_hot_combat_core::HITFLAG_SHLD,
            0,
            "Aegis 360-degree shield angle must block bot attacking from behind"
        );
    }

    #[test]
    fn all_89_classes_offensive_skill_selection_obeys_c4_rules() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data");
        let world = LoadedWorldData::load_from_dir(&data_dir)
            .expect("load real C4 world data for 89-class audit");

        let mut all_classes: Vec<u32> = (0..=57).chain(88..=118).collect();
        all_classes.sort_unstable();
        assert_eq!(all_classes.len(), 89, "C4 must cover all 89 player classes");

        let levels = [1, 10, 20, 30, 39, 40, 52, 60, 70, 76, 78];
        let undead_only_ids: &[u32] = &[49, 1028, 1031];
        let seed_combo_ids: &[u32] = &[1288, 1289, 1290, 1291, 1292, 1293, 1294];

        let mut checked_pairs = 0usize;
        for &cid in &all_classes {
            for &level in &levels {
                let mut bot = make_test_bot(&world, cid, 0, 0, 0);
                bot.level = level;
                let view = build_bot_view_no_store(&bot, &world);
                let gear = super::super::super::skill_requirements::GearRequirementContext::from_actor(
                    &world,
                    &view.view,
                );
                checked_pairs += 1;

                if let Some(skill) = view.skill {
                    assert!(
                        !undead_only_ids.contains(&skill.skill_id),
                        "class {cid} Lv {level} picked undead-only skill {}",
                        skill.skill_id
                    );
                    assert!(
                        !seed_combo_ids.contains(&skill.skill_id),
                        "class {cid} Lv {level} picked elemental-seed combo skill {}",
                        skill.skill_id
                    );
                    assert_ne!(
                        skill.skill_id, 1148,
                        "class {cid} Lv {level} picked item-consuming Death Spike (1148)"
                    );
                    assert!(
                        skill.base_reuse < 3_600_000.0,
                        "class {cid} Lv {level} picked 1-hour-reuse skill {} (reuse={})",
                        skill.skill_id,
                        skill.base_reuse
                    );

                    let def = world.skill_def(skill.skill_id).expect("skill def");
                    let lv_def = def.resolve_level_def(skill.level).expect("level def");
                    assert_eq!(
                        lv_def.item_id, 0,
                        "class {cid} Lv {level} picked item-consuming skill {} (item_id={})",
                        skill.skill_id, lv_def.item_id
                    );
                    let semantic = resolve_rule(
                        skill.skill_id as i32,
                        lv_def.level,
                        &def.name,
                        lv_def.power,
                        f64::from(def.buff),
                        def.spell,
                        f64::from(def.distance),
                    );
                    assert!(
                        !semantic.undead_only,
                        "class {cid} Lv {level} picked undead_only skill {} ({})",
                        skill.skill_id, def.name
                    );
                    assert!(
                        semantic
                            .condition
                            .is_none_or(|c| c.elemental_seeds.is_empty()),
                        "class {cid} Lv {level} picked seed-requiring skill {} ({})",
                        skill.skill_id, def.name
                    );
                    assert!(
                        semantic.item_consume_id.is_none_or(|id| id <= 0.0),
                        "class {cid} Lv {level} picked item_consume skill {} ({})",
                        skill.skill_id, def.name
                    );
                    if !skill.magic
                        && let Some(req) = semantic.requires.as_ref()
                    {
                        if let Some(mask) = req.weapons_allowed
                            && mask != 0
                        {
                            assert_ne!(
                                mask & gear.weapon_mask,
                                0,
                                "class {cid} Lv {level} picked weapon-mismatched skill {} ({}) for weapon_kind={} mask={}",
                                skill.skill_id,
                                def.name,
                                gear.weapon_kind,
                                gear.weapon_mask
                            );
                        }
                        if !req.weapon_kinds.is_empty() {
                            assert!(
                                req.weapon_kinds
                                    .iter()
                                    .any(|wk| wk.eq_ignore_ascii_case(&gear.weapon_kind)),
                                "class {cid} Lv {level} picked weapon_kinds-mismatched skill {} ({}) for weapon_kind={}",
                                skill.skill_id,
                                def.name,
                                gear.weapon_kind
                            );
                        }
                        if req.shield == Some(true) || req.item_kind == Some("shield") {
                            assert!(
                                gear.has_shield,
                                "class {cid} Lv {level} picked shield skill {} ({}) without shield",
                                skill.skill_id, def.name
                            );
                        }
                    }
                }
            }
        }
        assert_eq!(checked_pairs, 89 * levels.len());

        // Exact C4 core spam nuke checks for key mage & healer classes.
        let picked_id = |cid: u32, level: i32| -> u32 {
            let mut bot = make_test_bot(&world, cid, 0, 0, 0);
            bot.level = level;
            build_bot_view_no_store(&bot, &world)
                .skill
                .unwrap_or_else(|| panic!("expected offensive skill for class {cid} Lv {level}"))
                .skill_id
        };
        assert_eq!(picked_id(39, 39), 1178, "Dark Wizard Lv39 -> Twister (1178)");
        assert_eq!(picked_id(26, 39), 1175, "Elven Wizard Lv39 -> Aqua Swirl (1175)");
        assert_eq!(picked_id(11, 39), 1220, "Human Wizard Lv39 -> Blaze (1220)");
        assert_eq!(picked_id(15, 39), 1177, "Cleric Lv39 -> Wind Strike (1177)");
        assert_eq!(picked_id(29, 39), 1177, "Elven Oracle Lv39 -> Wind Strike (1177)");
        assert_eq!(picked_id(42, 39), 1177, "Shillien Oracle Lv39 -> Wind Strike (1177)");
        for lv in [52, 60, 70, 76, 78] {
            assert_eq!(picked_id(40, lv), 1239, "Spellhowler Lv{lv} -> Hurricane (1239)");
            assert_eq!(picked_id(27, lv), 1235, "Spellsinger Lv{lv} -> Hydro Blast (1235)");
            assert_eq!(picked_id(12, lv), 1230, "Sorcerer Lv{lv} -> Prominence (1230)");
            assert_eq!(picked_id(13, lv), 1234, "Necromancer Lv{lv} -> Vampiric Claw (1234)");
            assert_eq!(picked_id(16, lv), 1177, "Bishop Lv{lv} -> Wind Strike (1177)");
            assert_eq!(picked_id(30, lv), 1177, "Elven Elder Lv{lv} -> Wind Strike (1177)");
            assert_eq!(picked_id(43, lv), 1177, "Shillien Elder Lv{lv} -> Wind Strike (1177)");
        }
        // 3rd-prof archmages/mystic muses/storm screamers must NOT pick 60s Vortex or 1h combos.
        assert_eq!(picked_id(94, 78), 1230, "Archmage Lv78 -> Prominence (1230)");
        assert_eq!(picked_id(103, 78), 1235, "Mystic Muse Lv78 -> Hydro Blast (1235)");
        assert_eq!(picked_id(110, 78), 1239, "Storm Screamer Lv78 -> Hurricane (1239)");

        // Positive control: persisted DB illegal/long-CD skills must be rejected/outranked.
        let mut dw = make_test_bot(&world, 39, 0, 0, 0);
        dw.level = 39;
        let dw_view = build_bot_view_from(
            &dw,
            &world,
            None,
            &[(1031, 8, false), (1266, 3, false), (1288, 1, false), (1148, 13, false)],
        );
        assert_eq!(
            dw_view.skill.map(|s| s.skill_id),
            Some(1178),
            "persisted undead/long-CD/seed/reagent skills must not override Twister"
        );

        // Positive control: weapon mismatch rejects Stun Attack (100, blunt-only) when holding a Sword.
        let sword_gear = super::super::super::skill_requirements::GearRequirementContext {
            weapon_mask: l2_skills_core::weapon_mask::compute_weapon_mask("Weapon.Sword", Some(7), false),
            weapon_kind: "Weapon.Sword".to_string(),
            has_shield: false,
        };
        let blunt_gear = super::super::super::skill_requirements::GearRequirementContext {
            weapon_mask: l2_skills_core::weapon_mask::compute_weapon_mask("Weapon.Blunt", Some(7), false),
            weapon_kind: "Weapon.Blunt".to_string(),
            has_shield: false,
        };
        assert!(
            offensive_skill_from(&world, 100, 15, Some(&sword_gear)).is_none(),
            "Stun Attack (100) must be rejected when holding a Sword"
        );
        assert!(
            offensive_skill_from(&world, 100, 15, Some(&blunt_gear)).is_some(),
            "Stun Attack (100) must be allowed when holding a Blunt"
        );
    }

    #[test]
    fn support_skill_from_routes_hybrids_and_rejects_conditional_or_self_heals() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let world = &runtime.world_data;

        // Positive controls: standard single-target heal (1011) and buff (1068).
        let heal = support_skill_from(world, 1011, 1).expect("Heal (1011)");
        assert_eq!(heal.0, SupportSkillKind::Heal, "Heal (1011) must be routed into heals");
        let might = support_skill_from(world, 1068, 1).expect("Might (1068)");
        assert_eq!(might.0, SupportSkillKind::Buff, "Might (1068) must be routed into buffs");

        // Hybrid `healPercent` + `buff` party skill (no reagent) must land in buffs, not heals.
        let boa = support_skill_from(world, 1311, 1).expect("Body of Avatar (1311)");
        assert_eq!(
            boa.0,
            SupportSkillKind::Buff,
            "Body of Avatar (1311) must route to buffs, not heals"
        );
        // Chant of Victory (1363) consumes 40x Spirit Ore (3031), so bots without
        // reagent tracking reject it cleanly; confirm its rule itself classifies as buff.
        assert!(
            support_skill_from(world, 1363, 1).is_none(),
            "reagent-gated Chant of Victory (1363, 40x Spirit Ore 3031) must be excluded"
        );
        let cov_def = world.skill_def(1363).expect("1363 def");
        let cov_lv = cov_def.resolve_level_def(1).expect("1363 lv1");
        let cov_sem = resolve_rule(
            1363,
            cov_lv.level,
            &cov_def.name,
            cov_lv.power,
            f64::from(cov_def.buff),
            cov_def.spell,
            f64::from(cov_def.distance),
        );
        assert!(
            l2_bot_party_core::support_revival::support_plan_is_support_skill(
                cov_def.passive,
                Some(cov_sem.skill_type.as_str()),
                cov_sem.hp_consume.unwrap_or(0.0),
                cov_sem.effect_type.as_deref(),
                cov_sem.effect.as_deref(),
                Some(cov_sem.target.as_str()),
                &[],
            ),
            "1363 semantic rule must classify as buff ahead of healPercent"
        );

        // Negative controls: conditional Benediction (1271) and self-only heals (45, 58, 1216).
        assert!(
            support_skill_from(world, 1271, 1).is_none(),
            "conditional Benediction (1271) must be rejected"
        );
        for self_heal_id in [45, 58, 1216] {
            assert!(
                support_skill_from(world, self_heal_id, 1).is_none(),
                "self-only heal ({self_heal_id}) must be rejected from party support"
            );
        }
    }

    #[test]
    fn refresh_bot_clan_view_invalidates_nonzero_and_clears_zero() {
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71338 + 20, 258271, -3104, None);
        let bot_id = BOT_ID;
        state.sim.living.bots[0].clan_id = 200;
        let cached = {
            let v = state
                .sim
                .living
                .bot_visibility
                .views
                .get_mut(&bot_id)
                .expect("tracked bot view");
            v.view.clan_id = 200;
            v.view.clan_crest_id = 42;
            v.view.clan_large_crest_id = 43;
            v.view.clan_ally_id = 77;
            v.view.clan_ally_crest_id = 88;
            v.clone()
        };

        let mut out = Vec::new();
        // Joining/switching to a non-zero clan invalidates the cached view instead of
        // patching clan_id while retaining stale crest/ally ids.
        refresh_bot_clan_view(&mut state, bot_id, 300, &mut out);
        assert_eq!(state.sim.living.bots[0].clan_id, 300);
        assert!(
            !state.sim.living.bot_visibility.views.contains_key(&bot_id),
            "non-zero clan update must invalidate cached view so sync_visible_bots rebuilds crests"
        );
        assert!(
            out.is_empty(),
            "must not broadcast stale CharInfo before rebuild"
        );

        // Clearing to clan_id == 0 wipes all clan/ally crest fields in place.
        state.sim.living.bot_visibility.views.insert(bot_id, cached);
        refresh_bot_clan_view(&mut state, bot_id, 0, &mut out);
        assert_eq!(state.sim.living.bots[0].clan_id, 0);
        let v = state
            .sim
            .living
            .bot_visibility
            .views
            .get(&bot_id)
            .expect("clan_id=0 keeps cached view");
        assert_eq!(
            (
                v.view.clan_id,
                v.view.clan_crest_id,
                v.view.clan_large_crest_id,
                v.view.clan_ally_id,
                v.view.clan_ally_crest_id,
            ),
            (0, 0, 0, 0, 0)
        );
    }

    fn decode_char_info_wire(pkt: &[u8]) -> (i32, i32, i32, i32, i32, i32, f64, u8, u8) {
        let mut r = PacketReader::new(pkt);
        let x = r.read_d().expect("ci x");
        let y = r.read_d().expect("ci y");
        let z = r.read_d().expect("ci z");
        let _boat = r.read_d().expect("ci boat");
        let actor_id = r.read_d().expect("ci actor_id");
        let _name = r.read_s().expect("ci name");
        let _race = r.read_d().expect("ci race");
        let _sex = r.read_d().expect("ci sex");
        let _class_id = r.read_d().expect("ci class_id");
        for _ in 0..17 {
            let _ = r.read_d().expect("ci paperdoll/stats");
        }
        let base_run = r.read_d().expect("ci run");
        let base_walk = r.read_d().expect("ci walk");
        for _ in 0..6 {
            let _ = r.read_d().expect("ci extra speeds");
        }
        let move_mult = r.read_f().expect("ci move_mult");
        for _ in 0..3 {
            let _ = r.read_f().expect("ci floats");
        }
        for _ in 0..3 {
            let _ = r.read_d().expect("ci appearance");
        }
        let _title = r.read_s().expect("ci title");
        for _ in 0..5 {
            let _ = r.read_d().expect("ci clan/pad");
        }
        let standing = r.read_c().expect("ci standing");
        let running = r.read_c().expect("ci running");
        (actor_id, x, y, z, base_run, base_walk, move_mult, standing, running)
    }

    fn decode_move_wire(pkt: &[u8]) -> (i32, (i32, i32, i32), (i32, i32, i32)) {
        assert!(pkt.len() >= 29, "MoveToLocation (0x01) must carry at least 29 bytes, got {}", pkt.len());
        assert_eq!(pkt[0], 0x01);
        let obj_id = i32::from_le_bytes(pkt[1..5].try_into().unwrap());
        let dst_x = i32::from_le_bytes(pkt[5..9].try_into().unwrap());
        let dst_y = i32::from_le_bytes(pkt[9..13].try_into().unwrap());
        let dst_z = i32::from_le_bytes(pkt[13..17].try_into().unwrap());
        let orig_x = i32::from_le_bytes(pkt[17..21].try_into().unwrap());
        let orig_y = i32::from_le_bytes(pkt[21..25].try_into().unwrap());
        let orig_z = i32::from_le_bytes(pkt[25..29].try_into().unwrap());
        (obj_id, (dst_x, dst_y, dst_z), (orig_x, orig_y, orig_z))
    }

    #[derive(Clone, Copy)]
    struct ClientBotModel {
        x: f64,
        y: f64,
        z: f64,
        dst: Option<(f64, f64, f64)>,
        eff_speed: f64,
        last_ms: u64,
    }

    impl ClientBotModel {
        fn advance_to(&mut self, now_ms: u64) {
            if now_ms <= self.last_ms {
                return;
            }
            let dt = (now_ms - self.last_ms) as f64 / 1_000.0;
            self.last_ms = now_ms;
            if let Some((tx, ty, tz)) = self.dst {
                let dx = tx - self.x;
                let dy = ty - self.y;
                let dist = dx.hypot(dy);
                let step = self.eff_speed * dt;
                if dist <= step || dist < 1e-6 {
                    self.x = tx;
                    self.y = ty;
                    self.z = tz;
                    self.dst = None;
                } else {
                    let t = step / dist;
                    self.x += dx * t;
                    self.y += dy * t;
                    self.z += (tz - self.z) * t;
                }
            }
        }
    }

    fn run_bot_movement_trace_common(
        world: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        class_id: u32,
        race: i32,
        bx: i32,
        by: i32,
        bz: i32,
        activity: &str,
    ) -> (WorldState, ClientBotModel) {
        let mut state = empty_state(world);
        state.sim.manual_now_ms = Some(1_000);
        state.sim.epoch_origin_ms = 1_000_000;
        let _ = state
            .hot_world
            .set_position(PLAYER_ID as u32, bx as f32, (by + 120) as f32, bz as f32);
        state.aoi_grid.upsert(PLAYER_ID as u32, f64::from(bx), f64::from(by + 120));
        let mut bot = make_test_bot(world, class_id, bx, by, bz);
        bot.race = race;
        bot.activity = activity.to_string();
        bot.phase = "hot".to_string();
        bot.next_resolve_ms = i64::MAX;
        bot.next_ambient_move_ms = i64::MAX;
        state.sim.living.initialized = true;
        state.sim.living.next_wave_ms = i64::MAX;
        state.sim.living.next_persist_ms = i64::MAX;
        state.sim.living.next_party_ms = i64::MAX;
        state.sim.living.next_clan_review_ms = i64::MAX;
        state.sim.living.next_raid_review_ms = i64::MAX;
        state.sim.living.next_siege_tick_ms = i64::MAX;
        state.sim.living.next_market_ms = i64::MAX;
        state.sim.living.bots.push(bot);
        state.sim.living.by_id.insert(BOT_ID, 0);

        let mut init_out = Vec::new();
        let init_epoch = state.epoch_now_ms() as u64;
        sync_visible_bots(world, store, &mut state, init_epoch, 3200.0, &mut init_out);
        crate::game_server::aoi::refresh_all_aoi(&mut state, 3200.0, true, &mut init_out);
        let init_pkts = packets(&init_out);
        let ci_pkts: Vec<&Vec<u8>> = init_pkts
            .iter()
            .filter(|p| p.first().copied() == Some(0x03))
            .collect();
        assert_eq!(ci_pkts.len(), 1, "expected exactly 1 CharInfo on arrival");
        let (actor_id, cx, cy, cz, base_run, base_walk, move_mult, standing, running) =
            decode_char_info_wire(ci_pkts[0]);
        assert_eq!(actor_id, BOT_ID as i32);
        assert_eq!((cx, cy, cz), (bx, by, bz));
        assert_eq!(standing, 1);
        assert_eq!(running, 1);
        let eff_speed = f64::from(base_run) * move_mult;
        println!(
            "[DIAG] arrival CharInfo class={class_id} pos=({cx},{cy},{cz}) base_run={base_run} base_walk={base_walk} move_mult={move_mult:.4} eff_speed={eff_speed:.2} running={running}"
        );
        let client = ClientBotModel {
            x: f64::from(cx),
            y: f64::from(cy),
            z: f64::from(cz),
            dst: None,
            eff_speed,
            last_ms: state.now_ms(),
        };
        (state, client)
    }

    struct RemoveDirOnDrop(std::path::PathBuf);

    impl Drop for RemoveDirOnDrop {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn bot_movement_snapping_packet_trace_diag() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let (dir, store) = temp_store("wave14_move_diag");
        let _dir_guard = RemoveDirOnDrop(dir);
        let mut failures: Vec<String> = Vec::new();

        // Scenario A: Hot PvE bot (Elven Fighter, class 18, base_run=125) approaching a mob
        // 700u east in a non-peace zone while the mob drifts slightly east (+8u every 200ms after t=1200ms).
        {
            let (bx, by, bz) = (120_000, 120_000, -3_000);
            assert!(
                !world.zones.is_in_peace_zone(f64::from(bx), f64::from(by), Some(bz)),
                "Scenario A must be outside peace zone"
            );
            let (mut state, mut client) =
                run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, "hunting");
            let monster_tmpl = world
                .npc_templates
                .values()
                .find(|t| {
                    t.kind == "Monster"
                        && t.level >= 1
                        && t.level <= 8
                        && t.is_attackable()
                        && t.is_killable()
                        && !t.raid_boss
                        && !l2_hot_world_core::aggro_rules::is_town_guard(&t.kind, &t.name, None)
                })
                .cloned()
                .expect("real Lv1-8 monster template");
            println!(
                "[DIAG][A] spawned mob={} lv={} at ({},{},{})",
                monster_tmpl.name, monster_tmpl.level, bx + 700, by, bz
            );
            let mob_id = 1_000_991u32;
            let initial_mob_x = (bx + 700) as f32;
            let mut mob_x = initial_mob_x;
            state.npc_world.npcs.insert(
                mob_id,
                crate::game_server::npc_world::NpcInstance {
                    id: mob_id,
                    template: monster_tmpl,
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    state_attack: false,
                    show_summon_animation: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: mob_x as i32,
                    home_y: by,
                    home_z: bz,
                },
            );
            let _ = state.hot_world.upsert_entity(EntitySpec {
                entity_id: mob_id,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: 5000.0,
                max_hp: 5000.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: mob_x,
                y: by as f32,
                z: bz as f32,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
            state.aoi_grid.upsert(mob_id, f64::from(mob_x), f64::from(by));

            let mut char_info_resends = 0usize;
            let mut move_count = 0usize;
            let mut mid_stride_stops = 0usize;
            let mut max_snap = 0.0f64;
            let mut last_sync_ms = state.now_ms();
            // Run Scenario A for 6s so we capture the initial approach, 1 Hz sync StopMove,
            // and subsequent snap/spam when the mob shifts slightly.
            for step in 1..=120u64 {
                let now = 1_000 + step * 50;
                state.sim.manual_now_ms = Some(now);
                if now >= 2_200 && now % 200 == 0 {
                    mob_x += 8.0;
                    let _ = state.hot_world.set_position(mob_id, mob_x, by as f32, bz as f32);
                    state.aoi_grid.upsert(mob_id, f64::from(mob_x), f64::from(by));
                }
                let mut out = Vec::new();
                tick_bot_combat_with_stats(&world, &store, &mut state, &mut out);
                if now - last_sync_ms >= 1_000 {
                    last_sync_ms = now;
                    let sync_epoch = state.epoch_now_ms() as u64;
                    sync_visible_bots(
                        &world,
                        &store,
                        &mut state,
                        sync_epoch,
                        3200.0,
                        &mut out,
                    );
                }
                client.advance_to(now);
                let srv = (state.sim.living.bots[0].loc_x, state.sim.living.bots[0].loc_y);
                for pkt in packets(&out) {
                    match pkt.first().copied() {
                        Some(0x03) => {
                            let (id, ..) = decode_char_info_wire(&pkt);
                            if id == BOT_ID as i32 {
                                char_info_resends += 1;
                            }
                        }
                        Some(0x01) => {
                            let (id, dst, orig) = decode_move_wire(&pkt);
                            if id != BOT_ID as i32 {
                                continue;
                            }
                            move_count += 1;
                            let snap = (f64::from(orig.0) - client.x).hypot(f64::from(orig.1) - client.y);
                            max_snap = max_snap.max(snap);
                            println!(
                                "[DIAG][A] t={now}ms MoveToLocation orig={orig:?} dst={dst:?} client=({:.1},{:.1}) srv={srv:?} snap={snap:.1}",
                                client.x, client.y
                            );
                            client.x = f64::from(orig.0);
                            client.y = f64::from(orig.1);
                            client.z = f64::from(orig.2);
                            client.dst = Some((f64::from(dst.0), f64::from(dst.1), f64::from(dst.2)));
                        }
                        Some(0x47) => {
                            let mut r = PacketReader::new(&pkt);
                            let id = r.read_d().unwrap();
                            if id != BOT_ID as i32 {
                                continue;
                            }
                            let sx = r.read_d().unwrap();
                            let sy = r.read_d().unwrap();
                            let sz = r.read_d().unwrap();
                            let rem_to_mob = (f64::from(mob_x) - f64::from(sx)).hypot(f64::from(by - sy));
                            let snap = (f64::from(sx) - client.x).hypot(f64::from(sy) - client.y);
                            max_snap = max_snap.max(snap);
                            if rem_to_mob > 120.0 {
                                mid_stride_stops += 1;
                            }
                            println!(
                                "[DIAG][A] t={now}ms StopMove ({sx},{sy},{sz}) rem_to_mob={rem_to_mob:.1} client=({:.1},{:.1}) srv={srv:?} snap={snap:.1}",
                                client.x, client.y
                            );
                            client.x = f64::from(sx);
                            client.y = f64::from(sy);
                            client.z = f64::from(sz);
                            client.dst = None;
                        }
                        _ => {}
                    }
                }
            }
            let start_dist = (f64::from(initial_mob_x) - f64::from(bx)).hypot(0.0);
            let end_bot_x = state.sim.living.bots[0].loc_x;
            let end_bot_y = state.sim.living.bots[0].loc_y;
            let end_dist = (f64::from(mob_x) - f64::from(end_bot_x)).hypot(f64::from(by - end_bot_y));
            println!(
                "[DIAG][A] SUMMARY char_info_resends={char_info_resends} move_count={move_count} mid_stride_stops={mid_stride_stops} max_snap={max_snap:.1} start_dist={start_dist:.1} end_dist={end_dist:.1} bot_dx={}",
                end_bot_x - bx
            );
            if char_info_resends > 0 {
                failures.push(format!("A: CharInfo resent {char_info_resends} times"));
            }
            if mid_stride_stops > 0 {
                failures.push(format!("A: {mid_stride_stops} bogus mid-stride StopMove packets"));
            }
            if max_snap > 10.0 {
                failures.push(format!("A: max_snap={max_snap:.1} > 10u"));
            }
            // Over 6s the mob shifts +200u east; with a 32u retarget threshold that is
            // 1 initial MoveToLocation + ~6 retargets (prove both initial movement and
            // mid-stride retargeting happened while capping spam at <= 8).
            if !(2..=8).contains(&move_count) {
                failures.push(format!(
                    "A: expected 2 <= move_count <= 8 (initial + retargets), got {move_count}"
                ));
            }
            if end_bot_x <= bx + 400 || end_dist >= start_dist - 300.0 {
                failures.push(format!(
                    "A: bot did not close distance to drifting mob (bot_dx={}, start_dist={start_dist:.1}, end_dist={end_dist:.1})",
                    end_bot_x - bx
                ));
            }
        }

        // Scenario B: Party companion (Elven Fighter, class 18, base_run=125) following a moving player.
        {
            let (bx, by, bz) = (120_000, 120_000, -3_000);
            let (mut state, mut client) =
                run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, "hunting");
            state.sessions.get_mut(&1).unwrap().known_bots.insert(BOT_ID);
            let epoch_now = state.epoch_now_ms();
            crate::game_server::bots::activate_party_companion(&mut state.sim.living, BOT_ID, epoch_now);
            let pid = state
                .sim
                .parties
                .insert_test_party(PLAYER_ID, 0, &[(PLAYER_ID, "Tester"), (BOT_ID, "TestBot")]);
            state.sim.living.bots[0].party_id = Some(pid.to_string());
            let mut px = (bx + 260) as f32;
            let _ = state.hot_world.set_position(PLAYER_ID as u32, px, by as f32, bz as f32);
            state.aoi_grid.upsert(PLAYER_ID as u32, f64::from(px), f64::from(by));

            let mut first_move_delay_ms: Option<u64> = None;
            let mut max_snap = 0.0f64;
            let mut move_count = 0usize;
            let mut last_sync_ms = state.now_ms();
            let t0 = state.now_ms();
            for step in 1..=50u64 {
                let now = t0 + step * 50;
                state.sim.manual_now_ms = Some(now);
                px += 6.25; // 125 u/s
                let _ = state.hot_world.set_position(PLAYER_ID as u32, px, by as f32, bz as f32);
                state.aoi_grid.upsert(PLAYER_ID as u32, f64::from(px), f64::from(by));
                let mut out = Vec::new();
                crate::game_server::party::tick_party(&mut state, now, &mut out);
                if now - last_sync_ms >= 1_000 {
                    last_sync_ms = now;
                    let sync_epoch = state.epoch_now_ms() as u64;
                    sync_visible_bots(
                        &world,
                        &store,
                        &mut state,
                        sync_epoch,
                        3200.0,
                        &mut out,
                    );
                }
                client.advance_to(now);
                let srv = (state.sim.living.bots[0].loc_x, state.sim.living.bots[0].loc_y);
                for pkt in packets(&out) {
                    match pkt.first().copied() {
                        Some(0x01) => {
                            let (id, dst, orig) = decode_move_wire(&pkt);
                            if id != BOT_ID as i32 {
                                continue;
                            }
                            if first_move_delay_ms.is_none() {
                                first_move_delay_ms = Some(now - t0);
                            }
                            move_count += 1;
                            let snap = (f64::from(orig.0) - client.x).hypot(f64::from(orig.1) - client.y);
                            max_snap = max_snap.max(snap);
                            println!(
                                "[DIAG][B] t={now}ms MoveToLocation orig={orig:?} dst={dst:?} player=({px:.0},{by}) client=({:.1},{:.1}) srv={srv:?} snap={snap:.1}",
                                client.x, client.y
                            );
                            client.x = f64::from(orig.0);
                            client.y = f64::from(orig.1);
                            client.z = f64::from(orig.2);
                            client.dst = Some((f64::from(dst.0), f64::from(dst.1), f64::from(dst.2)));
                        }
                        Some(0x47) => {
                            let mut r = PacketReader::new(&pkt);
                            if r.read_d().unwrap() != BOT_ID as i32 {
                                continue;
                            }
                            let sx = r.read_d().unwrap();
                            let sy = r.read_d().unwrap();
                            let sz = r.read_d().unwrap();
                            let snap = (f64::from(sx) - client.x).hypot(f64::from(sy) - client.y);
                            max_snap = max_snap.max(snap);
                            println!(
                                "[DIAG][B] t={now}ms StopMove ({sx},{sy},{sz}) client=({:.1},{:.1}) srv={srv:?} snap={snap:.1}",
                                client.x, client.y
                            );
                            client.x = f64::from(sx);
                            client.y = f64::from(sy);
                            client.z = f64::from(sz);
                            client.dst = None;
                        }
                        _ => {}
                    }
                }
            }
            println!(
                "[DIAG][B] SUMMARY first_move_delay_ms={first_move_delay_ms:?} move_count={move_count} max_snap={max_snap:.1}"
            );
            if first_move_delay_ms.unwrap_or(u64::MAX) > 150 {
                failures.push(format!("B: first MoveToLocation delayed {first_move_delay_ms:?}ms > 150ms"));
            }
            if max_snap > 10.0 {
                failures.push(format!("B: max_snap={max_snap:.1} > 10u"));
            }
        }

        // Scenario C: Hot living-world road bot speed parity (Elven Fighter run_speed=125,
        // plus short 80u leg and buffed 160 u/s leg).
        for (label, class_id, race, dist_x) in [
            ("ef_600", 18u32, 1i32, 600i32),
            ("hf_600", 0u32, 0i32, 600i32),
            ("ef_80_short", 18u32, 1i32, 80i32),
        ] {
            let (bx, by, bz) = (120_000, 120_000, -3_000);
            let (mut state, mut client) =
                run_bot_movement_trace_common(&world, &store, class_id, race, bx, by, bz, "idle");
            {
                let bot = &mut state.sim.living.bots[0];
                bot.target_x = bx + dist_x;
                bot.target_y = by;
                bot.target_z = bz;
            }
            let cfg = state.sim.config.clone();
            let t0 = state.epoch_now_ms();
            let players = vec![(PLAYER_ID, f64::from(bx), f64::from(by + 120))];
            let mut empty_sieges = Vec::new();
            let mut empty_cleared = Vec::new();
            let mut empty_wars = std::collections::HashSet::new();
            state.sim.living.tick_with_sieges(
                &world,
                &cfg,
                &store,
                t0,
                &players,
                &mut empty_sieges,
                &mut empty_cleared,
                &[],
                &mut empty_wars,
            );
            let leg_ms = state.sim.living.bots[0].move_ends_ms - state.sim.living.bots[0].move_started_ms;
            let srv_speed = f64::from(dist_x) / (leg_ms.max(1) as f64 / 1_000.0);
            let ratio = srv_speed / client.eff_speed;
            let expected_ms = f64::from(dist_x) / client.eff_speed * 1_000.0;
            let drift_at_end = (client.eff_speed - srv_speed).abs() * (expected_ms / 1_000.0);
            let mut out = Vec::new();
            sync_visible_bots(&world, &store, &mut state, t0 as u64, 3200.0, &mut out);
            client.dst = Some((f64::from(bx + dist_x), f64::from(by), f64::from(bz)));
            println!(
                "[DIAG][C:{label}] dist={dist_x} leg_ms={leg_ms} expected_ms={expected_ms:.0} srv_speed={srv_speed:.2} client_eff_speed={:.2} ratio={ratio:.3} end_drift={drift_at_end:.1}u",
                client.eff_speed
            );
            if (ratio - 1.0).abs() > 0.03 {
                failures.push(format!("C:{label}: speed mismatch srv={srv_speed:.2} client={:.2} ratio={ratio:.3}", client.eff_speed));
            }
        }

        // Scenario D: Late needs_geo_snap while bot is already tracked must emit
        // TeleportToLocation (0x28) and clear any active PvE last_move_target.
        {
            let (bx, by, bz) = (120_000, 120_000, -3_000);
            let (mut state, _) =
                run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, "hunting");
            {
                let mut pve = super::super::hot_bot_combat::BotPveState::default();
                pve.target_npc_id = Some(1_000_991);
                pve.set_test_last_move_target(Some((bx + 300, by, bz)));
                pve.set_test_route(vec![(bx + 150, by, bz), (bx + 300, by, bz)], 1);
                state.sim.living.bot_visibility.pve.insert(BOT_ID, pve);
                state.sim.living.bot_visibility.set_tracked_pos_and_target(
                    BOT_ID,
                    (bx, by, bz),
                    Some((bx + 300, by, bz)),
                    0,
                );
                let bot = &mut state.sim.living.bots[0];
                bot.loc_x = bx + 160;
                bot.loc_y = by;
                bot.loc_z = bz + 24;
                bot.target_x = bx + 160;
                bot.target_y = by;
                bot.target_z = bz + 24;
                bot.geo_snap_epoch = bot.geo_snap_epoch.wrapping_add(1);
            }
            let mut out = Vec::new();
            let snap_epoch = state.epoch_now_ms() as u64;
            sync_visible_bots(
                &world,
                &store,
                &mut state,
                snap_epoch,
                3200.0,
                &mut out,
            );
            let out_pkts = packets(&out);
            let tp_pkts: Vec<&Vec<u8>> = out_pkts
                .iter()
                .filter(|p| p.first().copied() == Some(0x28))
                .collect();
            let expected_tp = (BOT_ID as i32, bx + 160, by, bz + 24, 0);
            let tp_decoded = if tp_pkts.len() == 1 {
                let mut r = PacketReader::new(tp_pkts[0]);
                let fields = (
                    r.read_d().unwrap(),
                    r.read_d().unwrap(),
                    r.read_d().unwrap(),
                    r.read_d().unwrap(),
                    r.read_d().unwrap(),
                );
                let wire_ok = tp_pkts[0].len() == 32
                    && r.remaining() == 11
                    && r.read_b(11).unwrap().iter().all(|&b| b == 0);
                Some((fields, wire_ok))
            } else {
                None
            };
            let track_target_cleared = state
                .sim
                .living
                .bot_visibility
                .tracked
                .get(&BOT_ID)
                .is_some_and(|t| t.last_target.is_none());
            let pve_target_cleared = state
                .sim
                .living
                .bot_visibility
                .pve
                .get(&BOT_ID)
                .is_some_and(|p| p.test_last_move_target().is_none());
            let pve_route_cleared = state
                .sim
                .living
                .bot_visibility
                .pve
                .get(&BOT_ID)
                .is_some_and(|p| p.test_route_empty());
            println!(
                "[DIAG][D] late geo_snap_epoch bump tp_count={} decoded={tp_decoded:?} track_target_cleared={track_target_cleared} pve_target_cleared={pve_target_cleared} pve_route_cleared={pve_route_cleared}",
                tp_pkts.len()
            );
            if tp_decoded != Some((expected_tp, true))
                || !track_target_cleared
                || !pve_target_cleared
                || !pve_route_cleared
            {
                failures.push(format!(
                    "D: expected TeleportToLocation(0x28)={expected_tp:?} (32B, zero pad), track_target_cleared=true, pve_target_cleared=true, pve_route_cleared=true; got count={} decoded={tp_decoded:?} track_cleared={track_target_cleared} pve_cleared={pve_target_cleared} pve_route_cleared={pve_route_cleared}",
                    tp_pkts.len()
                ));
            }
        }

        // Scenario E: Regression — melee bot chasing a mob that shifts +20u (< 32u threshold)
        // away and stops must retarget on arrival at `prev` and close into engage range
        // without stalling or blacklisting.
        {
            let (bx, by, bz) = (120_000, 120_000, -3_000);
            let (mut state, _) =
                run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, "hunting");
            let monster_tmpl = world
                .npc_templates
                .values()
                .find(|t| {
                    t.kind == "Monster"
                        && t.level >= 1
                        && t.level <= 8
                        && t.is_attackable()
                        && t.is_killable()
                        && !t.raid_boss
                        && !l2_hot_world_core::aggro_rules::is_town_guard(&t.kind, &t.name, None)
                })
                .cloned()
                .expect("real Lv1-8 monster template");
            let mob_id = 1_000_992u32;
            let mut mob_x = (bx + 250) as f32;
            state.npc_world.npcs.insert(
                mob_id,
                crate::game_server::npc_world::NpcInstance {
                    id: mob_id,
                    template: monster_tmpl,
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    state_attack: false,
                    show_summon_animation: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: mob_x as i32,
                    home_y: by,
                    home_z: bz,
                },
            );
            let _ = state.hot_world.upsert_entity(EntitySpec {
                entity_id: mob_id,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: 5000.0,
                max_hp: 5000.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: mob_x,
                y: by as f32,
                z: bz as f32,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
            state.aoi_grid.upsert(mob_id, f64::from(mob_x), f64::from(by));
            let mut engaged = false;
            for step in 1..=80u64 {
                let now = 1_000 + step * 50;
                state.sim.manual_now_ms = Some(now);
                // Shift mob +20u (< 32u retarget threshold) once and stop.
                if step == 6 {
                    mob_x += 20.0;
                    let _ = state.hot_world.set_position(mob_id, mob_x, by as f32, bz as f32);
                    state.aoi_grid.upsert(mob_id, f64::from(mob_x), f64::from(by));
                }
                let mut out = Vec::new();
                tick_bot_combat_with_stats(&world, &store, &mut state, &mut out);
                if packets(&out)
                    .iter()
                    .any(|p| p.first().copied() == Some(0x05))
                {
                    engaged = true;
                    break;
                }
            }
            let bot_x = state.sim.living.bots[0].loc_x;
            println!(
                "[DIAG][E] +20u mob shift engaged={engaged} bot_x={bot_x} mob_x={mob_x:.0}"
            );
            if !engaged {
                failures.push(format!(
                    "E: melee bot stalled on +20u mob shift (bot_x={bot_x}, mob_x={mob_x:.0})"
                ));
            }
        }

        // Scenario F: Dead companion returns None (no StopMove on dead bot), and
        // companion < 24u leader shift catches up smoothly without a large StopMove snap.
        {
            let (bx, by, bz) = (120_000, 120_000, -3_000);
            let (mut state, _) =
                run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, "hunting");
            state.sessions.get_mut(&1).unwrap().known_bots.insert(BOT_ID);
            let epoch_now = state.epoch_now_ms();
            crate::game_server::bots::activate_party_companion(&mut state.sim.living, BOT_ID, epoch_now);
            let pid = state
                .sim
                .parties
                .insert_test_party(PLAYER_ID, 0, &[(PLAYER_ID, "Tester"), (BOT_ID, "TestBot")]);
            state.sim.living.bots[0].party_id = Some(pid.to_string());
            state.sim.living.bots[0].dead = true;
            state
                .sim
                .living
                .bot_visibility
                .set_tracked_pos_and_target(BOT_ID, (bx, by, bz), Some((bx + 200, by, bz)), 0);
            let mut out = Vec::new();
            let f_now = state.now_ms() + 50;
            crate::game_server::party::tick_party(&mut state, f_now, &mut out);
            let dead_stop = packets(&out)
                .iter()
                .filter(|p| p.first().copied() == Some(0x47))
                .count();
            let dead_target_left = state.sim.living.bot_visibility.tracked[&BOT_ID]
                .last_target
                .is_some();
            println!(
                "[DIAG][F] dead companion StopMove={dead_stop} target_left={dead_target_left}"
            );
            if dead_stop != 0 || dead_target_left {
                failures.push(format!(
                    "F: dead companion emitted StopMove={dead_stop} target_left={dead_target_left}"
                ));
            }
            // Sub-case F2: when a companion reaches `prev` while the target shifted
            // < 24u (e.g. short waypoint or tight stop radius), `sync_companion_move_event`
            // emits the catch-up MoveToLocation starting from `from` instead of waiting
            // for a large StopMove snap.
            state.sim.living.bots[0].dead = false;
            state
                .sim
                .living
                .bot_visibility
                .set_tracked_pos_and_target(BOT_ID, (bx + 150, by, bz), Some((bx + 150, by, bz)), 0);
            let mut out2 = Vec::new();
            sync_companion_move_event(
                &mut state,
                BOT_ID,
                super::super::CompanionMoveEvent::Move {
                    from: (bx + 150, by, bz),
                    target: (bx + 168, by, bz),
                    pos: (bx + 157, by, bz),
                    head: 0,
                },
                &mut out2,
            );
            let f2_moves = packets(&out2)
                .iter()
                .filter(|p| p.first().copied() == Some(0x01))
                .map(|p| decode_move_wire(p))
                .collect::<Vec<_>>();
            println!("[DIAG][F2] <24u shift catch-up moves={f2_moves:?}");
            if f2_moves.len() != 1
                || f2_moves[0].1 != (bx + 168, by, bz)
                || f2_moves[0].2 != (bx + 150, by, bz)
            {
                failures.push(format!(
                    "F2: expected 1 catch-up MoveToLocation orig=({}, {by}, {bz}) dst=({}, {by}, {bz}), got {f2_moves:?}",
                    bx + 150,
                    bx + 168
                ));
            }
        }

        assert!(
            failures.is_empty(),
            "bot movement snapping defects detected:\n- {}",
            failures.join("\n- ")
        );
    }

    #[test]
    fn notify_bot_attacked_stops_pve_leg_and_prevents_living_world_drift() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let (dir, store) = temp_store("wave14_retaliate_stop");
        let _dir_guard = RemoveDirOnDrop(dir);
        let (bx, by, bz) = (120_000, 120_000, -3_000);
        let (mut state, _) =
            run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, "hunting");
        let monster_tmpl = world
            .npc_templates
            .values()
            .find(|t| {
                t.kind == "Monster"
                    && t.level >= 1
                    && t.level <= 8
                    && t.is_attackable()
                    && t.is_killable()
                    && !t.raid_boss
                    && !l2_hot_world_core::aggro_rules::is_town_guard(&t.kind, &t.name, None)
            })
            .cloned()
            .expect("real Lv1-8 monster template");
        let mob_id = 1_000_993u32;
        let mob_x = (bx + 700) as f32;
        state.npc_world.npcs.insert(
            mob_id,
            crate::game_server::npc_world::NpcInstance {
                id: mob_id,
                template: monster_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: mob_x as i32,
                home_y: by,
                home_z: bz,
            },
        );
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: mob_id,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 5000.0,
            max_hp: 5000.0,
            mp: 50.0,
            max_mp: 50.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: mob_x,
            y: by as f32,
            z: bz as f32,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.aoi_grid.upsert(mob_id, f64::from(mob_x), f64::from(by));

        // Let the hot PvE bot start running toward the distant mob (sets multi-second move_ends_ms).
        let mut pve_out = Vec::new();
        for step in 1..=3u64 {
            let now = 1_000 + step * 50;
            state.sim.manual_now_ms = Some(now);
            tick_bot_combat_with_stats(&world, &store, &mut state, &mut pve_out);
        }
        let pos_before_hit = (
            state.sim.living.bots[0].loc_x,
            state.sim.living.bots[0].loc_y,
            state.sim.living.bots[0].loc_z,
        );
        assert!(
            state.sim.living.bots[0].move_ends_ms > state.sim.living.bots[0].move_started_ms,
            "precondition: PvE step must arm multi-second move_ends_ms"
        );
        assert!(
            state.sim.living.bot_visibility.tracked[&BOT_ID]
                .last_target
                .is_some(),
            "precondition: tracked bot must have an active MoveToLocation target"
        );

        // Real player hits the moving bot.
        let mut hit_out = Vec::new();
        notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut hit_out);
        let stop_pkts: Vec<(i32, i32, i32, i32)> = packets(&hit_out)
            .into_iter()
            .filter(|p| p.first().copied() == Some(0x47))
            .map(|p| {
                let mut r = PacketReader::new(&p);
                (
                    r.read_d().unwrap(),
                    r.read_d().unwrap(),
                    r.read_d().unwrap(),
                    r.read_d().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            stop_pkts,
            vec![(BOT_ID as i32, pos_before_hit.0, pos_before_hit.1, pos_before_hit.2)],
            "notify_bot_attacked must emit StopMove at current bot position"
        );
        {
            let bot = &state.sim.living.bots[0];
            assert!(
                bot.move_ends_ms <= bot.move_started_ms,
                "move_ends_ms must be cleared (started={}, ends={})",
                bot.move_started_ms,
                bot.move_ends_ms
            );
            assert_eq!((bot.target_x, bot.target_y, bot.target_z), pos_before_hit);
            assert!(bot.route.is_empty());
        }
        assert!(state.sim.living.bot_visibility.tracked[&BOT_ID]
            .last_target
            .is_none());
        assert!(!state.sim.living.bot_visibility.pve.contains_key(&BOT_ID));
        assert!(state.sim.living.bot_visibility.is_retaliating(BOT_ID));

        // Even if a stale leg were re-stamped while retaliating, LivingWorld must skip
        // retaliating bots and must not walk the bot toward the abandoned mob.
        let t_ret = state.epoch_now_ms();
        {
            let bot = &mut state.sim.living.bots[0];
            bot.target_x = bx + 700;
            bot.target_y = by;
            bot.target_z = bz;
            bot.move_from = pos_before_hit;
            bot.move_started_ms = t_ret;
            bot.move_ends_ms = t_ret + 5_000;
        }
        let cfg = state.sim.config.clone();
        let players = vec![(PLAYER_ID, f64::from(bx), f64::from(by + 120))];
        let mut empty_sieges = Vec::new();
        let mut empty_cleared = Vec::new();
        let mut empty_wars = std::collections::HashSet::new();
        state.sim.living.tick_with_sieges(
            &world,
            &cfg,
            &store,
            t_ret + 2_000,
            &players,
            &mut empty_sieges,
            &mut empty_cleared,
            &[],
            &mut empty_wars,
        );
        assert_eq!(
            (
                state.sim.living.bots[0].loc_x,
                state.sim.living.bots[0].loc_y,
                state.sim.living.bots[0].loc_z
            ),
            pos_before_hit,
            "LivingWorld must not walk a retaliating bot toward an abandoned mob"
        );
        // After retaliation clears with the cleared leg, LivingWorld still stays put.
        drop_retaliation(&mut state, BOT_ID);
        {
            let bot = &mut state.sim.living.bots[0];
            bot.target_x = pos_before_hit.0;
            bot.target_y = pos_before_hit.1;
            bot.target_z = pos_before_hit.2;
            bot.move_from = pos_before_hit;
            bot.move_started_ms = t_ret;
            bot.move_ends_ms = t_ret;
        }
        state.sim.living.tick_with_sieges(
            &world,
            &cfg,
            &store,
            t_ret + 4_000,
            &players,
            &mut empty_sieges,
            &mut empty_cleared,
            &[],
            &mut empty_wars,
        );
        assert_eq!(
            (
                state.sim.living.bots[0].loc_x,
                state.sim.living.bots[0].loc_y,
                state.sim.living.bots[0].loc_z
            ),
            pos_before_hit,
            "LivingWorld must stay at the interrupted position after retaliation ends"
        );
        // Also verify tick_single_bot_pve exits (!is_eligible alive vs FLAG_ALIVE == 0 dead).
        {
            let mut pve = super::super::hot_bot_combat::BotPveState::default();
            pve.target_npc_id = Some(mob_id);
            pve.set_test_last_move_target(Some((bx + 700, by, bz)));
            state.sim.living.bot_visibility.pve.insert(BOT_ID, pve);
            state
                .sim
                .living
                .bot_visibility
                .set_tracked_pos_and_target(BOT_ID, pos_before_hit, Some((bx + 700, by, bz)), 0);
            let bot = &mut state.sim.living.bots[0];
            bot.activity = "idle".to_string();
            bot.target_x = bx + 700;
            bot.target_y = by;
            bot.target_z = bz;
            bot.move_from = pos_before_hit;
            bot.move_started_ms = t_ret;
            bot.move_ends_ms = t_ret + 5_000;
        }
        let mut inelig_out = Vec::new();
        tick_bot_combat_with_stats(&world, &store, &mut state, &mut inelig_out);
        assert!(
            packets(&inelig_out)
                .iter()
                .any(|p| p.first().copied() == Some(0x47)),
            "alive !is_eligible pve.remove exit must emit StopMove"
        );
        assert!(state.sim.living.bots[0].move_ends_ms <= state.sim.living.bots[0].move_started_ms);
        assert!(state.sim.living.bot_visibility.tracked[&BOT_ID]
            .last_target
            .is_none());
        assert!(!state.sim.living.bot_visibility.pve.contains_key(&BOT_ID));

        {
            let mut pve = super::super::hot_bot_combat::BotPveState::default();
            pve.target_npc_id = Some(mob_id);
            pve.set_test_last_move_target(Some((bx + 700, by, bz)));
            state.sim.living.bot_visibility.pve.insert(BOT_ID, pve);
            state
                .sim
                .living
                .bot_visibility
                .set_tracked_pos_and_target(BOT_ID, pos_before_hit, Some((bx + 700, by, bz)), 0);
            let bot = &mut state.sim.living.bots[0];
            bot.activity = "hunting".to_string();
            bot.target_x = bx + 700;
            bot.target_y = by;
            bot.target_z = bz;
            bot.move_from = pos_before_hit;
            bot.move_started_ms = t_ret;
            bot.move_ends_ms = t_ret + 5_000;
            let _ = state.hot_world.set_flags(BOT_ID as u32, 0);
        }
        let mut dead_out = Vec::new();
        tick_bot_combat_with_stats(&world, &store, &mut state, &mut dead_out);
        assert!(
            !packets(&dead_out)
                .iter()
                .any(|p| p.first().copied() == Some(0x47)),
            "dead FLAG_ALIVE==0 pve.remove exit must not emit StopMove"
        );
        assert!(state.sim.living.bots[0].move_ends_ms <= state.sim.living.bots[0].move_started_ms);
        assert!(state.sim.living.bot_visibility.tracked[&BOT_ID]
            .last_target
            .is_none());
        assert!(!state.sim.living.bot_visibility.pve.contains_key(&BOT_ID));
    }

    fn run_real_tick_order(
        world: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        now_ms: u64,
        players: &[(i64, f64, f64)],
        outbound: &mut Vec<OutboundCmd>,
    ) {
        state.sim.manual_now_ms = Some(now_ms);
        tick_bot_combat_with_stats(world, store, state, outbound);
        crate::game_server::party::tick_party(state, now_ms, outbound);
        let epoch_now = state.epoch_now_ms();
        crate::game_server::bots::tick_living_world(
            world,
            store,
            &mut state.sim,
            epoch_now,
            players,
            &[],
        );
        sync_visible_bots(
            world,
            store,
            state,
            epoch_now.max(0) as u64,
            3200.0,
            outbound,
        );
    }

    #[test]
    fn hot_living_world_non_pve_bot_keeps_leg_across_tick_order() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let (dir, store) = temp_store("wave14_r2_non_pve_leg");
        let _dir_guard = RemoveDirOnDrop(dir);
        let (bx, by, bz) = (120_000, 120_000, -3_000);
        let players = vec![(PLAYER_ID, f64::from(bx), f64::from(by + 120))];

        for activity in ["idle", "siege"] {
            let (mut state, _) =
                run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, activity);
            let target = (bx + 900, by, bz);
            let route = vec![(bx + 1_500, by, bz)];
            let t0 = state.epoch_now_ms();
            {
                let bot = &mut state.sim.living.bots[0];
                bot.target_x = target.0;
                bot.target_y = target.1;
                bot.target_z = target.2;
                bot.route = route.clone();
                bot.move_from = (bx, by, bz);
                bot.move_started_ms = t0;
                bot.move_ends_ms = t0.saturating_add(10_000);
            }
            state
                .sim
                .living
                .bot_visibility
                .set_tracked_pos_and_target(BOT_ID, (bx, by, bz), Some(target), 0);
            assert!(!state.sim.living.bot_visibility.pve.contains_key(&BOT_ID));

            let mut out = Vec::new();
            for step in 1..=3u64 {
                run_real_tick_order(
                    &world,
                    &store,
                    &mut state,
                    1_000 + step * 250,
                    &players,
                    &mut out,
                );
            }
            let stop_count = packets(&out)
                .iter()
                .filter(|p| p.first().copied() == Some(0x47))
                .count();
            let bot = &state.sim.living.bots[0];
            assert_eq!(
                stop_count, 0,
                "activity={activity} with pve==None must not emit spurious StopMove (0x47)"
            );
            assert_eq!((bot.target_x, bot.target_y, bot.target_z), target);
            assert_eq!(bot.route, route);
            assert!(bot.move_ends_ms > bot.move_started_ms);
            assert!(
                bot.loc_x > bx,
                "activity={activity} must keep walking along its LivingWorld leg (loc_x={}, bx={bx})",
                bot.loc_x
            );
            assert_eq!(
                state.sim.living.bot_visibility.tracked[&BOT_ID].last_target,
                Some(target)
            );
        }
    }

    #[test]
    fn peace_zone_companion_and_temple_hunter_keep_legs_across_tick_order() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let (dir, store) = temp_store("wave14_r2_peace_zone");
        let _dir_guard = RemoveDirOnDrop(dir);
        let (bx, by, bz) = (83_400, 147_900, -3_400);
        assert!(
            world.zones.is_in_peace_zone(f64::from(bx), f64::from(by), Some(bz)),
            "precondition: ({bx},{by},{bz}) must lie in a real peace zone"
        );

        // Sub-case A: party_companion moving inside a peace zone must not ping-pong 0x01/0x47.
        {
            let (mut state, _) =
                run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, "hunting");
            state.sessions.get_mut(&1).unwrap().known_bots.insert(BOT_ID);
            let epoch_now = state.epoch_now_ms();
            crate::game_server::bots::activate_party_companion(
                &mut state.sim.living,
                BOT_ID,
                epoch_now,
            );
            let pid = state
                .sim
                .parties
                .insert_test_party(PLAYER_ID, 0, &[(PLAYER_ID, "Tester"), (BOT_ID, "TestBot")]);
            state.sim.living.bots[0].party_id = Some(pid.to_string());
            let mut px = (bx + 260) as f32;
            let mut out = Vec::new();
            for step in 1..=10u64 {
                px += 6.25;
                let _ = state
                    .hot_world
                    .set_position(PLAYER_ID as u32, px, by as f32, bz as f32);
                state
                    .aoi_grid
                    .upsert(PLAYER_ID as u32, f64::from(px), f64::from(by));
                let players = vec![(PLAYER_ID, f64::from(px), f64::from(by))];
                run_real_tick_order(
                    &world,
                    &store,
                    &mut state,
                    1_000 + step * 50,
                    &players,
                    &mut out,
                );
            }
            assert!(
                world.zones.is_in_peace_zone(f64::from(px), f64::from(by), Some(bz)),
                "leader must remain inside peace zone throughout sub-case A"
            );
            let pkts = packets(&out);
            let move_count = pkts.iter().filter(|p| p.first().copied() == Some(0x01)).count();
            let stop_count = pkts.iter().filter(|p| p.first().copied() == Some(0x47)).count();
            assert!(
                move_count >= 1,
                "precondition: companion must emit at least one MoveToLocation toward moving leader"
            );
            assert_eq!(
                stop_count, 0,
                "peace-zone companion must not ping-pong StopMove (moves={move_count}, stops={stop_count})"
            );
        }

        // Sub-case B: Lv1 temple hunter leaving a peace zone keeps its LivingWorld target/route.
        {
            let (mut state, _) =
                run_bot_movement_trace_common(&world, &store, 0, 0, bx, by, bz, "hunting");
            let target = (bx + 1_200, by, bz);
            let route = vec![(bx + 1_800, by, bz)];
            let t0 = state.epoch_now_ms();
            {
                let bot = &mut state.sim.living.bots[0];
                bot.level = 1;
                bot.target_x = target.0;
                bot.target_y = target.1;
                bot.target_z = target.2;
                bot.route = route.clone();
                bot.move_from = (bx, by, bz);
                bot.move_started_ms = t0;
                bot.move_ends_ms = t0.saturating_add(12_000);
            }
            state
                .sim
                .living
                .bot_visibility
                .set_tracked_pos_and_target(BOT_ID, (bx, by, bz), Some(target), 0);
            let players = vec![(PLAYER_ID, f64::from(bx), f64::from(by + 120))];
            let mut out = Vec::new();
            for step in 1..=3u64 {
                run_real_tick_order(
                    &world,
                    &store,
                    &mut state,
                    1_000 + step * 250,
                    &players,
                    &mut out,
                );
            }
            let stop_count = packets(&out)
                .iter()
                .filter(|p| p.first().copied() == Some(0x47))
                .count();
            let bot = &state.sim.living.bots[0];
            assert_eq!(stop_count, 0, "Lv1 temple hunter must not receive StopMove in peace zone");
            assert_eq!((bot.target_x, bot.target_y, bot.target_z), target);
            assert_eq!(bot.route, route);
            assert!(bot.move_ends_ms > bot.move_started_ms);
            assert!(bot.loc_x > bx, "Lv1 temple hunter must keep advancing out of town");
        }
    }

    #[test]
    fn watched_road_hunting_bot_keeps_leg_when_no_mobs_in_scan_range() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let (dir, store) = temp_store("wave14_r2_road_no_mobs");
        let _dir_guard = RemoveDirOnDrop(dir);
        let (bx, by, bz) = (120_000, 120_000, -3_000);
        assert!(
            !world.zones.is_in_peace_zone(f64::from(bx), f64::from(by), Some(bz)),
            "precondition: road coord must be outside peace zone"
        );
        let (mut state, _) =
            run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, "hunting");
        assert!(state.npc_world.npcs.is_empty(), "precondition: zero mobs in scan range");
        let target = (bx + 1_200, by, bz);
        let route = vec![(bx + 1_800, by, bz)];
        let t0 = state.epoch_now_ms();
        {
            let bot = &mut state.sim.living.bots[0];
            bot.target_x = target.0;
            bot.target_y = target.1;
            bot.target_z = target.2;
            bot.route = route.clone();
            bot.move_from = (bx, by, bz);
            bot.move_started_ms = t0;
            bot.move_ends_ms = t0.saturating_add(12_000);
        }
        state
            .sim
            .living
            .bot_visibility
            .set_tracked_pos_and_target(BOT_ID, (bx, by, bz), Some(target), 0);
        let players = vec![(PLAYER_ID, f64::from(bx), f64::from(by + 120))];
        let mut out = Vec::new();
        for step in 1..=3u64 {
            run_real_tick_order(
                &world,
                &store,
                &mut state,
                1_000 + step * 250,
                &players,
                &mut out,
            );
        }
        let stop_count = packets(&out)
            .iter()
            .filter(|p| p.first().copied() == Some(0x47))
            .count();
        let bot = &state.sim.living.bots[0];
        assert!(
            state
                .sim
                .living
                .bot_visibility
                .pve
                .contains_key(&BOT_ID),
            "precondition: tick_single_bot_pve must have scanned and entered picked==None branch"
        );
        assert_eq!(stop_count, 0, "road walker with zero mobs must not emit StopMove (0x47)");
        assert_eq!((bot.target_x, bot.target_y, bot.target_z), target);
        assert_eq!(bot.route, route);
        assert!(bot.move_ends_ms > bot.move_started_ms);
        assert!(bot.loc_x > bx, "road walker must continue advancing along its leg");
        assert_eq!(
            state.sim.living.bot_visibility.tracked[&BOT_ID].last_target,
            Some(target)
        );
    }

    #[test]
    fn retaliating_party_companion_does_not_ping_pong_when_leader_moves() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let (dir, store) = temp_store("wave14_r2_retaliate_companion");
        let _dir_guard = RemoveDirOnDrop(dir);
        let (bx, by, bz) = (120_000, 120_000, -3_000);
        let (mut state, _) =
            run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, "hunting");
        state.sessions.get_mut(&1).unwrap().known_bots.insert(BOT_ID);
        let epoch_now = state.epoch_now_ms();
        crate::game_server::bots::activate_party_companion(
            &mut state.sim.living,
            BOT_ID,
            epoch_now,
        );
        let pid = state
            .sim
            .parties
            .insert_test_party(PLAYER_ID, 0, &[(PLAYER_ID, "Tester"), (BOT_ID, "TestBot")]);
        state.sim.living.bots[0].party_id = Some(pid.to_string());
        let mut px = (bx + 260) as f32;
        let _ = state
            .hot_world
            .set_position(PLAYER_ID as u32, px, by as f32, bz as f32);
        state
            .aoi_grid
            .upsert(PLAYER_ID as u32, f64::from(px), f64::from(by));

        // Real production attack path enters retaliation (within BOT_RETALIATE_IDLE_MS).
        let mut hit_out = Vec::new();
        notify_bot_attacked(&mut state, BOT_ID as u32, PLAYER_ID as u32, &mut hit_out);
        assert!(state.sim.living.bot_visibility.is_retaliating(BOT_ID));

        let mut out = Vec::new();
        for step in 1..=10u64 {
            px += 6.25;
            let _ = state
                .hot_world
                .set_position(PLAYER_ID as u32, px, by as f32, bz as f32);
            state
                .aoi_grid
                .upsert(PLAYER_ID as u32, f64::from(px), f64::from(by));
            let players = vec![(PLAYER_ID, f64::from(px), f64::from(by))];
            run_real_tick_order(
                &world,
                &store,
                &mut state,
                1_000 + step * 50,
                &players,
                &mut out,
            );
        }
        assert!(
            state.sim.living.bot_visibility.is_retaliating(BOT_ID),
            "companion must remain within BOT_RETALIATE_IDLE_MS during test"
        );
        let pkts = packets(&out);
        let move_count = pkts.iter().filter(|p| p.first().copied() == Some(0x01)).count();
        let stop_count = pkts.iter().filter(|p| p.first().copied() == Some(0x47)).count();
        assert_eq!(
            move_count, 0,
            "retaliating companion must hold for combat instead of emitting MoveToLocation (moves={move_count}, stops={stop_count})"
        );
        assert_eq!(
            stop_count, 0,
            "retaliating companion must not ping-pong StopMove (moves={move_count}, stops={stop_count})"
        );
    }

    #[test]
    fn pve_owned_leg_stops_cleanly_on_all_exit_transitions() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let (dir, store) = temp_store("wave14_r2_pve_owned_stops");
        let _dir_guard = RemoveDirOnDrop(dir);
        let peace_pos = (83_400, 147_900, -3_400);
        let field_pos = (120_000, 120_000, -3_000);
        assert!(world
            .zones
            .is_in_peace_zone(f64::from(peace_pos.0), f64::from(peace_pos.1), Some(peace_pos.2)));
        assert!(!world
            .zones
            .is_in_peace_zone(f64::from(field_pos.0), f64::from(field_pos.1), Some(field_pos.2)));

        for (label, pos, activity, set_retaliating, expect_pve_removed) in [
            ("retaliating", field_pos, "hunting", true, true),
            ("ineligible", field_pos, "idle", false, true),
            ("peace_zone", peace_pos, "hunting", false, false),
            ("picked_none", field_pos, "hunting", false, false),
        ] {
            let (mut state, _) =
                run_bot_movement_trace_common(&world, &store, 18, 1, pos.0, pos.1, pos.2, activity);
            let target = (pos.0 + 700, pos.1, pos.2);
            let t0 = state.epoch_now_ms();
            {
                let bot = &mut state.sim.living.bots[0];
                bot.target_x = target.0;
                bot.target_y = target.1;
                bot.target_z = target.2;
                bot.route = vec![(pos.0 + 1_000, pos.1, pos.2)];
                bot.move_from = pos;
                bot.move_started_ms = t0;
                bot.move_ends_ms = t0.saturating_add(5_000);
            }
            let mut pve = super::super::hot_bot_combat::BotPveState::default();
            pve.target_npc_id = Some(1_000_999);
            pve.set_test_last_move_target(Some(target));
            state.sim.living.bot_visibility.pve.insert(BOT_ID, pve);
            state
                .sim
                .living
                .bot_visibility
                .set_tracked_pos_and_target(BOT_ID, pos, Some(target), 0);
            if set_retaliating {
                let ep = t0.max(0) as u64;
                state.sim.living.bot_visibility.insert_test_retaliation(
                    BOT_ID,
                    PLAYER_ID,
                    ep.saturating_add(10_000),
                    ep.saturating_add(12_000),
                );
            }

            let players = vec![(PLAYER_ID, f64::from(pos.0), f64::from(pos.1 + 120))];
            let mut out = Vec::new();
            run_real_tick_order(&world, &store, &mut state, 1_050, &players, &mut out);
            let stop_count = packets(&out)
                .iter()
                .filter(|p| p.first().copied() == Some(0x47))
                .count();
            assert_eq!(
                stop_count, 1,
                "case={label}: PvE-owned leg must emit exactly 1 StopMove (0x47)"
            );
            let bot = &state.sim.living.bots[0];
            assert_eq!((bot.target_x, bot.target_y, bot.target_z), pos, "case={label}");
            assert!(bot.route.is_empty(), "case={label}");
            assert!(bot.move_ends_ms <= bot.move_started_ms, "case={label}");
            assert!(
                state.sim.living.bot_visibility.tracked[&BOT_ID]
                    .last_target
                    .is_none(),
                "case={label}"
            );
            if expect_pve_removed {
                assert!(
                    !state.sim.living.bot_visibility.pve.contains_key(&BOT_ID),
                    "case={label}: pve must be removed"
                );
            } else {
                let pve = state
                    .sim
                    .living
                    .bot_visibility
                    .pve
                    .get(&BOT_ID)
                    .expect("pve retained for non-removal exit");
                assert!(pve.target_npc_id.is_none(), "case={label}");
                assert!(pve.test_last_move_target().is_none(), "case={label}");
            }
        }
    }

    #[test]
    fn geo_snap_of_chasing_pve_bot_resets_target_and_does_not_walk_back() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let (dir, store) = temp_store("wave14_r3_geo_snap_pve");
        let _dir_guard = RemoveDirOnDrop(dir);
        let peace_pos = (83_400, 147_900, -3_400);
        let field_pos = (120_000, 120_000, -3_000);
        assert!(world
            .zones
            .is_in_peace_zone(f64::from(peace_pos.0), f64::from(peace_pos.1), Some(peace_pos.2)));
        assert!(!world
            .zones
            .is_in_peace_zone(f64::from(field_pos.0), f64::from(field_pos.1), Some(field_pos.2)));

        for (label, pos) in [("peace_zone", peace_pos), ("picked_none", field_pos)] {
            let (mut state, _) =
                run_bot_movement_trace_common(&world, &store, 18, 1, pos.0, pos.1, pos.2, "hunting");
            let rx = l2_geodata_core::region_x_of(pos.0);
            let ry = l2_geodata_core::region_y_of(pos.1);
            let (idx, bytes) =
                crate::game_server::geodata::NativeGeodata::test_region_with_wall_block(
                    pos.2 as i16,
                    (pos.2 + 400) as i16,
                    pos.0,
                    pos.1,
                );
            let region =
                std::sync::Arc::new(l2_geodata_core::RegionData::new(idx, bytes).unwrap());
            let mut gw = l2_geodata_core::GeodataWorld::new();
            crate::game_server::geodata::register_default_virtual_obstacles(&mut gw);
            gw.register_shared_region(rx, ry, region).unwrap();
            assert_eq!(
                gw.stand_point_walkable(pos.0, pos.1, pos.2, 128),
                Some(false),
                "case={label}: precondition bot starts inside wall block"
            );
            state.sim.living.set_test_geo_world(gw, (rx, ry));

            let stale_mob_target = (pos.0 + 700, pos.1, pos.2);
            let t0 = state.epoch_now_ms();
            {
                let bot = &mut state.sim.living.bots[0];
                bot.needs_geo_snap = true;
                bot.target_x = stale_mob_target.0;
                bot.target_y = stale_mob_target.1;
                bot.target_z = stale_mob_target.2;
                bot.route = vec![(pos.0 + 1_000, pos.1, pos.2)];
                bot.move_from = pos;
                bot.move_started_ms = t0;
                bot.move_ends_ms = t0.saturating_add(5_000);
            }
            let mut pve = super::super::hot_bot_combat::BotPveState::default();
            pve.target_npc_id = Some(1_000_999);
            pve.set_test_last_move_target(Some(stale_mob_target));
            pve.set_test_route(vec![(pos.0 + 350, pos.1, pos.2)], 0);
            pve.set_test_straight_cache(5_000, stale_mob_target, true);
            state.sim.living.bot_visibility.pve.insert(BOT_ID, pve);
            state.sim.living.bot_visibility.set_tracked_pos_and_target(
                BOT_ID,
                pos,
                Some(stale_mob_target),
                0,
            );

            // Tick T: LivingWorld snaps bot off the wall block, then sync_visible_bots emits 0x28.
            let players = vec![(PLAYER_ID, f64::from(pos.0), f64::from(pos.1 + 120))];
            let mut out_snap = Vec::new();
            state.sim.manual_now_ms = Some(1_050);
            let epoch_snap = state.epoch_now_ms();
            crate::game_server::bots::tick_living_world(
                &world,
                &store,
                &mut state.sim,
                epoch_snap,
                &players,
                &[],
            );
            sync_visible_bots(
                &world,
                &store,
                &mut state,
                epoch_snap.max(0) as u64,
                3200.0,
                &mut out_snap,
            );
            let tp_count = packets(&out_snap)
                .iter()
                .filter(|p| p.first().copied() == Some(0x28))
                .count();
            assert_eq!(tp_count, 1, "case={label}: geo-snap must emit TeleportToLocation (0x28)");
            let snapped = {
                let bot = &state.sim.living.bots[0];
                (bot.loc_x, bot.loc_y, bot.loc_z)
            };
            assert_ne!((snapped.0, snapped.1), (pos.0, pos.1), "case={label}: bot must snap off wall");
            {
                let bot = &state.sim.living.bots[0];
                assert_eq!(
                    (bot.target_x, bot.target_y, bot.target_z),
                    snapped,
                    "case={label}: geo-snap must clear chasing PvE bot.target to snapped loc"
                );
                assert!(bot.route.is_empty(), "case={label}: geo-snap must clear chasing PvE bot.route");
            }
            {
                let pve = &state.sim.living.bot_visibility.pve[&BOT_ID];
                assert!(pve.test_last_move_target().is_none(), "case={label}");
                assert!(pve.test_route_empty(), "case={label}");
                assert!(
                    pve.test_straight_cache_cleared(),
                    "case={label}: geo-snap must clear straight-line cache"
                );
            }
            assert!(
                state.sim.living.bot_visibility.tracked[&BOT_ID]
                    .last_target
                    .is_none(),
                "case={label}"
            );

            // Ticks T+1..T+2: real tick order hits peace_zone / picked==None exit, then LivingWorld runs.
            let mut out_after = Vec::new();
            for t in [1_200u64, 1_500] {
                run_real_tick_order(&world, &store, &mut state, t, &players, &mut out_after);
            }
            let move_after = packets(&out_after)
                .iter()
                .filter(|p| p.first().copied() == Some(0x01))
                .count();
            let bot = &state.sim.living.bots[0];
            assert_eq!(
                move_after, 0,
                "case={label}: exited bot must not emit MoveToLocation back toward stale mob"
            );
            assert_eq!(
                (bot.loc_x, bot.loc_y, bot.loc_z),
                snapped,
                "case={label}: LivingWorld must not walk exited bot back toward stale mob"
            );
            assert_eq!(
                (bot.target_x, bot.target_y, bot.target_z),
                snapped,
                "case={label}: bot.target must stay at snapped loc after exit"
            );
            assert!(
                state.sim.living.bot_visibility.pve[&BOT_ID]
                    .target_npc_id
                    .is_none(),
                "case={label}: PvE target must be cleared on exit"
            );
            assert!(
                state.sim.living.bot_visibility.tracked[&BOT_ID]
                    .last_target
                    .is_none(),
                "case={label}"
            );
        }
    }

    #[test]
    fn bot_only_party_atomic_aoi_copromotion_excludes_town_dead_and_detached() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let (dir, store) = temp_store("wave19_party_aoi_copromote");
        let _dir_guard = RemoveDirOnDrop(dir);
        let mut state = empty_state(&world);
        let (sx, sy, sz) = (120_000, 120_000, -3_000);
        let _ = state
            .hot_world
            .set_position(PLAYER_ID as u32, sx as f32, sy as f32, sz as f32);
        state
            .aoi_grid
            .upsert(PLAYER_ID as u32, f64::from(sx), f64::from(sy));

        let pid = "native_party_1";
        let leader_id = BOT_ID;
        let mate_outside_aoi = BOT_ID + 1;
        let mate_inside_aoi = BOT_ID + 2;
        let mate_town_errand = BOT_ID + 3;
        let mate_dead = BOT_ID + 4;
        let mate_detached = BOT_ID + 5;
        let mate_far = BOT_ID + 6;
        let specs = [
            (leader_id, sx + 1_900, sy, "hunting", false, Some(pid)),
            (mate_outside_aoi, sx + 2_250, sy, "hunting", false, Some(pid)),
            (mate_inside_aoi, sx + 1_800, sy + 100, "hunting", false, Some(pid)),
            (mate_town_errand, sx + 2_200, sy, "shopping", false, Some(pid)),
            (mate_dead, sx + 2_150, sy, "hunting", true, Some(pid)),
            (mate_detached, sx + 2_100, sy, "hunting", false, None),
            (mate_far, sx + 3_500, sy, "hunting", false, Some(pid)),
        ];
        for (idx, &(id, x, y, activity, dead, party_id)) in specs.iter().enumerate() {
            let mut bot = make_test_bot(&world, 0, x, y, sz);
            bot.id = id;
            bot.name = format!("PartyBot{idx}");
            bot.activity = activity.to_string();
            bot.phase = "cold".to_string();
            bot.dead = dead;
            bot.party_id = party_id.map(str::to_string);
            state.sim.living.bots.push(bot);
            state.sim.living.by_id.insert(id, idx);
        }
        state
            .sim
            .living
            .parties
            .push(super::super::living_world::SimParty {
                id: pid.to_string(),
                members: specs.iter().map(|&(id, ..)| id).collect(),
            });
        state.sim.living.rebuild_party_indexes();

        let mut out = Vec::new();
        sync_visible_bots(&world, &store, &mut state, 1_000, 2_000.0, &mut out);
        crate::game_server::aoi::refresh_all_aoi(&mut state, 2_000.0, true, &mut out);

        for id in [leader_id, mate_inside_aoi, mate_outside_aoi] {
            assert!(
                state.sim.living.bot_visibility.is_tracked(id),
                "eligible hunting mate {id} must be co-promoted together"
            );
            assert!(
                state.hot_world.get_entity(id as u32).is_some(),
                "eligible hunting mate {id} must enter hot_world"
            );
        }
        for id in [mate_town_errand, mate_dead, mate_detached, mate_far] {
            assert!(
                !state.sim.living.bot_visibility.is_tracked(id),
                "ineligible mate {id} must NOT be co-promoted"
            );
            assert!(
                state.hot_world.get_entity(id as u32).is_none(),
                "ineligible mate {id} must NOT enter hot_world"
            );
        }
        let char_info_ids: Vec<i32> = packets(&out)
            .into_iter()
            .filter(|p| p.first().copied() == Some(0x03))
            .map(|p| decode_char_info_wire(&p).0)
            .collect();
        assert!(char_info_ids.contains(&(leader_id as i32)));
        assert!(char_info_ids.contains(&(mate_inside_aoi as i32)));
        assert!(
            !char_info_ids.contains(&(mate_outside_aoi as i32)),
            "spectator CharInfo (0x03) stays gated by C4 aoi_radius (2000u)"
        );

        // Reverse check: a town-errand bot near a spectator must NOT co-promote hunting mates.
        let (tx, ty, tz) = (83_400, 147_900, -3_400);
        let _ = state
            .hot_world
            .set_position(PLAYER_ID as u32, (tx - 800) as f32, ty as f32, tz as f32);
        state
            .aoi_grid
            .upsert(PLAYER_ID as u32, f64::from(tx - 800), f64::from(ty));
        for bot in &mut state.sim.living.bots {
            bot.phase = "cold".to_string();
            if bot.id == mate_town_errand {
                bot.loc_x = tx;
                bot.loc_y = ty;
                bot.loc_z = tz;
            } else {
                bot.loc_x = tx + 1_300;
                bot.loc_y = ty;
                bot.loc_z = tz;
            }
        }
        let mut town_out = Vec::new();
        sync_visible_bots(&world, &store, &mut state, 2_000, 2_000.0, &mut town_out);
        assert!(state.sim.living.bot_visibility.is_tracked(mate_town_errand));
        assert!(!state.sim.living.bot_visibility.is_tracked(leader_id));
        assert!(!state.sim.living.bot_visibility.is_tracked(mate_inside_aoi));
        assert!(!state.sim.living.bot_visibility.is_tracked(mate_outside_aoi));

        // Clean demotion when spectator leaves range.
        let _ = state
            .hot_world
            .set_position(PLAYER_ID as u32, 0.0, 0.0, 0.0);
        state.aoi_grid.upsert(PLAYER_ID as u32, 0.0, 0.0);
        let mut demote_out = Vec::new();
        sync_visible_bots(&world, &store, &mut state, 3_000, 2_000.0, &mut demote_out);
        assert!(state.sim.living.bot_visibility.tracked_is_empty());
    }

    #[test]
    fn sync_visible_bots_leaves_active_party_follow_leg_untouched() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let (dir, store) = temp_store("wave19_party_follow_no_override");
        let _dir_guard = RemoveDirOnDrop(dir);
        let (bx, by, bz) = (120_000, 120_000, -3_000);
        let (mut state, _) =
            run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, "hunting");
        let old_target = (bx + 200, by, bz);
        let follow_target = (bx + 600, by, bz);
        {
            let bot = &mut state.sim.living.bots[0];
            bot.target_x = follow_target.0;
            bot.target_y = follow_target.1;
            bot.target_z = follow_target.2;
            bot.move_from = (bx, by, bz);
            bot.move_started_ms = 1_000;
            bot.move_ends_ms = 5_000;
        }
        state
            .sim
            .living
            .bot_visibility
            .set_tracked_pos_and_target(BOT_ID, (bx, by, bz), Some(old_target), 0);
        state
            .sim
            .living
            .bot_visibility
            .set_party_follow_active(BOT_ID, true);
        assert!(state.sim.living.bot_visibility.is_party_follow_active(BOT_ID));
        assert!(state.sim.living.bot_visibility.is_hot_movement_owned(BOT_ID));

        let mut out = Vec::new();
        for t in [2_000u64, 3_000] {
            sync_visible_bots(&world, &store, &mut state, t, 3_200.0, &mut out);
        }
        assert_eq!(
            packets(&out)
                .iter()
                .filter(|p| matches!(p.first().copied(), Some(0x01 | 0x47)))
                .count(),
            0,
            "sync_visible_bots must not emit MoveToLocation/StopMove for active party_follow leg"
        );
        assert_eq!(
            state.sim.living.bot_visibility.tracked_last_target(BOT_ID),
            Some(old_target)
        );

        assert!(state.sim.living.bot_visibility.clear_party_follow_active(BOT_ID));
        assert!(!state.sim.living.bot_visibility.clear_party_follow_active(BOT_ID));
        assert!(!state.sim.living.bot_visibility.is_hot_movement_owned(BOT_ID));

        // Death clears party_follow ownership immediately on lethal hit (before 1 Hz sync),
        // and mark_bot_revived prevents duplicate Revive (0x07) / SocialAction (0x2d).
        state
            .sim
            .living
            .bot_visibility
            .set_party_follow_active(BOT_ID, true);
        let mut kill_out = Vec::new();
        apply_damage_to_bot(
            &mut state,
            PLAYER_ID as u32,
            BOT_ID as u32,
            100_000,
            3_500,
            &mut kill_out,
            None,
            None,
        );
        assert!(state.sim.living.bots[0].dead);
        assert!(!state.sim.living.bot_visibility.is_party_follow_active(BOT_ID));
        assert!(state.sim.living.bot_visibility.tracked[&BOT_ID].was_dead);

        // Simulate hot resurrection clearing was_dead before sync_visible_bots runs.
        state.sim.living.bots[0].dead = false;
        state.sim.living.bots[0].hp = state.sim.living.bots[0].max_hp;
        state.sim.living.bot_visibility.set_tracked_pos_and_target(
            BOT_ID,
            (bx, by, bz),
            Some(old_target),
            0,
        );
        state.sim.living.bot_visibility.mark_bot_revived(BOT_ID);
        assert!(!state.sim.living.bot_visibility.tracked[&BOT_ID].was_dead);
        assert!(state
            .sim
            .living
            .bot_visibility
            .tracked_last_target(BOT_ID)
            .is_none());
        let (cp, max_cp) = state.sim.living.bot_visibility.tracked_cp(BOT_ID).unwrap();
        assert!((cp - max_cp).abs() <= f64::EPSILON);

        let mut revive_sync_out = Vec::new();
        sync_visible_bots(
            &world,
            &store,
            &mut state,
            4_000,
            3_200.0,
            &mut revive_sync_out,
        );
        assert_eq!(
            packets(&revive_sync_out)
                .iter()
                .filter(|p| matches!(p.first().copied(), Some(0x07 | 0x2d)))
                .count(),
            0,
            "mark_bot_revived must suppress duplicate Revive (0x07) / SocialAction (0x2d) on 1 Hz sync"
        );
    }

    #[test]
    fn geo_snap_epoch_clears_party_follow_leg_and_emits_teleport() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let (dir, store) = temp_store("wave19_party_follow_geo_snap");
        let _dir_guard = RemoveDirOnDrop(dir);
        let (bx, by, bz) = (120_000, 120_000, -3_000);
        let (mut state, _) =
            run_bot_movement_trace_common(&world, &store, 18, 1, bx, by, bz, "hunting");
        let stale_target = (bx + 700, by, bz);
        let snapped = (bx + 120, by + 40, bz + 16);
        {
            let bot = &mut state.sim.living.bots[0];
            bot.loc_x = snapped.0;
            bot.loc_y = snapped.1;
            bot.loc_z = snapped.2;
            bot.target_x = stale_target.0;
            bot.target_y = stale_target.1;
            bot.target_z = stale_target.2;
            bot.route = vec![(bx + 900, by, bz)];
            bot.move_from = (bx, by, bz);
            bot.move_started_ms = 1_000;
            bot.move_ends_ms = 6_000;
            bot.geo_snap_epoch = bot.geo_snap_epoch.wrapping_add(1);
        }
        let mut pve = super::super::hot_bot_combat::BotPveState::default();
        pve.set_test_last_move_target(Some(stale_target));
        pve.set_test_route(vec![(bx + 350, by, bz)], 0);
        pve.set_test_straight_cache(5_000, stale_target, true);
        state.sim.living.bot_visibility.pve.insert(BOT_ID, pve);
        state
            .sim
            .living
            .bot_visibility
            .companion_next_path_ms
            .insert(BOT_ID, 9_999);
        state
            .sim
            .living
            .bot_visibility
            .set_tracked_pos_and_target(BOT_ID, (bx, by, bz), Some(stale_target), 0);
        state
            .sim
            .living
            .bot_visibility
            .set_party_follow_active(BOT_ID, true);

        let mut out = Vec::new();
        sync_visible_bots(&world, &store, &mut state, 2_000, 3_200.0, &mut out);
        sync_visible_bots(&world, &store, &mut state, 3_000, 3_200.0, &mut out);

        let pkts = packets(&out);
        let tp_pkts: Vec<&Vec<u8>> = pkts
            .iter()
            .filter(|p| p.first().copied() == Some(0x28))
            .collect();
        assert_eq!(tp_pkts.len(), 1, "geo_snap_epoch must emit TeleportToLocation (0x28)");
        let mut r = PacketReader::new(tp_pkts[0]);
        assert_eq!(
            (
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap()
            ),
            (BOT_ID as i32, snapped.0, snapped.1, snapped.2, 0)
        );
        assert_eq!(
            pkts.iter()
                .filter(|p| matches!(p.first().copied(), Some(0x01 | 0x47)))
                .count(),
            0,
            "cleared party_follow leg must not emit MoveToLocation or StopMove after geo-snap"
        );
        assert!(!state.sim.living.bot_visibility.is_party_follow_active(BOT_ID));
        assert!(state
            .sim
            .living
            .bot_visibility
            .tracked_last_target(BOT_ID)
            .is_none());
        assert!(!state
            .sim
            .living
            .bot_visibility
            .companion_next_path_ms
            .contains_key(&BOT_ID));
        let pve = &state.sim.living.bot_visibility.pve[&BOT_ID];
        assert!(pve.test_last_move_target().is_none());
        assert!(pve.test_route_empty());
        assert!(pve.test_straight_cache_cleared());
        let bot = &state.sim.living.bots[0];
        assert_eq!((bot.target_x, bot.target_y, bot.target_z), snapped);
        assert!(bot.route.is_empty());
        assert!(bot.move_ends_ms <= bot.move_started_ms);
    }

    #[test]
    fn build_bot_support_skills_includes_resurrection_without_scrolls() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data");
        let mut bishop = make_test_bot(&world, 16, 120_000, 120_000, -3_000);
        bishop.level = 40;
        let extra_skills = vec![(1016, 1, false), (2014, 1, false)];
        let support = build_bot_support_skills(&world, &extra_skills, &bishop);
        assert!(
            support.resurrects.iter().any(|s| s.skill_id == 1016),
            "bishop support skills must include Resurrection (1016)"
        );
        assert!(
            support.resurrects.iter().all(|s| s.skill_id != 2014),
            "scroll resurrection (2014) consumes an item and must be excluded"
        );
    }
}
