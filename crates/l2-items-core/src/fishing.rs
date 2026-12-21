#![forbid(unsafe_code)]
//! Pure-safe Lineage 2 Chronicle 4 fishing rules (`fishing.rod_and_shot`,
//! `fishing.activity`): rod/shot/lure classification, shot charge state machine,
//! start preconditions, bite/fight HP/regen/pump/reel resolution, and catch
//! selection into real extractable fish items.

/// Active skill: Fishing (cast line / cancel).
pub const SKILL_FISHING: i32 = 1312;
/// Active skill: Pumping (pull when fish is resting).
pub const SKILL_PUMPING: i32 = 1313;
/// Active skill: Reeling (wind when fish is pulling).
pub const SKILL_REELING: i32 = 1314;
/// Passive skill: Fishing Expertise (determines fish grade/level tier).
pub const SKILL_FISHING_EXPERTISE: i32 = 1315;

/// All C4 fishing rod item IDs in ascending order.
pub const FISHING_ROD_IDS: [i32; 7] = [6529, 6530, 6531, 6532, 6533, 6534, 7560];
/// All C4 fishing shot item IDs in grade order (none..=s).
pub const FISHING_SHOT_IDS: [i32; 6] = [6535, 6536, 6537, 6538, 6539, 6540];
/// All C4 fishing shot skill IDs in grade order (none..=s).
pub const FISHING_SHOT_SKILL_IDS: [i32; 6] = [2181, 2182, 2183, 2184, 2185, 2186];

/// Base bite wait duration range in seconds (`WaitingForBite` phase).
pub const FISHING_WAIT_MIN_SEC: u32 = 5;
pub const FISHING_WAIT_MAX_SEC: u32 = 15;
/// Base fight duration in seconds before line timeout.
pub const FISHING_FIGHT_DURATION_SEC: u32 = 60;
/// Maximum allowed consecutive/accumulated penalty before the line breaks.
pub const FISHING_MAX_PENALTY: i32 = 3;

/// C4 crystal grade for fishing rods and fishing shots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FishingGrade {
    None,
    D,
    C,
    B,
    A,
    S,
}

impl FishingGrade {
    /// Parses a lowercase or uppercase grade string (`"none"`, `"d"`, ..., `"s"`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" | "ng" | "no" => Some(Self::None),
            "d" => Some(Self::D),
            "c" => Some(Self::C),
            "b" => Some(Self::B),
            "a" => Some(Self::A),
            "s" => Some(Self::S),
            _ => None,
        }
    }

    /// Lowercase canonical grade label matching oracle vectors.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::D => "d",
            Self::C => "c",
            Self::B => "b",
            Self::A => "a",
            Self::S => "s",
        }
    }

    /// Base pumping/reeling effectiveness bonus for this rod grade.
    pub const fn rod_power(self) -> i32 {
        match self {
            Self::None => 20,
            Self::D => 30,
            Self::C => 45,
            Self::B => 60,
            Self::A => 78,
            Self::S => 95,
        }
    }

    /// Fishing shot item skill ID corresponding to this grade (`2181..=2186`).
    pub const fn shot_skill_id(self) -> i32 {
        match self {
            Self::None => 2181,
            Self::D => 2182,
            Self::C => 2183,
            Self::B => 2184,
            Self::A => 2185,
            Self::S => 2186,
        }
    }
}

/// Returns the C4 grade of a fishing rod item ID, or `None` if not a fishing rod.
pub const fn fishing_rod_grade(self_id: i32) -> Option<FishingGrade> {
    match self_id {
        6529 | 7560 => Some(FishingGrade::None),
        6530 => Some(FishingGrade::D),
        6531 => Some(FishingGrade::C),
        6532 => Some(FishingGrade::B),
        6533 => Some(FishingGrade::A),
        6534 => Some(FishingGrade::S),
        _ => None,
    }
}

/// Returns the C4 grade of a fishing shot item ID, or `None` if not a fishing shot.
pub const fn fishing_shot_grade(self_id: i32) -> Option<FishingGrade> {
    match self_id {
        6535 => Some(FishingGrade::None),
        6536 => Some(FishingGrade::D),
        6537 => Some(FishingGrade::C),
        6538 => Some(FishingGrade::B),
        6539 => Some(FishingGrade::A),
        6540 => Some(FishingGrade::S),
        _ => None,
    }
}

