//! Shared JS voice profiles and catalogues. A single history per world
//! prevents the whole population from reciting the same line in sequence.
use super::*;
use crate::game_server::bots::companions::dialogue::Language;
use l2_bot_ai_core::dialogue_policy::{self as js, VoiceEngine, VoiceTemplateIn, VoiceTraits};
use l2_bot_ops_core::speech_templates::find_voice;

pub(super) fn profile(b: &BotState) -> (VoiceTraits, Option<&'static str>) {
    let t = b.persona.map_or([0.5; 7], |p| p.traits.to_array());
    let [
        sociability,
        commitment,
        caution,
        ambition,
        assertiveness,
        empathy,
        resilience,
    ] = t;
    (
        VoiceTraits {
            sociability,
            commitment,
            caution,
            ambition,
            assertiveness,
            empathy,
            resilience,
        },
        b.persona.map(|p| p.drive),
    )
}

pub(super) fn welcome_weight(b: &BotState) -> f64 {
    let (traits, drive) = profile(b);
    js::voice_style_weight(traits, drive, "social") + js::voice_style_weight(traits, drive, "warm")
}

pub(in crate::game_server::bots) fn line(
    state: &mut WorldState,
    speaker: i64,
    key: &str,
    values: &[(String, String)],
    excluded: &[String],
    seed: u64,
) -> Option<String> {
    let lang = Language::new(&state.sim.config.bot_population.speech_language, "");
    let l = &mut state.sim.living;
    let b = &l.bots[*l.by_id.get(&speaker)?];
    let (traits, drive) = profile(b);
    let entries = if lang.russian {
        russian(key).or_else(|| find_voice(key))
    } else {
        find_voice(key)
    }
    .or_else(|| match key {
        "global.pvp" => Some(
            &[
                (
                    "social",
                    "Watch out for {name}. Attacked us while we were hunting.",
                ),
                ("careful", "{name} just jumped me. Be careful out here."),
            ][..],
        ),
        "local.pvp" => Some(
            &[
                ("direct", "You picked the wrong fight, {name}."),
                ("careful", "{name}, back off. We didn't ask for this."),
            ][..],
        ),
        _ => None,
    })?;
    let templates: Vec<_> = entries
        .iter()
        .map(|&(style, t)| VoiceTemplateIn {
            style: style.into(),
            raw_template: t.into(),
            localized_template: lang.translate(t).into(),
        })
        .collect();
    let engine: &mut VoiceEngine = &mut l.chatter.voices;
    let text = engine.select_line(
        key,
        &templates,
        traits,
        drive,
        values,
        excluded,
        roll(seed ^ speaker as u64),
    );
    (!text.is_empty() && !text.contains(['{', '}'])).then_some(text)
}

