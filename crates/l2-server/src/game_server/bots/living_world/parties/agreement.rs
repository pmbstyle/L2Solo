//! Loot terms live with the participants. Only the payer owns the fee.
//! Linked snapshots commit a new wallet balance and its receipt together.
use super::*;
use l2_bot_party_core::party_rules as policy;
use serde::{Deserialize, Serialize};

mod clan;
mod help;
pub(super) use clan::Assignment;
pub(in crate::game_server::bots::living_world) use clan::Mission;
pub(in crate::game_server::bots::living_world) mod loot;
mod need;
use help::Help;
pub(super) use help::offer;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(in crate::game_server::bots::living_world) enum Mode {
    Need,
    Random,
    Turn,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::game_server::bots) struct Agreement {
    party_id: String,
    mode: Mode,
    cursor: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    help: Option<Box<Help>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    equipment: Option<Box<Assignment>>,
}

impl Agreement {
    pub(in crate::game_server::bots::living_world) fn saved(&self, b: &BotState) -> bool {
        b.party_id.as_deref() == Some(self.party_id.as_str()) || self.funded()
    }
    fn funded(&self) -> bool {
        self.help.as_deref().is_some_and(|h| h.remaining > 0)
    }
}

impl BotState {
    pub(in crate::game_server::bots::living_world) fn has_escrow(&self) -> bool {
        self.agreement.as_deref().is_some_and(Agreement::funded)
    }
    fn terms(&self) -> Option<&Agreement> {
        self.agreement
            .as_deref()
            .filter(|p| self.party_id.as_ref() == Some(&p.party_id))
    }
}

/// Use the leader's persona once, not once per member or per drop.
pub(super) fn propose(l: &LivingWorld, ids: &[i64], id: &str) -> Mode {
    let leader = &l.bots[l.by_id[&ids[0]]];
    let persona = leader.persona.map(|p| p.traits);
    let roll = l2_bot_ai_core::spot_routing::tendency_roll_parts(&[Some("agreement"), Some(id)]);
    let terms = policy::agree_propose(
        persona.map_or(0.5, |p| p.empathy),
        persona.map_or(0.5, |p| p.commitment),
        roll,
        0.,
        leader.id as f64,
        ids.iter().map(|id| *id as f64).collect(),
        None,
    );
    match terms.mode.as_str() {
        "turn" => Mode::Turn,
        "random" => Mode::Random,
        _ => Mode::Need,
    }
}

pub(super) fn bind(b: &mut BotState, id: &str, mode: Mode, help: Option<Box<Help>>) {
    debug_assert!(!b.has_escrow());
    if let Some(h) = &help {
        b.adena -= h.fee;
    }
    b.agreement = Some(Box::new(Agreement {
        party_id: id.into(),
        mode,
        cursor: 0,
        help,
        equipment: None,
    }));
}

/// Hot recruitment retains the existing party's terms and turn without
/// duplicating any receipt held by the leader.
pub(super) fn joining(leader: &BotState) -> Option<Box<Agreement>> {
    let a = leader.terms()?;
    Some(Box::new(Agreement {
        party_id: a.party_id.clone(),
        mode: a.mode,
        cursor: a.cursor,
        help: None,
        equipment: None,
    }))
}
