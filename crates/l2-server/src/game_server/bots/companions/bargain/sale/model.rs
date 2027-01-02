//! A model may relay an exact offer or acceptance from its owner.
//! Keep a snapshot of the round. Price bounds never enter the prompt.
use super::*;
use l2_bot_ai_core::tools::Action as Tool;

pub(in crate::game_server::bots::companions) struct Plan {
    previous: Option<Reservation>,
    request: Request,
}

fn pending(s: &WorldState, cid: u64, id: i64) -> Option<Reservation> {
    s.sessions
        .get(&cid)?
        .bot_dialogue
        .sale
        .as_deref()
        .copied()
        .filter(|q| q.bot == id && q.live(s, cid))
}

pub(in crate::game_server::bots::companions) fn active(s: &WorldState, cid: u64, id: i64) -> bool {
    pending(s, cid, id).is_some()
}

pub(in crate::game_server::bots::companions) fn plan(
    s: &WorldState,
    cid: u64,
    id: i64,
    line: &str,
) -> Option<(Tool, String, Plan)> {
    let request = parse::read(line)?;
    let previous = pending(s, cid, id);
    let (action, meaning) = match request {
        Request::Quote {
            key,
            exact,
            count,
            offer,
        } if previous.is_none() => {
            let key = if exact {
                format!("#{key}")
            } else {
                key.to_string()
            };
            let price = offer.map_or(String::new(), |total| format!(" for {total} adena"));
            (
                Tool::QuoteItem,
                format!("Quote {count} x {key}{price} from my bag"),
            )
        }
        Request::Accept(price) if !previous?.accepted => (
            Tool::AcceptPrice,
            format!(
                "Agree to {} adena without transferring stock",
                price.unwrap_or(previous?.quote.total)
            ),
        ),
        Request::Decline if previous.is_some() => {
            (Tool::DeclinePrice, "Release the reserved item".to_string())
        }
        Request::Counter(total) if !previous?.accepted && previous?.round < COUNTERS => (
            Tool::CounterOffer,
            format!("Consider the speaker's counter of {total} adena"),
        ),
        Request::Open if previous?.accepted => (
            Tool::OpenNegotiatedTrade,
            format!(
                "Show a trade for the agreed {} adena, awaiting the player's confirmation",
                previous?.quote.total
            ),
        ),
        _ => return None,
    };
    Some((action, meaning, Plan { previous, request }))
}

impl Plan {
    pub(in crate::game_server::bots::companions) fn apply(
        self,
        rt: &GameRuntime,
        s: &mut WorldState,
        cid: u64,
        id: i64,
        ru: bool,
        out: &mut Vec<OutboundCmd>,
    ) -> Result<Option<String>, &'static str> {
        if pending(s, cid, id) != self.previous {
            return Err("price_changed");
        }
        Ok(run(rt, s, cid, id, self.request, ru, out))
    }
}
