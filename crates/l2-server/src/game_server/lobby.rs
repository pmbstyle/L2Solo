//! Protocol/auth/character-lobby handlers.

use super::*;

impl GameRuntime {
    pub(super) fn on_protocol_version(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        protocol: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        if session.phase != ConnPhase::AwaitingProtocol {
            return;
        }
        if protocol != self.opts.protocol {
            state.sessions.remove(&conn_id);
            outbound.push(OutboundCmd::End(conn_id, None));
            return;
        }

        // CipherInit is always sent before enabling the XOR rolling stream.
        let cipher_pkt = encode_cipher_init(self.opts.xor_key);
        if let Some(framed) = frame_packet(&cipher_pkt) {
            outbound.push(OutboundCmd::Send(conn_id, framed));
        }
        if self.opts.xor_key != [0u8; 8] {
            session.cipher.enable();
        }
        session.phase = ConnPhase::AwaitingAuth;
    }

    pub(super) fn on_auth_login(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        username: &str,
        key1: i32,
        key2: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let is_awaiting = state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::AwaitingAuth);
        if !is_awaiting {
            return;
        }

        let Ok(canonical) = self.admissions.verify_and_consume(
            username,
            key1,
            key2,
            self.opts.allow_direct_zero_auth,
        ) else {
            state.sessions.remove(&conn_id);
            outbound.push(OutboundCmd::End(conn_id, None));
            return;
        };

        if !is_valid_account_name(&canonical) {
            state.sessions.remove(&conn_id);
            outbound.push(OutboundCmd::End(conn_id, None));
            return;
        }

        let stale_conns: Vec<u64> = state
            .sessions
            .iter()
            .filter_map(|(&other_id, sess)| {
                if other_id != conn_id
                    && sess
                        .username
                        .as_deref()
                        .is_some_and(|u| u.eq_ignore_ascii_case(&canonical))
                {
                    Some(other_id)
                } else {
                    None
                }
            })
            .collect();

        for old_conn_id in stale_conns {
            despawn_session_actor(state, &self.store, old_conn_id, outbound);
            state.sessions.remove(&old_conn_id);
            outbound.push(OutboundCmd::Close(old_conn_id));
        }

