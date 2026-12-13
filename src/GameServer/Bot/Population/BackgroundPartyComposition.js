const SUPPORT_ROLES = ['tank', 'healer', 'buffer'];
const DEFAULT_LEVEL_RANGE = 4;
const PartyAffinity = invoke('GameServer/Bot/Population/BackgroundPartyAffinity');
const PersonaPartyPolicy = invoke('GameServer/Bot/Population/PersonaPartyPolicy');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const PartyMemoryPreference = require('./PartyMemoryPreference');
const PartyRewards = require('../../Actor/PartyRewardMath');

function sharesExperience(members) {
    return PartyRewards.validMemberIndexes(members.map(levelOf)).length === members.length;
}

function levelOf(state) {
    return Math.max(1, Number(state?.level || 1));
}

function roleForState(state) {
    if (BotRoles.isSpoiler(state)) return 'spoiler';
    const role = state?.party?.role || state?.stats?.role;
    return role === 'crafter' ? 'dps' : role || 'dps';
}

// The one rule of a support candidate (a helper a material party may borrow):
// no party objective of its own, as the caller reads it, and a support role.
// Returns that role, or null.
function supportRole(state, objective) {
    if (objective) return null;
    const role = roleForState(state);
    return SUPPORT_ROLES.includes(role) ? role : null;
}

function clanIdForState(state) {
    return Number(
        state?.stats?.clanGoal?.clanId
        || state?.stats?.clanPartyObjective?.clanId
        || state?.stats?.clanId
        || state?.clanId
        || 0
    );
}

function roleCoverage(states) {
    return states.reduce((coverage, state) => {
        const role = roleForState(state);
        coverage[role] = (coverage[role] || 0) + 1;
        return coverage;
    }, {});
}

function compareCandidate(anchor, coverage, peers = [anchor], memoryPreference) {
    const memoryScores = new Map();
    const personaScores = new Map();
    const cached = (scores, state, compute) => {
        if (!scores.has(state)) scores.set(state, compute());
        return scores.get(state);
    };
    return (a, b) => {
        const aRole = roleForState(a);
        const bRole = roleForState(b);
        const aSupport = SUPPORT_ROLES.includes(aRole) && !coverage[aRole] ? 0 : 1;
        const bSupport = SUPPORT_ROLES.includes(bRole) && !coverage[bRole] ? 0 : 1;
        if (aSupport !== bSupport) return aSupport - bSupport;

        const anchorClanId = clanIdForState(anchor);
        if (anchorClanId > 0) {
            const aClan = clanIdForState(a) === anchorClanId ? 0 : 1;
            const bClan = clanIdForState(b) === anchorClanId ? 0 : 1;
            if (aClan !== bClan) return aClan - bClan;
        }

        const memoryDifference = cached(memoryScores, b, () => memoryPreference.score(b, peers))
            - cached(memoryScores, a, () => memoryPreference.score(a, peers));
        if (memoryDifference) return memoryDifference;

        const aAffinity = PartyAffinity.affinity(a, peers);
        const bAffinity = PartyAffinity.affinity(b, peers);
        if (aAffinity !== bAffinity) return bAffinity - aAffinity;

        const aDistance = Math.abs(levelOf(a) - levelOf(anchor));
        const bDistance = Math.abs(levelOf(b) - levelOf(anchor));
        if (aDistance !== bDistance) return aDistance - bDistance;

        // Persona only distinguishes otherwise equally effective choices. It
        // must not displace established party bonds or a tighter level match.
        const aPreference = cached(personaScores, a, () => PersonaPartyPolicy.preference(a, peers, coverage).score);
        const bPreference = cached(personaScores, b, () => PersonaPartyPolicy.preference(b, peers, coverage).score);
        if (aPreference !== bPreference) return bPreference - aPreference;
        return Number(a.characterId || 0) - Number(b.characterId || 0);
    };
}

function bestCandidates(candidates, limit, compare) {
    const safeLimit = Math.max(0, Number(limit) || 0);
    if (!safeLimit) return [];
    const best = [];
    for (const candidate of candidates) {
        let insertAt = best.length;
        for (let index = 0; index < best.length; index += 1) {
            if (compare(candidate, best[index]) < 0) {
                insertAt = index;
                break;
            }
        }
        if (insertAt >= safeLimit) continue;
        best.splice(insertAt, 0, candidate);
        if (best.length > safeLimit) best.pop();
    }
    return best;
}