/// Returns the charge skill ID (`2181..=2186`) for a fishing shot item ID.
pub const fn fishing_shot_skill_id(self_id: i32) -> Option<i32> {
    match fishing_shot_grade(self_id) {
        Some(grade) => Some(grade.shot_skill_id()),
        None => None,
    }
}

/// Returns `true` for C4 fishing lure item IDs.
pub const fn is_fishing_lure(self_id: i32) -> bool {
    matches!(self_id, 6519..=6528 | 7610..=7613 | 7807..=7809)
}

/// Returns `true` for C4 fishing active skills (`1312` Fishing, `1313` Pumping, `1314` Reeling).
pub const fn is_fishing_active_skill(skill_id: i32) -> bool {
    matches!(skill_id, SKILL_FISHING | SKILL_PUMPING | SKILL_REELING)
}

/// Returns `true` for known C4 Fisherman Guild Member NPC template IDs (`8562..=8579`).
pub const fn is_fisherman_npc(npc_self_id: u32) -> bool {
    matches!(npc_self_id, 8562..=8579)
}

/// Pure outcome of attempting to charge a fishing rod with a fishing shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FishingShotOutcome {
    pub consumed: bool,
    pub rod_charged: bool,
    pub item_retained: bool,
    pub skill_started_broadcast: bool,
}

/// Evaluates the C4 fishing shot charge state machine (`fishing.rod_and_shot`).
pub fn try_charge_fishing_shot(
    has_rod: bool,
    rod_grade: Option<FishingGrade>,
    shot_grade: FishingGrade,
    rod_charged: bool,
) -> FishingShotOutcome {
    let ok = has_rod && !rod_charged && rod_grade == Some(shot_grade);
    FishingShotOutcome {
        consumed: ok,
        rod_charged: ok,
        item_retained: !ok,
        skill_started_broadcast: ok,
    }
}

/// Preconditions checked when starting a fishing cast (`SKILL_FISHING`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FishingStartInput {
    pub is_alive: bool,
    pub is_busy: bool,
    pub already_fishing: bool,
    pub in_water: bool,
    pub rod_item_id: Option<i32>,
    pub lure_item_id: Option<i32>,
}

/// Rejection reason for [`validate_fishing_start`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishingStartError {
    Dead,
    Busy,
    AlreadyFishing,
    NotNearWater,
    NoRod,
    NoLure,
}

impl FishingStartError {
    pub const fn message(self) -> &'static str {
        match self {
            Self::Dead => "You cannot fish while dead.",
            Self::Busy => "You cannot fish while performing another action.",
            Self::AlreadyFishing => "You are already fishing.",
            Self::NotNearWater => "You can't fish here. Move closer to water.",
            Self::NoRod => "You need to equip a fishing rod to fish.",
            Self::NoLure => "You need to equip a lure before you can fish.",
        }
    }
}

/// Validates all preconditions for starting a fishing session.
pub fn validate_fishing_start(input: FishingStartInput) -> Result<FishingGrade, FishingStartError> {
    if !input.is_alive {
        return Err(FishingStartError::Dead);
    }
    if input.already_fishing {
        return Err(FishingStartError::AlreadyFishing);
    }
    if input.is_busy {
        return Err(FishingStartError::Busy);
    }
    if !input.in_water {
        return Err(FishingStartError::NotNearWater);
    }
    let Some(rod_id) = input.rod_item_id else {
        return Err(FishingStartError::NoRod);
    };
    let Some(grade) = fishing_rod_grade(rod_id) else {
        return Err(FishingStartError::NoRod);
    };
    let Some(lure_id) = input.lure_item_id else {
        return Err(FishingStartError::NoLure);
    };
    if !is_fishing_lure(lure_id) {
        return Err(FishingStartError::NoLure);
    }
    Ok(grade)
}

/// Current phase of a fishing minigame session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishingPhase {
    WaitingForBite,
    Fighting,
    Resolved,
}

