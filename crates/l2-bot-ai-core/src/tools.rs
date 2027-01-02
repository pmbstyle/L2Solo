//! Native action vocabulary and gates used by BotAgentTools and
//! BotToolRegistry. Eligibility is distinct from permission to execute:
//! a menu can be visible while only the current leader may use it.
use crate::pvp_clan_policy::{tool_is_pk_locked, tool_requires_fresh_world};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    General,
    Leader,
    Negotiation,
    Recruit,
}

macro_rules! actions {
    ($($variant:ident => $key:literal, $scope:ident;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Action { $($variant,)+ }
        impl Action {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];
            pub fn parse(key: &str) -> Option<Self> {
                Some(match key { $($key => Self::$variant,)+ _ => return None })
            }
            pub const fn key(self) -> &'static str {
                match self { $(Self::$variant => $key,)+ }
            }
            pub const fn scope(self) -> Scope {
                match self { $(Self::$variant => Scope::$scope,)+ }
            }
        }
    }
}
actions! {
    None => "none", General;
    Say => "say", General;
    FollowPlayer => "follow_player", General;
    RegroupParty => "regroup_party", Leader;
    StayParty => "stay_party", Leader;
    StayHere => "stay_here", General;
    Hunt => "hunt", General;
    Rest => "rest", General;
    Shop => "shop", General;
    FetchResources => "fetch_resources", Leader;
    MoveToSpot => "move_to_spot", General;
    BuffTarget => "buff_target", General;
    SetBuffPolicy => "set_buff_policy", Leader;
    HealTarget => "heal_target", General;
    SetPullPolicy => "set_pull_policy", Leader;
    StopPullingAndReturn => "stop_pulling_and_return", Leader;
    AssignPuller => "assign_puller", Leader;
    UnassignPuller => "unassign_puller", Leader;
    SetSkillPriority => "set_skill_priority", Leader;
    ClearSkillPriority => "clear_skill_priority", Leader;
    SetCombatStance => "set_combat_stance", Leader;
    ListSafeLoadouts => "list_safe_loadouts", Leader;
    EquipCandidate => "equip_candidate", Leader;
    OptimizeEquipment => "optimize_equipment", Leader;
    ListPartyCandidates => "list_party_candidates", General;
    RequestPlayerJoinParty => "request_player_join_party", Recruit;
    ProposeTrade => "propose_trade", Leader;
    GiveResources => "give_resources", Leader;
    OfferResources => "offer_resources", Leader;
    UpdateTradeOffer => "update_trade_offer", Leader;
    CancelTrade => "cancel_trade", Leader;
    QuoteItem => "quote_item", Negotiation;
    CounterOffer => "counter_offer", Negotiation;
    AcceptPrice => "accept_price", Negotiation;
    DeclinePrice => "decline_price", Negotiation;
    OpenNegotiatedTrade => "open_negotiated_trade", Negotiation;
}

impl Action {
    pub fn mutates(self) -> bool {
        !matches!(
            self,
            Self::None | Self::Say | Self::ListSafeLoadouts | Self::ListPartyCandidates
        )
    }

    pub fn needs_fresh_state(self) -> bool {
        tool_requires_fresh_world(self.key(), self.mutates())
    }
}

/// Derive from the actor and active sessions. None of these facts may
/// be supplied by the speaker or the model.
#[derive(Clone, Copy, Default, Debug)]
pub struct Actor<'a> {
    pub plan: &'a str,
    pub buffs: bool,
    pub heals: bool,
    pub companion: bool,
    pub background_party: bool,
    pub trading: bool,
    pub negotiating: bool,
    pub negotiable_store: bool,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Caller {
    pub online_player: bool,
    pub leader: bool,
    pub owns_negotiation: bool,
}

impl Actor<'_> {
    pub fn offers(self, action: Action) -> bool {
        use Action::*;
        if matches!(action, None | Say) {
            return true;
        }
        match self.plan {
            "merchant" => {
                return self.negotiable_store
                    && match action {
                        QuoteItem => !self.negotiating,
                        AcceptPrice => true,
                        CounterOffer | DeclinePrice => self.negotiating,
                        _ => false,
                    };
            }
            "getting_buffed" => return false,
            // The registry separately refuses policy changes for a PK.
            "pk_hunting" if !matches!(action, BuffTarget | HealTarget | SetBuffPolicy) => {
                return false;
            }
            _ => {}
        }
        if action.scope() == Scope::Leader && !self.companion {
            return false;
        }
        match action {
            Shop => !self.companion,
            RequestPlayerJoinParty => self.background_party,
            ProposeTrade | GiveResources => !self.trading,
            OfferResources | UpdateTradeOffer | CancelTrade => self.trading,
            BuffTarget => self.buffs,
            HealTarget => self.heals,
            QuoteItem => !self.negotiating,
            CounterOffer | AcceptPrice | DeclinePrice | OpenNegotiatedTrade => self.negotiating,
            _ => true,
        }
    }

    /// The caller consumes the turn once, including on failure. Revalidate
    /// costs, range and inventory with the concrete operation afterwards.
    pub fn authorize(
        self,
        action: Action,
        caller: Caller,
        fresh: bool,
        confidence: f64,
    ) -> Result<(), &'static str> {
        if tool_is_pk_locked(Some(self.plan), action.key()) {
            return Err("pk_hunting_autonomous");
        }
        if !self.offers(action) {
            return Err("tool_unavailable");
        }
        if !fresh && action.needs_fresh_state() {
            return Err("stale_world_state");
        }
        if action.mutates() && !(0.45..=1.).contains(&confidence) {
            return Err("low_confidence");
        }
        let permitted = match action.scope() {
            Scope::General => true,
            Scope::Recruit => caller.online_player && self.background_party,
            Scope::Leader => caller.online_player && self.companion && caller.leader,
            Scope::Negotiation => {
                caller.online_player
                    && (!self.negotiating || caller.owns_negotiation)
                    && if self.companion {
                        caller.leader
                    } else {
                        matches!(self.plan, "merchant" | "following")
                    }
            }
        };
        if permitted {
            Ok(())
        } else {
            Err("not_authorized")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_menu_is_not_authority_and_a_changed_listing_cannot_be_accepted() {
        let actor = Actor {
            plan: "merchant",
            negotiable_store: true,
            negotiating: true,
            ..Default::default()
        };
        let owner = Caller {
            online_player: true,
            owns_negotiation: true,
            ..Default::default()
        };
        let accept = Action::AcceptPrice;
        assert!(actor.offers(accept));
        assert_eq!(
            actor.authorize(accept, owner, false, 1.),
            Err("stale_world_state")
        );
        assert_eq!(
            actor.authorize(
                accept,
                Caller {
                    owns_negotiation: false,
                    ..owner
                },
                true,
                1.
            ),
            Err("not_authorized")
        );
        assert_eq!(
            actor.authorize(accept, owner, true, f64::NAN),
            Err("low_confidence")
        );
        assert_eq!(actor.authorize(accept, owner, true, 0.45), Ok(()));
        assert_eq!(Action::parse("dismiss"), Option::None);
        for a in Action::ALL {
            assert_eq!(Action::parse(a.key()), Some(*a));
        }
    }
}
