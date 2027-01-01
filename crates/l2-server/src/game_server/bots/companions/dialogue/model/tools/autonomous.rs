//! Requests to a nearby autonomous hunter. Bind the turn to what the
//! player saw before waiting for inference. The native path still checks
//! every member, distance, capacity, outstanding work and ownership.
use super::*;
use crate::game_server::bots::companions::dialogue::grounds;
use crate::game_server::bots::hot_bot_combat::arrival;
use crate::game_server::{OutboundCmd, bots::living_world::FieldOffer, party::command::takeover};

pub(super) enum Plan {
    Visit,
    Solo(arrival::Request),
    Field {
        index: usize,
        offer: FieldOffer,
    },
    Join {
        team: String,
        bots: Vec<i64>,
        player_party: Option<(u64, Vec<i64>)>,
    },
}

fn roster(s: &WorldState, cid: u64) -> Option<(u64, Vec<i64>)> {
    let pid = s.sessions.get(&cid)?.party_id?;
    Some((pid, s.sim.parties.members_of(pid)?.to_vec()))
}

fn order(action: Action, meaning: String, plan: Plan) -> Choice {
    Choice::new(action, meaning, Order::Autonomous(Box::new(plan)))
}

pub(super) fn choice(s: &WorldState, cid: u64, b: &BotState, line: &str) -> Option<Choice> {
    if b.phase == "cold" && arrival::remote::asked(line) && arrival::remote::available(s, cid, b.id)
    {
        return Some(order(
            Action::FollowPlayer,
            "Visit the requesting player for one minute without joining a party".into(),
            Plan::Visit,
        ));
    }
    let body = resources::body(line, &b.name)?;
    let session = s.sessions.get(&cid)?;
    if session.active_trade.is_some() || session.buff_offer.is_some() {
        return None;
    }
    if let Some(req) = arrival::Request::parse(body)
        && arrival::can_request(s, cid, b.id)
    {
        let (action, description) = req.action();
        return Some(order(action, description.into(), Plan::Solo(req)));
    }
    let player = session.actor.as_ref()?.char_id;
    let l = &s.sim.living;
    if matches!(
        body,
        "take me into your group"
            | "take me into your party"
            | "let me join your group"
            | "let me join your party"
            | "invite me to your group"
            | "take me in with your whole group"
            | "возьми меня в свою группу"
            | "возьмите меня в свою группу"
            | "прими меня в свою пати"
            | "пригласи меня в свою группу"
    ) {
        let ids = l.hunting_party(b.id)?;
        if !(2..=8).contains(&ids.len()) || !ids.contains(&b.id) {
            return None;
        }
        return Some(order(
            Action::RequestPlayerJoinParty,
            format!(
                "Ask the existing group of {} to join the requesting player together",
                ids.len()
            ),
            Plan::Join {
                team: b.party_id.clone()?,
                bots: ids.to_vec(),
                player_party: roster(s, cid),
            },
        ));
    }
    if b.phase != "hot" {
        return None;
    }
    let index = grounds::selection(body)?;
    let offer = session.bot_dialogue.fields.as_ref()?;
    let now = s.epoch_now_ms();
    if offer.player != player
        || offer.id != b.id
        || !offer.live(now)
        || b.level != offer.level
        || b.spot_id != offer.source
    {
        return None;
    }
    let place = offer.places.get(index)?;
    Some(order(
        Action::MoveToSpot,
        format!(
            "Hunt at spot {} ({}) from the player's list",
            index + 1,
            place.mob
        ),
        Plan::Field {
            index,
            offer: offer.clone(),
        },
    ))
}

impl Plan {
    pub(super) fn apply(
        self,
        rt: &GameRuntime,
        s: &mut WorldState,
        j: &Utterance,
        out: &mut Vec<OutboundCmd>,
    ) -> Result<Option<String>, &'static str> {
        let (cid, id) = (j.cid, j.bot);
        let session = s.sessions.get(&cid).ok_or("session_changed")?;
        if session.active_trade.is_some() || session.buff_offer.is_some() {
            return Err("trade_changed");
        }
        match self {
            Self::Visit => {
                if !matches!(j.channel, Channel::Tell) || !arrival::remote::asked(&j.question) {
                    return Err("not_authorized");
                }
                let ru = Language::new(&s.sim.config.bot_population.speech_language, &j.question)
                    .russian;
                Ok(arrival::remote::start(s, cid, id, ru).map(str::to_owned))
            }
            Self::Solo(req) => {
                let ru = Language::new(&s.sim.config.bot_population.speech_language, &j.question)
                    .russian;
                Ok(arrival::request(s, cid, id, req, ru, out).map(str::to_owned))
            }
            Self::Field { index, offer } => {
                if session.bot_dialogue.fields.as_ref() != Some(&offer)
                    || !offer.live(s.epoch_now_ms())
                {
                    return Err("spot_changed");
                }
                Ok(grounds::move_to(s, cid, id, j.channel, &j.question, index))
            }
            Self::Join {
                team,
                bots,
                player_party,
            } => {
                let l = &s.sim.living;
                if player_party != roster(s, cid)
                    || session.party_id != player_party.as_ref().map(|p| p.0)
                    || l.hunting_party(id) != Some(bots.as_slice())
                    || l.bots[l.by_id[&id]].party_id.as_ref() != Some(&team)
                {
                    return Err("party_changed");
                }
                Ok(Some(takeover::answer(rt, s, cid, id, out).to_owned()))
            }
        }
    }
}
