const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const ClassPolicy = invoke('GameServer/Bot/AI/BotClassPolicy');
const BotHuntingGroundPolicy = invoke('GameServer/Bot/AI/BotHuntingGroundPolicy');
const TargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup');
const Diagnostics = require('../Economy/EconomyDiagnostics');
// Resolved on first use; invoke() re-resolves the path on every call inside spot scans.
let SpotRiskPolicy;
const spotRiskPolicy = () => SpotRiskPolicy || (SpotRiskPolicy = invoke('GameServer/Bot/Population/SpotRiskPolicy'));

// Cohort centers mirror PopulationSeedPlanner.STARTER_REGIONS. Route
// eligibility deliberately uses a wider radius than initial seeding, so
// adjacent Elf and Dark Elf starter areas overlap.
const STARTER_REGIONS = Object.freeze([
    { id: 'human', locX: -80000, locY: 250000, radius: 42000 },
    { id: 'elf', locX: 46000, locY: 40000, radius: 42000 },
    { id: 'dark_elf', locX: 27000, locY: 11000, radius: 42000 },
    { id: 'orc', locX: -57000, locY: -113000, radius: 42000 },
    { id: 'dwarf', locX: 108000, locY: -175000, radius: 42000 }
]);

const ROUTES = [
    {
        id: 'starter_local',
        name: 'starter village hunting',
        minLevel: 1,
        maxLevel: 20,
        modes: ['solo', 'duo', 'party'],
        roles: ['dps', 'tank', 'dagger', 'archer', 'mage', 'healer', 'buffer', 'spoiler', 'crafter'],
        requiredTags: ['starter'],
        preferredTags: ['starter', 'local'],
        reason: 'starter_leveling'
    },
    {
        id: 'ruins_undead_20_30',
        name: 'Ruins of Agony/Despair',
        minLevel: 18,
        maxLevel: 30,
        modes: ['solo', 'duo', 'party'],
        roles: ['dps', 'tank', 'dagger', 'archer', 'healer', 'buffer', 'spoiler', 'crafter'],
        preferredTags: ['undead', 'ruins'],
        reason: 'early_undead_and_ruins'
    },
    {
        id: 'execution_wasteland_25_35',
        name: 'Execution Ground/Wasteland',
        minLevel: 25,
        maxLevel: 35,
        modes: ['solo', 'duo', 'party'],
        roles: ['dps', 'tank', 'dagger', 'archer', 'mage', 'healer', 'buffer', 'spoiler', 'crafter'],
        preferredTags: ['undead', 'lizardman', 'insect'],
        reason: 'mid_d_grade_grind'
    },
    {
        id: 'spoiler_lizardmen_35_40',
        name: 'Plains of the Lizardmen material route',
        minLevel: 35,
        maxLevel: 40,
        modes: ['solo', 'duo'],
        roles: ['spoiler'],
        requiredTags: ['lizardman'],
        preferredTags: ['material'],
        reason: 'spoiler_materials'
    },
    {
        id: 'cruma_construct_spoil_40_45',
        name: 'Cruma construct spoil route',
        minLevel: 40,
        maxLevel: 45,
        modes: ['solo', 'duo', 'party'],
        roles: ['spoiler', 'crafter'],
        requiredTags: ['construct'],
        preferredTags: ['material'],
        reason: 'spoiler_construct_materials'
    },
    {
        id: 'death_pass_dv_40_52',
        name: 'Death Pass/Dragon Valley',
        minLevel: 38,
        maxLevel: 54,
        modes: ['solo', 'duo', 'party'],
        roles: ['dps', 'tank', 'dagger', 'archer', 'mage', 'buffer', 'spoiler', 'crafter'],
        preferredTags: ['dragon', 'undead', 'beast'],
        reason: 'c_grade_transition'
    },
    {
        id: 'cleric_undead_40_74',
        requiredSkill: 1028,
        name: 'cleric undead route',
        minLevel: 40,
        maxLevel: 74,
        modes: ['solo', 'duo', 'party'],
        roles: ['healer'],
        requiredTags: ['undead'],
        preferredTags: ['cemetery', 'forest_dead', 'devils_isle'],
        reason: 'cleric_might_of_heaven'
    },
    {
        id: 'normal_hp_mage_52_70',
        name: 'normal HP mage fields',
        minLevel: 52,
        maxLevel: 70,
        modes: ['solo', 'duo'],
        roles: ['mage'],
        preferredTags: ['normal_hp', 'forest_dead', 'blazing_swamp', 'valley_saints'],
        avoidTags: ['catacomb', 'high_hp'],
        reason: 'mage_low_downtime'
    },
    {
        id: 'fighter_cata_60_75',
        name: 'catacomb fighter farm',
        minLevel: 58,
        maxLevel: 75,
        modes: ['duo', 'party'],
        roles: ['dps', 'tank', 'dagger', 'archer', 'spoiler'],
        requiredTags: ['catacomb'],
        preferredRoles: ['buffer', 'healer'],
        reason: 'fighter_party_catacomb'
    },
    {
        id: 'mage_party_65_78',
        name: 'mage party route',
        minLevel: 65,
        maxLevel: 78,
        modes: ['party'],
        roles: ['mage', 'buffer', 'healer'],
        preferredTags: ['tower', 'wall_argos', 'varka', 'ketra', 'forest_dead'],
        avoidTags: ['high_magic_resist'],
        reason: 'mage_party_damage'
    },
    {
        id: 'tank_deep_party_60_78',
        name: 'deep dungeon tank route',
        minLevel: 60,
        maxLevel: 78,
        modes: ['party'],
        roles: ['tank'],
        preferredTags: ['dvc', 'forbidden_gateway', 'imperial_tomb', 'lair'],
        reason: 'tank_needed_deep'
    },
    {
        id: 'varka_ketra_70_85',
        name: 'Varka/Ketra high level route',
        minLevel: 70,
        maxLevel: 85,
        modes: ['solo', 'duo', 'party'],
        roles: ['dps', 'tank', 'dagger', 'archer', 'mage', 'healer', 'buffer', 'spoiler', 'crafter'],
        preferredTags: ['varka', 'ketra'],
        reason: 'high_level_c4_route'
    }
];

