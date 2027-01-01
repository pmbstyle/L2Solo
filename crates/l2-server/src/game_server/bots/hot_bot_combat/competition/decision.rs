//! A visible dispute uses the same policy as an abstract spot vote. Both
//! willingness rolls are keyed independently from the sequential decisions.
use l2_bot_travel_core::spot_contest::{
    self as policy, CompetitionOutcome, CompetitionUnitView, PersonaTraits, RelationAssess,
    RollPart::{Num, Str},
};

pub(super) struct Side {
    pub view: CompetitionUnitView,
    pub persona: PersonaTraits,
    pub feelings: RelationAssess,
    pub estimate: Option<f64>,
}

pub(super) fn choose(
    a: Side,
    b: Side,
    supply: usize,
    aggression: f64,
    key: &str,
) -> CompetitionOutcome {
    policy::decide_competition(
        (a.view.size + b.view.size) / supply.max(1) as f64,
        a.view,
        b.view,
        &a.persona,
        &b.persona,
        &a.feelings,
        &b.feelings,
        aggression,
        a.estimate,
        b.estimate,
        policy::tendency_stream(key),
        |index, chance| {
            policy::tendency_roll(&[Str(key), Str("can_win"), Num(index as f64)]) < chance
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use policy::{CompetitionAction::*, FeelingRaw, VisibleLook, VisibleSide};

    fn side(
        size: f64,
        health: f64,
        persona: PersonaTraits,
        [affinity, trust, hostility, fear]: [f64; 4],
    ) -> Side {
        let own = VisibleSide {
            people: size,
            strength: size,
            look: VisibleLook {
                weapon: 2,
                glow: 0,
                body: 2,
            },
        };
        Side {
            view: CompetitionUnitView {
                size,
                level: 44.,
                party_present: size > 1.,
                own,
                seen: VisibleSide {
                    strength: size * health,
                    ..own
                },
                karma: 0.,
                flagged: false,
            },
            persona,
            feelings: RelationAssess {
                ready: true,
                personal: Some(FeelingRaw {
                    affinity,
                    trust,
                    hostility,
                    fear,
                }),
                ..Default::default()
            },
            estimate: None,
        }
    }

    #[test]
    fn visible_competition_matches_seeded_js_including_both_sides_willingness() {
        type Row = (
            f64,
            f64,
            f64,
            usize,
            [f64; 4],
            String,
            Option<bool>,
            bool,
            Option<[bool; 2]>,
        );
        let rows: Vec<Row> = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/bot-competition.json"
        )))
        .unwrap();
        assert_eq!(rows.len(), 756);
        let person = PersonaTraits {
            assertiveness: 0.78,
            caution: 0.29,
            sociability: 0.75,
            ..Default::default()
        };
        let rival = PersonaTraits {
            empathy: 0.24,
            caution: 0.60,
            sociability: 0.82,
            ..Default::default()
        };
        for (n, (aggression, x, y, supply, mem, action, accepted, intent, willing)) in
            rows.into_iter().enumerate()
        {
            let key = format!("hot_competition:2000200:2000300:5301:{}", 1234567 + n);
            let d = choose(
                side(x, 0.75, person, mem),
                side(y, 0.5, rival, mem),
                supply,
                aggression,
                &key,
            );
            let act = match d.action {
                Coexist => "coexist",
                OfferParty => "offer_party",
                Avoid => "avoid",
                Contest => "contest",
                Yield => "yield",
            };
            assert_eq!(
                (act, d.accepted, d.pvp_intent, d.willing),
                (action.as_str(), accepted, intent, willing),
                "case {n}: {key}"
            );
        }
    }
}
