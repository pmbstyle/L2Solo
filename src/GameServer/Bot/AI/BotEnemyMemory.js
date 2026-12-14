const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiCombatEnemyMemoryScore', 'botAiCombatEnemyMemoryNormalize', 'botAiCombatEnemyMemoryRecord'
])();
const LIMIT = 3, ATTACK_WINDOW_MS = 60000, KILL_WEIGHT = 10;

const score = (entry) => addon.botAiCombatEnemyMemoryScore(Number(entry?.kills) || 0, Number(entry?.attacks) || 0);
const pack = (entries) => (Array.isArray(entries) ? entries : []).map((raw) => ({
    id: raw?.id == null ? NaN : Number(raw.id), name: String(raw?.name || ''),
    kills: Number(raw?.kills) || 0, attacks: Number(raw?.attacks) || 0,
    lastAttackAt: Number(raw?.lastAttackAt) || 0, lastSeenAt: Number(raw?.lastSeenAt) || 0
}));
const normalize = (entries) => addon.botAiCombatEnemyMemoryNormalize(pack(entries));

function entries(session) {
    if (!session) return [];
    if (!session.pvpEnemyMemory) {
        const persisted = session.coldLifeState || session.coldMarketState || session.coldCraftState ||
            invoke('GameServer/Bot/Population/BotLifeState').cachedState(session.actor?.fetchId?.());
        session.pvpEnemyMemory = normalize(persisted?.stats?.pvpEnemies);
    }
    return session.pvpEnemyMemory;
}

function record(victim, attacker, killed = false, now = Date.now()) {
    const session = victim?.session;
    if (!String(session?.accountId || '').startsWith('bot_') || session.arenaEphemeral ||
        !attacker || attacker.fetchKind || victim === attacker || victim.state?.fetchDead?.()) return false;
    const id = Number(attacker.fetchId?.());
    if (!id) return false;
    const known = entries(session);
    invoke('GameServer/Social/PvpInteractionMemory').record(session, id, killed, now, known, attacker);
    const next = addon.botAiCombatEnemyMemoryRecord(pack(known), id, String(attacker.fetchName?.() || ''), Boolean(killed), Number(now));
    if (!next) return false;
    session.pvpEnemyMemory = next;
    invoke('GameServer/Bot/Population/BotLifeState').rememberEnemies(session);
    return true;
}

module.exports = { record, entries, snapshot: (session) => normalize(entries(session)), normalize, score, LIMIT, ATTACK_WINDOW_MS, KILL_WEIGHT };