const TAG_PATTERNS = [
    ['undead', /\b(zombie|skeleton|ghoul|ghost|corpse|bone|undead|doom|shade|specter|spirit)\b/],
    ['ruins', /\b(ruin|agony|despair)\b/],
    ['lizardman', /\b(lizard|leto|langk|delu)\b/],
    ['insect', /\b(ant|spider|scarab|stakato|bug|wasp)\b/],
    ['construct', /\b(porta|excuro|catherok|mordeo|krator|golem|construct|guardian)\b/],
    ['dragon', /\b(drake|wyrm|dragon|malruk)\b/],
    ['beast', /\b(beast|buffalo|kookaburra|cougar|antelope|wolf|bear)\b/],
    ['catacomb', /\b(nephilim|lilim|seal|branded|apostate|witch|forbidden path|catacomb|necropolis)\b/],
    ['forest_dead', /\b(forest of the dead|bone|skull|vampire|undead)\b/],
    ['blazing_swamp', /\b(blazing|lava|ash|swamp)\b/],
    ['valley_saints', /\b(saint|shine|pilgrim|judge)\b/],
    ['tower', /\b(tower|angel|platinum|toi)\b/],
    ['wall_argos', /\b(argos|tomb guardian|guardian of the grave)\b/],
    ['varka', /\b(varka|silenos)\b/],
    ['ketra', /\b(ketra|orc outpost)\b/],
    ['dvc', /\b(dvc|antharas|karik|cave servant|malruk)\b/],
    ['lair', /\b(lair|antharas|karik)\b/],
    ['imperial_tomb', /\b(imperial|tomb|scarab)\b/],
    ['forbidden_gateway', /\b(forbidden gateway|grave|doom knight)\b/],
    ['material', /\b(lizard|lizardman|porta|excuro|catherok|mordeo|krator|gargoyle|bone|ore)\b/],
    ['starter', /\b(keltir|gremlin|wolf|orc|goblin|imp)\b/],
    ['normal_hp', /\b(alligator|silenos|orc|beast|buffalo|antelope|shine|bone|vampire)\b/]
];

