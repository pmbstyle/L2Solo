//! Macro persistence and `MacroList` (`0xe7`) delivery for `MacroMake` (`0xc1`)
//! and `MacroDelete` (`0xc2`), matching C4 limits and the JS persistence contract.

use l2_c4_protocol::game_requests::MacroMakeRequest;
use l2_c4_protocol::social_responses::{encode_macro_list, MacroCommandEntry, MacroPacketEntry};

use crate::persistence::MacroRecord;

use super::*;

/// C4 client macro limits (12 command lines, 24 macros per character).
const MAX_MACROS: usize = 24;
const MAX_COMMANDS: usize = 12;
const MAX_NAME_LEN: usize = 12;
const MAX_DESCRIPTION_LEN: usize = 32;
const MAX_ACRONYM_LEN: usize = 4;
const MAX_COMMAND_LEN: usize = 255;
const COMMAND_TYPES: [i32; 3] = [1, 3, 4];

/// JS `String.prototype.length` counts UTF-16 code units; C4 strings are UCS-2.
fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// C4/Rust validation mirroring `Macro.js::validMacro`.
fn valid_macro_request(req: &MacroMakeRequest) -> bool {
    if req.id < 0 {
        return false;
    }
    let name_len = utf16_len(&req.name);
    if name_len == 0 || name_len > MAX_NAME_LEN {
        return false;
    }
    if utf16_len(&req.descr) > MAX_DESCRIPTION_LEN || utf16_len(&req.acronym) > MAX_ACRONYM_LEN {
        return false;
    }
    if req.commands.len() > MAX_COMMANDS {
        return false;
    }
    let mut total_command_len = 0usize;
    for command in &req.commands {
        if !COMMAND_TYPES.contains(&i32::from(command.cmd_type)) {
            return false;
        }
        let len = utf16_len(&command.command);
        if len > MAX_COMMAND_LEN {
            return false;
        }
        total_command_len = total_command_len.saturating_add(len);
    }
    total_command_len <= MAX_COMMAND_LEN
}

/// Mirrors `Macro.js::nextMacroId`: first new macro id is at least 1000.
fn next_macro_id(macros: &[MacroRecord]) -> Option<i32> {
    let highest = macros
        .iter()
        .map(|m| i64::from(m.id))
        .max()
        .unwrap_or(999)
        .max(999);
    let next = highest.checked_add(1)?;
    i32::try_from(next).ok()
}

/// Builds the `MacroList` packet batch for one revision: one packet per macro, or a
/// single empty-list packet when the character has no macros.
pub(super) fn build_macro_list_packets(revision: i32, macros: &[MacroRecord]) -> Vec<Vec<u8>> {
    if macros.is_empty() {
        return vec![encode_macro_list(revision, 0, None)];
    }
    let count = macros.len().min(u8::MAX as usize) as u8;
    let mut packets = Vec::with_capacity(macros.len());
    for macro_record in macros {
        let commands: Vec<MacroCommandEntry<'_>> = macro_record
            .commands
            .iter()
            .map(|command| MacroCommandEntry {
                cmd_type: u8::try_from(command.cmd_type).unwrap_or(0),
                d1: command.d1,
                d2: u8::try_from(command.d2).unwrap_or(0),
                command: command.command.as_str(),
            })
            .collect();
        let entry = MacroPacketEntry {
            id: macro_record.id,
            name: &macro_record.name,
            descr: &macro_record.descr,
            acronym: &macro_record.acronym,
            icon: u8::try_from(macro_record.icon).unwrap_or(0),
            commands: &commands,
        };
        packets.push(encode_macro_list(revision, count, Some(&entry)));
    }
    packets
}

impl GameRuntime {
    /// Sends the character's complete macro list under a fresh revision.
    /// Safe to call only while `state` is locked; the revision is per connection.
    pub(super) fn send_macro_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        macros: &[MacroRecord],
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let revision = match state.sessions.get_mut(&conn_id) {
            Some(session) => {
                session.macro_revision = session.macro_revision.saturating_add(1).max(1);
                session.macro_revision
            }
            None => return,
        };
        for pkt in build_macro_list_packets(revision, macros) {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
    }

