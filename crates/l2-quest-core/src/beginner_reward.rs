//! C4 beginner-shot reward eligibility and receipt planning.
//!
//! Mirrors `GameServer/Quest/BeginnerReward`:
//! - Eligibility is decided once at character creation (`ELIGIBLE=1`, `NOT_ELIGIBLE=0`,
//!   legacy pre-migration characters `UNKNOWN=-1`).
//! - `policy` (`strict`, `grant`, `always`) governs `UNKNOWN` and override behavior.
//! - Mystic base classes receive `SPIRITSHOT` (`5790`), except Orc mystics when
//!   `orc_uses_soulshots` is true (`SOULSHOT` `5789`).

pub const SOULSHOT: i32 = 5789;
pub const SPIRITSHOT: i32 = 5790;

pub const ELIGIBLE: i32 = 1;
pub const NOT_ELIGIBLE: i32 = 0;
pub const UNKNOWN: i32 = -1;

pub const ORC_RACE: i32 = 3;

const MAGE_CLASS_IDS: &[i32] = &[
    10, 11, 12, 13, 14, 15, 16, 17, 25, 26, 27, 28, 29, 30, 38, 39, 40, 41, 42, 43, 49, 50, 51, 52,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewbiePolicy {
    Strict,
    Grant,
    Always,
}

impl NewbiePolicy {
    pub fn parse(raw: &str) -> Self {
        match raw.to_ascii_lowercase().as_str() {
            "grant" => Self::Grant,
            "always" => Self::Always,
            _ => Self::Strict,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Grant => "grant",
            Self::Always => "always",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeginnerRewardSpec {
    pub threshold: i32,
    pub soulshots: i32,
    pub spiritshots: i32,
    pub orc_uses_soulshots: bool,
    pub receipt_key: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeginnerGrant {
    pub item_id: i32,
    pub amount: i32,
    pub received: i32,
    pub voice: &'static str,
}

#[inline]
pub fn is_eligible(policy: NewbiePolicy, newbie_flag: i32) -> bool {
    if policy == NewbiePolicy::Always {
        return true;
    }
    if newbie_flag == ELIGIBLE {
        return true;
    }
    if newbie_flag == NOT_ELIGIBLE {
        return false;
    }
    policy == NewbiePolicy::Grant
}

#[inline]
pub fn is_mage(class_id: i32, race: i32, orc_uses_soulshots: bool) -> bool {
    if orc_uses_soulshots && race == ORC_RACE {
        return false;
    }
    MAGE_CLASS_IDS.binary_search(&class_id).is_ok()
}

pub fn plan(
    policy: NewbiePolicy,
    newbie_flag: i32,
    race: i32,
    class_id: i32,
    shots_received: i32,
    spec: &BeginnerRewardSpec,
) -> Option<BeginnerGrant> {
    if !is_eligible(policy, newbie_flag) {
        return None;
    }
    let received = shots_received.max(0);
    if received >= spec.threshold {
        return None;
    }
    let mage = spec.spiritshots > 0 && is_mage(class_id, race, spec.orc_uses_soulshots);
    Some(BeginnerGrant {
        item_id: if mage { SPIRITSHOT } else { SOULSHOT },
        amount: if mage { spec.spiritshots } else { spec.soulshots },
        received: received.saturating_add(1),
        voice: if mage {
            "tutorial_voice_027"
        } else {
            "tutorial_voice_026"
        },
    })
}

#[inline]
pub fn flag_for_new_character(policy: NewbiePolicy, existing_characters_on_account: i64) -> i32 {
    if policy == NewbiePolicy::Always {
        return ELIGIBLE;
    }
    if existing_characters_on_account == 0 {
        ELIGIBLE
    } else {
        NOT_ELIGIBLE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eligibility_policy_and_mage_branches_match_c4() {
        assert!(is_eligible(NewbiePolicy::Strict, ELIGIBLE));
        assert!(!is_eligible(NewbiePolicy::Strict, NOT_ELIGIBLE));
        assert!(!is_eligible(NewbiePolicy::Strict, UNKNOWN));
        assert!(is_eligible(NewbiePolicy::Grant, UNKNOWN));
        assert!(!is_eligible(NewbiePolicy::Grant, NOT_ELIGIBLE));
        assert!(is_eligible(NewbiePolicy::Always, NOT_ELIGIBLE));

        // Human mystic gets spiritshots; Orc mystic with orc_uses_soulshots gets soulshots.
        let spec = BeginnerRewardSpec {
            threshold: 1,
            soulshots: 6000,
            spiritshots: 3000,
            orc_uses_soulshots: true,
            receipt_key: Some("newbie_shots".to_owned()),
        };
        let human_mage = plan(NewbiePolicy::Strict, ELIGIBLE, 0, 10, 0, &spec).unwrap();
        assert_eq!(human_mage.item_id, SPIRITSHOT);
        assert_eq!(human_mage.amount, 3000);
        assert_eq!(human_mage.received, 1);

        let orc_mage = plan(NewbiePolicy::Strict, ELIGIBLE, ORC_RACE, 49, 0, &spec).unwrap();
        assert_eq!(orc_mage.item_id, SOULSHOT);
        assert_eq!(orc_mage.amount, 6000);

        // Already received >= threshold -> None.
        assert!(plan(NewbiePolicy::Strict, ELIGIBLE, 0, 10, 1, &spec).is_none());

        assert_eq!(flag_for_new_character(NewbiePolicy::Strict, 0), ELIGIBLE);
        assert_eq!(flag_for_new_character(NewbiePolicy::Strict, 1), NOT_ELIGIBLE);
        assert_eq!(flag_for_new_character(NewbiePolicy::Always, 3), ELIGIBLE);
    }
}