function uniq(values) {
    return [...new Set(values.filter(Boolean))];
}

function classIdOf(state = {}) {
    return ClassPolicy.classIdOf(state) ?? state.template?.classId ?? null;
}

function roleForState(state = {}) {
    const classId = classIdOf(state);
    if (BotRoles.isSpoiler(state)) return 'spoiler';
    if (BotRoles.isCrafterClass(classId)) return 'crafter';
    if (state.party?.role) return state.party.role;
    if (state.stats?.routeRole) return state.stats.routeRole;
    if (state.stats?.role) return state.stats.role;
    if (classId) return BotRoles.inferRole({ classId, characterId: state.characterId });
    return 'dps';
}

function modeForState(state = {}, options = {}) {
    if (options.mode) return options.mode;
    if (state.party?.partyId) return 'party';
    if (state.stats?.routeMode) return state.stats.routeMode;
    if (state.activity === 'grouped') return 'party';
    return 'solo';
}

function targetLevelForState(state = {}, options = {}) {
    const actual = Number(state.fetchLevel?.() || state.level || state.stats?.level || 0);
    if (actual > 0 && ['party', 'duo'].includes(modeForState(state, options))) return actual;
    if (actual > 0) return Math.max(1, actual - Number(
        spotRiskPolicy().recoveryFor(state)?.levelPenalty || 0));

    const parts = String(state.levelBand || '').split('-').map((part) => Number(part));
    if (parts.length >= 2 && Number.isFinite(parts[0]) && Number.isFinite(parts[1])) {
        return Math.round((parts[0] + parts[1]) / 2);
    }

    return Number(parts[0]) || 1;
}

function textForSpot(spot = {}) {
    return [
        spot.id,
        spot.name,
        ...(spot.npcNames || [])
    ].join(' ').toLowerCase();
}

// What depends only on one spot object (game data: id, names, mob names,
// level bounds, center) is derived on the first question and shared by every
// candidate of every search: its tags, starter regions and peace zone.
const spotFacts = new WeakMap();

function factsFor(spot) {
    let facts = spotFacts.get(spot);
    if (!facts) {
        spotFacts.set(spot, facts = { tags: deriveTags(spot), starterRegions: null, peace: null });
        Diagnostics.count('spot_facts', 'built', 'tags');
    }
    return facts;
}

function tagsForSpot(spot = {}) {
    if (!spot || typeof spot !== 'object') return deriveTags(spot);
    return [...factsFor(spot).tags];
}

function deriveTags(spot) {
    if (spot.tagsAuthoritative === true) return uniq(spot.tags || []);

    const text = textForSpot(spot);
    const tags = TAG_PATTERNS
        .filter(([, pattern]) => pattern.test(text))
        .map(([tag]) => tag);

    if (Number(spot.minLevel || 0) <= 18 && Number(spot.maxLevel || 0) <= 20) tags.push('starter');
    if (Number(spot.maxLevel || 0) - Number(spot.minLevel || 0) <= 5) tags.push('normal_hp');

    return uniq(tags);
}

function capacityForSpot(spot = {}) {
    const explicit = Number(spot.capacity || 0);
    if (explicit > 0) return explicit;
    // A spawn is not continuously available: hunters consume it, then wait
    // for the respawn. The old two-bots-per-spawn estimate made dense grid
    // cells effectively bottomless and hid them from alternative planning.
    const densityCapacity = Math.round(Number(spot.density || 1) * 0.75);
    return Math.max(9, Math.min(36, densityCapacity));
}

// How many bots a spot holds: its capacity, never below one. The room check at
// arrival and the status line's overfill count read this one rule.
function roomForSpot(spot = {}) {
    return Math.max(1, capacityForSpot(spot));
}

