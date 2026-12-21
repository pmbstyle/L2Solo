#![forbid(unsafe_code)]
//! Pure-safe Lineage 2 Chronicle 4 Dimensional Rift rules (`rift.passage_access`):
//! six brackets (Recruit..Hero), party size/level/Dimensional Fragment (`7079`)
//! entry guards, room selection & rotation, strict 1x `change-room` invariant,
//! Anakazel boss room chance, and expiration/exit helpers.

/// Dimensional Fragment item ID (`data/Items/Others/others.json`).
pub const DIMENSION_FRAGMENT_ID: u32 = 7079;

/// Dimensional Rift outpost coordinates (matching `Q635_OUTPOST`).
pub const RIFT_OUTPOST: (i32, i32, i32) = (-114_790, -180_576, -6_781);

/// Rift Post NPC IDs (`8488..=8493`) in `data/Npcs/Spawns/c4_quest_content.json`.
pub const RIFT_POST_NPC_IDS: [u32; 6] = [8488, 8489, 8490, 8491, 8492, 8493];

/// Dimension Keeper NPC IDs (`8494..=8507`) in `data/Npcs/Spawns/c4_quest_content.json`.
pub const DIMENSION_KEEPER_NPC_IDS: [u32; 14] = [
    8494, 8495, 8496, 8497, 8498, 8499, 8500, 8501, 8502, 8503, 8504, 8505, 8506, 8507,
];

/// Minimum party size required to enter a Dimensional Rift bracket.
pub const RIFT_MIN_PARTY_SIZE: usize = 2;

/// Minimum character level required for Dimension Keeper passage (`Q635`).
pub const RIFT_PASSAGE_MIN_LEVEL: i32 = 20;

/// Number of standard hunting rooms per bracket (`0..RIFT_STANDARD_ROOMS`).
pub const RIFT_STANDARD_ROOMS: usize = 8;

/// Room index reserved for the Anakazel boss room (`room 9`).
pub const RIFT_BOSS_ROOM_INDEX: usize = 8;

/// Default room duration in milliseconds before automatic party rotation (8 minutes).
pub const RIFT_ROOM_DURATION_MS: i64 = 480_000;

/// Default maximum rotations before a party is returned to the outpost.
pub const RIFT_MAX_ROTATIONS: u32 = 4;

/// Probability of jumping to the Anakazel boss room during a room change/rotation.
pub const RIFT_BOSS_ROOM_CHANCE: f64 = 0.25;

/// Six C4 Dimensional Rift brackets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RiftBracket {
    Recruit,
    Soldier,
    Officer,
    Captain,
    Commander,
    Hero,
}

impl RiftBracket {
    /// All six brackets in ascending difficulty order.
    pub const ALL: [Self; 6] = [
        Self::Recruit,
        Self::Soldier,
        Self::Officer,
        Self::Captain,
        Self::Commander,
        Self::Hero,
    ];

    /// Parses a lowercase/mixed-case bracket slug.
    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "recruit" => Some(Self::Recruit),
            "soldier" => Some(Self::Soldier),
            "officer" => Some(Self::Officer),
            "captain" => Some(Self::Captain),
            "commander" => Some(Self::Commander),
            "hero" => Some(Self::Hero),
            _ => None,
        }
    }

    /// Maps a Rift Post NPC template ID (`8488..=8493`) to its bracket.
    pub const fn from_post_npc(npc_self_id: u32) -> Option<Self> {
        match npc_self_id {
            8488 => Some(Self::Recruit),
            8489 => Some(Self::Soldier),
            8490 => Some(Self::Officer),
            8491 => Some(Self::Captain),
            8492 => Some(Self::Commander),
            8493 => Some(Self::Hero),
            _ => None,
        }
    }

    /// Canonical lowercase slug used in bypass commands.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Recruit => "recruit",
            Self::Soldier => "soldier",
            Self::Officer => "officer",
            Self::Captain => "captain",
            Self::Commander => "commander",
            Self::Hero => "hero",
        }
    }

    /// Display label for NPC dialog HTML.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Recruit => "Recruit",
            Self::Soldier => "Soldier",
            Self::Officer => "Officer",
            Self::Captain => "Captain",
            Self::Commander => "Commander",
            Self::Hero => "Hero",
        }
    }

    /// Rift Post NPC template ID (`8488..=8493`).
    pub const fn post_npc_id(self) -> u32 {
        match self {
            Self::Recruit => 8488,
            Self::Soldier => 8489,
            Self::Officer => 8490,
            Self::Captain => 8491,
            Self::Commander => 8492,
            Self::Hero => 8493,
        }
    }

    /// Inclusive `(min_level, max_level)` bracket range.
    pub const fn level_range(self) -> (i32, i32) {
        match self {
            Self::Recruit => (20, 39),
            Self::Soldier => (30, 49),
            Self::Officer => (40, 59),
            Self::Captain => (50, 69),
            Self::Commander => (60, 79),
            Self::Hero => (70, 80),
        }
    }

    /// Dimensional Fragment (`7079`) entry cost.
    pub const fn fragment_cost(self) -> i64 {
        match self {
            Self::Recruit => 18,
            Self::Soldier => 21,
            Self::Officer => 24,
            Self::Captain => 27,
            Self::Commander => 30,
            Self::Hero => 33,
        }
    }

    /// Anakazel boss NPC ID for this bracket (C4 raid IDs offset for bracket tier).
    pub const fn boss_npc_id(self) -> u32 {
        match self {
            Self::Recruit => 10333,
            Self::Soldier => 10334,
            Self::Officer => 10335,
            Self::Captain => 10336,
            Self::Commander => 10337,
            Self::Hero => 10338,
        }
    }

    /// Zero-based bracket index (`0..=5`) for spatial room separation.
    pub const fn index(self) -> i32 {
        match self {
            Self::Recruit => 0,
            Self::Soldier => 1,
            Self::Officer => 2,
            Self::Captain => 3,
            Self::Commander => 4,
            Self::Hero => 5,
        }
    }

    /// Coordinates inside the Dimensional Rift for `room_index` (`0..=8`).
    /// Room `RIFT_BOSS_ROOM_INDEX` (8) is the Anakazel boss chamber.
    pub const fn room_coords(self, room_index: usize) -> (i32, i32, i32) {
        let b = self.index();
        let col = (room_index as i32) % 3;
        let row = (room_index as i32) / 3;
        let x = -114_800 + b * 2_000 + col * 600;
        let y = -179_000 + row * 1_600;
        let z = -6_752;
        (x, y, z)
    }
}

