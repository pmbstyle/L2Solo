//! PlayerPartyRaidChatter. Timed on the real-player clock, independently
//! of accelerated simulation, with no per-bot timers or combat actions.
use super::*;
use crate::game_server::bots::{chatter::clock, companions::dialogue, living_world::hash64};
use l2_bot_ai_core::pvp_clan_policy::{RaidChatterInput, RaidMemberSnap, raid_chatter_step};

pub(super) struct Raid {
    pub leader: i64,
    boss: u32,
    level: i32,
    grand: bool,
    last_pos: Point,
    started: u64,
    victory: Option<i64>,
    input: RaidChatterInput,
}

/// Reward settlement removes contributions. Capture participation before
/// it does so, while the object still belongs to this particular encounter.
pub(in crate::game_server) fn defeated(s: &mut WorldState, boss: u32) {
    if s.sim.living.bot_visibility.party_raids.voices.is_empty() {
        return;
    }
    let Some(hits) = s.npc_world.npc_damage_contrib.get(&boss) else {
        return;
    };
    let now = clock(s);
    let pos = point(s, boss);
    for (&pid, v) in &mut s.sim.living.bot_visibility.party_raids.voices {
        if v.boss == boss
            && v.victory.is_none()
            && s.sim.parties.roster_leader(pid) == Some(v.leader)
            && hits
                .keys()
                .any(|&id| s.sim.parties.command_contains(pid, id.into()))
        {
            v.victory = Some(now);
            v.last_pos = pos.unwrap_or(v.last_pos);
            v.input.check_at = 0.;
        }
    }
}

impl Board {
    pub(super) fn speak(&mut self, s: &mut WorldState, pid: u64, out: &mut Vec<OutboundCmd>) {
        let battle = self.fights.get(&pid);
        if battle.is_none() && !self.voices.contains_key(&pid) {
            return;
        }
        let now = clock(s);
        if let Some(f) = battle {
            if f.phase != Phase::Combat {
                self.voices.remove(&pid);
                return;
            }
            if !self
                .voices
                .get(&pid)
                .is_some_and(|v| v.boss == f.boss && v.started == f.started)
            {
                let Some(pos) = point(s, f.boss) else { return };
                let t = &s.npc_world.npcs[&f.boss].template;
                self.voices.insert(
                    pid,
                    Raid {
                        leader: f.leader,
                        boss: f.boss,
                        level: t.level,
                        grand: l2_world_data::spawn::grand_boss_respawn_hours(t.self_id).is_some(),
                        last_pos: pos,
                        started: f.started,
                        victory: None,
                        input: RaidChatterInput {
                            raid_boss_id: f.boss as f64,
                            raid_selected_at: f.started as f64,
                            raid_phase: "combat".into(),
                            owner_id: f.leader as f64,
                            ..Default::default()
                        },
                    },
                );
            }
        }
        let Some(voice) = self.voices.get_mut(&pid) else {
            return;
        };
        if battle.is_none()
            && voice
                .victory
                .is_none_or(|at| now.saturating_sub(at) > 60_000)
            || !voice.tick(s, pid, battle, now, out)
        {
            self.voices.remove(&pid);
        }
    }
}

impl Raid {
    fn tick(
        &mut self,
        s: &mut WorldState,
        pid: u64,
        battle: Option<&Fight>,
        now: i64,
        out: &mut Vec<OutboundCmd>,
    ) -> bool {
        let data = &mut self.input;
        if (now as f64) < data.check_at {
            return true;
        }
        let Some(c) = s
            .char_to_conn
            .get(&self.leader)
            .and_then(|k| s.sessions.get(k))
        else {
            return false;
        };
        let Some(owner) = s.hot_world.get_entity(self.leader as u32) else {
            return false;
        };
        data.owner_valid = c.party_id == Some(pid) && c.phase == ConnPhase::InWorld;
        data.owner_alive = owner.flags & FLAG_ALIVE != 0;
        data.owner_hp_ratio = f64::from(owner.hp / owner.max_hp.max(1.));
        data.owner_has_pvp_threats = c.combat.auto_target_id.is_some_and(|v| {
            s.char_to_conn.contains_key(&i64::from(v))
                || s.sim.living.by_id.contains_key(&i64::from(v))
        });
        data.now = now as f64;
        data.has_raid = battle.is_some();
        data.boss_dead = self.victory.is_some();
        data.participated = data.boss_dead;
        if let Some(f) = battle {
            let Some(boss) = s.hot_world.get_entity(self.boss) else {
                return false;
            };
            self.last_pos = support::point(&boss);
            data.raid_main_tank_id = f.tank.unwrap_or_default() as f64;
            data.raid_last_active_at = Some(data.now);
            data.boss_exists = true;
            data.boss_hp_ratio = boss.hp as f64 / boss.max_hp.max(1.) as f64;
            data.boss_dest_id = activity::victim(s, self.boss).unwrap_or_default() as f64;
        }
        data.owner_boss_dist = distance(support::point(&owner), self.last_pos);
        let Some(members) = s.sim.parties.members_of(pid) else {
            return false;
        };
        data.speakers.clear();
        let l = &s.sim.living;
        for &id in members {
            let Some(&slot) = l.by_id.get(&id) else {
                continue;
            };
            let b = &l.bots[slot];
            if b.dead
                || b.activity != "party_companion"
                || b.dispatched()
                || !self.grand && l2_c4_rules_core::raid_curse_applies(b.level, self.level)
            {
                continue;
            }
            let Some(t) = s.hot_world.get_entity(id as u32) else {
                continue;
            };
            if t.flags & FLAG_ALIVE == 0 || distance(support::point(&t), self.last_pos) > 1800. {
                continue;
            }
            data.speakers.push(RaidMemberSnap {
                id: id as f64,
                role: b.role.clone(),
                hp_ratio: f64::from(t.hp / t.max_hp.max(1.)),
                mp_ratio: f64::from(t.mp / t.max_mp.max(1.)),
                alive: true,
                has_pvp_threats: l.bot_visibility.is_retaliating(id),
            });
        }
        let seed = hash64(self.started ^ pid ^ u64::from(data.state_sequence));
        data.rand_draw = (seed >> 11) as f64 / (1u64 << 53) as f64;
        let step = raid_chatter_step(data);
        if step.clear_state {
            return false;
        }
        if step.init_state {
            data.has_state = true;
            data.state_boss_id = data.raid_boss_id;
            data.state_started_at = data.raid_selected_at;
            data.state_lowest_spoken_hp = 100;
        }
        data.check_at = step.next_check_at;
        data.state_last_observed_at = step.state_last_observed_at;
        data.state_next_message_at = step.state_next_message_at;
        data.state_victory_at = step.state_victory_at;
        if !step.should_send {
            return true;
        }
        let Some(speaker) = data.speakers.get(step.speaker_idx as usize) else {
            return true;
        };
        if !dialogue::raid_line(s, self.leader, speaker.id as i64, &step, seed, out) {
            return true;
        }
        data.state_sequence += 1;
        data.state_last_speaker_id = Some(speaker.id);
        data.state_next_message_at = step.next_message_after_send;
        data.state_lowest_spoken_hp = step.state_lowest_spoken_hp;
        if step.is_victory {
            data.state_victory_speaker_id.get_or_insert(speaker.id);
            data.state_victory_lines += 1;
        }
        match step.status_key.as_deref() {
            Some("tank") => data.state_tank_at = Some(data.now),
            Some("mana-low") => data.state_mana_low_at = Some(data.now),
            Some("mana-ok") => data.state_mana_ok_at = Some(data.now),
            _ => {}
        }
        data.state_victory_lines < 2
    }
}