fn russian(key: &str) -> Option<&'static [(&'static str, &'static str)]> {
    Some(match key {
        "party.raid.health" => &[
            ("calm", "У босса {hp}%. Идём ровно."),
            ("driven", "Осталось {hp}%, давим!"),
            ("careful", "{hp}%. Держим темп."),
        ],
        "party.raid.finish" => &[
            ("driven", "Ещё {hp}%! Дожимаем!"),
            ("careful", "Осталось {hp}%. Аккуратнее под конец."),
        ],
        "party.raid.last-push" => &[
            ("social", "Всего {hp}%, ребят, ещё чуть-чуть!"),
            ("direct", "{hp}%, добиваем!"),
        ],
        "party.raid.tank" => &[
            ("calm", "Босс на мне, бейте."),
            ("direct", "Держу его, наваливайте!"),
        ],
        "party.raid.mana-ok" => &[
            ("warm", "Маны хватает, лечу."),
            ("calm", "С маной пока порядок."),
        ],
        "party.raid.mana-low" => &[
            ("careful", "Маны мало, не ловите лишний урон."),
            ("direct", "Мана на исходе. Осторожнее."),
        ],
        "party.raid.victory" => &[
            ("social", "Положили! Всем спасибо!"),
            ("calm", "Босс упал. Хороший бой."),
        ],
        "party.raid.victory-reply" => &[
            ("warm", "Отлично сработали!"),
            ("calm", "Уф, можно выдохнуть."),
        ],
        "clan.joined" => &[
            (
                "social",
                "Всем привет! Спасибо, что приняли. Кто сейчас на охоту?",
            ),
            ("warm", "Привет, клан! Спасибо за приглашение."),
            ("reserved", "Всем привет!"),
        ],
        "clan.welcome" => &[
            ("social", "Привет, {name}! Куда идёшь качаться?"),
            ("warm", "Добро пожаловать, {name}! Обращайся, если что."),
            ("reserved", "Привет, {name}."),
            ("driven", "{name}, добро пожаловать! Удачной охоты."),
            ("thrifty", "Привет, {name}! Хорошего дропа."),
            ("calm", "Рады тебе, {name}. Осваивайся!"),
        ],
        "clan.goal_gear" => &[
            ("social", "Ищу {item}. Увидите на рынке — маякните!"),
            ("reserved", "Нужен {item}."),
        ],
        "clan.goal_material" => &[
            ("social", "Кто продаёт {item}?"),
            ("thrifty", "Ищу {item} подешевле."),
        ],
        "clan.goal_level" => &[
            ("social", "Добиваю {level} уровень. Кто со мной?"),
            ("reserved", "Качаюсь до {level} уровня."),
        ],
        "clan.goal_adena" => &[
            ("thrifty", "Надо подкопить адены."),
            ("reserved", "Пока коплю адену."),
        ],
        "clan.struggling_solo" => &[
            ("warm", "Что-то часто умираю. Есть у кого место в пати?"),
            ("reserved", "Одному тяжело, возьмёте в группу?"),
        ],
        "clan.struggling_group" => &[
            ("social", "Часто падаем на охоте. Кто может помочь группе?"),
            ("careful", "Нам бы помощь, слишком часто умираем."),
        ],
        "clan.party_help" => &[
            ("warm", "{name}, давай с нами. Место есть!"),
            ("social", "{name}, пойдём качаться вместе!"),
        ],
        "clan.warehouse" => &[
            ("warm", "Забрал {item} со склада клана, спасибо!"),
            ("reserved", "Взял {item} со склада клана."),
        ],
        "global.death" => &[
            ("weary", "Снова в город. Ну и охота сегодня."),
            ("careful", "Надо было отступить на одного моба раньше."),
            (
                "daring",
                "Да уж. Проверил, сколько могу затащить. На одного меньше.",
            ),
        ],
        "global.break" => &[
            ("social", "Кто ещё сегодня качается с перерывами?"),
            (
                "reserved",
                "Сяду на минутку, никуда этот уровень не денется.",
            ),
            (
                "driven",
                "Каждый раз говорю себе «ещё один моб» и сижу до утра.",
            ),
        ],
        "global.roads" => &[
            ("thrifty", "Ноги опять сэкономили мне на телепорте."),
            (
                "calm",
                "Люблю пешком ходить. Вечно по дороге что-нибудь нахожу.",
            ),
            ("weary", "Давали бы опыт за дорогу до спота…"),
        ],
        "global.patience" => &[
            ("careful", "Лучше тише качаться, чем потом опыт возвращать."),
            ("driven", "У всех последние проценты так долго тянутся?"),
            (
                "weary",
                "Бывает, целый день ждёшь одну деталь, а падает всё подряд.",
            ),
        ],
        "global.company" => &[
            ("social", "А вы чаще в одиночку качаетесь или с друзьями?"),
            ("warm", "В компании даже дорога на спот веселее."),
            ("reserved", "Иногда проще молча качаться рядом."),
        ],
        "reaction.global.death.reply" => &[
            ("warm", "{name}, держись! Со всеми бывает."),
            ("careful", "{name}, в следующий раз оставь путь для отхода."),
        ],
        "reaction.global.death.close" => &[
            ("calm", "Да, откачаю. Спасибо, {responder}."),
            ("reserved", "Зато теперь знаю, куда не лезть."),
        ],
        "reaction.global.break.reply" => &[
            ("warm", "{name}, главное успеть поесть."),
            ("calm", "А я делаю перерыв, когда кончается мана."),
        ],
        "reaction.global.break.close" => &[
            ("social", "{responder}, хорошая мысль!"),
            ("warm", "Согласен. Пойду за чаем."),
        ],
        "reaction.global.roads.reply" => &[
            ("thrifty", "{name}, на сэкономленное можно сосок докупить."),
            ("reserved", "Я за телепорт. Обратно точно."),
        ],
        "reaction.global.roads.close" => &[
            ("calm", "Обратно посмотрим по настроению."),
            ("weary", "Да уж, сапоги бы сменить."),
        ],
        "reaction.global.patience.reply" => &[
            ("warm", "{name}, у меня так же. Потом вдруг три подряд."),
            ("driven", "{name}, главное не смотреть на часы."),
        ],
        "reaction.global.patience.close" => &[
            ("warm", "Спасибо, {responder}, попробую ещё немножко."),
            ("calm", "Пожалуй, хватит считать."),
        ],
        "reaction.global.company.reply" => &[
            ("social", "С хорошей пати всегда веселее, {name}."),
            ("reserved", "Я обычно один, так спокойнее."),
        ],
        "reaction.global.company.close" => &[
            ("social", "Да, многое от людей зависит."),
            ("warm", "{responder}, главное, чтобы в радость."),
        ],
        "local.rest" => &[
            ("reserved", "Надо передохнуть."),
            ("careful", "Не полезу дальше, пока не отсижусь."),
        ],
        "local.rested" => &[
            ("calm", "Вот теперь можно дальше."),
            ("driven", "Пора снова в бой!"),
        ],
        "local.victory" => &[("calm", "Ну вот и всё."), ("driven", "Ещё одного!")],
        "local.revived" => &[
            ("warm", "Снова на ногах, спасибо!"),
            ("careful", "Во второй раз буду осторожнее."),
        ],
        "town.gear" => &[
            (
                "thrifty",
                "Взял {item} у {seller}. Теперь надо отбить покупку.",
            ),
            ("social", "Наконец-то купил {item} у {seller}!"),
        ],
        "town.price" => &[
            ("thrifty", "Столько за {item}? Я лучше поищу ещё."),
            ("reserved", "Дороговато за {item}."),
        ],
        "reaction.local.gear.reply" => &[
            ("social", "{name}, с обновкой!"),
            ("warm", "{name}, давно присматривался?"),
        ],
        "reaction.local.gear.close" => &[
            ("warm", "Спасибо, {responder}. Пойду проверю в деле."),
            ("reserved", "Ага, давно пора было менять."),
        ],
        "reaction.local.price.reply" => &[
            ("thrifty", "{name}, посмотри на рынке, там бывает дешевле."),
            ("reserved", "Может, подождать, {name}?"),
        ],
        "reaction.local.price.close" => &[
            ("calm", "Да, пока обойдусь."),
            ("thrifty", "Пойду сравню цены."),
        ],
        "reaction.local.rest.reply" => &[
            ("warm", "{name}, ты восстанавливайся, я подожду."),
            ("careful", "Лучше сейчас, чем потом бежать из города."),
        ],
        "reaction.local.rest.close" => &[
            ("warm", "Спасибо, {responder}."),
            ("reserved", "Я ненадолго."),
        ],
        "reaction.local.rested.reply" => &[
            ("social", "{name}, с возвращением!"),
            ("careful", "{name}, не спеши, там ещё один."),
        ],
        "reaction.local.rested.close" => &[
            ("calm", "Да, начну с одного."),
            ("driven", "Пора наверстать."),
        ],
        "reaction.local.victory.reply" => &[
            ("social", "Неплохо, {name}!"),
            ("careful", "{name}, не увлекайся!"),
        ],
        "reaction.local.victory.close" => &[
            ("warm", "Спасибо, {responder}!"),
            ("reserved", "Буду аккуратнее."),
        ],
        "reaction.local.revived.reply" => &[
            ("warm", "С возвращением, {name}."),
            ("careful", "{name}, переведи дух, прежде чем идти дальше."),
        ],
        "reaction.local.revived.close" => &[
            ("warm", "Спасибо, {responder}!"),
            ("reserved", "Ага, посижу немного."),
        ],
        "global.pvp" => &[
            ("social", "Осторожно, {name} нападает на охотников!"),
            ("careful", "На меня напал {name}, будьте начеку."),
        ],
        "local.pvp" => &[
            ("direct", "{name}, не на того напал!"),
            ("careful", "{name}, отстань. Я сюда охотиться пришёл."),
        ],
        _ => return None,
    })
}