// Read-only result: shared by every search of the spot.
function starterRegionsFor(spot = {}) {
    if (!spot || typeof spot !== 'object') return deriveStarterRegions(spot);
    const facts = factsFor(spot);
    if (!facts.starterRegions) facts.starterRegions = deriveStarterRegions(spot);
    return facts.starterRegions;
}

function deriveStarterRegions(spot = {}) {
    const x = Number(spot.center?.locX);
    const y = Number(spot.center?.locY);
    if (!Number.isFinite(x) || !Number.isFinite(y)) return [];
    return STARTER_REGIONS
        .map((region) => ({
            ...region,
            distanceSquared: Math.pow(x - region.locX, 2) + Math.pow(y - region.locY, 2)
        }))
        .filter((region) => region.distanceSquared <= region.radius * region.radius)
        .sort((left, right) => left.distanceSquared - right.distanceSquared)
        .map((region) => region.id);
}

function localityPenaltyForSpot(spot, state, context, tags) {
    const starterRegion = String(state?.stats?.starterRegion || '');
    if (!starterRegion || context.level > Number(spot.localUntilLevel || 20)) return 0;

    const explicitRegions = spot.localStarterRegions || [];
    if (explicitRegions.length) return explicitRegions.includes(starterRegion) ? 0 : 10000;

    if (!tags.includes('starter')) return 0;
    const localRegions = starterRegionsFor(spot);
    return localRegions.length > 0 && !localRegions.includes(starterRegion) ? 10000 : 0;
}

function stableVariation(spot, state) {
    const seed = `${spot.id || ''}:${state.characterId || state.stats?.generatedIndex || state.name || ''}`;
    let hash = 2166136261;
    for (let index = 0; index < seed.length; index++) {
        hash ^= seed.charCodeAt(index);
        hash = Math.imul(hash, 16777619);
    }
    return (hash >>> 0) % 25;
}

function hasAll(tags, required = []) {
    return required.every((tag) => tags.includes(tag));
}

function overlapCount(tags, wanted = []) {
    return wanted.filter((tag) => tags.includes(tag)).length;
}

function routeApplies(route, context, tags) {
    const { level, mode, role } = context;
    if (level < route.minLevel - 3 || level > route.maxLevel + 3) return false;
    if (route.modes && !route.modes.includes(mode)) return false;
    if (route.roles && !route.roles.includes(role)) return false;
    if (route.requiredSkill && !ClassPolicy.hasSkill(context.state, route.requiredSkill, level)) return false;
    if (route.requiredTags && !hasAll(tags, route.requiredTags)) return false;
    if (route.avoidTags && overlapCount(tags, route.avoidTags) > 0) return false;
    return true;
}

function scoreRoute(route, spot, context, tags) {
    const levelGap = Math.abs(Number(spot.avgLevel || spot.minLevel || 1) - context.level);
    const routeMid = (route.minLevel + route.maxLevel) / 2;
    const routeGap = Math.abs(routeMid - context.level);
    const preferredTagCount = overlapCount(tags, route.preferredTags || []);
    const modeBonus = route.modes?.includes(context.mode) ? 16 : 0;
    const roleBonus = route.roles?.includes(context.role) ? 28 : 0;
    const requiredTagBonus = Number(route.requiredTags?.length || 0) * 30;
    const narrowRoleBonus = route.roles && route.roles.length <= 3 ? 18 : 0;

    return 70 + modeBonus + roleBonus + requiredTagBonus + narrowRoleBonus + preferredTagCount * 22 - levelGap * 12 - routeGap * 1.5;
}

function inPeaceZone(spot) {
    if (typeof utils?.isInPeaceZone !== 'function') return false;
    if (!spot || typeof spot !== 'object') return Boolean(utils.isInPeaceZone(spot?.center?.locX, spot?.center?.locY, spot?.center?.locZ));
    const facts = factsFor(spot);
    if (facts.peace === null) facts.peace = Boolean(utils.isInPeaceZone(spot.center?.locX, spot.center?.locY, spot.center?.locZ));
    return facts.peace;
}

