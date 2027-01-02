use super::*;

// Restore HP into the fresh catalog entity. Never import object identifiers,
// attackability, template stats, targets, aggro or arbitrary movement state.
fn health(s: &mut WorldState, id: u32, hp: f32) {
    if hp > 0.
        && hp.is_finite()
        && let Some(e) = s.hot_world.get_entity(id)
    {
        s.hot_world.set_vitals(
            id,
            hp.min(e.max_hp),
            e.max_hp,
            e.mp,
            e.max_mp,
            e.cp,
            e.max_cp,
        );
    }
}

pub(in crate::game_server::siege) fn guards(
    s: &mut WorldState,
    cid: u32,
    first: usize,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(e) = s
        .sim
        .siege_fields
        .entries
        .get_mut(&cid)
        .filter(|e| e.restore_guards)
    else {
        return;
    };
    e.restore_guards = false;
    let r = &mut s.npc_world.siege_runtime;
    let mut removed = Vec::new();
    let mut hurt = Vec::new();
    for g in r.guards[first..].iter_mut().filter(|g| g.castle_id == cid) {
        let Some(id) = g.object_id else { continue };
        if let Some(&when) = e.last.dead_guards.get(&g.slot) {
            g.dead = true;
            g.object_id = None;
            g.respawn_at_ms = if when == 0 {
                u64::MAX
            } else {
                when.saturating_sub(s.sim.epoch_origin_ms).max(0) as u64
            };
            r.guard_by_object_id.remove(&id);
            removed.push(id);
        } else if let Some(&hp) = e.last.wounded_guards.get(&g.slot) {
            hurt.push((id, hp));
        }
    }
    for id in removed {
        despawn_siege_entity(s, id, out);
    }
    for (id, hp) in hurt {
        health(s, id, hp);
    }
}

fn towers(s: &mut WorldState, cid: u32, b: &Battle, out: &mut Vec<OutboundCmd>) {
    let mut towers = Vec::new();
    for t in s
        .npc_world
        .siege_runtime
        .towers
        .values_mut()
        .filter(|t| t.castle_id == cid)
    {
        if let Some(&hp) = b.towers.get(&t.tower_id) {
            t.alive = hp > 0.;
            towers.push((t.object_id, hp));
        }
    }
    for (id, hp) in towers {
        if hp <= 0. {
            // Keep the catalog entry. Its dormant guard slots still refer
            // to this destroyed life tower and may not respawn.
            despawn_siege_entity(s, id, out);
        } else {
            health(s, id, hp);
        }
    }
}
fn flags(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    cid: u32,
    b: &Battle,
    out: &mut Vec<OutboundCmd>,
) {
    for (&clan, flag) in &b.flags {
        let Position {
            loc_x: x,
            loc_y: y,
            loc_z: z,
        } = flag.position;
        if clan <= 0
            || active_siege_participant(s, clan, x, y, z) != Some((cid, SiegeFaction::Attacker))
        {
            continue;
        }
        let alive = flag.hp > 0.;
        let now = s.epoch_now_ms();
        let h = SiegeHqState {
            clan_name: store.lock().ok().and_then(|st| st.clan_by_id(clan))
                .map(|c| c.name).unwrap_or_default(),
            x,
            y,
            z,
            alive,
            hit_at: flag.hit_at.filter(|&at| at <= now),
            fallen_at: flag.fallen_at.filter(|&at| at <= now),
        };
        s.npc_world.siege_runtime.hqs.insert((cid, clan), h);
        // A fallen flag remains in the registry. Its clan cannot build a
        // second flag after a restart.
        if !alive {
            continue;
        }
        let advanced = siege_hq_max_hp(ADVANCED_HEADQUARTERS as i32)
            .expect("headquarters template has configured HP") as f32;
        let normal = siege_hq_max_hp(HEADQUARTERS as i32)
            .expect("headquarters template has configured HP") as f32;
        let cap = if flag.max_hp == advanced {
            advanced
        } else {
            normal
        };
        let tmpl = build_structure_template(
            world,
            SIEGE_HQ_NPC_ID,
            "Headquarter",
            true,
            Some(f64::from(cap)),
        );
        let id = spawn_siege_entity(s, tmpl, x, y, z, 0, 0, 0.0, None);
        health(s, id, flag.hp);
        s.npc_world
            .siege_runtime
            .hq_by_object_id
            .insert(id, (cid, clan));
        let radius = s.npc_world.aoi_radius;
        let levels = s.npc_world.show_monster_level;
        crate::game_server::aoi::notify_npc_spawned_to_nearby(s, id, x, y, radius, levels, out);
    }
}

pub(in crate::game_server::siege) fn castle(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    cid: u32,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(mut entry) = s.sim.siege_fields.entries.remove(&cid) else {
        return false;
    };
    let restore = entry.restore
        && s.sim
            .sieges
            .iter()
            .any(|c| c.active && identity(c) == entry.window);
    if restore {
        let field = &entry.last;
        let mut doors = Vec::new();
        for d in s
            .npc_world
            .siege_runtime
            .doors
            .values_mut()
            .filter(|d| d.castle_id == cid)
        {
            d.hp = if d.invulnerable {
                d.max_hp
            } else {
                field
                    .doors
                    .get(&d.door_id)
                    .copied()
                    .unwrap_or(d.max_hp)
                    .clamp(0, d.max_hp)
            };
            d.open = d.hp == 0
                || field
                    .open_gates
                    .get(&d.door_id)
                    .copied()
                    .unwrap_or(d.default_open);
            doors.push(d.clone());
        }
        for d in &doors {
            broadcast_door_status(s, d, None, out);
        }
        towers(s, cid, field, out);
        let c = s.sim.sieges.iter().find(|c| c.id == cid).expect("registered siege has a castle");
        for (i, def) in castle_artifacts_def(cid).iter().enumerate() {
            let Some(&clan) = field.seals.get(&def.npc_id) else {
                continue;
            };
            let r = &mut s.npc_world.siege_runtime;
            if siege_side(c, r, clan) == Some(SiegeFaction::Attacker)
                && let Some(a) = r.artifacts.get_mut(&cid).and_then(|v| v.get_mut(i))
            {
                a.seal_owner_clan_id = clan;
            }
        }
        flags(world, store, s, cid, field, out);
    }
    entry.restore = false;
    s.sim.siege_fields.entries.insert(cid, entry);
    restore
}