/// Current fish movement state during [`FishingPhase::Fighting`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishBehavior {
    /// Fish is resting: **Pumping** (`1313`) deals damage; Reeling penalizes.
    Resting,
    /// Fish is pulling hard: **Reeling** (`1314`) deals damage; Pumping penalizes.
    Pulling,
}

impl FishBehavior {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Resting => "resting",
            Self::Pulling => "pulling",
        }
    }
}

/// Outcome of advancing a [`FishingFightState`] by 1 second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishingTickOutcome {
    StillWaiting,
    FishHooked { behavior: FishBehavior, fish_hp: i32 },
    Fighting { behavior: FishBehavior, fish_hp: i32, time_left_sec: u32 },
    EscapedTimeout,
    EscapedLineBreak,
    AlreadyResolved,
}

/// Outcome of applying Pumping (`1313`) or Reeling (`1314`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishingActionOutcome {
    Hit {
        damage: i32,
        fish_hp: i32,
        shot_used: bool,
    },
    Caught {
        fish_level: i32,
        fish_item_id: u32,
        damage: i32,
        shot_used: bool,
    },
    WrongPhasePenalty {
        regen: i32,
        fish_hp: i32,
        penalty: i32,
        line_broke: bool,
    },
    NotFighting,
}

/// Pure state machine for one active fishing minigame fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FishingFightState {
    pub fish_level: i32,
    pub max_hp: i32,
    pub hp: i32,
    pub wait_remaining_sec: u32,
    pub time_remaining_sec: u32,
    pub phase: FishingPhase,
    pub behavior: FishBehavior,
    pub shot_charged: bool,
    pub penalty_count: i32,
    pub regen_per_sec: i32,
    pub elapsed_ticks: u32,
}

impl FishingFightState {
    /// Creates a new fishing cast waiting for a bite.
    /// `rng` is expected in `[0.0, 1.0)`.
    pub fn new_waiting(fish_level: i32, shot_charged: bool, rng: f64) -> Self {
        let clamped_level = fish_level.clamp(1, 80);
        let r = if rng.is_finite() {
            rng.clamp(0.0, 0.999_999)
        } else {
            0.5
        };
        let wait_span = FISHING_WAIT_MAX_SEC.saturating_sub(FISHING_WAIT_MIN_SEC) + 1;
        let wait_remaining_sec = FISHING_WAIT_MIN_SEC + (r * f64::from(wait_span)) as u32;
        let max_hp = fish_max_hp(clamped_level);
        let regen_per_sec = (2 + clamped_level / 12).max(1);
        Self {
            fish_level: clamped_level,
            max_hp,
            hp: max_hp,
            wait_remaining_sec,
            time_remaining_sec: FISHING_FIGHT_DURATION_SEC,
            phase: FishingPhase::WaitingForBite,
            behavior: FishBehavior::Resting,
            shot_charged,
            penalty_count: 0,
            regen_per_sec,
            elapsed_ticks: 0,
        }
    }

    /// Advances the fishing session by 1 second.
    pub fn tick_second(&mut self, rng: f64) -> FishingTickOutcome {
        self.elapsed_ticks = self.elapsed_ticks.saturating_add(1);
        let r = if rng.is_finite() {
            rng.clamp(0.0, 0.999_999)
        } else {
            0.5
        };
        match self.phase {
            FishingPhase::Resolved => FishingTickOutcome::AlreadyResolved,
            FishingPhase::WaitingForBite => {
                if self.wait_remaining_sec <= 1 {
                    self.wait_remaining_sec = 0;
                    self.phase = FishingPhase::Fighting;
                    self.behavior = if r < 0.5 {
                        FishBehavior::Resting
                    } else {
                        FishBehavior::Pulling
                    };
                    FishingTickOutcome::FishHooked {
                        behavior: self.behavior,
                        fish_hp: self.hp,
                    }
                } else {
                    self.wait_remaining_sec -= 1;
                    FishingTickOutcome::StillWaiting
                }
            }
            FishingPhase::Fighting => {
                if self.time_remaining_sec <= 1 {
                    self.time_remaining_sec = 0;
                    self.phase = FishingPhase::Resolved;
                    return FishingTickOutcome::EscapedTimeout;
                }
                self.time_remaining_sec -= 1;
                if self.penalty_count >= FISHING_MAX_PENALTY {
                    self.phase = FishingPhase::Resolved;
                    return FishingTickOutcome::EscapedLineBreak;
                }
                // Fish regenerates while pulling, and periodically toggles state.
                if self.behavior == FishBehavior::Pulling {
                    self.hp = (self.hp + self.regen_per_sec).min(self.max_hp);
                }
                if r < 0.35 {
                    self.behavior = match self.behavior {
                        FishBehavior::Resting => FishBehavior::Pulling,
                        FishBehavior::Pulling => FishBehavior::Resting,
                    };
                }
                FishingTickOutcome::Fighting {
                    behavior: self.behavior,
                    fish_hp: self.hp,
                    time_left_sec: self.time_remaining_sec,
                }
            }
        }
    }

