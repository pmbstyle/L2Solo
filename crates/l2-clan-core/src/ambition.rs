//! Q503 rewards for a confirmed kill. World code validates the owner,
//! proximity, attempt and party first. Only owned quest encounters can
//! supply Blitz eggs and keys. Rates are independent of ordinary drops.
use crate::clan_rules_ext::AMBITION_KEYS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encounter {
    Field,
    Fritz,
    Lutz,
    Keymaster,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Item(u32),
    Keymaster,
    Coffer,
}

/// Matching ClanAmbitionRepository.hunt. A corpse's guaranteed awards are a
/// separate, single-use dialogue. Each of the two ambushers adds one egg.
pub fn kill(
    cond: u32,
    npc: u32,
    encounter: Encounter,
    roll: f64,
    material: f64,
    recipe: bool,
    count: impl Fn(u32) -> i64,
) -> Option<Outcome> {
    use Encounter::{Field, Fritz, Lutz};
    use Outcome::Item;
    if !(0.0..1.0).contains(&roll) || !(0.0..1.0).contains(&material) {
        return None;
    }
    match (cond, npc, encounter) {
        (2, 5178, Fritz | Lutz) if count(3840) < 10 => Some(Item(3840)),
        (2, 137, Field) if roll < 0.20 && count(3841) < 10 => Some(Item(3841)),
        (2, 243, Field) if roll < 0.15 && count(3842) < 10 => Some(Item(3842)),
        (5, 654 | 656, Field) if roll < if npc == 654 { 0.25 } else { 0.35 } => {
            let id = if material < 1. / 3. {
                3846
            } else if material < 2. / 3. {
                3844
            } else if recipe {
                3845
            } else {
                return None;
            };
            (count(id) < if id == 3845 { 40 } else { 10 }).then_some(Item(id))
        }
        (10, 668, Field) if count(3847) < i64::from(AMBITION_KEYS) && roll < 0.15 => {
            Some(Outcome::Keymaster)
        }
        (10, 5179, Encounter::Keymaster)
            if count(3847) < i64::from(AMBITION_KEYS) && roll < 0.8 =>
        {
            Some(Item(3847))
        }
        (10, 5181, Field) if count(3847) >= i64::from(AMBITION_KEYS) => Some(Outcome::Coffer),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Encounter::{Field, Fritz, Lutz};
    use Outcome::{Coffer, Item};

    #[test]
    fn wrong_encounter_stage_or_completed_objective_gives_nothing() {
        for (npc, encounter, p, egg) in [
            (137, Field, 0.2, 3841),
            (243, Field, 0.15, 3842),
            (5178, Fritz, 1., 3840),
            (5178, Lutz, 1., 3840),
        ] {
            assert_eq!(
                kill(2, npc, encounter, p - 0.0001, 0., false, |_| 9),
                Some(Item(egg))
            );
            assert_eq!(kill(2, npc, encounter, p, 0., false, |_| 0), None);
            assert_eq!(kill(2, npc, encounter, 0., 0., false, |_| 10), None);
            assert_eq!(kill(3, npc, encounter, 0., 0., false, |_| 0), None);
        }
        assert_eq!(kill(2, 5178, Field, 0., 0., false, |_| 0), None);
        assert_eq!(kill(10, 5179, Field, 0., 0., false, |_| 0), None);
    }

    #[test]
    fn independent_research_roll_and_recipe_gate() {
        for (npc, p) in [(654, 0.25), (656, 0.35)] {
            let f = |r, m, recipe, n| kill(5, npc, Field, r, m, recipe, |_| n);
            assert_eq!(f(p, 0., true, 0), None);
            assert_eq!(f(p - 0.001, 0., false, 9), Some(Item(3846)));
            assert_eq!(f(0., 1. / 3., false, 9), Some(Item(3844)));
            assert_eq!(f(0., 2. / 3., false, 0), None);
            assert_eq!(f(0., 2. / 3., true, 39), Some(Item(3845)));
            assert_eq!(f(0., 0.92, true, 40), None);
            assert_eq!(f(0., 0., true, 10), None);
        }
    }

    #[test]
    fn six_keys_then_the_keeper_and_no_more_keys() {
        let f = |npc, kind, p, keys| {
            kill(10, npc, kind, p, 0., false, |id| {
                if id == 3847 { keys } else { 0 }
            })
        };
        assert_eq!(f(668, Field, 0.149, 5), Some(Outcome::Keymaster));
        assert_eq!(f(668, Field, 0.15, 5), None);
        assert_eq!(f(5179, Encounter::Keymaster, 0.799, 5), Some(Item(3847)));
        assert_eq!(f(5179, Encounter::Keymaster, 0.80, 5), None);
        assert_eq!(f(5181, Field, 0., 5), None);
        assert_eq!(f(5181, Field, 0.999, 6), Some(Coffer));
        assert_eq!(f(5179, Encounter::Keymaster, 0., 6), None);
        assert_eq!(f(668, Field, 0., 6), None);
    }
}
