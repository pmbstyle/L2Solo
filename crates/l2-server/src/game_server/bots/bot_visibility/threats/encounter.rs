//! BotPvpRisk.defenseDecision. Only the defender sees its exact resources.
//! Opponents contribute visible equipment, company and coarse HP cues.
use super::*;
use l2_bot_ops_core::bot_roles::{ActorRoleInput, should_rest_for_mana};
use l2_bot_party_core::party_loot_pvp::{aggression_retreat_hp, visible_condition, visible_seen};
use l2_bot_travel_core::spot_contest::{
    self as risk, PersonaTraits, RollPart, VisibleLook, VisibleSide,
};

#[derive(Clone, Copy, Debug)]
struct Choice {
    flee: bool,
    critical_checked: bool,
    threshold: f64,
    critical_chance: f64,
}

#[derive(Clone, Copy)]
struct Assessment {
    own: VisibleSide,
    enemy: VisibleSide,
    estimate: Option<f64>,
    traits: PersonaTraits,
    fear: f64,
    aggression: f64,
}
impl Assessment {
    fn chance(&self) -> f64 {
        risk::can_win_chance(
            self.own,
            self.enemy,
            &self.traits,
            self.fear,
            self.aggression,
            self.estimate,
        )
    }
    fn decide(&self, id: i64, at: u64, defend_party: bool) -> Choice {
        let t = self.traits;
        let roll = risk::tendency_roll(&[
            RollPart::Str("defense"),
            RollPart::Num(id as f64),
            RollPart::Num(at as f64),
        ]);
        Choice {
            flee: !defend_party && roll >= self.chance(),
            critical_checked: false,
            threshold: aggression_retreat_hp(0.15, self.aggression),
            critical_chance: risk::retreat_chance(
                0.15 + 0.45 * t.caution + 0.25 * (1. - t.resilience),
                self.aggression,
            ),
        }
    }
}
impl Choice {
    fn review(&mut self, hp: f64, roll: impl FnOnce() -> f64) -> bool {
        if !self.flee && !self.critical_checked && hp <= self.threshold {
            self.critical_checked = true;
            self.flee = roll() < self.critical_chance;
        }
        self.flee
    }
}

fn gear(w: &LoadedWorldData, s: &WorldState, id: i64) -> VisibleLook {
    let mut look = VisibleLook::default();
    let mut equipped = |slot: i32, item: i64, enchant: f64| {
        if item <= 0 || !matches!(slot, 7 | 10 | 14 | 15) {
            return;
        }
        let Some(meta) = w.static_world.get_item_meta(item as _) else {
            return;
        };
        let rank = risk::grade_rank(&meta.rank);
        if matches!(slot, 7 | 14) {
            look.weapon = rank;
            look.glow = risk::weapon_glow(enchant);
        } else {
            look.body = look.body.max(rank);
        }
    };
    if let Some(p) = player(s, id).and_then(|p| p.actor.as_ref()) {
        for slot in [7, 10, 14, 15] {
            let item = p.paperdoll[slot];
            equipped(slot as i32, item.self_id.into(), item.enchant.into());
        }
    } else if let Some(profile) = bot(s, id).and_then(|b| b.profile.as_ref()) {
        return profile.look;
    }
    look
}

fn pet(s: &WorldState, id: i64) -> f64 {
    if s.npc_world
        .active_summon_for_owner(id)
        .is_some_and(|e| s.hot_world.get_entity(e).is_some_and(|a| alive(&a)))
    {
        1.
    } else {
        0.
    }
}
fn ratio(now: f32, cap: f32) -> f64 {
    (f64::from(now) / f64::from(cap.max(1.))).clamp(0., 1.)
}

