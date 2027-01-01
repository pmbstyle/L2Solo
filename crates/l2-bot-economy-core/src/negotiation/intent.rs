//! Conservative parsing of complete offers. Never parse the tail of a
//! malformed currency amount or guess which of two listed variants is meant.
use super::{LIMIT, MAX_QTY};

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Status,
    Help,
    Accept,
    Decline,
    Offer {
        index: usize,
        count: i64,
        total: i64,
    },
}

fn grouped(token: &str) -> Option<i64> {
    let Some(separator) = token.chars().find(|c| !c.is_ascii_digit()) else {
        return token.parse().ok();
    };
    let mut n = 0i64;
    for (i, part) in token.split(separator).enumerate() {
        if part.is_empty()
            || part.len() > 3
            || i > 0 && part.len() != 3
            || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        n = n.checked_mul(1000)?.checked_add(part.parse().ok()?)?;
    }
    Some(n)
}

fn scaled(token: &str, unit: i64) -> Option<i64> {
    let mut parts = token.split(['.', ',']);
    let whole = parts.next()?.parse::<i64>().ok()?.checked_mul(unit)?;
    let Some(fraction) = parts.next() else {
        return Some(whole);
    };
    if parts.next().is_some() || fraction.is_empty() || fraction.len() > 6 {
        return None;
    }
    let value = fraction.parse::<i64>().ok()?.checked_mul(unit)?;
    let base = 10i64.pow(fraction.len() as u32);
    if value % base != 0 {
        return None;
    }
    whole.checked_add(value / base)
}

// Returns (price, explicit quantity), with no fallback after a malformed
// numeric token. Locale grouping and compact k / m prices are exact integers.
fn amounts(s: &str) -> Option<(Option<i64>, i64)> {
    let mut iter = s.char_indices().peekable();
    let (mut price, mut quantity) = (None, None);
    while let Some((start, c)) = iter.next() {
        if !c.is_ascii_digit() {
            continue;
        }
        let lead = &s[..start];
        let mut end = start + 1;
        while let Some(&(i, x)) = iter.peek() {
            if x.is_ascii_digit()
                || matches!(x, ' ' | '.' | ',')
                    && s[i + 1..].starts_with(|n: char| n.is_ascii_digit())
            {
                end = i + 1;
                iter.next();
            } else {
                break;
            }
        }
        if s[end..].starts_with([' ', '.', ','])
            && s[end..]
                .trim_start_matches([' ', '.', ','])
                .starts_with(|c: char| c.is_ascii_digit())
        {
            return None;
        }
        let token = &s[start..end];
        let left = lead.trim_end();
        let right = s[end..].trim_start();
        let suffix = right
            .split(|c: char| !c.is_alphabetic())
            .next()
            .unwrap_or("");
        if left.ends_with(['x', 'х', '×'])
            && !left[..left.char_indices().last()?.0].ends_with(|x: char| x.is_alphanumeric())
        {
            if quantity.is_some() {
                return None;
            }
            quantity = Some(token.parse::<i64>().ok()?);
            continue;
        }
        let factor = match suffix {
            "k" | "к" => 1000,
            "m" | "м" | "kk" | "кк" => 1_000_000,
            _ => 0,
        };
        let prefix = left.split_whitespace().next_back().unwrap_or("");
        if factor == 0
            && !matches!(
                prefix,
                "offer" | "pay" | "for" | "дам" | "предлагаю" | "за" | "по"
            )
            && suffix != "adena"
            && !suffix.starts_with("аден")
        {
            continue;
        }
        if price.is_some()
            || lead.ends_with(['+', '-', ',', '.'])
            || lead.ends_with(|x: char| x.is_alphanumeric() || x == '_')
        {
            return None;
        }
        let n = if factor > 0 {
            scaled(token, factor)?
        } else {
            grouped(token)?
        };
        if !(1..=LIMIT).contains(&n) {
            return None;
        }
        price = Some(n);
    }
    let q = quantity.unwrap_or(1);
    (1..=MAX_QTY).contains(&q).then_some((price, q))
}

fn match_item<'a>(
    names: impl Iterator<Item = (usize, &'a str)>,
    text: &str,
) -> (Option<usize>, Option<usize>, bool) {
    let mut best = 0;
    let (mut chosen, mut only, mut n) = (None, None, 0);
    for (idx, name) in names {
        only = Some(idx);
        n += 1;
        let name = name.trim().to_lowercase();
        if name.is_empty() {
            continue;
        }
        let score = usize::from(text.contains(&name)) * 100
            + name
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| word.chars().count() >= 4 && text.contains(word))
                .count();
        if score > best {
            best = score;
            chosen = Some(idx);
        } else if score == best {
            chosen = None
        }
    }
    (chosen, if n == 1 { only } else { None }, best > 0)
}

pub fn parse<'a>(
    text: &str,
    buying: bool,
    active: Option<i64>,
    names: impl Iterator<Item = (usize, &'a str)>,
) -> Option<Action> {
    let lower: String = text
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let input = lower.trim_end_matches(['.', '!', '?', ' ']);
    if let Some(q) = active {
        let (stem, requested) = if let Some((s, n)) = input.rsplit_once(" for ") {
            (
                s.trim_end_matches([',', ' ']),
                if n == "one" { Some(1) } else { n.parse().ok() },
            )
        } else {
            (input, Some(q))
        };
        let token = stem.split([',', ' ']).next().unwrap_or("");
        if matches!(
            token,
            "accept"
                | "agree"
                | "deal"
                | "yes"
                | "yep"
                | "sure"
                | "ok"
                | "okay"
                | "согласен"
                | "согласна"
                | "договорились"
                | "беру"
                | "да"
                | "ага"
        ) && matches!(
            stem[token.len()..].trim_start_matches([',', ' ']),
            "" | "thanks" | "please" | "thank you" | "the offer" | "that price"
        ) {
            return Some(if requested == Some(q) {
                Action::Accept
            } else {
                Action::Help
            });
        }
        if matches!(token, "decline" | "cancel" | "отмена" | "нет" | "передумал")
        {
            return Some(Action::Decline);
        }
    }
    if ["update", "change", "refresh", "обнови", "поменяй", "измени"]
        .iter()
        .any(|k| input.contains(k))
        && ["shop", "store", "price", "лавк", "магазин", "цен"]
            .iter()
            .any(|k| input.contains(k))
    {
        return Some(Action::Status);
    }
    let (named, unique, mentioned) = match_item(names, input);
    let cue = input.split(|c: char| !c.is_alphanumeric()).any(|t| {
        matches!(t, "offer" | "ofrezco" | "ofereço" | "propose" | "предлагаю")
            || if buying {
                matches!(
                    t,
                    "sell" | "vendo" | "vender" | "vends" | "vendre" | "продам" | "продаю"
                )
            } else {
                matches!(
                    t,
                    "buy"
                        | "pay"
                        | "compro"
                        | "comprar"
                        | "achete"
                        | "achète"
                        | "acheter"
                        | "куплю"
                        | "дам"
                        | "торг"
                )
            }
    });
    if !cue && !mentioned {
        return None;
    }
    let Some((price, count)) = amounts(input) else {
        return Some(Action::Help);
    };
    if price.is_none() && !(cue && mentioned) {
        return None;
    }
    let (Some(total), Some(index)) = (price, named.or(unique)) else {
        return Some(Action::Help);
    };
    Some(Action::Offer {
        index,
        count,
        total,
    })
}