function buildAround(anchor, candidates, maxSize, levelRange, memoryPreference, preferDamage) {
    const eligible = candidates.filter((state) => Math.abs(levelOf(state) - levelOf(anchor)) <= levelRange);
    const selected = [anchor];
    const used = new Set([Number(anchor.characterId)]);
    const coverage = roleCoverage(selected);

    SUPPORT_ROLES.forEach((role) => {
        if (selected.length >= maxSize || coverage[role]) return;
        const support = bestCandidates(
            eligible.filter((state) => !used.has(Number(state.characterId)) && roleForState(state) === role
                && sharesExperience([...selected, state])),
            1,
            compareCandidate(anchor, coverage, selected, memoryPreference)
        )[0];
        if (!support) return;
        selected.push(support);
        used.add(Number(support.characterId));
        coverage[role] = 1;
    });

    // Once support slots are covered, a dungeon party needs the damage
    // to finish long pulls. Keep the normal affinity order within each role.
    while (selected.length < maxSize) {
        const available = eligible.filter(candidate => !used.has(Number(candidate.characterId))
            && sharesExperience([...selected, candidate]));
        const damage = preferDamage && available.filter(candidate => !SUPPORT_ROLES.includes(roleForState(candidate)));
        const state = bestCandidates(damage?.length ? damage : available, 1,
            compareCandidate(anchor, coverage, selected, memoryPreference))[0];
        if (!state) break;
        selected.push(state);
        used.add(Number(state.characterId));
        const role = roleForState(state);
        coverage[role] = (coverage[role] || 0) + 1;
    }

    const levels = selected.map(levelOf);
    const levelSpread = Math.max(...levels) - Math.min(...levels);
    const supportCount = SUPPORT_ROLES.filter((role) => coverage[role]).length;
    const anchorClanId = clanIdForState(anchor);
    const clanCount = anchorClanId > 0
        ? selected.filter((state) => clanIdForState(state) === anchorClanId).length
        : 0;
    return {
        members: selected,
        coverage,
        levelSpread,
        memoryScore: memoryPreference.groupScore(selected),
        score: supportCount * 1000 + clanCount * 100 + selected.length * 10 - levelSpread
    };
}

function selectMembers(candidates = [], options = {}) {
    const maxSize = Math.max(2, Number(options.maxSize || 5));
    const minSize = Math.max(2, Math.min(maxSize, Number(options.minSize || 2)));
    const levelRange = Math.max(0, Number(options.levelRange ?? DEFAULT_LEVEL_RANGE));
    const unique = Array.from(new Map((candidates || [])
        .filter((state) => state?.characterId && !state.stats?.coldCompetition?.wait
            && !invoke('GameServer/Bot/Population/PartyRequestPlanner').closed(state))
        .map((state) => [Number(state.characterId), state])).values());
    if (unique.length < minSize) return [];
    const memoryPreference = PartyMemoryPreference.create(options);
    // anchorIds: the bots the roster is built around (forming: the ones that asked for a party).
    const anchors = options.anchorIds?.size ? unique.filter(state => options.anchorIds.has(Number(state.characterId))) : unique;

    const best = anchors.reduce((current, anchor) => {
        const candidate = buildAround(anchor, unique, maxSize, levelRange, memoryPreference, options.preferDamage);
        if (candidate.members.length < minSize) return current;
        if (!current || candidate.score > current.score) return candidate;
        if (candidate.score === current.score && candidate.levelSpread < current.levelSpread) return candidate;
        if (candidate.score === current.score && candidate.levelSpread === current.levelSpread
            && candidate.memoryScore > current.memoryScore) return candidate;
        return current;
    }, null);

    return best?.members || [];
}

function selectRecruits(members = [], candidates = [], options = {}) {
    const maxSize = Math.max(2, Number(options.maxSize || 5));
    const levelRange = Math.max(0, Number(options.levelRange ?? DEFAULT_LEVEL_RANGE));
    const leader = chooseLeader(members);
    if (!leader || members.length >= maxSize) return [];
    const memoryPreference = PartyMemoryPreference.create(options);

    const used = new Set(members.map((state) => Number(state.characterId)));
    const coverage = roleCoverage(members);
    const eligible = (candidates || []).filter((state) => (
        state?.characterId &&
        !state.stats?.coldCompetition?.wait &&
        !invoke('GameServer/Bot/Population/PartyRequestPlanner').closed(state) &&
        !used.has(Number(state.characterId)) &&
        Math.abs(levelOf(state) - levelOf(leader)) <= levelRange
    ));
    const recruits = [];

    SUPPORT_ROLES.forEach((role) => {
        if (members.length + recruits.length >= maxSize || coverage[role]) return;
        const recruit = bestCandidates(
            eligible.filter((state) => !used.has(Number(state.characterId)) && roleForState(state) === role
                && sharesExperience([...members, ...recruits, state])),
            1,
            compareCandidate(leader, coverage, [...members, ...recruits], memoryPreference)
        )[0];
        if (!recruit) return;
        recruits.push(recruit);
        used.add(Number(recruit.characterId));
        coverage[role] = 1;
    });

    while (members.length + recruits.length < maxSize) {
        const state = bestCandidates(
            eligible.filter((candidate) => !used.has(Number(candidate.characterId))
                && sharesExperience([...members, ...recruits, candidate])),
            1,
            compareCandidate(leader, coverage, [...members, ...recruits], memoryPreference)
        )[0];
        if (!state) break;
        recruits.push(state);
        used.add(Number(state.characterId));
        const role = roleForState(state);
        coverage[role] = (coverage[role] || 0) + 1;
    }

    return recruits;
}

function chooseLeader(members = []) {
    return members.reduce((best, state) => {
        if (!best) return state;
        const bestTank = roleForState(best) === 'tank';
        const currentTank = roleForState(state) === 'tank';
        if (currentTank !== bestTank) return currentTank ? state : best;
        if (levelOf(state) !== levelOf(best)) return levelOf(state) > levelOf(best) ? state : best;
        return Number(state.characterId || 0) < Number(best.characterId || 0) ? state : best;
    }, null);
}

module.exports = { DEFAULT_LEVEL_RANGE, roleForState, supportRole, roleCoverage, selectMembers, selectRecruits, chooseLeader };
