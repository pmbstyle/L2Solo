//! Project only facts needed for a strategic choice. Read capabilities from
//! learned spells, not from a class name. Group availability changes are
//! bucketed by the same policy as the JS scheduler.
use super::*;
use l2_clan_core::{clan_rules_ext::ALLIANCE_BOT_LEVEL, equipment};
use policy::{
    EquipmentTargetCandidateInput as Upgrade, OpenHallInput, SummaryMemberInput as Member,
};

pub(super) struct View {
    pub snap: policy::SnapshotOutput,
    pub input: policy::SnapshotInput,
    pub committed: bool,
    pub blocked: Vec<String>,
}

pub(super) fn equipped(m: &Member, item: f64, slot: f64) -> bool {
    m.equipped
        .iter()
        .any(|&(id, worn)| id == item && equipment::slot_matches(worn as i32, slot as i32))
}

fn imported(b: &BotState, m: &Member) -> Option<Upgrade> {
    let p = b.extra_stats.get("equipmentPlan")?;
    let item = num(&p["target"]["selfId"]);
    let slot = num(&p["target"]["slot"]);
    let status = p["status"].as_str()?;
    if !equipment::is_acquisition_plan(status, item, slot) || equipped(m, item, slot) {
        return None;
    }
    Some(Upgrade {
        member_id: b.id as f64,
        item_id: item,
        slot,
        role: m.role.clone(),
        plan_status: status.to_owned(),
        plan_strategy: p["strategy"].as_str().unwrap_or_default().to_owned(),
        cost_raw: positive(&p["market"]["price"], &p["bridgeCost"]),
        effort_raw: positive(&p["expectedEffort"], &p["expectedKills"]),
        source_id: string(&p["next"]["spotId"]),
        raid: p["next"]["raidBoss"] == true,
        already_equipped: false,
    })
}

