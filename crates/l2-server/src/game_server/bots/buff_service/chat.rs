//! C4 .buff quotation. A quote lives only as long as its customer's trade.
//! Spell IDs and ranks are rechecked against the actual learned loadout.
use super::*;
use crate::game_server::{bots::bot_visibility, *};
use l2_bot_ops_core::bot_roles::{ActorRoleInput, infer_role};
use l2_c4_protocol::game_responses::{ConsoleParam, encode_console_text, encode_speak};
use l2_hot_world_core::{EntitySnapshot, FLAG_ALIVE, FLAG_COMBAT, FLAG_MOVING};

const LIMIT: f64 = 900.;
const BUSY: &str = "The buffer is busy.";
const CLOSER: &str = "Come closer to the buffer.";
const MISSING: &str = "I have no useful missing buffs for you.";
const CHOOSE: &str = "Select a nearby buffer and type .buff.";
const COMBAT: &str = "Buff service is unavailable during combat.";

#[derive(Debug, Clone)]
pub(in crate::game_server) struct Quote {
    pub player: i64,
    pub seller: i64,
    pub price: i64,
    pub(super) spells: Vec<(u32, i32)>,
    expires: u64,
}

pub(super) fn reply(
    state: &mut WorldState,
    conn: u64,
    seller: i64,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) {
    let line = if let Some(&idx) = state.sim.living.by_id.get(&seller)
        && state
            .sessions
            .get(&conn)
            .is_some_and(|s| s.known_bots.contains(&seller))
    {
        encode_speak(
            seller as i32,
            CHAT_TELL,
            &state.sim.living.bots[idx].name,
            text,
        )
    } else {
        encode_console_text(614, &[ConsoleParam::Text(text), ConsoleParam::Text("")])
    };
    queue_send(&mut state.sessions, conn, &line, out);
}

pub(super) struct Pair {
    pub slot: usize,
    pub from: EntitySnapshot,
    pub to: EntitySnapshot,
    pub distance: f64,
}

pub(super) fn pair(
    state: &WorldState,
    conn: u64,
    player: i64,
    seller: i64,
) -> Result<Pair, &'static str> {
    let l = &state.sim.living;
    let s = state.sessions.get(&conn).ok_or(CHOOSE)?;
    if s.phase != ConnPhase::InWorld
        || s.actor.as_ref().is_none_or(|a| a.char_id != player)
        || state.char_to_conn.get(&player) != Some(&conn)
        || !s.known_bots.contains(&seller)
        || !l.bot_visibility.is_tracked(seller)
        || state.char_to_conn.contains_key(&seller)
    {
        return Err(CHOOSE);
    }
    bodies(state, player, seller)
}

pub(super) fn bodies(state: &WorldState, player: i64, seller: i64) -> Result<Pair, &'static str> {
    let l = &state.sim.living;
    let slot = *l.by_id.get(&seller).ok_or(CHOOSE)?;
    let b = &l.bots[slot];
    if !provider(b) || b.dead || b.hp <= 0. || b.phase != "hot" {
        return Err(CHOOSE);
    }
    if is_seated_bot(b)
        || b.errand.is_some()
        || b.party_id.is_some()
        || state.sim.parties.group_for_char(seller).is_some()
        || matches!(
            b.activity.as_str(),
            "pk_hunting" | "pvp" | "raid" | "siege" | "shopping" | "traveling" | "party_companion"
        )
        || l.bot_visibility.is_retaliating(seller)
        || l.bot_visibility.is_pve_active(seller)
            && !crate::game_server::bots::hot_bot_combat::arrival::serving(state, seller, player)
    {
        return Err(BUSY);
    }
    let from = state.hot_world.get_entity(seller as u32).ok_or(CHOOSE)?;
    let to = state.hot_world.get_entity(player as u32).ok_or(CHOOSE)?;
    if [from, to]
        .iter()
        .any(|s| s.flags & (FLAG_ALIVE | FLAG_COMBAT) != FLAG_ALIVE || s.hp <= 0.)
    {
        return Err(COMBAT);
    }
    if from.flags & FLAG_MOVING != 0 {
        return Err(BUSY);
    }
    let distance = (from.x - to.x).hypot(from.y - to.y).hypot(from.z - to.z) as f64;
    if !distance.is_finite() || distance > LIMIT {
        return Err(CLOSER);
    }
    Ok(Pair {
        slot,
        from,
        to,
        distance,
    })
}

pub(super) fn recipient(s: &ConnSession, wall: u64) -> Option<Recipient<'_>> {
    let a = s.actor.as_ref()?;
    let role = infer_role(&ActorRoleInput {
        class_id: Some(a.class_id as i64),
        level: Some(a.level as f64),
        bot_character_id: None,
    });
    Some(Recipient {
        role,
        shield: a.combat.shield_p_def > 0.,
        effects: &s.effects,
        clock: wall,
    })
}

