//! Resolve reads from the same state used by local replies. No SQLite
//! access while holding the world lock, including on a model follow-up.
use super::*;
use crate::game_server::bots::status;

pub(super) fn resolve(
    w: &LoadedWorldData,
    s: &WorldState,
    b: &BotState,
    t: &Utterance,
    d: &Decision,
) -> Value {
    let cid = t.cid;
    let lang = Language::new(&s.sim.config.bot_population.speech_language, &t.question);
    let now = s.epoch_now_ms();
    let unknown = || json!({"ok":false,"reason":"no_recorded_event"});
    let q = d.query.trim();
    match d.action.as_str() {
        "lookup_game" | "find_item_sources" => s
            .sim
            .inference
            .as_ref()
            .map_or_else(unknown, |g| g.catalog.lookup(w, d)),
        "look_around" => {
            if !s.sim.living.bot_visibility.is_tracked(b.id) {
                return json!({"ok":false,"reason":"no_visible_area"});
            }
            json!({"view":status::nearby(w,s,b,now as u64)})
        }
        "recall_event" => recall(s, t, d),
        "inspect_self" => match d.topic.as_str() {
            "inventory" => json!({"inventory":knowledge::inventory(Some(w),b,q,lang)}),
            "equipment" => json!({"equipment":knowledge::gear(Some(w),b,q,lang)}),
            "relationships" => {
                json!({"relationships":knowledge::relation(s,b,q,&t.question,t.channel,lang)})
            }
            "relationship" if t.channel == Channel::Tell => {
                json!({"relationship":knowledge::reply(Some(w),s,cid,b,t.channel,"remember me")})
            }
            "goals" => json!({"goals":knowledge::goals(Some(w),b,lang,&t.question)}),
            "clan" => json!({"clan":knowledge::reply(Some(w),s,cid,b,t.channel,"your clan")}),
            "party" => json!({"party":knowledge::reply(Some(w),s,cid,b,t.channel,"party")}),
            "skills" => {
                let q = q.to_lowercase();
                let Some(p) = &b.profile else {
                    return json!({"ok":false,"reason":"skills_unknown"});
                };
                let mut seen = 0;
                let mut matches = Vec::new();
                let start = usize::from(d.page.saturating_sub(1)) * js::KNOWLEDGE_PAGE_SIZE;
                for &(id, level, _) in &p.kit.skills {
                    let Some(skill) = w.skill_defs.get(&(id as u32)) else {
                        continue;
                    };
                    if !q.is_empty()
                        && !skill.name.to_lowercase().contains(&q)
                        && q != id.to_string()
                    {
                        continue;
                    }
                    if seen >= start && matches.len() < js::KNOWLEDGE_PAGE_SIZE {
                        matches.push(json!({"id":id,"name":skill.name,"level":level}));
                    }
                    seen += 1;
                }
                json!({"rows":matches,"page":d.page,"total":seen,"hasMore":seen>start+js::KNOWLEDGE_PAGE_SIZE})
            }
            "recent_events" => recall(s, t, d),
            "clan_history" if matches!(t.channel, Channel::Clan(_)) => recall(s, t, d),
            _ => json!({"ok":false,"reason":"private_memory"}),
        },
        _ => unknown(),
    }
}

fn recall(s: &WorldState, t: &Utterance, d: &Decision) -> Value {
    let query = d.query.trim().to_lowercase();
    let past: Vec<_> = s.sessions[&t.cid]
        .bot_dialogue
        .turns
        .iter()
        .rev()
        .filter(|r| r.bot == t.bot && r.player == t.player && r.channel == t.channel)
        .filter(|r| {
            r.question.to_lowercase().contains(&query) || r.answer.to_lowercase().contains(&query)
        })
        .take(4)
        .map(|r| json!({"player":r.question,"reply":r.answer}))
        .collect();
    json!({"source":"recent_conversation","partial":true,"messages":past})
}
