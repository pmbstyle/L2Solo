const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanRulesExtAllianceConstants',
    'clanRulesExtAllianceIsChest',
    'clanRulesExtAllianceRitualComplete',
    'clanRulesExtAllianceChestWinningTypes'
]);
const C = loadNative().clanRulesExtAllianceConstants();
const NPC = Object.freeze(C.npc);
const HERBS = Object.freeze(C.herbs.map((h) => Object.freeze(h)));
const ITEMS = Object.freeze(Object.fromEntries(C.items.map((x) => [x.id, x.name])));
const POISON = Object.freeze(C.poison);
const isChest = (selfId) => loadNative().clanRulesExtAllianceIsChest(Number(selfId));
const ritualComplete = (state) => Array.isArray(state?.members)
    && loadNative().clanRulesExtAllianceRitualComplete(state.members.map((m) => Boolean(m?.pledged)));
const chestWinningTypes = (random = Math.random) => loadNative().clanRulesExtAllianceChestWinningTypes(
    Float64Array.from({ length: 5 }, () => Number(random()))
);

module.exports = {
    NPC, HERBS, ITEMS, CHEST_LOCS: C.chestLocs, CHEST_HP: C.chestHp, isChest, POISON,
    ritualComplete, chestWinningTypes, DROP_CHANCE: C.dropChance, BOT_LEVEL: C.botLevel,
    BOT_GAME_MINUTES: C.botGameMinutes, INTERACTION_RADIUS: C.interactionRadius,
    SP_COST: require('./ClanRules').LEVEL_REQUIREMENTS[3].sp, SP_REWARD: C.spReward
};
