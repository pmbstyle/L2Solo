//! A generated answer can select one action from a server-built menu.
//! No model text is parsed as a command, player name, skill or item ID.
//! The current session owns the menu. A newer message invalidates it.
use super::*;
use crate::game_server::GameRuntime;
use crate::game_server::bots::companions::{
    bargain::model as store_prices,
    direct,
    orders::{Motion, Overlay, Pull, Rules, Service},
    speech,
};
use l2_bot_ai_core::tools::{Action, Actor, Caller};
use l2_bot_ai_planning_core::party_companion_planning as movement;
use l2_bot_party_core::hot_tactics_pvp::OVERLAY_STANCES;
mod autonomous;
mod choices;
mod resources;

enum Order {
    Motion { all: bool, motion: Motion },
    Aid(Service),
    Nearby(Service),
    Rest,
    Resources(Box<resources::Request>),
    Candidates,
    Merchant(Box<store_prices::Plan>),
    Autonomous(Box<autonomous::Plan>),
    Equipment(gear::Action),
    Combat(policy::Change),
}

struct Choice {
    action: Action,
    meaning: String,
    order: Order,
}
impl Choice {
    fn key(&self) -> &'static str {
        if matches!(&self.order,Order::Autonomous(p) if matches!(p.as_ref(),autonomous::Plan::Visit))
        {
            "come_to_player"
        } else {
            self.action.key()
        }
    }
    fn new(action: Action, meaning: impl Into<String>, order: Order) -> Self {
        Self {
            action,
            meaning: meaning.into(),
            order,
        }
    }
}

// Compare typed values instead of hashing a world-wide change counter.
// Other regions can tick freely while a player is talking to a companion.
#[derive(PartialEq)]
struct View {
    hot: bool,
    region: (i32, i32, i32),
    equipment: Vec<(i64, u32, i64, i16, i32, bool)>,
    pending: Vec<(u32, i64)>,
    policy: Option<Overlay>,
    rules: Rules,
    motion: Motion,
    resting: bool,
}

impl View {
    fn snapshot(s: &WorldState, b: &BotState) -> Self {
        let orders = &s.sim.living.bot_visibility.orders;
        let grid = |x: i32| (x.saturating_add(12)).div_euclid(25);
        Self {
            hot: b.phase == "hot",
            region: (grid(b.loc_x), grid(b.loc_y), grid(b.loc_z)),
            equipment: b
                .profile
                .iter()
                .flat_map(|p| &p.kit.items)
                .map(|i| (i.id, i.self_id, i.amount, i.enchant, i.slot, i.equipped))
                .collect(),
            pending: b.bag.edits.iter().map(|d| (d.self_id, d.amount)).collect(),
            policy: orders.overlay(b.id).cloned(),
            rules: orders.rules(b.id),
            motion: orders.motion(b.id, s.epoch_now_ms()),
            resting: s
                .sim
                .living
                .bot_visibility
                .pve
                .get(&b.id)
                .is_some_and(|p| p.resting),
        }
    }
}

#[derive(PartialEq)]
struct Party {
    id: u64,
    leader: i64,
    roster: Vec<i64>,
}

