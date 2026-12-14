const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyBuffTables', 'botPartyBuffNormalize', 'botPartyBuffRaidRecoveryFamilies',
    'botPartyBuffCanTarget', 'botPartyBuffIsUseful', 'botPartyBuffBuild'
])();
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const ClassPolicy = invoke('GameServer/Bot/AI/BotClassPolicy');
const Effects = invoke('GameServer/Effects/EffectStore');
const { hasEquippedShield } = invoke('GameServer/Bot/AI/PartyClassTactics');

const toTable = (arr) => Object.assign(Object.create(null), Object.fromEntries(arr.map((e) => [e.key, e.value])));
const TABLES = addon.botPartyBuffTables();
const aliases = toTable(TABLES.aliases);
const stackFamilies = toTable(TABLES.stackFamilies);
const situational = toTable(TABLES.situational);

const normalizedKeys = new Map();
function normalize(value) {
    const key = String(value || '');
    const cached = normalizedKeys.get(key);
    if (cached !== undefined) return cached;
    const normalized = addon.botPartyBuffNormalize(key);
    if (normalizedKeys.size >= 2048) normalizedKeys.clear();
    normalizedKeys.set(key, normalized);
    return normalized;
}

function family(key, stackFamily = null) {
    if (stackFamily) return stackFamilies[stackFamily] || `stack:${stackFamily}`;
    const norm = normalize(key);
    return aliases[norm] || norm;
}

const raidRecoveryFamilies = (actor) => addon.botPartyBuffRaidRecoveryFamilies(Roles.usesCasterWeaponCombat(actor));

function canTarget(actor, effect) {
    if (effect !== 'advanced_block' && effect !== 'bless_shield') return true;
    let hasShield;
    if (actor?.backpack?.fetchEquippedArmors) hasShield = Boolean(hasEquippedShield(actor));
    else if (actor?.inventory) hasShield = Boolean(invoke('GameServer/Bot/Population/ColdCombatProfile').hasEquippedShield(actor));
    else if (effect !== 'advanced_block' && actor?.backpack?.fetchItems) {
        hasShield = actor.backpack.fetchItems().some((i) => i.fetchEquipped?.() && Number(i.fetchSlot?.()) === 8);
    }
    return addon.botPartyBuffCanTarget(effect, hasShield);
}

const MIGHT_CHECK = new Set([
    'dance_of_warrior', 'dance_of_fire', 'dance_of_fury', 'dance_of_inspiration',
    'song_of_hunter', 'dance_of_light', 'prophecy_of_fire', 'prophecy_of_wind'
]);
const SHORTCUT_KEYS = new Set([
    'decrease_weight', 'kiss_of_eva', 'berserker_spirit',
    'dance_of_mystic', 'dance_of_concentration', 'wild_magic'
]);
const SHORTCUT_EFFECTS = new Set(['dance_of_shadow', 'touch_of_life', 'prophecy_of_water', 'dance_of_siren']);
const CASTER_SKIP_PHYS = new Set(['might', 'haste', 'focus', 'death_whisper', 'guidance', 'vampiric_rage']);

function useful(actor, skill, context = {}) {
    const rawEffect = String(skill.fetchSemantic?.()?.effect || '');
    const effect = normalize(rawEffect);
    const key = family(effect);
    if (!canTarget(actor, key)) return false;
    const tag = situational[key];
    if (tag && context[tag] !== true) return false;
    const role = String(Roles.inferRole(actor) || '');
    const roleClassId = Roles.roleClassId(actor);
    const hasWeapon = [49, 50, 51, 52].includes(roleClassId) && Boolean(actor.backpack?.fetchEquippedWeapon?.());
    const hasMeleeWeapon = hasWeapon ? Boolean(Roles.hasMeleeWeapon(actor)) : false;
    const usesCasterWeaponCombat = Boolean(Roles.usesCasterWeaponCombat(actor));
    const caster = usesCasterWeaponCombat || (hasWeapon && !hasMeleeWeapon);
    const mightCheck = MIGHT_CHECK.has(key) || MIGHT_CHECK.has(effect);
    const skipPolicy = SHORTCUT_KEYS.has(key) || SHORTCUT_EFFECTS.has(effect)
        || (CASTER_SKIP_PHYS.has(key) && (role === 'healer' || role === 'buffer') && caster);
    const classMight = mightCheck && !caster ? ClassPolicy.buffUseful(actor, 'might') : null;
    const classKey = !mightCheck && !skipPolicy ? ClassPolicy.buffUseful(actor, key) : null;
    return addon.botPartyBuffIsUseful({
        effectRaw: rawEffect, canTargetOk: true, contextTags: tag ? [tag] : [], role,
        roleClassId: Number.isInteger(roleClassId) ? roleClassId : undefined,
        usesCasterWeaponCombat, hasEquippedWeapon: hasWeapon, hasMeleeWeapon,
        classPolicyMight: typeof classMight === 'boolean' ? classMight : undefined,
        classPolicyKey: typeof classKey === 'boolean' ? classKey : undefined
    });
}

