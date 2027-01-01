//! An enemy target can name the center of an explosion, a direction, or
//! just the enemy that justifies a self-centered cast. A radius alone
//! does not imply area damage (e.g. Freezing Strike).
use l2_skills_core::skill_rules::SkillSemantic;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::game_server::bots) enum Area {
    Target(f64),
    Front(f64),
    Aura(f64),
}

impl Area {
    pub(super) fn compile(rule: &SkillSemantic) -> Option<Self> {
        let r = rule.radius;
        if !r.is_finite() || r <= 0. || rule.target != "enemy" {
            return None;
        }
        match rule.source_target.as_deref() {
            Some("area") => Some(Self::Target(r)),
            Some("front_area") => Some(Self::Front(r)),
            Some("aura") => Some(Self::Aura(r)),
            _ => None,
        }
    }
    pub fn radius(self) -> f64 {
        match self {
            Self::Target(r) | Self::Front(r) | Self::Aura(r) => r,
        }
    }
    pub fn centered_on_caster(self) -> bool {
        !matches!(self, Self::Target(_))
    }
}
