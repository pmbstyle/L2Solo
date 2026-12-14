//! Deterministic simulation clock, PRNG, and slotted timing wheel (`#![forbid(unsafe_code)]`, 0 deps).
//!
//! Provides zero-overhead deterministic virtual time (`VirtualClock`), wall clock (`WallClock`),
//! single-seed replayable PRNG (`SimRng`), and a deterministic `TimingWheel` scheduler for
//! accelerated world simulation and future cold/hot Rust simulation engines.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

/// Abstract simulation clock: `WallClock` in live server, `VirtualClock` in accelerated/DST runs.
pub trait SimClock {
    fn now_ms(&self) -> u64;
    fn current_tick(&self) -> u64;
    fn advance_tick(&mut self, dt_ms: u64);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualClock {
    now_ms: u64,
    tick: u64,
}

impl VirtualClock {
    pub const fn new(start_ms: u64) -> Self {
        Self {
            now_ms: start_ms,
            tick: 0,
        }
    }

    pub fn set_now_ms(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }
}

impl SimClock for VirtualClock {
    #[inline(always)]
    fn now_ms(&self) -> u64 {
        self.now_ms
    }

    #[inline(always)]
    fn current_tick(&self) -> u64 {
        self.tick
    }

    #[inline(always)]
    fn advance_tick(&mut self, dt_ms: u64) {
        self.now_ms = self.now_ms.saturating_add(dt_ms);
        self.tick = self.tick.saturating_add(1);
    }
}

#[derive(Debug)]
pub struct WallClock {
    origin: Instant,
    tick: u64,
}

impl WallClock {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
            tick: 0,
        }
    }
}

impl Default for WallClock {
    fn default() -> Self {
        Self::new()
    }
}

impl SimClock for WallClock {
    #[inline(always)]
    fn now_ms(&self) -> u64 {
        self.origin.elapsed().as_millis() as u64
    }

    #[inline(always)]
    fn current_tick(&self) -> u64 {
        self.tick
    }

    #[inline(always)]
    fn advance_tick(&mut self, _dt_ms: u64) {
        self.tick = self.tick.saturating_add(1);
    }
}

/// Deterministic Xoshiro256** PRNG seeded via SplitMix64 (zero OS entropy, 100% replayable).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimRng {
    s: [u64; 4],
}

impl SimRng {
    pub fn from_seed(mut seed: u64) -> Self {
        fn splitmix64(x: &mut u64) -> u64 {
            *x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = *x;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
        Self {
            s: [
                splitmix64(&mut seed),
                splitmix64(&mut seed),
                splitmix64(&mut seed),
                splitmix64(&mut seed),
            ],
        }
    }

    #[inline(always)]
    pub fn next_u64(&mut self) -> u64 {
        let result = (self.s[1].wrapping_mul(5)).rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        result
    }

    /// Returns a uniform double in `[0.0, 1.0)` using the top 53 bits of `next_u64`.
    #[inline(always)]
    pub fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    #[inline(always)]
    pub fn range_u64(&mut self, low: u64, high_exclusive: u64) -> u64 {
        if high_exclusive <= low {
            return low;
        }
        let span = high_exclusive - low;
        let threshold = span.wrapping_neg() % span;
        loop {
            let v = self.next_u64();
            if v >= threshold {
                return low + (v % span);
            }
        }
    }
}

/// Deterministic hierarchical timing wheel with O(1) near-term buckets (`0..WHEEL_SPAN_MS`)
/// and exact overflow ordering for far-horizon timers. Timers at the same deadline fire in
/// strict ascending `timer_id` registration order.
#[derive(Clone, Debug)]
pub struct TimingWheel {
    now_ms: u64,
    next_id: u64,
    near_buckets: Vec<Vec<(u64, u64)>>, // slot -> Vec<(timer_id, token)>
    near_count: usize,
    overflow: BTreeMap<(u64, u64), u64>, // (deadline_ms, timer_id) -> token
    live_deadlines: HashMap<u64, u64>,   // timer_id -> deadline_ms
}

const WHEEL_SLOTS: usize = 4096;
const WHEEL_MASK: usize = WHEEL_SLOTS - 1;
const TICK_SHIFT: u32 = 4; // 16ms resolution per near slot -> 65,536ms (~65.5s) O(1) horizon
const TICK_MS: u64 = 1u64 << TICK_SHIFT;
const WHEEL_SPAN_MS: u64 = (WHEEL_SLOTS as u64) * TICK_MS;

impl TimingWheel {
    pub fn new(start_ms: u64) -> Self {
        Self {
            now_ms: start_ms,
            next_id: 1,
            near_buckets: (0..WHEEL_SLOTS).map(|_| Vec::new()).collect(),
            near_count: 0,
            overflow: BTreeMap::new(),
            live_deadlines: HashMap::new(),
        }
    }

