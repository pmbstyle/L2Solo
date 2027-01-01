//! PartyStay.decide / joins. A decision reads facts already known to
//! the world. The caller owns the transition at a safe party boundary.
//! A dead member awaits rescue. Karma alone never breaks a party.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bridge {
    Weapon,
    ClassArmor,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Bag {
    #[default]
    Free,
    Cleanup,
    Floor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    Bridge(Bridge),
    Outleveled,
    ObjectiveComplete,
    SoloSooner,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    #[default]
    Stay,
    Leave(Leave),
    Trip,
}

impl Decision {
    pub fn answer(self) -> &'static str {
        match self {
            Self::Stay => "stay",
            Self::Leave(_) => "leave",
            Self::Trip => "trip",
        }
    }
    pub fn reason(self) -> &'static str {
        match self {
            Self::Stay => "stay",
            Self::Trip => "bag_full",
            Self::Leave(Leave::Bridge(Bridge::Weapon)) => "weapon_bridge",
            Self::Leave(Leave::Bridge(Bridge::ClassArmor)) => "class_armor_bridge",
            Self::Leave(Leave::Outleveled) => "party_outleveled",
            Self::Leave(Leave::ObjectiveComplete) => "party_objective_complete",
            Self::Leave(Leave::SoloSooner) => "solo_sooner",
        }
    }
}

#[derive(Default, Debug, Clone, Copy)]
pub struct Facts {
    pub dead: bool,
    pub bridge: Option<Bridge>,
    pub outleveled: bool,
    /// This party still holds a joint objective, but the member no
    /// longer needs it. Recruited support does not set this flag.
    pub objective_complete: bool,
    pub bag: Bag,
    pub duty: bool,
}

impl Facts {
    /// Fetch earnings only when the immediate needs have been checked.
    pub fn decide(self, solo_sooner: impl FnOnce() -> bool) -> Decision {
        if self.dead {
            Decision::Stay
        } else if let Some(fix) = self.bridge {
            Decision::Leave(Leave::Bridge(fix))
        } else if self.outleveled {
            Decision::Leave(Leave::Outleveled)
        } else if self.objective_complete {
            Decision::Leave(Leave::ObjectiveComplete)
        } else if self.bag == Bag::Floor || (self.bag == Bag::Cleanup && !self.duty) {
            Decision::Trip
        } else if solo_sooner() {
            Decision::Leave(Leave::SoloSooner)
        } else {
            Decision::Stay
        }
    }

    pub fn joins(self) -> bool {
        Self {
            dead: self.dead,
            bridge: self.bridge,
            bag: self.bag,
            ..Self::default()
        }
        .decide(|| false)
            == Decision::Stay
    }
}

pub fn need_ended(held: Option<&str>, party: Option<&str>, needs_party: bool) -> bool {
    !needs_party && held.is_some() && held == party
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stay_read_is_ordered_and_never_checks_progress_after_a_decision() {
        let mut s = Facts {
            dead: true,
            bridge: Some(Bridge::Weapon),
            outleveled: true,
            objective_complete: true,
            bag: Bag::Floor,
            duty: true,
        };
        let no = || panic!("progress read before immediate needs");
        assert_eq!(s.decide(no), Decision::Stay);
        s.dead = false;
        assert_eq!(s.decide(no).reason(), "weapon_bridge");
        s.bridge = None;
        assert_eq!(s.decide(no).reason(), "party_outleveled");
        s.outleveled = false;
        assert_eq!(s.decide(no).reason(), "party_objective_complete");
        s.objective_complete = false;
        assert_eq!(s.decide(no), Decision::Trip);
        s.bag = Bag::Cleanup;
        assert_eq!(s.decide(|| false), Decision::Stay);
        assert_eq!(s.decide(|| true), Decision::Leave(Leave::SoloSooner));
        assert!(!s.joins());
        assert!(
            !Facts {
                bridge: Some(Bridge::ClassArmor),
                bag: Bag::Free,
                ..s
            }
            .joins()
        );
        assert!(Facts::default().joins());
    }
}