function build(members, providers, context, api) {
    const actors = members.map((m) => m.actor).filter((a) => a && !a.isDead?.() && !a.state?.fetchDead?.());
    const partyActors = new Set(actors);
    const activeSummon = typeof api?.activeSummon === 'function'
        ? api.activeSummon : ((a) => invoke('GameServer/Npc/SummonControl').activeSummon(a));
    for (const actor of actors) {
        const summon = activeSummon(actor);
        if (summon) partyActors.add(summon);
    }

    const actorList = [], actorIndex = new Map(), actorInputs = [];
    const init = (actor) => {
        const existing = actorIndex.get(actor);
        if (existing !== undefined) return existing;
        const idx = actorList.length;
        actorList.push(actor);
        actorIndex.set(actor, idx);
        actorInputs.push({
            inPartyActors: partyActors.has(actor),
            effects: api.effects(actor).map((e) => ({
                key: String(e.key || ''), stackFamily: e.stackFamily ? String(e.stackFamily) : undefined,
                includedInBuffCount: Boolean(Effects.includedInBuffCount(e)),
                dispellable: e.dispellable !== false, isBuff: e.type === 'buff', isDebuff: e.type === 'debuff'
            }))
        });
        return idx;
    };
    actors.forEach(init);
    const partyActorCount = actorList.length;

    const skills = providers.filter((p) => p && !p.isDead?.() && !p.state?.fetchDead?.())
        .flatMap((provider) => api.skills(provider).map((skill) => ({ provider, skill, aura: api.recipients(members, provider, skill) })));

    const rawCandidates = [], distinctGroups = new Set();
    for (const { provider, skill, aura } of skills) {
        const sem = skill.fetchSemantic(), isAura = Boolean(api.isAura(skill));
        if (isAura && !aura.length) continue;
        const group = family(sem.effect, sem.stackFamily);
        for (const recipients of (aura.length ? [aura] : actors.map((a) => [a]))) {
            if (group === 'berserker_spirit' && isAura
                && recipients.some((a) => Roles.inferRole(a) === 'tank' || (a !== provider && Roles.isPartyCasterSupport(a)))) continue;
            const recipientIndices = recipients.map(init);
            const beneficiaries = recipients.filter((a) => api.useful(a, skill, provider, context));
            if (!beneficiaries.length) continue;
            distinctGroups.add(group);
            rawCandidates.push({
                provider, skill, recipients, beneficiaries, group, isAura,
                effectRaw: String(sem.effect || ''), stackFamily: sem.stackFamily ? String(sem.stackFamily) : undefined,
                stackOrder: Number(sem.stackOrder || 0), level: Number(skill.fetchLevel?.() || 1),
                consumedMp: Number(skill.fetchConsumedMp?.() || 0), providerId: Number(provider.fetchId?.() || 0),
                skillSelfId: Number(skill.fetchSelfId?.() || 0), recipientIndices
            });
        }
    }

    const skillRefs = skills.map(({ skill, aura }) => ({
        isAura: Boolean(api.isAura(skill)), effectRaw: String(skill.fetchSemantic().effect || ''),
        stackFamily: skill.fetchSemantic().stackFamily ? String(skill.fetchSemantic().stackFamily) : undefined,
        auraActors: aura.map((a) => actorIndex.get(a)).filter((idx) => idx !== undefined)
    }));
    const groupRanks = new Map([...distinctGroups].sort((a, b) => a.localeCompare(b)).map((g, i) => [g, i]));
    const out = addon.botPartyBuffBuild(
        partyActorCount, actorInputs, skillRefs,
        rawCandidates.map((c, idx) => ({
            skillIdx: idx, groupIdx: 0, isAura: c.isAura, effectRaw: c.effectRaw, stackFamily: c.stackFamily,
            groupLocaleRank: groupRanks.get(c.group) || 0, stackOrder: c.stackOrder, level: c.level,
            consumedMp: c.consumedMp, providerId: c.providerId, skillSelfId: c.skillSelfId,
            recipients: c.recipientIndices, beneficiariesCount: c.beneficiaries.length
        })),
        Boolean(api.preferGroupBuffs), Effects.BUFF_LIMIT, Effects.DEBUFF_RESERVED_SLOTS
    );

    const chosen = out.chosen.map((c) => {
        const orig = rawCandidates[c.skillIdx];
        return {
            provider: orig.provider, skill: orig.skill, key: c.key, group: c.group,
            recipients: orig.recipients, beneficiaries: orig.beneficiaries, priority: c.priority, efficiency: c.efficiency
        };
    });
    return { chosen, selected: new Map(out.selected.map((s) => [actorList[s.actorIdx], new Set(s.keys)])) };
}

module.exports = { build, canTarget, useful, family, normalize, raidRecoveryFamilies };
