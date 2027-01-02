//! BotImprovementPolicy.weaponAbilityGain on actual pre/post stat profiles.
//! Normal quest progress has competing 32% growth and 10% break outcomes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Profile {
    pub attack: f64,
    pub speed: f64,
    pub physical_defence: f64,
    pub magic_defence: f64,
    pub hp: f64,
    pub critical: f64,
}
pub fn gain_between(before: Profile, after: Profile) -> (f64, f64) {
    let attack = (after.attack * after.speed / (before.attack * before.speed).max(1.) - 1.).max(0.);
    let defence = (1. - before.physical_defence / after.physical_defence.max(1.))
        .max(1. - before.magic_defence / after.magic_defence.max(1.))
        .max(1. - before.hp / after.hp.max(1.))
        .max(0.);
    (attack, defence)
}
pub fn ability_gain(before: Profile, after: Profile, caster: bool) -> f64 {
    let (attack, defence) = gain_between(before, after);
    let critical = if caster {
        0.
    } else {
        ((1000. + after.critical) / (1000. + before.critical) - 1.).max(0.)
    };
    attack + defence + critical
}
pub fn score(gain: f64, held: u8, goal: u8) -> Option<f64> {
    if !gain.is_finite() || gain <= 0. || !(5..=10).contains(&goal) || held > goal {
        return None;
    }
    Some(gain / (0.42_f64 / 0.32).powi(i32::from(goal - held)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uses_largest_defensive_change_and_physical_critical_only() {
        let a = Profile {
            attack: 150.,
            speed: 500.,
            physical_defence: 60.,
            magic_defence: 50.,
            hp: 2000.,
            critical: 100.,
        };
        let b = Profile {
            attack: 165.,
            speed: 550.,
            physical_defence: 100.,
            magic_defence: 60.,
            hp: 2100.,
            critical: 210.,
        };
        assert!((ability_gain(a, b, true) - 0.61).abs() < 1e-10);
        assert!((ability_gain(a, b, false) - 0.71).abs() < 1e-10);
        assert_eq!(ability_gain(b, a, false), 0.);
        assert_eq!(score(0., 5, 5), None);
        assert_eq!(score(1., 10, 5), None);
        assert_eq!(score(1., 10, 11), None);
        assert_eq!(score(1., 6, 6), Some(1.));
        assert!(score(1., 1, 5) > score(1., 1, 8));
    }
}
