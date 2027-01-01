//! Decision wakeups shared by hot and background bots (Bot/Situations).
//! "Stop" covers rest and town. Equipment changes wait for town even
//! when other changes are released at rest. No clock, heap or world access.
use crate::decision_sections::{LINE_BELOW, LINE_OUT, line_at};

pub const EARNING: u8 = 1;
pub const BUILD: u8 = 2;
pub const GEAR: u8 = 4;
pub const WORKSHOP: u8 = 8;
pub const LINES: u8 = 16;
pub const REBUFF: u8 = 32;
pub const STAY: u8 = 64;
pub const ALL: u8 = (1 << 7) - 1;
pub const FIRST: u8 = ALL & !STAY;

pub const DECISIONS: [(u8, &str); 7] = [
    (EARNING, "earning_spot"),
    (BUILD, "build"),
    (GEAR, "gear_plan"),
    (WORKSHOP, "workshop"),
    (LINES, "own_lines"),
    (REBUFF, "rebuff"),
    (STAY, "party_stay"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Place {
    Open = 0,
    Work = 1,
    Rest = 2,
    Visit = 4,
    Stand = 8,
    Body = 16,
}

fn field(activity: &str) -> bool {
    matches!(activity, "hunting" | "traveling" | "resting")
}

impl Place {
    pub fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Work => "work",
            Self::Rest => "rest",
            Self::Visit => "visit",
            Self::Stand => "stand",
            Self::Body => "body",
        }
    }
    pub fn of(cold: bool, activity: &str, meeting: bool, prior: Option<&str>) -> Self {
        if !cold {
            return Self::Open;
        }
        if meeting {
            return Self::Stand;
        }
        match activity {
            "hunting" | "traveling" | "grouped" => Self::Work,
            "resting" => Self::Rest,
            "shopping" if prior.is_some_and(field) => Self::Open,
            "shopping" => Self::Visit,
            _ => Self::Stand,
        }
    }
    pub fn body(activity: &str) -> Self {
        if field(activity) || activity == "grouped" {
            Self::Body
        } else {
            Self::Open
        }
    }
    fn hears(self, when: When) -> bool {
        match self {
            Self::Work | Self::Body => when == When::Now,
            Self::Rest => when != When::Town,
            _ => true,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    Now,
    Stop,
    Town,
}

macro_rules! situations {
    ($($tag:ident => $key:literal, $when:ident, $mask:expr;)+)=>{
        #[derive(Clone,Copy,Debug,PartialEq,Eq)]
        pub enum Event { $($tag,)+ }
        impl Event{
            pub const EVENTS:&'static [Self]=&[$(Self::$tag,)+];
            pub fn name(self)->&'static str{match self {$(Self::$tag=>$key,)+}}
            fn route(self)->(When,u8){match self {$(Self::$tag=>(When::$when,$mask),)+}}
        }
    }
}

situations! {
    GradeChanged => "grade_changed", Stop, EARNING|BUILD|GEAR|STAY;
    Outleveled => "spot_outleveled", Now, EARNING;
    GearChanged => "gear_changed", Town, EARNING|BUILD|GEAR;
    RecipeLearned => "recipe_learned", Stop, BUILD|WORKSHOP;
    Died => "died", Now, EARNING|STAY;
    ClanChanged => "clan_changed", Stop, BUILD|GEAR;
    PartyLeft => "party_left", Now, EARNING|BUILD;
    ContestLost => "contest_lost", Now, EARNING;
    Contested => "spot_contested", Now, 0;
    EnemyMet => "enemy_met", Now, 0;
    GoalFailed => "goal_failed", Now, BUILD;
    Stalled => "source_stalled", Now, BUILD|GEAR;
    GoalDone => "goal_done:goal", Now, BUILD;
    VisitDone => "goal_done:visit", Now, BUILD;
    VisitFailed => "goal_failed:visit", Now, BUILD;
    Empty => "spot_empty", Now, EARNING|BUILD;
    Town => "arrived_town", Now, BUILD|WORKSHOP|LINES|REBUFF;
    OwnTown => "arrived_town:own", Now, WORKSHOP|LINES|REBUFF;
    OutOfMoney => "out_of_money", Now, BUILD;
    Moved => "moved_by_world", Now, EARNING;
    Dangerous => "spot_dangerous", Now, EARNING;
    Recovered => "recovered", Stop, EARNING;
    Karma => "karma_changed", Now, EARNING;
    Unreachable => "spot_unreachable", Now, EARNING|BUILD;
    Command => "player_command", Now, BUILD;
    Disappointed => "spot_disappoints", Stop, EARNING;
    EarningMoved => "earning_moved", Now, BUILD;
    RateChanged => "rate_changed", Now, EARNING|BUILD;
    ClanCall => "clan_call", Stop, BUILD;
    ShotsOut => "shots_out", Now, EARNING;
    LowShots => "stock_low:shots", Now, BUILD;
    LowPotions => "stock_low:potions", Now, BUILD;
    BagFull => "bag_full", Now, BUILD|STAY;
    CanBuyPotions => "goal_affordable:potions", Now, EARNING|BUILD;
    CanBuyFocus => "goal_affordable:focus", Now, BUILD|STAY;
    Offer => "offer_posted", Now, BUILD;
    Undercut => "line_undercut", Stop, LINES;
    LineDone => "goal_done:line", Stop, LINES;
    LineFailed => "goal_failed:line", Stop, LINES;
    BuffsExpired => "buffs_expired", Stop, REBUFF;
    Joined => "member_joined", Now, 0;
    Left => "member_left", Now, 0;
    PartyOutleveled => "party_outleveled", Now, STAY;
    NeedEnded => "party_need_ended", Now, STAY;
}

#[derive(Debug, Clone, Copy)]
pub struct Context {
    pub member: bool,
    pub craft: bool,
    pub earning: bool,
    pub build: bool,
}
impl Context {
    pub fn crafts_line(id: u32) -> bool {
        matches!(id, 53..=57 | 117 | 118)
    }
    fn heard(self) -> u8 {
        let mut mask = ALL;
        if !self.member {
            mask &= !STAY;
        }
        if !self.craft {
            mask &= !WORKSHOP;
        }
        mask
    }
    fn unheld(self) -> u8 {
        (if self.earning { 0 } else { EARNING }) | (if self.build { 0 } else { BUILD })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub woke: u8,
    pub waits: u16,
    pub changed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mind {
    pub woken: u8,
    pub waiting: u16,
    pub offer: u32,
}
impl Default for Mind {
    fn default() -> Self {
        Self {
            woken: FIRST,
            waiting: 0,
            offer: 0,
        }
    }
}

impl Mind {
    #[inline]
    pub fn awake(self, ctx: Context) -> u8 {
        (self.woken | ctx.unheld()) & ctx.heard()
    }
    pub fn raised(self, ctx: Context, decision: u8) -> bool {
        self.awake(ctx) & decision != 0 || self.waiting & planes(decision) != 0
    }

    pub fn raise(&mut self, ctx: Context, event: Event, place: Place, item: u32) -> Change {
        let old = *self;
        let (when, bits) = event.route();
        let bits = bits & ctx.heard();
        if place.hears(when) {
            if bits & BUILD != 0 {
                self.offer = if event == Event::Offer
                    && (self.awake(ctx) & BUILD == 0 || self.offer == item)
                {
                    item
                } else {
                    0
                };
            }
            self.woken |= bits;
        } else {
            self.waiting |= if when == When::Town {
                u16::from(bits) << 8
            } else {
                u16::from(bits)
            };
        }
        Change {
            woke: self.woken & !(old.woken | ctx.unheld()),
            waits: self.waiting & !old.waiting,
            changed: *self != old,
        }
    }

    pub fn stop(&mut self, ctx: Context, place: Place) -> Change {
        if self.waiting == 0 || !place.hears(When::Stop) {
            return Change::default();
        }
        let mask = if place.hears(When::Town) {
            u16::MAX
        } else {
            255
        };
        let released = flatten(self.waiting & mask);
        let woke = released & !self.awake(ctx);
        self.waiting &= !mask;
        self.woken |= released;
        if released & BUILD != 0 {
            self.offer = 0;
        }
        Change {
            woke,
            waits: 0,
            changed: released != 0,
        }
    }

    /// Taking one answer must not suppress a second raise held until town.
    pub fn decide(&mut self, ctx: Context, bits: u8) -> u8 {
        let taken = self.awake(ctx) & bits;
        self.woken &= !bits;
        if bits & BUILD != 0 {
            self.offer = 0;
        }
        taken
    }
    pub fn clear(&mut self, bits: u8) {
        self.woken &= !bits;
        self.waiting &= !planes(bits);
        if bits & BUILD != 0 {
            self.offer = 0;
        }
    }
}
pub fn planes(bits: u8) -> u16 {
    u16::from(bits) * 257
}
pub fn flatten(bits: u16) -> u8 {
    (bits | (bits >> 8)) as u8
}

/// Compare a committed round with its starting snapshot. Planned travel
/// (an earning move or clan errand) is not an involuntary relocation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub dead: bool,
    pub grade: u8,
    pub outleveled: bool,
    pub gear: u64,
    pub clan: i64,
    pub occupation: u64,
    pub risk_deaths: u64,
    pub kills: u64,
    pub stall: u64,
    pub outgrown: u32,
    pub karma: bool,
    pub recovery: u8,
    pub lines: u8,
    pub stores: u64,
}

impl Facts {
    pub fn changes(self, next: Self, planned: bool, mut raise: impl FnMut(Event)) {
        if !self.dead && next.dead {
            raise(Event::Died);
        }
        if self.grade != next.grade {
            raise(Event::GradeChanged);
        }
        if !self.outleveled && next.outleveled {
            raise(Event::Outleveled);
        }
        if self.gear != next.gear {
            raise(Event::GearChanged);
        }
        if self.clan != next.clan {
            raise(Event::ClanChanged);
        }
        if !planned && self.occupation != next.occupation {
            raise(Event::Moved);
        }
        if self.risk_deaths < next.risk_deaths {
            raise(Event::Dangerous);
        }
        if self.kills < next.stall && next.kills >= next.stall || self.outgrown < next.outgrown {
            raise(Event::Stalled);
        }
        if self.karma != next.karma {
            raise(Event::Karma);
        }
        if self.recovery > next.recovery {
            raise(Event::Recovered);
        } else if self.recovery < next.recovery && self.risk_deaths >= next.risk_deaths {
            raise(Event::Dangerous);
        }
        supply_changes(self.lines, next.lines, &mut raise);
        if self.stores != next.stores {
            raise(Event::ClanCall);
        }
    }
}

pub fn supply_changes(from: u8, to: u8, mut raise: impl FnMut(Event)) {
    if from == to {
        return;
    }
    let before = |kind| line_at(i32::from(from), kind);
    let after = |kind| line_at(i32::from(to), kind);
    if before("shots") < LINE_BELOW && after("shots") >= LINE_BELOW {
        raise(Event::LowShots);
    }
    if before("shots") < LINE_OUT && after("shots") == LINE_OUT {
        raise(Event::ShotsOut);
    }
    if before("potions") < LINE_BELOW && after("potions") >= LINE_BELOW {
        raise(Event::LowPotions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MEMBER: Context = Context {
        member: true,
        craft: true,
        earning: true,
        build: true,
    };
    #[test]
    fn missing_plans_are_always_due_and_solo_members_clear_waiting_stays() {
        let mut m = Mind::default();
        let bare = Context {
            member: false,
            craft: false,
            earning: false,
            build: false,
        };
        assert_eq!(m.decide(bare, ALL), FIRST & !WORKSHOP);
        assert_eq!(m.awake(bare), EARNING | BUILD);
        m.raise(MEMBER, Event::GradeChanged, Place::Body, 0);
        assert!(m.raised(MEMBER, STAY));
        m.clear(STAY);
        assert!(!m.raised(MEMBER, STAY));
        assert_eq!(m.stop(bare, Place::Rest).woke, GEAR);
        assert_eq!(m.awake(bare), EARNING | BUILD | GEAR);
    }
    #[test]
    fn a_scheduled_purchase_cannot_mute_a_new_gear_event() {
        let mut m = Mind::default();
        m.clear(ALL);
        m.raise(MEMBER, Event::GearChanged, Place::Work, 0);
        m.raise(MEMBER, Event::Offer, Place::Work, 123);
        assert_eq!(m.offer, 123);
        assert_eq!(m.decide(MEMBER, BUILD), BUILD);
        assert_eq!(m.stop(MEMBER, Place::Rest).woke, 0);
        assert_eq!(m.stop(MEMBER, Place::Visit).woke, EARNING | BUILD | GEAR);
        assert_eq!(m.offer, 0);
        assert_eq!(m.stop(MEMBER, Place::Visit).woke, 0);
    }
}
