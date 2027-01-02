//! The provider can disambiguate the speaker's request, never select
//! another person, create an arbitrary amount or choose an unknown spell.
use super::*;

const MAX_CHOICES: usize = 40;

pub(super) fn build(
    world: &LoadedWorldData,
    s: &WorldState,
    cid: u64,
    b: &BotState,
    auth: &Access<'_>,
    text: &str,
) -> Vec<Choice> {
    let line = text.to_lowercase();
    let words: Vec<_> = line
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|v| !v.is_empty())
        .collect();
    let has = |tokens: &str| tokens.split_ascii_whitespace().any(|w| words.contains(&w));
    let contains = |phrases: &[&str]| phrases.iter().any(|p| line.contains(p));
    let mut menu = Vec::new();
    if has("candidates recruits кандидаты свободен свободны позвать пригласить")
        || contains(&[
            "who could join",
            "looking for a party",
            "anyone nearby",
            "кого взять",
            "кто рядом",
            "ищу пати",
        ])
    {
        menu.push(Choice::new(
            Action::ListPartyCandidates,
            "List nearby party candidates",
            Order::Candidates,
        ));
    }
    if !auth.actor.companion {
        if let Some(body) = resources::body(&line, &b.name)
            && let Some(kind) = speech::nearby::requested(body)
            && speech::nearby::available(s, cid, b, kind)
        {
            let (key, description) = match kind {
                Service::Heal => (
                    Action::HealTarget,
                    "Heal the nearby speaker with a learned single-target spell",
                ),
                Service::Buff => (
                    Action::BuffTarget,
                    "Quote useful buffs to the nearby speaker and request payment if needed",
                ),
            };
            menu.push(Choice::new(key, description, Order::Nearby(kind)));
        }
        return menu;
    }
    let leader = auth.caller.leader;
    if leader && let Some(c) = resources::choice(world, s, cid, b, &line) {
        return vec![c];
    }
    let gear = has(
        "equipment loadout upgrade upgrades gear outfit equip экипировка экипировку шмот \
        шмотки надеть надень снаряжение снаряжения",
    );
    if leader && gear {
        menu.push(Choice::new(
            Action::ListSafeLoadouts,
            "List safe equipment upgrades",
            Order::Equipment(gear::Action::Show),
        ));
    }
    // Casual questions, role-playing and reports about other people
    // are never authority to change a stance or start a workflow.
    let directs = has(
        "please kindly пожалуйста прошу можешь можете давай приказываю перейди смени \
        поменяй защищайся соберись подойди вернись подлечи полечи усиль бафни \
        переоденься надень перестань используй назначаю сними возьми выбери стань делай \
        возвращайся переходим прекрати переключись обнови",
    ) || contains(&[
        "can you ",
        "could you ",
        "would you ",
        "i need you to ",
        "i want you to ",
        "let's ",
        "i order ",
        "будь добр",
        "нужна твоя",
        "будь моей",
        "будь моим",
    ]);
    if !directs
        || has("never without cannot нельзя передумал передумала")
        || contains(&[
            "don't ",
            "do not ",
            "not to ",
            "не надо",
            "не нужно",
            "отмени команду",
        ])
    {
        return menu;
    }

    if has(
        "restore mend patch healing лечи лечение подлечи подлечить здоровье вылечить \
        подхилить",
    ) {
        menu.push(Choice::new(
            Action::HealTarget,
            "Heal the speaker in our party",
            Order::Aid(Service::Heal),
        ));
    }
    if has("buffs buffing bless enhance усиль усилить усиления бафы баффы бафнуть бафни")
        && !has("skip exclude omit stop убери отключи пропусти перестань")
    {
        menu.push(Choice::new(
            Action::BuffTarget,
            "Cast useful party buffs on the speaker",
            Order::Aid(Service::Buff),
        ));
    }
    if !leader {
        return menu;
    }
    if has("rest sit resting recover отдохни отдохнуть отдыхай присядь передохни восстановись")
        && !has("never not нет не")
    {
        menu.push(Choice::new(
            Action::Rest,
            "Rest here until recovered",
            Order::Rest,
        ));
    }
    if gear {
        if has("best optimize strongest лучшее лучший лучшую оптимизируй переоденься")
        {
            menu.push(Choice::new(
                Action::OptimizeEquipment,
                "Equip safe upgrades already in my bag",
                Order::Equipment(gear::Action::Best),
            ));
        }
        if let Some(m) = s.sessions[&cid].bot_dialogue.gear.as_ref()
            && let Some(party) = auth.party.as_ref()
            && let Some((i, item)) = m.mentioned(b.id, party.leader, party.id, &words)
        {
            menu.push(Choice::new(
                Action::EquipCandidate,
                format!("Equip shown option {} ({item})", i + 1),
                Order::Equipment(gear::Action::Pick(i)),
            ));
        }
    }
    let group = has("group party everyone squad all все вся всей отряд группа группой пати всем");
    if has(
        "gather regroup rally assemble соберись соберёмся собирайтесь собраться вместе \
        подтянуться",
    ) && group
    {
        menu.push(Choice::new(
            Action::RegroupParty,
            "Regroup all companions around the leader",
            Order::Motion {
                all: true,
                motion: Motion::Regroup {
                    until: 0,
                    radius: movement::clamp_regroup_radius(None),
                },
            },
        ));
    }
    if has(
        "position stationary remain halt позиции месте ждать остановиться останься \
        оставаться замри остановись",
    ) {
        let (key, meaning) = if group {
            (Action::StayParty, "Hold all companions here")
        } else {
            (Action::StayHere, "Hold my position")
        };
        menu.push(Choice::new(
            key,
            meaning,
            Order::Motion {
                all: group,
                motion: Motion::Hold,
            },
        ));
    }
    if has(
        "closer tag trail return catch вернись вернуться подойди подойти догоняй держись \
        возвращайся рядом следуй следовать",
    ) && !group
    {
        menu.push(Choice::new(
            Action::FollowPlayer,
            "Resume following the leader",
            Order::Motion {
                all: false,
                motion: Motion::Follow,
            },
        ));
    }
    if has("hunting hunt hitting охоту охотиться охоте качаться") {
        menu.push(Choice::new(
            Action::Hunt,
            "Resume hunting with the party without leaving it",
            Order::Motion {
                all: false,
                motion: Motion::Follow,
            },
        ));
    }
    let mut combat = |action, meaning: String, value| {
        if menu.len() < MAX_CHOICES {
            menu.push(Choice::new(action, meaning, Order::Combat(value)));
        }
    };
    if has(
        "stance mode style defense defence defensively defensive cautious attack \
        aggressive aggressively ranged distance balanced стойку стойка стиль режим \
        обороняться оборонительный оборонительную защищайся защитную защиту дистанции \
        агрессивно агрессивную дальнюю обычную осторожнее",
    ) {
        for (i, name) in OVERLAY_STANCES.iter().enumerate() {
            combat(
                Action::SetCombatStance,
                format!("Use {name} combat stance"),
                policy::Change::Stance(i as i32),
            );
        }
    }
    if has(
        "pull pulls puller pulling lure пул пулера пулером пулить пулинг агрить \
        выманивать мобов заводи заводить",
    ) {
        for (mode, desc) in [
            (Pull::Auto, "Let companions pull automatically"),
            (Pull::Leader, "Only the leader may pull"),
            (Pull::Off, "Disable pulls"),
        ] {
            combat(
                Action::SetPullPolicy,
                desc.into(),
                policy::Change::Pull(mode),
            );
        }
        combat(
            Action::AssignPuller,
            "Assign me as the puller".into(),
            policy::Change::Pull(Pull::Member(b.id)),
        );
        combat(
            Action::UnassignPuller,
            "Release my pull assignment".into(),
            policy::Change::Release,
        );
        combat(
            Action::StopPullingAndReturn,
            "Stop pulling and return to the leader".into(),
            policy::Change::Return,
        );
    }
    let Some(p) = b.profile.as_ref() else {
        return menu;
    };
    let named = |id: u32, name: &str| {
        words.iter().any(|s| s.parse::<u32>() == Ok(id))
            || !name.is_empty() && line.contains(&name.to_lowercase())
    };
    for a in &p.tactics.attacks {
        let id = a.skill.skill_id;
        let name = world.skill_def(id).map_or("", |v| v.name.as_str());
        if !named(id, name) {
            continue;
        }
        for weight in [-15., 15.] {
            combat(
                Action::SetSkillPriority,
                format!("Set #{id} {name} priority to {weight:+}"),
                policy::Change::Priority(id, weight),
            );
        }
        combat(
            Action::ClearSkillPriority,
            format!("Clear #{id} {name} priority"),
            policy::Change::Clear(id),
        );
    }
    for spell in p.tactics.buffs.iter().filter(|v| !v.self_only) {
        let t = &spell.template;
        if !named(t.id, &t.name) {
            continue;
        }
        for deny in [true, false] {
            let op = if deny { "Exclude" } else { "Allow" };
            combat(
                Action::SetBuffPolicy,
                format!("{op} {} in my party buff rotation", t.name),
                policy::Change::Buff(deny, t.id.to_string()),
            );
        }
    }
    menu
}
