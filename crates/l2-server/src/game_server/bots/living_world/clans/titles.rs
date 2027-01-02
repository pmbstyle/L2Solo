//! Title management runs separately from strategy. No periodic SQL reads on
//! installations without a configured model and explicit title opt-in.
use super::*;
use crate::game_server::{
    OutboundCmd, WorldState,
    bots::{
        bot_visibility::refresh_bot_title,
        inference::{Gateway, Request, Work},
    },
    observer_bridge,
};
use crate::persistence::{
    bot_chat::inference::{Audit, Charge},
    bot_clans::titles::{self, BATCH},
};
use l2_bot_population_core::clan_brains_policy as policy;
use l2_clan_core::lifecycle::CLAN_TITLE_MIN_LEVEL;
use serde_json::{Value, json};

const EVENT: &str = "clan_titles";
const RETRY: i64 = 30_000;
const RECHECK: i64 = 300_000;

pub(in crate::game_server) struct Question {
    owner: Owner,
    members: Vec<i64>,
    expected: Vec<i64>,
    more: bool,
    audit: Audit,
}

#[derive(Default)]
pub(in crate::game_server::bots) struct Board {
    next: HashMap<i64, i64>,
    cursor: usize,
    ready: VecDeque<(Box<Question>, Option<Value>)>,
}

struct Snapshot {
    ids: Vec<i64>,
    more: bool,
    context: Value,
}

fn snapshot(
    w: &LoadedWorldData,
    l: &LivingWorld,
    c: &SimClan,
    db: &WorldStore,
) -> Option<Snapshot> {
    if c.level < CLAN_TITLE_MIN_LEVEL || !c.account().autonomous(db).ok()? {
        return None;
    }
    let mut members = db.fetch_clan_members(c.id);
    if members.len() != c.members.len() || members.iter().any(|m| !c.members.contains(&m.id)) {
        return None;
    }
    members.sort_unstable_by_key(|m| (m.id != c.leader_id, m.id));
    let mut ids = Vec::new();
    let mut rows = vec![];
    for m in members {
        let Some(&pos) = l.by_id.get(&m.id) else {
            continue;
        };
        let b = &l.bots[pos];
        if !m.is_bot || b.clan_id != c.id {
            continue;
        }
        let title = titles::clean(&m.title);
        if title.is_empty() {
            ids.push(m.id)
        }
        rows.push(json!({"characterId":m.id,"name":b.name,"title":title,"leader":m.id==c.leader_id,
            "level":b.level,"classId":b.class_id,"className":observer_bridge::class_name(w,b.class_id as i32),"role":recruitment::role(b)}));
    }
    if ids.is_empty() {
        return None;
    }
    let more = ids.len() > BATCH;
    ids.truncate(BATCH);
    let context = json!({"clan":{"name":c.name,"level":c.level,"memberCount":c.members.len(),
        "currentGoal":db.title_goal(c.id).ok()?},"members":rows,"recentHistory":db.title_history(c.id).ok()?,"assignOnlyMemberIds":ids});
    Some(Snapshot { context, ids, more })
}
fn request(c: &SimClan, s: &Snapshot) -> Request {
    let n = s.ids.len();
    Request {
        bot: c.leader_id,
        event: EVENT,
        router: false,
        tokens: policy::title_brain_completion_token_limit(n as f64) as u32,
        messages: vec![
            json!({"role":"system","content":policy::title_brain_system_prompt()}),
            json!({"role":"user","content":s.context.to_string()}),
        ],
        schema: json!({"type":"object","properties":{"assignments":{"type":"array","minItems":n,"maxItems":n,
            "items":{"type":"object","properties":{"characterId":{"type":"integer","enum":s.ids},
                "title":{"type":"string","minLength":2,"maxLength":32}},"required":["characterId","title"],"additionalProperties":false}}},
            "required":["assignments"],"additionalProperties":false}),
    }
}

fn parse(v: &Value) -> Option<Vec<(i64, String)>> {
    let rows = v["assignments"].as_array()?;
    if v.as_object()?.len() != 1 || rows.is_empty() || rows.len() > BATCH {
        return None;
    }
    let mut ids = HashSet::new();
    let mut titles_used = HashSet::new();
    rows.iter()
        .map(|row| {
            let id = row["characterId"].as_i64()?;
            let text = titles::title(row["title"].as_str()?)?;
            (row.as_object()?.len() == 2
                && id > 0
                && ids.insert(id)
                && titles_used.insert(text.to_ascii_lowercase()))
            .then_some((id, text))
        })
        .collect()
}

