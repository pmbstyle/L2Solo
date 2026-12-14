'use strict';

const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const ClassPolicy = invoke('GameServer/Bot/AI/BotClassPolicy');
const BotHuntingGroundPolicy = invoke('GameServer/Bot/AI/BotHuntingGroundPolicy');
const TargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botRoutesCatalog', 'botRoutesDeriveTags', 'botRoutesDeriveStarterRegions', 'botRoutesCapacity',
    'botRoutesRoom', 'botRoutesLocalityPenalty', 'botRoutesResolveMode', 'botRoutesResolveTargetLevel',
    'botRoutesMatchRoute', 'botRoutesScoreSpot', 'botRoutesRankIndices'
]);

const addon = loadNative();
let SpotRiskPolicy, cachedRoutes = null;
const spotRiskPolicy = () => SpotRiskPolicy || (SpotRiskPolicy = invoke('GameServer/Bot/Population/SpotRiskPolicy'));
const routesList = () => cachedRoutes || (cachedRoutes = addon.botRoutesCatalog());
const spotFacts = new WeakMap(), str = (v) => (v == null ? undefined : String(v)), strArr = (a) => (Array.isArray(a) ? a.filter(Boolean).map(String) : undefined);
const deriveTagsFor = (spot = {}) => addon.botRoutesDeriveTags({
    id: str(spot?.id), name: str(spot?.name), npcNames: strArr(spot?.npcNames),
    minLevel: Number(spot?.minLevel || 0), maxLevel: Number(spot?.maxLevel || 0),
    tagsAuthoritative: spot?.tagsAuthoritative === true, rawTags: strArr(spot?.tags)
});
function factsFor(spot) {
    let facts = spotFacts.get(spot);
    if (!facts) { spotFacts.set(spot, facts = { tags: deriveTagsFor(spot), starterRegions: null, peace: null }); Diagnostics.count('spot_facts', 'built', 'tags'); }
    return facts;
}

const tagsForSpot = (spot = {}) => (!spot || typeof spot !== 'object' ? deriveTagsFor(spot) : [...factsFor(spot).tags]);
function starterRegionsFor(spot = {}) {
    const derive = () => loadNative().botRoutesDeriveStarterRegions(Number(spot?.center?.locX), Number(spot?.center?.locY));
    if (!spot || typeof spot !== 'object') return derive();
    const facts = factsFor(spot);
    return facts.starterRegions || (facts.starterRegions = derive());
}
function inPeaceZone(spot) {
    if (typeof utils?.isInPeaceZone !== 'function') return false;
    if (!spot || typeof spot !== 'object') return Boolean(utils.isInPeaceZone(spot?.center?.locX, spot?.center?.locY, spot?.center?.locZ));
    const facts = factsFor(spot);
    return facts.peace === null ? (facts.peace = Boolean(utils.isInPeaceZone(spot.center?.locX, spot.center?.locY, spot.center?.locZ))) : facts.peace;
}

function roleForState(state = {}) {
    const classId = ClassPolicy.classIdOf(state) ?? state.template?.classId ?? null;
    if (BotRoles.isSpoiler(state)) return 'spoiler';
    if (BotRoles.isCrafterClass(classId)) return 'crafter';
    return state.party?.role || state.stats?.routeRole || state.stats?.role || (classId ? BotRoles.inferRole({ classId, characterId: state.characterId }) : 'dps');
}
const modeForState = (state = {}, options = {}) => loadNative().botRoutesResolveMode(
    String(options.mode || ''), Boolean(state.party?.partyId), String(state.stats?.routeMode || ''), String(state.activity || '')
);
function targetLevelForState(state = {}, options = {}) {
    const actual = Number(state.fetchLevel?.() || state.level || state.stats?.level || 0), mode = modeForState(state, options);
    const penalty = actual > 0 && !['party', 'duo'].includes(mode) ? Number(spotRiskPolicy().recoveryFor(state)?.levelPenalty || 0) : 0;
    return loadNative().botRoutesResolveTargetLevel(actual, mode, penalty, String(state.levelBand || ''));
}
const capacityForSpot = (spot = {}) => loadNative().botRoutesCapacity(Number(spot.capacity || 0), Number(spot.density || 1));
const roomForSpot = (spot = {}) => loadNative().botRoutesRoom(Number(spot.capacity || 0), Number(spot.density || 1));

