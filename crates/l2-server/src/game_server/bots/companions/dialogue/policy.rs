//! Both direct commands and confirmed dialogue choices reach the same
//! combat rules. Only the current party leader owns the overlay.
use super::{Language, WorldState};
use crate::game_server::{
    GameRuntime,
    bots::{
        chatter,
        companions::{
            direct,
            orders::{Motion, Pull},
        },
    },
};
use l2_bot_party_core::hot_tactics_pvp as js;
use std::fmt::Write;
#[derive(Debug, PartialEq)]
pub(super) enum Change {
    Status,
    List,
    Reset,
    Stance(i32),
    Priority(u32, f64),
    Clear(u32),
    Buff(bool, String),
    Pull(Pull),
    Release,
    Return,
    Invalid,
}
fn request(text: &str, id: i64) -> Option<(Change, Option<f64>)> {
    let line = text
        .trim()
        .trim_end_matches(['.', '?', '!'])
        .trim()
        .to_lowercase();
    let mut words = line.split_whitespace().collect::<Vec<_>>();
    let mut ttl = None;
    if let [.., "for" | "на", n] = words.as_slice() {
        let n = n.trim_end_matches(['s', 'с']).parse::<f64>().ok()?;
        if !n.is_finite() || n <= 0. {
            return None;
        }
        ttl = Some((n * 1000.).min(js::OVERLAY_MAX_TTL_MS));
        words.truncate(words.len() - 2);
    }
    let a = match words.as_slice() {
        ["combat", "orders"] | ["боевые", "приказы"] => Change::Status,
        ["combat", "skills"] | ["боевые", "умения"] => Change::List,
        ["reset", "combat", "orders"] | ["сбрось", "боевые", "приказы"] => {
            Change::Reset
        }
        ["stance" | "стойка", kind] => {
            let name = match *kind {
                "обычная" => "balanced",
                "агрессивная" => "aggressive",
                "защитная" => "defensive",
                "дальняя" => "ranged",
                s => s,
            };
            js::OVERLAY_STANCES
                .iter()
                .position(|s| *s == name)
                .map_or(Change::Invalid, |k| Change::Stance(k as i32))
        }
        ["priority" | "приоритет", skill, n] => match (skill.parse(), n.parse()) {
            (Ok(i), Ok(v)) => Change::Priority(i, v),
            _ => Change::Invalid,
        },
        ["clear", "priority", skill] | ["сбрось", "приоритет", skill] => {
            skill.parse().map_or(Change::Invalid, Change::Clear)
        }
        ["buff" | "баф", mode, name @ ..]
            if !name.is_empty()
                && matches!(*mode, "deny" | "allow" | "clear" | "запрети" | "разреши") =>
        {
            Change::Buff(matches!(*mode, "deny" | "запрети"), name.join(" "))
        }
        ["pull", "off"] | ["не", "агри"] => Change::Pull(Pull::Off),
        ["pull", "auto"] | ["пул", "авто"] => Change::Pull(Pull::Auto),
        ["pull", "leader"] | ["пул", "лидер"] => Change::Pull(Pull::Leader),
        ["assign", "puller"] | ["pull", "bot"] | ["ты", "пулер"] => {
            Change::Pull(Pull::Member(id))
        }
        ["unassign", "puller"] | ["снять", "пулера"] => Change::Release,
        ["stop", "pulling", "and", "return"] | ["не", "агри", "и", "вернись"] => {
            Change::Return
        }
        _ => return None,
    };
    Some((a, ttl))
}

fn mode(p: Pull) -> &'static str {
    match p {
        Pull::Auto => "auto",
        Pull::Off => "off",
        Pull::Leader => "leader",
        Pull::Member(_) => "bot",
    }
}
pub(in crate::game_server::bots::companions) fn answer(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    text: &str,
) -> Option<String> {
    let change = request(text, id)?;
    apply(rt, s, cid, id, text, change)
}

