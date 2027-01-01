//! Clan-owned field assignments. Travel, party ownership, combat and loot
//! use the ordinary systems. No timed roll can mint a proof or kill an enemy.
use super::*;
use l2_clan_core::war;
use serde::{Deserialize, Serialize};
mod intel;
mod manual;
mod movement;
mod roster;
pub(in crate::game_server) use intel::observe_players;
use intel::{Point, Sighting, loc, near};

const MARK: u32 = 1419;
const QUEEN: u32 = 12079;
const ITEM: &str = "nativeOrderItem";
const ORDER: &str = "nativeClanOrder";
const DUTY: &str = "nativeClanDuty";
const LAST_WAR: &str = "nativeWarReturn";
const LAST_MARK: &str = "nativeMarkReturn";
const RETRY: i64 = 5000;
const CLEAR: i64 = 60_000;

#[derive(Default)]
pub(in crate::game_server::bots::living_world) struct Board {
    grid: intel::Grid,
    rules: manual::Rules,
    next: i64,
    check: i64,
    cursor: usize,
    queens: Vec<usize>,
    active: std::collections::BTreeMap<i64, Order>,
    waiting: VecDeque<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Destination {
    key: String,
    loc: Point,
}
impl Destination {
    fn center(s: &BotSpot) -> Point {
        (s.x, s.y, s.z)
    }
    fn on_field(s: &BotSpot, p: Point) -> bool {
        let c = Self::center(s);
        let radius = (s.spacing * 2.).clamp(900., 3000.);
        c.2.abs_diff(p.2) <= 300
            && (c.0 as f64 - p.0 as f64).hypot(c.1 as f64 - p.1 as f64) <= radius
    }
    fn home(s: &BotSpot, p: Point) -> Self {
        Self {
            key: s.key.clone(),
            loc: if Self::on_field(s, p) {
                p
            } else {
                Self::center(s)
            },
        }
    }
    fn get(&self, l: &LivingWorld) -> Option<BotSpot> {
        let mut s = l.hunt_index.saved(&l.spots, &self.key)?.clone();
        if !Self::on_field(&s, self.loc) {
            return None;
        }
        (s.x, s.y, s.z) = self.loc;
        Some(s)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct Order {
    clan: i64,
    party: String,
    members: Vec<i64>,
    /// A Blood Mark order has no enemy sighting.
    enemy: Option<Sighting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task: Option<manual::Mission>,
    home: Destination,
    target: Destination,
    started: i64,
    expires: i64,
    returning: bool,
    quiet_since: Option<i64>,
}
impl Order {
    fn enemy_id(&self) -> Option<i64> {
        self.enemy.as_ref().map(|r| r.enemy_clan_id)
    }
    fn cooldown(&self) -> &'static str {
        if self.enemy.is_some() {
            LAST_WAR
        } else {
            LAST_MARK
        }
    }
    fn restore(&mut self, now: i64) {
        let shift = self.started.saturating_sub(now).max(0);
        self.started = self.started.saturating_sub(shift);
        self.expires = self.expires.saturating_sub(shift);
        self.quiet_since = self.quiet_since.map(|v| v.min(now));
    }
}
impl BotState {
    pub(in crate::game_server) fn clan_duty(&self) -> bool {
        self.courier.is_some() || self.on_ambition() || self.extra_stats.contains_key(DUTY)
    }
    pub(in crate::game_server::bots) fn war_patrol(&self) -> bool {
        self.clan_id > 0 && self.extra_stats.contains_key("nativeWarMobilized")
    }
    fn on_duty(&self, party: &str) -> bool {
        self.extra_stats.get(DUTY).and_then(Value::as_str) == Some(party)
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn restore_campaigns(&mut self, now: i64) {
        self.campaign = Board::default();
        self.campaign.queens = self
            .spots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (s.npc_id == QUEEN).then_some(i))
            .collect();
        for b in &self.bots {
            let Some(data) = b.extra_stats.get(ORDER) else {
                continue;
            };
            let Ok(mut order) = serde_json::from_value::<Order>(data.clone()) else {
                continue;
            };
            if order.clan <= 0
                || !(2..=9).contains(&order.members.len())
                || order
                    .task
                    .as_ref()
                    .map_or(order.members.len() < 3, |t| !t.valid(&order))
                || order.members[0] != b.id
                || !order.party.starts_with("native_party_")
                || !b.on_duty(&order.party)
                || order.members.iter().collect::<HashSet<_>>().len() != order.members.len()
            {
                continue;
            }
            order.restore(now);
            self.campaign.active.entry(order.clan).or_insert(order);
        }
        let manual: Vec<_> = self
            .campaign
            .active
            .values()
            .filter(|op| op.task.is_some())
            .map(|op| op.clan)
            .collect();
        for clan in manual {
            self.wake_order(clan);
        }
        for b in &mut self.bots {
            if !b.clan_duty() && !b.extra_stats.contains_key(ORDER) {
                continue;
            }
            if !self
                .campaign
                .active
                .values()
                .any(|o| b.on_duty(&o.party) && o.members.contains(&b.id))
            {
                b.extra_stats.remove(ORDER);
                b.extra_stats.remove(ITEM);
                b.extra_stats.remove(DUTY);
                b.extra_stats.remove("nativeWarMobilized");
            }
        }
    }

