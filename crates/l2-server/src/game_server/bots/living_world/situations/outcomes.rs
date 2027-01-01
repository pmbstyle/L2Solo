//! Shop settlement, gear work and PvP tallying may run on a tentative
//! actor. Collect idempotent facts locally and only notify the live trace
//! when the world accepts the actor. Saves use JS names, never enum ordinals.
use super::*;
const _: () = assert!(Event::EVENTS.len() <= u64::BITS as usize);

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Outcomes(u64);

impl Outcomes {
    fn push(&mut self, event: Event) {
        self.0 |= 1u64 << (event as u8);
    }
    fn events(self) -> impl Iterator<Item = Event> {
        let mut bits = self.0;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let next = bits.trailing_zeros();
            bits &= bits - 1;
            Some(Event::EVENTS[next as usize])
        })
    }
    pub(super) fn restore(values: Option<Value>) -> Self {
        let mut out = Self::default();
        if let Some(Value::Array(values)) = values {
            for v in values {
                if let Some(e) = Event::EVENTS.iter().find(|e| v == e.name()) {
                    out.push(*e);
                }
            }
        }
        out
    }
    pub(super) fn encode<M: SerializeMap>(&self, m: &mut M) -> Result<(), M::Error> {
        if self.0 != 0 {
            m.serialize_entry(
                "nativeOutcomes",
                &self.events().map(Event::name).collect::<Vec<_>>(),
            )?;
        }
        Ok(())
    }
}
impl BotState {
    pub(in crate::game_server::bots::living_world) fn post(&mut self, event: Event) {
        self.decisions.outcomes.push(event);
    }
    pub(in crate::game_server::bots) fn lost_karma(&mut self) {
        self.post(Event::Karma);
    }
    pub(in crate::game_server::bots::living_world) fn flush_outcomes(
        &mut self,
        t: &mut Trace,
        now: i64,
    ) {
        if self.decisions.outcomes.0 == 0 {
            return;
        }
        let pending = std::mem::take(&mut self.decisions.outcomes);
        for event in pending.events() {
            self.signal(t, event, now);
        }
    }
}
