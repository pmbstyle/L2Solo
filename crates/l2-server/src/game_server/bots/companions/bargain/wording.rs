use super::*;
fn phrase(lang: Language, en: &str, ru: &str) -> String {
    if lang.russian {
        ru.into()
    } else {
        lang.translate(en).into()
    }
}

pub(super) fn help(lang: Language, buy: bool) -> String {
    if buy {
        phrase(
            lang,
            "Tell me: sell Item Name x1 for 500 Adena. I can negotiate only listed items.",
            "Напиши «продам название предмета x1 за 500 аден». Покупаю только по списку.",
        )
    } else {
        phrase(
            lang,
            "Tell me: offer 500 Adena for Item Name x1. I can negotiate only listed stock.",
            "Напиши «куплю название предмета x1 за 500 аден». Торгуюсь только по товарам на витрине.",
        )
    }
}
pub(super) fn status(lang: Language, shop: &AfkBotShop) -> String {
    let lines = shop
        .lines
        .iter()
        .filter(|l| l.count > 0)
        .map(|l| {
            if lang.russian {
                format!("{} × {} по {} аден", l.name, l.count, l.price)
            } else {
                lang.fill(
                    "{0}x {1} at {2} Adena each",
                    &[l.count.to_string(), l.name.clone(), l.price.to_string()],
                )
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    if lines.is_empty() {
        return expired(lang);
    }
    if lang.russian {
        format!("Сейчас на витрине {lines}.")
    } else {
        lang.fill(
            "My shop currently lists {0}. Send me a price offer to change a listing.",
            &[lines],
        )
    }
}
pub(super) fn expired(lang: Language) -> String {
    phrase(
        lang,
        "That offer has changed. Check my shop and send a new price.",
        "Предложение устарело. Проверь лавку и предложи цену заново.",
    )
}
pub(super) fn funds(lang: Language) -> String {
    phrase(
        lang,
        "I cannot fund that price now. Check my shop and try again.",
        "Не хватает денег или места для остатка. Условия лавки прежние.",
    )
}
pub(super) fn busy(lang: Language) -> String {
    phrase(
        lang,
        "I am busy. Try again in a moment.",
        "Сейчас занят. Повтори чуть позже.",
    )
}
pub(super) fn declined(lang: Language) -> String {
    phrase(
        lang,
        "No deal. My shop keeps its current price.",
        "Хорошо, цена остаётся прежней.",
    )
}
pub(super) fn invalid(lang: Language) -> String {
    phrase(
        lang,
        "Offer a positive whole quantity and a whole Adena price per item.",
        "Не подходит. Нужна целая цена в аденах за штуку в пределах торга.",
    )
}
pub(super) fn fixed(lang: Language) -> String {
    phrase(
        lang,
        "Accept or decline the current offer first.",
        "Сначала прими или отклони текущее предложение.",
    )
}
pub(super) fn offer(lang: Language, buy: bool, item: &str, q: Quote, accepted: bool) -> String {
    let count = q.count.to_string();
    let unit = q.unit.to_string();
    let total = (q.unit * q.count).to_string();
    if lang.russian {
        let verb = if buy { "Куплю" } else { "Продам" };
        if accepted {
            return format!("Договорились. В лавке теперь {item} × {count} по {unit} аден.");
        }
        return format!(
            "{verb} {item} × {count} за {total} аден. Напиши «да» или предложи другую цену."
        );
    }
    match (buy, accepted) {
        (true, true) => lang.fill(
            "Deal. My buy shop now offers {0} Adena each for {1}x {2}.",
            &[unit, count, item.into()],
        ),
        (false, true) => lang.fill(
            "Deal. My shop now lists {0}x {1} for {2} Adena each.",
            &[count, item.into(), unit],
        ),
        (true, false) => lang.fill(
            "I can pay {0} Adena for {1}x {2}. Reply accept, or send another offer.",
            &[total, count, item.into()],
        ),
        (false, false) => lang.fill(
            "I can do {0} Adena for {1}x {2}. Reply accept, or send another offer.",
            &[total, count, item.into()],
        ),
    }
}
