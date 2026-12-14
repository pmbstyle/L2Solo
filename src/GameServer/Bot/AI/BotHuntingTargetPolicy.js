const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiCombatHuntingIsSiegeGuard', 'botAiCombatHuntingIsCastleUtility',
    'botAiCombatHuntingIsQuestMonster', 'botAiCombatHuntingCanHunt'
])();
const BotRaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');

const npcName = (npc) => !npc ? '' : typeof npc.fetchName === 'function' ? String(npc.fetchName() || '')
    : String(npc.name || npc.template?.name || npc.model?.name || npc.model?.template?.name || '');
const clanName = (npc) => !npc ? '' : typeof npc.fetchClanName === 'function' ? String(npc.fetchClanName() || '')
    : String(npc.clanName || npc.clan?.clanName || npc.model?.clanName || npc.model?.clan?.clanName || '');
const npcTitle = (npc) => String(typeof npc?.fetchTitle === 'function' ? npc.fetchTitle()
    : npc?.title || npc?.template?.title || npc?.model?.title || npc?.model?.template?.title || '');

module.exports = {
    npcName, clanName,
    isSiegeGuard: (npc) => addon.botAiCombatHuntingIsSiegeGuard(clanName(npc)),
    isCastleUtility: (npc) => addon.botAiCombatHuntingIsCastleUtility(npcName(npc)),
    isQuestMonster: (npc) => addon.botAiCombatHuntingIsQuestMonster(npcTitle(npc)),
    canHunt: (npc) => !!npc && addon.botAiCombatHuntingCanHunt(Boolean(BotRaidSafety.isProtectedRaidEntity(npc)), npcName(npc), clanName(npc), npcTitle(npc))
};
