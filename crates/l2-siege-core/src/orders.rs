//! PlayerSiege.execute without I/O. A group can be in one active order.
//! Validation runs against a fresh, authorized roster and objective list.
//! The caller persists the edit and any cross-castle releases together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Scope(pub u32);

fn number(s: &str) -> Option<u32> {
    if s.is_empty() || s.starts_with('0') || !s.as_bytes().iter().all(u8::is_ascii_digit) {
        return None;
    }
    s.parse().ok()
}
impl Scope {
    pub const MAIN: Self = Self(0);
    pub fn parse(key: &str) -> Option<Self> {
        if key == "main" {
            Some(Self::MAIN)
        } else {
            number(key.strip_prefix('p')?).map(Self)
        }
    }
    pub fn key(self) -> String {
        if self == Self::MAIN {
            "main".into()
        } else {
            format!("p{}", self.0)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Attack,
    Hold,
    Clear,
    Golem,
}
impl Kind {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "attack" => Self::Attack,
            "hold" => Self::Hold,
            "clear" => Self::Clear,
            "golem" => Self::Golem,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Attack => "attack",
            Self::Hold => "hold",
            Self::Clear => "clear",
            Self::Golem => "golem",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roster {
    pub group: Scope,
    pub bots: Vec<i64>,
    pub engineers: Vec<i64>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Objective<'a> {
    pub key: &'a str,
    pub done: bool,
    pub wall: bool,
    pub hold_only: bool,
    pub golem: bool,
    pub clear: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub id: u32,
    pub kind: Kind,
    pub target: String,
    pub groups: Vec<Scope>,
    pub engineer: Option<i64>,
    pub backup: Option<i64>,
}

impl Order {
    pub fn completed(&self, defending: bool, objective: Option<Objective<'_>>) -> bool {
        let Some(obj) = objective.filter(|o| o.key == self.target) else {
            return true;
        };
        if defending
            || self.kind == Kind::Hold
            || self.target == "camp"
            || self.target.starts_with("flag-")
            || self.target.starts_with("guards-")
        {
            return false;
        }
        if self.kind == Kind::Clear {
            !obj.clear
        } else {
            obj.done
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    pub leader: i64,
    pub defending: bool,
    pub sequence: u32,
    pub active: Vec<Order>,
    /// Imported JS plans can leave a duplicate claim while its party is absent.
    pub pending_releases: Vec<Scope>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub assigned: Option<Scope>,
    pub message: &'static str,
}

const SELECT: &str = "Select a party with bots, an order and an objective.";
const ENGINEER: &str = "Choose an eligible engineer in this party and a supported gate or wall.";
const REINFORCE: &str = "Select an active order and a party with bots.";

impl Plan {
    pub fn assigned(&self, group: Scope) -> Option<&Order> {
        self.active.iter().find(|o| o.groups.contains(&group))
    }
    pub fn release(&mut self, group: Scope) {
        self.pending_releases.retain(|&g| g != group);
        for order in &mut self.active {
            order.groups.retain(|&k| k != group)
        }
        self.active.retain(|o| !o.groups.is_empty());
    }
    pub fn apply(
        &mut self,
        args: &[&str],
        roster: &[Roster],
        target: Option<Objective<'_>>,
    ) -> Result<Change, &'static str> {
        let group = |key: &str| {
            let scope = Scope::parse(key)?;
            roster.iter().find(|g| g.group == scope)
        };
        let with_bots = |key: &str| group(key).filter(|p| !p.bots.is_empty());
        let (assigned, message) = match args {
            ["now", verb, key, scope, crew @ ..] => {
                let kind = Kind::parse(verb).ok_or(SELECT)?;
                let target = target.filter(|t| t.key == *key).ok_or(SELECT)?;
                let party = with_bots(scope).ok_or(SELECT)?;
                let group = party.group;
                if self.defending && !matches!(kind, Kind::Attack | Kind::Hold) {
                    return Err("Choose a defense or counterattack order.");
                }
                if kind == Kind::Attack && (target.key == "camp" || target.wall || target.hold_only)
                {
                    return Err("This objective needs a different order.");
                }
                if kind == Kind::Clear && !target.clear {
                    return Err("Select an approach with surviving defenders.");
                }
                let (engineer, backup) = if kind == Kind::Golem {
                    if !target.golem
                        || !target.key.starts_with("door-")
                        || crew.is_empty()
                        || crew.len() > 2
                    {
                        return Err(ENGINEER);
                    }
                    let engineer = |s: &str| {
                        number(s)
                            .map(i64::from)
                            .filter(|i| party.bots.contains(i) && party.engineers.contains(i))
                            .ok_or(ENGINEER)
                    };
                    let a = engineer(crew[0])?;
                    let b = crew.get(1).map(|s| engineer(s)).transpose()?;
                    if Some(a) == b {
                        return Err(ENGINEER);
                    }
                    (Some(a), b)
                } else {
                    (None, None)
                };
                if target.done && !matches!(kind, Kind::Hold | Kind::Clear) {
                    return Err("This objective is already destroyed.");
                }
                if kind == Kind::Golem
                    && self.assigned(group).is_some_and(|o| {
                        o.kind == kind
                            && o.target == target.key
                            && o.engineer == engineer
                            && o.backup == backup
                    })
                {
                    return Err("Golem deployment is already assigned.");
                }
                let id = self
                    .sequence
                    .checked_add(1)
                    .ok_or("Siege order limit reached.")?;
                self.sequence = id;
                self.release(group);
                self.active.push(Order {
                    id,
                    kind,
                    target: target.key.into(),
                    groups: vec![group],
                    engineer,
                    backup,
                });
                (Some(group), "Order issued.")
            }
            ["reinforce", raw, key] => {
                let id = number(raw).ok_or(REINFORCE)?;
                let group = with_bots(key).ok_or(REINFORCE)?.group;
                let order = self.active.iter().find(|o| o.id == id).ok_or(REINFORCE)?;
                if order.groups.contains(&group) {
                    return Err("That party is already assigned.");
                }
                self.release(group);
                // release cannot remove the selected order, which did not own this group.
                if let Some(o) = self.active.iter_mut().find(|o| o.id == id) {
                    o.groups.push(group)
                }
                (Some(group), "Reinforcements assigned.")
            }
            ["release", scope] => {
                self.release(group(scope).ok_or("Select a party.")?.group);
                (None, "Party back on field duty.")
            }
            ["stop", raw] => {
                let id = number(raw);
                let before = self.active.len();
                self.active.retain(|o| Some(o.id) != id);
                if before == self.active.len() {
                    return Err("This order is no longer active.");
                }
                (None, "Order stopped.")
            }
            _ => return Err("Unknown siege order."),
        };
        Ok(Change { assigned, message })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn groups() -> [Roster; 3] {
        [
            Roster {
                group: Scope::MAIN,
                bots: vec![10, 11],
                engineers: vec![10, 11],
            },
            Roster {
                group: Scope(2),
                bots: vec![20],
                engineers: vec![],
            },
            Roster {
                group: Scope(3),
                bots: vec![30],
                engineers: vec![30],
            },
        ]
    }
    fn gate() -> Objective<'static> {
        Objective {
            key: "door-19210001",
            golem: true,
            clear: true,
            ..Default::default()
        }
    }
    #[test]
    fn commander_reinforces_and_can_reassign_just_one_of_the_two_parties() {
        let mut plan = Plan::default();
        let groups = groups();
        let gate = gate();
        plan.apply(&["now", "attack", gate.key, "p2"], &groups, Some(gate))
            .unwrap();
        plan.apply(&["now", "clear", gate.key, "p3"], &groups, Some(gate))
            .unwrap();
        plan.apply(&["reinforce", "1", "p3"], &groups, None)
            .unwrap();
        assert_eq!(plan.active.len(), 1);
        assert_eq!(plan.active[0].groups, [Scope(2), Scope(3)]);
        assert!(
            plan.apply(&["reinforce", "1", "p3"], &groups, None)
                .is_err()
        );
        plan.apply(&["now", "hold", gate.key, "p2"], &groups, Some(gate))
            .unwrap();
        assert_eq!(plan.assigned(Scope(2)).unwrap().id, 3);
        assert_eq!(plan.assigned(Scope(3)).unwrap().kind, Kind::Attack);
        let broken = Some(Objective { done: true, ..gate });
        assert!(!plan.assigned(Scope(2)).unwrap().completed(false, broken));
        assert!(plan.assigned(Scope(3)).unwrap().completed(false, broken));
        plan.apply(&["stop", "1"], &groups, None).unwrap();
        assert_eq!(plan.active.len(), 1);
        plan.apply(&["release", "p2"], &groups, None).unwrap();
        assert!(plan.active.is_empty());
    }
    #[test]
    fn only_a_trained_member_can_drive_and_validation_cannot_drop_an_existing_order() {
        let groups = groups();
        let gate = gate();
        let mut plan = Plan::default();
        let command = ["now", "golem", gate.key, "main", "10", "11"];
        plan.apply(&command, &groups, Some(gate)).unwrap();
        let saved = plan.clone();
        for args in [
            command.as_slice(),
            &["now", "golem", gate.key, "main", "10", "10"],
            &["now", "golem", gate.key, "main", "10", "30"],
            &["now", "golem", gate.key, "p2", "20"],
            &["now", "golem", gate.key, "main", "010"],
            &["now", "hold", gate.key, "p02"],
            &["now", "attack", "door-19210002", "main"],
            &["release", "p0"],
            &["stop", "+1"],
        ] {
            assert!(plan.apply(args, &groups, Some(gate)).is_err());
            assert_eq!(plan, saved);
        }
        plan.defending = true;
        assert!(plan.apply(&command, &groups, Some(gate)).is_err());
        assert!(
            plan.apply(&["now", "clear", gate.key, "main"], &groups, Some(gate))
                .is_err()
        );
        let post = Objective {
            hold_only: true,
            ..gate
        };
        assert!(
            plan.apply(&["now", "attack", gate.key, "main"], &groups, Some(post))
                .is_err()
        );
        plan.apply(&["now", "hold", gate.key, "main"], &groups, Some(post))
            .unwrap();
        assert!(!plan.active[0].completed(true, Some(post)));
        assert!(plan.active[0].completed(true, None));
    }
    #[test]
    fn clear_only_finishes_when_the_last_defender_leaves_and_walls_require_a_golem() {
        let mut plan = Plan::default();
        let groups = groups();
        let wall = Objective {
            wall: true,
            ..gate()
        };
        assert!(
            plan.apply(&["now", "attack", wall.key, "main"], &groups, Some(wall))
                .is_err()
        );
        plan.apply(&["now", "clear", wall.key, "main"], &groups, Some(wall))
            .unwrap();
        assert!(!plan.active[0].completed(false, Some(Objective { done: true, ..wall })));
        assert!(plan.active[0].completed(
            false,
            Some(Objective {
                clear: false,
                ..wall
            })
        ));
        let mut empty = groups;
        empty[0].bots.clear();
        assert!(
            plan.apply(&["now", "hold", wall.key, "main"], &empty, Some(wall))
                .is_err()
        );
    }
}