function baseScore(spot, context) {
    const levelGap = Math.abs(Number(spot.avgLevel || spot.minLevel || 1) - context.level);
    const density = Math.min(12, Number(spot.density || 1));
    const peacePenalty = inPeaceZone(spot) ? 40 : 0;
    return density * 3 - levelGap * 18 - peacePenalty;
}

// The leveling-guide route of one spot for this bot: the best scored of the
// routes that apply. decorateSpot reads it; scoreSpot adds it to the score.
function routeMatchFor(spot, state = {}, options = {}) {
    const tags = tagsForSpot(spot);
    const context = {
        state,
        level: Number(options.level || targetLevelForState(state, options)),
        role: options.role || roleForState(state),
        mode: modeForState(state, options)
    };
    const matchingRoutes = ROUTES
        .filter((route) => routeApplies(route, context, tags))
        .map((route) => ({
            route,
            score: scoreRoute(route, spot, context, tags)
        }))
        .sort((a, b) => b.score - a.score);
    const routeMatch = matchingRoutes[0] || null;
    return { route: routeMatch?.route || null, routeScore: routeMatch?.score || 0, tags,
        role: context.role, mode: context.mode, level: context.level, context };
}

function scoreSpot(spot, state = {}, options = {}) {
    const { route, routeScore, tags, context } = routeMatchFor(spot, state, options);
    const capacity = capacityForSpot(spot);
    const localityPenalty = localityPenaltyForSpot(spot, state, context, tags);
    const huntingGround = BotHuntingGroundPolicy.evaluate(spot, state, { ...options, ...context, tags });
    const huntingGroundPenalty = huntingGround.allowed ? 0 : 10000;
    const variation = stableVariation(spot, state);
    const economics = (options.spotEconomics || invoke('GameServer/Bot/Economy/SpotEconomics').create(state,
        { timestamp: options.timestamp, mode: context.mode, members: options.capacityStates }))(spot);
    const efficiencyAdjustment = economics ? economics.valueHours * 100 : 0;
    const targetMatchup = TargetMatchup.spotMatchup(spot, TargetMatchup.stateProfiles(state, { ...options, mode: context.mode }),
        safetyOptions(state, { ...options, mode: context.mode }));
    const score = baseScore(spot, context) + routeScore
        + variation + efficiencyAdjustment - localityPenalty - huntingGroundPenalty
        - targetMatchup.penalty - (targetMatchup.eligible ? 0 : 10000);

    return {
        score,
        route,
        routeScore,
        tags,
        role: context.role,
        mode: context.mode,
        level: context.level,
        levelGap: Math.abs(Number(spot.avgLevel || spot.minLevel || 1) - context.level),
        capacity,
        localityPenalty,
        huntingGroundPenalty,
        huntingGround,
        efficiencyAdjustment,
        targetMatchup,
        variation
    };
}

function routeSummary(match) {
    if (!match?.route) return null;
    return {
        id: match.route.id,
        name: match.route.name,
        reason: match.route.reason,
        role: match.role,
        mode: match.mode,
        tags: match.tags,
        source: 'c4_leveling_guides'
    };
}

function decorateSpot(spot, match) {
    if (!spot || !match?.route) return spot;
    return {
        ...spot,
        route: routeSummary(match)
    };
}

function rankedSpots(spots, state = {}, options = {}) {
    options = { ...options, matchupProfiles: TargetMatchup.stateProfiles(state, { ...options, mode: modeForState(state, options) }),
        spotEconomics: options.spotEconomics || invoke('GameServer/Bot/Economy/SpotEconomics').create(state,
            { timestamp: options.timestamp, mode: modeForState(state, options), members: options.capacityStates }) };
    return (spots || [])
        .map((spot) => {
            const match = scoreSpot(spot, state, options);
            return {
                spot: decorateSpot(spot, match),
                score: match.score,
                routeScore: match.routeScore,
                route: routeSummary(match),
                tags: match.tags,
                levelGap: match.levelGap,
                capacity: match.capacity,
                localityPenalty: match.localityPenalty,
                huntingGroundPenalty: match.huntingGroundPenalty,
                efficiencyAdjustment: match.efficiencyAdjustment,
                targetMatchup: match.targetMatchup,
                huntingGround: match.huntingGround
            };
        })
        .sort((a, b) => b.score - a.score);
}

