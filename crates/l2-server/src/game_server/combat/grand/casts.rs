//! GrandBossRuntime.cast, using the C4 definitions, cooldowns and combat
//! effects. Reservation spends MP once. A dead or disabled caster cannot
//! finish the spell, even if its template is already alive on another spawn.
use super::*;
use crate::game_server::combat::npc_blow;
use crate::game_server::{bots, effects};

#[derive(Clone, Copy)]
pub(super) struct Cast {
    pub caster: u32,
    target: u32,
    template: u32,
    skill: u32,
    level: i32,
    due: u64,
    magic: bool,
    range: f64,
}

fn can_act(s: &WorldState, c: &Cast, now: u64) -> bool {
    native(s, c.caster, c.template).is_some()
        && alive(s, c.target).is_some()
        && l2_hot_combat_core::can_cast(&effects::npc_impairments(s, c.caster, now), c.magic)
}

pub(super) fn start(
    world: &LoadedWorldData,
    s: &mut WorldState,
    caster: u32,
    target: u32,
    skill: u32,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(npc) = s.npc_world.npcs.get(&caster) else {
        return;
    };
    let template = npc.template.self_id;
    let rank = match (template, skill) {
        (NURSE, 4020 | 4024) | (HEALER, 4516) | (ORFEN, 4064) => 1,
        (RIBA, 4067) => 4,
        _ => return,
    };
    let Some(def) = world.npc_skill_def(skill) else {
        return;
    };
    let Some(row) = def.resolve_level_def(rank).filter(|r| r.level == rank) else {
        return;
    };
    let Some(from) = native(s, caster, template) else {
        return;
    };
    let Some(dest) = alive(s, target) else {
        return;
    };
    let range = f64::from(def.distance.max(40));
    if def.passive
        || distance(&from, &dest) > range
        || f64::from(from.mp) < row.mp
        || s.npc_world.grand.pending.iter().any(|c| c.caster == caster)
        || s.npc_world
            .npc_skill_cooldowns
            .get(&caster)
            .and_then(|m| m.get(&skill))
            .is_some_and(|t| *t > now)
        || !l2_hot_combat_core::can_cast(&effects::npc_impairments(s, caster, now), def.spell)
        || !s.geodata.has_line_of_sight(
            (from.x as i32, from.y as i32, from.z as i32),
            (dest.x as i32, dest.y as i32, dest.z as i32),
        )
    {
        return;
    }
    let hit = def.hit_time.max(0);
    let reuse = row.reuse.unwrap_or(def.reuse).max(0);
    let due = now.saturating_add(hit as u64);
    let _ = s.hot_world.set_vitals(
        caster,
        from.hp,
        from.max_hp,
        (from.mp - row.mp as f32).max(0.),
        from.max_mp,
        from.cp,
        from.max_cp,
    );
    s.npc_world
        .npc_skill_cooldowns
        .entry(caster)
        .or_default()
        .insert(skill, now.saturating_add(reuse as u64));
    let _ = s.hot_world.stop_movement(caster);
    if let Some(f) = s
        .npc_world
        .npcs
        .get_mut(&caster)
        .and_then(|npc| npc.combat.as_mut())
    {
        f.pending_hit = None;
        f.swing_end_ms = due;
        f.combat_active_at_ms = now;
    }
    s.npc_world.grand.pending.push(Cast {
        caster,
        target,
        template,
        skill,
        level: rank,
        due,
        magic: def.spell,
        range,
    });
    let packet = encode_skill_started(
        caster as i32,
        target as i32,
        skill as i32,
        rank,
        hit,
        reuse,
        from.x as i32,
        from.y as i32,
        from.z as i32,
    );
    broadcast_to_npc_viewers(s, caster, Some(target), &packet, out);
}

pub(super) fn release(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let mut i = 0;
    while i < s.npc_world.grand.pending.len() {
        let c = s.npc_world.grand.pending[i];
        if !can_act(s, &c, now) {
            s.npc_world.grand.pending.swap_remove(i);
            cancel(s, c.caster, out);
        } else if now < c.due {
            i += 1;
        } else {
            s.npc_world.grand.pending.swap_remove(i);
            land(world, store, s, c, now, out);
        }
    }
}
pub(super) fn cancel(s: &mut WorldState, caster: u32, out: &mut Vec<OutboundCmd>) {
    if alive(s, caster).is_some() {
        let packet = l2_c4_protocol::game_responses::encode_magic_skill_canceld(caster as i32);
        broadcast_to_npc_viewers(s, caster, None, &packet, out);
    }
}

fn land(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    c: Cast,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(def) = world.npc_skill_def(c.skill) else {
        return;
    };
    let Some(row) = def.resolve_level_def(c.level) else {
        return;
    };
    let Some(from) = native(s, c.caster, c.template) else {
        return;
    };
    let Some(dest) = alive(s, c.target) else {
        return;
    };
    if distance(&from, &dest) > c.range + 500. {
        cancel(s, c.caster, out);
        return;
    }
    if c.skill == 4067 {
        let tmpl = Arc::clone(&s.npc_world.npcs[&c.caster].template);
        let conn = s.char_to_conn.get(&i64::from(c.target)).copied();
        let Some(defense) = conn
            .and_then(|id| s.sessions.get(&id))
            .and_then(|v| v.actor.as_ref())
            .map(|v| v.combat.p_def)
            .or_else(|| bots::bot_melee_target(s, c.target).map(|b| b.p_def))
        else {
            return;
        };
        npc_blow::release(
            world,
            store,
            s,
            c.caster,
            &tmpl,
            c.target,
            conn,
            defense,
            from,
            npc_blow::Blow {
                self_id: c.skill,
                level: c.level as u32,
                power: row.power,
                duration_ms: f64::from(def.buff),
                raw_distance: f64::from(def.distance),
            },
            now,
            out,
        );
        return;
    }
    let packet =
        encode_magic_skill_launched(c.caster as i32, c.skill as i32, c.level, &[c.target as i32]);
    broadcast_to_npc_viewers(s, c.caster, Some(c.target), &packet, out);
    if c.skill == 4064 {
        let show = s.npc_world.show_monster_level;
        effects::apply_skill_effect_to_target(
            world, store, s, c.caster, c.target, c.skill, c.level, now, show, out,
        );
        return;
    }
    let hp = (dest.hp + row.power.max(0.) as f32).min(dest.max_hp);
    let _ = s.hot_world.set_vitals(
        c.target,
        hp,
        dest.max_hp,
        dest.mp,
        dest.max_mp,
        dest.cp,
        dest.max_cp,
    );
    let packet = encode_status_update(
        c.target as i32,
        &[9, 10],
        &[f64::from(hp.round()), f64::from(dest.max_hp.round())],
    );
    broadcast_to_npc_viewers(s, c.target, Some(c.caster), &packet, out);
}
