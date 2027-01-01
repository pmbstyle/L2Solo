//! A chat request must identify one whole stack or instance. No amounts
//! are ever read from a model response, or guessed from the bot's purse.
use l2_bot_economy_core::negotiation::{LIMIT, MAX_QTY};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::game_server::bots::companions::bargain) enum Request {
    Quote {
        key: i64,
        exact: bool,
        count: i64,
        offer: Option<i64>,
    },
    Counter(i64),
    Accept(Option<i64>),
    Decline,
    Open,
    Status,
}

fn number(s: &str) -> Option<i64> {
    s.parse().ok().filter(|n| (1..=LIMIT).contains(n))
}

pub(in crate::game_server::bots::companions::bargain) fn read(text: &str) -> Option<Request> {
    let text = text
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', '?', '!'])
        .to_lowercase();
    let tokens = text.split_whitespace().collect::<Vec<_>>();
    let mut input = tokens.as_slice();
    if let [head @ .., "adena" | "аден" | "адены"] = input {
        input = head;
    }
    match input {
        ["quote", "status"] | ["статус", "торга"] => return Some(Request::Status),
        ["accept_price"]
        | ["accept", "price" | "quote"]
        | ["согласен" | "согласна", "на", "цену"]
        | ["принимаю", "цену"] => return Some(Request::Accept(None)),
        ["accept_price", p] | ["accept", "price", p] | ["принимаю", "цену", p] => {
            return Some(Request::Accept(Some(number(p)?)));
        }
        ["cancel", "quote"]
        | ["decline", "price" | "quote"]
        | ["decline_price"]
        | ["отмена", "торга"]
        | ["отклонить" | "отклоняю", "цену"] => return Some(Request::Decline),
        ["open_negotiated_trade"]
        | ["open", "deal"]
        | ["open", "agreed" | "negotiated", "trade"]
        | ["open", "the", "agreed" | "negotiated", "trade"]
        | ["открой" | "открыть", "сделку"] => return Some(Request::Open),
        ["counter" | "counter_offer" | "предлагаю", p] | ["counter", "offer", p] => {
            return Some(Request::Counter(number(p)?));
        }
        [
            "quote" | "quote_item" | "цена" | "оцени" | "оценить",
            tail @ ..,
        ]
        | ["how", "much", "for", tail @ ..]
        | ["сколько", "стоит", tail @ ..] => input = tail,
        _ => return None,
    }
    let offer = if let [prefix @ .., "for" | "за", p] = input {
        input = prefix;
        Some(number(p)?)
    } else {
        None
    };
    let (key, count) = match input {
        [key] => (*key, 1),
        [key, n] => (*key, number(n)?),
        _ => return None,
    };
    let exact = key.starts_with('#');
    let key = number(key.strip_prefix('#').unwrap_or(key))?;
    (count <= MAX_QTY && (exact || key != 57)).then_some(Request::Quote {
        key,
        exact,
        count,
        offer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_whole_requests_authorize_a_bargain() {
        for s in ["quote #131 4 for 120", "сколько стоит #131 4 за 120 аден?"] {
            assert_eq!(
                read(s),
                Some(Request::Quote {
                    key: 131,
                    exact: true,
                    count: 4,
                    offer: Some(120)
                })
            );
        }
        for s in [
            "quote 57",
            "quote 1 0",
            "quote #12 101",
            "quote 13 4 for -2",
            "quote #42 maybe",
            "don't accept price",
            "I don't want to open deal",
            "counter 2147483648",
            "quote #41 and accept price",
            "цена 49 1.5",
        ] {
            assert_eq!(read(s), None, "{s}");
        }
    }
}
