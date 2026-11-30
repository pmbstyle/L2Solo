const Rules = require('./Rules');
const cache = new WeakMap();
const ids = [Rules.SEAL, Rules.HEADQUARTERS];

function available(actor) {
    const runtime = require('./Runtime');
    if (!runtime.enabled() || !actor || actor.fetchKind) return [];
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

module.exports = {
    available,
    find: (actor, id) => ids.includes(Number(id)) ? available(actor).find(skill => skill.fetchSelfId() === Number(id)) : undefined
};
