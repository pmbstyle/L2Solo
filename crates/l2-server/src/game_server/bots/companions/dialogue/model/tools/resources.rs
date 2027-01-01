//! Only the player's own words may specify resources and amounts.
//! Carry a typed proposal through inference. Neither the model nor a
//! replacement trade window can supply a different item or quantity.
use super::*;
use crate::game_server::bots::companions::bargain::sale::model as prices;
use crate::game_server::{
    OutboundCmd,
    bots::living_world::delivery,
    trade::{
        ActiveTrade,
        companion::{self, Offer, Request as Gift},
    },
};

pub(super) enum Request {
    Price(prices::Plan),
    Trade {
        change: Gift,
        window: Option<(ActiveTrade, Offer)>,
    },
    Fetch(u32, i64),
}

impl Request {
    pub(super) fn apply(
        self,
        rt: &GameRuntime,
        s: &mut WorldState,
        cid: u64,
        id: i64,
        ru: bool,
        out: &mut Vec<OutboundCmd>,
    ) -> Result<Option<String>, &'static str> {
        let session = s.sessions.get(&cid).ok_or("session_changed")?;
        match self {
            Self::Price(plan) => plan.apply(rt, s, cid, id, ru, out),
            Self::Fetch(item, n) => {
                if session.active_trade.is_some() || session.companion_offer.is_some() {
                    return Err("trade_changed");
                }
                Ok(delivery::apply(rt, s, cid, id, (item, n), ru))
            }
            Self::Trade { change, window } => {
                let live = session
                    .active_trade
                    .as_ref()
                    .zip(session.companion_offer.as_deref());
                if live != window.as_ref().map(|(a, b)| (a, b))
                    || session.active_trade.is_some() != session.companion_offer.is_some()
                {
                    return Err("trade_changed");
                }
                Ok(companion::apply(rt, s, cid, id, change, ru, out))
            }
        }
    }
}

pub(super) use speech::polite_request as body;

fn gift(line: &str) -> Option<(Gift, bool)> {
    let mut args = line.split_whitespace();
    let verb = args.next()?;
    let update = matches!(verb, "update" | "change" | "обнови" | "измени" | "изменить");
    let command = match verb {
        "дать" | "передать" | "отдать" | "share" | "pass" => "give",
        "предложить" | "добавить" | "update" | "change" | "измени" | "изменить" => {
            "offer"
        }
        "отменить" => "cancel",
        _ => verb,
    };
    let tail = args.collect::<Vec<_>>();
    let tail = match tail.as_slice() {
        ["me" | "мне", rest @ ..] => rest,
        _ => &tail[..],
    };
    let mut command = command.to_string();
    match tail {
        [n, "adena" | "аден" | "адены" | "адену" | "адена"] if n.parse::<u32>().is_ok() =>
        {
            command.push_str(&format!(" adena {n}"));
        }
        ["with", "me"] if command == "trade" => {}
        ["the", "trade"] if command == "cancel" => command.push_str(" trade"),
        _ => {
            if !tail.is_empty() {
                command.push(' ');
                command.push_str(&tail.join(" "));
            }
        }
    }
    Some((companion::prepare(&command)?, update))
}

pub(super) fn choice(
    w: &LoadedWorldData,
    s: &WorldState,
    cid: u64,
    b: &BotState,
    text: &str,
) -> Option<Choice> {
    let line = body(text, &b.name)?;
    let session = s.sessions.get(&cid)?;
    if session.buff_offer.is_some()
        || session.active_trade.is_some() != session.companion_offer.is_some()
    {
        return None;
    }
    let window = session
        .active_trade
        .as_ref()
        .zip(session.companion_offer.as_deref());
    if window.is_none() {
        if let Some((action, meaning, plan)) = prices::plan(s, cid, b.id, line) {
            return Some(Choice::new(
                action,
                meaning,
                Order::Resources(Box::new(Request::Price(plan))),
            ));
        }
        if prices::active(s, cid, b.id) {
            return None;
        }
    }
    let (action, meaning, request) = if let Some((change, update)) = gift(line) {
        if window.is_some_and(|(t, _)| t.partner_char_id != b.id || t.confirmed) {
            return None;
        }
        let (action, meaning) = match change {
            Gift::Cancel if window.is_some() => {
                (Action::CancelTrade, "Cancel this open trade".to_owned())
            }
            Gift::Propose if window.is_none() => (
                Action::ProposeTrade,
                "Open an empty trade with the leader".to_owned(),
            ),
            Gift::Give {
                key,
                exact,
                count,
                existing,
            } if existing == window.is_some() => {
                let action = if !existing {
                    Action::GiveResources
                } else if update {
                    Action::UpdateTradeOffer
                } else {
                    Action::OfferResources
                };
                let item = if exact {
                    format!("object #{key}")
                } else {
                    w.item_wire.get(&u32::try_from(key).ok()?)?.name.clone()
                };
                (
                    action,
                    format!("Offer {count} x {item} in the trade window for the leader to confirm"),
                )
            }
            _ => return None,
        };
        (
            action,
            meaning,
            Request::Trade {
                change,
                window: window.map(|(a, b)| (a.clone(), b.clone())),
            },
        )
    } else {
        if window.is_some() {
            return None;
        }
        let mut parts = line.split_whitespace();
        match parts.next()? {
            "bring" | "fetch" | "принеси" | "принести" | "купить" | "купи" => {
                ()
            }
            _ => return None,
        }
        let mut parts = parts.peekable();
        if matches!(parts.peek(), Some(&"me" | &"мне")) {
            parts.next();
        }
        let command = format!("fetch {}", parts.collect::<Vec<_>>().join(" "));
        let (item, n) = delivery::prepare(w, s, &command)?;
        let name = &w.item_wire.get(&item)?.name;
        (
            Action::FetchResources,
            format!("Go and buy {n} x {name} at a real supplier"),
            Request::Fetch(item, n),
        )
    };
    Some(Choice::new(
        action,
        meaning,
        Order::Resources(Box::new(request)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quantities_come_only_from_complete_user_requests() {
        for text in [
            "could you give me 120 adena?",
            "полярис, можешь передать мне 120 аден?",
            "please give adena 120",
        ] {
            let line = body(text, "Полярис").unwrap();
            assert_eq!(
                gift(line),
                Some((
                    Gift::Give {
                        key: 57,
                        exact: false,
                        count: 120,
                        existing: false
                    },
                    false
                ))
            );
        }
        assert_eq!(
            gift("update #741 2"),
            Some((
                Gift::Give {
                    key: 741,
                    exact: true,
                    count: 2,
                    existing: true
                },
                true
            ))
        );
        assert_eq!(gift("trade with me"), Some((Gift::Propose, false)));
        assert_eq!(gift("cancel the trade"), Some((Gift::Cancel, false)));
        for text in [
            "i heard you could give 50 adena",
            "please don't give me 200 adena",
            "could you give 10001 adena",
            "could you give me 0 adena",
            "please give 57 20 and change to 400",
            "пожалуйста не передавай мне 200 аден",
        ] {
            assert!(body(text, "Polaris").and_then(gift).is_none(), "{text}");
        }
    }
}