pub(in crate::game_server::bots) fn receive(
    l: &mut LivingWorld,
    mut job: Box<Question>,
    v: Option<Value>,
    charge: Charge,
) {
    job.audit.charge(charge);
    l.titles.ready.push_back((job, v));
}

fn finish(
    l: &mut LivingWorld,
    db: &mut WorldStore,
    mut job: Box<Question>,
    data: Option<Value>,
    now: i64,
) -> Vec<(i64, String)> {
    let id = job.owner.clan;
    let rows = data.as_ref().and_then(parse).filter(|v| {
        v.len() == job.expected.len() && v.iter().all(|(id, _)| job.expected.contains(id))
    });
    let (updates, outcome, delay) = if let Some(rows) = rows
        && l.clans
            .iter()
            .any(|c| c.id == id && c.leader_id == job.owner.leader && c.level == job.owner.level)
        && rows.iter().all(|(member, _)| {
            l.by_id
                .get(member)
                .is_some_and(|&i| l.bots[i].clan_id == id)
        })
        && let Ok(updated) = db.apply_bot_titles(job.owner, &job.members, &rows, now)
    {
        (updated, "success", if job.more { 1_000 } else { RECHECK })
    } else {
        job.audit.reject("invalid_clan_titles");
        (vec![], "discarded", RETRY)
    };
    l.titles.next.insert(id, now.saturating_add(delay));
    l.record_model_turn(job.audit.finish(now, outcome));
    updates
}

fn advance(
    w: &LoadedWorldData,
    store: &Mutex<WorldStore>,
    l: &mut LivingWorld,
    g: &mut Gateway<Work>,
    goals_first: bool,
    now: i64,
) -> Vec<(i64, String)> {
    if !l.titles.ready.is_empty() {
        if let Ok(mut db) = store.try_lock()
            && let Some((job, v)) = l.titles.ready.pop_front()
        {
            return finish(l, &mut db, job, v, now);
        }
        return vec![];
    }
    if l.clans.is_empty() || !g.background_room() {
        return vec![];
    }
    let i = l.titles.cursor % l.clans.len();
    l.titles.cursor = i + 1;
    let c = &l.clans[i];
    if c.level < CLAN_TITLE_MIN_LEVEL
        || l.titles.next.get(&c.id).is_some_and(|t| *t > now)
        || goals_first && !l.strategies.reviewed(c.id)
        || g.working(c.leader_id)
    {
        return vec![];
    }
    let Ok(db) = store.try_lock() else {
        return vec![];
    };
    let Some(s) = snapshot(w, l, c, &db) else {
        l.titles.next.insert(c.id, now.saturating_add(RECHECK));
        return vec![];
    };
    drop(db);
    let req = request(c, &s);
    let q = Question {
        owner: c.account(),
        members: c.members.clone(),
        expected: s.ids,
        more: s.more,
        audit: g.report(c.leader_id, None, EVENT, "clan", now, false),
    };
    let submitted = g
        .submit(req, Work::Titles(Box::new(q)), |v| parse(v).is_some())
        .is_ok();
    l.titles.next.insert(
        c.id,
        if submitted {
            i64::MAX
        } else {
            now.saturating_add(RETRY)
        },
    );
    vec![]
}

pub(in crate::game_server) fn tick(
    w: &LoadedWorldData,
    store: &Mutex<WorldStore>,
    s: &mut WorldState,
    now: i64,
    out: &mut Vec<OutboundCmd>,
) {
    let cfg = &s.sim.config.clan_simulation;
    if !cfg.enabled || !cfg.management.model_titles {
        return;
    }
    let Some(g) = s.sim.inference.as_deref_mut() else {
        return;
    };
    let goals_first = cfg.management.enabled && cfg.management.model_goals;
    for (id, title) in advance(w, store, &mut s.sim.living, g, goals_first, now) {
        refresh_bot_title(s, id, &title, out)
    }
}

#[cfg(test)]
mod tests;
