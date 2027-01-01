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
    encode_social_action, encode_speak, encode_stop_move, ConsoleParam,
};
use l2_c4_protocol::social_responses::encode_relation_changed;
mod retaliation;
pub(in crate::game_server) mod threats;
mod siege;
use retaliation::tick_single_bot_retaliation;
#[cfg(test)]
use l2_hot_combat_core::magic_critical_rate;
use l2_hot_combat_core::{
    attack_times, calc_skill_hit_time, calc_skill_mp_cost, calc_skill_reuse_ms, distance_2d,
    is_facing, is_within_range, position_context,
    resolve_melee_hit, DamageTrait, MeleeAttacker,
    MeleeDefender, PvpDamageKind,
};
use l2_hot_world_core::{EntitySpec, FLAG_ALIVE, FLAG_BOT};
use l2_skills_core::skill_rules::{resolve_rule, rolls_magic_level, SkillSemantic};
use l2_spot_eval_core::town_ways::flat_dist;
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::LoadedWorldData;
use crate::persistence::{AddItemSpec, CharacterRecord, ItemRecord, WorldStore};

use super::living_world::{BotState, LivingWorld, SimClan};
use crate::game_server::*;

/// Extra distance beyond the AoI radius where a bot is kept hot, so a player
/// walking toward a bot receives its CharInfo the moment it enters the view.
pub(super) const BOT_AOI_MARGIN: f64 = 768.0;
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
    /// Stat changes awaiting a wire update, coalesced per bot until the next sync.
    pending_refresh: std::collections::HashSet<i64>,
    /// Clan membership outlives a hot view. Keep only nonempty titles so
    /// invalidating a kit during party restoration cannot erase a title
    /// while the database writer is busy.
    titles: HashMap<i64, (i64, String)>,
    /// Bots that recently took player damage and are retaliating.
    retaliation: HashMap<i64, BotRetaliation>,
    defense: threats::Defense,
    /// TCP tests can select the stand-and-fight branch without racing a clock-based roll.
    #[cfg(test)]
    pub(in crate::game_server) stand_ground: Option<i64>,
    /// Active hot PvE combat state for AoI-visible hunting bots.
    pub(super) pve: HashMap<i64, super::hot_bot_combat::BotPveState>,
    pub(super) collections: HashMap<i64,super::hot_bot_combat::pickup::Collection>,
    /// Next epoch-ms timestamp when a party companion may run geodata A* fallback.
    pub(super) companion_next_path_ms: HashMap<i64, i64>,
    pub(super) pending_errand_prompts: std::collections::HashSet<i64>,
    pub(in crate::game_server) orders: super::companions::orders::Orders,
    pub(super) party_loot: super::companion_loot::Claims,
    /// Scratch set reused by `refresh_all_aoi` to avoid per-refresh allocs.
    pub(super) scratch_desired_bots: std::collections::HashSet<i64>,
    pub(super) scratch_arrived_bots: Vec<i64>,
    pub(super) scratch_departed_bots: Vec<i64>,
    pub(super) scratch_pve_ids: Vec<i64>,
    pub(super) scratch_npcs: Vec<u32>,
    pub(super) pve_cursor: usize,
    /// Rebuilt from tracked combatants at tick start. Ownership expires when
    /// a bot releases its target, despawns or hands off to cold simulation.
    pub(super) npc_claims: HashMap<u32, i64>,
    pub(super) help: super::aid::memory::Combat,
    pub(super) hunts: super::shared_hunt::Activity,
    pub(super) party_raids: super::hot_bot_combat::party_raid::Board,
    pub(super) field_orders: HashMap<i64,super::hot_bot_combat::field::Orders>,
}

impl BotVisibility {
    pub(super) fn remember_title(&mut self, id: i64, clan: i64, title: &str) {
        if clan == 0 || title.is_empty() {
            self.titles.remove(&id);
        } else {
            self.titles.insert(id, (clan, title.to_owned()));
        }
    }

    fn cache_actor(&mut self, bot: &BotState, mut actor: BotActorView) {
        if let Some((clan, title)) = self.titles.get(&bot.id)
            && *clan == bot.clan_id {
            actor.view.title.clone_from(title);
        }
        self.views.insert(bot.id, actor);
    }

    pub(super) fn update_combat(
        &mut self,
        bot: &BotState,
        combat: l2_hot_combat_core::PlayerCombatStats,
    ) {
        let Some(actor) = self.views.get_mut(&bot.id) else {
            return;
        };
        let view = &mut actor.view;
        if view.combat == combat {
            return;
        }
        view.combat = combat;
        view.run_speed = combat.run_speed;
        view.walk_speed = combat.walk_speed;
        view.swim_speed = combat.swim_speed;
        view.cast_spd = combat.cast_spd;
        view.atk_spd = combat.atk_spd;
        view.atk_spd_mult = if combat.atk_spd_mult.is_finite() && combat.atk_spd_mult > 0. {
            combat.atk_spd_mult
        } else {
            1.
        };
        let (speed, base) = if view.walking {
            (combat.walk_speed_raw, view.base_walk_speed)
        } else {
            (combat.run_speed_raw, view.base_run_speed)
        };
        view.move_mult = if speed.is_finite() && speed >= 0. && base > 0 {
            speed / f64::from(base)
        } else {
            1.
        };
        if self.tracked.contains_key(&bot.id) {
            self.pending_refresh.insert(bot.id);
        }
    }

    pub(super) fn publish_karma(&mut self, id: i64, karma: i32) {
        if let Some(cache) = self.views.get_mut(&id) {
            cache.view.karma = karma;
            if self.tracked.contains_key(&id) {
                self.pending_refresh.insert(id);
            }
        }
    }

    pub(super) fn invalidate_stats(&mut self, id: i64) {
        self.views.remove(&id);
    }

    pub(super) fn is_tracked(&self, bot_id: i64) -> bool {
        self.tracked.contains_key(&bot_id)
    }

    pub(in crate::game_server) fn active_ids(&self) -> impl Iterator<Item = i64> + '_ {
        self.tracked.keys().copied()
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

    pub(super) fn interrupt_retaliation(
        &mut self,
        id: i64,
        control: &l2_hot_combat_core::EffectImpairments,
    ) -> bool {
        if let Some(r) = self.retaliation.get_mut(&id)
            && r.pending.as_ref().is_some_and(|p| !l2_hot_combat_core::can_cast(control, p.skill.magic))
        {
            r.pending = None;
            return true;
        }
        false
    }

    pub(super) fn retaliation_casting(&self, bot_id: i64) -> bool {
        self.retaliation.get(&bot_id).is_some_and(|r| r.pending.is_some())
    }

    pub(in crate::game_server) fn renew_threat(&mut self, bot: i64, player: i64, now: u64) {
        self.defense.renew(bot, player, now);
    }

    pub(super) fn opponent(&self, bot_id: i64) -> Option<i64> {
        self.retaliation.get(&bot_id).map(|r| r.attacker_char_id)
    }

    /// Manual C4 legs use set_position for each geodata step. The hot
    /// world's interpolator does not own their velocity or moving flag.
    pub(super) fn walking_to_point(&self, bot_id: i64, x: i32, y: i32) -> bool {
        self.tracked.get(&bot_id).and_then(|t| t.last_target)
            .is_some_and(|(tx, ty, _)| (tx, ty) != (x, y))
    }

    pub(super) fn is_retaliating(&self, bot_id: i64) -> bool {
        self.retaliation.contains_key(&bot_id)
    }

    pub(super) fn defending(&self, id: i64) -> bool {
        self.retaliation.get(&id).is_some_and(|r| !r.siege)
    }

    pub(super) fn must_finish(&self, id: i64) -> bool {
        self.collections.contains_key(&id)
            || self.pve.get(&id).is_some_and(|p| p.engaged())
    }