    /// Handles `RequestMakeMacro` (`0xc1`). Invalid packets, unknown command types,
    /// over-limit macros and full macro lists are ignored (matching `Macro.js`).
    pub(super) fn on_macro_make(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        parsed: Option<MacroMakeRequest>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(req) = parsed else {
            return;
        };
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|actor| actor.char_id))
        else {
            return;
        };
        if !valid_macro_request(&req) {
            return;
        }

        let updated = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            let existing = store.fetch_macros(char_id);
            let exists = existing.iter().any(|stored| stored.id == req.id);
            if !exists && existing.len() >= MAX_MACROS {
                return;
            }
            let id = if req.id != 0 {
                req.id
            } else {
                match next_macro_id(&existing) {
                    Some(id) => id,
                    None => return,
                }
            };
            let record = MacroRecord {
                id,
                icon: i32::from(req.icon),
                name: req.name,
                descr: req.descr,
                acronym: req.acronym,
                commands: req
                    .commands
                    .iter()
                    .map(|command| crate::persistence::MacroCommandRecord {
                        entry: i32::from(command.entry),
                        cmd_type: i32::from(command.cmd_type),
                        d1: command.d1,
                        d2: i32::from(command.d2),
                        command: command.command.clone(),
                    })
                    .collect(),
            };
            if store.set_macro(char_id, &record).is_err() {
                return;
            }
            // JS replaces an updated macro in place and appends a new one to the
            // previously fetched list before broadcasting.
            let mut updated: Vec<MacroRecord> = existing
                .into_iter()
                .filter(|stored| stored.id != id)
                .collect();
            updated.push(record);
            updated
        };

        self.send_macro_list(state, conn_id, &updated, outbound);
    }

    /// Handles `RequestDeleteMacro` (`0xc2`): removes the macro, deletes its
    /// `kind = 4` shortcut rows, then broadcasts the remaining macro list.
    pub(super) fn on_macro_delete(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        macro_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if macro_id < 0 {
            return;
        }
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|actor| actor.char_id))
        else {
            return;
        };
        let updated = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            if store.delete_macro(char_id, macro_id).is_err() {
                return;
            }
            if store.delete_macro_shortcuts(char_id, macro_id).is_err() {
                return;
            }
            store.fetch_macros(char_id)
        };
        self.send_macro_list(state, conn_id, &updated, outbound);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_c4_protocol::game_requests::MacroCommandInput;
    use l2_c4_protocol::wire::PacketReader;

    fn macro_req(id: i32, name: &str, commands: Vec<MacroCommandInput>) -> MacroMakeRequest {
        MacroMakeRequest {
            id,
            name: name.to_string(),
            descr: "desc".to_string(),
            acronym: "ACR".to_string(),
            icon: 3,
            commands,
        }
    }

    fn command(cmd_type: u8, text: &str) -> MacroCommandInput {
        MacroCommandInput {
            entry: 1,
            cmd_type,
            d1: 0,
            d2: 0,
            command: text.to_string(),
        }
    }

    fn record(id: i32) -> MacroRecord {
        MacroRecord {
            id,
            icon: 1,
            name: format!("M{id}"),
            descr: String::new(),
            acronym: String::new(),
            commands: Vec::new(),
        }
    }

    #[test]
    fn valid_macro_request_enforces_c4_limits() {
        assert!(valid_macro_request(&macro_req(
            0,
            "Heal",
            vec![command(1, "/useskill"), command(4, "/target")]
        )));
        assert!(!valid_macro_request(&macro_req(-1, "Heal", vec![])));
        // Name: 1..=12 UTF-16 code units.
        assert!(!valid_macro_request(&macro_req(0, "", vec![])));
        assert!(valid_macro_request(&macro_req(0, &"n".repeat(12), vec![])));
        assert!(!valid_macro_request(&macro_req(0, &"n".repeat(13), vec![])));
        // Description <= 32 and acronym <= 4.
        let mut req = macro_req(0, "Name", vec![]);
        req.descr = "d".repeat(32);
        assert!(valid_macro_request(&req));
        req.descr = "d".repeat(33);
        assert!(!valid_macro_request(&req));
        let mut req = macro_req(0, "Name", vec![]);
        req.acronym = "ABCD".to_string();
        assert!(valid_macro_request(&req));
        req.acronym = "ABCDE".to_string();
        assert!(!valid_macro_request(&req));
        // Command types: only 1, 3 and 4 are accepted.
        for valid_type in [1u8, 3, 4] {
            assert!(valid_macro_request(&macro_req(
                0,
                "Name",
                vec![command(valid_type, "/x")]
            )));
        }
        for invalid_type in [0u8, 2, 5, 255] {
            assert!(!valid_macro_request(&macro_req(
                0,
                "Name",
                vec![command(invalid_type, "/x")]
            )));
        }
        // Single command <= 255 and total command length <= 255.
        assert!(valid_macro_request(&macro_req(
            0,
            "Name",
            vec![command(1, &"x".repeat(255))]
        )));
        assert!(!valid_macro_request(&macro_req(
            0,
            "Name",
            vec![command(1, &"x".repeat(256))]
        )));
        assert!(valid_macro_request(&macro_req(
            0,
            "Name",
            vec![command(1, &"x".repeat(128)), command(1, &"y".repeat(127))]
        )));
        assert!(!valid_macro_request(&macro_req(
            0,
            "Name",
            vec![command(1, &"x".repeat(128)), command(1, &"y".repeat(128))]
        )));
        // More than 12 commands is over the C4 limit.
        let thirteen: Vec<MacroCommandInput> =
            (0..13).map(|_| command(1, "/a")).collect();
        assert!(!valid_macro_request(&macro_req(0, "Name", thirteen)));
        // UTF-16 length vs byte length: 6 astral-plane characters are 12 UTF-16 units.
        assert!(valid_macro_request(&macro_req(0, &"😀".repeat(6), vec![])));
        assert!(!valid_macro_request(&macro_req(0, &"😀".repeat(7), vec![])));
    }

    #[test]
    fn next_macro_id_uses_1000_floor_and_rejects_overflow() {
        assert_eq!(next_macro_id(&[]), Some(1000));
        assert_eq!(next_macro_id(&[record(5)]), Some(1000));
        assert_eq!(next_macro_id(&[record(999)]), Some(1000));
        assert_eq!(next_macro_id(&[record(1000)]), Some(1001));
        assert_eq!(next_macro_id(&[record(1000), record(2000)]), Some(2001));
        assert_eq!(next_macro_id(&[record(i32::MAX - 1)]), Some(i32::MAX));
        assert_eq!(next_macro_id(&[record(i32::MAX)]), None);
    }

    #[test]
    fn macro_list_batches_use_consistent_revision_and_count() {
        let empty = build_macro_list_packets(1, &[]);
        assert_eq!(empty.len(), 1);
        let mut er = PacketReader::new(&empty[0]);
        assert_eq!(er.opcode(), Some(0xe7));
        assert_eq!(er.read_d().unwrap(), 1);
        assert_eq!(er.read_c().unwrap(), 0);
        assert_eq!(er.read_c().unwrap(), 0);
        assert_eq!(er.read_c().unwrap(), 0);

        let two = build_macro_list_packets(4, &[record(1000), record(1001)]);
        assert_eq!(two.len(), 2);
        for (index, pkt) in two.iter().enumerate() {
            let mut r = PacketReader::new(pkt);
            assert_eq!(r.opcode(), Some(0xe7));
            assert_eq!(r.read_d().unwrap(), 4);
            assert_eq!(r.read_c().unwrap(), 0);
            assert_eq!(r.read_c().unwrap(), 2);
            assert_eq!(r.read_c().unwrap(), 1);
            assert_eq!(r.read_d().unwrap(), 1000 + index as i32);
        }
        // Negative control: a different revision changes the header bytes.
        let other = build_macro_list_packets(5, &[record(1000), record(1001)]);
        assert_ne!(two[0][1..5], other[0][1..5]);
    }
}