function localityPenaltyForSpot(spot, state, context, tags) {
    const starterRegion = String(state?.stats?.starterRegion || '');
    const localUntil = Number(spot.localUntilLevel || 20);
    const level = Number(context.level);
    if (!starterRegion || level > localUntil) return 0;
    const explicitRegions = strArr(spot.localStarterRegions) || [], tagList = strArr(tags) || [];
    const derived = !explicitRegions.length && tagList.includes('starter') ? starterRegionsFor(spot) : [];
    return addon.botRoutesLocalityPenalty(starterRegion, level, localUntil, explicitRegions, tagList, derived);
}

function knownSkillsFor(state, level, role) {
    const ids = [];
    for (const r of routesList()) {
        if (r.requiredSkill && r.roles.includes(role) && !(level < r.minLevel - 3 || level > r.maxLevel + 3)
            && !ids.includes(r.requiredSkill) && ClassPolicy.hasSkill(state, r.requiredSkill, level)) ids.push(r.requiredSkill);
    }
    return ids;
}

function routeMatchFor(spot, state = {}, options = {}) {
    const tags = tagsForSpot(spot), mode = modeForState(state, options), role = options.role || roleForState(state);
    const level = Number(options.level || targetLevelForState(state, options));
    const res = loadNative().botRoutesMatchRoute(Number(spot.avgLevel || spot.minLevel || 1), level, mode, role, knownSkillsFor(state, level, role), tags);
    return { route: res.routeIndex !== undefined ? routesList()[res.routeIndex] : null, routeScore: res.routeScore, tags, role, mode, level, context: { state, level, role, mode } };
}

function scoreSpot(spot, state = {}, options = {}) {
    const tags = tagsForSpot(spot), mode = modeForState(state, options), role = options.role || roleForState(state);
    const level = Number(options.level || targetLevelForState(state, options));
    const huntingGround = BotHuntingGroundPolicy.evaluate(spot, state, { ...options, state, level, role, mode, tags });
    const economics = (options.spotEconomics || invoke('GameServer/Bot/Economy/SpotEconomics').create(state,
        { timestamp: options.timestamp, mode, members: options.capacityStates }))(spot);
    const targetMatchup = TargetMatchup.spotMatchup(spot, TargetMatchup.stateProfiles(state, { ...options, mode }), safetyOptions(state, { ...options, mode }));
    const starterRegion = String(state?.stats?.starterRegion || ''), localUntil = Number(spot.localUntilLevel || 20), explicitRegions = strArr(spot.localStarterRegions) || [];
    const out = loadNative().botRoutesScoreSpot({
        spotId: str(spot.id), spotLevel: Number(spot.avgLevel || spot.minLevel || 1), density: Number(spot.density || 1),
        explicitCapacity: Number(spot.capacity || 0), inPeaceZone: inPeaceZone(spot), localUntilLevel: localUntil, explicitRegions, tags,
        derivedStarterRegions: starterRegion && !(level > localUntil) && !explicitRegions.length && tags.includes('starter') ? starterRegionsFor(spot) : undefined,
        level, mode, role, starterRegion, actorKey: String(state.characterId || state.stats?.generatedIndex || state.name || ''),
        knownSkills: knownSkillsFor(state, level, role), huntingGroundAllowed: Boolean(huntingGround.allowed),
        hasEconomics: Boolean(economics), valueHours: economics ? Number(economics.valueHours) : 0,
        matchupPenalty: Number(targetMatchup.penalty), matchupEligible: Boolean(targetMatchup.eligible)
    });
    return { score: out.score, route: out.routeIndex !== undefined ? routesList()[out.routeIndex] : null, routeScore: out.routeScore,
        tags, role, mode, level, levelGap: out.levelGap, capacity: out.capacity, localityPenalty: out.localityPenalty,
        huntingGroundPenalty: out.huntingGroundPenalty, huntingGround, efficiencyAdjustment: out.efficiencyAdjustment, targetMatchup, variation: out.variation };
}
const routeSummary = (m) => (!m?.route ? null : { id: m.route.id, name: m.route.name, reason: m.route.reason, role: m.role, mode: m.mode, tags: m.tags, source: 'c4_leveling_guides' });
const decorateSpot = (spot, m) => (!spot || !m?.route ? spot : { ...spot, route: routeSummary(m) });
function rankedSpots(spots, state = {}, options = {}) {
    const mode = modeForState(state, options);
    options = { ...options, matchupProfiles: TargetMatchup.stateProfiles(state, { ...options, mode }),
        spotEconomics: options.spotEconomics || invoke('GameServer/Bot/Economy/SpotEconomics').create(state, { timestamp: options.timestamp, mode, members: options.capacityStates }) };
    const rows = (spots || []).map((spot) => {
        const m = scoreSpot(spot, state, options);
        return { spot: decorateSpot(spot, m), score: m.score, routeScore: m.routeScore, route: routeSummary(m), tags: m.tags,
            levelGap: m.levelGap, capacity: m.capacity, localityPenalty: m.localityPenalty, huntingGroundPenalty: m.huntingGroundPenalty,
            efficiencyAdjustment: m.efficiencyAdjustment, targetMatchup: m.targetMatchup, huntingGround: m.huntingGround };
    });
    return Array.from(loadNative().botRoutesRankIndices(Float64Array.from(rows, (r) => r.score)), (idx) => rows[idx]);
}

