//! A stronger arrival can end the previous hunt order. Notice the player
//! only while still connected. A later order always wins over a queued event.
use super::*;
use crate::game_server::{CHAT_TELL, queue_send};
use l2_c4_protocol::game_responses::encode_speak;

pub(super) struct Lost {
    player: i64,
    bot: i64,
    name: String,
    field: String,
    holder: String,
    at: i64,
}
impl LivingWorld {
    pub(super) fn lost_command(&mut self, slot: usize, by: usize, at: i64) {
        let b = &mut self.bots[slot];
        let Some(held) = b
            .extra_stats
            .get_mut("earning")
            .and_then(Value::as_object_mut)
        else {
            return;
        };
        if !held.get("command").is_some_and(|c| c == true)
            || held.get("spotId").and_then(Value::as_str) != Some(&b.spot_id)
            || held.get("at").and_then(Value::as_i64).unwrap_or(0) > at
        {
            return;
        }
        held.remove("command");
        let player = held
            .remove("by")
            .and_then(|v| v.as_i64())
            .unwrap_or_default();
        b.extra_stats.insert("nativeReconsider".into(), json!(true));
        self.work.spot_command_lost += 1;
        if player <= 0 || self.contests.notice.len() >= 64 {
            return;
        }
        let (bot, name, field) = (b.id, b.name.clone(), b.mob_name.clone());
        self.contests.notice.push(Lost {
            player,
            bot,
            name,
            field,
            holder: self.bots[by].name.clone(),
            at,
        });
    }

    pub(super) fn notify_lost(
        &mut self,
        sessions: &mut HashMap<u64, ConnSession>,
        online: &HashMap<i64, u64>,
        russian: bool,
        out: &mut Vec<OutboundCmd>,
    ) {
        for row in self.contests.notice.drain(..) {
            if self.last_tick_ms.saturating_sub(row.at) > 5000 {
                continue;
            }
            let Some(&cid) = online.get(&row.player) else {
                continue;
            };
            if !sessions
                .get(&cid)
                .and_then(|s| s.actor.as_ref())
                .is_some_and(|a| a.char_id == row.player)
            {
                continue;
            }
            let text = if russian {
                format!(
                    "{} вытеснил меня с места охоты ({}). Пойду искать другое.",
                    row.holder, row.field
                )
            } else {
                format!(
                    "{} pushed me out of {}. I'll hunt elsewhere.",
                    row.holder, row.field
                )
            };
            let packet = encode_speak(row.bot as i32, CHAT_TELL, &row.name, &text);
            queue_send(sessions, cid, &packet, out);
            self.work.spot_command_told += 1;
        }
    }
}
