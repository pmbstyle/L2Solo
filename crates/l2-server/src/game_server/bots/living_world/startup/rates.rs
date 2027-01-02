//! JS ProgressionRates.profile in its original field order. Compare the
//! actual reward configuration, independent of wall-clock acceleration.
use super::*;
use crate::config::GeneralConfig;
use l2_bot_economy_core::decision_sections::CanonicalValue::{Number, Object, String as Text};
use l2_cold_world_core::rewards::progression_preset_multiplier;

fn profile(g: &GeneralConfig, p: RateProfile) -> String {
    let m = progression_preset_multiplier(&g.progression_preset);
    Object(vec![
        ("preset".into(), Text(format!("x{m}"))),
        ("multiplier".into(), Number(m)),
        ("exp".into(), Number(p.exp)),
        ("sp".into(), Number(p.sp)),
        ("adena".into(), Number(p.adena)),
        ("drop".into(), Number(p.drop)),
        ("epicDrop".into(), Number(p.epic_drop)),
        ("spoil".into(), Number(p.spoil)),
        ("questDrop".into(), Number(1.)),
        ("questReward".into(), Number(g.quest_reward_rate * m)),
        (
            "questAdena".into(),
            Number(g.resolved_quest_adena_rate() * m),
        ),
        ("questExp".into(), Number(g.resolved_quest_exp_rate() * m)),
        ("questSp".into(), Number(g.resolved_quest_sp_rate() * m)),
    ])
    .to_json_string()
}

pub(in crate::game_server::bots::living_world) fn wake_on_change(
    st: &mut WorldStore,
    g: &GeneralConfig,
    p: RateProfile,
) -> std::io::Result<usize> {
    let first = situations::FIRST;
    let mut mind = situations::Mind {
        woken: 0,
        waiting: 0,
        offer: 0,
    };
    mind.raise(
        situations::Context {
            member: false,
            craft: false,
            build: true,
            earning: true,
        },
        situations::Event::RateChanged,
        situations::Place::Open,
        0,
    );
    st.wake_changed_rates(&profile(g, p), first, mind.woken)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preset_and_independent_quest_and_epic_rates_are_part_of_the_same_boot_input() {
        let data: Value = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/bot-situations.json"
        ))
        .unwrap();
        for key in ["x1", "x10", "x50"] {
            let mut g = GeneralConfig::default();
            g.progression_preset = key.into();
            let before = profile(&g, reward_rate_profile(&g));
            assert_eq!(data["rates"][key], before);
            g.quest_adena_rate = Some(0.25);
            let changed = profile(&g, reward_rate_profile(&g));
            assert_ne!(before, changed);
            g.epic_drop_rate = 1.5;
            let applied: Value =
                serde_json::from_str(&profile(&g, reward_rate_profile(&g))).unwrap();
            assert_eq!(applied["epicDrop"], 1.5);
            assert_eq!(applied["questDrop"], 1);
        }
    }
}