pub(in crate::game_server::bots) fn side(
    w: &LoadedWorldData,
    s: &WorldState,
    ids: &[i64],
    own: bool,
) -> VisibleSide {
    let mut result = VisibleSide {
        look: VisibleLook::default(),
        people: 0.,
        strength: 0.,
    };
    for &id in ids {
        let Some(snap) = position(s, id) else {
            continue;
        };
        let look = gear(w, s, id);
        result.look = risk::best_look(&[result.look, look]);
        let companion = pet(s, id);
        result.people += 1. + companion;
        let hp = ratio(snap.hp, snap.max_hp);
        result.strength += companion
            + if own {
                let role = bot(s, id)
                    .map(|b| ActorRoleInput {
                        class_id: Some(b.class_id.into()),
                        level: Some(b.level.into()),
                        bot_character_id: Some(id),
                    })
                    .or_else(|| player(s, id)?.actor.as_ref().map(power::role));
                visible_condition(
                    hp,
                    ratio(snap.cp, snap.max_cp),
                    ratio(snap.mp, snap.max_mp),
                    role.as_ref().is_some_and(should_rest_for_mana),
                    snap.max_cp > 0.,
                )
            } else {
                let cue = snap.flags & l2_hot_world_core::FLAG_COMBAT != 0
                    || player(s, id).is_some_and(|p| {
                        pvp::session_pvp_flag_wire(p, s.now_ms()) > 0
                            || p.actor.as_ref().is_some_and(|a| a.seated)
                    })
                    || bot(s, id).is_some_and(|b| b.flag_until() > s.epoch_now_ms());
                visible_seen(hp, cue)
            };
    }
    result
}