struct Access<'a> {
    actor: Actor<'a>,
    caller: Caller,
    party: Option<Party>,
}
fn access<'a>(s: &WorldState, cid: u64, b: &'a BotState) -> Option<Access<'a>> {
    let session = s.sessions.get(&cid)?;
    let player = session.actor.as_ref()?.char_id;
    let store = store_prices::access(s, cid, b);
    let remote = b.phase == "cold" && b.activity == "hunting";
    if s.char_to_conn.get(&player) != Some(&cid)
        || (!remote && store.is_none() && (!session.known_bots.contains(&b.id) || b.phase != "hot"))
        || b.dead
        || b.hp <= 0.
        || b.karma > 0
        || b.errand.is_some()
        || s.sim.living.changing_kit(b.id)
        || s.char_to_conn.contains_key(&b.id)
    {
        return None;
    }
    let party = s
        .sim
        .parties
        .group_for_char(b.id)
        .filter(|(pid, g)| session.party_id == Some(*pid) && g.roster.contains(player))
        .map(|(id, g)| Party {
            id,
            leader: g.roster.leader(),
            roster: g.roster.members().to_vec(),
        });
    let companion = party.is_some() && b.activity == "party_companion";
    let negotiating = store == Some(true)
        || companion
            && crate::game_server::bots::companions::bargain::sale::model::active(s, cid, b.id);
    let kit = &b.profile.as_ref()?.tactics;
    Some(Access {
        actor: Actor {
            plan: if companion { "following" } else { &b.activity },
            companion,
            buffs: kit.buffs.iter().any(|v| !v.self_only),
            heals: kit.restores.iter().any(|v| !v.self_only && !v.mana),
            trading: session
                .active_trade
                .as_ref()
                .is_some_and(|t| t.partner_char_id == b.id),
            background_party: s.sim.living.hunting_party(b.id).is_some(),
            negotiating,
            negotiable_store: store.is_some(),
        },
        caller: Caller {
            online_player: true,
            leader: party.as_ref().is_some_and(|p| p.leader == player),
            owns_negotiation: negotiating,
        },
        party,
    })
}

pub(super) struct Menu {
    party: Option<Party>,
    view: View,
    choices: Vec<Choice>,
}

impl Menu {
    pub(super) fn offer(
        world: &LoadedWorldData,
        s: &WorldState,
        cid: u64,
        b: &BotState,
        channel: Channel,
        text: &str,
    ) -> Option<Self> {
        if matches!(channel, Channel::Clan(_)) {
            return None;
        }
        if b.phase == "cold" && !matches!(channel, Channel::Tell) {
            return None;
        }
        let auth = access(s, cid, b)?;
        let mut choices = if auth.actor.negotiable_store {
            if !matches!(channel, Channel::Tell) {
                return None;
            }
            let line = text.to_lowercase();
            let body = resources::body(&line, &b.name)?;
            let (action, meaning, terms) = store_prices::plan(s, cid, b, body)?;
            vec![Choice::new(
                action,
                meaning,
                Order::Merchant(Box::new(terms)),
            )]
        } else if !auth.actor.companion
            && matches!(channel, Channel::Local | Channel::Tell)
            && let Some(req) = autonomous::choice(s, cid, b, &text.to_lowercase())
        {
            vec![req]
        } else if b.phase == "hot" {
            choices::build(world, s, cid, b, &auth, text)
        } else {
            return None;
        };
        choices.retain(|c| {
            auth.actor
                .authorize(c.action, auth.caller, true, 1.)
                .is_ok()
        });
        if choices.is_empty() {
            return None;
        }
        Some(Self {
            party: auth.party,
            view: View::snapshot(s, b),
            choices,
        })
    }
    pub(super) fn actions(&self) -> Vec<&'static str> {
        let mut keys = Vec::new();
        for c in &self.choices {
            if !keys.contains(&c.key()) {
                keys.push(c.key());
            }
        }
        keys
    }
    pub(super) fn description(&self) -> Value {
        let list: Vec<_> = self
            .choices
            .iter()
            .enumerate()
            .map(|(i, c)| json!({"option": i+1,"action":c.key(),"meaning":c.meaning}))
            .collect();
        json!({"orders":list})
    }
    pub(super) fn len(&self) -> usize {
        self.choices.len()
    }

    fn select(self, s: &WorldState, j: &Utterance, d: &Decision) -> Result<Order, &'static str> {
        let b = j.current(s).ok_or("actor_changed")?;
        let auth = access(s, j.cid, b).ok_or("tool_unavailable")?;
        if self.party != auth.party {
            return Err("party_changed");
        }
        let index = usize::from(d.option)
            .checked_sub(1)
            .ok_or("invalid_choice")?;
        let choice = self
            .choices
            .into_iter()
            .nth(index)
            .filter(|c| c.key() == d.action)
            .ok_or("invalid_choice")?;
        let fresh = !choice.action.needs_fresh_state() || self.view == View::snapshot(s, b);
        auth.actor
            .authorize(choice.action, auth.caller, fresh, d.confidence)?;
        Ok(choice.order)
    }
}

