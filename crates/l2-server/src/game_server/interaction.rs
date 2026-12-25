//! Chat, target selection, restart and logout handlers.

use super::*;

impl GameRuntime {
    pub(super) fn on_speak(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        kind: i32,
        raw_text: String,
        target: Option<String>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, speaker_name, neighbors, clan_id)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor.as_ref().map(|a| {
                    (
                        a.char_id,
                        a.name.clone(),
                        s.known_actors.iter().copied().collect::<Vec<_>>(),
                        a.clan_id,
                    )
                })
            })
        else {
            return;
        };

        if !matches!(
            kind,
            CHAT_ALL | CHAT_SHOUT | CHAT_TELL | CHAT_CLAN | CHAT_TRADE | super::party::CHAT_PARTY
        ) {
            return;
        }

        let text: String = raw_text.chars().take(MAX_SPEAK_CHARS).collect();
        let actor_id = char_id as i32;

        if kind == CHAT_ALL && text == ".admin" {
            super::admin::open_admin_panel(&self.world_data, state, conn_id, outbound);
            return;
        }
        if kind == CHAT_ALL
            && text == ".class"
            && state.sim.config.general.auto_class_master
        {
            super::admin::send_auto_class_master_dialog(&self.world_data, state, conn_id, outbound);
            return;
        }

        if kind == CHAT_CLAN {
            if clan_id == 0 {
                return;
            }
            let pkt = encode_speak(actor_id, CHAT_CLAN, &speaker_name, &text);
            let clan_conns: Vec<u64> = state
                .sessions
                .iter()
                .filter_map(|(&cid, s)| {
                    let a = s.actor.as_ref()?;
                    (s.phase == ConnPhase::InWorld && a.clan_id == clan_id).then_some(cid)
                })
                .collect();
            for dst_conn in clan_conns {
                queue_send(&mut state.sessions, dst_conn, &pkt, outbound);
            }
            return;
        }

        if kind == CHAT_TELL {
            let target_name = target.as_deref().map(str::trim).unwrap_or("");
            let trimmed_text = text.trim();
            if target_name.is_empty() || trimmed_text.is_empty() {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let target_conn = state.sessions.iter().find_map(|(&cid, s)| {
                if s.phase == ConnPhase::InWorld
                    && s.actor
                        .as_ref()
                        .is_some_and(|a| a.name.eq_ignore_ascii_case(target_name))
                {
                    Some(cid)
                } else {
                    None
                }
            });
            let Some(dst_conn) = target_conn else {
                if super::bots::whisper_to_visible_bot(
                    state,
                    conn_id,
                    actor_id,
                    target_name,
                    trimmed_text,
                    outbound,
                ) {
                    return;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let dst_name = state
                .sessions
                .get(&dst_conn)
                .and_then(|s| s.actor.as_ref().map(|a| a.name.clone()))
                .unwrap_or_else(|| target_name.to_string());
            let pkt = encode_speak(actor_id, CHAT_TELL, &speaker_name, trimmed_text);
            queue_send(&mut state.sessions, dst_conn, &pkt, outbound);
            if dst_conn != conn_id {
                let echo = encode_speak(actor_id, CHAT_TELL, &format!("->{dst_name}"), trimmed_text);
                queue_send(&mut state.sessions, conn_id, &echo, outbound);
            }
            return;
        }

        // Party chat (`Say2` type 3): relay to every member of the speaker's
        // party, including the speaker (no party -> ActionFailed).
        if kind == super::party::CHAT_PARTY {
            if !super::party::relay_party_speak(state, conn_id, &speaker_name, &text, outbound) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            return;
        }

        // Command-channel chat (`Say2` type 15) and `.cc` management commands.
        if kind == super::party::CHAT_COMMAND_CHANNEL {
            if !super::party::relay_command_channel_speak(state, conn_id, &speaker_name, &text, outbound) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            return;
        }
        if text.trim() == ".cc" {
            self.on_command_channel_command(state, conn_id, "", outbound);
            return;
        }
        if let Some(rest) = text.strip_prefix(".cc ") {
            self.on_command_channel_command(state, conn_id, rest, outbound);
            return;
        }

        let pkt = encode_speak(actor_id, kind, &speaker_name, &text);
        if kind == CHAT_SHOUT || kind == CHAT_TRADE {
            let all_conns: Vec<u64> = state.char_to_conn.values().copied().collect();
            for dst_conn in all_conns {
                queue_send(&mut state.sessions, dst_conn, &pkt, outbound);
            }
        } else {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            for other_id in neighbors {
                if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                    queue_send(&mut state.sessions, other_conn, &pkt, outbound);
                }
            }
        }
    }

    pub(super) fn on_action(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        target_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((
            self_char_id,
            self_level,
            prev_target,
            knows_actor,
            knows_bot,
            knows_npc,
            knows_ground,
        )) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor.as_ref().map(|a| {
                    let target_i64 = i64::from(target_id);
                    let knows_actor =
                        target_i64 == a.char_id || s.known_actors.contains(&target_i64);
                    let knows_bot = s.known_bots.contains(&target_i64);
                    let target_u32 = u32::try_from(target_id).ok();
                    let knows_npc = target_u32.is_some_and(|tid| s.known_npcs.contains(&tid));
                    let knows_ground =
                        target_u32.is_some_and(|gid| s.known_ground_items.contains(&gid));
                    (
                        a.char_id,
                        a.level,
                        s.target_id,
                        knows_actor,
                        knows_bot,
                        knows_npc,
                        knows_ground,
                    )
                })
            })
        else {
            return;
        };

        // Select.js store interaction / BasicAction gate: control-impaired and
        // fake-dead actors cannot select, interact or pick up (ActionFailed).
        let now_ms = state.wall_clock.now_ms();
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| super::effects::basic_action_blocked(s, now_ms))
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // Any Action click closes an open merchant trade window; a second click
        // on a bot merchant re-opens it through handle_bot_click.
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.active_merchant_trade = None;
        }

        if knows_ground {
            if let Ok(ground_u32) = u32::try_from(target_id) {
                self.on_pickup_request(state, conn_id, ground_u32, outbound);
                return;
            }
        }

        // Ephemeral Giran Arena duel opponent: first click selects, second attacks.
        if let Ok(target_u32) = u32::try_from(target_id) {
            if super::siege::is_castle_door_id(state, target_u32) {
                let knows_door = state
                    .sessions
                    .get(&conn_id)
                    .is_some_and(|s| s.known_doors.contains(&target_u32));
                if !knows_door {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                if prev_target != Some(target_id) {
                    if let Some(session) = state.sessions.get_mut(&conn_id) {
                        session.target_id = Some(target_id);
                    }
                    if let Some(door) = state.npc_world.siege_runtime.doors.get(&target_u32) {
                        let sel_pkt = encode_dest_selected(target_id, 0);
                        let status_pkt = build_vitals_status_update(
                            target_id,
                            door.hp as f64,
                            door.max_hp as f64,
                            0.0,
                            0.0,
                            0.0,
                            0.0,
                        );
                        queue_send(&mut state.sessions, conn_id, &sel_pkt, outbound);
                        queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
                    }
                } else {
                    self.on_attack_request(state, conn_id, target_id, false, outbound);
                }
                return;
            }
            if super::arena::is_arena_opponent(state, target_u32) {
                if !super::arena::handle_opponent_click(
                    state,
                    conn_id,
                    target_u32,
                    prev_target,
                    outbound,
                ) {
                    self.on_attack_request(state, conn_id, target_id, false, outbound);
                }
                return;
            }
        }

        // Visible hot living-world bot: first click selects, second click opens
        // a merchant store or attacks (reference Select.js flow).
        if knows_bot {
            let outcome = super::bots::handle_bot_click(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                target_id,
                prev_target,
                outbound,
            );
            if outcome == super::bots::BotClick::Attack {
                self.on_attack_request(state, conn_id, target_id, false, outbound);
            }
            return;
        }

        let target_i64 = i64::from(target_id);
        if knows_npc {
            let Ok(npc_u32) = u32::try_from(target_id) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let Some((npc_level, npc_hp, npc_max_hp, npc_mp, npc_max_mp)) = state
                .npc_world
                .npcs
                .get(&npc_u32)
                .and_then(|npc| {
                    let snap = state.hot_world.get_entity(npc_u32)?;
                    Some((
                        npc.template.level,
                        f64::from(snap.hp),
                        f64::from(snap.max_hp),
                        f64::from(snap.mp),
                        f64::from(snap.max_mp),
                    ))
                })
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };

            let same_target = prev_target == Some(target_id);
            let click_action = l2_hot_world_core::evaluate_player_click(
                if same_target { 2 } else { 1 },
                l2_hot_world_core::PlayerClickTarget::Npc,
                same_target,
                None,
            );
            if click_action == l2_hot_world_core::PlayerClickAction::Select {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.target_id = Some(target_id);
                    session.player_approach = None;
                    session.skill_approach = None;
                }
                let lvl_diff = (i64::from(self_level) - i64::from(npc_level))
                    .clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
                let sel_pkt = encode_dest_selected(target_id, lvl_diff);
                let status_pkt = build_vitals_status_update(
                    target_id,
                    npc_hp,
                    npc_max_hp,
                    npc_mp,
                    npc_max_mp,
                    0.0,
                    0.0,
                );
                queue_send(&mut state.sessions, conn_id, &sel_pkt, outbound);
                queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
            } else if state.npc_world.is_owned_summon(npc_u32, self_char_id) {
                super::summon::show_status_window(state, conn_id, npc_u32, outbound);
            } else if click_action == l2_hot_world_core::PlayerClickAction::AttackRequest {
                self.on_attack_request(state, conn_id, target_id, false, outbound);
            }
            return;
        }

        let target_conn = state.char_to_conn.get(&target_i64).copied();
        let target_info = if knows_actor {
            target_conn.and_then(|tc| {
                let target_actor = state.sessions.get(&tc)?.actor.as_ref()?;
                let snap = state.hot_world.get_entity(target_i64 as u32)?;
                Some((
                    target_actor.level,
                    target_actor.karma,
                    target_actor.pvp_flag,
                    target_actor.private_store_type,
                    target_actor.clan_id,
                    f64::from(snap.hp),
                    f64::from(snap.max_hp),
                ))
            })
        } else {
            None
        };

        let Some((
            target_level,
            target_karma,
            target_pvp_flag,
            target_store_type,
            target_clan_id,
            target_hp,
            target_max_hp,
        )) = target_info
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        if prev_target == Some(target_id)
            && target_i64 != self_char_id
            && target_store_type != 0
        {
            if let Some(tc) = target_conn {
                self.on_interact_with_private_store(state, conn_id, tc, outbound);
                return;
            }
        }

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.target_id = Some(target_id);
        }

        let lvl_diff = (i64::from(self_level) - i64::from(target_level))
            .clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
        let sel_pkt = encode_dest_selected(target_id, lvl_diff);
        let status_pkt = encode_status_update(target_id, &[9, 10], &[target_hp, target_max_hp]);

        queue_send(&mut state.sessions, conn_id, &sel_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
        if target_i64 != self_char_id {
            let base_relation = if target_clan_id != 0 {
                let Ok(store) = self.store.lock() else {
                    return;
                };
                store
                    .clan_by_id(target_clan_id)
                    .map(|clan| {
                        super::clan::relation_mask_for_target(
                            target_clan_id,
                            target_i64,
                            clan.leader_id,
                        )
                    })
                    .unwrap_or(0)
            } else {
                0
            };
            let (self_clan_id, self_x, self_y, self_z, target_x, target_y, target_z) = {
                let Some(actor) = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.actor.as_ref())
                else {
                    return;
                };
                let Some(psnap) = state.hot_world.get_entity(actor.char_id as u32) else {
                    return;
                };
                let Some(tsnap) = state.hot_world.get_entity(target_i64 as u32) else {
                    return;
                };
                (
                    actor.clan_id,
                    f64::from(psnap.x),
                    f64::from(psnap.y),
                    f64::from(psnap.z),
                    f64::from(tsnap.x),
                    f64::from(tsnap.y),
                    f64::from(tsnap.z),
                )
            };
            // C4 RelationChanged is viewer-dependent: add active-siege
            // participant/attacker/ally/enemy bits and the siege-enemy
            // auto-attackable flag (JS Siege/Runtime.relation).
            let (war_bits, war_attackable) =
                super::clan::clan_war_relation_for_viewer(state, self_clan_id, target_clan_id);
            let relation = base_relation
                | super::siege::relation_bits(
                    state,
                    target_clan_id,
                    target_x,
                    target_y,
                    target_z,
                    Some((self_clan_id, self_x, self_y, self_z)),
                )
                | war_bits;
            let siege_enemy = super::siege::siege_enemies(
                state,
                target_clan_id,
                target_x,
                target_y,
                target_z,
                self_clan_id,
                self_x,
                self_y,
                self_z,
            );
            let auto_attackable =
                i32::from(target_karma > 0 || target_pvp_flag > 0 || siege_enemy || war_attackable);
            let rel_pkt = encode_relation_changed(
                target_id,
                relation,
                auto_attackable,
                target_karma,
                target_pvp_flag,
            );
            queue_send(&mut state.sessions, conn_id, &rel_pkt, outbound);
        }
    }

    pub(super) fn on_dest_cancel(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state
            .sessions
            .get_mut(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.target_id = None;
                s.actor.as_ref().map(|a| a.char_id)
            })
        else {
            return;
        };

        let (x, y, z) = state
            .hot_world
            .get_entity(char_id as u32)
            .map(|snap| {
                (
                    f64_to_i32(f64::from(snap.x)),
                    f64_to_i32(f64::from(snap.y)),
                    f64_to_i32(f64::from(snap.z)),
                )
            })
            .unwrap_or((0, 0, 0));

        let pkt = encode_dest_deselected(char_id as i32, x, y, z);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    pub(super) fn on_items_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        else {
            return;
        };

        let pkt = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            build_items_list_sorted_packet(true, &ch.items)
        };
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    pub(super) fn on_restart_point(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        location: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, clan_id, karma, head)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor
                    .as_ref()
                    .map(|a| (a.char_id, a.clan_id, a.karma, a.head))
            })
        else {
            return;
        };

        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            return;
        };
        if (snap.flags & FLAG_ALIVE) != 0 {
            return;
        }

        // Delegate siege restart eligibility to l2_siege_core::rules::select_siege_restart_destination
        // and location availability to l2_world_data::restart.
        let (can_restart_castle, active_siege, castle_id_opt) = super::siege::can_restart_at_castle(
            state,
            clan_id,
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(snap.z),
        );
        let clan_hall_coords = if clan_id > 0 {
            self.store
                .lock()
                .ok()
                .and_then(|st| super::clan_hall::clan_hall_restart_coords(&self.world_data, &st, clan_id))
        } else {
            None
        };
        let hq_coords = super::siege::can_restart_at_hq(
            state,
            clan_id,
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(snap.z),
        );
        let has_clan_hall = clan_hall_coords.is_some();
        let arena_death = super::arena::is_arena_death(state, entity_id);
        let duel_active = super::arena::is_duel_active_for_player(state, entity_id)
            || super::olympiad::is_in_active_olympiad_match(state, i64::from(entity_id));
        let restart_decision = l2_world_data::restart::resolve_restart_location(
            location,
            active_siege,
            has_clan_hall,
            can_restart_castle,
            hq_coords.is_some(),
            arena_death,
            duel_active,
            false,
        );
        if !restart_decision.accepted {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // Non-resurrection restart resolves the pending death entitlement without
        // restoring EXP (`Revive` -> `DeathExperience.clearPendingRestoration`).
        super::death::clear_pending_restoration_on_restart(
            &self.store,
            state,
            char_id,
            restart_decision.reason.unwrap_or("restart_to_town"),
        );

        let (dest_x, dest_y, dest_z) = if restart_decision.release_arena {
            super::arena::release_on_restart(state, entity_id, outbound);
            l2_world_data::restart::GIRAN_ARENA_RESTART
        } else if location == 1 {
            if let Some(coords) = clan_hall_coords {
                coords
            } else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        } else if location == 2 {
            if let Some((loc_x, loc_y, loc_z)) =
                castle_id_opt.and_then(super::siege::castle_defender_restart_coords)
            {
                (loc_x, loc_y, loc_z)
            } else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        } else if location == 3 {
            if let Some(coords) = hq_coords {
                coords
            } else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        } else {
            // `TownRespawn.restartCoords(actor)` (`RestartPoint` location 0): a
            // positive-karma character restarts at its region group's C4 chaotic PK
            // point (one RNG draw only when that group has a chaotic table);
            // otherwise the regional town gatekeeper (dungeon override, respawn-zone
            // polygon, region-cell group, nearest-town fallback, Floran -> Dion,
            // gatekeeper offset (50, 0)). The old class starter spawn is no longer a
            // town restart destination. The hot snapshot stores f32 positions and is
            // rounded (`restart_lookup_coord`, half away from zero) before the map
            // cell lookup; JS actor positions are integer movement positions, so a
            // fractional snapshot within 0.5 of a cell boundary can round into the
            // adjacent cell (documented caveat, unit-tested in l2-world-data).
            let death_x = l2_world_data::restart::restart_lookup_coord(f64::from(snap.x));
            let death_y = l2_world_data::restart::restart_lookup_coord(f64::from(snap.y));
            let death_z = l2_world_data::restart::restart_lookup_coord(f64::from(snap.z));
            let rng_roll = if l2_world_data::restart::restart_needs_roll(
                death_x,
                death_y,
                Some(death_z),
                karma,
            ) {
                state.npc_world.rng.next_f64()
            } else {
                0.0
            };
            let destination = l2_world_data::restart::restart_coords(
                death_x,
                death_y,
                Some(death_z),
                karma,
                rng_roll,
            );
            (destination.loc_x, destination.loc_y, destination.loc_z)
        };

        // Runtime reuses the stacked M2-3 resurrection helper; the D4 pure helper
        // l2_world_data::restart::respawn_hp is oracle-tested for parity.
        let respawn_hp =
            l2_cold_world_core::resurrect::respawn_hp(f64::from(snap.max_hp)) as f32;

        let _ = state
            .hot_world
            .set_flags(entity_id, (snap.flags | FLAG_ALIVE) & !FLAG_COMBAT);
        let _ = state.hot_world.set_vitals(
            entity_id,
            respawn_hp,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        let _ = state.hot_world.set_position(
            entity_id,
            dest_x as f32,
            dest_y as f32,
            dest_z as f32,
        );
        state
            .aoi_grid
            .upsert(entity_id, f64::from(dest_x), f64::from(dest_y));

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.target_id = None;
            session.player_approach = None;
            session.skill_approach = None;
            session.pickup_approach = None;
            session.pending_resurrect = None;
            session.combat.reset();
            // `falling_until_ms` is deliberately not reset here: JS
            // `actor.fallingUntil` survives RestartPoint/Revive/TeleportTo and
            // the fall runtime is wired only after the hot-geodata decision.
        }

        if let Ok(mut st) = self.store.lock() {
            let _ = st.record_location(
                char_id,
                dest_x,
                dest_y,
                dest_z,
                head,
                false,
            );
            let _ = st.record_vitals(
                char_id,
                f64::from(respawn_hp),
                f64::from(snap.max_hp),
                f64::from(snap.mp),
                f64::from(snap.max_mp),
                f64::from(snap.cp),
                true,
            );
        }
        state.last_committed_pos.insert(
            char_id,
            (dest_x, dest_y, dest_z),
        );

        let status_pkt = build_vitals_status_update(
            char_id as i32,
            f64::from(respawn_hp),
            f64::from(snap.max_hp),
            f64::from(snap.mp),
            f64::from(snap.max_mp),
            f64::from(snap.cp),
            f64::from(snap.max_cp),
        );
        queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
        let _ = super::items::refresh_player_conditional_stats_after_hp_change(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            super::items::HpRefreshChange {
                old_hp: f64::from(snap.hp),
                new_hp: f64::from(respawn_hp),
                send_status_update: false,
            },
            outbound,
        );

        let revive_pkt = encode_revive(char_id as i32);
        broadcast_to_player_and_viewers(state, conn_id, &revive_pkt, outbound);
        // JS `Revive` with delay 0 sends `SocialAction 9` (stand-up) immediately
        // after `Revive`; `RestartPoint` then sends UserInfo and TeleportTo.
        let social_pkt = encode_social_action(
            char_id as i32,
            l2_world_data::restart::REVIVE_SOCIAL_ACTION_ID,
        );
        broadcast_to_player_and_viewers(state, conn_id, &social_pkt, outbound);

        // JS `RestartPoint` sends UserInfo after revive so the client shows the
        // post-restart level/EXP/karma alongside the 70% HP state. Documented
        // ordering divergence: JS builds this UserInfo while the actor is still at
        // the death position (TeleportTo updates the position afterwards), while
        // native persists/updates the hot position first and sends UserInfo with
        // the destination coordinates before TeleportTo. TeleportTo remains the
        // authoritative position packet and no gameplay state reads the UserInfo
        // location fields; this pre-existing native ordering is retained.
        if let Some(mut ch) =
            super::progression::load_actor_record_for_refresh(&self.store, state, conn_id, char_id)
        {
            ch.hp = f64::from(respawn_hp);
            ch.max_hp = f64::from(snap.max_hp);
            ch.mp = f64::from(snap.mp);
            ch.max_mp = f64::from(snap.max_mp);
            ch.cp = f64::from(snap.cp);
            ch.max_cp = f64::from(snap.max_cp);
            ch.loc_x = dest_x;
            ch.loc_y = dest_y;
            ch.loc_z = dest_z;
            ch.head = head;
            let now_ms = state.wall_clock.now_ms();
            if let Some((user_info_pkt, view, _, _, _)) =
                super::progression::build_actor_user_info_with_effects(
                    state,
                    conn_id,
                    &self.world_data,
                    &ch,
                    now_ms,
                )
            {
                let _ = state.hot_world.set_regen(
                    entity_id,
                    view.hp_regen_per_s as f32,
                    view.mp_regen_per_s as f32,
                    view.cp_regen_per_s as f32,
                );
                queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.actor = Some(view);
                }
            }
        }

        let tp_pkt = encode_teleport_to_location(
            char_id as i32,
            dest_x,
            dest_y,
            dest_z,
            head,
        );
        broadcast_to_player_and_viewers(state, conn_id, &tp_pkt, outbound);

        let old_ch_doors: Vec<u32> = state
            .sessions
            .get_mut(&conn_id)
            .map(|s| s.known_ch_doors.drain().collect())
            .unwrap_or_default();
        for door_id in old_ch_doors {
            let del_door = encode_delete_ob(door_id as i32);
            queue_send(&mut state.sessions, conn_id, &del_door, outbound);
        }

        refresh_all_aoi(
            state,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            outbound,
        );
        let now_ms = state.wall_clock.now_ms();
        super::movement::sync_environmental_zones(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            dest_x,
            dest_y,
            dest_z,
            now_ms,
            outbound,
        );
    }

    pub(super) fn on_restart(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let username = match state.sessions.get(&conn_id) {
            Some(s) if s.phase == ConnPhase::InWorld => match s.username.clone() {
                Some(u) => u,
                None => return,
            },
            _ => return,
        };

        despawn_session_actor(state, &self.store, conn_id, outbound);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.selected_char_id = None;
            session.target_id = None;
            session.phase = ConnPhase::Lobby;
        }

        let restart_pkt = encode_restart();
        queue_send(&mut state.sessions, conn_id, &restart_pkt, outbound);

        let select_pkt = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            build_char_select_packet(&username, &st)
        };
        queue_send(&mut state.sessions, conn_id, &select_pkt, outbound);
    }

    pub(super) fn on_logout(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !state.sessions.contains_key(&conn_id) {
            return;
        }
        despawn_session_actor(state, &self.store, conn_id, outbound);
        let pkt = encode_logout_success();
        queue_end(&mut state.sessions, conn_id, Some(&pkt), outbound);
        state.sessions.remove(&conn_id);
    }
}