/// Returns `true` for Dimensional Rift Post NPCs (`8488..=8493`).
pub const fn is_rift_post_npc(npc_self_id: u32) -> bool {
    matches!(npc_self_id, 8488..=8493)
}

/// Returns `true` for Dimension Keeper NPCs (`8494..=8507`).
pub const fn is_dimension_keeper_npc(npc_self_id: u32) -> bool {
    matches!(npc_self_id, 8494..=8507)
}

/// Returns `true` for any Dimensional Rift NPC (`8488..=8507`).
pub const fn is_rift_npc(npc_self_id: u32) -> bool {
    is_rift_post_npc(npc_self_id) || is_dimension_keeper_npc(npc_self_id)
}

/// Preconditions checked when a party requests entry into a Rift bracket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RiftEntryInput<'a> {
    pub bracket: RiftBracket,
    pub is_in_party: bool,
    pub is_leader: bool,
    pub already_in_rift: bool,
    pub member_levels: &'a [i32],
    pub all_alive: bool,
    pub fragments_held: i64,
}

/// Rejection reason for [`validate_rift_entry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiftEntryError {
    NotInParty,
    PartyTooSmall,
    NotPartyLeader,
    AlreadyInRift,
    MemberDead,
    LevelOutOfRange { level: i32, min: i32, max: i32 },
    InsufficientFragments { required: i64, held: i64 },
}

impl RiftEntryError {
    pub const fn message(self) -> &'static str {
        match self {
            Self::NotInParty => "You must be in a party to enter the Dimensional Rift.",
            Self::PartyTooSmall => "Your party needs at least 2 members to enter the Dimensional Rift.",
            Self::NotPartyLeader => "Only the party leader may initiate entry into the Dimensional Rift.",
            Self::AlreadyInRift => "Your party is already inside the Dimensional Rift.",
            Self::MemberDead => "All party members must be alive to enter the Dimensional Rift.",
            Self::LevelOutOfRange { .. } => "A party member is outside this Rift bracket's level range.",
            Self::InsufficientFragments { .. } => {
                "You do not have enough Fragments of Dimension to enter this Rift."
            }
        }
    }
}

/// Validates all preconditions for entering a Dimensional Rift bracket.
pub fn validate_rift_entry(input: RiftEntryInput<'_>) -> Result<i64, RiftEntryError> {
    if !input.is_in_party {
        return Err(RiftEntryError::NotInParty);
    }
    if input.member_levels.len() < RIFT_MIN_PARTY_SIZE {
        return Err(RiftEntryError::PartyTooSmall);
    }
    if !input.is_leader {
        return Err(RiftEntryError::NotPartyLeader);
    }
    if input.already_in_rift {
        return Err(RiftEntryError::AlreadyInRift);
    }
    if !input.all_alive {
        return Err(RiftEntryError::MemberDead);
    }
    let (min, max) = input.bracket.level_range();
    for &lvl in input.member_levels {
        if lvl < min || lvl > max {
            return Err(RiftEntryError::LevelOutOfRange { level: lvl, min, max });
        }
    }
    let required = input.bracket.fragment_cost();
    if input.fragments_held < required {
        return Err(RiftEntryError::InsufficientFragments {
            required,
            held: input.fragments_held,
        });
    }
    Ok(required)
}

