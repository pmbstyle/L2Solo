use super::*;
use std::fmt::Write;

const PAGE: usize = 6;
fn assignment(op: &str) -> Option<(usize, i64)> {
    let (slot, member) = op.strip_prefix("assign_")?.split_once('_')?;
    let slot = slot.parse::<usize>().ok()?;
    let id = member.parse::<i64>().ok()?;
    (slot < 3 && id > 0 && op == format!("assign_{slot}_{id}")).then_some((slot, id))
}
fn blood(op: &str) -> Option<i64> {
    let id = op.strip_prefix("choose_blood_")?.parse::<i64>().ok()?;
    (id > 0 && op == format!("choose_blood_{id}")).then_some(id)
}
fn page(op: &str) -> Option<usize> {
    op.strip_prefix("status_")?.parse().ok()
}

pub(in crate::game_server) fn permits(npc: i32, op: &str) -> bool {
    match npc as u32 {
        ALLIANCE_NPC_RODEMAI => matches!(
            op,
            "start" | "accept" | "finish" | "complete" | "show_quest"
        ),
        ALLIANCE_NPC_ALTAR => matches!(op, "pledge" | "show_quest"),
        ALLIANCE_NPC_ATHREA => matches!(op, "chests" | "blood" | "show_quest"),
        ALLIANCE_NPC_KALIS => {
            matches!(
                op,
                "ritual" | "poison" | "deliver" | "cure" | "exchange" | "fail" | "show_quest"
            ) || assignment(op).is_some()
                || blood(op).is_some()
                || page(op).is_some()
        }
        _ => false,
    }
}

fn candidates(s: &WorldState, id: i64, clan: i64) -> Vec<(i64, String)> {
    let mut people: Vec<_> = s
        .sessions
        .values()
        .filter_map(|p| {
            let a = p.actor.as_ref()?;
            (p.phase == ConnPhase::InWorld
                && a.clan_id == clan
                && a.char_id != id
                && alive(s, a.char_id)
                && p.active_trade.is_none()
                && a.private_store_type == 0)
                .then(|| (a.char_id, a.name.clone()))
        })
        .collect();
    #[cfg(feature = "bots")]
    bots::companions::alliance::candidates(s, id, clan, &mut people);
    people.sort_unstable_by_key(|p| p.0);
    people.dedup_by_key(|p| p.0);
    people
}

fn link(action: &str, label: &str) -> String {
    format!("<a action=\"bypass -h quest 501 {action}\">{label}</a>")
}
fn safe(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
        .take(24)
        .collect()
}
fn name(s: &WorldState, id: i64) -> String {
    if id == 0 {
        return "(choose)".to_owned();
    }
    if let Some(a) = s
        .char_to_conn
        .get(&id)
        .and_then(|key| s.sessions.get(key))
        .and_then(|p| p.actor.as_ref())
    {
        return safe(&a.name);
    }
    #[cfg(feature = "bots")]
    if let Some(&i) = s.sim.living.by_id.get(&id) {
        return safe(&s.sim.living.bots[i].name);
    }
    format!("#{id}")
}

fn choose(s: &WorldState, clan: i64, q: &Quest, page: usize) -> String {
    let list = candidates(s, q.leader_id, clan);
    let last = list.len().saturating_sub(1) / PAGE;
    let page = page.min(last);
    let mut html = "Choose three clan members. Click a number to assign that task.<br>".to_owned();
    for (i, &id) in q.selection.iter().enumerate() {
        let label = ALLIANCE_HERBS[i].name;
        let _ = write!(html, "{}. {} &gt; {} ", i + 1, label, name(s, id));
        if id != 0 {
            let option = if id == q.blood_id {
                "(Blood)".to_owned()
            } else {
                link(&format!("choose_blood_{id}"), "Carry blood")
            };
            html.push_str(&option);
        }
        html.push_str("<br>");
    }
    for (id, n) in list.iter().skip(page * PAGE).take(PAGE) {
        let _ = write!(html, "{} ", safe(n));
        for i in 0..3 {
            html.push_str(&link(&format!("assign_{i}_{id}"), &format!("[{}]", i + 1)));
            html.push(' ');
        }
        html.push_str("<br>");
    }
    if page > 0 {
        html.push_str(&link(&format!("status_{}", page - 1), "Back"));
    }
    if page < last {
        html.push_str(&link(&format!("status_{}", page + 1), "Next"));
    }
    if !q.selection.contains(&0) {
        html.push_str("<br>All three must die at the altar. Bring resurrection scrolls.<br>");
        html.push_str(&link("ritual", "Begin the ritual"));
    }
    html
}