fn quote(
    world: &LoadedWorldData,
    state: &WorldState,
    conn: u64,
    seller: i64,
) -> Result<Quote, &'static str> {
    let s = state.sessions.get(&conn).ok_or(CHOOSE)?;
    let a = s.actor.as_ref().ok_or(CHOOSE)?;
    let player = a.char_id;
    let pair = pair(state, conn, player, seller)?;
    if !bot_visibility::is_bot_trade_eligible(state, conn, seller) {
        return Err(BUSY);
    }
    build(
        world,
        state,
        pair,
        Buyer {
            id: player,
            clan: a.clan_id,
        },
        recipient(s, state.now_ms()).ok_or(CHOOSE)?,
        state.epoch_now_ms().max(0) as u64,
    )
}

pub(super) fn build(
    world: &LoadedWorldData,
    state: &WorldState,
    pair: Pair,
    customer: Buyer,
    who: Recipient<'_>,
    now: u64,
) -> Result<Quote, &'static str> {
    let l = &state.sim.living;
    let b = &l.bots[pair.slot];
    let seller = b.id;
    let player = customer.id;
    let wall = state.now_ms();
    let imp = b.buffs.control(now);
    let mut spells = select(b, who, now, None);
    spells.retain(|v| l2_hot_combat_core::can_cast(&imp, v.magic));
    if spells.is_empty() {
        return Err(MISSING);
    }
    spells.retain(|v| pair.distance <= v.range.min(LIMIT));
    if spells.is_empty() {
        return Err(CLOSER);
    }
    let mp = spells.iter().map(|s| s.cost.max(0.)).sum::<f64>();
    if (pair.from.mp as f64) < mp {
        return Err("I need to recover MP first.");
    }
    let town = world.zones.is_in_peace_zone(
        pair.from.x.into(),
        pair.from.y.into(),
        Some(pair.from.z.round() as i32),
    );
    let price = l
        .services
        .prices
        .price(b, customer, mp, spells.len(), town, now as i64);
    if price > i32::MAX as i64 - b.adena {
        return Err(BUSY);
    }
    Ok(Quote {
        player,
        seller,
        price,
        spells: spells
            .iter()
            .map(|v| (v.template.id, v.template.level))
            .collect(),
        expires: wall.saturating_add(120_000),
    })
}

impl Quote {
    pub(in crate::game_server) fn matches_payment(&self, lines: &[trade::TradeOfferLine]) -> bool {
        matches!(lines,[line] if line.object_id>0 && line.self_id==57 && line.count==self.price && self.price>0)
    }

    pub(in crate::game_server) fn live(&self, state: &WorldState, conn: u64) -> bool {
        state.now_ms() <= self.expires
            && state.sim.living.services.bookings.get(&self.seller) == Some(&self.player)
            && pair(state, conn, self.player, self.seller).is_ok()
    }

    pub(in crate::game_server) fn unchanged(
        &self,
        world: &LoadedWorldData,
        state: &WorldState,
        conn: u64,
    ) -> bool {
        quote(world, state, conn, self.seller).is_ok_and(|next| {
            next.player == self.player && next.price == self.price && next.spells == self.spells
        })
    }
}

pub(in crate::game_server) fn request(
    r: &GameRuntime,
    state: &mut WorldState,
    conn: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(s) = state.sessions.get(&conn) else {
        return;
    };
    if s.actor.is_none() {
        return;
    }
    let seller = i64::from(s.target_id.unwrap_or(0));
    let line = request_for(r, state, conn, seller, out);
    reply(state, conn, seller, &line, out);
}

/// A whisper names its own provider. Never change or substitute the
/// customer's current combat target when opening the payment window.
pub(in crate::game_server::bots) fn request_for(
    r: &GameRuntime,
    state: &mut WorldState,
    conn: u64,
    seller: i64,
    out: &mut Vec<OutboundCmd>,
) -> String {
    let Some(player) = state
        .sessions
        .get(&conn)
        .and_then(|s| s.actor.as_ref())
        .map(|a| a.char_id)
    else {
        return CHOOSE.into();
    };
    if !trade::buff_customer_ready(state, conn, player)
        || state.sim.living.services.booked(seller)
        || state
            .sim
            .living
            .services
            .bookings
            .values()
            .any(|&id| id == player)
    {
        return BUSY.to_owned();
    }
    let q = match quote(&r.world_data, state, conn, seller) {
        Ok(q) => q,
        Err(text) => return text.to_owned(),
    };
    let price = q.price;
    let n = q.spells.len();
    state.sim.living.services.bookings.insert(seller, player);
    if price == 0 {
        state.sim.living.services.confirm(q, conn, None);
        format!("For a clanmate, {n} buffs are free.")
    } else if trade::offer_buffs(r, state, conn, q, out) {
        format!(
            "{n} buffs for {price} Adena. Offer exactly {price} and confirm within two minutes."
        )
    } else {
        state.sim.living.services.release(seller);
        BUSY.into()
    }
}
