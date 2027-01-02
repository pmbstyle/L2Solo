//! Proof of Clan Alliance for a player-led clan. The clock, random rolls,
//! actor and confirmed kills come from the world. Item changes are applied
//! in the same transaction as the journal. A bot-led clan uses a separate
//! timed trial, never this record.
use crate::clan_rules_ext::*;
mod transition;
pub use transition::Duty;
#[cfg(test)]
mod tests;

pub const QUEST_ID: i32 = 501;
pub const CHEST_MS: i64 = 60_000;
pub const RETRY_PRICE: i64 = 10_000;
pub const LOYALTY: u32 = 3837;
pub const BLOOD: u32 = 3835;
pub const RECIPE: u32 = 3872;
pub const VOUCHER: u32 = 3873;
pub const PROOF: u32 = 3874;
pub const POTION: u32 = 3889;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "lowercase")
)]
pub enum Kind {
    Player,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "lowercase")
)]
pub enum Stage {
    Started,
    Loyalty,
    Gathering,
    Cured,
    Completed,
    Failed,
}

impl Stage {
    pub fn condition(self) -> u8 {
        match self {
            Self::Started => 1,
            Self::Loyalty => 2,
            Self::Gathering => 3,
            Self::Cured => 4,
            Self::Completed | Self::Failed => 0,
        }
    }
    pub fn active(self) -> bool {
        self.condition() != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase", default)
)]
pub struct Courier {
    pub id: i64,
    pub item_id: u32,
    pub npc_id: u32,
    pub blood: bool,
    pub pledged: bool,
    pub loyalty_delivered: bool,
    pub herb: bool,
    pub delivered: bool,
    pub blood_delivered: bool,
}
impl Courier {
    pub fn done(&self) -> bool {
        self.delivered && (!self.blood || self.blood_delivered)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct Chests {
    pub token: String,
    pub deadline: i64,
    /// New trials record the one-based position of the chest. Old JS
    /// trials can also contain transient NPC object IDs.
    pub kills: Vec<u32>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub layout_seed: u32,
    pub bingo: u8,
    // Older JS snapshots used a 60% roll per kill.
    pub winning_types: Option<Vec<u32>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct Quest {
    pub kind: Kind,
    pub leader_id: i64,
    pub stage: Stage,
    pub started_at: i64,
    #[cfg_attr(feature = "serde", serde(default))]
    pub item_object_ids: Vec<i64>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub selection: [i64; 3],
    #[cfg_attr(feature = "serde", serde(default))]
    pub blood_id: i64,
    pub members: Vec<Courier>,
    pub poisoned_at: Option<i64>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub blood_obtained: bool,
    #[cfg_attr(feature = "serde", serde(default))]
    pub chest_attempts: u32,
    pub chests: Option<Chests>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub antidote_received: bool,
    #[cfg_attr(feature = "serde", serde(default))]
    pub antidote_used: bool,
}

impl Quest {
    pub fn new(leader_id: i64, now: i64) -> Self {
        Self {
            kind: Kind::Player,
            leader_id,
            stage: Stage::Started,
            started_at: now,
            item_object_ids: Vec::new(),
            selection: [0; 3],
            blood_id: 0,
            members: Vec::new(),
            poisoned_at: None,
            blood_obtained: false,
            chest_attempts: 0,
            chests: None,
            antidote_received: false,
            antidote_used: false,
        }
    }
    pub fn member(&self, actor: i64) -> Option<&Courier> {
        self.members.iter().find(|m| m.id == actor)
    }
    pub fn expired(&self, now: i64) -> bool {
        self.stage == Stage::Gathering
            && self
                .poisoned_at
                .is_none_or(|t| now >= t.saturating_add(i64::from(ALLIANCE_POISON_DURATION_MS)))
    }
    pub fn poisoned(&self, now: i64) -> bool {
        (self.stage == Stage::Gathering
            || self.stage == Stage::Cured && self.antidote_received && !self.antidote_used)
            && self
                .poisoned_at
                .is_some_and(|t| now < t.saturating_add(i64::from(ALLIANCE_POISON_DURATION_MS)))
    }
    pub fn roster_valid(&self) -> bool {
        self.leader_id > 0
            && (if self.stage == Stage::Started {
                self.members.is_empty()
            } else {
                self.members.len() == 3
                    && self.members.iter().filter(|m| m.blood).count() == 1
                    && self.members.iter().enumerate().all(|(i, m)| {
                        m.id > 0
                            && m.id != self.leader_id
                            && self.members[..i].iter().all(|q| q.id != m.id)
                            && m.item_id == ALLIANCE_HERBS[i].item_id
                            && m.npc_id == ALLIANCE_HERBS[i].npc_id
                    })
            })
    }
    pub fn all_pledged(&self) -> bool {
        self.members.len() == 3 && self.members.iter().all(|m| m.pledged)
    }
}

/// A client can select actions only at the appropriate NPC. Kills, death
/// and item use are separate internal inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action<'a> {
    Assign {
        slot: usize,
        id: i64,
    },
    ChooseBlood(i64),
    Ritual,
    Pledge,
    Deliver,
    Poison,
    Kill {
        npc: u32,
        roll: f64,
    },
    Chests {
        rolls: [f64; 5],
    },
    Chest {
        token: &'a str,
        object: u32,
        npc: u32,
        roll: f64,
    },
    Blood,
    Cure,
    Drink,
    Finish,
    Fail,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub owner: i64,
    pub id: u32,
    pub amount: i64,
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub items: Vec<Item>,
    pub sacrifice: bool,
    pub cleanup: bool,
    pub reward_sp: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Inactive,
    WrongStep,
    InvalidAssignment,
    SelectCourierFirst,
    ChooseThree,
    RitualIncomplete,
    Expired,
    NoDrop,
    WrongChest,
    MissingItems,
}
