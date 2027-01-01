//! Resolve only facts this bot owns. No directory scan, separate SQLite
//! read, remote completion, or promotion to the visible world for a tell.
use super::super::{availability, invite, social};
use super::*;
use crate::game_server::bots::status;

fn item_name<'a>(world: Option<&'a LoadedWorldData>, id: u32, fallback: &'a str) -> &'a str {
    world
        .and_then(|w| w.static_world.get_item_meta(id))
        .map(|row| row.name.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}

pub(super) fn inventory(w: Option<&LoadedWorldData>, b: &BotState, query: &str, lang: Language) -> String {
    // Kit = last acknowledged rows. Pending additions, withdrawals,
    // spending and reservations are part of the live balance.
    let Some(p) = b.profile.as_ref() else {
        return lang.segments(js::inventory_reply_segments(false, false, &[], query));
    };
    let needle = query.to_lowercase();
    let mut seen = std::collections::HashSet::new();
    let mut exact = Vec::new();
    let mut suggestion = None;
    let items = p
        .kit
        .items
        .iter()
        .map(|i| (i.self_id, i.name.as_str()))
        .chain(b.bag.edits.iter().map(|i| (i.self_id, "")))
        .chain(std::iter::once((57, "Adena")));
    for (id, name) in items {
        if !seen.insert(id) {
            continue;
        }
        let name = item_name(w, id, name);
        let lower = name.to_lowercase();
        if !lower.contains(&needle) {
            continue;
        }
        let count = if id == 57 { b.adena } else { b.spare(id) };
        if count <= 0 {
            continue;
        }
        let row = (name.to_owned(), Some(count as f64));
        if lower == needle {
            exact.push(row)
        } else if suggestion.is_none() {
            suggestion = Some(row)
        }
    }
    if exact.is_empty() {
        exact.extend(suggestion)
    }
    lang.segments(js::inventory_reply_segments(true, false, &exact, query))
}

pub(super) fn gear(w: Option<&LoadedWorldData>, b: &BotState, text: &str, lang: Language) -> String {
    let weapon = text.contains("weapon") || text.contains("оруж");
    let armor = text.contains("armor") || text.contains("armour") || text.contains("брон");
    let Some(p) = b.profile.as_ref() else {
        return lang
            .translate("I can't check my equipment right now.")
            .into();
    };
    let mut equipped: Vec<_> = p.kit.items.iter().filter(|i| i.equipped).collect();
    equipped.sort_unstable_by_key(|i| (i.slot != 7, i.slot, i.id));
    let names = equipped
        .into_iter()
        .filter_map(|it| {
            let meta = w.and_then(|w| w.static_world.get_item_meta(it.self_id));
            if weapon && !armor && !meta.map_or(it.slot == 7, |m| m.kind.starts_with("Weapon")) {
                return None;
            }
            if armor && !weapon && !meta.map_or(it.slot != 7, |m| m.kind.starts_with("Armor")) {
                return None;
            }
            let name = item_name(w, it.self_id, &it.name);
            if name.is_empty() {
                return None;
            }
            let mut s = if it.enchant > 0 {
                format!("+{} {name}", it.enchant)
            } else {
                name.into()
            };
            if let Some(m) = meta
                && !m.rank.is_empty()
                && m.rank != "NONE"
                && m.rank != "none"
            {
                s.push_str(&format!(" [{}]", m.rank));
            }
            Some(s)
        })
        .collect::<Vec<_>>();
    if names.is_empty() {
        return if lang.russian {
            "Сейчас на мне такого нет."
        } else {
            "Nothing like that equipped."
        }
        .into();
    }
    if lang.russian {
        format!("На мне {}", names.join(", "))
    } else {
        lang.fill("I'm wearing {0}.", &[names.join(", ")])
    }
}

pub(super) fn relation(
    state: &WorldState,
    bot: &BotState,
    query: &str,
    text: &str,
    channel: Channel,
    lang: Language,
) -> String {
    if channel != Channel::Tell {
        return lang.segments(js::relationship_reply_segments(
            Some("private_memory"),
            None,
            &[],
            text,
        ));
    }
    let l = &state.sim.living;
    let target = l.named(query);
    let feelings = target.and_then(|id| bot.feelings_for(id, state.epoch_now_ms()));
    let kind = feelings.map(|f| {
        if f.hostility >= 6. {
            "hostile"
        } else if f.trust >= 6. || f.affinity > 0. {
            "friendly"
        } else {
            "neutral"
        }
    });
    let reasons = target.map(|id| bot.chat_reasons(id)).unwrap_or_default();
    lang.segments(js::relationship_reply_segments(None, kind, &reasons, text))
}

pub(super) fn goals(world: Option<&LoadedWorldData>, b: &BotState, lang: Language, text: &str) -> String {
    let plan = b.extra_stats.get("equipmentPlan");
    let target = plan
        .and_then(|g| g.pointer("/target/name").or_else(|| g.get("targetName")))
        .and_then(|n| n.as_str())
        .filter(|s| !s.is_empty());
    let status = plan.and_then(|g| g.get("status")).and_then(|s| s.as_str());
    let errand = b
        .errand
        .as_ref()
        .and_then(|e| e.purchase_item())
        .map(|id| item_name(world, id, ""))
        .filter(|s| !s.is_empty());
    if b.on_ambition() {
        return if lang.russian {
            "Делаю квест на пятый уровень клана."
        } else {
            "I'm working on Proof of Clan Ambition."
        }
        .into();
    }
    lang.segments(js::goal_reply_segments(
        target,
        status,
        errand,
        &[],
        None,
        text,
    ))
}

pub(in crate::game_server::bots::companions) fn reply(
    world: Option<&LoadedWorldData>,
    state: &WorldState,
    cid: u64,
    b: &BotState,
    channel: Channel,
    text: &str,
) -> String {
    let now = state.epoch_now_ms();
    let session = &state.sessions[&cid];
    let actor = session
        .actor
        .as_ref()
        .expect("addressed by logged-in player");
    let language = &state.sim.config.bot_population.speech_language;
    let lang = Language::new(language, text);
    let lower = js::speech_intent_text(language, &text.to_lowercase(), &b.name);
    let has = |sub: &[&str]| sub.iter().any(|s| lower.contains(s));
    let (hostile, _, hostility) = social(state, cid, b);
    if hostile || hostility >= 8. {
        return if lang.russian {
            "Слышу тебя, но пока тебе не доверяю."
        } else {
            lang.translate("I hear you, but I don't trust you enough yet.")
        }
        .into();
    }
    if b.dead || b.hp <= 0. {
        return if lang.russian {
            "Я погиб. Вернусь из города, как смогу."
        } else {
            lang.translate("I died out here. Running back from town when I can.")
        }
        .into();
    }
    if let Some(read) = js::read_for_question(text) {
        let q = read.query.as_deref().unwrap_or("");
        match read.topic {
            Some("inventory") => return inventory(world, b, q, lang),
            Some("relationships") => return relation(state, b, q, text, channel, lang),
            Some("goals") => return goals(world, b, lang, text),
            _ => {}
        }
        if read.action == "look_around" {
            if let Some(w) = world
                && state.sim.living.bot_visibility.is_tracked(b.id)
            {
                return status::nearby(w, state, b, now as u64);
            }
            return lang
                .translate("I can't see what's around me right now.")
                .into();
        }
    }
    if js::wants_equipment(&lower) {
        return gear(world, b, &lower, lang);
    }
    let recent: Vec<_> = session
        .bot_dialogue
        .recent(actor.char_id, channel, now)
        .filter(|t| t.bot == b.id)
        .take(4)
        .map(|t| t.question.clone())
        .collect();
    if js::is_equipment_followup(&lower, &recent)
        && let Some(previous) = recent.iter().find(|q| js::wants_equipment(q))
    {
        return gear(world, b, &previous.to_lowercase(), lang);
    }
    if has(&["gear goal", "цель", "цели", "планиру"]) {
        return goals(world, b, lang, text);
    }
    if has(&["clan", "клан", "guild"]) {
        if let Some(c) = state
            .sim
            .living
            .clans
            .iter()
            .find(|c| b.clan_id > 0 && c.id == b.clan_id)
        {
            let role = match (b.id == c.leader_id, lang.russian) {
                (true, true) => "Глава",
                (false, true) => "Участник",
                (true, false) => "Leader",
                _ => "Member",
            };
            return format!(
                "{role} · {} · Lv. {} · {} {}",
                c.name,
                c.level,
                c.members.len(),
                if lang.russian {
                    "в клане"
                } else {
                    "members"
                }
            );
        }
        return if b.clan_id > 0 {
            format!("Clan #{}", b.clan_id)
        } else if lang.russian {
            "Я пока без клана.".into()
        } else {
            lang.translate("I'm not in a clan.").into()
        };
    }
    if js::wants_relationships(&lower) || has(&["remember me", "помнишь меня", "друзья"])
    {
        let (_, familiar, friendly) = b.friendship(actor.char_id, now);
        return if friendly {
            if lang.russian {
                "Конечно помню, мы друзья!"
            } else {
                "We're on good terms."
            }
        } else if familiar > 0. {
            if lang.russian {
                "Мы уже общались."
            } else {
                "We've talked before."
            }
        } else if lang.russian {
            "Мы только познакомились."
        } else {
            "We've only just met."
        }
        .into();
    }
    let region = if b.current_region.is_empty() {
        &b.home_region
    } else {
        &b.current_region
    };
    let mut region = js::location_clean_name(Some(region));
    if region.is_empty() {
        region = js::location_clean_name(Some(&b.town));
    }
    if region.is_empty() {
        region = format!("({}, {})", b.loc_x, b.loc_y);
    }
    let activity = lang.activity(&b.activity);
    if has(&["where", "где", "координат", "location"]) {
        if lang.russian {
            return format!("Я рядом с {region}, сейчас {activity}.");
        }
        return lang.fill(
            "{0} here. I'm {1} near {2}.",
            &[b.name.clone(), activity, region],
        );
    }
    if b.activity == "resting" || b.hp < b.max_hp * 0.35 {
        let hp = format!("{:.0}", 100. * b.hp / b.max_hp.max(1.));
        if lang.russian {
            return format!("Отдыхаю, осталось примерно {hp}% HP.");
        }
        return lang.fill("I'm recovering for a bit, HP is around {0}%.", &[hp]);
    }
    if l2_bot_ai_core::dialogue_policy::party_should_check(&lower, None, None)
        || has(&["party", "пати", "групп", "invite", "team"])
    {
        if state
            .sim
            .parties
            .group_for_char(b.id)
            .is_some_and(|(_, g)| g.roster.contains(actor.char_id))
        {
            return if lang.russian {
                "Мы уже в одной группе."
            } else {
                "We're already in the same party."
            }
            .into();
        }
        match invite::check(state, b.id, None).and_then(|b| availability(state, cid, b, false)) {
            Ok(()) => {
                if lang.russian {
                    return format!("Свободен. Приглашай, я рядом с {region}.");
                }
                let template = match b.persona.map(|p| p.drive) {
                    Some("wealth") => "If it is a practical run, invite me by name near {0}.",
                    Some("social") => "I am open to a steady party. Invite me by name near {0}.",
                    _ => "I'm available for a party near {0}.",
                };
                return lang.fill(template, &[region]);
            }
            Err(reason) => return lang.translate(reason).into(),
        }
    }
    if has(&[
        "what do you hunt",
        "what are you hunting",
        "кого бьёшь",
        "кого бьешь",
        "кого охот",
    ]) && !b.mob_name.is_empty()
        && b.activity == "hunting"
    {
        return format!("{} · {region}", b.mob_name);
    }
    if lang.russian {
        return format!("Я в районе {region}, сейчас {activity}.");
    }
    lang.fill("Hey. I'm {0} near {1} right now.", &[activity, region])
}
