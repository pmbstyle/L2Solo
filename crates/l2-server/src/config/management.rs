//! Strategy, goal and title management belong to [ClanSimulation].
//! A local chat endpoint does not by itself opt a clan into title changes.
use super::{BTreeMap, ConfigError, get_opt, parse_bool, parse_u64};
use l2_clan_core::contracts_config;
#[derive(Debug, Clone, PartialEq)]
pub struct Management {
    pub enabled: bool,
    pub model_goals: bool,
    pub model_titles: bool,
    pub min_hold_ms: i64,
    pub stall_ms: i64,
    pub retry_ms: i64,
    pub review_ms: i64,
    pub equipment_review_ms: i64,
    pub max_expected_kills: u32,
}
impl Default for Management {
    fn default() -> Self {
        let cfg = contracts_config::ClanSimulationConfig::default();
        Self {
            enabled: cfg.strategic_management_enabled,
            model_goals: cfg.llm_goal_management_enabled,
            model_titles: cfg.llm_title_management_enabled,
            min_hold_ms: cfg.strategy_min_hold_ms as i64,
            stall_ms: cfg.strategy_stall_ms as i64,
            retry_ms: cfg.strategy_retry_ms as i64,
            review_ms: cfg.goal_review_ms as i64,
            equipment_review_ms: cfg.equipment_review_ms as i64,
            max_expected_kills: cfg.equipment_max_expected_kills as u32,
        }
    }
}
const SECTION: &str = "ClanSimulation";
impl Management {
    pub(super) fn parse(
        ini: &BTreeMap<String, BTreeMap<String, String>>,
    ) -> Result<Self, ConfigError> {
        let mut cfg = Self::default();
        cfg.merge(|k| get_opt(ini, SECTION, k).map(str::to_owned))?;
        Ok(cfg)
    }
    pub(super) fn apply_env(
        &mut self,
        read: impl Fn(&str) -> Option<String>,
    ) -> Result<(), ConfigError> {
        self.merge(|key| {
            contracts_config::ENV_BINDINGS
                .iter()
                .find(|(k, _)| *k == key)
                .and_then(|(_, name)| read(name))
                .filter(|v| !v.is_empty())
        })
    }
    fn merge(&mut self, get: impl Fn(&str) -> Option<String>) -> Result<(), ConfigError> {
        for (k, target) in [
            ("strategicManagementEnabled", &mut self.enabled),
            ("llmGoalManagementEnabled", &mut self.model_goals),
            ("llmTitleManagementEnabled", &mut self.model_titles),
        ] {
            if let Some(v) = get(k) {
                *target = parse_bool(SECTION, k, &v)?;
            }
        }
        for (k, target) in [
            ("strategyMinHoldMs", &mut self.min_hold_ms),
            ("strategyStallMs", &mut self.stall_ms),
            ("strategyRetryMs", &mut self.retry_ms),
            ("goalReviewMs", &mut self.review_ms),
            ("equipmentReviewMs", &mut self.equipment_review_ms),
        ] {
            if let Some(v) = get(k) {
                *target = parse_u64(SECTION, k, &v)?.min(i64::MAX as u64) as i64;
            }
        }
        if let Some(v) = get("equipmentMaxExpectedKills") {
            self.max_expected_kills =
                super::parse_u32(SECTION, "equipmentMaxExpectedKills", &v)?.max(1);
        }
        self.min_hold_ms = self.min_hold_ms.max(60000);
        self.stall_ms = self.stall_ms.max(self.min_hold_ms);
        self.retry_ms = self.retry_ms.max(60000);
        self.review_ms = self.review_ms.max(1000);
        self.equipment_review_ms = self.equipment_review_ms.max(self.review_ms);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_of_chat_enable_and_normalized_with_js_bounds() {
        let ini = crate::config::parse_ini(
            "[BotPopulation]\nllmTitleManagementEnabled=true\n[ClanSimulation]\nllmGoalManagementEnabled=false\nstrategyRetryMs=1\nstrategyStallMs=10\nstrategyMinHoldMs=70000",
        );
        let mut m = Management::parse(&ini).unwrap();
        assert!(m.enabled);
        assert!(!m.model_goals);
        assert!(!m.model_titles);
        assert_eq!(m.retry_ms, 60000);
        assert_eq!(m.stall_ms, 70000);
        m.apply_env(|k| (k == "CLAN_SIMULATION_LLM_TITLES_ENABLED").then(|| "yes".into()))
            .unwrap();
        assert!(m.model_titles);
        assert!(!m.model_goals);
    }
}
