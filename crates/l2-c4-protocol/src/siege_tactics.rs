//! C4 SiegeTactics V1 is tab-delimited text carried by NpcHtml(0).
//! A passage number links the leaves of a gate. The low six bits are
//! independent state hints; authority stays in the game server.
use crate::party_hub::field;
use std::fmt::Write;

pub const PREFIX: &str = "L2SOLO_SIEGE_TACTICS_V1\n";
pub const DONE: u32 = 1;
pub const WALL: u32 = 2;
pub const GOLEM: u32 = 4;
pub const CLEAR: u32 = 8;
pub const HOLD_ONLY: u32 = 16;
pub const PASSAGE_OPEN: u32 = 32;
pub const PASSAGE_SHIFT: u32 = 6;
const CAPACITY: usize = 8192;

#[derive(Default, Debug)]
pub struct Member {
    pub id: i64,
    pub name: String,
    pub at: (i32, i32, i32),
    pub alive: bool,
    pub engineer: bool,
    pub action: String,
}

#[derive(Default, Debug)]
pub struct Party {
    pub key: String,
    pub leader: String,
    pub excluded: Vec<String>,
    pub members: Vec<Member>,
}

#[derive(Default, Debug)]
pub struct Target {
    pub key: String,
    pub label: String,
    pub at: (i32, i32, i32),
    pub flags: u32,
}

#[derive(Default, Debug)]
pub struct Active {
    pub id: u32,
    pub kind: &'static str,
    pub target: String,
    pub groups: Vec<String>,
    pub engineer: Option<i64>,
    pub backup: Option<i64>,
}

#[derive(Default, Debug)]
pub struct Snapshot {
    pub revision: u32,
    pub id: u32,
    pub castle: String,
    pub active: bool,
    pub registered: bool,
    pub ready: bool,
    pub defending: bool,
    pub message: String,
    pub parties: Vec<Party>,
    pub targets: Vec<Target>,
    pub orders: Vec<Active>,
}

impl Snapshot {
    fn notice(&self) -> String {
        if !self.message.is_empty() {
            return field(&self.message, 96);
        }
        if let Some(party) = self.parties.iter().find(|g| {
            g.members
                .iter()
                .any(|m| m.action == "siege_waiting_for_ranged")
        }) {
            return field(
                &format!(
                    "{}'s party needs ranged support. Reinforce its clear order.",
                    party.leader
                ),
                96,
            );
        }
        if self.defending {
            "Castle defense: hold a post or choose a field objective to counterattack.".into()
        } else {
            String::new()
        }
    }

    pub fn encode(&self) -> String {
        let head = format!(
            "{PREFIX}state\t{}\t{}\t{}",
            self.revision,
            self.id,
            field(&self.castle, 24)
        );
        let mut out = format!(
            "{head}\t{}\t{}\t{}\t{}",
            self.active as u8,
            self.registered as u8,
            self.ready as u8,
            self.notice()
        );
        if !self.registered {
            return out;
        }
        for party in &self.parties {
            let key = field(&party.key, 16);
            let _ = write!(
                out,
                "\nparty\t{key}\t{}\t{}",
                field(&party.leader, 24),
                field(&party.excluded.join(", "), 80)
            );
            for m in &party.members {
                let (x, y, z) = m.at;
                let _ = write!(
                    out,
                    "\nmember\t{key}\t{}\t{}\t{x}\t{y}\t{z}\t{}\t{}\t{}",
                    m.id,
                    field(&m.name, 24),
                    m.alive as u8,
                    m.engineer as u8,
                    field(&m.action, 28)
                );
            }
        }
        for t in &self.targets {
            let (x, y, z) = t.at;
            let _ = write!(
                out,
                "\ntarget\t{}\t{}\t{x}\t{y}\t{z}\t{}",
                field(&t.key, 32),
                field(&t.label, 36),
                t.flags
            );
        }
        for o in &self.orders {
            let _ = write!(
                out,
                "\nactive\t{}\t{}\t{}\t{}\t{}\t{}",
                o.id,
                field(o.kind, 12),
                field(&o.target, 32),
                field(&o.groups.join(","), 128),
                o.engineer.unwrap_or(0),
                o.backup.unwrap_or(0)
            );
        }
        if out.encode_utf16().count() > CAPACITY {
            return format!("{head}\t0\t0\t0\tFormation exceeds the C4 window capacity.");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn js_tactics_protocol_v1_and_linked_leaves() {
        let model = Snapshot {
            revision: 17,
            id: 1,
            castle: "Gludio".into(),
            active: true,
            registered: true,
            ready: true,
            message: "Line 1\nLine 2".into(),
            parties: vec![Party {
                key: "main".into(),
                leader: "Слава".into(),
                excluded: vec!["Away".into(), "Trade".into()],
                members: vec![
                    Member {
                        id: 7,
                        name: "Слава".into(),
                        at: (-12, 30, 211),
                        alive: true,
                        ..Default::default()
                    },
                    Member {
                        id: 8,
                        name: "Smith".into(),
                        at: (33, 14, 80),
                        alive: true,
                        engineer: true,
                        action: "siege_golem_ready".into(),
                    },
                ],
            }],
            targets: vec![Target {
                key: "door-19210002".into(),
                label: "Outer gate · Side 2".into(),
                at: (42, 11, 6),
                flags: (1 << PASSAGE_SHIFT) | PASSAGE_OPEN | GOLEM | CLEAR,
            }],
            orders: vec![Active {
                id: 4,
                kind: "golem",
                target: "door-19210002".into(),
                groups: vec!["main".into(), "p2".into()],
                engineer: Some(8),
                backup: None,
            }],
            ..Default::default()
        };
        assert_eq!(
            model.encode(),
            concat!(
                "L2SOLO_SIEGE_TACTICS_V1\nstate\t17\t1\tGludio\t1\t1\t1\tLine 1 Line 2",
                "\nparty\tmain\tСлава\tAway, Trade\nmember\tmain\t7\tСлава\t-12\t30\t211\t1\t0\t",
                "\nmember\tmain\t8\tSmith\t33\t14\t80\t1\t1\tsiege_golem_ready",
                "\ntarget\tdoor-19210002\tOuter gate · Side 2\t42\t11\t6\t108",
                "\nactive\t4\tgolem\tdoor-19210002\tmain,p2\t8\t0"
            )
        );
    }
    #[test]
    fn stale_or_oversize_roster_cannot_partially_expose_orders() {
        let mut model = Snapshot {
            revision: 3,
            id: 7,
            castle: "Goddard".into(),
            ..Default::default()
        };
        model.parties.push(Party {
            key: "main".into(),
            leader: "Captain".into(),
            members: (1..=180)
                .map(|id| Member {
                    id,
                    action: "siege_waiting_for_ranged".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        assert!(!model.encode().contains("\nmember"));
        model.registered = true;
        assert_eq!(
            model.encode(),
            "L2SOLO_SIEGE_TACTICS_V1\nstate\t3\t7\tGoddard\t0\t0\t0\tFormation exceeds the C4 window capacity."
        );
        model.parties[0].members.truncate(1);
        assert!(
            model
                .encode()
                .contains("Captain's party needs ranged support.")
        );
    }
}