function bestSpot(spots, state = {}, options = {}) {
    return rankedSpots(spots, state, options)
        .find((candidate) => candidate.huntingGround?.allowed !== false && candidate.targetMatchup?.eligible !== false) || null;
}

// May this bot hunt this ground (party-only ground alone needs its exceptional kit):
// the one ground rule, BotHuntingGroundPolicy over plain data (state: level, worn
// gear or options.equipment; options.mode) and the spot's tags: its canonical ones
// and the ones it carries (the searches read the first, the bodies and the cold
// round read the second: either marks the ground). The worker's spot searches
// (isSpotAllowedForState, spotAllowedReaderFor), the cold round (BackgroundResolver)
// and the hot body's ground checks (HuntingState) ask it.
function groundVerdict(spot, state = {}, options = {}) {
    const own = Array.isArray(spot?.tags) && spot.tagsAuthoritative !== true ? spot.tags : null;
    const tags = own?.length ? uniq([...tagsForSpot(spot), ...own]) : tagsForSpot(spot);
    return BotHuntingGroundPolicy.evaluate(spot, state, { ...options, tags });
}

// One spot: the reader's checks without its closure (the source route reader).
function isSpotAllowedForState(spot, state = {}, options = {}) {
    return groundVerdict(spot, state, options).allowed
        && TargetMatchup.spotMatchup(spot, TargetMatchup.stateProfiles(state, { ...options, mode: modeForState(state, options) }),
            safetyOptions(state, options)).eligible;
}

// A spot search asks this for many spots of one bot with one state and
// options. The matchup profiles and safety options depend only on
// those, so they are read once, on the first spot that passes the hunting
// ground check. Exact only while state and options stay unchanged; without
// options.matchupProfiles or options.timestamp the profiles read the clock
// once here instead of once per spot.
function spotAllowedReaderFor(state = {}, options = {}) {
    let profiles = null;
    let safety = null;
    return (spot) => {
        if (!groundVerdict(spot, state, options).allowed) return false;
        if (profiles === null) {
            profiles = TargetMatchup.stateProfiles(state, { ...options, mode: modeForState(state, options) });
            safety = safetyOptions(state, options);
        }
        return TargetMatchup.spotMatchup(spot, profiles, safety).eligible;
    };
}

// spotAllowedReaderFor for a spot a solo bot picks ahead as an item's source:
// the same verdict the source walk reads (BotTargetMatchup.readyProfiles).
// Staying on a spot keeps reading this moment.
function readySpotReaderFor(state = {}, options = {}) {
    const profiles = TargetMatchup.stateProfiles(state, { ...options, mode: modeForState(state, options) });
    return spotAllowedReaderFor(state, { ...options,
        matchupProfiles: TargetMatchup.readyProfiles(profiles, state, options.timestamp ?? Date.now()) });
}

// The matchup's safety options for the state: solo safety outside a party
// or duo, and the recovery's lower target level while it has a penalty.
function safetyOptions(state, options = {}) {
    const soloSafety = !['party', 'duo'].includes(modeForState(state, options));
    const recovery = soloSafety && spotRiskPolicy().recoveryFor(state);
    return { soloSafety, maxTargetLevel: recovery?.levelPenalty > 0 ? targetLevelForState(state) : null };
}

module.exports = {
    ROUTES,
    roleForState,
    modeForState,
    targetLevelForState,
    tagsForSpot,
    capacityForSpot,
    roomForSpot,
    localityPenaltyForSpot,
    isSpotAllowedForState,
    groundVerdict,
    safetyOptions,
    spotAllowedReaderFor,
    readySpotReaderFor,
    scoreSpot,
    routeMatchFor,
    rankedSpots,
    bestSpot,
    decorateSpot
};
