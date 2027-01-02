//! ChatArrivalState timing. A remote invitation waits for a minute after
//! activation. A visible hunter approaches just once, then resumes its work.
//! The caller owns actor identity, offsets, pathfinding and movement packets.
pub const HOLD_DISTANCE: f64 = 450.;
pub const HOLD_MS: u64 = 60_000;
pub const RETARGET_MS: u64 = 1_200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Approach {
    until: Option<u64>,
    next_move: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Expired,
    Dead,
    Retarget,
    Continue,
    Hold,
    Arrived,
}

impl Approach {
    pub fn visible() -> Self {
        Self {
            until: None,
            next_move: 0,
        }
    }
    pub fn timed(&self) -> bool {
        self.until.is_some()
    }
    pub fn expired(&self, now: u64) -> bool {
        self.until.is_some_and(|until| now >= until)
    }
    pub fn remote(now: u64) -> Self {
        Self {
            until: Some(now.saturating_add(HOLD_MS)),
            next_move: 0,
        }
    }

    pub fn advance(&mut self, now: u64, online: bool, dead: bool, distance: f64) -> Step {
        if !online || self.expired(now) {
            return Step::Expired;
        }
        if dead {
            return Step::Dead;
        }
        if distance > HOLD_DISTANCE {
            if now < self.next_move {
                return Step::Continue;
            }
            self.next_move = now.saturating_add(RETARGET_MS);
            return Step::Retarget;
        }
        if self.until.is_some() {
            Step::Hold
        } else {
            Step::Arrived
        }
    }
}
