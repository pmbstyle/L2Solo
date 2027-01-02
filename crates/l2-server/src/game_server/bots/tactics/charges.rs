//! Sonic and force charges use the same C4 lifetime. A visible owner
//! stores an absolute expiry. A cold owner stores time left in the window.
use crate::game_server::skill_requirements::charge_damage_multiplier;
use l2_skills_core::{
    lifecycle::{CHARGE_EXPIRY_MS, next_charge_add, next_charge_consume},
    skill_rules::SkillSemantic,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(in crate::game_server::bots) struct Stack {
    until: u64,
    count: u8,
}
impl Stack {
    #[inline]
    pub fn current(self, now: u64) -> u8 {
        if now < self.until {
            self.count.min(7)
        } else {
            0
        }
    }
    pub fn empty(&self) -> bool {
        self.count == 0
    }

    pub fn restore(value: Option<&serde_json::Value>, now: u64, rewind: u64) -> Self {
        let Some(s) = value.and_then(|v| serde_json::from_value::<Self>(v.clone()).ok()) else {
            return Self::default();
        };
        s.remaining(now.saturating_add(rewind)).absolute(now)
    }

    pub fn remaining(self, elapsed: u64) -> Self {
        let count = self.current(elapsed);
        if count == 0 {
            Self::default()
        } else {
            Self {
                count,
                until: self.until.saturating_sub(elapsed).min(CHARGE_EXPIRY_MS),
            }
        }
    }
    pub fn absolute(self, base: u64) -> Self {
        if self.empty() {
            return Self::default();
        }
        let mut s = self.remaining(0);
        s.until = base.saturating_add(s.until);
        s
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(in crate::game_server::bots) struct Flow {
    pub need: u8,
    pub gain: u8,
    pub cap: u8,
    pub focus: bool,
}
impl Flow {
    pub(super) fn from_rule(s: &SkillSemantic, power: f64) -> Self {
        let focus = s.skill_type == "charge";
        Self {
            need: s
                .requires
                .and_then(|r| r.charges)
                .unwrap_or(0)
                .clamp(0, 255) as u8,
            gain: if focus {
                1
            } else {
                s.charge_on_use.unwrap_or(0.) as u8
            },
            cap: s.max_charges.unwrap_or(power).clamp(0., 7.) as u8,
            focus,
        }
    }

    #[inline]
    pub fn factor(self, current: u8) -> f64 {
        if self.need == 0 {
            1.
        } else {
            charge_damage_multiplier(current.into())
        }
    }

    /// Resolve only once, on release. Damage uses the number of charges
    /// *before* consumption. Gaining another charge does not extend a stack.
    #[inline]
    pub fn resolve(self, stack: &mut Stack, now: u64) -> Option<f64> {
        if self.need == 0 && self.gain == 0 {
            return Some(1.);
        }
        let previous = stack.current(now);
        let (ok, after) = next_charge_consume(previous.into(), self.need.into());
        if !ok {
            return None;
        }
        let count = if self.gain > 0 && self.cap > 0 {
            next_charge_add(after, self.gain.into(), self.cap.into()).max(after)
        } else {
            after
        } as u8;
        if count == 0 {
            stack.until = 0;
        } else if previous == 0 {
            stack.until = now.saturating_add(CHARGE_EXPIRY_MS);
        }
        stack.count = count;
        Some(self.factor(previous))
    }
}

#[inline]
pub(in crate::game_server::bots) fn scale(damage: f64, factor: f64) -> f64 {
    if factor == 1. {
        damage
    } else {
        (damage * factor).round()
    }
}

#[cfg(test)]
mod tests;