fn assess(w: &LoadedWorldData, s: &WorldState, id: i64, h: &History, now: u64) -> Option<Choice> {
    let d = &s.sim.living.bot_visibility.defense;
    let (a, party) = measure(w, s, id, d.opponents(id, h, now), now, |_| true)?;
    Some(a.decide(id, now, party || d.challenges.target(id, now).is_some()))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn willing(
    w: &LoadedWorldData,
    s: &WorldState,
    id: i64,
    to: i64,
    reason: &str,
    at: u64,
    now: u64,
    ally_allowed: impl Fn(i64) -> bool,
) -> bool {
    let Some((a, _)) = measure(w, s, id, [to], now, ally_allowed) else {
        return false;
    };
    risk::tendency_roll(&[
        RollPart::Str(reason),
        RollPart::Num(id as f64),
        RollPart::Num(to as f64),
        RollPart::Num(at as f64),
    ]) < a.chance()
}

fn measure(
    w: &LoadedWorldData,
    s: &WorldState,
    id: i64,
    targets: impl IntoIterator<Item = i64>,
    now: u64,
    ally_allowed: impl Fn(i64) -> bool,
) -> Option<(Assessment, bool)> {
    let b = bot(s, id)?;
    let here = position(s, id)?;
    let (owner, party) = roster(s, id);
    let own: Vec<_> = party
        .iter()
        .copied()
        .filter(|&m| {
            ally_allowed(m)
                && position(s, m)
                    .is_some_and(|a| alive(&a) && near(&a, &here) && !safe(Some(w), &a))
        })
        .collect();
    let mut theirs = Vec::new();
    let mut fear: f64 = 0.;
    for key in targets {
        let Some(enemy) = position(s, key) else {
            continue;
        };
        if let Some(memory) = b.feelings_for(key, now as i64) {
            fear = fear.max(memory.fear / 30.);
        }
        for other in roster(s, key).1 {
            if !theirs.contains(&other)
                && (other == key || !ally(s, id, owner, &party, other))
                && position(s, other)
                    .is_some_and(|m| alive(&m) && near(&m, &enemy) && !safe(Some(w), &m))
            {
                theirs.push(other);
            }
        }
    }
    let enemy = side(w, s, &theirs, false);
    let rules = &s.sim.config.bot_population;
    let a = Assessment {
        own: side(w, s, &own, true),
        enemy,
        estimate: s.sim.living.estimate_rival(
            b,
            enemy.strength,
            now,
            rules.knowledge_errors_enabled,
        ),
        traits: b.pvp_traits(),
        fear: fear.clamp(0., 1.),
        aggression: rules.pvp_aggression,
    };
    Some((a, own.len() > 1))
}

use crate::game_server::bots::hot_bot_combat::defense;

pub(in crate::game_server::bots) mod escape;

pub(super) struct Plan {
    choice: Choice,
    route: Option<escape::Route>,
    review_at: u64,
    kite_at: u64,
}

pub(super) fn nearest(s: &WorldState, id: i64, now: u64, pressure: bool) -> Option<(i64, f64)> {
    let from = position(s, id)?;
    let d = &s.sim.living.bot_visibility.defense;
    d.opponents(id, d.members.get(&id)?, now)
        .filter_map(|key| {
            let target = position(s, key)?;
            let dist = f64::from(from.x - target.x).hypot(f64::from(from.y - target.y));
            if pressure {
                let p = player(s, key)?;
                if dist > 450.
                    || p.target_id.map(i64::from) != Some(id)
                    || matches!(
                        l2_bot_ops_core::bot_roles::infer_role(&power::role(p.actor.as_ref()?)),
                        "archer" | "mage" | "healer" | "buffer"
                    )
                {
                    return None;
                }
            }
            Some((key, dist))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
}

pub(in crate::game_server::bots::bot_visibility) fn decide(
    w: &LoadedWorldData,
    s: &mut WorldState,
    id: i64,
    now: u64,
) -> bool {
    let Some(h) = s.sim.living.bot_visibility.defense.members.get(&id) else {
        return false;
    };
    let Some(me) = position(s, id) else {
        return false;
    };
    if !s.sim.living.bot_visibility.defense.plans.contains_key(&id) {
        let Some(choice) = assess(w, s, id, h, now) else {
            return false;
        };
        s.sim.living.work.pvp_decisions += 1;
        s.sim.living.bot_visibility.defense.plans.insert(
            id,
            Plan {
                choice,
                route: None,
                review_at: 0,
                kite_at: 0,
            },
        );
    }
    let work = &mut s.sim.living.work;
    let Some(plan) = s.sim.living.bot_visibility.defense.plans.get_mut(&id) else {
        return false;
    };
    #[cfg(test)]
    if s.sim.living.bot_visibility.stand_ground == Some(id) {
        plan.choice.flee = false;
        plan.choice.critical_checked = true;
    }
    let was_running = plan.choice.flee;
    let flee = plan.choice.review(ratio(me.hp, me.max_hp), || {
        risk::tendency_roll(&[
            RollPart::Str("critical"),
            RollPart::Num(id as f64),
            RollPart::Num(now as f64),
        ])
    });
    if flee && !was_running {
        plan.route = None;
        plan.review_at = 0;
        work.pvp_critical_flights += 1;
    }
    flee
}

fn pause(s: &mut WorldState, id: i64, now: u64, delay: u64) {
    if let Some(r) = s.sim.living.bot_visibility.retaliation.get_mut(&id) {
        r.next_action_ms = now.saturating_add(delay);
    }
}

/// A failed kite resumes attacking at once. A fleeing actor keeps trying
/// to find cover until the enemy leaves range or the incident expires.
pub(in crate::game_server::bots::bot_visibility) fn move_away(
    s: &mut WorldState,
    slot: usize,
    now: u64,
    flee: bool,
    budget: &mut defense::Budget,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let id = s.sim.living.bots[slot].id;
    let v = &s.sim.living.bot_visibility;
    if !flee
        && (s.sim.living.bots[slot].role != "archer"
            || !v
                .views
                .get(&id)
                .is_some_and(|v| v.view.combat.weapon_kind.is_bow()))
    {
        return false;
    }
    let Some(mut plan) = s.sim.living.bot_visibility.defense.plans.remove(&id) else {
        return false;
    };
    let can_move = defense::may_move(s, slot, now);
    let mut moving = false;
    if flee && nearest(s, id, now, false).is_none_or(|(_, dist)| dist >= DEFENSE_RADIUS) {
        defense::stop(s, id, now, out);
        drop_retaliation(s, id);
        return true;
    }
    if let Some(route) = plan.route.as_mut() {
        moving = can_move && route.kite != flee && route.step(s, id, now, out);
        if !moving {
            defense::stop(s, id, now, out);
            plan.route = None;
        }
    }
    let ready = if flee { plan.review_at } else { plan.kite_at };
    if !moving
        && can_move
        && now >= ready
        && let Some((enemy, _)) = nearest(s, id, now, !flee)
        && budget.take_review()
    {
        if flee {
            plan.review_at = now.saturating_add(1000);
        } else {
            plan.kite_at = now.saturating_add(3500);
        }
        if let Some(mut path) = escape::plan(s, id, enemy, now, !flee, budget) {
            defense::stop(s, id, now, out);
            moving = path.step(s, id, now, out);
            if moving {
                if flee {
                    s.sim.living.work.pvp_retreats += 1;
                } else {
                    s.sim.living.work.pvp_kites += 1;
                }
                plan.route = Some(path);
            }
        }
    }
    s.sim.living.bot_visibility.defense.plans.insert(id, plan);
    if moving || flee {
        if !moving {
            defense::stop(s, id, now, out);
        }
        pause(s, id, now, if moving { 100 } else { 300 });
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;
    use crate::game_server::clan::tests::setup_clan_runtime;

    #[test]
    fn compare_willingness_and_critical_threshold_against_js() {
        let data: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/bot-threats.json"
        )))
        .unwrap();
        let samples = data["defense"].as_array().unwrap();
        assert_eq!(samples.len(), 243);
        for x in samples {
            let (at, aggression, hp, pet, grade, terror, action, chance, critical): (
                u64,
                f64,
                f64,
                i32,
                String,
                f64,
                String,
                f64,
                f64,
            ) = serde_json::from_value(x.clone()).unwrap();
            let mine = f64::from(pet == 1);
            let his = f64::from(pet == -1);
            let a = Assessment {
                own: VisibleSide {
                    look: risk::build_look(Some(&grade), 3., Some(&grade)),
                    people: 1. + mine,
                    strength: visible_condition(hp / 100., 0.5, 0.7, true, true) + mine,
                },
                enemy: VisibleSide {
                    look: risk::build_look(Some("c"), 3., Some("c")),
                    people: 1. + his,
                    strength: visible_seen(0.4, true) + his,
                },
                estimate: None,
                traits: PersonaTraits {
                    caution: 0.4,
                    assertiveness: 0.6,
                    empathy: 0.25,
                    resilience: 0.8,
                    ..Default::default()
                },
                fear: terror / 30.,
                aggression,
            };
            let mut c = a.decide(201, at, false);
            assert!(
                (a.chance() - chance).abs() < 1e-8,
                "{x}, got {}",
                a.chance()
            );
            assert!((c.critical_chance - critical).abs() < 1e-8);
            assert_eq!(c.flee, action == "flee", "{x}");
            assert!(!a.decide(201, at, true).flee);
            if c.flee {
                continue;
            }
            assert!(!c.review(c.threshold + 0.0001, || panic!()));
            assert!(!c.review(c.threshold, || 1.));
            assert!(!c.review(0.01, || panic!()));
            let mut wounded = a.decide(201, at, true);
            assert!(wounded.review(0.01, || 0.));
            assert!(wounded.review(1., || panic!()));
        }
    }

    #[test]
    fn only_the_attackers_rounded_hp_is_observable_and_only_on_cues() {
        let (_dir, rt) = setup_clan_runtime("pvp-knowledge");
        let mut s = rt.state.lock().unwrap();
        let (id, _, a, _) = fixture(&rt, &mut s);
        s.sessions.get_mut(&2).unwrap().pvp_flag_until_ms = 0;
        let w = &rt.world_data;
        s.hot_world
            .set_vitals(a as u32, 20., 200., 10., 1000., 1., 10.);
        let v = side(w, &s, &[a], false);
        assert_eq!(v.people, 1.);
        assert_eq!(v.strength, 1.);
        s.sessions
            .get_mut(&2)
            .unwrap()
            .actor
            .as_mut()
            .unwrap()
            .seated = true;
        assert_eq!(side(w, &s, &[a], false).strength, 0.25);
        s.hot_world
            .set_vitals(a as u32, 39., 200., 990., 1000., 10., 10.);
        assert_eq!(side(w, &s, &[a], false).strength, 0.25);
        assert!(hit(None, &mut s, id, a, 3000));
        let h = &s.sim.living.bot_visibility.defense.members[&id];
        assert!(!assess(w, &s, id, h, 3100).unwrap().flee);
    }
}
