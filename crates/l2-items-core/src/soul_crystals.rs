//! C4 quest 350. Eligibility is checked before drawing. Neither the reward
//! multiplier nor a second roll affects a single soul absorption.
pub const QUEST: i32 = 350;
pub const ABSORB: u32 = 2096;
pub const MAGISTERS: [u32; 3] = [7115, 7194, 7856];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Red,
    Green,
    Blue,
}
impl Color {
    pub fn starter(self) -> u32 {
        match self {
            Self::Red => 4629,
            Self::Green => 4640,
            Self::Blue => 4651,
        }
    }
    pub fn broken(self) -> u32 {
        match self {
            Self::Red => 4662,
            Self::Green => 4663,
            Self::Blue => 4664,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crystal {
    pub color: Color,
    pub stage: u8,
    pub next: Option<u32>,
}
impl Crystal {
    pub fn fits(self, goal: Self) -> bool {
        self.color == goal.color && self.stage <= goal.stage
    }
    pub fn advances(self, goal: Self) -> bool {
        self.fits(goal) && self.stage < goal.stage
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recipient {
    LastHit,
    FullParty,
    OneRandom,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub npc: u32,
    pub cap: u8,
    pub recipients: Recipient,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Refused,
    Failed,
    Advanced(u32),
    Broken(u32),
}
impl Source {
    pub fn boss(self) -> bool {
        self.cap > 10
    }
    pub fn admits(self, stage: u8) -> bool {
        let floor = match self.cap {
            1..=10 => 0,
            11..=12 => 10,
            13 => 12,
            _ => return false,
        };
        (floor..self.cap).contains(&stage)
    }
    pub fn can_mark(self, stage: u8, hp: f64, max_hp: f64) -> bool {
        !self.boss() && self.admits(stage) && max_hp.is_finite() && hp > 0. && hp <= max_hp * 0.5
    }
    pub fn outcome(self, held: Crystal, roll: f64) -> Outcome {
        let Some(next) = held.next else {
            return Outcome::Refused;
        };
        if !self.admits(held.stage) || !(0.0..1.0).contains(&roll) {
            return Outcome::Refused;
        }
        let guaranteed = self.boss()
            && self.recipients == Recipient::FullParty
            && !matches!(self.npc, 10319 | 10338);
        if guaranteed || roll < if self.boss() { 0.70 } else { 0.32 } {
            Outcome::Advanced(next)
        } else if !self.boss() && roll >= 0.90 {
            Outcome::Broken(held.color.broken())
        } else {
            Outcome::Failed
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn at(stage: u8) -> Crystal {
        Crystal {
            color: Color::Blue,
            stage,
            next: Some(99),
        }
    }
    #[test]
    fn normal_sources_have_one_unscaled_roll_and_a_half_hp_gate() {
        let normal = Source {
            npc: 583,
            cap: 2,
            recipients: Recipient::LastHit,
        };
        assert!(normal.can_mark(1, 10., 20.));
        assert!(!normal.can_mark(1, 10.1, 20.));
        assert!(!normal.can_mark(1, 0., 20.));
        assert!(!normal.can_mark(2, 1., 20.));
        let mut counts = [0; 3];
        for i in 0..10000 {
            let v = normal.outcome(at(1), i as f64 / 10000.);
            counts[match v {
                Outcome::Advanced(99) => 0,
                Outcome::Broken(4664) => 1,
                Outcome::Failed => 2,
                _ => panic!(),
            }] += 1;
        }
        assert_eq!(counts, [3200, 1000, 5800]);
        assert_eq!(normal.outcome(at(2), 0.), Outcome::Refused);
        assert_eq!(normal.outcome(at(1), f64::NAN), Outcome::Refused);
        assert!(!at(1).advances(Crystal {
            color: Color::Green,
            ..at(2)
        }));
    }
    #[test]
    fn full_party_raid_exceptions_and_stage_floors() {
        let mut raid = Source {
            npc: 10283,
            cap: 12,
            recipients: Recipient::FullParty,
        };
        assert_eq!(raid.outcome(at(9), 0.), Outcome::Refused);
        assert_eq!(raid.outcome(at(10), 0.99), Outcome::Advanced(99));
        assert_eq!(raid.outcome(at(11), 0.99), Outcome::Advanced(99));
        assert_eq!(raid.outcome(at(12), 0.), Outcome::Refused);
        raid.cap = 13;
        for npc in [10319, 10338] {
            raid.npc = npc;
            assert_eq!(raid.outcome(at(11), 0.), Outcome::Refused);
            assert_eq!(raid.outcome(at(12), 0.7), Outcome::Failed);
            assert_eq!(raid.outcome(at(12), 0.6999), Outcome::Advanced(99));
            assert_eq!(raid.outcome(at(13), 0.), Outcome::Refused);
        }
    }
}
