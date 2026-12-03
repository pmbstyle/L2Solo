const Rules = require('./Rules');
const cache = new WeakMap();
const ids = [Rules.SEAL, Rules.HEADQUARTERS];
let runtime;

function available(actor) {
    if (!actor || actor.fetchKind || !(runtime ||= require('./Runtime')).enabled()) return [];
    if ((actor.session?.botSession || String(actor.session?.accountId || '').startsWith('bot_'))
        && !runtime.admitsBot(actor)) return [];
    const clanId = Number(actor.fetchClanId?.() || 0);
    if (!clanId) return [];
    const clan = invoke('GameServer/Clan/ClanService').findById(clanId);
    if (!clan || Number(clan.leaderId) !== Number(actor.fetchId()) || Number(clan.level) < Rules.MIN_CLAN_LEVEL) return [];

    if (!cache.has(actor)) {
        const Model = invoke('GameServer/Model/Skill');
        const definitions = invoke('GameServer/DataCache').skills || [];
        const skills = ids.flatMap(id => {
            const definition = definitions.find(row => row.selfId === id);
            if (!definition) return [];
            const { levels, ...fields } = definition;
            return [new Model({ ...utils.crushOb(fields), ...levels[0] })];
        });
        if (skills.length !== ids.length) return skills;
        cache.set(actor, skills);
    }
    return cache.get(actor);
}

function summonMaterialShortage(actor) {
    const stock = id => actor.backpack.fetchItemFromSelfId(id)?.fetchAmount() || 0;
    const shortage = (id, required, purpose) => {
        if (!id || !required || stock(id) >= required) return null;
        const item = require('../Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, id);
        return `${required} ${item?.template?.name || id} (has ${stock(id)})${purpose}`;
    };
    const summon = actor.summon;
    let missing;
    if (summon && !summon.isDead() && Rules.SIEGE_SUMMONS.includes(summon.fetchSummonSkillId())) {
        if (!(summon.summonNextItemConsumeTime >= 0)) return null;
        missing = shortage(summon.summonItemConsumeId, summon.summonItemConsumeCount, ' for upkeep');
    } else {
        const casting = actor.attack?.activeCast?.skill;
        const deploying = Rules.SIEGE_SUMMONS.includes(casting?.fetchSelfId());
        const learned = Rules.SIEGE_SUMMONS.map(id => actor.skillset.fetchSkill(id)).filter(Boolean);
        const skill = deploying ? casting : learned.find(skill => stock(skill.fetchItemConsumeId()) >= skill.fetchItemConsumeCount()) || learned[0];
        if (!skill) return null;
        missing = [!deploying && shortage(skill.fetchItemConsumeId(), skill.fetchItemConsumeCount(), ''),
            shortage(skill.fetchOngoingItemConsumeId(), skill.fetchOngoingItemConsumeCount(), ' for upkeep')].filter(Boolean).join(', ');
    }
    return missing ? `${actor.fetchName()} needs ${missing}.` : null;
}

module.exports = {
    summonMaterialShortage,
    available,
    find: (actor, id) => ids.includes(Number(id)) ? available(actor).find(skill => skill.fetchSelfId() === Number(id)) : undefined
};