// Only server-side outcomes are spoken. For a queued cast the combat
// loop owns the eventual response, including interruption and refund.
pub(super) fn execute(
    rt: &GameRuntime,
    s: &mut WorldState,
    j: &mut Utterance,
    d: &Decision,
    out: &mut Vec<crate::game_server::OutboundCmd>,
) -> Result<Option<String>, &'static str> {
    let menu = j.orders.take().ok_or("tool_unavailable")?;
    let order = menu.select(s, j, d)?;
    let (cid, id, text) = (j.cid, j.bot, j.question.as_str());
    let ru = Language::new(&s.sim.config.bot_population.speech_language, text).russian;
    let reply = match order {
        Order::Nearby(kind) => {
            return Ok(speech::nearby::apply(
                rt, s, cid, id, j.channel, text, kind, out,
            ));
        }
        Order::Aid(kind) => {
            return Ok(speech::request_aid(s, cid, id, j.channel, text, kind).map(str::to_string));
        }
        Order::Merchant(plan) => plan.apply(rt, s, cid, id, text)?,
        Order::Autonomous(plan) => plan.apply(rt, s, j, out)?,
        Order::Rest => {
            crate::game_server::bots::hot_bot_combat::rest::request(s, id, j.player, ru, out)
                .map(str::to_owned)
        }
        Order::Resources(req) => req.apply(rt, s, cid, id, ru, out)?,
        Order::Candidates => candidates::list(rt, s, cid, id, ru),
        Order::Equipment(change) => gear::apply(rt, s, cid, id, text, change),
        Order::Combat(change) => policy::apply(rt, s, cid, id, text, (change, None)),
        Order::Motion { all, mut motion } => {
            if let Motion::Regroup { ref mut until, .. } = motion {
                *until = s
                    .epoch_now_ms()
                    .saturating_add(movement::REGROUP_TTL_MS as i64);
            }
            let (pid, g) = s.sim.parties.group_for_char(id).ok_or("party_changed")?;
            if g.roster.leader() != j.player || s.sessions[&cid].party_id != Some(pid) {
                return Err("not_authorized");
            }
            let roster = if all {
                g.roster
                    .members()
                    .iter()
                    .copied()
                    .filter(|id| s.sim.living.by_id.contains_key(id))
                    .collect::<Vec<_>>()
            } else {
                vec![id]
            };
            if roster.is_empty()
                || roster.iter().any(|id| {
                    let b = &s.sim.living.bots[s.sim.living.by_id[id]];
                    b.activity != "party_companion"
                        || b.dead
                        || b.hp <= 0.
                        || b.karma > 0
                        || b.errand.is_some()
                        || b.phase != "hot"
                        || s.char_to_conn.contains_key(id)
                })
            {
                return Err("tool_unavailable");
            }
            for member in roster {
                direct(s, member, j.player, motion);
            }
            let (en, rus) = match (all, motion) {
                (true, Motion::Hold) => ("We're holding here.", "Остаёмся здесь."),
                (_, Motion::Hold) => ("Holding this position.", "Остаюсь здесь."),
                (_, Motion::Follow) => ("Following you again!", "Иду за тобой!"),
                (_, Motion::Regroup { .. }) => ("We're regrouping.", "Собираемся у тебя."),
            };
            Some(if ru { rus } else { en }.into())
        }
    };
    reply.map(Some).ok_or("tool_unavailable")
}