pub(super) fn apply(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    text: &str,
    (action, ttl): (Change, Option<f64>),
) -> Option<String> {
    let session = s.sessions.get(&cid)?;
    let owner = session.actor.as_ref()?.char_id;
    let ru = Language::new(&s.sim.config.bot_population.speech_language, text).russian;
    let say = |en: &str, rus: &str| if ru { rus.to_string() } else { en.to_string() };
    let Some((_, g)) = s.sim.parties.group_for_char(id).filter(|(pid, g)| {
        session.party_id == Some(*pid)
            && g.roster.leader() == owner
            && s.char_to_conn.get(&owner) == Some(&cid)
            && !s.char_to_conn.contains_key(&id)
    }) else {
        return Some(say(
            "Only my party leader can set combat orders.",
            "Боевые приказы отдаёт лидер моей группы.",
        ));
    };
    let now = chatter::clock(s);
    let l = &mut s.sim.living;
    let i = *l.by_id.get(&id)?;
    let b = &l.bots[i];
    if b.dead
        || b.hp <= 0.
        || b.phase != "hot"
        || b.activity != "party_companion"
        || b.karma > 0
        || b.errand.is_some()
    {
        return Some(say(
            "I can't take combat orders now.",
            "Сейчас не могу принять боевой приказ.",
        ));
    }
    let roster = g
        .roster
        .members()
        .iter()
        .filter(|id| l.by_id.contains_key(id))
        .copied()
        .collect::<Vec<_>>();
    let orders = &mut l.bot_visibility.orders;
    orders.expire_policies(now);
    let current = orders.rules(id).pull;
    let kit = &b.profile.as_ref()?.tactics;
    let mut overlay = orders.policy_for(id, owner, now, ttl);
    let mut pull = None;
    let invalid = || {
        say(
            "Use a learned offensive skill and a priority from -50 to 50.",
            "Укажи изученное боевое умение и приоритет от -50 до 50.",
        )
    };
    let returning = action == Change::Return;
    let message = match action {
        Change::Invalid => {
            return Some(say(
                "Unknown combat setting.",
                "Неизвестная боевая настройка.",
            ));
        }
        Change::Status => {
            let seconds = orders
                .overlay(id)
                .map_or(0, |p| (p.until - now + 999) / 1000);
            let mut line = format!(
                "{} / {} / {}s",
                overlay.stance_name(),
                mode(current),
                seconds
            );
            for (skill, n) in overlay.priorities {
                let _ = write!(line, " #{skill} {n:+}");
            }
            for key in overlay.excluded {
                let _ = write!(line, " -{key}");
            }
            return Some(line);
        }
        Change::List => {
            let mut line = say("Combat skills. ", "Боевые умения. ");
            for a in &kit.attacks {
                let skill = a.skill.skill_id;
                let name = rt
                    .world_data
                    .skill_def(skill)
                    .map_or("", |d| d.name.as_str());
                if !super::append_choice(&mut line, format_args!("#{skill} {name} ")) {
                    break;
                }
            }
            if kit.attacks.is_empty() {
                line.push('—')
            }
            return Some(line.trim().into());
        }
        Change::Reset => {
            orders.clear_policy(id);
            l.bots[i].buffs.review = 0;
            return Some(say("Combat orders cleared.", "Боевые приказы сброшены."));
        }
        Change::Stance(code) => {
            overlay.stance = code;
            say(
                &format!("Combat stance set to {}.", overlay.stance_name()),
                &format!("Стойка — {}.", overlay.stance_name()),
            )
        }
        Change::Priority(skill, n) => {
            if !kit.attacks.iter().any(|a| a.skill.skill_id == skill) || !overlay.weight(skill, n) {
                return Some(invalid());
            }
            say(
                &format!("Skill #{skill} priority {n:+}."),
                &format!("Приоритет умения #{skill} — {n:+}."),
            )
        }
        Change::Clear(skill) => {
            if !overlay.weight(skill, 0.) {
                return Some(invalid());
            }
            say(
                &format!("Priority cleared for #{skill}."),
                &format!("Приоритет #{skill} сброшен."),
            )
        }
        Change::Buff(deny, name) => {
            let key = name.replace(' ', "_");
            let Some(spell) = kit.buffs.iter().find(|v| {
                !v.self_only
                    && (v.template.key.eq_ignore_ascii_case(&key)
                        || v.template.name.eq_ignore_ascii_case(&name)
                        || Some(v.template.id) == name.parse().ok())
            }) else {
                return Some(say(
                    "I don't know that party buff.",
                    "Я не знаю такого группового бафа.",
                ));
            };
            if !overlay.exclude(&spell.template.key, deny) {
                return Some(say("Buff list is full.", "Список бафов заполнен."));
            }
            let name = &spell.template.name;
            if deny {
                say(&format!("Skipping {name}."), &format!("Пропускаю {name}."))
            } else {
                say(
                    &format!("I can use {name} again."),
                    &format!("Снова могу использовать {name}."),
                )
            }
        }
        Change::Pull(mode_set) => {
            pull = Some(mode_set);
            say(
                &format!("Pull mode set to {}.", mode(mode_set)),
                &format!("Режим пула — {}.", mode(mode_set)),
            )
        }
        Change::Release => {
            if current != Pull::Member(id) {
                return Some(say("I'm not the puller.", "Пул поручен не мне."));
            }
            pull = Some(Pull::Auto);
            say("Back to automatic pulls.", "Снова автоматический пул.")
        }
        Change::Return => {
            pull = Some(Pull::Off);
            say(
                "No more pulls. Coming back.",
                "Больше не агрю. Возвращаюсь.",
            )
        }
    };
    orders.set_policy(id, owner, &roster, overlay, pull);
    l.bots[i].buffs.review = 0;
    if returning {
        direct(s, id, owner, Motion::Follow)
    }
    Some(message)
}