    #[inline]
    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    #[inline]
    pub fn pending_count(&self) -> usize {
        self.live_deadlines.len()
    }

    #[inline]
    fn slot_index(deadline_ms: u64) -> usize {
        ((deadline_ms >> TICK_SHIFT) as usize) & WHEEL_MASK
    }

    /// Schedule `token` to fire after `delay_ms` milliseconds from current `now_ms`.
    /// Returns a unique positive `timer_id` that can be passed to `cancel`.
    pub fn schedule(&mut self, delay_ms: u64, token: u64) -> u64 {
        let timer_id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let deadline = self.now_ms.saturating_add(delay_ms);
        self.live_deadlines.insert(timer_id, deadline);
        let bucket_base = self.now_ms & !(TICK_MS - 1);
        let horizon = bucket_base.saturating_add(WHEEL_SPAN_MS);
        if deadline < horizon {
            let slot = Self::slot_index(deadline);
            self.near_buckets[slot].push((timer_id, token));
            self.near_count += 1;
        } else {
            self.overflow.insert((deadline, timer_id), token);
        }
        timer_id
    }

    /// Cancel a pending timer by ID. Returns `true` if the timer was still pending.
    pub fn cancel(&mut self, timer_id: u64) -> bool {
        let Some(deadline) = self.live_deadlines.remove(&timer_id) else {
            return false;
        };
        if self.overflow.remove(&(deadline, timer_id)).is_some() {
            return true;
        }
        let slot = Self::slot_index(deadline);
        let bucket = &mut self.near_buckets[slot];
        if let Some(pos) = bucket.iter().position(|&(id, _)| id == timer_id) {
            bucket.swap_remove(pos);
            self.near_count = self.near_count.saturating_sub(1);
        }
        true
    }

    /// Advance the wheel to `target_ms` (ignored if `target_ms < now_ms`) and return all
    /// due tokens in exact deterministic `(deadline_ms, timer_id)` order.
    pub fn advance_to(&mut self, target_ms: u64) -> Vec<u64> {
        if target_ms < self.now_ms {
            return Vec::new();
        }
        let prev_bucket = self.now_ms >> TICK_SHIFT;
        let target_bucket = target_ms >> TICK_SHIFT;
        self.now_ms = target_ms;

        let mut due: Vec<(u64, u64, u64)> = Vec::new(); // (deadline_ms, timer_id, token)

        // 1. Drain near buckets swept between prev_bucket..=target_bucket.
        if self.near_count > 0 {
            let bucket_delta = target_bucket.saturating_sub(prev_bucket);
            if bucket_delta >= WHEEL_SLOTS as u64 {
                for slot in 0..WHEEL_SLOTS {
                    if self.near_buckets[slot].is_empty() {
                        continue;
                    }
                    let mut taken = std::mem::take(&mut self.near_buckets[slot]);
                    self.collect_bucket_due(&mut taken, target_ms, &mut due);
                    self.near_buckets[slot] = taken;
                }
            } else {
                let mut b = prev_bucket;
                loop {
                    let slot = (b as usize) & WHEEL_MASK;
                    let mut taken = std::mem::take(&mut self.near_buckets[slot]);
                    if !taken.is_empty() {
                        self.collect_bucket_due(&mut taken, target_ms, &mut due);
                        self.near_buckets[slot] = taken;
                    }
                    if b == target_bucket {
                        break;
                    }
                    b += 1;
                }
            }
        }

        // 2. Drain any due overflow entries.
        let mut overflow_due_keys = Vec::new();
        for (&(deadline, id), &token) in self.overflow.iter() {
            if deadline > target_ms {
                break;
            }
            overflow_due_keys.push((deadline, id, token));
        }
        for (deadline, id, token) in overflow_due_keys {
            self.overflow.remove(&(deadline, id));
            if self.live_deadlines.remove(&id).is_some() {
                due.push((deadline, id, token));
            }
        }

        // 3. Promote overflow entries that now fall inside the new near-term wheel horizon.
        let new_horizon = (self.now_ms & !(TICK_MS - 1)).saturating_add(WHEEL_SPAN_MS);
        let mut promote = Vec::new();
        for (&(deadline, id), &token) in self.overflow.iter() {
            if deadline >= new_horizon {
                break;
            }
            promote.push((deadline, id, token));
        }
        for (deadline, id, token) in promote {
            self.overflow.remove(&(deadline, id));
            if self.live_deadlines.contains_key(&id) {
                let slot = Self::slot_index(deadline);
                self.near_buckets[slot].push((id, token));
                self.near_count += 1;
            }
        }

        due.sort_unstable_by_key(|&(deadline, id, _)| (deadline, id));
        due.into_iter().map(|(_, _, token)| token).collect()
    }