/// Preconditions checked when passing from a necropolis/catacomb Dimension Keeper
/// into the Rift outpost.
pub fn validate_rift_passage(level: i32, fragments_held: i64) -> Result<(), &'static str> {
    if level < RIFT_PASSAGE_MIN_LEVEL {
        return Err("The rift will not hold anyone below level 20.");
    }
    if fragments_held <= 0 {
        return Err("You need at least one Fragment of Dimension to cross to the Rift outpost.");
    }
    Ok(())
}

/// Rejection reason for attempting `change-room`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiftChangeRoomError {
    AlreadyChangedRoom,
    NotInRift,
    NotPartyLeader,
}

impl RiftChangeRoomError {
    pub const fn message(self) -> &'static str {
        match self {
            Self::AlreadyChangedRoom => "Your party has already changed rooms once in this Rift.",
            Self::NotInRift => "Your party is not currently inside the Dimensional Rift.",
            Self::NotPartyLeader => "Only the party leader may change rooms.",
        }
    }
}

/// Destination returned when a party enters, changes, or rotates rooms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RiftRoomMove {
    pub room_index: usize,
    pub is_boss_room: bool,
    pub coords: (i32, i32, i32),
}

/// Outcome of advancing a [`RiftRoomState`] timer tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiftTickOutcome {
    Unchanged,
    Rotated(RiftRoomMove),
    Expired,
}

/// Active Dimensional Rift room state for one party.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiftRoomState {
    pub bracket: RiftBracket,
    pub party_id: u64,
    pub room_index: usize,
    pub in_boss_room: bool,
    pub changed_room_once: bool,
    pub entered_at_ms: i64,
    pub next_rotate_ms: i64,
    pub room_duration_ms: i64,
    pub rotation_count: u32,
    pub max_rotations: u32,
}

impl RiftRoomState {
    /// Creates a new Rift room state picking an initial standard room (`0..8`).
    pub fn new_entry(
        bracket: RiftBracket,
        party_id: u64,
        now_ms: i64,
        room_rng: f64,
    ) -> Self {
        let r = clamp_unit_rng(room_rng);
        let room_index = ((r * RIFT_STANDARD_ROOMS as f64) as usize).min(RIFT_STANDARD_ROOMS - 1);
        Self {
            bracket,
            party_id,
            room_index,
            in_boss_room: false,
            changed_room_once: false,
            entered_at_ms: now_ms,
            next_rotate_ms: now_ms.saturating_add(RIFT_ROOM_DURATION_MS),
            room_duration_ms: RIFT_ROOM_DURATION_MS,
            rotation_count: 0,
            max_rotations: RIFT_MAX_ROTATIONS,
        }
    }

    /// Current destination coordinates inside this bracket.
    pub const fn current_coords(&self) -> (i32, i32, i32) {
        self.bracket.room_coords(self.room_index)
    }

    /// Changes rooms at most once per Rift entry (`1x change-room` invariant).
    /// May jump into the Anakazel boss chamber when `boss_rng < RIFT_BOSS_ROOM_CHANCE`.
    pub fn try_change_room(
        &mut self,
        now_ms: i64,
        room_rng: f64,
        boss_rng: f64,
    ) -> Result<RiftRoomMove, RiftChangeRoomError> {
        if self.changed_room_once {
            return Err(RiftChangeRoomError::AlreadyChangedRoom);
        }
        self.changed_room_once = true;
        let mv = self.select_next_room(room_rng, boss_rng);
        self.room_index = mv.room_index;
        self.in_boss_room = mv.is_boss_room;
        self.next_rotate_ms = now_ms.saturating_add(self.room_duration_ms);
        Ok(mv)
    }

    /// Advances the room timer. Rotates to another room (or Anakazel boss room)
    /// when `now_ms >= next_rotate_ms`, or expires after `max_rotations`.
    pub fn tick_timer(&mut self, now_ms: i64, room_rng: f64, boss_rng: f64) -> RiftTickOutcome {
        if now_ms < self.next_rotate_ms {
            return RiftTickOutcome::Unchanged;
        }
        if self.rotation_count >= self.max_rotations {
            return RiftTickOutcome::Expired;
        }
        self.rotation_count = self.rotation_count.saturating_add(1);
        let mv = self.select_next_room(room_rng, boss_rng);
        self.room_index = mv.room_index;
        self.in_boss_room = mv.is_boss_room;
        self.next_rotate_ms = now_ms.saturating_add(self.room_duration_ms);
        RiftTickOutcome::Rotated(mv)
    }

