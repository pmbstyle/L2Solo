//! A numbered offer is owned by this connection and character. Never parse
//! coordinates or world ids out of free text or a model reply.
use super::{Channel, Language, WorldState};
use crate::game_server::bots::companions::social;

enum Request {
    List,
    Move(usize),
    Release,
}
fn parse(text: &str) -> Option<Request> {
    let t = text
        .trim()
        .trim_end_matches(['?', '!', '.'])
        .trim()
        .to_lowercase();
    if matches!(
        t.as_str(),
        "hunt spots"
            | "hunting spots"
            | "list hunting spots"
            | "места охоты"
            | "куда на охоту"
            | "где поохотиться"
    ) {
        return Some(Request::List);
    }
    if matches!(
        t.as_str(),
        "cancel hunt order"
            | "choose your own spot"
            | "отмена охоты"
            | "отмени место охоты"
            | "выбирай место сам"
    ) {
        return Some(Request::Release);
    }
    let input = [
        "hunt spot ",
        "go to spot ",
        "место охоты ",
        "на точку ",
        "охота ",
    ]
    .into_iter()
    .find_map(|k| t.strip_prefix(k))?;
    let n = input.trim().trim_start_matches('#').parse::<usize>().ok()?;
    Some(Request::Move(n.checked_sub(1).unwrap_or(usize::MAX)))
}

pub(in crate::game_server::bots::companions) fn answer(
    state: &mut WorldState,
    cid: u64,
    id: i64,
    channel: Channel,
    text: &str,
) -> Option<String> {
    run(state, cid, id, channel, text, parse(text)?)
}

pub(super) fn selection(text: &str) -> Option<usize> {
    if let Request::Move(i) = parse(text)? {
        Some(i)
    } else {
        None
    }
}

pub(super) fn move_to(
    state: &mut WorldState,
    cid: u64,
    id: i64,
    channel: Channel,
    text: &str,
    index: usize,
) -> Option<String> {
    run(state, cid, id, channel, text, Request::Move(index))
}

fn run(
    state: &mut WorldState,
    cid: u64,
    id: i64,
    channel: Channel,
    text: &str,
    req: Request,
) -> Option<String> {
    if !matches!(channel, Channel::Local | Channel::Tell) {
        return None;
    }
    let s = state.sessions.get(&cid)?;
    let player = s.actor.as_ref()?.char_id;
    let now = state.epoch_now_ms();
    let ru = Language::new(&state.sim.config.bot_population.speech_language, text).russian;
    let say = |en: &str, rus: &str| if ru { rus.to_owned() } else { en.to_owned() };
    let l = &state.sim.living;
    let b = &l.bots[*l.by_id.get(&id)?];
    let (enemy, _, hostility) = social(state, cid, b);
    if enemy
        || hostility >= 8.
        || state.char_to_conn.contains_key(&id)
        || state.char_to_conn.get(&player) != Some(&cid)
        || b.dead
        || b.hp <= 0.
    {
        return Some(say("I can't do that.", "Не могу это сделать."));
    }
    let busy = || {
        say(
            "I can't change hunting grounds now.",
            "Сейчас не могу сменить место охоты.",
        )
    };
    if matches!(req, Request::Release) {
        let done = state.sim.living.release_hunt_order(id, player);
        state.sessions.get_mut(&cid)?.bot_dialogue.fields = None;
        return Some(if done {
            say(
                "I'll pick my next hunting ground.",
                "Дальше сам выберу место охоты.",
            )
        } else {
            say(
                "I have no hunt order from you.",
                "У меня нет твоего приказа на охоту.",
            )
        });
    }
    if !s.known_bots.contains(&id) {
        return Some(say(
            "Ask me in person to change hunting grounds.",
            "Подойди ко мне, чтобы выбрать место охоты.",
        ));
    }
    match req {
        Request::List => {
            let offer = l.offer_fields(player, id, now);
            let session = &mut state.sessions.get_mut(&cid)?.bot_dialogue;
            session.fields = offer;
            let Some(menu) = session.fields.as_mut() else {
                return Some(busy());
            };
            let mut line = say(
                "Use 'hunt spot 1' to pick a spot. ",
                "Выбери место командой «охота 1». ",
            );
            let mut shown = 0;
            for (i, p) in menu.places.iter().enumerate() {
                let name = p.mob.chars().take(30).collect::<String>();
                let entry = format_args!(
                    "{}. {} ({}–{}, {}) ",
                    i + 1,
                    name,
                    p.low,
                    p.high,
                    p.distance
                );
                if !super::append_choice(&mut line, entry) {
                    break;
                }
                shown += 1;
            }
            menu.places.truncate(shown);
            Some(line.trim_end().to_owned())
        }
        Request::Move(i) => {
            let no_menu = || {
                say(
                    "Ask me for 'hunt spots' again.",
                    "Сначала спроси «места охоты».",
                )
            };
            let slot = &mut state.sessions.get_mut(&cid)?.bot_dialogue.fields;
            if slot
                .as_ref()
                .is_none_or(|menu| menu.id != id || i >= menu.places.len())
            {
                return Some(no_menu());
            }
            let offer = slot.take()?;
            let Some(action) = state.sim.living.order_field(&offer, i, player, id, now) else {
                return Some(busy());
            };
            let name = &offer.places[i].mob;
            Some(if action == "stay" {
                say(
                    &format!("I'll keep hunting here ({name})."),
                    &format!("Останусь здесь ({name})."),
                )
            } else {
                say(
                    &format!("Heading to the {name} hunting ground."),
                    &format!("Иду на охоту ({name})."),
                )
            })
        }
        Request::Release => unreachable!(),
    }
}