    fn collect_bucket_due(
        &mut self,
        bucket: &mut Vec<(u64, u64)>,
        target_ms: u64,
        due: &mut Vec<(u64, u64, u64)>,
    ) {
        let mut kept = Vec::new();
        for (id, token) in bucket.drain(..) {
            match self.live_deadlines.get(&id).copied() {
                Some(deadline) if deadline <= target_ms => {
                    self.live_deadlines.remove(&id);
                    self.near_count = self.near_count.saturating_sub(1);
                    due.push((deadline, id, token));
                }
                Some(_) => kept.push((id, token)),
                None => {
                    self.near_count = self.near_count.saturating_sub(1);
                }
            }
        }
        *bucket = kept;
    }

    /// Return the earliest pending deadline in ms, or `None` if no timers are pending.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        let mut best: Option<u64> = self.overflow.keys().next().map(|&(d, _)| d);
        if self.near_count > 0 {
            let start_slot = Self::slot_index(self.now_ms);
            for offset in 0..WHEEL_SLOTS {
                let slot = (start_slot + offset) & WHEEL_MASK;
                let bucket = &self.near_buckets[slot];
                if bucket.is_empty() {
                    continue;
                }
                let mut slot_min: Option<u64> = None;
                for &(id, _) in bucket {
                    if let Some(&deadline) = self.live_deadlines.get(&id) {
                        slot_min = Some(match slot_min {
                            Some(cur) => cur.min(deadline),
                            None => deadline,
                        });
                    }
                }
                if let Some(d) = slot_min {
                    best = Some(match best {
                        Some(cur) => cur.min(d),
                        None => d,
                    });
                    break;
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_clock_and_rng_are_deterministic() {
        let mut c = VirtualClock::new(1000);
        c.advance_tick(50);
        c.advance_tick(50);
        assert_eq!(c.now_ms(), 1100);
        assert_eq!(c.current_tick(), 2);

        let mut wc = WallClock::new();
        assert_eq!(wc.current_tick(), 0);
        wc.advance_tick(50);
        assert_eq!(wc.current_tick(), 1);

        // Pin exact SplitMix64 + Xoshiro256** golden stream.
        let mut r1 = SimRng::from_seed(777);
        let mut r2 = SimRng::from_seed(777);
        let expected = [
            0xf12e_f504_b5ff_a129u64,
            0x03e1_3bf4_908c_7cbau64,
            0xdfa7_afc7_9d69_f56au64,
            0xa32b_a474_33c2_9b99u64,
        ];
        for &exp in &expected {
            assert_eq!(r1.next_u64(), exp);
            assert_eq!(r2.next_u64(), exp);
        }
        let unit = r1.next_f64();
        assert!((0.0..1.0).contains(&unit));
    }

    #[test]
    fn timing_wheel_orders_cancels_and_promotes_overflow() {
        let mut wheel = TimingWheel::new(1000);
        let t_late = wheel.schedule(500, 10);
        let t_same_a = wheel.schedule(25, 1);
        let t_same_b = wheel.schedule(25, 2);
        let t_cancel = wheel.schedule(30, 99);
        let t_far = wheel.schedule(200_000, 777);
        assert_eq!(wheel.pending_count(), 5);
        assert_eq!(wheel.next_deadline_ms(), Some(1025));

        assert!(wheel.cancel(t_cancel));
        assert!(!wheel.cancel(t_cancel));
        assert_eq!(wheel.pending_count(), 4);

        // Before 1025 nothing fires.
        assert!(wheel.advance_to(1024).is_empty());
        // At 1025 both t_same_a and t_same_b fire in strict registration order.
        assert_eq!(wheel.advance_to(1025), vec![1, 2]);
        assert_eq!(wheel.pending_count(), 2);

        // Backwards advance is a no-op.
        assert!(wheel.advance_to(1000).is_empty());

        // Advance past 1500 fires t_late; t_far stays pending.
        assert_eq!(wheel.advance_to(1600), vec![10]);
        assert_eq!(wheel.pending_count(), 1);
        assert_eq!(wheel.next_deadline_ms(), Some(201_000));

        // Advance to promote t_far into near wheel, then fire it cleanly.
        assert!(wheel.advance_to(190_000).is_empty());
        assert_eq!(wheel.advance_to(201_000), vec![777]);
        assert_eq!(wheel.pending_count(), 0);
        assert_eq!(wheel.next_deadline_ms(), None);

        // Canceling an already-fired timer returns false.
        assert!(!wheel.cancel(t_late));
        assert!(!wheel.cancel(t_same_a));
        assert!(!wheel.cancel(t_same_b));
        assert!(!wheel.cancel(t_far));
    }
}
