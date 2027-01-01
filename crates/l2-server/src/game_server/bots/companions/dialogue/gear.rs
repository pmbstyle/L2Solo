//! Only explicitly addressed requests from the current party leader.
//! Object identifiers and slots are resolved by the server.
use super::{Language, WorldState};
use crate::game_server::{
    GameRuntime,
    bots::{
        aid,
        living_world::{deposits, economy::GearChoice},
    },
};

const TTL: i64 = 120_000;
#[derive(Debug)]
pub(super) struct Menu {
    actor: i64,
    owner: i64,
    group: u64,
    at: i64,
    choices: Vec<GearChoice>,
}
impl Menu {
    // A model may refer only to an exact, unambiguous number the player
    // supplied for one of the previously displayed rows.
    pub(super) fn mentioned(
        &self,
        id: i64,
        owner: i64,
        group: u64,
        words: &[&str],
    ) -> Option<(usize, &str)> {
        if (self.actor, self.owner, self.group) != (id, owner, group) {
            return None;
        }
        let mut numbers = words.iter().filter_map(|v| v.parse::<usize>().ok());
        let index = numbers.next()?.checked_sub(1)?;
        if numbers.next().is_some() {
            return None;
        }
        Some((index, &self.choices.get(index)?.name))
    }
}

pub(super) enum Action {
    Show,
    Pick(usize),
    Best,
}

fn parse(text: &str) -> Option<Action> {
    let t = text
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .trim()
        .to_lowercase();
    match t.as_str() {
        "gear upgrades"
        | "list safe loadouts"
        | "show upgrades"
        | "что надеть"
        | "улучшения экипировки" => Some(Action::Show),
        "optimize equipment" | "equip best" | "надень лучшее" | "подбери экипировку" => {
            Some(Action::Best)
        }
        _ => {
            let key = ["equip upgrade ", "equip ", "надень "]
                .into_iter()
                .find_map(|s| t.strip_prefix(s))?;
            let n = key.trim().trim_start_matches('#').parse::<usize>().ok()?;
            Some(Action::Pick(n.checked_sub(1).unwrap_or(usize::MAX)))
        }
    }
}
pub(in crate::game_server::bots::companions) fn answer(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    text: &str,
) -> Option<String> {
    apply(rt, s, cid, id, text, parse(text)?)
}

pub(super) fn apply(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    text: &str,
    action: Action,
) -> Option<String> {
    let now = crate::game_server::bots::chatter::clock(s);
    let session = s.sessions.get(&cid)?;
    let player = session.actor.as_ref()?.char_id;
    let ru = Language::new(&s.sim.config.bot_population.speech_language, text).russian;
    let say = |en: &str, ru_line: &str| {
        if ru {
            ru_line.to_owned()
        } else {
            en.to_owned()
        }
    };
    let busy = || {
        say(
            "I can't change gear now.",
            "Сейчас не могу сменить экипировку.",
        )
    };
    let stale = || {
        say(
            "Ask for 'gear upgrades' again.",
            "Снова спроси «что надеть».",
        )
    };
    let none = || {
        say(
            "No better gear in my bag.",
            "В сумке нет снаряжения получше.",
        )
    };
    let leader = s
        .sim
        .parties
        .group_for_char(id)
        .filter(|(pid, g)| session.party_id == Some(*pid) && g.roster.leader() == player)
        .map(|(pid, _)| pid);
    let Some(group) = leader else {
        return Some(say(
            "Only my party leader can choose my gear.",
            "Снаряжение выбирает только лидер моей группы.",
        ));
    };
    if s.char_to_conn.get(&player) != Some(&cid)
        || s.char_to_conn.contains_key(&id)
        || !session.known_bots.contains(&id)
        || aid::memory::in_combat(s, id, s.epoch_now_ms())
    {
        return Some(busy());
    }
    deposits::track_trades(s);
    let slot = &mut s.sessions.get_mut(&cid)?.bot_dialogue.gear;
    let l = &mut s.sim.living;
    let w = &rt.world_data;
    if matches!(action, Action::Show) {
        *slot = None;
        let Some(mut review) = l.companion_gear(w, id) else {
            return Some(busy());
        };
        if review.count == 0 {
            return Some(none());
        }
        let mut msg = if review.individual.is_empty() {
            say(
                "These pieces go together. Use 'equip best'.",
                "Менять нужно комплектом. Скажи «надень лучшее».",
            )
        } else {
            say(
                "Use 'equip 1' or 'equip best'. ",
                "Скажи «надень 1» или «надень лучшее». ",
            )
        };
        let mut shown = 0;
        for (i, p) in review.individual.iter().enumerate() {
            let entry = format_args!("{}. {} [{}] ", i + 1, p.name, p.slot);
            if !super::append_choice(&mut msg, entry) {
                break;
            }
            shown += 1;
        }
        review.individual.truncate(shown);
        *slot = Some(Menu {
            actor: id,
            owner: player,
            group,
            at: now,
            choices: review.individual,
        });
        return Some(msg.trim_end().to_owned());
    }
    let choice = if let Action::Pick(i) = action {
        let Some(menu) = slot.as_ref().filter(|m| {
            m.actor == id
                && m.owner == player
                && m.group == group
                && (0..=TTL).contains(&(now - m.at))
        }) else {
            return Some(stale());
        };
        let Some(c) = menu.choices.get(i) else {
            return Some(stale());
        };
        Some(c.clone())
    } else {
        None
    };
    if !l.bot_visibility.orders.can_equip(id, now) {
        return Some(busy());
    }
    let Ok(mut db) = rt.store.try_lock() else {
        return Some(busy());
    };
    *slot = None;
    let Some(count) = l.equip_companion(w, &mut db, id, choice.as_ref()) else {
        return Some(busy());
    };
    if count == 0 {
        return Some(none());
    }
    l.bot_visibility.orders.equipped(id, player, now);
    Some(if let Some(c) = choice {
        say(
            &format!("Equipped {}.", c.name),
            &format!("Надеваю {}.", c.name),
        )
    } else {
        say(
            &format!("Changed {count} pieces of gear."),
            &format!("Экипировка обновлена. Заменено предметов — {count}."),
        )
    })
}