    /// Applies **Pumping** (`1313`) — effective while fish is [`FishBehavior::Resting`].
    pub fn apply_pump(
        &mut self,
        skill_level: i32,
        rod_grade: FishingGrade,
        rng: f64,
    ) -> FishingActionOutcome {
        self.apply_action(FishBehavior::Resting, skill_level, rod_grade, rng)
    }

    /// Applies **Reeling** (`1314`) — effective while fish is [`FishBehavior::Pulling`].
    pub fn apply_reel(
        &mut self,
        skill_level: i32,
        rod_grade: FishingGrade,
        rng: f64,
    ) -> FishingActionOutcome {
        self.apply_action(FishBehavior::Pulling, skill_level, rod_grade, rng)
    }

    fn apply_action(
        &mut self,
        expected_behavior: FishBehavior,
        skill_level: i32,
        rod_grade: FishingGrade,
        rng: f64,
    ) -> FishingActionOutcome {
        if self.phase != FishingPhase::Fighting {
            return FishingActionOutcome::NotFighting;
        }
        let lvl = skill_level.max(1);
        let base_power = rod_grade.rod_power() + lvl * 8;
        if self.behavior == expected_behavior {
            let shot_used = self.shot_charged;
            self.shot_charged = false;
            let mult = if shot_used { 2 } else { 1 };
            let damage = (base_power * mult).max(1);
            self.hp = (self.hp - damage).max(0);
            self.penalty_count = (self.penalty_count - 1).max(0);
            if self.hp == 0 {
                self.phase = FishingPhase::Resolved;
                let fish_item_id = resolve_fish_catch_item(self.fish_level, rng);
                return FishingActionOutcome::Caught {
                    fish_level: self.fish_level,
                    fish_item_id,
                    damage,
                    shot_used,
                };
            }
            FishingActionOutcome::Hit {
                damage,
                fish_hp: self.hp,
                shot_used,
            }
        } else {
            let regen = (base_power / 3).max(5);
            self.hp = (self.hp + regen).min(self.max_hp);
            self.penalty_count = self.penalty_count.saturating_add(1);
            let line_broke = self.penalty_count >= FISHING_MAX_PENALTY;
            if line_broke {
                self.phase = FishingPhase::Resolved;
            }
            FishingActionOutcome::WrongPhasePenalty {
                regen,
                fish_hp: self.hp,
                penalty: self.penalty_count,
                line_broke,
            }
        }
    }
}

/// Computes fish maximum HP from target fish level (`1..=80`).
pub const fn fish_max_hp(fish_level: i32) -> i32 {
    let lvl = if fish_level < 1 {
        1
    } else if fish_level > 80 {
        80
    } else {
        fish_level
    };
    60 + lvl * 12
}

/// Returns `true` for extractable fish item IDs emitted by [`resolve_fish_catch_item`].
pub const fn is_extractable_fish_item(self_id: u32) -> bool {
    matches!(self_id, 6411..=6431 | 6480..=6482 | 7757)
}

