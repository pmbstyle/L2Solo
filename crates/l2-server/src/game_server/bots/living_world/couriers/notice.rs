use super::*;
use crate::game_server::{CHAT_TELL, bots::companions::dialogue::Language, queue_send};
use l2_c4_protocol::game_responses::encode_speak;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Message {
    Task(Duty),
    Return(Stage),
    Delivered(Stage),
    Bingo(u32, u8),
    Revive,
    Town,
    Fee,
    Blocked,
    Recover,
    Landing,
}

impl Message {
    fn text(self, lang: Language) -> String {
        use Message::*;
        let (en, ru) = match self {
            Revive => (
                "My sacrifice is complete. Please resurrect me at the altar.",
                "Жертва принесена. Воскреси меня у алтаря.",
            ),
            Town => (
                "I restarted in town. Continuing my quest assignment.",
                "Я в городе. Продолжаю задание.",
            ),
            Fee => (
                "I need 10,000 Adena to retry Athrea's chest trial.",
                "Для новой попытки у Атреи нужно 10 000 аден.",
            ),
            Blocked => (
                "My quest step is not ready. I will recheck the assignment shortly.",
                "Пока не могу продолжить, скоро попробую ещё раз.",
            ),
            Recover => (
                "I need to recover HP before continuing my assignment.",
                "Сначала восстановлю силы.",
            ),
            Landing => (
                "I cannot find a safe landing near you. Please move to open ground so I can return.",
                "Не могу подойти. Выйди на открытое место.",
            ),
            Task(Duty::Altar) => (
                "I am heading to the altar for the loyalty offering.",
                "Иду к алтарю принести жертву.",
            ),
            Task(Duty::WaitForRitual) => (
                "My sacrifice is complete. Waiting for all three offerings before delivering the symbols.",
                "Жду остальных у алтаря, потом принесу знак верности.",
            ),
            Task(Duty::StartChests) => (
                "I have my herb. Heading to Athrea for Blood of Eva.",
                "Трава у меня. Иду к Атреи за кровью Евы.",
            ),
            Task(Duty::ClaimBlood) => (
                "Four BINGOs. Returning to Athrea for Blood of Eva.",
                "Открыл четыре нужных сундука. Заберу кровь Евы у Атреи.",
            ),
            Task(Duty::Herb(npc)) => {
                let area = ALLIANCE_HERBS
                    .iter()
                    .find(|h| h.npc_id == npc)
                    .map_or("", |h| h.area);
                return if lang.russian {
                    format!("Иду за травой в {area}.")
                } else {
                    format!("Heading to {area} for my herb.")
                };
            }
            Bingo(n, hits) => {
                return if lang.russian {
                    format!("Попытка {n} у Атреи. Удачных сундуков {hits}/4.")
                } else {
                    lang.fill(
                        "Athrea attempt {0}: {1}/4 BINGOs. Still collecting Blood of Eva.",
                        &[n.to_string(), hits.to_string()],
                    )
                };
            }
            Return(Stage::Loyalty) => (
                "I have my Symbol of Loyalty. Returning to hand it to you before the poison trial.",
                "Несу тебе знак верности.",
            ),
            Return(_) => (
                "I have the antidote ingredients. Returning to you now.",
                "Ингредиенты для противоядия у меня. Возвращаюсь.",
            ),
            Delivered(Stage::Loyalty) => (
                "My Symbol of Loyalty is handed over. Waiting for the remaining couriers.",
                "Знак верности передан. Жду начала испытания.",
            ),
            Delivered(_) => (
                "My ingredients are delivered. I am ready to help the party.",
                "Ингредиенты переданы. Снова могу помочь группе.",
            ),
            Task(_) => return String::new(),
        };
        if lang.russian {
            ru.into()
        } else {
            lang.translate(en).into()
        }
    }
}

pub(super) fn report(s: &mut WorldState, i: usize, leader: i64, msg: Message, out: &mut Out) {
    let Some(&conn) = s.char_to_conn.get(&leader) else {
        return;
    };
    let b = &mut s.sim.living.bots[i];
    let Some(m) = &mut b.courier else { return };
    if m.report == Some(msg) {
        return;
    }
    m.report = Some(msg);
    let lang = Language::new(&s.sim.config.bot_population.speech_language, "");
    let text = msg.text(lang);
    if text.is_empty() {
        return;
    }
    let packet = encode_speak(b.id as i32, CHAT_TELL, &b.name, &text);
    queue_send(&mut s.sessions, conn, &packet, out);
}
