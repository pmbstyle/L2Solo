//! Player-led companions only warn in the field. Weight and occupied
//! slots share a ten-percent warning band for each leader.
use super::*;
use crate::game_server::party;
use l2_c4_protocol::game_responses::encode_speak;

#[derive(Clone, Copy)]
pub(super) struct Burden {
    percent: f64,
    weight: bool,
    pub heavy: bool,
}

impl Burden {
    fn new(slots: i64, load: f64, limit: usize, max: f64) -> Self {
        let mass = if max > 0. { 100. * load / max } else { 0. };
        let space = 100. * slots.max(0) as f64 / limit.max(1) as f64;
        Self {
            percent: mass.max(space).min(100.),
            weight: mass >= space,
            heavy: mass >= 50.,
        }
    }
    pub fn of(world: &LoadedWorldData, b: &BotState) -> Option<Self> {
        let (slots, load, limit, max) = b.inventory_limits(world)?;
        Some(Self::new(slots, load, limit, max))
    }

    fn warning(self, last: &mut u8, city: bool) -> bool {
        if self.percent <= 60. {
            *last = 0;
            return false;
        }
        let band = self.percent as u8 / 10;
        if city || *last >= band {
            return false;
        }
        *last = band;
        true
    }

    pub fn tell(
        self,
        s: &mut WorldState,
        leader: i64,
        id: i64,
        visit: &mut Visit,
        city: bool,
        out: &mut Vec<OutboundCmd>,
    ) {
        let prior = visit.band;
        if !self.warning(&mut visit.band, city) {
            return;
        }
        let language = &s.sim.config.bot_population.speech_language;
        let words = bots::companions::dialogue::Language::new(language, "");
        let pct = self.percent as u8;
        let line = match (words.russian, self.weight) {
            (true, true) => format!("У меня загрузка {pct}%. Зайдём в город, чтобы я разгрузился?"),
            (true, false) => {
                format!("Инвентарь заполнен на {pct}%. Зайдём в город, чтобы я разгрузился?")
            }
            (false, weight) => words.fill(
                "I've used {0}% of {1}. Can we head to town so I can unload?",
                &[
                    pct.to_string(),
                    words
                        .translate(if weight {
                            "my carry weight limit"
                        } else {
                            "my inventory slots"
                        })
                        .into(),
                ],
            ),
        };
        let l = &s.sim.living;
        let b = &l.bots[l.by_id[&id]];
        let packet = encode_speak(id as i32, party::CHAT_PARTY, &b.name, &line);
        if party::relay_bot_reply(s, id, leader, &packet, out) {
            s.sim.living.work.capacity_warnings += 1;
        } else {
            visit.band = prior;
        }
    }
}

#[test]
fn field_warning_tracks_the_higher_metric_without_chattering() {
    let mut last = 0;
    let mut notify =
        |slots, load, town| Burden::new(slots, load, 100, 100.).warning(&mut last, town);
    assert!(!notify(60, 59., false));
    assert!(!notify(35, 60.5, true));
    assert!(notify(35, 60.5, false));
    assert!(!notify(69, 62., false));
    assert!(notify(70, 63., false));
    assert!(!notify(61, 66., false));
    assert!(notify(31, 80., false));
    assert!(notify(100, 120., false));
    assert!(!notify(0, 100., false));
    assert!(!notify(42, 45., false));
    assert!(notify(64, 54., false));
}
