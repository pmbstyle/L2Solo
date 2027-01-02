//! Public trade offers. The main market sweep supplies just the owner
//! index. When a slot opens, price every *current* line, including bids,
//! without fetching inventory, cloning shops or materializing cold actors.
use super::{
    public::{bot, broadcast},
    *,
};
use crate::game_server::{
    CHAT_TRADE, LoadedWorldData, bots::companions::dialogue::Language,
    kill_rewards::reward_rate_profile,
};
use crate::persistence::AfkTradeLineRow;
use l2_bot_economy_core::trade_chat::{BUY, History, Lot, SELL};

#[derive(Default)]
pub(super) struct Ads {
    history: History,
    next: i64,
    scan: i64,
}

fn routine(s: &str) -> bool {
    let t = s.to_ascii_lowercase();
    let mut last = "";
    let mut before = "";
    for word in t
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
    {
        if word == "soe"
            || (word == "escape" && last == "of" && matches!(before, "scroll" | "scrolls"))
            || (matches!(word, "potion" | "potions") && last == "healing")
        {
            return true;
        }
        before = last;
        last = word;
    }
    false
}

fn readable(s: &str) -> bool {
    if s.contains(['{', '}', '_']) {
        return false;
    }
    let mut words = s.split_whitespace();
    let Some(first) = words.next() else { return false };
    !((first.eq_ignore_ascii_case("item") || first.eq_ignore_ascii_case("material"))
        && words
            .next()
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        && words.next().is_none())
}

fn name<'a>(w: &'a LoadedWorldData, item: u32, title: &'a str) -> Option<&'a str> {
    if matches!(item, 0 | 57 | 727 | 736 | 1060 | 1061 | 1539 | 1540) {
        return None;
    }
    let template = w
        .item_wire
        .get(&item)
        .map(|wire| wire.name.as_str())
        .unwrap_or("");
    if routine(title) || routine(template) {
        return None;
    }
    if readable(title) {
        Some(title)
    } else {
        readable(template).then_some(template)
    }
}

fn numbered(n: i64, separator: char) -> String {
    let number = n.to_string();
    let mut s = String::with_capacity(number.len() + 4);
    for (i, digit) in number.chars().enumerate() {
        if i > 0 && (number.len() - i) % 3 == 0 {
            s.push(separator);
        }
        s.push(digit);
    }
    s
}

fn text(lang: Language, l: Lot<'_>, name: &str) -> Option<String> {
    let town: String = l
        .town
        .chars()
        .filter(|c| !matches!(c, '{' | '}' | '_') && !c.is_control())
        .take(30)
        .collect();
    let town = if town.trim().is_empty() {
        lang.translate("town").to_owned()
    } else {
        town
    };
    let count = if l.side == BUY {
        l.count.min(l.escrow / l.price)
    } else {
        l.count
    };
    let (side, tail) = if lang.russian {
        (
            if l.side == BUY {
                "Куплю"
            } else {
                "Продам"
            },
            format!(
                " x{count} по {} аден, {town}. Пишите в ЛС.",
                numbered(l.price, ' ')
            ),
        )
    } else {
        (
            lang.translate(if l.side == BUY { "WTB" } else { "WTS" }),
            lang.fill(
                " x{0} — {1} Adena ea, {2}. PM me.",
                &[count.to_string(), numbered(l.price, ','), town],
            ),
        )
    };
    let room = 120usize.checked_sub(side.chars().count() + 1 + tail.chars().count())?;
    if room < 8 {
        return None;
    }
    let mut label = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if l.enchant > 0 {
        label = format!("+{} {label}", l.enchant)
    }
    if label.chars().count() > room {
        label = label.chars().take(room - 3).collect();
        label.truncate(label.trim_end().len());
        label.push_str("...");
    }
    Some(format!("{side} {label}{tail}"))
}

fn lot<'a>(b: &'a BotState, line: &AfkTradeLineRow, advertise: bool) -> Lot<'a> {
    let shop = b.afk_shop.as_ref().expect("bot has an active shop");
    Lot {
        owner: b.id,
        side: shop.store_type,
        item: line.self_id,
        enchant: line.enchant,
        price: line.price,
        count: line.count,
        town: &b.town,
        escrow: shop.escrow_adena,
        advertise,
    }
}

impl Ads {
    pub(super) fn flush(
        &mut self,
        w: &LoadedWorldData,
        s: &mut WorldState,
        now: i64,
        out: &mut Vec<OutboundCmd>,
    ) {
        if now < self.next || now < self.scan {
            return;
        }
        self.scan = now.saturating_add(30_000);
        let cfg = &s.sim.config.bot_population;
        let pause = cfg.market_trade_chat_interval_ms.min(i64::MAX as u64) as i64;
        let gap = cfg
            .market_trade_chat_global_min_interval_ms
            .min(i64::MAX as u64) as i64;
        let rate = reward_rate_profile(&s.sim.config.general).adena;
        let minimum = (5000. * rate.max(0.01)).clamp(1., i32::MAX as f64) as i64;
        let sim = s.epoch_now_ms();
        s.sim.living.work.ad_scans += 1;
        let chatter = &s.sim.living.chatter;
        let mut labels = vec![];
        let mut lines = vec![];
        for &id in &chatter.market_owners {
            let Some(b) = bot(s, id) else { continue };
            let Some(shop) = &b.afk_shop else { continue };
            if b.dead
                || b.activity != "merchant"
                || shop.package_sale
                || shop.city.is_some()
                || s.char_to_conn.contains_key(&id)
            {
                continue;
            }
            let eligible = speaker(s, b, b.clan_id);
            for row in &shop.lines {
                if row.count <= 0 || row.price <= 0 || row.price.saturating_mul(row.count) < minimum
                {
                    continue;
                }
                let Some(label) = name(w, row.self_id, &row.name) else {
                    continue;
                };
                lines.push(lot(b, row, eligible));
                labels.push(label);
            }
        }
        let candidates = lines.len() as u64;
        // A human sell store may undercut a bot. It never advertises on
        // the owner's behalf. Unescrowed player buy orders are not firm bids.
        for (&cid, session) in &s.sessions {
            let Some(store) = &session.private_store else {
                continue;
            };
            if !human(s, cid) || store.store_type != SELL || store.package_sale {
                continue;
            }
            let Some(actor) = &session.actor else { continue };
            for row in &store.items {
                lines.push(Lot {
                    owner: actor.char_id,
                    town: "",
                    side: SELL,
                    item: row.self_id,
                    enchant: i32::from(row.enchant),
                    count: row.count,
                    price: row.price,
                    escrow: 0,
                    advertise: false,
                });
            }
        }
        let Some(index) = self.history.pick(&lines, minimum, now, pause, |item| {
            chatter.buyers.count(item, sim)
        }) else {
            s.sim.living.work.ad_candidates += candidates;
            return;
        };
        let ad = lines[index];
        let lang = Language::new(&cfg.speech_language, "");
        let Some(line) = text(lang, ad, labels[index]) else {
            return;
        };
        let town = ad.town.to_owned();
        let owned = Lot { town: &town, ..ad };
        s.sim.living.work.ad_candidates += candidates;
        if broadcast(s, owned.owner, CHAT_TRADE, &line, out) {
            self.history.delivered(owned, now);
            self.next = now.saturating_add(gap);
        }
    }
}