    fn select_next_room(&self, room_rng: f64, boss_rng: f64) -> RiftRoomMove {
        let br = clamp_unit_rng(boss_rng);
        if !self.in_boss_room && br < RIFT_BOSS_ROOM_CHANCE {
            return RiftRoomMove {
                room_index: RIFT_BOSS_ROOM_INDEX,
                is_boss_room: true,
                coords: self.bracket.room_coords(RIFT_BOSS_ROOM_INDEX),
            };
        }
        let rr = clamp_unit_rng(room_rng);
        let mut next = ((rr * RIFT_STANDARD_ROOMS as f64) as usize).min(RIFT_STANDARD_ROOMS - 1);
        if next == self.room_index {
            next = (next + 1) % RIFT_STANDARD_ROOMS;
        }
        RiftRoomMove {
            room_index: next,
            is_boss_room: false,
            coords: self.bracket.room_coords(next),
        }
    }
}

fn clamp_unit_rng(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, 0.999_999)
    } else {
        0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bracket_metadata_and_npc_mapping_match_c4() {
        assert_eq!(RiftBracket::ALL.len(), 6);
        assert_eq!(RiftBracket::from_post_npc(8488), Some(RiftBracket::Recruit));
        assert_eq!(RiftBracket::from_post_npc(8493), Some(RiftBracket::Hero));
        assert_eq!(RiftBracket::from_post_npc(8494), None);
        assert!(is_dimension_keeper_npc(8494));
        assert!(is_dimension_keeper_npc(8507));
        assert!(!is_dimension_keeper_npc(8508));
        assert_eq!(RiftBracket::from_slug("commander"), Some(RiftBracket::Commander));
        assert_eq!(RiftBracket::from_slug("invalid"), None);
    }

    #[test]
    fn entry_validation_enforces_party_leader_level_alive_and_fragments() {
        let levels = [30, 32];
        let base = RiftEntryInput {
            bracket: RiftBracket::Recruit,
            is_in_party: true,
            is_leader: true,
            already_in_rift: false,
            member_levels: &levels,
            all_alive: true,
            fragments_held: 18,
        };
        assert_eq!(validate_rift_entry(base), Ok(18));
        assert_eq!(
            validate_rift_entry(RiftEntryInput { is_in_party: false, ..base }),
            Err(RiftEntryError::NotInParty)
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { member_levels: &[30], ..base }),
            Err(RiftEntryError::PartyTooSmall)
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { is_leader: false, ..base }),
            Err(RiftEntryError::NotPartyLeader)
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { already_in_rift: true, ..base }),
            Err(RiftEntryError::AlreadyInRift)
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { all_alive: false, ..base }),
            Err(RiftEntryError::MemberDead)
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { member_levels: &[30, 50], ..base }),
            Err(RiftEntryError::LevelOutOfRange { level: 50, min: 20, max: 39 })
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { fragments_held: 17, ..base }),
            Err(RiftEntryError::InsufficientFragments { required: 18, held: 17 })
        );
    }

    #[test]
    fn change_room_once_boss_room_and_rotation_expiration_work() {
        let mut room = RiftRoomState::new_entry(RiftBracket::Officer, 7, 1000, 0.0);
        assert_eq!(room.room_index, 0);
        assert!(!room.in_boss_room);

        // First change-room with boss_rng < 0.25 lands in Anakazel boss room.
        let mv = room.try_change_room(2000, 0.5, 0.1).expect("first change succeeds");
        assert!(mv.is_boss_room);
        assert_eq!(mv.room_index, RIFT_BOSS_ROOM_INDEX);
        assert!(room.in_boss_room);
        assert!(room.changed_room_once);

        // Second change-room is strictly rejected.
        assert_eq!(
            room.try_change_room(3000, 0.2, 0.9),
            Err(RiftChangeRoomError::AlreadyChangedRoom)
        );

        // Timer before deadline does nothing.
        assert_eq!(room.tick_timer(2000 + RIFT_ROOM_DURATION_MS - 1, 0.5, 0.9), RiftTickOutcome::Unchanged);

        // Rotations advance until max_rotations, then expire.
        let mut now = 2000;
        for _ in 0..RIFT_MAX_ROTATIONS {
            now += RIFT_ROOM_DURATION_MS;
            assert!(matches!(
                room.tick_timer(now, 0.25, 0.9),
                RiftTickOutcome::Rotated(_)
            ));
        }
        now += RIFT_ROOM_DURATION_MS;
        assert_eq!(room.tick_timer(now, 0.25, 0.9), RiftTickOutcome::Expired);
    }
}