    pub(in crate::game_server::bots::living_world) fn advance_campaigns(
        &mut self,
        world: &LoadedWorldData,
        cfg: &SimulationConfig,
        store: &Mutex<WorldStore>,
        now: i64,
    ) {
        if now >= self.campaign.check && !self.campaign.active.is_empty() {
            self.campaign.check = now.saturating_add(1000);
            let mut active = std::mem::take(&mut self.campaign.active);
            active.retain(|_, op| self.advance_order(world, cfg, op, now));
            self.campaign.active = active;
        }
        if self.clans.is_empty()
            || !cfg.bot_population.enabled
            || !cfg.bot_population.background_party_enabled
            || !cfg.clan_simulation.enabled
        {
            self.campaign.waiting.clear();
            return;
        }
        if now < self.campaign.next {
            return;
        }
        self.campaign.next = now.saturating_add(RETRY);
        let limit = cfg.clan_wars.max_active_operations;
        let mut examined = 0;
        while examined < self.clans.len().min(4) {
            let slot = self.campaign.cursor % self.clans.len();
            self.campaign.cursor = slot + 1;
            examined += 1;
            let c = &self.clans[slot];
            if (c.level == 2 || (cfg.clan_wars.enabled && !c.at_war_with.is_empty()))
                && !self.campaign.active.contains_key(&c.id)
                && !self.campaign.waiting.contains(&c.id)
            {
                self.campaign.waiting.push_back(c.id)
            }
        }
        let mut tries = self.campaign.waiting.len().min(4);
        while tries > 0 {
            tries -= 1;
            let Some(id) = self.campaign.waiting.pop_front() else {
                break;
            };
            let Some(index) = self.clans.iter().position(|c| c.id == id) else {
                continue;
            };
            let Some(order) = self.plan_order(index, cfg, now) else {
                continue;
            };
            let war = order.enemy.is_some();
            if self
                .campaign
                .active
                .values()
                .filter(|o| o.task.is_none() && o.enemy.is_some() == war)
                .count()
                >= limit
            {
                self.campaign.waiting.push_front(id);
                break;
            }
            let Ok(mut db) = store.try_lock() else {
                self.campaign.waiting.push_front(id);
                break;
            };
            if !self.inventory_ready() {
                self.campaign.waiting.push_front(id);
                break;
            }
            let result = self.deploy(index, order, &mut db, now);
            drop(db);
            if let Err(e) = result {
                self.finance_failure(id, &e)
            }
            break;
        }
    }
}

impl Board {
    pub(in crate::game_server::bots::living_world) fn track(&mut self, i: usize, b: &BotState) {
        self.grid.track(i, b)
    }
}