pub(super) fn project(
    l: &LivingWorld,
    w: &LoadedWorldData,
    db: &WorldStore,
    c: &SimClan,
    ledger: &Input,
    cap: u32,
    now: i64,
    discover: bool,
) -> Option<View> {
    let leader = &l.bots[*l.by_id.get(&c.leader_id)?];
    let traits = leader.persona.map(|p| p.traits);
    let mut input = policy::SummaryInput {
        clan_level_raw: c.level.into(),
        clan_capacity_level: c.level.into(),
        leader_id: leader.id as f64,
        leader_drive: leader.persona.map(|p| p.drive.to_owned()),
        leader_traits: traits.map_or([None; 7], |t| {
            [
                t.sociability,
                t.commitment,
                t.caution,
                t.ambition,
                t.assertiveness,
                t.empathy,
                t.resilience,
            ]
            .map(Some)
        }),
        members: vec![],
        warehouse: vec![policy::WarehouseRow {
            self_id: 57.,
            name: None,
            amount: ledger.wallet as f64,
            reserved_amount: 0.,
        }],
        hall_id: None,
        maintenance: 0.,
        income: 0.,
        failure_counts: vec![],
    };
    let tenants = l.tenants(c, w, cap)?;
    input.income = tenants.income;
    let mut open_halls = Vec::new();
    for h in db.fetch_clan_halls() {
        let Some(def) = w.clan_halls.iter().find(|def| def.id == h.hall_id) else {
            continue;
        };
        if h.owner_clan_id == c.id {
            input.hall_id = Some(h.hall_id as f64);
            input.maintenance = h.functions().reserve(def.weekly_rent) as f64;
        } else if c.level >= 2
            && h.owner_clan_id == 0
            && h.state == 1
            && h.auction_end_at > now / 1000
        {
            let price = h
                .minimum_bid
                .max(def.minimum_bid)
                .saturating_add(tenants.desired(def.grade).purchase_reserve(def.weekly_rent));
            open_halls.push(OpenHallInput {
                hall_id: h.hall_id as f64,
                grade: def.grade as f64,
                town: def.town.to_owned(),
                price: price as f64,
                tie_break: h.hall_id as f64,
            });
        }
    }
    open_halls.sort_by_key(|h| (h.price as i64, h.hall_id as i64));
    let preferred_hall_id = open_halls.first().map_or(0., |r| r.hall_id);
    let mut blocked = vec![];
    let mut failure = |v: &Value| {
        if v["retryAllowed"] == false {
            for key in ["bossTemplateId", "raidBossTemplateId", "npcId"] {
                if let Some(id) = v[key].as_u64().filter(|&v| v > 0) {
                    blocked.push(format!("raid:{id}"));
                    break;
                }
            }
            if let Some(id) = string(&v["sourceId"]) {
                blocked.push(id);
            }
        }
    };
    if let Some(memory) = ledger.state["raidFailures"].as_object() {
        for v in memory.values() {
            input.failure_counts.push(num(&v["consecutiveFailures"]));
            failure(v);
        }
    }
    let mut committed = false;
    for key in ["goal", "productionGoal"] {
        let g = &ledger.state[key];
        failure(&g["raidFailure"]);
        let marker = &g["fullRoster"];
        committed |= g["status"] == "executing"
            && marker["clanId"] == c.id
            && g["goalKey"].is_string()
            && marker["goalKey"] == g["goalKey"];
    }
    let roster: Vec<_> = c
        .members
        .iter()
        .filter_map(|id| l.by_id.get(id).map(|&i| &l.bots[i]))
        .filter(|b| b.clan_id == c.id)
        .collect();
    if !roster.iter().any(|b| b.id == leader.id) {
        return None;
    }
    let mut member_towns = vec![];
    let mut equip_candidates = vec![];
    for &b in &roster {
        member_towns.push(b.current_region.to_lowercase());
        committed |= b.activity == "raid"
            || b.party_id
                .as_ref()
                .is_some_and(|id| l.raid_fights.iter().any(|f| !f.killed && f.party_id == *id));
        let mut m = Member {
            id: b.id as f64,
            class_id: b.class_id.into(),
            level: b.level.into(),
            role: recruitment::role(b).to_owned(),
            is_available: b.phase == "cold"
                && b.party_id.is_none()
                && !b.clan_duty()
                && !b.dead
                && !["playerPartyTakeover", "tradeMeeting"].iter().any(|&k| {
                    b.extra_stats
                        .get(k)
                        .is_some_and(|x| !x.is_null() && x != false)
                }),
            cap_tank: b.role == "tank",
            cap_healer: false,
            cap_buffer: false,
            equipped: vec![],
            plan_target_self_id: 0.,
        };
        if let Some(p) = b.profile.as_ref() {
            m.cap_healer =
                b.role == "healer" && p.tactics.restores.iter().any(|s| !s.self_only && !s.mana);
            m.cap_buffer = b.role == "buffer"
                && p.tactics.buffs.iter().any(|s| {
                    !s.self_only
                        && roster.iter().any(|ally| {
                            s.useful(
                                &ally.role,
                                ally.profile
                                    .as_ref()
                                    .is_some_and(|p| p.stats.shield_p_def > 0.),
                                false,
                                &[],
                                0,
                            )
                        })
                });
            m.equipped = p
                .kit
                .items
                .iter()
                .filter(|r| r.equipped && r.amount > 0)
                .map(|r| (f64::from(r.self_id), f64::from(r.slot)))
                .collect();
        }
        if let Some(u) = imported(b, &m).or_else(|| {
            (c.level >= 3 && discover)
                .then(|| l.suppliers.strategic_upgrade(w, b, &m.role))
                .flatten()
        }) {
            m.plan_target_self_id = u.item_id;
            if !u.raid || !u.source_id.as_ref().is_some_and(|id| blocked.contains(id)) {
                equip_candidates.push(u);
            }
        }
        input.members.push(m);
    }
    // A human member counts toward the actual capacity, but cannot be used
    // for an autonomous assembly, spell, payment or equipment purchase.
    if roster.len() < c.members.len() {
        for player in db
            .fetch_clan_members(c.id)
            .into_iter()
            .filter(|m| !m.is_bot && c.members.contains(&m.id))
        {
            input.members.push(Member {
                id: player.id as f64,
                class_id: player.class_id.into(),
                level: player.level.into(),
                role: "player".into(),
                is_available: false,
                cap_tank: false,
                cap_healer: false,
                cap_buffer: false,
                equipped: vec![],
                plan_target_self_id: 0.,
            });
        }
    }
    let goal = &ledger.state["goal"];
    if goal["plan"]["kind"] == "alliance_trial" && goal["status"] != "completed" {
        committed |= leader.level >= ALLIANCE_BOT_LEVEL as i32
            && roster
                .iter()
                .filter(|b| b.level >= ALLIANCE_BOT_LEVEL as i32)
                .count()
                >= 4;
    }
    let input = policy::SnapshotInput {
        summary_input: input,
        bot_level: ALLIANCE_BOT_LEVEL as f64,
        advance_adena_cost: clan_level_requirement(c.level).map_or(0., |req| req.adena as f64),
        equip_candidates,
        open_halls,
        member_towns,
        preferred_hall_id,
        has_active_strategy: ledger.previous().is_some(),
        active_target_adena: ledger
            .previous()
            .and_then(|s| s["target"]["adena"].as_f64()),
    };
    Some(View {
        snap: policy::snapshot(&input),
        input,
        committed,
        blocked,
    })
}