    pub(super) fn is_pve_active(&self, bot_id: i64) -> bool {
        self.defending(bot_id) || self.field_orders.contains_key(&bot_id) || self.collections.contains_key(&bot_id) || self.pve.get(&bot_id).is_some_and(|p| p.is_controlling())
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
            level: v.view.level,
            radius: v.view.radius,
            run_speed: v.view.run_speed,
            p_atk: v.view.combat.p_atk,
            p_atk_rnd: v.view.combat.p_atk_rnd,
            m_atk: v.view.combat.m_atk,
            p_def: v.view.combat.p_def,
            accur: v.view.combat.accur,
            crit_rate: v.view.combat.crit_rate,
            crit_damage_mul: v.view.combat.crit_damage_mul,
            crit_damage_add: v.view.combat.crit_damage_add,
            atk_spd: v.view.combat.atk_spd,
            reuse_delay: v.view.combat.reuse_delay,
            attack_range: v.view.combat.attack_range,
            weapon_kind: v.view.combat.weapon_kind,
            weapon_grade_flag: v.weapon_grade_flag,
            skill: v.skill,
        })
    }

    pub(super) fn view_combat(&self, id: i64) -> Option<&l2_hot_combat_core::PlayerCombatStats> {
        self.views.get(&id).map(|v| &v.view.combat)
    }

    pub(super) fn view_damage_modifiers(
        &self,
        bot_id: i64,
    ) -> Option<&l2_hot_combat_core::DamageModifierStats> {
        self.views.get(&bot_id).map(|v| &v.view.combat.damage_modifiers)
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

    pub(super) fn tracked_head(&self,id:i64)->i32 {
        self.tracked.get(&id).map_or(0,|t|t.head)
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

    /// A new hot lease starts a new recovery clock. Never credit time already
    /// resolved by cold hunting, sitting, a corpse, or an offline catch-up.
    pub(super) fn natural_regen(&mut self, id: i64, now: u64) -> f64 {
        let Some(t) = self.tracked.get_mut(&id) else { return 0. };
        if now < t.regen_at_ms { return 0.; }
        if t.regen_at_ms == 0 {
            t.regen_at_ms = now.saturating_add(REGEN_INTERVAL_MS);
            return 0.;
        }
        let elapsed = (now - t.regen_at_ms) / REGEN_INTERVAL_MS + 1;
        t.regen_at_ms = t.regen_at_ms.saturating_add(elapsed.saturating_mul(REGEN_INTERVAL_MS));
        if t.was_dead || self.pve.get(&id).is_some_and(|p| p.resting || p.protecting_leader()) {
            return 0.;
        }
        l2_stat_core::REGEN_TICK_SECONDS * l2_stat_core::regen_state_multiplier(false, t.last_target.is_some())
    }

    pub(super) fn tracked_cp(&self, bot_id: i64) -> Option<(f64, f64)> {
        self.tracked.get(&bot_id).map(|t| (t.cp, t.max_cp))
    }

    #[cfg(test)]
    pub(in crate::game_server) fn insert_test_tracked(&mut self, bot_id: i64) {
        self.tracked.insert(
            bot_id,
            BotTrack {
                last_target: None,
                last_pos: None,
                last_store: None,
                was_dead: false,
                regen_at_ms: 0,
                head: 0,
                cp: 0.0,
                max_cp: 0.0,
            },
        );
    }

    #[cfg(test)]
    pub(super) fn insert_test_view(&mut self, bot_id: i64, view: BotActorView) {
        self.views.insert(bot_id, view);
    }

    pub(super) fn clear(&mut self) {
        self.tracked.clear();
        self.views.clear();
        self.retaliation.clear();
        self.defense = Default::default();
        self.pve.clear();
        self.collections.clear();
        self.companion_next_path_ms.clear();
        self.pending_errand_prompts.clear();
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

const REGEN_INTERVAL_MS: u64 = (l2_stat_core::REGEN_TICK_SECONDS * 1000.) as u64;

struct BotTrack {
    /// Last destination sent as `MoveToLocation`; `None` while stopped.
    last_target: Option<(i32, i32, i32)>,
    last_pos: Option<(i32, i32, i32)>,
    last_store: Option<(u8, String)>,
    was_dead: bool,
    regen_at_ms: u64,
    head: i32,
    cp: f64,
    max_cp: f64,
}

/// One bot's persisted inputs fetched in a single locked batch for view rebuild.
struct BotViewSource {
    idx: usize,
    character: Option<CharacterRecord>,
    skills: Vec<(i32, i32, bool)>,
}

#[derive(Clone)]
pub(super) struct BotActorView {
    // The current kit can fight while a background checkpoint owns SQLite.
    // Retry only the missing display fields, without resending every frame.
    needs_display: bool,
    pub view: PlayerActorView,
    pub weapon_grade_flag: u8,
    pub skill: Option<BotCombatSkill>,
}

#[derive(Clone, Copy)]
pub(super) struct BotPveActorSnap {
    pub level: i32,
    pub radius: f64,
    pub run_speed: i32,
    pub p_atk: f64,
    pub p_atk_rnd: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub accur: f64,
    pub crit_rate: f64,
    pub crit_damage_mul: f64,
    pub crit_damage_add: f64,
    pub atk_spd: i32,
    pub reuse_delay: f64,
    pub attack_range: f64,
    pub weapon_kind: l2_hot_combat_core::WeaponKind,
    pub weapon_grade_flag: u8,
    pub skill: Option<BotCombatSkill>,
}

#[derive(Clone, Copy, Debug)]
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
    pub uses_magic_formula: bool,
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
    target_p_def: f64,
    skill: BotCombatSkill,
    conditions: super::tactics::Conditions,
    shots: l2_hot_combat_core::shots::LoadedShots,
    base_crit_rate: f64,
    effect_range: f64,
    drain: (f64, f64),
}

struct BotRetaliation {
    siege: bool,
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

fn bot_wants_move(bot: &BotState, combat_stride: bool) -> bool {
    !bot.dead
        && bot.activity != "merchant"
        && bot.afk_shop.is_none()
        && bot_store_state(bot).is_none()
        && (combat_stride || bot.activity == "party_companion"
            || ((bot.phase == "hot" || bot.activity == "siege")
                && bot.move_ends_ms > bot.move_started_ms))
        && (bot.loc_x, bot.loc_y) != (bot.target_x, bot.target_y)
}

/// Leg a bot is actively walking, or `None` when it stands at its target.
/// `LivingWorld` walks to within 64 units of the target and keeps its leg
/// timer alive, so treat that stop radius as arrived and close with StopMove.
fn bot_move_leg(bot: &BotState, visibility: &BotVisibility) -> Option<(i32, i32, i32)> {
    let target = (bot.target_x, bot.target_y, bot.target_z);
    // Combat advances by strides, without a LivingWorld timer. Keep its announced
    // waypoint alive until combat stops, retargets or releases the bot.
    let combat_stride = (bot.loc_x, bot.loc_y) != (target.0, target.1)
        && bot.move_started_ms == bot.move_ends_ms
        && visibility.pve.get(&bot.id).is_some_and(|pve| pve.moving_to(target));
    if !bot_wants_move(bot, combat_stride) {
        return None;
    }
    if !combat_stride && bot.route.is_empty()
        && flat_dist(
            f64::from(bot.loc_x),
            f64::from(bot.loc_y),
            f64::from(bot.target_x),
            f64::from(bot.target_y),
        ) <= 64.0
    {
        return None;
    }
    Some(target)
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
    if let Some(profile) = &bot.profile {
        let passives = profile.kit.skills.iter().filter(|s| s.2)
            .map(|s| (s.0 as u32, s.1)).collect();
        return super::profile::character(bot, profile.kit.items.clone(), passives);
    }
    let passive_skills = class_passive_skills(world, bot.class_id, bot.level);
    super::profile::character(bot, starter_fallback_items(world, bot.class_id, bot.level), passive_skills)
}

#[derive(Clone, Copy)]
pub(super) struct BotCombatSkillCandidate {
    pub(super) skill: BotCombatSkill,
    pub(super) single_target: bool,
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
    // Hate skills never enter the solo damage or retaliation spell pool.
    if matches!(skill_id, 18 | 28) { return None; }
    // A legacy snapshot has neither the actual target nor the owner's
    // stock and cannot carry a special power curve through to impact.
    if semantic.undead_only || matches!(semantic.skill_type.as_str(), "deathLink" | "blow")
        || super::super::skill_requirements::requires_bow_arrow(&semantic)
        || l2_skills_core::skill_rules::hits_area(semantic.source_target.as_deref())
        || semantic.skill_type == "charge" || semantic.charge_on_use.is_some()
        || semantic.requires.is_some_and(|r| r.charges.is_some_and(|n| n>0))
        || level_def.item_id > 0 || semantic.item_consume_id.is_some_and(|id| id > 0.)
    {
        return None;
    }
    offense_for_rule(skill_id, def, level_def, &semantic, gear)
}

pub(super) fn offense_for_rule(
    skill_id: u32,
    def: &crate::data_loader::SkillDef,
    level_def: &crate::data_loader::SkillLevelDef,
    semantic: &SkillSemantic,
    gear: Option<&super::super::skill_requirements::GearRequirementContext>,
) -> Option<BotCombatSkillCandidate> {
    let focus = matches!(skill_id, 8 | 50) && semantic.skill_type == "charge" && semantic.target == "self";
    if semantic.not_used_in_c4 || (!focus && (semantic.target != "enemy"
        || !(matches!(semantic.skill_type.as_str(), "damage" | "damageEffect" | "drain" | "fatal" | "deathLink" | "blow")
            || matches!(skill_id, 18 | 28) && semantic.skill_type == "aggroDamage")))
    {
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
    let magic = semantic.is_magic.unwrap_or(def.spell);
    let aura = semantic.source_target.as_deref() == Some("aura");
    let range = if focus {
        // Self cast. A plan may begin within the visible engagement radius.
        900.
    } else if aura {
        semantic.radius
    } else {
        semantic.cast_range.unwrap_or(f64::from(def.distance))
    };
    if range <= 0.0 {
        return None;
    }
    if !magic && gear.is_some_and(|g| !super::tactics::control::fits(semantic, g)) {
        return None;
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
            uses_magic_formula: semantic.uses_magic_formula_effective(def.spell),
            rolls_magic: rolls_magic_level(semantic, magic),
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

/// Fallback for legacy bots and classes without a usable learned attack.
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

fn build_bot_view_from(
    bot: &BotState,
    world: &LoadedWorldData,
    db_char: Option<CharacterRecord>,
    skills: &[(i32, i32, bool)],
) -> BotActorView {
    let mut ch = db_char.unwrap_or_else(|| fallback_character(bot, world));
    if bot.karma!=0 || bot.extra_stats.contains_key("nativeTally") { ch.karma=bot.karma; }
    ch.hp = bot.hp;
    ch.max_hp = bot.max_hp;
    ch.mp = bot.mp;
    ch.max_mp = bot.max_mp;
    ch.level = bot.level.max(1);
    ch.class_id = i32::try_from(bot.class_id).unwrap_or(ch.class_id);
    // Trained profiles already contain the reconciled ranks. A second tree
    // lookup here could change stats merely because a player came into view.
    if let Some(profile) = &bot.profile {
        ch.passive_skills = profile.kit.skills.iter().filter(|s| s.2)
            .map(|s| (s.0 as u32, s.1)).collect();
    } else {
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
    }
    if ch.clan_id != bot.clan_id {
        // The persisted clan display fields belong to the old clan; never leak
        // its crest/ally ids after the hot bot moves to a different clan.
        ch.clan_id = bot.clan_id;
        ch.title.clear();
        ch.clan_crest_id = 0;
        ch.clan_large_crest_id = 0;
        ch.clan_ally_id = 0;
        ch.clan_ally_crest_id = 0;
        ch.clan_leader_id = 0;
    }
    // An empty paperdoll is valid. Never give a disarmed bot combat
    // bonuses from synthetic starter gear when it comes into view.
    let skills = bot.profile.as_ref().map_or(skills, |p| p.kit.skills.as_slice());
    let active = &bot.buffs.active;
    let mut view = if active.is_empty() {
        build_user_info_and_view_with_stats(&ch, world, 0, true).1
    } else {
        // Expiry uses the population clock. World updates already pruned the
        // book. Do not mix absolute game deadlines and monotonic wall time.
        let mods = effects::compute_modifiers(active, 0);
        let ctx = packets::PlayerStatContext {
            expand_inventory_level: 0, use_computed_stats: true, private_store_type: 0,
            seated: false, walking: false, moving: false, mods: &mods,
            abnormal_mask: effects::compute_abnormal_mask(active, 0), effects: active,
            now_ms: 0, pvp_flag: 0, siege_relation: 0, is_noble: false, is_hero: false,
            is_night: None, mount_npc_id: 0, cubics: &[],
        };
        packets::build_user_info_and_view_with_context(&ch, world, &ctx).1
    };
    view.private_store_type = 0;
    view.seated = false;
    view.pvp_flag=i32::from(bot.flag_until()>0);
    let weapon_grade_flag = super::super::shots::actor_weapon_grade_flag(world, &view);
    let gear = super::super::skill_requirements::GearRequirementContext::from_actor(world, &view);
    let skill = pick_bot_combat_skill(world, skills, bot, Some(&gear));
    BotActorView {
        needs_display: false,
        view,
        weapon_grade_flag,
        skill,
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
        if session.phase != ConnPhase::InWorld || session.pending_appear.is_some() || !session.known_bots.contains(&bot_id) {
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
            regen_at_ms: 0,
            head: 0,
            cp: tracked_cp,
            max_cp: tracked_cp,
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
    let before = outbound.len();
    broadcast_bot_packet(&mut state.sessions, bot_id, payload, outbound);
    // The hot approach margin extends beyond player sight. Never
    // count a simulation action as a packet observed by a C4 client.
    let deliveries = (outbound.len() - before) as u64;
    let w = &mut state.sim.living.work;
    match payload.first() {
        Some(0x05) => {
            w.bot_attack_packets += deliveries;
            w.bot_unseen_attacks += u64::from(deliveries == 0);
        }
        Some(0x48) => {
            w.bot_skill_packets += deliveries;
            w.bot_unseen_skills += u64::from(deliveries == 0);
        }
        _ => {}
    }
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

fn record_player_incident(state: &mut WorldState, id: i64, player: i64, killed: bool, at: i64) {
    let clan = state
        .char_to_conn
        .get(&player)
        .and_then(|c| state.sessions.get(c))
        .and_then(|s| s.actor.as_ref())
        .map_or(0, |a| a.clan_id);
    state
        .sim
        .living
        .player_incident(id, player, clan, &state.sim.player_clan_wars, killed, at);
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
            pvp_flag: bot_pvp > 0,
            karma: bot_karma,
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

/// Refresh only the affected viewers and already published opponents.
pub(in crate::game_server) fn refresh_bot_war_relations(
    state: &mut WorldState,
    clan_a: i64,
    clan_b: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut packets = Vec::new();
    let l = &state.sim.living;
    for (&conn, s) in &state.sessions {
        if s.phase != ConnPhase::InWorld {
            continue;
        }
        let Some(viewer) = s.actor.as_ref().map(|a| a.clan_id) else {
            continue;
        };
        let enemy = if viewer == clan_a {
            clan_b
        } else if viewer == clan_b {
            clan_a
        } else {
            continue;
        };
        for &id in &s.known_bots {
            if l.by_id
                .get(&id)
                .is_some_and(|&i| l.bots[i].clan_id == enemy)
            {
                packets.push((conn, relation_changed_packet(state, viewer, id)));
            }
        }
    }
    for (conn, packet) in packets {
        queue_send(&mut state.sessions, conn, &packet, outbound);
    }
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
    if bot_karma > 0 || bot.flag_until()>state.epoch_now_ms() {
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
    honors: (bool, bool),
) -> Option<Vec<u8>> {
    let &idx = by_id.get(&bot_id)?;
    let bot = &bots[idx];
    let cached = views.get(&bot_id)?;
    let mut view = cached.view.clone();
    (view.is_noble, view.is_hero) = honors;
    view.clan_id = bot.clan_id;
    view.private_store_type = store_type_for_bot(bot);
    view.seated = bot_store_state(bot).is_some()
        || hot_world.get_entity(bot_id as u32).is_some_and(|p| p.flags & l2_hot_world_core::FLAG_SEATED != 0);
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
/// live position and dead state.
pub(super) fn bot_char_info_packet(state: &WorldState, bot_id: i64) -> Option<Vec<u8>> {
    let living = &state.sim.living;
    bot_char_info_from(
        &living.bots,
        &living.by_id,
        &living.bot_visibility.views,
        &state.hot_world,
        bot_id,
        crate::game_server::olympiad::actor_noble_hero_flags(state, bot_id),
    )
}

/// Sends a refreshed `CharInfo` (and per-viewer `RelationChanged`) to every
/// player who currently knows `bot_id`: used after a bot's cached view is
/// rebuilt (clan/level change) or its merchant state closes.
pub(super) fn broadcast_bot_refresh(state: &mut WorldState, bot_id: i64, outbound: &mut Vec<OutboundCmd>) {
    let Some(char_info) = bot_char_info_packet(state, bot_id) else {
        return;
    };
    let viewers: Vec<(u64, i64)> = state
        .sessions
        .iter()
        .filter_map(|(&conn_id, session)| {
            if session.phase != ConnPhase::InWorld || session.pending_appear.is_some() || !session.known_bots.contains(&bot_id) {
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

/// Refresh existing viewers as well as the next rebuilt view.
pub(in crate::game_server) fn refresh_bot_title(
    state: &mut WorldState,
    bot_id: i64,
    title: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let l = &mut state.sim.living;
    let Some(&idx) = l.by_id.get(&bot_id) else { return };
    l.bot_visibility.remember_title(bot_id, l.bots[idx].clan_id, title);
    if let Some(cached) = l.bot_visibility.views.get_mut(&bot_id) {
        cached.view.title = title.to_owned();
        broadcast_bot_refresh(state, bot_id, outbound);
    }
}

/// Updates a hot bot's clan id in both `LivingWorld` and its cached view, then
/// broadcasts refreshed `CharInfo` + `RelationChanged` to viewers.
pub(super) fn refresh_bot_clan_view(
    state: &mut WorldState,
    bot_id: i64,
    clan_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(&idx) = state.sim.living.by_id.get(&bot_id) {
        state.sim.living.set_membership(idx, clan_id);
    }
    if let Some(view) = state.sim.living.bot_visibility.views.get_mut(&bot_id) {
        if view.view.clan_id != clan_id {
            view.view.title.clear();
        }
        view.view.clan_id = clan_id;
    }
    broadcast_bot_refresh(state, bot_id, outbound);
}

/// Returns `true` when `bot_id` is a visible, alive, non-merchant hot bot
/// eligible for a player-to-bot gift/item trade session.
pub(super) fn is_bot_trade_eligible(state: &WorldState, conn_id: u64, bot_id: i64) -> bool {
    if state.sim.living.services.booked(bot_id)
        && !state.sessions.get(&conn_id).is_some_and(|s| s.buff_offer.as_ref().is_some_and(|q|q.seller==bot_id)) {
        return false;
    }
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
        .any(|(&cid, s)| cid != conn_id
            && (s.active_trade.as_ref().is_some_and(|t| t.partner_char_id == bot_id)
                || s.bot_dialogue.reserved(super::companions::gifts::now(state)) == Some(bot_id)))
}

/// Checks whether a visible hot bot can join a player's party.
pub(super) fn check_bot_party_eligible(
    state: &WorldState,
    store: &Arc<Mutex<WorldStore>>,
    conn_id: u64,
    bot_id: i64,
) -> Result<(String, i32, i32), &'static str> {
    if state.sim.living.services.booked(bot_id) {
        return Err("I'm serving a customer right now.");
    }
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
    super::companions::willing(state, store, conn_id, bot)?;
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
            bot_move_leg(bot, &living.bot_visibility).map(|target| {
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
    if !l2_hot_combat_core::can_take_damage(&state.sim.living.bots[idx].buffs.control(epoch_now)) {
        return 0;
    }
    let dmg = f64::from(damage.max(0));
    let (source, acting_id) =
        crate::game_server::death::resolve_death_source(state, bot_id, attacker_id);
    let attacker_playable = source.killer_playable();
    let acting_player = u32::try_from(acting_id).ok()
        .filter(|_| attacker_playable && state.char_to_conn.contains_key(&acting_id));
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
    if new_hp > 0. && (hp_lost > 0 || cp_absorbed > 0.) {
        let l = &mut state.sim.living;
        let bot = &mut l.bots[idx];
        if bot.buffs.wake() && let Some((world, _)) = refresh {
            super::buffs::recompute_visible(bot, world, &mut l.bot_visibility);
        }
    }
    if hp_lost > 0 && new_hp > 0. {
        super::aid::memory::damaged(state,attacker_id,bot_i64,epoch_now as i64);
    }
    if hp_lost > 0 && !attacker_playable && state.npc_world.npcs.contains_key(&attacker_id) {
        state.sim.living.work.hot_npc_hits += 1;
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_i64) {
            pve.last_attacker = Some(attacker_id);
            pve.wake_for_defence();
        }
        state.sim.living.work.hot_pve_deaths += u64::from(new_hp <= 0.);
    }
    if let Some(bot) = state.sim.living.bots.get_mut(idx) {
        bot.hp = new_hp.min(bot.max_hp);
        if cp_absorbed > 0. { bot.set_cp(new_cp,epoch_now as i64); }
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
    if let Some(player) = acting_player
        && (hp_lost > 0 || cp_absorbed > 0.)
        && crate::game_server::pvp::open_world_incident(state,player,bot_id)
    {
        if new_hp <= 0. {
            threats::hit(refresh.map(|(w,_)|w), state, bot_i64, player.into(), epoch_now);
        }
        record_player_incident(state,bot_i64,i64::from(player),new_hp <= 0.,epoch_now as i64);
    }
    if new_hp <= 0.0 {
        if !attacker_playable && state.npc_world.npcs.contains_key(&attacker_id) {
            // Capture the original experience and counters before death.
            // A losing round resets clean wins regardless of the C4 loss.
            let b = &mut state.sim.living.bots[idx];
            let before_fight=b.fight_facts();
            if b.near_outcome(false,b.exp,epoch_now as i64) {
                state.sim.living.work.risk_hot_blocks += 1;
            }
            b.check_fight(&mut state.sim.living.trace,before_fight,epoch_now as i64);
        }
        if let Some((world, _)) = refresh {
            super::revival::lethal(state, world, idx, attacker_id, epoch_now as i64);
        } else {
            super::revival::mark_dead(&mut state.sim.living.bots[idx], epoch_now as i64);
        }
        if let Some((world_data, store)) = refresh {
            if let Some(player) = acting_player {
                crate::game_server::pvp::on_bot_killed(
                    world_data, store, state, player, bot_id, outbound,
                );
            }
        }
        publish_death(state, idx, outbound);
        return hp_lost;
    }
    if let Some(player) = acting_player {
        notify_in_world(refresh.map(|(world, _)| world), state, bot_id, player);
    }
    hp_lost
}

/// Only called after the death and its EXP entitlement have been accepted.
pub(super) fn publish_death(state: &mut WorldState, idx: usize, outbound: &mut Vec<OutboundCmd>) {
    let bot_i64 = state.sim.living.bots[idx].id;
    let bot_id = bot_i64 as u32;
    super::companions::died(state, bot_i64);
    if let Some(snap) = state.hot_world.get_entity(bot_id) {
        let _ = state.hot_world.set_flags(
            bot_id,
            snap.flags & !(FLAG_ALIVE | l2_hot_world_core::FLAG_COMBAT | l2_hot_world_core::FLAG_SEATED),
        );
        let _ = state.hot_world.set_vitals(
            bot_id,
            0.0,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            0.0,
            snap.max_cp,
        );
    }
    if let Some(track) = state.sim.living.bot_visibility.tracked.get_mut(&bot_i64) {
        track.cp = 0.0;
        track.was_dead = true;
        track.regen_at_ms = 0;
        track.last_target = None;
    }
    state.sim.living.bot_visibility.retaliation.remove(&bot_i64);
    state.sim.living.bot_visibility.defense.forget(bot_i64);
    state.sim.living.bot_visibility.pve.remove(&bot_i64);
    for session in state.sessions.values_mut() {
        clear_bot_target_refs(session, bot_i64);
    }
    state.sim.living.bots[idx].flag_until_ms = 0;
    let die_pkt = encode_die(bot_id as i32, false, false, false, false);
    broadcast_bot_packet_in_state(state, bot_i64, &die_pkt, outbound);
}

/// Publish a skill revival immediately. A restart is published by the normal
/// visibility sweep instead and refills CP. A resurrection leaves CP at zero.
pub(super) fn publish_revive(state: &mut WorldState, id: u32, outbound: &mut Vec<OutboundCmd>) {
    let key = i64::from(id);
    let Some(snap) = state.hot_world.get_entity(id) else { return };
    let living = &mut state.sim.living;
    let bot = &living.bots[living.by_id[&key]];
    if let Some(t) = living.bot_visibility.tracked.get_mut(&key) {
        t.cp = 0.;
        t.was_dead = false;
    }
    let _ = state.hot_world.set_flags(id, snap.flags | FLAG_ALIVE);
    let _ = state.hot_world.set_vitals(id, bot.hp as f32, bot.max_hp as f32,
        bot.mp as f32, bot.max_mp as f32, 0., snap.max_cp);
    let vitals = build_vitals_status_update(id as i32, bot.hp, bot.max_hp, bot.mp,
        bot.max_mp, 0., f64::from(snap.max_cp));
    for packet in [encode_revive(id as i32), encode_social_action(id as i32, 9), vitals] {
        broadcast_bot_packet_in_state(state, key, &packet, outbound);
    }
}

/// Marks a bot as fighting back against a real player attacker.
pub(super) fn notify_bot_attacked(state: &mut WorldState, bot_id: u32, attacker_player_id: u32) {
    notify_in_world(None, state, bot_id, attacker_player_id);
}

fn notify_in_world(
    world: Option<&LoadedWorldData>,
    state: &mut WorldState,
    bot_id: u32,
    attacker_player_id: u32,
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
    // A stadium hit has no open-world consequences. Keep the immediate
    // reaction until the combat tick hands control back to the match.
    if let Some((allowed, _)) = crate::game_server::olympiad::check_olympiad_interaction(
        state, attacker_player_id, bot_id,
    ) {
        if allowed && super::cold_olympiad::is_hvb_bot_in_stadium(state, bot_i64) {
            state.sim.living.bot_visibility.retaliation.insert(bot_i64, BotRetaliation {
                attacker_char_id: attacker_i64,
                siege: false,
                next_action_ms: epoch_now,
                expires_at_ms: epoch_now.saturating_add(BOT_RETALIATE_IDLE_MS),
                pending: None,
            });
        }
        return;
    }
    let first = !state.sim.living.bot_visibility.is_retaliating(bot_i64);
    if threats::hit(world, state, bot_i64, attacker_i64, epoch_now) {
        record_player_incident(state, bot_i64, attacker_i64, false, epoch_now as i64);
        if first {
            state.sim.living.chatter.local(bot_i64, super::chatter::Event::Attacked(attacker_i64));
        }
    }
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
    let at = state.epoch_now_ms().max(0) as u64;
    threats::provocation::flush(world_data, state, at, outbound);
    tick_bot_combat_inner(Some((world_data, store)), state, outbound);
    let epoch_now = state.epoch_now_ms().max(0) as u64;
    let wall_now = state.now_ms();
    super::buff_service::npc::publish(state,outbound);
    super::buff_service::tick(world_data,store,state,epoch_now,wall_now,outbound);
    // The player world permits intentional falls. Restrict only autonomous
    // PvE path queries, including pursuit, pickup and regrouping.
    let previous = state.geodata.replace_ground_step_filter(state.sim.living.land_steps.clone());
    super::hot_bot_combat::tick_bot_pve_combat(
        world_data, store, state, epoch_now, wall_now, outbound,
    );
    state.geodata.replace_ground_step_filter(previous);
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
    let mut bot_ids: Vec<i64> = state
        .sim
        .living
        .bot_visibility
        .retaliation
        .keys()
        .copied()
        .collect();
    bot_ids.sort_unstable();
    use super::hot_bot_combat::defense;
    let mut budget = defense::Budget::default();
    for bot_id in bot_ids {
        let defending = state.sim.living.bot_visibility.defending(bot_id);
        tick_single_bot_retaliation(refresh, state, bot_id, epoch_now, wall_now, outbound, &mut budget);
        if defending && !state.sim.living.bot_visibility.defending(bot_id) {
            defense::stop(state, bot_id, epoch_now, outbound);
        }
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
    let v = &mut state.sim.living.bot_visibility;
    v.defense.forget(bot_id);
    if let Some(r) = v.retaliation.remove(&bot_id)
        && v.tracked.contains_key(&bot_id)
    {
        let p = v.pve.entry(bot_id).or_default();
        p.next_action_ms = p.next_action_ms.max(r.next_action_ms);
    }
}

fn should_track_bot(bot: &BotState, players: &[(f64, f64)], watch_sq: f64, aoi_sq: f64) -> bool {
    if players.is_empty() || bot.fetching() {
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
    state.sim.living.publish_contests(&mut state.sessions, &state.char_to_conn,
        state.sim.config.bot_population.speech_language.starts_with("ru"), outbound);
    for &conn_id in state.char_to_conn.values() {
        let Some(session) = state.sessions.get(&conn_id).filter(|s| s.pending_appear.is_none()) else {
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
    // Still run the normal cleanup pass when the last viewer leaves.
    if players.is_empty() && !sim.living.interest.running && sim.living.bot_visibility.tracked.is_empty()
        && sim.living.ambition.idle()
        && !sim.living.siege.fielding()
        && !sim.living.raid_fights.iter().any(|f| f.in_arena()) {
        sim.living.bot_visibility.retaliation.clear();
        sim.living.bot_visibility.defense = Default::default();
        return false;
    }
    let watch_radius = aoi_radius.max(0.0) + BOT_AOI_MARGIN;
    let watch_sq = watch_radius * watch_radius;
    let aoi_sq = aoi_radius.max(0.0) * aoi_radius.max(0.0);
    let decisions = sim.living.actor_interest(
        |bot| matches!(bot.activity.as_str(), "ambition" | "alliance" | "siege") || (bot.activity == "raid" && bot.observing_raid.is_some())
            || should_track_bot(bot, &players, watch_sq, aoi_sq),
        |id| char_to_conn.contains_key(&id),
    );
    let LivingWorld {
        bots,
        by_id,
        clans,
        clan_crest_cache,
        bot_visibility,
        work,
        revision,
        ..
    } = &mut sim.living;
    // Rebuild actor views only for newly tracked or level/clan/class-changed bots.
    let mut rebuild: Vec<usize> = Vec::new();
    let mut retry_display = Vec::new();
    let mut updated_views = std::mem::take(&mut bot_visibility.pending_refresh);
    for (idx, bot) in bots.iter_mut().enumerate() {
        if !decisions[idx].live() {
            continue;
        }
        if bot.publish_hunter(_now_epoch_ms.min(i64::MAX as u64) as i64) {
            *revision = revision.wrapping_add(1);
        }
        let needs_view = match bot_visibility.views.get_mut(&bot.id) {
            Some(cached) => {
                // Colour changes only require CharInfo and per-viewer RelationChanged.
                // Keep equipment and skill caches, especially during mass PvP.
                let flag = i32::from(bot.flag_until_ms > 0);
                if cached.view.pvp_flag != flag || cached.view.karma != bot.karma {
                    cached.view.pvp_flag = flag;
                    cached.view.karma = bot.karma;
                    updated_views.insert(bot.id);
                }
                let changed = cached.view.level != bot.level
                    || cached.view.clan_id != bot.clan_id
                    || cached.view.class_id
                        != i32::try_from(bot.class_id).unwrap_or(cached.view.class_id);
                if cached.needs_display && !changed {
                    retry_display.push(idx);
                }
                changed
            }
            None => true,
        };
        if needs_view {
            rebuild.push(idx);
        }
    }
    // Bots already known to viewers whose view is rebuilt (clan/level/class change)
    // get a fresh CharInfo + RelationChanged after the rebuild.
    for &idx in &rebuild {
        let bot = &bots[idx];
        if bot_visibility.tracked.contains_key(&bot.id) {
            updated_views.insert(bot.id);
        }
    }
    if !rebuild.is_empty() || !retry_display.is_empty() {
        // Never wait behind a checkpoint holding the shared connection.
        let fetched: Option<Vec<BotViewSource>> = store.try_lock().ok().map(|st| {
            rebuild.iter().chain(&retry_display).map(|&idx| {
                let bot = &bots[idx];
                let (character, skills) = if bot.profile.is_some() {
                    (st.bot_display(bot.id), Vec::new())
                } else {
                    (st.character_by_id(bot.id), st.skills_for_character(bot.id))
                };
                BotViewSource { idx, character, skills }
            }).collect()
        });
        match fetched {
            Some(rows) => {
                for idx in retry_display {
                    let id = bots[idx].id;
                    if bot_visibility.tracked.contains_key(&id) {
                        updated_views.insert(id);
                    }
                }
                for mut source in rows {
                    let bot = &bots[source.idx];
                    if let (Some(ch), Some(profile)) = (&mut source.character, &bot.profile) {
                        ch.items.clone_from(&profile.kit.items);
                    }
                    let view =
                        build_bot_view_from(bot, world_data, source.character, &source.skills);
                    bot_visibility.cache_actor(bot, view);
                }
            }
            None => {
                work.view_deferrals += 1;
                for &idx in &rebuild {
                    let bot = &bots[idx];
                    let mut view = build_bot_view_no_store(bot, world_data);
                    view.needs_display = true;
                    bot_visibility.cache_actor(bot, view);
                }
            }
        }
    }
    let mut changed = false;
    let mut hide_summons=Vec::new();
    let mut show_summons=Vec::new();
    for (idx, bot) in bots.iter().enumerate() {
        let should = decisions[idx].live();
        if should && let Some(cached) = bot_visibility.views.get_mut(&bot.id) {
            let v = &mut cached.view;
            let noble = sim.olympiad.noblesse_chars.contains(&bot.id);
            let hero = sim.olympiad.active_heroes.contains(&bot.id);
            if (v.is_noble, v.is_hero) != (noble, hero) {
                (v.is_noble, v.is_hero) = (noble, hero);
                updated_views.insert(bot.id);
            }
            if let Some(&crests) = clan_crest_cache.get(&bot.clan_id)
                && (v.clan_crest_id, v.clan_ally_id, v.clan_ally_crest_id) != crests
            {
                (v.clan_crest_id, v.clan_ally_id, v.clan_ally_crest_id) = crests;
                updated_views.insert(bot.id);
            }
        }
        let bot_id = bot.id;
        let Ok(entity) = u32::try_from(bot_id) else {
            continue;
        };
        if should && bot.dead && state.npc_world.owner_to_summon.contains_key(&bot_id) {
            hide_summons.push(bot_id);
        }
        if !should {
            if bot_visibility.tracked.remove(&bot_id).is_some() {
                if state.npc_world.owner_to_summon.contains_key(&bot_id) {
                    hide_summons.push(bot_id);
                }
                bot_visibility.retaliation.remove(&bot_id);
                bot_visibility.defense.forget(bot_id);
                bot_visibility.pve.remove(&bot_id);
                bot_visibility.collections.remove(&bot_id);
                bot_visibility.field_orders.remove(&bot_id);
                bot_visibility.help.forget(bot_id);
                bot_visibility.hunts.forget(bot_id);
                bot_visibility.companion_next_path_ms.remove(&bot_id);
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
        if let Some(actor) = bot_visibility.views.get_mut(&bot_id) {
            let mask = bot.buffs.mask(_now_epoch_ms);
            if mask != actor.view.abnormal_mask {
                actor.view.abnormal_mask = mask;
                updated_views.insert(bot_id);
            }
        }
        let max_cp = bot.profile.as_ref().map_or_else(
            || world_data.vitals_for(bot.class_id, bot.level.max(1) as u32).2,
            |p| p.max_cp,
        );
        let pos = (bot.loc_x, bot.loc_y, bot.loc_z);
        let leg = bot_move_leg(bot, bot_visibility);
        if let std::collections::hash_map::Entry::Vacant(entry) =
            bot_visibility.tracked.entry(bot_id)
        {
            let alive = !bot.dead;
            let entry_cp=bot.carry_cp(max_cp,_now_epoch_ms as i64);
            let flags = FLAG_BOT | if alive { FLAG_ALIVE } else { 0 };
            let spec = EntitySpec {
                entity_id: entity,
                flags,
                hp: bot.hp.max(0.0) as f32,
                max_hp: bot.max_hp.max(1.0) as f32,
                mp: bot.mp.max(0.0) as f32,
                max_mp: bot.max_mp.max(1.0) as f32,
                cp: if alive { entry_cp as f32 } else { 0.0 },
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
            if alive && bot.servitor.is_some(){show_summons.push(idx);}
            entry.insert(BotTrack {
                last_target: leg,
                last_pos: Some(pos),
                last_store: store_state,
                was_dead: bot.dead,
                regen_at_ms: _now_epoch_ms.saturating_add(REGEN_INTERVAL_MS),
                head,
                cp: if alive { entry_cp } else { 0.0 },
                max_cp,
            });
            changed = true;
            continue;
        }
        // Existing tracked bot: refresh position, vitals, flags and events.
        let (last_target, last_pos, was_dead, mut head, mut cp, mut max_cp_tracked) = {
            let track = &bot_visibility.tracked[&bot_id];
            (
                track.last_target,
                track.last_pos,
                track.was_dead,
                track.head,
                track.cp,
                track.max_cp,
            )
        };
        // Track max CP changes (level-up/class change) so the StatusUpdate and
        // hot entity stay in sync; full CP follows a raised cap.
        if (max_cp - max_cp_tracked).abs() > f64::EPSILON {
            let was_full = (cp - max_cp_tracked).abs() <= f64::EPSILON;
            max_cp_tracked = max_cp;
            cp = if was_full { max_cp } else { cp.min(max_cp) };
        }
        // Rebuild a depleted CP pool from its last paid hit or resurrection,
        // including time spent out of sight. An encounter owns its CP until release.
        if cp < max_cp_tracked && !bot.dead && bot.activity != "pvp"
            && bot.extra_stats.contains_key("nativeCpAt")
        {
            cp = cp.max(bot.carry_cp(max_cp_tracked,_now_epoch_ms as i64));
        }
        let snap = hot_world.get_entity(entity);
        let alive = !bot.dead;
        let reviving = was_dead && alive;
        let want_flags = FLAG_BOT | if alive { FLAG_ALIVE } else { 0 };
        if let Some(snap) = snap {
            if (snap.flags & (FLAG_ALIVE | FLAG_BOT)) != (want_flags & (FLAG_ALIVE | FLAG_BOT)) {
                let _ = hot_world.set_flags(entity, want_flags);
            }
            // A corpse may have moved since the last visibility pass. Restart
            // positions are authoritative even when a bot returns to the same flag.
            if reviving || last_pos != Some(pos) {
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
        // Movement leg changes (MoveToLocation / StopMove).
        if let Some(target) = leg.filter(|target| last_target != Some(*target)) {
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
        } else if leg.is_none() && last_target.is_some() {
            if !bot.dead {
                // Close at the exact target when the bot reached it; otherwise
                // stop where it stands (e.g. a merchant that never walks).
                let at_target = bot.activity != "merchant"
                    && bot.loc_z.abs_diff(bot.target_z) <= 96
                    && bot.route.is_empty()
                    && flat_dist(
                        f64::from(bot.loc_x),
                        f64::from(bot.loc_y),
                        f64::from(bot.target_x),
                        f64::from(bot.target_y),
                    ) <= 64.0;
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
            if let Some(ci) =
                bot_char_info_from(bots, by_id, &bot_visibility.views, hot_world, bot_id,
                    (sim.olympiad.noblesse_chars.contains(&bot_id), sim.olympiad.active_heroes.contains(&bot_id)))
            {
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
    {
        let tracked = &bot_visibility.tracked;
        bot_visibility
            .retaliation
            .retain(|id, _| tracked.contains_key(id));
    }
    for id in hide_summons {
        super::visible_servitors::hide(world_data,state,id,outbound);
    }
    for idx in show_summons {
        super::visible_servitors::show(world_data,state,idx,_now_epoch_ms,state.now_ms(),outbound);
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
    let mut expired = Vec::new();
    for (&conn_id, session) in &state.sessions {
        if session.bot_dialogue.expired_sale(state, conn_id) {
            expired.push(conn_id);
        }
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
    for cid in expired {
        if let Some(session) = state.sessions.get_mut(&cid) {
            session.bot_dialogue.forget_sale();
        }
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
    let bot = &state.sim.living.bots[idx];
    let Some((store_type, title)) = bot_store_state(bot) else {
        return false;
    };
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.viewed_manufacture_crafter = None;
    }
    if store_type == 5 {
        if !super::workshop::open(world_data, store, state, conn_id, buyer_id, bot_id, outbound) {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
        return true;
    }
    let bot = bot.clone();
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
            let merchant_adena = if afk_shop.city.is_some() {
                i64::from(i32::MAX)
            } else {
                afk_shop.escrow_adena.max(0).saturating_add(bot.adena.max(0))
            };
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
        let mut city_receipt = None;
        let new_revision = {
            let Ok(mut guard) = store.lock() else {
                reject(state, outbound);
                return;
            };
            let Some(buyer_ch) = guard.character_by_id(buyer_id) else {
                reject(state, outbound);
                return;
            };
            if total_adena(&buyer_ch.items) < total
                || (afk_shop.city.is_none() && !(0..=i64::from(i32::MAX) - total).contains(&bot.adena))
            {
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
            let settled = if let Some(name) = afk_shop.city {
                use crate::persistence::city::{CityTrade, Basket};
                guard.settle_city_trade(CityTrade {
                    player: buyer_id, merchant: seller_id, name, revision: afk_shop.revision,
                    lines: &afk_shop.lines, debits: &line_debits, total, now: now_ms,
                }, Basket::Buy).map(|ledger| {
                    city_receipt = Some(ledger);
                    afk_shop.revision + 1
                })
            } else {
                guard.settle_bot_afk_sell_store(
                    buyer_id,
                    seller_id,
                    afk_shop.shop_id,
                    afk_shop.revision,
                    total,
                    &line_debits,
                    &grants,
                    all_empty,
                    now_ms,
                )
            };
            match settled {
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
            if let Some(ledger) = city_receipt {
                bot_state.extra_stats.insert("nativeCityStore".into(), ledger);
            } else {
                bot_state.adena = bot_state.adena.saturating_add(total);
            }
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
        if afk_shop.city.is_none() {
            let name = state.sessions.get(&conn_id).and_then(|s| s.actor.as_ref())
                .map_or("", |a| a.name.as_str());
            state.sim.living.player_market_receipt(&bot, buyer_id, name, &line_debits, now_ms);
        }
        if all_empty && !state.sim.living.return_dealer_to_seat(idx, now_ms) {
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
        super::companions::record(state, seller_id, buyer_id, super::living_world::Interaction::TradeCompleted);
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
    // A player may still hold a window from a pre-escrow save. Fence the
    // previous snapshot and commit both wallets, quantity and item together.
    state.sim.living.flush_persist_barrier();
    let now_ms = state.epoch_now_ms();
    {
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
        let grant = AddItemSpec {
            self_id: listing.self_id,
            name: item_name,
            amount,
            enchant: 0,
            slot: wire.map_or(0, |w| w.slot as i32),
            stackable,
        };
        if guard.buy_merchant_lot(buyer_id, seller_id, listing.count, listing.price, bot.adena, grant, now_ms).is_err() {
            clear_bot_trade(state, conn_id);
            reject(state, outbound);
            return;
        }
    }
    state.sim.living.chatter.buyers.note(listing.self_id,buyer_id,now_ms);
    let remaining_stock = listing.count - amount;
    let sold_out = remaining_stock <= 0;
    if let Some(bot_state) = state.sim.living.bots.get_mut(idx) {
        bot_state.adena = bot_state.adena.saturating_add(total);
        bot_state.market_stock = Some(remaining_stock);
        if sold_out {
            bot_state.market_revision = bot_state.market_revision.saturating_add(1);
            bot_state.merchant_title = None;
            bot_state.activity = "resting".into();
            bot_state.activity_started_ms = now_ms;
            super::living_world::reset_bot_resolve_window(bot_state, now_ms);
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
    super::companions::record(state, seller_id, buyer_id, super::living_world::Interaction::TradeCompleted);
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
    let from_wallet = if afk_shop.city.is_some() { 0 } else { total - from_escrow };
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
    let mut city_receipt = None;
    let new_revision = {
        let Ok(mut guard) = store.lock() else {
            reject(state, outbound);
            return;
        };
        let settled = if let Some(name) = afk_shop.city {
            use crate::persistence::city::{CityTrade, Basket};
            guard.settle_city_trade(CityTrade {
                player: seller_id, merchant: buyer_id, name, revision: afk_shop.revision,
                lines: &afk_shop.lines, debits: &line_debits, total, now: now_ms,
            }, Basket::Sell(&consumes)).map(|ledger| {
                city_receipt = Some(ledger);
                afk_shop.revision + 1
            })
        } else {
            guard.settle_bot_afk_buy_store(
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
            )
        };
        match settled {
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
        if let Some(ledger) = city_receipt {
            bot_state.extra_stats.insert("nativeCityStore".into(), ledger);
        }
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
    if afk_shop.city.is_none() {
        let name = state.sessions.get(&conn_id).and_then(|s| s.actor.as_ref())
            .map_or("", |a| a.name.as_str());
        state.sim.living.player_market_receipt(&bot, seller_id, name, &line_debits, now_ms);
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
    super::companions::record(state, buyer_id, seller_id, super::living_world::Interaction::TradeCompleted);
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
    super::companions::speech::addressed(state, conn_id, bot_id, text, outbound);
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
                regen_at_ms: 0,
                head: 0,
                cp,
                max_cp,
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

    pub(in crate::game_server::bots) fn empty_state(world: &LoadedWorldData) -> WorldState {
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

    pub(in crate::game_server::bots) fn add_tracked_bot(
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
            pulls: None,
            profile: None,
            flag_until_ms: 0,
            relations: None,
            persona: None,
            history: Default::default(),
            ground: Default::default(),
            risk: Default::default(),
            buffs: Default::default(),
            bag: Default::default(),
            commissions: Vec::new(),
            warehouse: None,
            project_stock: None,
            errand: None,
            next_review_ms: 0,
            decisions: Default::default(),
            recruit_review: None,
            agreement: None,
            shot_budget: Default::default(),
            provisions: None,
            servitor: None,
            hunt: None,
            learning: None,
            spacing: 0.,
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
            order_wait_until_ms: 0,
            next_resolve_ms: 0,
            last_resolved_ms: 0,
            activity_started_ms: 0,
            clan_id: 0,
            karma: 0,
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
            ambition: None,
            courier: None,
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
                regen_at_ms: 0,
                head: 0,
                cp: max_cp,
                max_cp,
            },
        );
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_bots
            .insert(BOT_ID);
    }

    pub(in crate::game_server::bots) fn packets(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_approaching_bot_only_delivers_combat_to_an_in_world_viewer_who_knows_it() {
        let mut state = empty_state(&real_world_data());
        let mut out = Vec::new();
        let mut viewer = ConnSession::new([0; 8]);
        viewer.phase = ConnPhase::InWorld;
        state.sessions.insert(1, viewer);
        broadcast_bot_packet_in_state(&mut state, BOT_ID, &[0x05, 1], &mut out);
        broadcast_bot_packet_in_state(&mut state, BOT_ID, &[0x48, 1], &mut out);
        assert!(out.is_empty());
        state.sessions.get_mut(&1).unwrap().known_bots.insert(BOT_ID);
        broadcast_bot_packet_in_state(&mut state, BOT_ID, &[0x05, 2], &mut out);
        broadcast_bot_packet_in_state(&mut state, BOT_ID, &[0x48, 2], &mut out);
        broadcast_bot_packet_in_state(&mut state, BOT_ID, &[0x01, 2], &mut out);
        assert_eq!(out.len(), 3);
        let w = &state.sim.living.work;
        assert_eq!((w.bot_attack_packets, w.bot_skill_packets), (1, 1));
        assert_eq!((w.bot_unseen_attacks, w.bot_unseen_skills), (1, 1));
    }

    #[test]
    fn committed_title_survives_rebuilding_a_party_view_without_the_writer() {
        let world = real_world_data();
        let mut state = empty_state(&world);
        add_tracked_bot_class(&mut state, &world, -71318, 258271, -3104, 0, None);
        let mut out = Vec::new();
        refresh_bot_clan_view(&mut state, BOT_ID, 41, &mut out);
        refresh_bot_title(&mut state, BOT_ID, "West Gate", &mut out);

        let rebuild = |state: &mut WorldState, expected: &str| {
            let l = &mut state.sim.living;
            l.bot_visibility.invalidate_view(BOT_ID);
            let bot = &l.bots[0];
            let view = build_bot_view_no_store(bot, &world);
            l.bot_visibility.cache_actor(bot, view);
            assert_eq!(l.bot_visibility.views[&BOT_ID].view.title, expected);
        };
        rebuild(&mut state, "West Gate");
        refresh_bot_title(&mut state, BOT_ID, "Dawn Watch", &mut out);
        rebuild(&mut state, "Dawn Watch");
        refresh_bot_clan_view(&mut state, BOT_ID, 52, &mut out);
        rebuild(&mut state, "");
        refresh_bot_clan_view(&mut state, BOT_ID, 41, &mut out);
        rebuild(&mut state, "");
        refresh_bot_title(&mut state, BOT_ID, "Old", &mut out);
        refresh_bot_title(&mut state, BOT_ID, "", &mut out);
        rebuild(&mut state, "");
    }

    fn simulate_flagged_attack(state: &mut WorldState, bot_id: u32, player_id: u32) {
        let conn = state.char_to_conn[&i64::from(player_id)];
        state.sessions.get_mut(&conn).unwrap().pvp_flag_until_ms = u64::MAX / 2;
        notify_bot_attacked(state, bot_id, player_id);
    }

    fn paid_response(class: u32, active: i32) -> WorldState {
        use crate::game_server::bots::profile;
        let world = real_world_data();
        let mut state = empty_state(&world);
        add_tracked_bot_class(&mut state, &world, -71318, 258271, -3104, class, None);
        let b = &mut state.sim.living.bots[0];
        let kit = profile::Kit {
            items: starter_fallback_items(&world, class, 5),
            skills: if active != 0 {
                vec![(active, 1, false)]
            } else {
                Vec::new()
            },
        };
        profile::refresh(b, &world, kit, &[], true);
        let v = build_bot_view_no_store(b, &world);
        state.sim.living.bot_visibility.views.insert(BOT_ID, v);
        simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
        state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap()
            .next_action_ms = 0;
        state
    }

    fn ammunition(b: &mut BotState, id: u32, n: i64) {
        b.bag.push(AddItemSpec {
            self_id: id,
            amount: n,
            enchant: 0,
            name: String::new(),
            slot: 0,
            stackable: true,
        });
    }

    #[test]
    fn retaliation_bow_cannot_fire_without_an_arrow_and_charges_once() {
        for stocked in [false, true] {
            let mut state = paid_response(0, 0);
            let view = state
                .sim
                .living
                .bot_visibility
                .views
                .get_mut(&BOT_ID)
                .unwrap();
            view.view.combat.weapon_kind = l2_hot_combat_core::WeaponKind::Bow;
            let b = &mut state.sim.living.bots[0];
            let ammo = &mut b.profile.as_mut().unwrap().ammo;
            ammo.rank = "d";
            ammo.soul = 2;
            ammo.arrow = 1341;
            ammo.bow_mp = 2.;
            if stocked {
                ammunition(b, 1341, 1)
            }
            ammunition(b, 1463, 4);
            let before = state.hot_world.get_entity(BOT_ID as u32).unwrap().mp;
            let mut out = Vec::new();
            tick_bot_combat(&mut state, &mut out);
            let b = &state.sim.living.bots[0];
            assert_eq!(b.spare(1341), 0);
            assert_eq!(b.spare(1463), if stocked { 2 } else { 4 });
            assert_eq!(
                state.hot_world.get_entity(BOT_ID as u32).unwrap().mp,
                before - if stocked { 2. } else { 0. }
            );
            assert_eq!(packets(&out).iter().any(|p| p.first() == Some(&5)), stocked);
            assert_eq!(state.sim.living.work.arrows_used, u64::from(stocked));
            assert_eq!(state.sim.living.work.pvp_out_of_arrows, u64::from(!stocked));
        }
    }

    #[test]
    fn retaliation_pays_learned_magic_on_start_and_loses_distant_target() {
        let mut state = paid_response(10, 1177);
        let b = &mut state.sim.living.bots[0];
        let ammo = &mut b.profile.as_mut().unwrap().ammo;
        ammo.rank = "d";
        ammo.spirit = 2;
        ammunition(b, 3948, 4);
        let mut out = Vec::new();
        tick_bot_combat(&mut state, &mut out);
        let entry = &state.sim.living.bot_visibility.retaliation[&BOT_ID];
        let pending = entry.pending.as_ref().expect("learned direct spell");
        assert!(pending.shots.blessed_spiritshot);
        assert_eq!(pending.skill.skill_id, 1177);
        let b = &state.sim.living.bots[0];
        assert!(!b.buffs.available(1177, state.epoch_now_ms() as u64));
        let pay = b.mp;
        assert_eq!(b.spare(3948), 2);
        state
            .hot_world
            .set_position(PLAYER_ID as u32, -77000., 258271., -3104.);
        let entry = state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap();
        entry.pending.as_mut().unwrap().land_at_ms = 0;
        out.clear();
        tick_bot_combat(&mut state, &mut out);
        assert!(packets(&out).iter().all(|p| p.first() != Some(&0x54)));
        assert_eq!(state.sim.living.work.pvp_failed_casts, 1);
        assert_eq!(state.sim.living.bots[0].spare(3948), 2);
        assert_eq!(state.sim.living.bots[0].mp, pay);
    }

    #[test]
    fn retaliation_releases_a_learned_physical_skill_once() {
        let mut state = paid_response(0, 3);
        let mut out = Vec::new();
        tick_bot_combat(&mut state, &mut out);
        let entry = state
            .sim
            .living
            .bot_visibility
            .retaliation
            .get_mut(&BOT_ID)
            .unwrap();
        let pending = entry.pending.as_mut().expect("Power Strike");
        assert!(!pending.skill.magic);
        assert_eq!(pending.skill.skill_id, 3);
        pending.land_at_ms = 0;
        let mp = state.sim.living.bots[0].mp;
        tick_bot_combat(&mut state, &mut out);
        assert_eq!(state.sim.living.work.pvp_spells, 1);
        assert_eq!(state.sim.living.bots[0].mp, mp);
        assert!(
            state
                .sim
                .living
                .bot_visibility
                .retaliation
                .get(&BOT_ID)
                .is_none_or(|entry| entry.pending.is_none())
        );
    }

    #[test]
    fn retaliation_marks_the_actual_attacker_and_remembers_a_player_once() {
        use super::super::living_world::Interaction;
        let world=LoadedWorldData::minimal_builtin();
        let mut state=empty_state(&world);
        add_tracked_bot(&mut state,&world,-71338+20,258271,-3104,None);
        for _ in 0..4{simulate_flagged_attack(&mut state,BOT_ID as u32,PLAYER_ID as u32);}
        let now=state.epoch_now_ms();
        let bot=&state.sim.living.bots[0];
        assert_eq!(bot.flag_until(),0);
        let memory=bot.feelings_for(PLAYER_ID,now).unwrap();
        assert!((memory.hostility-6.).abs()<0.0001);
        state.sim.living.bot_visibility.retaliation.get_mut(&BOT_ID).unwrap().next_action_ms=0;
        let mut out=vec![];
        tick_bot_combat(&mut state,&mut out);
        assert!(state.sim.living.bots[0].flag_until()>now);
        assert!(bot_relation_attackable(&state,0,BOT_ID));
        let _=crate::game_server::combat::apply_damage(&mut state,PLAYER_ID as u32,BOT_ID as u32,1_000_000,0,&mut out);
        let bot=&state.sim.living.bots[0];
        assert!(bot.dead);
        assert_eq!(bot.flag_until(),0);
        assert_eq!(bot.last_interaction(PLAYER_ID).unwrap().0,Interaction::Killed);
        assert!((bot.feelings_for(PLAYER_ID,state.epoch_now_ms()).unwrap().hostility-18.).abs()<0.001);
    }

    #[test]
    fn bot_retaliation_melee_attack_damage_death_and_revive_broadcast() {
        let world = LoadedWorldData::minimal_builtin();
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71338 + 20, 258271, -3104, None);
        simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
            uses_magic_formula: true,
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
        simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
            uses_magic_formula: true,
            rolls_magic: false,
            base_hit_time,
            static_hit_time: true,
            base_reuse,
            static_reuse: true,
            mp_cost: 5.0,
            range: 600.0,
        }
    }

    #[test]
    fn disarmed_profile_stays_unarmed_when_visible() {
        use crate::game_server::bots::profile;
        let world = real_world_data();
        let mut bot = make_test_bot(&world, 0, 0, 0, 0);
        assert!(!starter_fallback_items(&world, 0, 1).is_empty());
        let kit = profile::Kit { items: vec![], skills: vec![(217, 8, true)] };
        profile::refresh(&mut bot, &world, kit, &[], true);
        let record = profile::character(&bot, vec![], vec![(217, 8)]);
        let loaded = build_bot_view_from(&bot, &world, Some(record), &[]);
        let cached = build_bot_view_no_store(&bot, &world);
        for view in [loaded.view, cached.view] {
            assert_eq!(view.paperdoll[7].self_id, 0);
            assert_eq!(view.combat.weapon_kind, l2_hot_combat_core::WeaponKind::Unarmed);
            assert_eq!(view.combat.p_atk, bot.profile.as_ref().unwrap().stats.p_atk);
        }
    }

    // Legacy bots can have no persisted skills, so mage bots must derive an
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
        simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
        simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
        simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
        simulate_flagged_attack(&mut state, BOT_ID as u32, SECOND_PLAYER_ID as u32);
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

    #[test]
    fn a_checkpoint_does_not_hold_visibility_or_rebuild_the_same_pending_view_forever() {
        let world = LoadedWorldData::minimal_builtin();
        let (dir,store) = temp_store("display-retry");
        let mut state = empty_state(&world);
        add_tracked_bot(&mut state, &world, -71318, 258271, -3104, None);
        state.sim.living.bot_visibility.invalidate_stats(BOT_ID);
        let writing = store.lock().unwrap();
        sync_visible_bots(&world,&store,&mut state,0,3200.,&mut vec![]);
        assert!(state.sim.living.bot_visibility.views[&BOT_ID].needs_display);
        assert!(state.hot_world.get_entity(BOT_ID as u32).is_some());
        let mut out=vec![];
        sync_visible_bots(&world,&store,&mut state,1,3200.,&mut out);
        assert!(!packets(&out).iter().any(|p|p.first()==Some(&0x03)));
        assert_eq!(state.sim.living.work.view_deferrals,2);
        drop(writing);
        sync_visible_bots(&world,&store,&mut state,2,3200.,&mut out);
        assert!(!state.sim.living.bot_visibility.views[&BOT_ID].needs_display);
        assert!(packets(&out).iter().any(|p|p.first()==Some(&0x03)));
        out.clear();
        sync_visible_bots(&world,&store,&mut state,3,3200.,&mut out);
        assert!(!packets(&out).iter().any(|p|p.first()==Some(&0x03)));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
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

    fn insert_store_owner(db_path: &std::path::Path) {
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
    }

    // The visitor and merchant both settle before the inventory refresh.
    #[test]
    fn bot_store_purchase_settles_buyer_and_bot_ledgers() {
        let world = LoadedWorldData::minimal_builtin();
        let (dir, store) = temp_store("h1-settle");
        insert_store_owner(&dir.join("world.sqlite"));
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
        {
            let life=store.lock().unwrap().load_bot_life_states();
            let row=life.iter().find(|row|row.character_id==BOT_ID).unwrap();
            assert_eq!(row.adena, listing.price);
            let stats: serde_json::Value=serde_json::from_str(&row.stats_json).unwrap();
            assert_eq!(stats["nativeMarketStock"], listing.count - 1);
        }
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
        simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
            simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
            simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
                uses_magic_formula: true,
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
            simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
        simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
        simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
        assert!(!bot_wants_move(&bot, false), "seated crafter must not walk");
        let pkt = encode_store_msg(bot.id as i32, 5, "OracleCraft");
        assert_eq!(pkt[0], 0xdb, "type-5 craft shop must encode RecipeShopMsg (0xdb)");

        // Negative control: closed craftShop does not advertise or block movement.
        bot.extra_stats.insert(
            "craftShop".to_string(),
            serde_json::json!({ "town": "Giran", "open": false, "title": "Closed" }),
        );
        assert_eq!(bot_store_state(&bot), None);
        assert_eq!(store_type_for_bot(&bot), 0);
        assert!(bot_wants_move(&bot, false));
        bot.move_ends_ms = 0;
        assert!(!bot_wants_move(&bot, false), "unapproved leg (move_ends_ms == move_started_ms) must not broadcast");
        bot.activity = "party_companion".to_string();
        assert!(bot_wants_move(&bot, false), "party_companion stays eligible even without move_ends_ms > move_started_ms");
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
            city: None,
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
        insert_store_owner(&db_path);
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
                city: None,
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
                city: None,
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
            simulate_flagged_attack(&mut state, BOT_ID as u32, PLAYER_ID as u32);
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
}