/// Resolves the extractable fish item ID for a caught fish.
/// Every returned ID exists in `data/ExtractableItems/extractable_items.csv`
/// so caught fish feed directly into the runtime `fishing.extractable_catch` flow.
pub fn resolve_fish_catch_item(fish_level: i32, rng: f64) -> u32 {
    let r = if rng.is_finite() {
        rng.clamp(0.0, 0.999_999)
    } else {
        0.0
    };
    let pool: &[u32] = match fish_level {
        ..=25 => &[6411, 6412, 6413],
        26..=45 => &[6414, 6415, 6416, 6417, 6418, 6419],
        46..=60 => &[6420, 6421, 6422, 6423, 6424, 6425],
        61..=75 => &[6426, 6427, 6428, 6429, 6430, 6431],
        _ => &[6480, 6481, 6482, 7757],
    };
    let idx = (r * pool.len() as f64) as usize;
    pool[idx.min(pool.len() - 1)]
}

/// Checks bag slot and weight limits before awarding a caught fish item.
pub fn can_award_fish_catch(
    used_slots: usize,
    slot_limit: usize,
    has_existing_stack: bool,
    current_load: f64,
    item_mass: f64,
    max_load: f64,
) -> bool {
    let slot_ok = has_existing_stack || used_slots < slot_limit;
    let load = if current_load.is_finite() && current_load >= 0.0 {
        current_load
    } else {
        0.0
    };
    let mass = if item_mass.is_finite() && item_mass > 0.0 {
        item_mass
    } else {
        0.0
    };
    let limit = if max_load.is_finite() && max_load > 0.0 {
        max_load
    } else {
        return false;
    };
    slot_ok && (load + mass) <= limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rod_and_shot_grades_and_skills_match_c4() {
        assert_eq!(fishing_rod_grade(6529), Some(FishingGrade::None));
        assert_eq!(fishing_rod_grade(6530), Some(FishingGrade::D));
        assert_eq!(fishing_rod_grade(6531), Some(FishingGrade::C));
        assert_eq!(fishing_rod_grade(6532), Some(FishingGrade::B));
        assert_eq!(fishing_rod_grade(6533), Some(FishingGrade::A));
        assert_eq!(fishing_rod_grade(6534), Some(FishingGrade::S));
        assert_eq!(fishing_rod_grade(7560), Some(FishingGrade::None));
        assert_eq!(fishing_rod_grade(1), None);

        for (i, &shot_id) in FISHING_SHOT_IDS.iter().enumerate() {
            assert_eq!(fishing_shot_skill_id(shot_id), Some(FISHING_SHOT_SKILL_IDS[i]));
        }

        assert!(is_fishing_lure(6519));
        assert!(is_fishing_lure(7809));
        assert!(!is_fishing_lure(6529));
    }

    #[test]
    fn shot_charge_state_machine_enforces_rod_grade_and_single_charge() {
        assert_eq!(
            try_charge_fishing_shot(true, Some(FishingGrade::D), FishingGrade::D, false),
            FishingShotOutcome {
                consumed: true,
                rod_charged: true,
                item_retained: false,
                skill_started_broadcast: true,
            }
        );
        assert_eq!(
            try_charge_fishing_shot(false, None, FishingGrade::D, false),
            FishingShotOutcome {
                consumed: false,
                rod_charged: false,
                item_retained: true,
                skill_started_broadcast: false,
            }
        );
        assert_eq!(
            try_charge_fishing_shot(true, Some(FishingGrade::C), FishingGrade::D, false),
            FishingShotOutcome {
                consumed: false,
                rod_charged: false,
                item_retained: true,
                skill_started_broadcast: false,
            }
        );
        assert_eq!(
            try_charge_fishing_shot(true, Some(FishingGrade::D), FishingGrade::D, true),
            FishingShotOutcome {
                consumed: false,
                rod_charged: false,
                item_retained: true,
                skill_started_broadcast: false,
            }
        );
    }

    #[test]
    fn start_validation_blocks_invalid_states_and_accepts_valid_setup() {
        let valid = FishingStartInput {
            is_alive: true,
            is_busy: false,
            already_fishing: false,
            in_water: true,
            rod_item_id: Some(6530),
            lure_item_id: Some(6519),
        };
        assert_eq!(validate_fishing_start(valid), Ok(FishingGrade::D));
        assert_eq!(
            validate_fishing_start(FishingStartInput { is_alive: false, ..valid }),
            Err(FishingStartError::Dead)
        );
        assert_eq!(
            validate_fishing_start(FishingStartInput { is_busy: true, ..valid }),
            Err(FishingStartError::Busy)
        );
        assert_eq!(
            validate_fishing_start(FishingStartInput { already_fishing: true, ..valid }),
            Err(FishingStartError::AlreadyFishing)
        );
        assert_eq!(
            validate_fishing_start(FishingStartInput { in_water: false, ..valid }),
            Err(FishingStartError::NotNearWater)
        );
        assert_eq!(
            validate_fishing_start(FishingStartInput { rod_item_id: None, ..valid }),
            Err(FishingStartError::NoRod)
        );
        assert_eq!(
            validate_fishing_start(FishingStartInput { lure_item_id: None, ..valid }),
            Err(FishingStartError::NoLure)
        );
    }

    #[test]
    fn fight_state_machine_resolves_bite_pump_reel_catch_and_line_break() {
        let mut fight = FishingFightState::new_waiting(20, true, 0.0);
        assert_eq!(fight.phase, FishingPhase::WaitingForBite);
        for _ in 0..4 {
            assert_eq!(fight.tick_second(0.2), FishingTickOutcome::StillWaiting);
        }
        assert!(matches!(
            fight.tick_second(0.1),
            FishingTickOutcome::FishHooked { behavior: FishBehavior::Resting, .. }
        ));
        assert!(fight.shot_charged);

        // Pumping while resting uses the charged shot for 2x damage.
        let hit = fight.apply_pump(5, FishingGrade::D, 0.0);
        match hit {
            FishingActionOutcome::Hit { damage, shot_used, .. } => {
                assert!(shot_used);
                assert_eq!(damage, (FishingGrade::D.rod_power() + 5 * 8) * 2);
            }
            other => panic!("expected Hit, got {other:?}"),
        }
        assert!(!fight.shot_charged);

        // Keep pumping while resting until caught.
        let mut caught_item = None;
        for _ in 0..10 {
            match fight.apply_pump(5, FishingGrade::D, 0.0) {
                FishingActionOutcome::Caught { fish_item_id, shot_used, .. } => {
                    assert!(!shot_used);
                    caught_item = Some(fish_item_id);
                    break;
                }
                FishingActionOutcome::Hit { .. } => {}
                other => panic!("unexpected outcome {other:?}"),
            }
        }
        assert_eq!(caught_item, Some(6411));
        assert_eq!(fight.phase, FishingPhase::Resolved);
        assert_eq!(fight.apply_pump(5, FishingGrade::D, 0.0), FishingActionOutcome::NotFighting);

        // Wrong-phase penalty breaks the line after 3 mistakes.
        let mut bad = FishingFightState::new_waiting(20, false, 0.0);
        bad.phase = FishingPhase::Fighting;
        bad.behavior = FishBehavior::Pulling;
        assert!(matches!(
            bad.apply_pump(1, FishingGrade::None, 0.0),
            FishingActionOutcome::WrongPhasePenalty { penalty: 1, line_broke: false, .. }
        ));
        assert!(matches!(
            bad.apply_pump(1, FishingGrade::None, 0.0),
            FishingActionOutcome::WrongPhasePenalty { penalty: 2, line_broke: false, .. }
        ));
        assert!(matches!(
            bad.apply_pump(1, FishingGrade::None, 0.0),
            FishingActionOutcome::WrongPhasePenalty { penalty: 3, line_broke: true, .. }
        ));
        assert_eq!(bad.phase, FishingPhase::Resolved);
    }

    #[test]
    fn catch_capacity_enforces_slots_and_weight() {
        assert!(can_award_fish_catch(10, 80, false, 100.0, 50.0, 1000.0));
        assert!(!can_award_fish_catch(80, 80, false, 100.0, 50.0, 1000.0));
        assert!(can_award_fish_catch(80, 80, true, 100.0, 50.0, 1000.0));
        assert!(!can_award_fish_catch(10, 80, true, 960.0, 50.0, 1000.0));
    }
}
