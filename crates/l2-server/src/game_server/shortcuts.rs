//! C4 shortcut bar (`AddShortcut` 0x33 / `RemoveShortcut` 0x35) persistence and responses.
//!
//! C4 has 10 pages x 12 slots (0..119) and kinds 1=Item, 2=Skill, 3=Action, 4=Macro,
//! 5=Recipe. `AddShortcut` replies with ShortCutRegister (`0x44`) and, for skills, a
//! refreshed `SkillCoolTime`; `RemoveShortcut` deletes the row with no reply.

use l2_c4_protocol::game_responses::encode_add_shortcut;

use crate::persistence::NewShortcutSpec;

use super::skills_list::send_skill_cool_time;
use super::*;

/// C4 shortcut bar: 10 pages x 12 slots.
const MAX_SHORTCUT_SLOTS: i32 = 120;
const SHORTCUT_KINDS: [i32; 5] = [1, 2, 3, 4, 5];

impl GameRuntime {
    /// Handles `RequestAddShortCut` (`0x33`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_add_shortcut(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        kind: i32,
        slot: i32,
        id: i32,
        unknown: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, skill_level)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|session| {
                let actor = session.actor.as_ref()?;
                if !SHORTCUT_KINDS.contains(&kind)
                    || !(0..MAX_SHORTCUT_SLOTS).contains(&slot)
                    || id < 0
                {
                    return None;
                }
                let skill_level = if kind == 2 {
                    // Only learned, non-passive skills may occupy a skill shortcut.
                    let &(level, passive) = session.known_skills.get(&id)?;
                    if passive {
                        return None;
                    }
                    level.max(1)
                } else {
                    0
                };
                Some((actor.char_id, skill_level))
            })
        else {
            return;
        };

        let shortcut = NewShortcutSpec {
            id,
            kind,
            slot,
            unknown,
        };
        {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            if store.set_shortcut(char_id, &shortcut).is_err() {
                return;
            }
        }

        let pkt = encode_add_shortcut(kind, slot, id, skill_level, unknown);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        if kind == 2 {
            send_skill_cool_time(state, conn_id, outbound);
        }
    }

    /// Handles `RequestDeleteShortCut` (`0x35`): deletes the row and sends no reply.
    pub(super) fn on_remove_shortcut(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        slot: i32,
        _outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|session| {
                if !(0..MAX_SHORTCUT_SLOTS).contains(&slot) {
                    return None;
                }
                session.actor.as_ref().map(|actor| actor.char_id)
            })
        else {
            return;
        };
        if let Ok(mut store) = self.store.lock() {
            let _ = store.delete_shortcut(char_id, slot);
        }
    }
}