const bestSpot = (spots, state = {}, options = {}) => rankedSpots(spots, state, options)
    .find((c) => c.huntingGround?.allowed !== false && c.targetMatchup?.eligible !== false) || null;
const groundVerdict = (spot, state = {}, options = {}) => {
    const own = Array.isArray(spot?.tags) && spot.tagsAuthoritative !== true ? spot.tags : null;
    return BotHuntingGroundPolicy.evaluate(spot, state, { ...options, tags: own?.length ? [...new Set([...tagsForSpot(spot), ...own].filter(Boolean))] : tagsForSpot(spot) });
};
function safetyOptions(state, options = {}) {
    const soloSafety = !['party', 'duo'].includes(modeForState(state, options));
    const recovery = soloSafety && spotRiskPolicy().recoveryFor(state);
    return { soloSafety, maxTargetLevel: recovery?.levelPenalty > 0 ? targetLevelForState(state) : null };
}
const isSpotAllowedForState = (spot, state = {}, options = {}) => groundVerdict(spot, state, options).allowed
    && TargetMatchup.spotMatchup(spot, TargetMatchup.stateProfiles(state, { ...options, mode: modeForState(state, options) }), safetyOptions(state, options)).eligible;
function spotAllowedReaderFor(state = {}, options = {}) {
    let profiles = null, safety = null;
    return (spot) => {
        if (!groundVerdict(spot, state, options).allowed) return false;
        if (profiles === null) { profiles = TargetMatchup.stateProfiles(state, { ...options, mode: modeForState(state, options) }); safety = safetyOptions(state, options); }
        return TargetMatchup.spotMatchup(spot, profiles, safety).eligible;
    };
}
const readySpotReaderFor = (state = {}, options = {}) => spotAllowedReaderFor(state, { ...options,
    matchupProfiles: TargetMatchup.readyProfiles(TargetMatchup.stateProfiles(state, { ...options, mode: modeForState(state, options) }), state, options.timestamp ?? Date.now()) });

module.exports = {
    get ROUTES() { return routesList(); },
    roleForState, modeForState, targetLevelForState, tagsForSpot, capacityForSpot, roomForSpot,
    localityPenaltyForSpot, isSpotAllowedForState, groundVerdict, safetyOptions,
    spotAllowedReaderFor, readySpotReaderFor, scoreSpot, routeMatchFor, rankedSpots, bestSpot, decorateSpot
};
