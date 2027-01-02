//! EnterWorld handler.

use l2_c4_protocol::game_responses::{
    encode_console_text, encode_party_small_window_delete_all, encode_sunrise, encode_sunset,
};
use l2_c4_protocol::social_responses::{encode_etc_status_update, encode_npc_html};

use super::clan::{broadcast_relation_changed_for, build_clan_login_packets};
use super::*;

const COMMON_CRAFT_SKILL_ID: u32 = 1322;
const CREATE_COMMON_ITEM_SKILL_ID: u32 = 1320;
const EXPAND_INVENTORY_SKILL_ID: i32 = 1372;

/// `PledgeShowInfoUpdate` + `PledgeShowMemberListAll` pair sent on login.
type ClanLoginPackets = Option<(Vec<u8>, Vec<u8>)>;

pub(super) fn common_craft_level(character_level: i32) -> i32 {
    l2_items_core::store_craft::common_craft_level(character_level)
}

/// Mirror `Skillset.reconcileAutomaticSkills` / `CommonCraftSkills.automaticSkills(level)`.
fn reconcile_automatic_skills(
    store: &mut WorldStore,
    world_data: &LoadedWorldData,
    character_id: i64,
    character_level: i32,
) -> Vec<(i32, i32, bool)> {
    let owned = store.skills_for_character(character_id);
    let craft_level = common_craft_level(character_level);
    let mut desired = Vec::with_capacity(2);
    desired.push((COMMON_CRAFT_SKILL_ID, 1));
    if craft_level > 0 {
        desired.push((CREATE_COMMON_ITEM_SKILL_ID, craft_level));
    }

    let mut missing = Vec::new();
    for (self_id, req_level) in desired {
        let already_known = owned
            .iter()
            .find(|&&(id, _, _)| id == self_id as i32)
            .is_some_and(|&(_, lv, _)| lv >= req_level);
        if already_known {
            continue;
        }
        let Some(def) = world_data.skill_def(self_id) else {
            continue;
        };
        let Some(resolved_level) = def.resolve_level(req_level) else {
            continue;
        };
        missing.push(NewSkillSpec {
            self_id,
            name: def.name.clone(),
            passive: def.passive,
            level: resolved_level,
        });
    }

    if missing.is_empty() {
        return owned;
    }
    if store.upsert_skills(character_id, &missing).is_ok() {
        store.skills_for_character(character_id)
    } else {
        owned
    }
}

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

        let epoch_login_ms = state.epoch_now_ms();
        // Despawn any prior live session for this character BEFORE loading its
        // snapshot so reconnect sees the flushed vitals, location, and WAL state.
        // Only pre-check ownership when another live connection holds this char_id.
        if let Some(&prev_conn) = state.char_to_conn.get(&char_id) {
            if prev_conn != conn_id {
                let authorized = {
                    let Ok(st) = self.store.lock() else {
                        return;
                    };
                    st.character_by_id(char_id)
                        .is_some_and(|c| c.username.eq_ignore_ascii_case(&username))
                };
                if !authorized {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                despawn_session_actor(state, &self.store, prev_conn, outbound);
            }
        }

        let ch_opt = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let Some(mut ch) = st
                .character_by_id(char_id)
                .filter(|c| c.username.eq_ignore_ascii_case(&username))
            else {
                drop(st);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if let Ok(rows) = st.refresh_recommendations(&[ch.id], epoch_login_ms)
                && let Some(&(_, eval_score, rec_remain)) = rows.first()
            {
                ch.eval_score = eval_score;
                ch.rec_remain = rec_remain;
            }
            Some(ch)
        };
        let Some(mut ch) = ch_opt else {
            return;
        };
        if !super::items::revalidate_actor_castle_regalia(
            state,
            &self.store,
            &self.world_data,
            None,
            ch.id,
            outbound,
        )
        .is_empty()
        {
            let Ok(st) = self.store.lock() else {
                return;
            };
            if let Some(reloaded) = st.character_by_id(ch.id) {
                ch.items = reloaded.items;
            }
        }

        let auto_learn_skills = state.sim.config.general.auto_learn_skills;
        let auto_class_master = state.sim.config.general.auto_class_master;
        let (
            skills,
            recipes,
            skills_pkt,
            shortcut_pkt,
            expand_inv_level,
            effects_json,
            skill_cooldowns_json,
            macros,
            henna_symbols,
            friend_ids,
            blocked_ids,
            all_block,
        ) = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let mut skills = if auto_learn_skills {
                super::progression::award_skills_for_class_and_level(
                    &mut st,
                    &self.world_data,
                    ch.id,
                    ch.class_id,
                    ch.level,
                )
            } else {
                reconcile_automatic_skills(&mut st, &self.world_data, ch.id, ch.level)
            };
            let is_lv4_leader = ch.clan_id > 0
                && st
                    .clan_by_id(ch.clan_id)
                    .is_some_and(|c| c.leader_id == ch.id && c.level >= l2_siege_core::rules::MIN_CLAN_LEVEL);
            if is_lv4_leader {
                let specs: Vec<crate::persistence::NewSkillSpec> =
                    super::clan::CLAN_SIEGE_LEADER_SKILLS
                        .iter()
                        .map(|&(self_id, name)| crate::persistence::NewSkillSpec {
                            self_id: self_id as u32,
                            name: name.to_string(),
                            passive: false,
                            level: 1,
                        })
                        .collect();
                if st.upsert_skills(ch.id, &specs).is_ok() {
                    skills = st.skills_for_character(ch.id);
                }
            } else if skills.iter().any(|s| {
                super::clan::CLAN_SIEGE_LEADER_SKILLS
                    .iter()
                    .any(|&(id, _)| s.0 == id)
            }) {
                let ids: [i32; 2] = [
                    super::clan::CLAN_SIEGE_LEADER_SKILLS[0].0,
                    super::clan::CLAN_SIEGE_LEADER_SKILLS[1].0,
                ];
                if st.delete_skills(ch.id, &ids).is_ok() {
                    skills = st.skills_for_character(ch.id);
                }
            }
            let recipes = st.fetch_character_recipes(ch.id);
            let shortcuts = st.shortcuts_for_character(ch.id);
            let macros = st.fetch_macros(ch.id);
            let effects_json = st.fetch_character_effects(ch.id);
            let skill_cooldowns_json = st.fetch_character_skill_cooldowns(ch.id);
            let Ok(henna_rows) = st.list_character_hennas(ch.id) else {
                drop(st);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let henna_symbols: Vec<i32> = henna_rows.into_iter().map(|(_, sym)| sym).collect();
            let friend_ids: HashSet<i64> = st
                .list_friends(ch.id)
                .unwrap_or_default()
                .into_iter()
                .map(|(fid, _)| fid)
                .collect();
            let (blocked_rows, all_block) = st.load_blocks(ch.id).unwrap_or_default();
            let blocked_ids: HashSet<i64> = blocked_rows.into_iter().map(|(bid, _)| bid).collect();
            let expand_1372 = skills
                .iter()
                .find(|&&(id, _, _)| id == EXPAND_INVENTORY_SKILL_ID)
                .map_or(0, |&(_, lv, _)| lv);
            let extra_332 = skills
                .iter()
                .find(|&&(id, _, _)| id == crate::warehouse_limits::EXTRA_INVENTORY_SKILL_ID)
                .map_or(0, |&(_, lv, _)| lv);
            let expand_inv = crate::warehouse_limits::effective_expand_inventory_level(
                expand_1372,
                extra_332,
            );
            let armor_set_ids = armor_set_skill_ids_for_items(&ch.items);
            let skills_pkt = build_skills_list_packet(&skills, &armor_set_ids);
            let sc_pkt = build_shortcut_init_packet(&shortcuts, &skills);
            (
                skills,
                recipes,
                skills_pkt,
                sc_pkt,
                expand_inv,
                effects_json,
                skill_cooldowns_json,
                macros,
                henna_symbols,
                friend_ids,
                blocked_ids,
                all_block,
            )
        };

        let now_ms = state.wall_clock.now_ms();
        let mut next_seq = state.npc_world.next_effect_seq;
        let mut restored_effects =
            super::effects::restore_effects_from_json(&effects_json, now_ms, &mut next_seq);
        super::henna::sync_henna_passive_effect(
            &self.world_data,
            &mut restored_effects,
            &henna_symbols,
        );
        state.npc_world.next_effect_seq = next_seq;
        let mods = super::effects::compute_modifiers(&restored_effects, now_ms);
        let abnormal_mask = super::effects::compute_abnormal_mask(&restored_effects, now_ms);
        let expertise_penalty =
            super::stat_sources::expertise_penalty_grade(&self.world_data, &ch);
        let has_restored_effects = !restored_effects.is_empty();
        let abn_pkt = if has_restored_effects {
            Some(super::effects::build_abnormal_status_update_packet(
                &restored_effects,
                now_ms,
            ))
        } else {
            None
        };
        let short_buff_pkt = if has_restored_effects {
            Some(super::effects::build_short_buff_status_update_packet(
                &restored_effects,
                now_ms,
            ))
        } else {
            None
        };

        let (user_info_pre_pkt, _) =
            build_user_info_and_view_with_stats(&ch, &self.world_data, expand_inv_level, false);
        super::olympiad::sync_char_caches_from_store(&self.store, state, ch.id);
        let (is_noble, is_hero) = super::olympiad::actor_noble_hero_flags(state, ch.id);
        let is_night = super::world_time::is_game_night(state.epoch_now_ms());
        let restored_cubics = super::summon::restore_saved_cubics_for_char(
            &self.store,
            state,
            ch.id,
            now_ms,
        );
        let restored_cubic_ids: Vec<i16> = restored_cubics.iter().map(|c| c.cubic_id).collect();
        let stat_ctx = PlayerStatContext {
            expand_inventory_level: expand_inv_level,
            use_computed_stats: true,
            private_store_type: 0,
            seated: false,
            walking: false,
            moving: false,
            mods: &mods,
            abnormal_mask,
            effects: &restored_effects,
            now_ms,
            pvp_flag: 0,
            siege_relation: super::siege::relation_bits(
                state,
                ch.clan_id,
                f64::from(ch.loc_x),
                f64::from(ch.loc_y),
                f64::from(ch.loc_z),
                None,
            ),
            is_noble,
            is_hero,
            is_night: Some(is_night),
            mount_npc_id: 0,
            cubics: &restored_cubic_ids,
        };
        let (user_info_post_pkt, view, calc_max_hp, calc_max_mp, eff_max_cp) =
            build_user_info_and_view_with_context(&ch, &self.world_data, &stat_ctx);
        let weight_penalty = view.weight_penalty;
        let login_max_item_id = ch.items.iter().map(|it| it.id).max().unwrap_or(0);
        let items_pkt = build_items_list_sorted_packet(false, &ch.items);

        let entity_id = ch.id as u32;
        let is_dead = ch.hp <= 0.0;
        let flags = if is_dead {
            FLAG_REAL_PLAYER
        } else {
            FLAG_ALIVE | FLAG_REAL_PLAYER
        };
        let clamped_hp = if is_dead { 0.0 } else { ch.hp.min(calc_max_hp) };
        let (login_hp_mul, login_mp_mul) = if ch.clan_id > 0 {
            self.store
                .lock()
                .ok()
                .map(|st| {
                    super::clan_hall::clan_hall_regen_multipliers_for_actor(
                        &self.world_data,
                        &st,
                        ch.clan_id,
                        ch.loc_x,
                        ch.loc_y,
                        ch.loc_z,
                        state.epoch_now_ms() / 1000,
                    )
                })
                .unwrap_or((1.0, 1.0))
        } else {
            (1.0, 1.0)
        };
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id,
            flags,
            hp: clamped_hp as f32,
            max_hp: calc_max_hp as f32,
            mp: ch.mp.min(calc_max_mp) as f32,
            max_mp: calc_max_mp as f32,
            cp: ch.cp.min(eff_max_cp) as f32,
            max_cp: eff_max_cp as f32,
            hp_regen: (view.hp_regen_per_s * login_hp_mul) as f32,
            mp_regen: (view.mp_regen_per_s * login_mp_mul) as f32,
            cp_regen: view.cp_regen_per_s as f32,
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
            session.teleport_pending_until_ms = 0;
            session.pending_appear = None;
            session.awaiting_initial_appear = true;
            session.target_id = None;
            session.active_npc_talk = None;
            session.active_admin_panel = false;
            session.active_npc_shop = None;
            session.active_npc_sell_shop = None;
            session.active_warehouse = None;
            session.active_multisell = None;
            session.manufacture_shop = None;
            session.viewed_manufacture_crafter = None;
            session.private_store = None;
            session.active_merchant_trade = None;
            session.quest_states.clear();
            session.quest_states_loaded = false;
            session.login_max_item_id = login_max_item_id;
            session.known_actors.clear();
            session.known_bots.clear();
            session.known_npcs.clear();
            session.known_ground_items.clear();
            session.known_skills.clear();
            session.skill_reuse_until.clear();
            session.skill_reuse_duration_ms.clear();
            session.skill_reuse_level.clear();
            session.auto_soulshots.clear();
            session.soulshot_loaded = false;
            session.soulshot_state = 0;
            session.spiritshot_loaded = false;
            session.blessed_spiritshot_loaded = false;
            session.last_regen_broadcast_ms = Some(now_ms);
            session.walking = false;
            for (self_id, level, passive) in skills {
                session.known_skills.insert(self_id, (level, passive));
            }
            super::skills_list::restore_skill_cooldowns(
                session,
                &skill_cooldowns_json,
                now_ms,
            );
            session.dwarven_recipes.clear();
            session.common_recipes.clear();
            for (recipe_id, recipe_type) in recipes {
                if recipe_type == "dwarven" {
                    session.dwarven_recipes.push(recipe_id);
                } else {
                    session.common_recipes.push(recipe_id);
                }
            }
            session.active_enchant_item = None;
            session.player_approach = None;
            session.skill_approach = None;
            session.pickup_approach = None;
            session.teleport_pending_until_ms = 0;
            session.next_effect_expiry_ms = super::effects::next_expiry_ms(&restored_effects);
            session.effects = restored_effects;
            session.henna_symbols = henna_symbols.clone();
            session.friend_ids = friend_ids.clone();
            session.blocked_ids = blocked_ids;
            session.all_block = all_block;
            session.pending_friend_invite = None;
            session.recent_chat_ms.clear();
            session.hero_voice_next_ms = 0;
            super::toggle_skills::rebuild_toggle_states_from_effects(
                &self.world_data,
                session,
                now_ms,
            );
            session.expertise_penalty = expertise_penalty;
            session.weight_penalty = weight_penalty;
            session.pending_death_effect_recompute = false;
            session.cubics = restored_cubics;
            session.combat.reset();
            session.actor = Some(view);
        }
        let skill_cool_time_pkt = state
            .sessions
            .get(&conn_id)
            .map(|session| {
                encode_skill_cool_time(&super::skills_list::build_skill_cool_time_entries(
                    session, now_ms,
                ))
            })
            .unwrap_or_else(|| encode_skill_cool_time(&[]));

        // Clan login window, enabled clan notice popup, and relation mask for the final self broadcast.
        let (clan_window, entering_clan_leader, clan_notice_pkt): (
            ClanLoginPackets,
            Option<i64>,
            Option<Vec<u8>>,
        ) = if ch.clan_id == 0 {
            (None, None, None)
        } else {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let clan = store.clan_by_id(ch.clan_id);
            let leader = clan.as_ref().map(|c| c.leader_id);
            let window = build_clan_login_packets(
                &store,
                state,
                ch.clan_id,
                ch.id,
                ch.level,
                u64::try_from(state.epoch_now_ms()).unwrap_or(0),
            );
            let notice_pkt = store
                .get_clan_notice(ch.clan_id)
                .ok()
                .flatten()
                .filter(|n| n.enabled && !n.notice.trim().is_empty())
                .map(|n| {
                    let clan_name = clan.as_ref().map(|c| c.name.as_str()).unwrap_or("");
                    let html = format!(
                        "<html><body><center><font color=\"LEVEL\">Clan Notice - {}</font></center><br>{}<br></body></html>",
                        super::npc_dialog::html_esc(clan_name),
                        super::npc_dialog::html_esc(n.notice.trim()),
                    );
                    encode_npc_html(0, &html)
                });
            (window, leader, notice_pkt)
        };

        let day_night_pkt = if is_night {
            encode_sunset()
        } else {
            encode_sunrise()
        };
        let henna_pkt = super::henna::build_henna_info_packet(
            &self.world_data,
            ch.class_id,
            &henna_symbols,
        );
        // Emit the observed login EtcStatusUpdate position with the Expertise
        // grade-penalty flag that matches the stats computed above. Residual
        // (Low, documented): the reference only sends EtcStatusUpdate at login
        // when the penalty/charge state is non-zero; native still emits the
        // all-zero frame at the observed login slot, which clients accept.
        let etc_status_pkt = encode_etc_status_update(
            0,
            weight_penalty,
            i32::from(all_block),
            0,
            i32::from(expertise_penalty > 0),
        );
        let welcome_pkt = encode_console_text(34, &[]);
        let party_delete_pkt = encode_party_small_window_delete_all();

        // C4 login order (reference EnterWorld): UserInfo, ItemsList, HennaInfo,
        // MacroList, EtcStatusUpdate, visible environment, skills + storage limits,
        // computed UserInfo, abnormal/short-buff state, party reset, sunrise/sunset,
        // clan window, final refresh block, shortcut bar, cooldowns, quest list,
        // final CharInfo/RelationChanged to others, welcome text.
        queue_send(&mut state.sessions, conn_id, &user_info_pre_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &henna_pkt, outbound);
        self.send_macro_list(state, conn_id, &macros, outbound);
        queue_send(&mut state.sessions, conn_id, &etc_status_pkt, outbound);
        // Emit already-hot bots around the entering player immediately instead
        // of waiting for the next living-world activation scan.
        let epoch_now = state.epoch_now_ms().max(0) as u64;
        super::bots::sync_visible_bots(
            &self.world_data,
            &self.store,
            state,
            epoch_now,
            self.opts.aoi_radius,
            outbound,
        );
        refresh_all_aoi(
            state,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            outbound,
        );
        queue_send(&mut state.sessions, conn_id, &skills_pkt, outbound);
        send_ex_storage_max_count(state, conn_id, outbound);
        queue_send(&mut state.sessions, conn_id, &user_info_post_pkt, outbound);
        if let Some(pkt) = abn_pkt.as_deref() {
            queue_send(&mut state.sessions, conn_id, pkt, outbound);
        }
        if let Some(pkt) = short_buff_pkt.as_deref() {
            queue_send(&mut state.sessions, conn_id, pkt, outbound);
        }
        queue_send(&mut state.sessions, conn_id, &party_delete_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &day_night_pkt, outbound);
        if let Some((info_pkt, member_list_pkt)) = clan_window {
            queue_send(&mut state.sessions, conn_id, &info_pkt, outbound);
            queue_send(&mut state.sessions, conn_id, &member_list_pkt, outbound);
        }
        if let Some(notice_pkt) = clan_notice_pkt {
            queue_send(&mut state.sessions, conn_id, &notice_pkt, outbound);
        }
        // Final refresh block after AoI/clan updates (EnterWorld.js:62-65).
        queue_send(&mut state.sessions, conn_id, &user_info_post_pkt, outbound);
        send_ex_storage_max_count(state, conn_id, outbound);
        if let Some(pkt) = abn_pkt.as_deref() {
            queue_send(&mut state.sessions, conn_id, pkt, outbound);
        }
        if let Some(pkt) = short_buff_pkt.as_deref() {
            queue_send(&mut state.sessions, conn_id, pkt, outbound);
        }
        queue_send(&mut state.sessions, conn_id, &shortcut_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &skill_cool_time_pkt, outbound);
        self.on_quest_list(state, conn_id, outbound);


        // Final self CharInfo + RelationChanged to other real players (EnterWorld.js:66-67).
        if let Some((_, char_info_pkt)) = live_char_info_for_session(state, conn_id) {
            let neighbors: Vec<i64> = state
                .sessions
                .get(&conn_id)
                .map(|s| s.known_actors.iter().copied().collect())
                .unwrap_or_default();
            for other_id in neighbors {
                if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                    queue_send(&mut state.sessions, other_conn, &char_info_pkt, outbound);
                }
            }
        }
        broadcast_relation_changed_for(

            state,
            conn_id,
            ch.clan_id,
            entering_clan_leader,
            outbound,
        );

        if is_dead {
            let (can_restart_castle, _, _) = super::siege::can_restart_at_castle(
                state,
                ch.clan_id,
                f64::from(ch.loc_x),
                f64::from(ch.loc_y),
                f64::from(ch.loc_z),
            );
            let die_pkt = encode_die(entity_id as i32, false, false, can_restart_castle, false);
            broadcast_to_player_and_viewers(state, conn_id, &die_pkt, outbound);
        } else {
            super::movement::sync_water_state(
                &self.world_data,
                state,
                conn_id,
                ch.loc_x,
                ch.loc_y,
                ch.loc_z,
                now_ms,
                outbound,
            );
            super::movement::sync_environmental_zones(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                ch.loc_x,
                ch.loc_y,
                ch.loc_z,
                now_ms,
                outbound,
            );
        }
        super::vehicles::send_nearby_vehicles_on_enter(
            state,
            conn_id,
            ch.loc_x,
            ch.loc_y,
            outbound,
        );
        queue_send(&mut state.sessions, conn_id, &welcome_pkt, outbound);
        if ch.clan_id > 0 {
            super::alliance::connected(&self.world_data, &self.store, state, ch.id, outbound);
        }
        // Notify online friends that this character entered the world.
        super::interaction::notify_online_friends_presence(
            &self.store,
            state,
            conn_id,
            &ch.name,
            true,
            friend_ids,
            outbound,
        );
        if let Some(sky_pkt) = super::seven_signs::welcome_packet(&self.store, state) {
            queue_send(&mut state.sessions, conn_id, &sky_pkt, outbound);
        }
        if auto_class_master
            && !super::admin::eligible_auto_class_targets(&self.world_data, ch.class_id, ch.level)
                .is_empty()
        {
            super::admin::send_auto_class_master_dialog(&self.world_data, state, conn_id, outbound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::AddItemSpec;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn reconnect_despawns_prior_session_before_reading_snapshot() {
        let dir = std::env::temp_dir().join(format!(
            "l2_enter_reconn_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut store, _) = WorldStore::open(&dir.join("test.sqlite")).unwrap();
        store.ensure_account("headless_1", "pw").unwrap();
        store.ensure_account("headless_2", "pw").unwrap();
        let ch_init = store
            .create_character(crate::persistence::NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "ReconnHero".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 150.0,
                max_cp: 150.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let potion_id = store
            .add_item(
                ch_init.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Healing Potion".to_string(),
                    amount: 10,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()[0]
            .id;
        // Stage an unflushed WAL item mutation and stale DB vitals/location.
        store.record_item_amount(ch_init.id, potion_id, 3, false).unwrap();

        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: ch_init.id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 123.0,
                max_hp: 500.0,
                mp: 21.5,
                max_mp: 38.4,
                cp: 33.0,
                max_cp: 50.56,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 82_100.0,
                y: 148_200.0,
                z: -3_450.0,
                move_speed: 115.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let rt = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut st = rt.state.lock().unwrap();
        let (_, view) = build_user_info_and_view_with_stats(&ch_init, &world_data, 0, true);
        let mut s1 = ConnSession::new([0u8; 8]);
        s1.phase = ConnPhase::InWorld;
        s1.username = Some("headless_1".to_string());
        s1.selected_char_id = Some(ch_init.id);
        s1.actor = Some(view);
        st.sessions.insert(1, s1);
        st.char_to_conn.insert(ch_init.id, 1);

        // Negative control: unauthorized account cannot kick conn 1.
        let mut s3 = ConnSession::new([0u8; 8]);
        s3.phase = ConnPhase::Lobby;
        s3.username = Some("headless_2".to_string());
        s3.selected_char_id = Some(ch_init.id);
        st.sessions.insert(3, s3);
        let mut out = Vec::new();
        rt.on_enter_world(&mut st, 3, &mut out);
        assert_eq!(st.char_to_conn.get(&ch_init.id).copied(), Some(1));
        assert_eq!(st.sessions[&1].phase, ConnPhase::InWorld);

        // Positive control: legitimate reconnect on conn 2 flushes conn 1 first and reads fresh snapshot.
        let mut s2 = ConnSession::new([0u8; 8]);
        s2.phase = ConnPhase::Lobby;
        s2.username = Some("headless_1".to_string());
        s2.selected_char_id = Some(ch_init.id);
        st.sessions.insert(2, s2);
        out.clear();
        rt.on_enter_world(&mut st, 2, &mut out);
        assert_eq!(st.char_to_conn.get(&ch_init.id).copied(), Some(2));
        assert_eq!(st.sessions[&1].phase, ConnPhase::Lobby);
        let snap = st.hot_world.get_entity(ch_init.id as u32).unwrap();
        assert!((snap.hp - 123.0).abs() < 1e-3, "reconnect must load flushed HP, got {}", snap.hp);
        assert!((snap.mp - 21.5).abs() < 1e-3, "reconnect must load flushed MP, got {}", snap.mp);
        assert!((snap.cp - 33.0).abs() < 1e-3, "reconnect must load flushed CP, got {}", snap.cp);
        assert!((snap.x - 82_100.0).abs() < 1.0 && (snap.y - 148_200.0).abs() < 1.0);
        let db_check = rusqlite::Connection::open(dir.join("test.sqlite")).unwrap();
        let persisted_amt: i64 = db_check
            .query_row("SELECT amount FROM items WHERE id = ?1", [potion_id], |r| r.get(0))
            .unwrap();
        assert_eq!(persisted_amt, 3);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