fn render(s: &WorldState, clan: i64, id: i64, npc: u32, index: usize) -> String {
    let Some(q) = s.sim.alliance.trials.get(&clan) else {
        return if npc == ALLIANCE_NPC_RODEMAI {
            format!(
                "Your clan must be level 3. Three clan members must swear loyalty.<br>{}",
                link("accept", "Accept the trial")
            )
        } else {
            "Talk to Sir Kristof Rodemai to start the trial.".to_owned()
        };
    };
    if npc == ALLIANCE_NPC_RODEMAI {
        return if q.leader_id == id && q.stage == Stage::Cured {
            link("finish", "Give the Voucher of Faith to Sir Kristof Rodemai")
        } else {
            "Visit Witch Kalis with your clan.".to_owned()
        };
    }
    let me = q.member(id);
    if npc == ALLIANCE_NPC_ALTAR && q.stage == Stage::Loyalty && me.is_some_and(|m| !m.pledged) {
        return link("pledge", "Swear loyalty and sacrifice my life");
    }
    if npc == ALLIANCE_NPC_ATHREA
        && q.stage == Stage::Gathering
        && me.is_some_and(|m| m.blood)
        && !q.blood_obtained
    {
        return match q.chests.as_ref() {
            Some(c) if c.bingo >= 4 => link("blood", "Collect the Blood of Eva"),
            Some(c) if c.deadline > s.epoch_now_ms() => {
                format!("Open the chests. {} of 4 successes.", c.bingo)
            }
            _ if q.chest_attempts > 0 => link("chests", "Try again for 10,000 adena"),
            _ => link("chests", "Open 16 chests in one minute"),
        };
    }
    if npc != ALLIANCE_NPC_KALIS {
        return "You have no task here.".to_owned();
    }
    if q.leader_id != id {
        return if let Some(m) = me {
            let task = match q.duty(id, s.epoch_now_ms()) {
                Some(l2_clan_core::alliance::Duty::Return) => {
                    link("deliver", "Hand over the items to my leader")
                }
                Some(l2_clan_core::alliance::Duty::Altar) => {
                    "Go to the altar and swear loyalty.".into()
                }
                Some(l2_clan_core::alliance::Duty::WaitForRitual) => {
                    "Wait for all three sacrifices.".into()
                }
                Some(l2_clan_core::alliance::Duty::Herb(_)) => ALLIANCE_HERBS
                    .iter()
                    .find(|h| h.item_id == m.item_id)
                    .map_or_else(String::new, |h| {
                        format!("Find the {} in {}.", h.name, h.area)
                    }),
                Some(l2_clan_core::alliance::Duty::GuardLeader) => "Stay by your leader.".into(),
                _ if m.blood && !q.blood_obtained => "Seek Witch Athrea.".into(),
                _ => "Your work is complete.".into(),
            };
            if q.stage == Stage::Gathering && m.herb && !m.delivered && m.blood && !q.blood_obtained
            {
                format!(
                    "{task}<br>{}",
                    link("deliver", "Give the herb to my leader first")
                )
            } else {
                task
            }
        } else {
            "Only selected clan members can help.".to_owned()
        };
    }
    let mut text = if q.stage == Stage::Started {
        choose(s, clan, q, index)
    } else {
        let mut detail = String::new();
        for (i, m) in q.members.iter().enumerate() {
            let status = if q.stage == Stage::Loyalty {
                if m.loyalty_delivered {
                    "Delivered"
                } else if m.pledged {
                    "Sacrificed"
                } else {
                    "At the altar"
                }
            } else if m.done() {
                "Delivered"
            } else if !m.herb {
                ALLIANCE_HERBS[i].area
            } else if m.blood && !q.blood_obtained {
                "Seeking blood"
            } else {
                "Returning"
            };
            let _ = write!(detail, "{} - {status}<br>", name(s, m.id));
        }
        let action = match q.stage {
            Stage::Loyalty if q.members.iter().all(|m| m.loyalty_delivered) => {
                link("poison", "Accept the lethal poison")
            }
            Stage::Loyalty => "Resurrect the three couriers after their sacrifice.".into(),
            Stage::Gathering if q.members.iter().all(|m| m.done()) => {
                link("cure", "Make the antidote")
            }
            Stage::Gathering => "Stay alive until all ingredients arrive.".into(),
            Stage::Cured => {
                "Drink the Potion of Recovery. Take the voucher to Sir Kristof Rodemai.".into()
            }
            _ => String::new(),
        };
        format!("{detail}{action}<br>{}", link("status_0", "Refresh"))
    };
    text.push_str("<br>");
    text.push_str(&link("fail", "Abandon the trial"));
    text
}

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server) fn talk(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    conn: u64,
    actor: i64,
    npc: i32,
    op: &str,
    out: &mut Out,
) -> Option<String> {
    let p = s.sessions.get(&conn)?;
    let a = p.actor.as_ref()?;
    let t = p.active_npc_talk.as_ref()?;
    let clan = a.clan_id;
    let role = npc as u32;
    if !permits(npc, op)
        || !online(s, actor)
        || a.char_id != actor
        || p.active_trade.is_some()
        || a.private_store_type != 0
        || t.self_id != role
        || !near(s, actor, t.object_id, ALLIANCE_INTERACTION_RADIUS)
        || !s
            .npc_world
            .npcs
            .get(&t.object_id)
            .is_some_and(|n| !n.dead && n.template.self_id == role)
    {
        return None;
    }
    let html = |body: &str| {
        Some(format!(
            "<html><body><font color=\"LEVEL\">Proof of Clan Alliance</font><br>{body}</body></html>"
        ))
    };
    if clan <= 0 {
        return html("You must be a member of a level 3 clan.");
    }
    if !load(w, db, s, out) {
        return html("The trial is unavailable.");
    }
    let checked = db
        .lock()
        .ok()?
        .check_player_trial(clan, s.epoch_now_ms())
        .ok()?;
    if let Some(failed) = checked {
        publish(w, db, s, clan, failed, out);
    }
    if op != "show_quest" && page(op).is_none() {
        let action =
            match op {
                "accept" | "start" => None,
                "complete" | "finish" => Some(Action::Finish),
                "ritual" => {
                    let list = candidates(s, actor, clan);
                    if !s.sim.alliance.trials.get(&clan).is_some_and(|q| {
                        q.selection.iter().all(|id| list.iter().any(|r| r.0 == *id))
                    }) {
                        return html("Choose three available clan members.");
                    }
                    Some(Action::Ritual)
                }
                "pledge" => Some(Action::Pledge),
                "deliver" => Some(Action::Deliver),
                "poison" => Some(Action::Poison),
                "chests" => Some(Action::Chests {
                    rolls: std::array::from_fn(|_| s.npc_world.rng.next_f64()),
                }),
                "blood" => Some(Action::Blood),
                "exchange" | "cure" => Some(Action::Cure),
                "fail" => Some(Action::Fail),
                _ if assignment(op).is_some() => {
                    let (slot, id) = assignment(op)?;
                    if !candidates(s, actor, clan).iter().any(|r| r.0 == id) {
                        return html("That member is unavailable.");
                    }
                    Some(Action::Assign { slot, id })
                }
                _ => Some(Action::ChooseBlood(blood(op)?)),
            };
        if let Err(reason) = act(w, db, s, clan, actor, action, out) {
            let why = match reason {
                "already_has_proof" => "You already have the Proof of Alliance.",
                "chest_retry_costs_10000_adena" => "Another attempt costs 10,000 adena.",
                "return_to_your_leader" => "Return to your clan leader.",
                "clan_level_three_required" => "Your clan must be level 3.",
                "quest_limit" => "Your quest log is full.",
                "missing_item" => "A required quest item is missing.",
                _ => "You cannot do that at this stage.",
            };
            return html(why);
        }
        if action == Some(Action::Finish) {
            return html("You have earned the Proof of Alliance.");
        }
        if action == Some(Action::Fail) {
            return html("The trial has ended.");
        }
    }
    html(&render(s, clan, actor, role, page(op).unwrap_or(0)))
}