        let select_pkt = {
            let Ok(mut st) = self.store.lock() else {
                state.sessions.remove(&conn_id);
                outbound.push(OutboundCmd::End(conn_id, None));
                return;
            };
            if self.opts.auto_create {
                if st.ensure_account(&canonical, "").is_err() {
                    state.sessions.remove(&conn_id);
                    outbound.push(OutboundCmd::End(conn_id, None));
                    return;
                }
            } else if !st.account_exists(&canonical) {
                state.sessions.remove(&conn_id);
                outbound.push(OutboundCmd::End(conn_id, None));
                return;
            }
            build_char_select_packet(&canonical, &st)
        };

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.username = Some(canonical);
            session.selected_char_id = None;
            session.target_id = None;
            session.known_actors.clear();
            session.known_skills.clear();
            session.actor = None;
            session.phase = ConnPhase::Lobby;
        }
        queue_send(&mut state.sessions, conn_id, &select_pkt, outbound);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_create_new_char(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: String,
        race: i32,
        sex: i32,
        class_id: i32,
        hair: i32,
        hair_color: i32,
        face: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let username = match state.sessions.get(&conn_id) {
            Some(s) if s.phase == ConnPhase::Lobby => match s.username.clone() {
                Some(u) => u,
                None => return,
            },
            _ => return,
        };

        if name.chars().count() > MAX_CHAR_NAME_LEN {
            let pkt = encode_char_create_fail(CHAR_CREATE_FAIL_LEN_16);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            return;
        }

        if !is_valid_char_create_appearance(race, sex, class_id, hair, hair_color, face) {
            let pkt = encode_char_create_fail(CHAR_CREATE_FAIL_GENERAL);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            return;
        }

        let class_u32 = class_id as u32;
        let spawn = self.world_data.default_spawn_for_class(class_u32);
        let (max_hp, max_mp) = self.world_data.template_vitals_for(class_u32);
        let gear_specs = self.world_data.starter_items_for_class(class_u32);
        let has_two_handed_weapon = gear_specs.iter().any(|spec| {
            spec.equipped
                && self
                    .world_data
                    .item_wire
                    .get(&spec.self_id)
                    .is_some_and(|w| w.slot == 14)
                && self
                    .world_data
                    .static_world
                    .get_item_meta(spec.self_id)
                    .is_some_and(|m| m.kind.starts_with("Weapon."))
        });
        let mut starter_items: Vec<NewItemSpec> = gear_specs
            .iter()
            .map(|spec| {
                let wire = self.world_data.item_wire.get(&spec.self_id);
                let slot = wire.map(|w| w.slot as i32).unwrap_or(0);
                NewItemSpec {
                    self_id: spec.self_id,
                    name: wire
                        .map(|w| w.name.clone())
                        .unwrap_or_else(|| spec.name.clone()),
                    amount: spec.amount,
                    equipped: spec.equipped && !(has_two_handed_weapon && slot == 8),
                    slot,
                    class1: wire.map(|w| w.class1).unwrap_or(0),
                    class2: wire.map(|w| w.class2).unwrap_or(0),
                }
            })
            .collect();

        // Mirror `CreateNewChar.awardBaseShots` -> `ShotStock.ensureCharacterStock`:
        // inserted after starter gear so item object IDs follow JS sequence.
        let shot_id = starter_shot_item_id(class_u32);
        let shot_wire = self.world_data.item_wire.get(&shot_id);
        let shot_fallback_name = if shot_id == 2509 {
            "Spiritshot: No Grade"
        } else {
            "Soulshot: No Grade"
        };
        starter_items.push(NewItemSpec {
            self_id: shot_id,
            name: shot_wire
                .map(|w| w.name.clone())
                .unwrap_or_else(|| shot_fallback_name.to_string()),
            amount: STARTER_SHOT_AMOUNT,
            equipped: false,
            slot: 0,
            class1: shot_wire.map(|w| w.class1).unwrap_or(4),
            class2: shot_wire.map(|w| w.class2).unwrap_or(5),
        });

        let starter_skills: Vec<NewSkillSpec> = self
            .world_data
            .base_skills_for_class(class_u32)
            .into_iter()
            .map(|sk| NewSkillSpec {
                self_id: sk.self_id,
                name: sk.name,
                passive: sk.passive,
                level: sk.level,
            })
            .collect();

        let starter_shortcuts: Vec<NewShortcutSpec> = self
            .world_data
            .starter_shortcuts_for_class(class_u32)
            .iter()
            .map(|sc| NewShortcutSpec {
                id: sc.id,
                kind: sc.kind,
                slot: sc.slot,
                unknown: sc.unknown,
            })
            .collect();

        let char_spec = NewCharacterSpec {
            username: username.clone(),
            name: name.clone(),
            class_id,
            race,
            sex,
            face,
            hair,
            hair_color,
            level: 1,
            hp: DEFAULT_START_HP,
            max_hp,
            mp: DEFAULT_START_MP,
            max_mp,
            cp: 0.0,
            max_cp: 0.0,
            loc_x: spawn.loc_x,
            loc_y: spawn.loc_y,
            loc_z: spawn.loc_z,
            starter_items,
            starter_skills,
            starter_shortcuts,
        };

        let result_packets = {
            let Ok(mut st) = self.store.lock() else {
                let pkt = encode_char_create_fail(CHAR_CREATE_FAIL_GENERAL);
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                return;
            };
            match st.create_character(char_spec) {
                Ok(_created) => {
                    let ok_pkt = encode_char_create_success();
                    let list_pkt = build_char_select_packet(&username, &st);
                    vec![ok_pkt, list_pkt]
                }
                Err(CreateCharError::TooManyCharacters) => {
                    vec![encode_char_create_fail(CHAR_CREATE_FAIL_TOO_MANY)]
                }
                Err(CreateCharError::NameAlreadyExists) => {
                    vec![encode_char_create_fail(CHAR_CREATE_FAIL_NAME_EXISTS)]
                }
                Err(CreateCharError::InvalidName) => {
                    let code = if name.chars().count() > MAX_CHAR_NAME_LEN {
                        CHAR_CREATE_FAIL_LEN_16
                    } else {
                        CHAR_CREATE_FAIL_BAD_NAME
                    };
                    vec![encode_char_create_fail(code)]
                }
                Err(CreateCharError::Io(_)) => {
                    vec![encode_char_create_fail(CHAR_CREATE_FAIL_GENERAL)]
                }
            }
        };

        for pkt in result_packets {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
    }

    pub(super) fn on_char_delete(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        slot: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if slot < 0 {
            return;
        }
        let username = match state.sessions.get(&conn_id) {
            Some(s) if s.phase == ConnPhase::Lobby => match s.username.clone() {
                Some(u) => u,
                None => return,
            },
            _ => return,
        };

        let (deleted, select_pkt) = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let deleted = match st.delete_character(&username, slot as usize) {
                Ok(deleted) => deleted,
                Err(_) => return,
            };
            (deleted, build_char_select_packet(&username, &st))
        };

        if deleted {
            let ok_pkt = l2_c4_protocol::game_responses::encode_char_delete_ok();
            queue_send(&mut state.sessions, conn_id, &ok_pkt, outbound);
        }
        queue_send(&mut state.sessions, conn_id, &select_pkt, outbound);
    }

    pub(super) fn on_char_selected(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        slot: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if slot < 0 {
            return;
        }
        let username = match state.sessions.get(&conn_id) {
            Some(s) if s.phase == ConnPhase::Lobby => match s.username.clone() {
                Some(u) => u,
                None => return,
            },
            _ => return,
        };

        let wall_ms = state.wall_clock.now_ms();
        let selected = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let chars = st.characters_for_account(&username);
            let Some(ch) = chars.get(slot as usize) else {
                return;
            };
            (
                ch.id,
                build_char_selected_packet(ch, &self.world_data, wall_ms),
            )
        };

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.selected_char_id = Some(selected.0);
        }
        queue_send(&mut state.sessions, conn_id, &selected.1, outbound);
    }
}
