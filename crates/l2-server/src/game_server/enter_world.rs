//! EnterWorld handler.

use super::*;

impl GameRuntime {
    pub(super) fn on_enter_world(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let (username, char_id) = match state.sessions.get(&conn_id) {
            Some(s) if s.phase == ConnPhase::Lobby => match (s.username.clone(), s.selected_char_id) {
                (Some(u), Some(cid)) => (u, cid),
                _ => return,
            },
            _ => return,
        };

        let ch_opt = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            st.character_by_id(char_id)
                .filter(|c| c.username.eq_ignore_ascii_case(&username))
        };
        let Some(ch) = ch_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        if let Some(&prev_conn) = state.char_to_conn.get(&ch.id) {
            if prev_conn != conn_id {
                despawn_session_actor(state, &self.store, prev_conn, outbound);
            }
        }

        let (user_info_pkt, view) = build_user_info_and_view(&ch, &self.world_data);
        let items_pkt = build_items_list_packet(false, &ch.items);
        let skills_pkt = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let mut flat = Vec::new();
            for (self_id, level, passive) in st.skills_for_character(ch.id) {
                flat.extend_from_slice(&[i32::from(passive), level, self_id]);
            }
            encode_skills_list(&flat)
        };

        let entity_id = ch.id as u32;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: ch.hp as f32,
            max_hp: ch.max_hp as f32,
            mp: ch.mp as f32,
            max_mp: ch.max_mp as f32,
            cp: ch.cp as f32,
            max_cp: ch.max_cp as f32,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: ch.loc_x as f32,
            y: ch.loc_y as f32,
            z: ch.loc_z as f32,
            move_speed: view.run_speed as f32,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state
            .aoi_grid
            .upsert(entity_id, f64::from(ch.loc_x), f64::from(ch.loc_y));
        state
            .last_committed_pos
            .insert(ch.id, (ch.loc_x, ch.loc_y, ch.loc_z));
        state.char_to_conn.insert(ch.id, conn_id);

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.phase = ConnPhase::InWorld;
            session.target_id = None;
            session.known_actors.clear();
            session.known_npcs.clear();
            session.player_approach = None;
            session.combat.reset();
            session.actor = Some(view);
        }

        queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &skills_pkt, outbound);

        refresh_all_aoi(
            state,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            outbound,
        );
    }
}
