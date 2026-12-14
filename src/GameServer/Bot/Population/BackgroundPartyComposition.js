const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPartyCompSupportRole', 'botPartyCompRoleCoverage',
    'botPartyCompChooseLeader', 'botPartyCompSelectMembers', 'botPartyCompSelectRecruits'
]);
const addon = loadNative();
const DEFAULT_LEVEL_RANGE = 4;
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const PartyMemoryPreference = require('./PartyMemoryPreference');

const explicitRole = (state) => {
    const role = state?.party?.role || state?.stats?.role;
    return role ? String(role) : undefined;
};
const roleForState = (state) => {
    if (BotRoles.isSpoiler(state)) return 'spoiler';
    const role = state?.party?.role || state?.stats?.role;
    return role === 'crafter' ? 'dps' : role ? String(role) : 'dps';
};
const supportRole = (state, objective) => addon.botPartyCompSupportRole(Boolean(objective), BotRoles.isSpoiler(state), explicitRole(state)) ?? null;

function roleCoverage(states) {
    const out = {};
    for (const row of addon.botPartyCompRoleCoverage(states.map((s) => ({
        isSpoiler: BotRoles.isSpoiler(s),
        explicitRole: explicitRole(s)
    })))) {
        out[row.role] = row.count;
    }
    return out;
}

function chooseLeader(members = []) {
    if (!members.length) return null;
    const idx = addon.botPartyCompChooseLeader(members.map((s) => ({
        isSpoiler: BotRoles.isSpoiler(s),
        explicitRole: explicitRole(s),
        level: Number(s?.level || 1),
        characterId: Number(s?.characterId || 0)
    })));
    return idx === undefined || idx === null ? null : members[idx];
}

function eligibleState(state) {
    return state?.characterId && !state.stats?.coldCompetition?.wait
        && !invoke('GameServer/Bot/Population/PartyRequestPlanner').closed(state);
}

function toCandidate(state) {
    const persona = invoke('GameServer/Bot/AI/BotPersona').of(state);
    const traits = persona?.traits;
    const history = state?.stats?.partyHistory && typeof state.stats.partyHistory === 'object' ? state.stats.partyHistory : null;
    const partyHistory = [];
    if (history) {
        for (const [key, entry] of Object.entries(history)) {
            const runs = Number(entry?.runs || 0);
            if (runs && String(Number(key)) === key) partyHistory.push({ peerId: Number(key), runs });
        }
    }
    return {
        characterId: Number(state.characterId),
        level: Number(state?.level || 1),
        role: roleForState(state),
        clanId: Number(state?.stats?.clanGoal?.clanId || state?.stats?.clanPartyObjective?.clanId || state?.stats?.clanId || state?.clanId || 0),
        partyHistory,
        hasPersona: Boolean(persona),
        sociability: traits ? Number(traits.sociability) : 0.5,
        ambition: traits ? Number(traits.ambition) : 0.5,
        empathy: traits ? Number(traits.empathy) : 0.5,
        commitment: traits ? Number(traits.commitment) : 0.5,
        caution: traits ? Number(traits.caution) : 0.5
    };
}

function memoryCallback(allStates, options) {
    if (!options.memory) {
        const runtime = invoke('GameServer/Social/InteractionMemoryRuntime');
        const ts = options.timestamp ?? Date.now();
        if (runtime.views?.size === 0 && !runtime.clanSocial && !runtime.clanWars
            && Number.isSafeInteger(ts) && ts >= 0
            && allStates.every((s) => Number.isSafeInteger(Number(s.characterId)) && Number(s.characterId) > 0)) {
            return undefined;
        }
    }
    const pref = PartyMemoryPreference.create(options);
    return (a, b) => pref.score(allStates[a], [allStates[b]]);
}

function selectMembers(candidates = [], options = {}) {
    const maxSize = Math.max(2, Number(options.maxSize || 5));
    const minSize = Math.max(2, Math.min(maxSize, Number(options.minSize || 2)));
    const levelRange = Math.max(0, Number(options.levelRange ?? DEFAULT_LEVEL_RANGE));
    const unique = Array.from(new Map((candidates || []).filter(eligibleState).map((s) => [Number(s.characterId), s])).values());
    if (unique.length < minSize) return [];
    const anchorIds = options.anchorIds?.size ? Array.from(options.anchorIds, Number) : undefined;
    const indices = addon.botPartyCompSelectMembers(
        unique.map(toCandidate),
        { minSize, maxSize, levelRange, preferDamage: Boolean(options.preferDamage), anchorIds },
        memoryCallback(unique, options)
    );
    return indices.map((i) => unique[i]);
}

function selectRecruits(members = [], candidates = [], options = {}) {
    const maxSize = Math.max(2, Number(options.maxSize || 5));
    const levelRange = Math.max(0, Number(options.levelRange ?? DEFAULT_LEVEL_RANGE));
    const leader = chooseLeader(members);
    if (!leader || members.length >= maxSize) return [];
    const eligible = (candidates || []).filter(eligibleState);
    if (!eligible.length) return [];
    const indices = addon.botPartyCompSelectRecruits(
        members.map(toCandidate),
        eligible.map(toCandidate),
        { maxSize, levelRange, leaderMemberIdx: members.indexOf(leader) },
        memoryCallback([...members, ...eligible], options)
    );
    return indices.map((i) => eligible[i]);
}

module.exports = { DEFAULT_LEVEL_RANGE, roleForState, supportRole, roleCoverage, selectMembers, selectRecruits, chooseLeader };
