const ClassProgression = invoke('GameServer/ClassProgression');
const GearSkillHints = invoke('GameServer/Bot/AI/GearSkillHints');
const ItemTemplateIndex = require('../GameServer/Item/ItemTemplateIndex');
const InventorySummary = require('../GameServer/Bot/Population/InventorySummary');
const http = require('http');
const fs = require('fs');
const path = require('path');

const PUBLIC_DIR = path.join(__dirname, 'public');
const ITEM_ICON_CATALOG_DIR = path.join(PUBLIC_DIR, 'item-icons');
const ITEM_ICON_MANIFEST_PATH = path.join(ITEM_ICON_CATALOG_DIR, 'index.json');
const KNOWLEDGE_BASE_DIR = path.join(__dirname, '..', '..', 'data', 'KnowledgeBase');
const { searchPlayers } = require('./CharacterSearch');
const CastleSieges = require('./CastleSieges');
const { createKnowledgeBaseService } = require('./KnowledgeBaseService');
const { createExportedCatalogue } = require('../GameServer/Knowledge/ExportedCatalogueAdapter');
const GameCatalogue = require('../GameServer/Knowledge/GameDataCatalogue');
const { createJsonResponseCache, sendCachedJson } = require('./JsonResponseCache');
const { createAgeCache } = require('./AgeCache');
const marketJson = createJsonResponseCache(() => marketSnapshot());
const ActorEconomy = require('./ActorEconomyProjection');
const { createActorCollections } = require('./ActorCollections');
const BotBrainContext = invoke('GameServer/Bot/AI/BotBrainContext');
const DecisionEvents = invoke('GameServer/Bot/AI/DecisionEvents');
const BotPersona = invoke('GameServer/Bot/AI/BotPersona');
const BotServiceIdentity = invoke('GameServer/Bot/AI/BotServiceIdentity');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const BackgroundPartyState = invoke('GameServer/Bot/Population/BackgroundPartyState');
const ClanCrestService = invoke('GameServer/Clan/ClanCrestService');
const ClanCrestGeneration = invoke('GameServer/Clan/CrestGeneration/Runtime');
const { monogramColors } = require('../GameServer/Clan/CrestGeneration/Monogram');
const ClanGoalService = invoke('GameServer/Clan/ClanGoalService');
const ClanOrderService = invoke('GameServer/Clan/ClanOrderService');
const ClanService = invoke('GameServer/Clan/ClanService');
const ClanSimulationConfig = invoke('GameServer/Clan/ClanSimulationConfig');
const Database = invoke('Database');
const MarketTradeOverviewReader = invoke('MarketTradeOverviewReader');
const ColdSimulationCoordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
const HotResourceCompetition = invoke('GameServer/Bot/AI/HotResourceCompetition');
const ClanSocialRuntime = invoke('GameServer/Clan/ClanSocialRuntime');
const HistoryDatabase = invoke('HistoryDatabase');
const PopulationConfig = invoke('GameServer/Bot/Population/PopulationConfig');
const PlayerActivitySignal = invoke('GameServer/Bot/Population/PlayerActivitySignal');
const ProgressionRates = invoke('GameServer/ProgressionRates');
const DataCache = invoke('GameServer/DataCache');
const { equipmentValue, liveEquipmentValue } = invoke('GameServer/Item/EquipmentValue');
const WorldAreaCatalog = invoke('GameServer/World/WorldAreaCatalog');
const Mammon = require('../GameServer/Events/SevenSigns/Mammon');
const WorldProjection = invoke('WorldObserver/WorldObserverProjection');
// Main-thread cost of the open map: durations observer_dynamic (hot actors per
// /world/changes poll), observer_changes, observer_status, observer_cold_change
// (changed cold actors coalesced per poll), observer_json.
const Diagnostics = invoke('GameServer/Bot/Economy/EconomyDiagnostics');
const MIME_TYPES = {
    '.html': 'text/html; charset=utf-8',
    '.css': 'text/css; charset=utf-8',
    '.js': 'application/javascript; charset=utf-8',
    '.json': 'application/json; charset=utf-8',
    '.svg': 'image/svg+xml; charset=utf-8',
    '.png': 'image/png',
    '.jpg': 'image/jpeg',
    '.jpeg': 'image/jpeg',
    '.webp': 'image/webp'
};
const OBSERVER_IDLE_CACHE_MS = 2000;
const WORLD_EPOCH = `${process.pid}-${Date.now().toString(36)}`;
// The observer refreshes its map every 2s, but bot state is deliberately much
// slower-moving than the player-facing game world. Reuse the expensive
// 1776-state snapshot for 30s while a player is online instead of rebuilding
// it every 5-10s and adding avoidable main-process allocation/GC pressure.
const OBSERVER_PLAYER_CACHE_MS = 30000;
const OBSERVER_PARTY_CACHE_MS = 30000;
const snapshotCache = {
    json: null,
    etag: null,
    revision: 0,
    bytes: 0,
    generatedAt: 0,
    inFlight: null,
    builds: 0,
    hits: 0
};

const WORLD_BOUNDS = {
    minX: -131072,
    maxX: 229376,
    minY: -262144,
    maxY: 262144
};

const MAP_TILES = require('./public/mapAtlas').metadata;

const REGION_LABELS = [
    { name: 'Talking Island', locX: -84318, locY: 244579, kind: 'town' },
    { name: 'Gludin', locX: -80826, locY: 149775, kind: 'town' },
    { name: 'Gludio', locX: -12672, locY: 122776, kind: 'town' },
    { name: 'Dion', locX: 15664, locY: 142979, kind: 'town' },
    { name: 'Giran', locX: 83400, locY: 147943, kind: 'town' },
    { name: 'Oren', locX: 82960, locY: 53177, kind: 'town' },
    { name: 'Aden', locX: 146785, locY: 25813, kind: 'town' },
    { name: "Hunter's Village", locX: 117110, locY: 76883, kind: 'town' },
    { name: 'Heine', locX: 111395, locY: 219000, kind: 'town' },
    { name: 'Goddard', locX: 147725, locY: -56517, kind: 'town' },
    { name: 'Rune', locX: 43835, locY: -47749, kind: 'town' },
    { name: 'Elven Village', locX: 46934, locY: 51467, kind: 'starter' },
    { name: 'Dark Elven Village', locX: 9745, locY: 15606, kind: 'starter' },
    { name: 'Orc Village', locX: -44133, locY: -113911, kind: 'starter' },
    { name: 'Dwarven Village', locX: 115120, locY: -178212, kind: 'starter' }
];

function raidBossCatalog() {
    return (GameCatalogue.native().raidBossDefinitions() || [])
        .map(({ spawn, npc }) => ({
            id: Number(npc.selfId),
            name: npc.template.name || spawn.name || `Raid boss ${npc.selfId}`,
            level: Number(npc.template.level || 0),
            respawnMs: require('../GameServer/RaidBoss/RespawnPolicy').RESPAWN_DELAY_MS,
            spawnLoc: spawn.coords?.[0]
                ? {
                    locX: Number(spawn.coords[0].locX),
                    locY: Number(spawn.coords[0].locY),
                    locZ: Number(spawn.coords[0].locZ)
                }
                : null
        }));
}

function raidBossLocation(loc) {
    if (!loc) return { name: 'Unknown location', area: null };
    const area = WorldAreaCatalog.publicArea(WorldAreaCatalog.resolve(loc));
    if (area) return { name: area.name, area };

    const nearest = REGION_LABELS
        .map((label) => ({
            label,
            distance: Math.hypot(Number(loc.locX) - label.locX, Number(loc.locY) - label.locY)
        }))
        .sort((left, right) => left.distance - right.distance)[0];
    return { name: nearest?.label?.name || 'Unknown location', area: null };
}

function liveRaidBosses(world) {
    return (world?.npc?.spawns || [])
        .filter((npc) => (
            npc?.fetchIsRaidBoss?.() === true &&
            npc?.state?.fetchDead?.() !== true &&
            npc?.isDead?.() !== true
        ));
}

function raidBossSnapshot(now = Date.now()) {
    const World = invoke('GameServer/World/World');
    const RaidBossState = invoke('GameServer/World/RaidBossState');
    const liveById = new Map(liveRaidBosses(World)
        .map((npc) => [Number(npc.fetchSelfId?.() || 0), npc])
        .filter(([id]) => id > 0));

    const bosses = raidBossCatalog().map((definition) => {
        const live = liveById.get(definition.id) || null;
        const persisted = RaidBossState.get(definition.id);
        const respawnAt = !live && Number(persisted?.respawnTime || 0) > now
            ? Number(persisted.respawnTime)
            : null;
        const loc = live ? actorLoc(live) : definition.spawnLoc;
        const location = raidBossLocation(loc);
        return {
            id: definition.id,
            name: definition.name,
            level: definition.level,
            status: live ? 'alive' : respawnAt ? 'respawning' : 'missing',
            objectId: live ? Number(live.fetchId?.() || 0) : null,
            loc,
            spawnLoc: definition.spawnLoc,
            location,
            respawnAt,
            remainingMs: respawnAt ? Math.max(0, respawnAt - now) : 0,
            respawnMs: definition.respawnMs
        };
    }).sort((left, right) => left.name.localeCompare(right.name));

    return {
        generatedAt: now,
        total: bosses.length,
        counts: {
            alive: bosses.filter((boss) => boss.status === 'alive').length,
            respawning: bosses.filter((boss) => boss.status === 'respawning').length,
            missing: bosses.filter((boss) => boss.status === 'missing').length
        },
        bosses
    };
}

function isEnabled() {
    const config = options.default.WorldObserver || {};
    return config.enabled !== false && String(config.enabled || 'true').toLowerCase() !== 'false';
}

function safePercent(value) {
    const number = Number(value || 0);
    return Math.max(0, Math.min(100, Math.round(number * 100)));
}

function actorLoc(actor) {
    return {
        locX: actor.fetchLocX(),
        locY: actor.fetchLocY(),
        locZ: actor.fetchLocZ()
    };
}

function actorVitals(actor) {
    return {
        hp: actor.fetchHp(),
        maxHp: actor.fetchMaxHp(),
        hpPct: safePercent(actor.fetchHp() / Math.max(1, actor.fetchMaxHp())),
        mp: actor.fetchMp(),
        maxMp: actor.fetchMaxMp(),
        mpPct: safePercent(actor.fetchMp() / Math.max(1, actor.fetchMaxMp()))
    };
}

function normalizedClassId(value) {
    if (value === null || value === undefined || value === '') return null;
    const classId = Number(value);
    return Number.isInteger(classId) && classId >= 0 ? classId : null;
}

function className(value) {
    const classId = normalizedClassId(value);
    if (classId === null) return null;
    return ClassProgression.firstClassRow(DataCache.classTemplates || [], classId)
        ?.template?.class || null;
}

function classCatalog() {
    return ClassProgression.classDirectory(DataCache.classTemplates || []);
}

const RACE_NAMES = Object.freeze({
    0: 'Human',
    1: 'Elf',
    2: 'Dark Elf',
    3: 'Orc',
    4: 'Dwarf'
});

function normalizedRaceId(value, classId = null) {
    if (value !== null && value !== undefined && value !== '') {
        const raceId = Number(value);
        if (Number.isInteger(raceId) && RACE_NAMES[raceId]) return raceId;
    }
    const normalized = normalizedClassId(classId);
    if (normalized === null) return null;
    const raceId = Number(ClassProgression.firstClassRow(DataCache.classTemplates || [], normalized)
        ?.template?.race);
    return Number.isInteger(raceId) && RACE_NAMES[raceId] ? raceId : null;
}

function raceMetadata(value, classId = null) {
    const raceId = normalizedRaceId(value, classId);
    return { raceId, raceName: raceId === null ? null : RACE_NAMES[raceId] };
}

function isPkActor(actor) {
    return Number(actor?.fetchKarma?.() || 0) > 0;
}

function playerCharacterSessions() {
    const World = invoke('GameServer/World/World');
    return (World.user?.sessions || []).filter(session => session.playerAutopilot
        ? !session.characterLeaving && session.actor?.fetchIsOnline() === true
        : PlayerActivitySignal.isRealPlayerSession(session));
}

function observerCacheTtl(now = Date.now()) {
    const World = invoke('GameServer/World/World');
    const sessions = World.user?.sessions || [];
    const activity = PlayerActivitySignal.observe({
        sessions,
        realPlayers: sessions.filter(PlayerActivitySignal.isRealPlayerSession),
        now,
        graceMs: PopulationConfig.playerProtectionGraceMs
    });
    if (activity.activeParty) return OBSERVER_PARTY_CACHE_MS;
    if (activity.protected) return OBSERVER_PLAYER_CACHE_MS;
    return OBSERVER_IDLE_CACHE_MS;
}

function compactPlayer(session) {
    const actor = session.actor;
    const classId = normalizedClassId(actor.fetchClassId?.());
    const race = raceMetadata(actor.fetchRace?.(), classId);
    const loc = actorLoc(actor);
    const area = WorldAreaCatalog.publicArea(WorldAreaCatalog.resolve(loc));
    const sessions = invoke('GameServer/World/World').user?.sessions || [];
    const hasCompanions = sessions.some((member) => member.partyCompanion === true && member.followPlayerSession === session);
    return {
        id: actor.fetchId(),
        name: actor.fetchName(),
        level: actor.fetchLevel(),
        classId,
        className: className(classId),
        ...race,
        exp: Number(actor.fetchExp?.() || 0),
        adena: liveAdena(actor),
        equipmentValue: liveEquipmentValue(actor),
        loc,
        area,
        party: hasCompanions ? {
            id: `player_${actor.fetchId()}`,
            leaderId: actor.fetchId(),
            leader: { id: actor.fetchId(), name: actor.fetchName(), kind: 'player' },
            role: 'player'
        } : null,
        vitals: actorVitals(actor),
        online: !!actor.fetchIsOnline(),
        intent: session.playerAutopilot ? 'autopilot' : actor.fetchIsOnline() ? 'online' : 'offline',
        isPk: isPkActor(actor)
    };
}

function isStaticServiceSession(session) {
    return BotServiceIdentity.isStaticService(session);
}

function compactHotBot(status, pkIds = new Set(), session = null) {
    const classId = normalizedClassId(status.classId);
    const race = raceMetadata(session?.actor?.fetchRace?.(), classId);
    const area = WorldAreaCatalog.publicArea(WorldAreaCatalog.resolve(status.loc));
    return {
        id: status.id,
        name: status.name,
        phase: 'hot',
        level: status.level,
        classId,
        className: className(classId),
        ...race,
        exp: Number(session?.actor?.fetchExp?.() || 0),
        adena: liveAdena(session?.actor),
        equipmentValue: liveEquipmentValue(session?.actor),
        mode: status.mode,
        intent: status.intent,
        role: status.role,
        home: status.home,
        region: area?.name || status.region || status.home?.region || null,
        area,
        loc: status.loc,
        vitals: {
            hpPct: safePercent(status.vitals?.hpPct),
            mpPct: safePercent(status.vitals?.mpPct)
        },
        target: status.target ? {
            type: status.target.type,
            name: status.target.name || null,
            distance: status.target.distance ? Math.round(status.target.distance) : null
        } : null,
        party: status.party ? {
            id: status.party.id || (session?.partyCompanion && session.followPlayerSession?.actor
                ? `player_${session.followPlayerSession.actor.fetchId()}` : null),
            leader: compactPartyLeader(status.party.leader),
            leaderId: Number(status.party.leader?.id || 0) || null,
            stance: status.party.stance,
            role: status.party.role
        } : null,
        spot: status.spot ? {
            id: status.spot.id,
            name: area?.name || status.spot.name,
            minLevel: status.spot.minLevel,
            maxLevel: status.spot.maxLevel,
            density: status.spot.density
        } : null,
        movement: status.movement,
        nearby: status.nearby,
        trade: status.trade,
        blockers: status.blockers || [],
        lastSocialEvent: status.lastSocialEvent || null,
        roleDecision: status.roleDecision || null,
        staticService: isStaticServiceSession(session),
        isPk: pkIds.has(Number(status.id))
    };
}

let persistedPkIds = new Set();

async function refreshPersistedPkIds() {
    const rows = await Database.execute(['SELECT id FROM characters WHERE karma > 0', []], 'observer:pk-ids');
    const previous = persistedPkIds;
    persistedPkIds = new Set(rows.map(row => Number(row.id)));
    return new Set([...previous, ...persistedPkIds]);
}

function compactStateBot(state, hotIds, leaderState = null) {
    if (hotIds.has(Number(state.characterId))) return null;
    const stats = state.stats || {};
    const classId = normalizedClassId(stats.classId ?? stats.classProgressionClassId);
    const race = raceMetadata(stats.race ?? state.race, classId);
    const leaderId = coldLeaderId(state);
    const loc = state.loc || { locX: 0, locY: 0, locZ: 0 };
    const area = WorldAreaCatalog.publicArea(WorldAreaCatalog.resolve(loc));
    return {
        id: Number(state.characterId),
        name: state.name || 'Bot',
        phase: state.phase || 'cold',
        level: Number(state.level || 1),
        classId,
        className: className(classId),
        ...race,
        exp: Number(state.exp || 0),
        adena: Number(state.adena || 0),
        equipmentValue: coldEquipmentValue(state),
        mode: state.activity || 'hunting',
        intent: state.phase === 'warm' ? 'background_active' : 'background_resolve',
        role: state.party?.role || stats.role || 'dps',
        region: area?.name || state.currentRegion || state.homeRegion || null,
        area,
        home: {
            region: state.homeRegion || null,
            visitor: false
        },
        loc,
        vitals: {
            hpPct: safePercent(Number(state.vitals?.hp || 0) / Math.max(1, Number(state.vitals?.maxHp || 1))),
            mpPct: safePercent(Number(state.vitals?.mp || 0) / Math.max(1, Number(state.vitals?.maxMp || 1)))
        },
        target: null,
        party: state.party?.partyId ? {
            id: state.party.partyId,
            role: state.party.role || state.stats?.role || 'dps',
            leaderId,
            leader: coldPartyLeader(state, leaderState)
        } : null,
        spot: state.spotId ? { id: state.spotId, name: area?.name || state.spotId } : null,
        movement: { moving: false, towards: false, stuckTicks: 0 },
        nearby: null,
        trade: null,
        blockers: state.activity === 'dead' ? ['dead'] : [],
        updatedAt: state.updatedAt || 0,
        staticService: BotServiceIdentity.isStaticService(state),
        isPk: state.karma !== undefined ? Number(state.karma) > 0
            : persistedPkIds.has(Number(state.characterId)) || state.activity === 'pk_hunting'
    };
}

const EQUIPMENT_SLOTS = {
    1: 'earring',
    2: 'earring',
    3: 'necklace',
    4: 'ring',
    5: 'ring',
    6: 'head',
    7: 'weapon',
    8: 'shield',
    9: 'gloves',
    10: 'chest',
    11: 'legs',
    12: 'feet',
    13: 'cloak',
    14: 'two-handed weapon',
    15: 'full armor'
};
const projectionRuntime = {
    initialized: false,
    initializing: null,
    dynamicKeys: new Set(),
    pendingColdIds: new Set(),
    coldReset: false,
    unsubscribe: null
};
// Read through worldStatus().runtime.developerDiagnostics.observer.
const observerStats = { clanContributionBuilds: 0, clanContributionReuses: 0 };
const PROJECTION_FIELDS = Object.freeze([
    'id', 'name', 'phase', 'mode', 'intent', 'role', 'level', 'classId', 'className',
    'raceId', 'exp', 'adena', 'equipmentValue', 'loc', 'area', 'region', 'online',
    'staticService', 'isPk', 'blockers', 'updatedAt', 'party'
]);

function equipmentSlot(slot) {
    if (typeof slot === 'string' && slot.trim() && !/^\d+$/.test(slot.trim())) return slot;
    return EQUIPMENT_SLOTS[Number(slot)] || (slot ? `slot ${slot}` : 'other');
}

let itemIconCatalogCache = null;
let knowledgeBaseServiceCache = null;
let clanOrderItemCatalogSource = null;
let clanOrderItemCatalogCache = null;

function normalizeItemName(value) {
    return String(value || '')
        .normalize('NFKC')
        .toLowerCase()
        .replace(/[’‘]/g, "'")
        .replace(/\s+/g, ' ')
        .trim();
}

const CLAN_BOT_MEMBER_SQL = `(
    (
        c.username LIKE 'bot_pop_%'
        OR c.username LIKE 'bot_scale_%'
        OR life.accountName LIKE 'bot_pop_%'
        OR life.accountName LIKE 'bot_scale_%'
        OR json_extract(CASE WHEN json_valid(COALESCE(life.statsJson, '{}')) THEN life.statsJson ELSE '{}' END, '$.generatedCold') = 1
    )
    AND c.username NOT LIKE 'bot_craft_%'
    AND COALESCE(life.accountName, '') NOT LIKE 'bot_craft_%'
    AND COALESCE(json_extract(CASE WHEN json_valid(COALESCE(life.statsJson, '{}')) THEN life.statsJson ELSE '{}' END, '$.craftStationId'), '') = ''
    AND COALESCE(json_extract(CASE WHEN json_valid(COALESCE(life.statsJson, '{}')) THEN life.statsJson ELSE '{}' END, '$.craftShop'), '') = ''
)`;

function observerJson(raw, fallback = {}) {
    if (raw && typeof raw === 'object' && !Array.isArray(raw)) return raw;
    try {
        const value = JSON.parse(raw || '{}');
        return value && typeof value === 'object' && !Array.isArray(value) ? value : fallback;
    } catch (_) {
        return fallback;
    }
}

function clanNumber(value, fallback = 0) {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

function compactClanGoal(raw) {
    const goal = raw && raw.goal ? raw.goal : raw;
    if (!goal || typeof goal !== 'object') return null;
    const targetItemId = clanNumber(goal.target?.itemId) || null;
    const storedItemName = goal.target?.itemName || null;
    const targetItemName = !storedItemName || storedItemName === `Item ${targetItemId}`
        ? itemTemplate(targetItemId)?.template?.name || storedItemName
        : storedItemName;
    const targetIcon = targetItemId ? itemIconFor(null, targetItemId, targetItemName, null) : null;
    const target = goal.target ? {
        itemId: targetItemId,
        itemName: targetItemName,
        iconUrl: targetIcon?.url || null,
        npcId: clanNumber(goal.target.npcId || goal.plan?.sourceId) || null,
        npcName: goal.target.npcName || null
    } : null;
    if (target && clanNumber(goal.target.memberId) > 0) {
        target.memberId = clanNumber(goal.target.memberId);
        target.memberName = goal.target.memberName || null;
        target.memberLevel = clanNumber(goal.target.memberLevel) || null;
        target.slot = clanNumber(goal.target.slot) || null;
        target.grade = goal.target.grade || null;
        target.strategy = goal.target.strategy || null;
    }
    return {
        status: String(goal.status || ''),
        type: String(goal.type || ''),
        progress: clanNumber(goal.progress),
        required: clanNumber(goal.required),
        target,
        plan: goal.plan ? {
            kind: goal.plan.kind || null,
            reasonCode: goal.plan.reasonCode || null,
            label: goal.plan.label || null
        } : null,
        failureCount: clanNumber(goal.failureCount),
        updatedAt: clanNumber(goal.updatedAt || raw.updatedAt)
    };
}

function compactClanCraftPlan(goal, members, warehouse, knowledge = []) {
    if (goal?.plan?.kind !== 'craft' || goal.controlledBy === 'player' || ['completed', 'cancelled'].includes(goal.status)) return null;
    const carrier = members.find(member => Number(member.id) === Number(goal.target?.memberId));
    const stats = observerJson(carrier?.statsJson);
    const plan = stats.equipmentPlan;
    if (!goal.goalKey || !plan || plan.strategy !== 'craft' || plan.clanGoal?.goalKey !== goal.goalKey
        || Number(plan.target?.selfId) !== Number(goal.target?.itemId)) {
        return { reasonCode: 'clan_craft_plan_pending', craft: null };
    }
    const Crafting = require('../GameServer/Clan/ClanCraftingPolicy');
    const ColdCrafting = invoke('GameServer/Bot/Economy/ColdCraftingService');
    const recipe = Crafting.resolveRecipe(plan.recipeId);
    if (!recipe) return { reasonCode: 'clan_craft_recipe_unavailable', craft: null };
    const providers = Object.fromEntries(Object.entries(plan.craftProviders || {}).map(([id, provider]) => [id,
        { ...provider, known: knowledge.some(row => Number(row.characterId) === Number(provider.characterId) && Number(row.recipeId) === Number(id)) }]));
    const inventory = InventorySummary.read(carrier.inventorySummary);
    for (const row of warehouse) {
        const id = Number(row.selfId);
        inventory[id] = { selfId: id, amount: Number(inventory[id]?.amount || 0)
            + Math.max(0, Number(row.amount || 0) - Number(row.reservedAmount || 0)) };
    }
    const demand = Crafting.requirements(recipe, inventory, null, 1, providers, plan.componentRecipes);
    const provider = providers[recipe.recipeId];
    const crafter = members.find(member => Number(member.id) === Number(provider?.characterId));
    const traveling = carrier.activity === 'traveling' && stats.travel?.arrivalActivity === 'crafting';
    const crafting = carrier.activity === 'crafting';
    const gathering = !traveling && !crafting && carrier.activity === 'grouped';
    const ready = gathering ? null : ColdCrafting.readyRecipeFor({ inventory, stats: { ...stats, equipmentPlan: { ...plan, craftProviders: providers } } }, recipe);
    const blocked = goal.status === 'blocked' || plan.status === 'blocked';
    const reasonCode = blocked ? 'clan_craft_route_blocked' : traveling ? 'clan_craft_traveling' : crafting ? 'clan_craft_in_progress' : gathering ? 'clan_craft_party_resources'
        : ready?.recipeId === recipe.recipeId ? 'clan_craft_ready' : ready ? 'clan_craft_component_ready' : 'clan_craft_collecting_materials';
    const itemName = id => ClanOrderService.itemSnapshot(ClanOrderService.itemTemplate(id))?.itemName || `Item ${id}`;
    return { kind: 'craft', reasonCode, craft: compactClanCraft({
        recipeId: recipe.recipeId, recipeItemId: recipe.recipeItemId, level: recipe.level,
        successRate: recipe.successRate, productCount: recipe.productCount,
        crafterName: crafter?.name || (provider ? 'Unavailable' : 'Public crafting service'),
        learned: provider ? provider.known : true,
        customerName: carrier.name, activity: carrier.activity,
        stage: blocked ? 'blocked' : traveling || crafting || ready ? ready && ready.recipeId !== recipe.recipeId ? 'components' : 'crafting' : 'resources',
        nextItemName: ready ? itemName(ready.productId) : plan.next?.itemId ? itemName(plan.next.itemId) : null,
        sourceName: ready ? null : plan.next?.npcName || null,
        sourceKind: plan.next?.sourceKind || plan.next?.kind || null,
        materials: [...demand].map(([selfId, required]) => ({ selfId, name: itemName(selfId), required,
            available: Number(inventory[selfId]?.amount || 0), missing: Math.max(0, required - Number(inventory[selfId]?.amount || 0)),
            component: !!plan.componentRecipes?.[selfId] }))
    }) };
}

function clanOverviewQuery() {
    return Database.execute([`
        WITH member_projection AS MATERIALIZED (
            SELECT c.id, c.clanId, c.level, c.isOnline,
                   CASE WHEN ${CLAN_BOT_MEMBER_SQL} THEN 1 ELSE 0 END AS isBot,
                   CASE WHEN c.isOnline = 1 OR life.phase = 'hot' THEN 1 ELSE 0 END AS isOnlineNow,
                   CASE WHEN life.phase = 'hot' THEN 1 ELSE 0 END AS isHot
            FROM characters c
            LEFT JOIN bot_life_state life ON life.characterId = c.id
            WHERE c.clanId != 0
        )
        SELECT clans.id, clans.name, clans.level, clans.leaderId,
               clans.crestId, clans.allyCrestId,
               leader.name AS leaderName,
               simulated.version AS simulationVersion,
               simulated.mode AS simulationMode,
               simulated.createdAt AS simulationCreatedAt,
               simulated.updatedAt AS simulationUpdatedAt,
               simulated.stateJson,
               COUNT(member_projection.id) AS memberCount,
               COALESCE(SUM(member_projection.isBot), 0) AS botMembers,
               COALESCE(SUM(CASE WHEN member_projection.isBot = 0 THEN 1 ELSE 0 END), 0) AS playerMembers,
               COALESCE(SUM(member_projection.isOnlineNow), 0) AS onlineMembers,
               COALESCE(SUM(CASE WHEN member_projection.isBot = 1 THEN member_projection.isOnlineNow ELSE 0 END), 0) AS botOnlineMembers,
               COALESCE(SUM(member_projection.isHot), 0) AS hotMembers,
               COALESCE(AVG(member_projection.level), 0) AS averageLevel,
               COALESCE(MAX(member_projection.level), 0) AS highestLevel,
               COALESCE(MIN(member_projection.level), 0) AS lowestLevel
        FROM clans
        LEFT JOIN characters leader ON leader.id = clans.leaderId
        LEFT JOIN member_projection ON member_projection.clanId = clans.id
        LEFT JOIN clan_simulation_clans simulated ON simulated.clanId = clans.id
        GROUP BY clans.id
        ORDER BY clans.level DESC, memberCount DESC, clans.name COLLATE NOCASE ASC
    `, [], { read: true }], 'observer:clans');
}

// The newest id moves when a row is added and the row count when one leaves (a
// deleted member or a dissolved clan takes its rows by cascade); the sums scan
// the whole history and are rebuilt only when either moved.
const clanContributions = { tail: -1, count: -1, rows: [] };
async function clanContributionTotals() {
    const [row] = await Database.execute(
        ['SELECT COALESCE(MAX(id), 0) AS tail, COUNT(*) AS n FROM clan_contributions', []],
        'observer:clan-contribution-tail');
    const tail = Number(row?.tail || 0);
    const count = Number(row?.n || 0);
    if (tail === clanContributions.tail && count === clanContributions.count) {
        observerStats.clanContributionReuses += 1;
        return clanContributions.rows;
    }
    const rows = await Database.execute([`
        SELECT clanId, targetLevel, COUNT(*) AS entries, COALESCE(SUM(amount), 0) AS amount
        FROM clan_contributions
        GROUP BY clanId, targetLevel
        ORDER BY clanId ASC, targetLevel ASC
    `, []], 'observer:clan-contributions');
    observerStats.clanContributionBuilds += 1;
    clanContributions.tail = tail;
    clanContributions.count = count;
    clanContributions.rows = rows;
    return rows;
}

function clanAuxiliaryRows() {
    const bloodMarkId = Number(ClanSimulationConfig.bloodMarkItemId || 1419);
    return Promise.all([
        Database.execute([`
            SELECT clanId,
                   COALESCE(SUM(CASE WHEN selfId = 57 THEN amount ELSE 0 END), 0) AS adena,
                   COALESCE(SUM(CASE WHEN selfId = ? THEN amount ELSE 0 END), 0) AS bloodMarks,
                   COUNT(*) AS itemStacks
            FROM clan_warehouse_items
            WHERE amount > 0
            GROUP BY clanId
        `, [bloodMarkId]], 'observer:clan-warehouse'),
        clanContributionTotals(),
        Database.execute([`
            SELECT clanId, COUNT(*) AS openDemands,
                   COALESCE(SUM(amount), 0) AS requestedUnits,
                   MAX(updatedAt) AS latestDemandAt
            FROM clan_market_demands
            WHERE status = 'open'
            GROUP BY clanId
        `, []], 'observer:clan-demands'),
        Database.execute([`
            SELECT clanId, COUNT(*) AS activeOperations,
                   MAX(createdAt) AS latestOperationAt
            FROM clan_operations
            WHERE status = 'active'
            GROUP BY clanId
        `, []], 'observer:clan-operations'),
        Database.execute([`
            SELECT clanId,
                   COALESCE(SUM(CASE WHEN status = 'pending' THEN 1 ELSE 0 END), 0) AS pending,
                   COALESCE(SUM(CASE WHEN status = 'running' THEN 1 ELSE 0 END), 0) AS running,
                   MAX(updatedAt) AS latestActionAt
            FROM clan_actions
            WHERE status IN ('pending', 'running')
            GROUP BY clanId
        `, []], 'observer:clan-actions')
    ]).then(([warehouse, contributions, demands, operations, actions]) => ({ warehouse, contributions, demands, operations, actions }));
}

function compactClanStrategy(value) {
    const Policy = invoke('GameServer/Clan/ClanStrategyPolicy');
    if (invoke('GameServer/Clan/ClanSimulationConfig').strategicManagementEnabled === false) return null;
    if (value?.version !== 1 || !Policy.LABELS[value.objective]) return null;
    const descriptions = {
        advance_clan: `Reach clan level ${clanNumber(value.target?.level)}`,
        equip_roster: `Complete ${clanNumber(value.target?.upgrades?.length)} member upgrades`,
        raid_preparation: 'Prepare the roster and complete a useful raid upgrade',
        recruit: `Build a ${clanNumber(value.target?.members)} member core${value.target?.roles?.length ? `; needed: ${value.target.roles.filter(role => ['tank', 'healer', 'buffer'].includes(role)).join(', ')}` : ''}`,
        treasury: `Save ${clanNumber(value.target?.adena).toLocaleString('en-US')} Adena before discretionary purchases`,
        clan_hall: 'Acquire a residence and fund its maintenance', maintain: 'Continue personal progression and preserve clan resources'
    };
    return { objective: value.objective, label: Policy.LABELS[value.objective], description: descriptions[value.objective],
        status: ['active', 'completed', 'blocked'].includes(value.status) ? value.status : 'active',
        progress: clanNumber(value.progress), required: clanNumber(value.required), unit: String(value.unit || 'milestone').slice(0, 32),
        percent: Math.max(0, Math.min(100, clanNumber(value.percent))),
        reason: Policy.REASONS.includes(value.reason) ? value.reason : 'leader_preference',
        source: value.source === 'llm' ? 'llm' : 'deterministic', selectedAt: clanNumber(value.selectedAt),
        progressAt: clanNumber(value.progressAt), lastDecisionAt: clanNumber(value.lastDecisionAt),
        achievements: { upgrades: clanNumber(value.achievements?.upgrades) },
        history: (value.history || []).slice(-3).map(row => ({ label: Policy.LABELS[row.objective] || 'Clan objective',
            progress: clanNumber(row.progress), required: clanNumber(row.required), status: row.status })),
        inference: { requests: clanNumber(value.inference?.requests), promptTokens: clanNumber(value.inference?.promptTokens),
            completionTokens: clanNumber(value.inference?.completionTokens) } };
}

function compactClanOverview(row, auxiliary = {}) {
    const state = observerJson(row.stateJson);
    const warehouse = auxiliary.warehouse || {};
    const demand = auxiliary.demand || {};
    const operation = auxiliary.operation || {};
    const actions = auxiliary.actions || {};
    const memberCount = clanNumber(row.memberCount);
    const botMembers = clanNumber(row.botMembers);
    const id = clanNumber(row.id);
    const level = clanNumber(row.level);
    const crestId = clanNumber(row.crestId);
    const automationMode = row.simulationVersion
        ? String(row.simulationMode || 'autonomous')
        : null;
    return {
        id,
        name: String(row.name || ''),
        level,
        crestId,
        crestUrl: level >= 3 && id > 0 && crestId > 0 ? `/observer/api/clan/${id}/crest?v=${crestId}` : null,
        allyCrestId: clanNumber(row.allyCrestId),
        leaderId: clanNumber(row.leaderId) || null,
        leaderName: row.leaderName || null,
        automated: automationMode !== null,
        automationMode,
        autonomous: automationMode === 'autonomous',
        playerManaged: automationMode === 'player_managed',
        createdAt: clanNumber(row.simulationCreatedAt),
        updatedAt: clanNumber(row.simulationUpdatedAt || state.updatedAt),
        memberCount,
        botMembers,
        playerMembers: clanNumber(row.playerMembers),
        onlineMembers: clanNumber(row.onlineMembers),
        botOnlineMembers: clanNumber(row.botOnlineMembers),
        hotMembers: clanNumber(row.hotMembers),
        averageLevel: Math.round(clanNumber(row.averageLevel) * 10) / 10,
        highestLevel: clanNumber(row.highestLevel),
        lowestLevel: clanNumber(row.lowestLevel),
        warehouse: {
            adena: clanNumber(warehouse.adena),
            bloodMarks: clanNumber(warehouse.bloodMarks),
            itemStacks: clanNumber(warehouse.itemStacks)
        },
        contributions: auxiliary.contributions || [],
        market: {
            openDemands: clanNumber(demand.openDemands),
            requestedUnits: clanNumber(demand.requestedUnits),
            latestDemandAt: clanNumber(demand.latestDemandAt)
        },
        actions: {
            pending: clanNumber(actions.pending),
            running: clanNumber(actions.running),
            latestActionAt: clanNumber(actions.latestActionAt)
        },
        operations: {
            active: clanNumber(operation.activeOperations),
            latestAt: clanNumber(operation.latestOperationAt)
        },
        goal: compactClanGoal(state.goal),
        strategy: compactClanStrategy(state.strategy),
        productionGoal: level < 3 ? compactClanGoal(state.productionGoal) : null
    };
}

async function clanSnapshot() {
    const [rows, auxiliary] = await Promise.all([clanOverviewQuery(), clanAuxiliaryRows()]);
    const warehouseByClan = new Map(auxiliary.warehouse.map((row) => [Number(row.clanId), row]));
    const contributionsByClan = new Map();
    auxiliary.contributions.forEach((row) => {
        const clanId = Number(row.clanId);
        if (!contributionsByClan.has(clanId)) contributionsByClan.set(clanId, []);
        contributionsByClan.get(clanId).push({
            targetLevel: clanNumber(row.targetLevel),
            entries: clanNumber(row.entries),
            amount: clanNumber(row.amount)
        });
    });
    const demandsByClan = new Map(auxiliary.demands.map((row) => [Number(row.clanId), row]));
    const operationsByClan = new Map(auxiliary.operations.map((row) => [Number(row.clanId), row]));
    const actionsByClan = new Map(auxiliary.actions.map((row) => [Number(row.clanId), row]));
    const clans = rows.map((row) => compactClanOverview(row, {
        warehouse: warehouseByClan.get(Number(row.id)),
        contributions: contributionsByClan.get(Number(row.id)) || [],
        demand: demandsByClan.get(Number(row.id)),
        operation: operationsByClan.get(Number(row.id)),
        actions: actionsByClan.get(Number(row.id))
    }));
    const totals = clans.reduce((summary, clan) => {
        summary.members += clan.memberCount;
        summary.bots += clan.botMembers;
        summary.players += clan.playerMembers;
        summary.online += clan.onlineMembers;
        summary.autonomous += clan.autonomous ? 1 : 0;
        summary.playerManaged += clan.playerManaged ? 1 : 0;
        summary.levels[clan.level] = (summary.levels[clan.level] || 0) + 1;
        return summary;
    }, { members: 0, bots: 0, players: 0, online: 0, autonomous: 0, playerManaged: 0, levels: {} });
    return { generatedAt: Date.now(), total: clans.length, totals, clans };
}

// The directory is shared by every open tab's 10 s poll and by each clan card
// (clanDetail reads its overview from it); nothing orders clan changes into one
// revision, so tabs share a build for a short age.
const CLAN_DIRECTORY_CACHE_MS = 5000;
const cachedClanSnapshot = createAgeCache(clanSnapshot, CLAN_DIRECTORY_CACHE_MS);

async function clanWarSnapshot() {
    const events = await Database.execute(['SELECT id,fromClanId,toClanId,action,reason,createdAt FROM clan_war_events ORDER BY id DESC LIMIT 80'], 'observer:clan-war-events');
    const campaigns = invoke('GameServer/Bot/Population/PopulationService').clanWars?.inspect() || null;
    const spotName = id => invoke('GameServer/Bot/Population/SpotProfiles').findById(id)?.name
        || invoke('GameServer/Bot/AI/SpotService').findById(id)?.name || null;
    return { generatedAt: Date.now(), enabled: require('../GameServer/Clan/ClanWarConfig').enabled,
        ...invoke('GameServer/Clan/ClanWarRuntime').inspect(),
        clans: ClanService.all().map(c => ({ id: c.id, name: c.name })), events,
        campaigns: campaigns ? { ...campaigns, operations: campaigns.operations.map(op => ({ ...op,
            targetName: spotName(op.targetSpotId), homeName: spotName(op.homeSpotId) })) } : null };
}
const cachedClanWarSnapshot = createAgeCache(clanWarSnapshot, 2000);

function clanMemberQuery(clanId) {
    return Database.execute([`
        SELECT c.id, c.name, c.title, c.classId, c.race, c.level, c.exp, c.sp, c.clanId,
               c.isOnline, c.locX, c.locY, c.locZ, c.karma, c.pvp, c.pk,
               life.accountName, life.level AS lifeLevel, life.adena AS lifeAdena,
               life.activity, life.phase, life.homeRegion, life.currentRegion, life.spotId,
               life.partyId, life.locX AS lifeLocX, life.locY AS lifeLocY, life.locZ AS lifeLocZ,
               life.updatedAt AS lifeUpdatedAt, life.inventorySummary, life.statsJson,
               CASE WHEN ${CLAN_BOT_MEMBER_SQL} THEN 1 ELSE 0 END AS isBot
        FROM characters c
        LEFT JOIN bot_life_state life ON life.characterId = c.id
        WHERE c.clanId = ?
        ORDER BY c.level DESC, c.name COLLATE NOCASE ASC
    `, [Number(clanId)]], 'observer:clan-members');
}

function hotBotStatuses() {
    const BotManager = invoke('GameServer/Bot/BotManager');
    return new Map(BotManager.getAllBotStatuses()
        .filter((status) => status && status.available)
        .map((status) => [Number(status.id), {
            status,
            session: BotManager.findSessionById(Number(status.id))
        }]));
}

function compactClanMember(row, hotEntry = null, leaderId = 0) {
    const id = clanNumber(row.id);
    const stats = observerJson(row.statsJson);
    const isBot = Number(row.isBot) === 1;
    const hot = hotEntry?.status ? compactHotBot(hotEntry.status, new Set(), hotEntry.session) : null;
    const classId = hot?.classId ?? normalizedClassId(row.classId);
    const race = hot ? { raceId: hot.raceId, raceName: hot.raceName } : raceMetadata(row.race, classId);
    const loc = hot?.loc || {
        locX: clanNumber(row.lifeLocX || row.locX),
        locY: clanNumber(row.lifeLocY || row.locY),
        locZ: clanNumber(row.lifeLocZ || row.locZ)
    };
    const area = hot?.area || WorldAreaCatalog.publicArea(WorldAreaCatalog.resolve(loc));
    const inventory = InventorySummary.read(row.inventorySummary);
    const equipment = coldEquipmentValue({ inventory, stats });
    const online = !!hot || Number(row.isOnline) === 1 || String(row.phase || '') === 'hot';
    return {
        id,
        name: hot?.name || String(row.name || ''),
        title: String(hotEntry?.session?.actor?.fetchTitle?.() ?? row.title ?? ''),
        kind: isBot ? 'bot' : 'player',
        isBot,
        isLeader: id === Number(leaderId),
        online,
        phase: hot ? 'hot' : isBot ? String(row.phase || 'cold') : online ? 'player' : 'offline',
        level: clanNumber(hot?.level || row.level || row.lifeLevel, 1),
        classId,
        className: hot?.className || className(classId),
        ...race,
        role: hot?.role || stats.role || 'member',
        activity: hot?.intent || String(row.activity || (online ? 'online' : 'offline')),
        mode: hot?.mode || null,
        region: hot?.region || area?.name || row.currentRegion || row.homeRegion || null,
        area,
        loc,
        partyId: hot?.party?.id || row.partyId || null,
        adena: hot ? hot.adena : Math.max(0, clanNumber(row.lifeAdena)),
        equipmentValue: hot ? hot.equipmentValue : equipment,
        exp: clanNumber(hot?.exp || row.exp),
        sp: clanNumber(row.sp),
        pvp: clanNumber(row.pvp),
        pk: clanNumber(row.pk),
        karma: clanNumber(row.karma),
        updatedAt: clanNumber(hot ? Date.now() : row.lifeUpdatedAt)
    };
}

function compactClanEvent(row) {
    const payload = observerJson(row.payloadJson);
    return {
        id: clanNumber(row.id),
        eventType: row.eventType || null,
        goalType: row.goalType || null,
        plan: row.plan || null,
        reasonCode: row.reasonCode || null,
        occurredAt: clanNumber(row.occurredAt),
        payload: compactClanGoal(payload)
    };
}

function compactClanCraft(craft) {
    if (!craft) return null;
    const summary = {
        ...craft,
        materials: (craft.materials || []).map((material) => ({
            ...material,
            iconUrl: itemIconFor(null, material.selfId, material.name, null)?.url || null
        }))
    };
    delete summary.nativePlan;
    return summary;
}

function compactClanOrder(order) {
    if (!order) return null;
    const icon = itemIconFor(null, order.itemId, order.itemName, null);
    const plan = { ...(order.plan || {}) };
    if (plan.craft) plan.craft = compactClanCraft(plan.craft);
    return {
        id: clanNumber(order.id),
        revision: clanNumber(order.revision),
        kind: order.kind || 'gather_item',
        status: order.status || null,
        itemId: clanNumber(order.itemId),
        itemName: order.itemName || `Item ${order.itemId}`,
        iconUrl: icon?.url || null,
        amount: clanNumber(order.amount),
        strategy: order.strategy || 'auto',
        maxUnitPrice: clanNumber(order.maxUnitPrice),
        budget: clanNumber(order.budget),
        spent: clanNumber(order.spent),
        memberIds: (order.memberIds || []).map(Number).filter(Boolean),
        plan,
        reasonCode: order.reasonCode || null,
        createdAt: clanNumber(order.createdAt),
        updatedAt: clanNumber(order.updatedAt),
        resolvedAt: clanNumber(order.resolvedAt) || null
    };
}

function clanOrderItems(query = '', limit = 40) {
    const needle = String(query || '').trim().toLowerCase().slice(0, 80);
    const safeLimit = Math.max(1, Math.min(80, Math.floor(Number(limit) || 40)));
    const source = DataCache.items || [];
    if (clanOrderItemCatalogSource !== source || !clanOrderItemCatalogCache) {
        clanOrderItemCatalogSource = source;
        clanOrderItemCatalogCache = source
            .map((item) => ClanOrderService.itemSnapshot(item))
            .filter((item) => item && item.itemId !== 57 && item.itemName
                && !/^\s*(?:\(not used\)|[_\d]+\s*$)/i.test(item.itemName))
            .sort((left, right) => left.itemName.localeCompare(right.itemName) || left.itemId - right.itemId);
    }
    let matches = clanOrderItemCatalogCache;
    if (needle) {
        const exact = [];
        const prefixes = [];
        const substrings = [];
        for (const item of clanOrderItemCatalogCache) {
            const name = item.itemName.toLowerCase();
            if (name === needle || String(item.itemId) === needle) exact.push(item);
            else if (name.startsWith(needle)) prefixes.push(item);
            else if (name.includes(needle)) substrings.push(item);
        }
        matches = exact.concat(prefixes, substrings);
    }
    return matches.slice(0, safeLimit)
        .map((item) => {
            const icon = itemIconFor(null, item.itemId, item.itemName, item.itemKind);
            return {
                id: item.itemId,
                name: item.itemName,
                kind: item.itemKind,
                price: item.itemPrice,
                craftable: require('../GameServer/Clan/ClanOrderCrafting').recipesForItem(item.itemId).length > 0,
                iconUrl: icon?.url || null
            };
        });
}

async function clanDetail(clanId) {
    const id = Number(clanId);
    if (!Number.isSafeInteger(id) || id <= 0) return null;
    const [directory, members, events, warehouse, contributions, demands, operation, actions, orders] = await Promise.all([
        cachedClanSnapshot(),
        clanMemberQuery(id),
        Database.fetchClanGoalEvents(id, 24),
        Database.fetchClanWarehouseItems(id),
        Database.fetchClanContributionSummary(id),
        Database.fetchClanMarketDemands({ clanId: id, status: null, limit: 40 }),
        Database.execute([`
            SELECT operations.*, COALESCE(member_counts.memberCount, 0) AS memberCount
            FROM clan_operations operations
            LEFT JOIN (
                SELECT operationId, COUNT(*) AS memberCount
                FROM clan_operation_members
                GROUP BY operationId
            ) member_counts ON member_counts.operationId = operations.id
            WHERE operations.clanId = ?
            ORDER BY operations.createdAt DESC, operations.id DESC
            LIMIT 1
        `, [id]], 'observer:clan-operation')
        , Database.fetchClanActions({ clanId: id, limit: 24 }),
        Database.fetchPlayerManagedClanOrders({ clanId: id, limit: 12 })
    ]);
    const listed = directory.clans.find((clan) => clan.id === id);
    if (!listed) return null;
    // The directory is shared between callers; the goal rewrites below are this card's own.
    const overview = { ...listed };
    const row = await Database.execute([`
        SELECT clans.leaderId, simulated.stateJson
        FROM clans
        LEFT JOIN clan_simulation_clans simulated ON simulated.clanId = clans.id
        WHERE clans.id = ?
    `, [id]], 'observer:clan-detail');
    const leaderId = clanNumber(row[0]?.leaderId || overview.leaderId);
    const hot = hotBotStatuses();
    const memberViews = members.map((member) => compactClanMember(member, hot.get(Number(member.id)), leaderId));
    const clanState = observerJson(row[0]?.stateJson);
    // The goal card and its durable carrier plan must describe the same
    // snapshot even if a clan action changed the goal during these reads.
    overview.goal = compactClanGoal(clanState.goal);
    overview.strategy = compactClanStrategy(clanState.strategy);
    overview.productionGoal = overview.level < 3 ? compactClanGoal(clanState.productionGoal) : null;
    const craftGoals = [clanState.goal, overview.productionGoal ? clanState.productionGoal : null]
        .filter(goal => goal?.plan?.kind === 'craft' && goal.controlledBy !== 'player');
    const craftKnowledge = craftGoals.length ? await Database.execute([`SELECT recipes.characterId, recipes.recipeId
        FROM character_recipes recipes JOIN characters members ON members.id = recipes.characterId
        WHERE members.clanId = ?`, [id]], 'observer:clan-craft-recipes') : [];
    const operationRow = operation[0] || null;
    const operationMembers = operationRow
        ? await Database.execute([`
            SELECT members.characterId, characters.name, members.status
            FROM clan_operation_members members
            LEFT JOIN characters ON characters.id = members.characterId
            WHERE members.operationId = ?
            ORDER BY members.characterId ASC
        `, [Number(operationRow.id)]], 'observer:clan-operation-members')
        : [];
    return {
        generatedAt: Date.now(),
        clan: overview,
        crestGenerationEnabled: ClanCrestGeneration.enabled(),
        crestMonogramColors: monogramColors,
        automaticCraft: compactClanCraftPlan(clanState.goal, members, warehouse, craftKnowledge),
        productionCraft: overview.productionGoal ? compactClanCraftPlan(clanState.productionGoal, members, warehouse, craftKnowledge) : null,
        clanHall: await Database.fetchClanHallFinance(id),
        members: memberViews,
        bots: memberViews.filter((member) => member.isBot),
        warehouse: warehouse.map((item) => ({
            id: clanNumber(item.id),
            selfId: clanNumber(item.selfId),
            name: item.name || `Item ${item.selfId}`,
            kind: item.kind || null,
            iconUrl: itemIconFor(null, item.selfId, item.name, item.kind)?.url || null,
            amount: clanNumber(item.amount),
            enchant: clanNumber(item.enchant),
            reservedAmount: clanNumber(item.reservedAmount)
        })),
        contributions: contributions.map((entry) => ({
            targetLevel: clanNumber(entry.targetLevel),
            entries: clanNumber(entry.entries),
            amount: clanNumber(entry.amount)
        })),
        demands: demands.map((demand) => ({
            id: clanNumber(demand.id),
            itemId: clanNumber(demand.itemId),
            amount: clanNumber(demand.amount),
            maxPrice: clanNumber(demand.maxPrice),
            goalKey: demand.goalKey || null,
            status: demand.status || null,
            createdAt: clanNumber(demand.createdAt),
            updatedAt: clanNumber(demand.updatedAt)
        })),
        actions: actions.map((action) => ({
            id: clanNumber(action.id),
            key: action.actionKey || null,
            type: action.actionType || null,
            priority: clanNumber(action.priority),
            status: action.status || null,
            attempt: clanNumber(action.attempt),
            availableAt: clanNumber(action.availableAt),
            updatedAt: clanNumber(action.updatedAt),
            resolvedAt: clanNumber(action.resolvedAt),
            reasonCode: action.reasonCode || null,
            result: observerJson(action.resultJson)
        })),
        order: compactClanOrder(orders.find((entry) => ['active', 'paused', 'blocked'].includes(String(entry.status))) || null),
        orderHistory: orders.map(compactClanOrder),
        operation: operationRow ? {
            id: clanNumber(operationRow.id),
            type: operationRow.operationType || null,
            status: operationRow.status || null,
            targetNpcId: clanNumber(operationRow.targetNpcId) || null,
            startedAt: clanNumber(operationRow.createdAt),
            completedAt: clanNumber(operationRow.resolvedAt),
            memberCount: clanNumber(operationRow.memberCount),
            members: operationMembers.map((member) => ({
                characterId: clanNumber(member.characterId),
                name: member.name || null,
                role: memberViews.find((view) => view.id === Number(member.characterId))?.role || null,
                status: member.status || null
            }))
        } : null,
        events: events.map(compactClanEvent)
    };
}

async function createPlayerManagedClanOrder(clanId, payload) {
    const id = Number(clanId);
    if (!Number.isSafeInteger(id) || id <= 0) return { ok: false, code: 'invalid_clan' };
    const clan = await ClanGoalService.clanProjectionById(id);
    if (!clan) return { ok: false, code: 'target_not_player_managed' };
    const result = await ClanOrderService.create(clan, payload || {});
    return result.ok ? { ...result, order: compactClanOrder(result.order), goal: compactClanGoal(result.goal) } : result;
}

async function transitionPlayerManagedClanOrder(clanId, orderId, transition, payload) {
    const id = Number(clanId);
    const targetOrder = Number(orderId);
    if (!Number.isSafeInteger(id) || id <= 0 || !Number.isSafeInteger(targetOrder) || targetOrder <= 0) {
        return { ok: false, code: 'invalid_clan_order' };
    }
    const clan = await ClanGoalService.clanProjectionById(id);
    if (!clan) return { ok: false, code: 'target_not_player_managed' };
    const current = await ClanOrderService.current(id);
    if (!current || Number(current.id) !== targetOrder) return { ok: false, code: 'clan_order_not_active' };
    const result = await ClanOrderService.transition(clan, transition, payload || {});
    return result.ok ? { ...result, order: compactClanOrder(result.order), goal: compactClanGoal(result.goal) } : result;
}

function clanOrderMutationStatus(result) {
    if (result?.ok) return 200;
    if (result?.code === 'target_not_player_managed' || result?.code === 'clan_order_revision_conflict') return 409;
    if (result?.code === 'clan_order_not_active') return 404;
    return 400;
}

async function clanCrest(clanId) {
    const id = Number(clanId);
    if (!Number.isSafeInteger(id) || id <= 0) return null;
    const rows = await Database.execute([`
        SELECT clans.id AS clanId, clans.level, clans.crestId,
               crests.id, crests.kind, crests.data
        FROM clans
        JOIN clan_crests crests
          ON crests.id = clans.crestId
         AND crests.clanId = clans.id
         AND crests.kind = 'pledge'
        WHERE clans.id = ? AND clans.level >= 3
        LIMIT 1
    `, [id], { read: true }], 'observer:clan-crest');
    const row = rows[0];
    if (!row || Number(row.crestId || 0) <= 0 || !row.data) return null;
    const data = browserClanCrestData(row.data);
    return {
        clanId: clanNumber(row.clanId),
        id: clanNumber(row.id),
        kind: row.kind || 'pledge',
        data
    };
}

function dxt1Color(value) {
    const red = (value >> 11) & 0x1f;
    const green = (value >> 5) & 0x3f;
    const blue = value & 0x1f;
    return {
        r: (red << 3) | (red >> 2),
        g: (green << 2) | (green >> 4),
        b: (blue << 3) | (blue >> 2)
    };
}

function decodeDxt1Dds(source) {
    if (source.length < 136 || source.toString('ascii', 0, 4) !== 'DDS ' || source.toString('ascii', 84, 88) !== 'DXT1') return null;
    const width = source.readUInt32LE(16);
    const height = source.readUInt32LE(12);
    const blocksWide = Math.ceil(width / 4);
    const blocksHigh = Math.ceil(height / 4);
    if (width <= 0 || height <= 0 || width > 128 || height > 128 || source.length < 128 + (blocksWide * blocksHigh * 8)) return null;
    const pixels = Array.from({ length: width * height }, () => ({ r: 0, g: 0, b: 0, a: 0 }));
    let offset = 128;
    for (let blockY = 0; blockY < blocksHigh; blockY += 1) {
        for (let blockX = 0; blockX < blocksWide; blockX += 1) {
            const firstValue = source.readUInt16LE(offset);
            const secondValue = source.readUInt16LE(offset + 2);
            const first = { ...dxt1Color(firstValue), a: 255 };
            const second = { ...dxt1Color(secondValue), a: 255 };
            const palette = [first, second];
            if (firstValue > secondValue) {
                palette.push(
                    { r: Math.round(((2 * first.r) + second.r) / 3), g: Math.round(((2 * first.g) + second.g) / 3), b: Math.round(((2 * first.b) + second.b) / 3), a: 255 },
                    { r: Math.round((first.r + (2 * second.r)) / 3), g: Math.round((first.g + (2 * second.g)) / 3), b: Math.round((first.b + (2 * second.b)) / 3), a: 255 }
                );
            } else {
                palette.push(
                    { r: Math.round((first.r + second.r) / 2), g: Math.round((first.g + second.g) / 2), b: Math.round((first.b + second.b) / 2), a: 255 },
                    { r: 0, g: 0, b: 0, a: 0 }
                );
            }
            const indices = source.readUInt32LE(offset + 4);
            for (let pixel = 0; pixel < 16; pixel += 1) {
                const x = (blockX * 4) + (pixel % 4);
                const y = (blockY * 4) + Math.floor(pixel / 4);
                if (x < width && y < height) pixels[(y * width) + x] = palette[(indices >>> (pixel * 2)) & 0x03];
            }
            offset += 8;
        }
    }
    return { width, height, pixels };
}

function bmp24(pixels, width, height, sourceY = 0) {
    const rowStride = Math.ceil((width * 3) / 4) * 4;
    const pixelBytes = rowStride * height;
    const result = Buffer.alloc(54 + pixelBytes);
    result.write('BM', 0, 'ascii');
    result.writeUInt32LE(result.length, 2);
    result.writeUInt32LE(54, 10);
    result.writeUInt32LE(40, 14);
    result.writeInt32LE(width, 18);
    result.writeInt32LE(-height, 22);
    result.writeUInt16LE(1, 26);
    result.writeUInt16LE(24, 28);
    result.writeUInt32LE(pixelBytes, 34);
    for (let y = 0; y < height; y += 1) {
        for (let x = 0; x < width; x += 1) {
            const color = pixels[((sourceY + y) * width) + x];
            const target = 54 + (y * rowStride) + (x * 3);
            result[target] = color.a ? color.b : 0;
            result[target + 1] = color.a ? color.g : 0;
            result[target + 2] = color.a ? color.r : 0;
        }
    }
    return result;
}

function crestRowScore(decoded, startY, height) {
    let score = 0;
    for (let y = startY; y < startY + height; y += 1) {
        for (let x = 0; x < decoded.width; x += 1) {
            const color = decoded.pixels[(y * decoded.width) + x];
            if (color.a) score += Math.max(color.r, color.g, color.b);
        }
    }
    return score;
}

function browserClanCrestData(data) {
    const source = Buffer.from(data || []);
    if (source.toString('ascii', 0, 2) === 'BM') return source;
    const decoded = decodeDxt1Dds(source);
    if (!decoded) return source;
    const displayHeight = decoded.width === 16 && decoded.height === 16 ? 12 : decoded.height;
    const bottomOffset = decoded.height - displayHeight;
    const sourceY = bottomOffset > 0 && crestRowScore(decoded, bottomOffset, displayHeight) > crestRowScore(decoded, 0, displayHeight)
        ? bottomOffset
        : 0;
    return bmp24(decoded.pixels, decoded.width, displayHeight, sourceY);
}

function itemIconCategory(kind) {
    const normalized = String(kind || '').toLowerCase();
    if (normalized.startsWith('weapon.')) return 'weapon';
    if (normalized === 'armor.shield') return 'shield';
    if (normalized === 'armor.jewel') return 'jewelry';
    if (normalized.startsWith('armor.')) return 'armor';
    return null;
}

function loadItemIconCatalog() {
    if (itemIconCatalogCache) return itemIconCatalogCache;

    try {
        const manifest = JSON.parse(fs.readFileSync(ITEM_ICON_MANIFEST_PATH, 'utf8'));
        const supplemental = JSON.parse(fs.readFileSync(path.join(ITEM_ICON_CATALOG_DIR, 'supplemental.json'), 'utf8'));
        const client = JSON.parse(fs.readFileSync(path.join(ITEM_ICON_CATALOG_DIR, 'c4-client.json'), 'utf8'));
        const entries = Object.values({ ...manifest.items, ...supplemental.items })
            .filter((entry) => entry && entry.localFile);
        const bySelfId = new Map();
        const byNameAndCategory = new Map();
        const byFile = new Map();

        entries.forEach((entry) => {
            const selfId = Number(entry.selfId || 0);
            const fileName = path.basename(String(entry.localFile));
            if (selfId > 0) bySelfId.set(selfId, entry);
            byFile.set(fileName, entry);

            const normalizedName = normalizeItemName(entry.normalizedName || entry.name);
            const category = entry.category || null;
            if (normalizedName) {
                const key = `${category || 'any'}|${normalizedName}`;
                const bucket = byNameAndCategory.get(key) || [];
                bucket.push(entry);
                byNameAndCategory.set(key, bucket);
            }
        });

        for (const [selfId, localFile] of Object.entries(client.items)) {
            const entry = { localFile, localSource: 'c4-client' };
            bySelfId.set(Number(selfId), entry);
            byFile.set(path.basename(localFile), entry);
        }

        itemIconCatalogCache = {
            available: true,
            itemCount: bySelfId.size,
            bySelfId,
            byNameAndCategory,
            byFile
        };
    } catch (error) {
        itemIconCatalogCache = {
            available: false,
            itemCount: 0,
            bySelfId: new Map(),
            byNameAndCategory: new Map(),
            byFile: new Map(),
            error: error.message
        };
    }

    return itemIconCatalogCache;
}

function itemIconFor(item, selfId, name, kind) {
    const catalog = loadItemIconCatalog();
    if (!catalog.available) return null;

    const normalizedName = normalizeItemName(name);
    const category = itemIconCategory(kind);
    const exact = catalog.bySelfId.get(Number(selfId));
    // Client group tables define icons by ID, including items renamed in the datapack.
    const exactMatches = exact && (exact.localSource === 'c4-client' || !normalizedName
        || normalizeItemName(exact.normalizedName || exact.name) === normalizedName);
    let entry = exactMatches ? exact : null;
    let match = entry ? 'selfId' : null;

    if (!entry && normalizedName) {
        const candidates = [
            ...(category ? catalog.byNameAndCategory.get(`${category}|${normalizedName}`) || [] : []),
            ...catalog.byNameAndCategory.get(`any|${normalizedName}`) || []
        ];
        entry = candidates[0] || null;
        match = entry ? 'name' : null;
    }

    if (!entry?.localFile) return null;
    const fileName = path.basename(String(entry.localFile));
    return {
        url: `/observer/item-icons/${encodeURIComponent(fileName)}`,
        fileName,
        source: entry.localSource || 'l2hub',
        detailUrl: entry.detailUrl || null,
        match
    };
}

function knowledgeBaseService() {
    if (!knowledgeBaseServiceCache) {
        knowledgeBaseServiceCache = createKnowledgeBaseService({
            dataDir: KNOWLEDGE_BASE_DIR,
            progressionRates: ProgressionRates,
            iconFor: itemIconFor,
            catalogueFactory: createExportedCatalogue,
            nativeCatalogue: Array.isArray(DataCache.items) && Array.isArray(DataCache.npcs)
                && require('../GameServer/Items/C4RecipeItems').loadedSource() ? GameCatalogue.native() : null
        });
    }
    return knowledgeBaseServiceCache;
}

function itemIconFilePath(fileName) {
    const catalog = loadItemIconCatalog();
    const safeName = String(fileName || '');
    if (!catalog.available || !safeName || safeName !== path.basename(safeName)) return null;
    const entry = catalog.byFile.get(safeName);
    if (!entry?.localFile) return null;

    const catalogRoot = path.resolve(ITEM_ICON_CATALOG_DIR);
    const filePath = path.resolve(catalogRoot, String(entry.localFile));
    if (!filePath.startsWith(`${catalogRoot}${path.sep}`)) return null;
    return filePath;
}

function itemTemplate(selfId) {
    return ItemTemplateIndex.findLast(DataCache.items, selfId, itemTemplate) || null;
}

function liveEquippedItems(actor) {
    return (actor?.backpack?.fetchItems?.() || [])
        .filter((item) => item?.fetchEquipped?.());
}

function liveAdena(actor) {
    return Math.max(0, Number(actor?.backpack?.fetchItemFromSelfId?.(57)?.fetchAmount?.() || 0));
}

function coldEquippedItems(state) {
    const items = Array.isArray(state?.stats?.equipment) ? state.stats.equipment : [];
    if (items.length > 0) return items.map((item) => {
        const inventoryItem = state?.inventory?.[String(item.selfId)];
        const instance = (inventoryItem?.instances || []).find((entry) => (
            entry?.equipped && Number(entry.slot) === Number(item.slot)
        ));
        return {
            ...item,
            enchant: Number(item.enchant ?? instance?.enchant ?? inventoryItem?.enchant ?? 0) || 0
        };
    });
    return Object.values(state?.inventory || {}).filter((item) => item?.equipped);
}

function coldEquipmentValue(state) {
    return equipmentValue(coldEquippedItems(state));
}

function equipmentRank(value) {
    const rank = String(value || 'none').trim().toLowerCase().replaceAll('_', '-');
    return ['none', 'no-grade', 'nograde', '0'].includes(rank) ? 'no-grade' : rank;
}

function compactItem(item) {
    if (!item) return null;
    const template = itemTemplate(item.selfId || item.objectId);
    const selfId = Number(item.selfId || item.objectId || 0) || null;
    const name = item.name || template?.template?.name || 'Unknown item';
    const kind = item.kind || template?.template?.kind || '';
    const rawSlot = item.slotId ?? item.slot?.id ?? item.slot?.value ?? item.slot ?? template?.etc?.slot;
    const slotId = Number(rawSlot) || null;
    const stats = item.stats || template?.stats || null;
    const icon = itemIconFor(item, selfId, name, kind);
    return {
        selfId,
        name,
        slotId,
        slot: item.slot?.name || equipmentSlot(slotId || rawSlot),
        rank: equipmentRank(item.rank || template?.etc?.rank),
        kind,
        enchant: Number(item.enchant ?? item.enchantLevel ?? 0) || 0,
        price: Math.max(0, Number(item.price ?? template?.template?.price ?? 0) || 0),
        iconUrl: icon?.url || null,
        iconSource: icon?.source || null,
        iconMatch: icon?.match || null,
        stats: stats ? {
            pAtk: Number(stats.pAtk || 0),
            pAtkRnd: Number(stats.pAtkRnd || 0),
            mAtk: Number(stats.mAtk || 0),
            atkSpd: Number(stats.atkSpd || 0),
            pDef: Number(stats.pDef || 0),
            mDef: Number(stats.mDef || 0),
            evasion: Number(stats.evasion || 0),
            critical: Number(stats.critical || stats.crit || 0),
            accuracy: Number(stats.accuracy || stats.accur || 0),
            shieldRate: Number(stats.shieldRate || 0),
            bonusMp: Number(stats.bonusMp || stats.maxMp || 0),
            consumedMp: Number(stats.consumedMp || stats.mp || 0)
        } : null
    };
}

function liveItem(item) {
    if (!item) return null;
    return compactItem({
        selfId: item.fetchSelfId?.(),
        name: item.fetchName?.(),
        slot: item.fetchSlot?.(),
        rank: item.fetchRank?.(),
        kind: item.fetchKind?.(),
        enchant: item.fetchEnchantLevel?.(),
        price: item.fetchPrice?.(),
        stats: item.isWeapon?.() ? {
            pAtk: item.fetchPAtk?.(),
            pAtkRnd: item.fetchPAtkRnd?.(),
            mAtk: item.fetchMAtk?.(),
            atkSpd: item.fetchAtkSpd?.(),
            critical: item.fetchCritical?.(),
            accuracy: item.fetchAccur?.()
        } : item.isArmor?.() ? {
            pDef: item.fetchPDef?.(),
            mDef: item.fetchMDef?.(),
            evasion: item.fetchEvasion?.(),
            shieldRate: item.fetchShieldRate?.(),
            bonusMp: item.fetchBonusMp?.()
        } : null
    });
}

function liveEquipment(actor) {
    const backpack = actor?.backpack;
    if (!backpack) return null;
    const equipped = liveEquippedItems(actor).map(liveItem).filter(Boolean);
    return {
        weapon: liveItem(backpack.fetchEquippedWeapon?.()),
        equipped,
        totals: {
            pAtk: Number(backpack.fetchTotalWeaponPAtk?.() ?? actor.fetchPAtk?.() ?? 0),
            mAtk: Number(backpack.fetchTotalWeaponMAtk?.() ?? actor.fetchMAtk?.() ?? 0),
            pDef: Number(backpack.fetchTotalArmorPDef?.(actor.isSpellcaster?.()) ?? actor.fetchPDef?.() ?? 0),
            mDef: Number(backpack.fetchTotalArmorMDef?.() ?? actor.fetchMDef?.() ?? 0),
            load: Number(backpack.fetchTotalLoad?.() ?? 0)
        }
    };
}

function compactEquipment(equipment) {
    if (!equipment) return null;
    const equipped = Array.isArray(equipment.equipped)
        ? equipment.equipped.map(compactItem).filter(Boolean)
        : [];
    const weapon = compactItem(equipment.weapon) || equipped.find((item) => item.kind.startsWith('Weapon.')) || null;
    const totals = equipment.totals || null;
    return {
        weapon,
        equipped,
        totals: {
            pAtk: totals ? Number(totals.pAtk || 0) : null,
            mAtk: totals ? Number(totals.mAtk || 0) : null,
            pDef: totals ? Number(totals.pDef || 0) : null,
            mDef: totals ? Number(totals.mDef || 0) : null,
            load: totals ? Number(totals.load || 0) : null
        }
    };
}

function compactBuild(build) {
    if (!build) return null;
    const classId = normalizedClassId(build.classId);
    return {
        role: build.role || null,
        classId,
        className: className(classId),
        classFamily: build.classFamily || null,
        grade: build.grade || null,
        tier: build.tier || null,
        armor: build.armor || null,
        weapon: build.weapon || null,
        playstyle: build.playstyle || null,
        partyNeed: build.partyNeed || null,
        statPriority: Array.isArray(build.statPriority) ? build.statPriority.slice(0, 5) : [],
        exampleGear: Array.isArray(build.exampleGear) ? build.exampleGear.slice(0, 4) : [],
        skills: Array.isArray(build.skills) ? build.skills.slice(0, 6) : [],
        warnings: Array.isArray(build.warnings) ? build.warnings.slice(0, 3) : []
    };
}

function compactDecision(decision) {
    if (!decision) return null;
    return {
        action: decision.action || null,
        reason: decision.reason || null,
        targetId: Number(decision.targetId || 0) || null,
        targetName: decision.targetName || null,
        skillId: Number(decision.skillId || 0) || null,
        skillName: decision.skillName || null,
        score: Number.isFinite(Number(decision.score)) ? Number(decision.score) : null,
        reasons: Array.isArray(decision.reasons) ? decision.reasons.slice(0, 4) : []
    };
}

function fullVitals(vitals = {}) {
    return {
        hp: Number(vitals.hp || 0),
        maxHp: Number(vitals.maxHp || 0),
        hpPct: safePercent(vitals.hpPct ?? (Number(vitals.hp || 0) / Math.max(1, Number(vitals.maxHp || 1)))),
        mp: Number(vitals.mp || 0),
        maxMp: Number(vitals.maxMp || 0),
        mpPct: safePercent(vitals.mpPct ?? (Number(vitals.mp || 0) / Math.max(1, Number(vitals.maxMp || 1))))
    };
}

function effectiveColdCombat(state) {
    const combat = state.stats?.coldCombat || {};
    const inventoryItems = Object.values(state.inventory || {});
    const hasEquippedInventory = inventoryItems.some((item) => item?.equipped);
    const hasPersistedEquipment = (Array.isArray(state.stats?.equipment) && state.stats.equipment.length > 0)
        || hasEquippedInventory;
    if (!combat.base && !combat.equipment && !hasPersistedEquipment) return null;

    // Some generated/legacy cold rows have a skills-only coldCombat snapshot.
    // Rebuild the authoritative profile from the equipped inventory instead of
    // exposing an empty equipment block in the observer.
    const inventory = hasEquippedInventory
        ? state.inventory
        : combat.equipment
            ? {}
            : Object.fromEntries((state.stats?.equipment || []).map((item) => [
                String(item.selfId), { ...item, equipped: true }
            ]));
    const profile = ColdCombatProfile.profileFor({ ...state, inventory }, Date.now(), { store: false });
    return {
        pAtk: Number(profile.pAtk || 0),
        mAtk: Number(profile.mAtk || 0),
        pDef: Number(profile.pDef || 0),
        mDef: Number(profile.mDef || 0),
        critical: Number(profile.critical || 0),
        accuracy: Number(profile.accur || 0),
        evasion: Number(profile.evasion || 0),
        atkSpd: Number(profile.atkSpd || 0),
        castSpd: Number(profile.castSpd || 0),
        maxMp: Number(profile.maxMp || 0)
    };
}

function compactPartyLeader(leader) {
    if (!leader) return null;
    const id = Number(leader.id || leader.characterId || 0) || null;
    if (!id) return null;
    const classId = normalizedClassId(leader.classId);
    return {
        id,
        name: leader.name || null,
        level: Number(leader.level || 0) || null,
        classId,
        className: className(classId),
        role: leader.role || null,
        phase: leader.phase || null
    };
}

// The party row owns the leader; a member's copy stands in only while it has no row.
function coldLeaderId(state) {
    const row = state.party?.partyId ? BackgroundPartyState.find(state.party.partyId) : null;
    return Number(row?.leaderId || state.party?.leaderId || state.stats?.leaderId || 0) || null;
}

function coldPartyLeader(state, leaderState = null) {
    const leaderId = coldLeaderId(state);
    if (!leaderId) return null;
    if (leaderState) {
        return compactPartyLeader({
            id: leaderState.characterId,
            name: leaderState.name,
            level: leaderState.level,
            classId: leaderState.stats?.classId || leaderState.stats?.classProgressionClassId,
            role: leaderState.party?.role || leaderState.stats?.role,
            phase: leaderState.phase
        });
    }
    if (leaderId === Number(state.characterId)) {
        return compactPartyLeader({
            id: state.characterId,
            name: state.name,
            level: state.level,
            classId: state.stats?.classId || state.stats?.classProgressionClassId,
            role: state.party?.role || state.stats?.role,
            phase: state.phase
        });
    }
    return { id: leaderId, name: null, level: null, classId: null, role: null, phase: null };
}

function compactColdEquipment(state) {
    const items = coldEquippedItems(state);
    const combat = effectiveColdCombat(state);
    return compactEquipment({
        weapon: items.find((item) => String(item.kind || '').startsWith('Weapon.')) || null,
        equipped: items,
        totals: combat
    });
}

function coldIntent(state) {
    const activity = state.activity || 'hunting';
    if (activity === 'dead') return 'dead';
    if (activity === 'resting') return 'recover';
    if (activity === 'traveling') return 'travel';
    if (activity === 'party_wait') return 'find_party';
    if (activity === 'merchant') return 'trade';
    if (activity === 'crafting') return 'craft';
    if (state.stats?.equipmentPlan?.next) return 'progress_gear';
    return 'background_hunting';
}

function compactColdPlan(state) {
    const plan = state.stats?.equipmentPlan;
    if (!plan) return null;
    return {
        status: plan.status || null,
        phase: plan.phase || null,
        grade: plan.grade || null,
        target: plan.target ? {
            name: plan.target.name || null,
            slot: equipmentSlot(plan.target.slot),
            selfId: Number(plan.target.selfId || 0) || null
        } : null,
        next: plan.next ? {
            spotId: plan.next.spotId || null,
            npcName: plan.next.npcName || null,
            itemId: Number(plan.next.itemId || 0) || null,
            kind: plan.next.kind || null
        } : null,
        expectedKills: Number(plan.expectedKills || 0) || null,
        requiresParty: !!plan.requiresParty,
        partyNeed: plan.partyNeed || null
    };
}

function compactActorClan(subject) {
    const characterId = Number(subject?.fetchId?.() || subject?.characterId || 0);
    const directClan = subject?.fetchClan?.() || null;
    const memberClan = characterId > 0
        ? ClanService.all().find((clan) => clan.members.some((member) => Number(member.id) === characterId))
        : null;
    const clanId = Number(directClan?.id || memberClan?.id || subject?.fetchClanId?.() || subject?.clanId || subject?.stats?.clanId || 0);
    if (clanId <= 0) return null;
    const clan = directClan || memberClan || ClanService.findById(clanId);
    return {
        id: clanId,
        name: clan?.name || null
    };
}

function observerItem(selfId) {
    const meta = knowledgeBaseService().itemOverview(Number(selfId));
    return { selfId: Number(selfId), name: meta?.name || `Item ${selfId}`,
        iconUrl: meta?.iconUrl || null, grade: meta?.grade || null,
        ...(meta?.event && { event: meta.event }) };
}

function observerWishName(kind, reference) {
    if (kind === 'henna') {
        const symbol = invoke('GameServer/Henna/HennaRules').symbol(reference);
        return symbol ? ['STR', 'DEX', 'CON', 'INT', 'WIT', 'MEN'].filter(stat => Number(symbol[stat]))
            .map(stat => `${stat} ${Number(symbol[stat]) > 0 ? '+' : ''}${symbol[stat]}`).join(' · ') : null;
    }
    if (kind === 'book') {
        const book = invoke('GameServer/Skills/SkillBookCatalog').bookFor(reference);
        return book ? observerItem(book).name.replace(/^Spellbook:\s*/i, '') : null;
    }
    return null;
}

function actorEconomy(state, session = null) {
    // A near body's held decision (its stats packet and leaf), a far bot's card.
    const held = session ? DecisionEvents.held(session) : null;
    const stats = { ...state?.stats, ...session?.decisionStats, ...held?.statsPacket };
    const decision = !session && state ? invoke('GameServer/Bot/Population/ColdSimulationCoordinator').economyDecisions.inspect(state) : null;
    const activity = held ? held.network?.activity : decision?.activity;
    return ActorEconomy.project({ ...state, stats,
        adena: session?.actor?.backpack?.fetchTotalAdena?.() ?? state?.adena }, { itemFor: observerItem, wishName: observerWishName, activity });
}

async function collectionSubject(kind, id) {
    if (!Number.isSafeInteger(id) || id <= 0) return null;
    if (kind === 'bot') {
        const session = invoke('GameServer/Bot/BotManager').findSessionById(id);
        const state = session?.coldLifeState || await invoke('GameServer/Bot/Population/BotLifeState').findByCharacterId(id);
        return session?.actor || state ? { actor: session?.actor || null, state, session } : null;
    }
    const session = playerCharacterSessions().find(row => Number(row.actor?.fetchId?.()) === id);
    if (session?.actor) return { actor: session.actor, state: null, session };
    const rows = await Database.execute(['SELECT id, username FROM characters WHERE id = ?', [id]], 'observer:profile-owner');
    return rows[0] && !/^(bot_|afk_trade_)/.test(rows[0].username) ? { actor: null, state: null } : null;
}

const actorCollection = createActorCollections({ subjectFor: collectionSubject,
    execute: query => Database.execute(query, 'observer:profile-collection'), itemFor: observerItem,
    shopsFor: id => Database.fetchAfkTradeShops(id, { activeOnly: true }),
    enemiesFor: subject => invoke('GameServer/Bot/AI/BotEnemyMemory').normalize(
        subject.session?.pvpEnemyMemory || subject.state?.stats?.pvpEnemies) });

function compactHotDetail(status, session) {
    const context = (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? BotBrainContext.compactStatus(session, status, '', {
        includeInventory: false,
        includeSkills: false
    }) : null;
    const pkIds = isPkActor(session?.actor) ? new Set([Number(status.id)]) : new Set();
    return {
        ...compactHotBot(status, pkIds, session),
        kind: 'bot',
        economy: actorEconomy(session.coldLifeState || invoke('GameServer/Bot/Population/BotLifeState').cachedState(status.id), session),
        pvp: session.actor?.fetchPvp?.(), pk: session.actor?.fetchPk?.(), karma: session.actor?.fetchKarma?.(),
        clan: compactActorClan(session?.actor),
        vitals: fullVitals(status.vitals),
        movement: status.movement || null,
        nearby: status.nearby || null,
        target: status.target || null,
        party: status.party || null,
        trade: status.trade || null,
        buffs: context?.buffs || status.buffs || null,
        debuffs: status.debuffs || [],
        timers: status.timers || {},
        decisions: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? Object.fromEntries(Object.entries(status.decisions || {}).map(([key, value]) => [key, compactDecision(value)])) : null,
        enemies: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? invoke('GameServer/Bot/AI/BotEnemyMemory').snapshot(session) : null,
        interactionMemory: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? invoke('GameServer/Social/InteractionMemoryRuntime').inspect(Number(status.id)) : null,
        build: compactBuild(status.build),
        equipment: context ? compactEquipment(context.equipment) : liveEquipment(session?.actor),
        persona: status.persona || null,
        social: status.social || null,
        ambient: status.ambient || null,
        inference: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? status.inference || null : null,
        updatedAt: Date.now()
    };
}

function compactPlayerDetail(session) {
    const actor = session?.actor;
    if (!actor) return null;
    const compact = compactPlayer(session);
    return {
        ...compact,
        kind: 'player',
        clan: compactActorClan(actor),
        phase: 'player',
        mode: compact.intent,
        role: 'player',
        region: compact.area?.name || null,
        vitals: {
            ...actorVitals(actor),
            cp: Number(actor.fetchCp?.() || 0),
            maxCp: Number(actor.fetchMaxCp?.() || 0)
        },
        equipment: liveEquipment(actor),
        combat: {
            pAtk: Number(actor.fetchCollectivePAtk?.() ?? actor.fetchPAtk?.() ?? 0),
            mAtk: Number(actor.fetchCollectiveMAtk?.() ?? actor.fetchMAtk?.() ?? 0),
            pDef: Number(actor.fetchCollectivePDef?.() ?? actor.fetchPDef?.() ?? 0),
            mDef: Number(actor.fetchCollectiveMDef?.() ?? actor.fetchMDef?.() ?? 0),
            critical: Number(actor.fetchCollectiveCritical?.() ?? actor.fetchCritical?.() ?? 0),
            accuracy: Number(actor.fetchCollectiveAccur?.() ?? actor.fetchAccur?.() ?? 0),
            evasion: Number(actor.fetchCollectiveEvasion?.() ?? actor.fetchEvasion?.() ?? 0),
            atkSpd: Number(actor.fetchAtkSpd?.() || 0),
            castSpd: Number(actor.fetchCastSpd?.() || 0)
        },
        exp: Number(actor.fetchExp?.() || 0),
        sp: Number(actor.fetchSp?.() || 0),
        pvp: Number(actor.fetchPvp?.() || 0),
        pk: Number(actor.fetchPk?.() || 0),
        karma: Number(actor.fetchKarma?.() || 0),
        movementPacketTrace: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) && Array.isArray(session.movementPacketTrace)
            ? session.movementPacketTrace.slice(-160)
            : null,
        updatedAt: Date.now()
    };
}

async function persistedPlayerDetail(characterId) {
    const id = Number(characterId);
    if (!Number.isSafeInteger(id) || id <= 0) return null;
    const [rows, items] = await Promise.all([
        Database.execute([`
            SELECT c.*, clans.name AS clanName,
                   CASE WHEN ${CLAN_BOT_MEMBER_SQL} THEN 1 ELSE 0 END AS isBot
            FROM characters c
            LEFT JOIN clans ON clans.id = c.clanId
            LEFT JOIN bot_life_state life ON life.characterId = c.id
            WHERE c.id = ?
            LIMIT 1
        `, [id], { read: true }], 'observer:player-detail'),
        Database.fetchItems(id, 'observer_player_detail')
    ]);
    const row = rows[0];
    if (!row || Number(row.isBot) === 1) return null;
    const classId = normalizedClassId(row.classId);
    const race = raceMetadata(row.race, classId);
    const loc = { locX: Number(row.locX || 0), locY: Number(row.locY || 0), locZ: Number(row.locZ || 0) };
    const area = WorldAreaCatalog.publicArea(WorldAreaCatalog.resolve(loc));
    const equippedRows = (items || []).filter((item) => Number(item.equipped) === 1);
    const equipment = compactEquipment({
        weapon: equippedRows.find((item) => String(itemTemplate(item.selfId)?.template?.kind || '').startsWith('Weapon.')) || null,
        equipped: equippedRows
    });
    const adena = (items || []).filter((item) => Number(item.selfId) === 57)
        .reduce((total, item) => total + Number(item.amount || 0), 0);
    return {
        id,
        kind: 'player',
        name: String(row.name || `Player ${id}`),
        title: String(row.title || ''),
        level: Number(row.level || 1),
        classId,
        className: className(classId),
        ...race,
        exp: Number(row.exp || 0),
        sp: Number(row.sp || 0),
        pvp: Number(row.pvp || 0),
        pk: Number(row.pk || 0),
        karma: Number(row.karma || 0),
        adena,
        equipmentValue: equipmentValue(equippedRows),
        loc,
        area,
        region: area?.name || null,
        online: false,
        isPk: Number(row.karma || 0) > 0,
        clan: Number(row.clanId || 0) > 0 ? { id: Number(row.clanId), name: row.clanName || null } : null,
        phase: 'player',
        mode: 'offline',
        intent: 'offline',
        role: 'player',
        blockers: ['offline'],
        vitals: {
            hp: Number(row.hp || 0),
            maxHp: Number(row.maxHp || 0),
            hpPct: safePercent(Number(row.hp || 0) / Math.max(1, Number(row.maxHp || 1))),
            mp: Number(row.mp || 0),
            maxMp: Number(row.maxMp || 0),
            mpPct: safePercent(Number(row.mp || 0) / Math.max(1, Number(row.maxMp || 1))),
            cp: Number(row.cp || 0),
            maxCp: 0
        },
        equipment,
        updatedAt: 0
    };
}

function compactColdDetail(state, leaderState = null) {
    const stats = state.stats || {};
    const classId = normalizedClassId(stats.classId ?? stats.classProgressionClassId);
    const compact = compactStateBot(state, new Set(), leaderState);
    return {
        ...compact,
        kind: 'bot',
        economy: actorEconomy(state),
        pvp: state.pvp, pk: state.pk, karma: state.karma ?? stats.karma,
        enemies: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? invoke('GameServer/Bot/AI/BotEnemyMemory').normalize(stats.pvpEnemies) : null,
        interactionMemory: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? invoke('GameServer/Social/InteractionMemoryRuntime').inspect(Number(state.characterId)) : null,
        clan: compactActorClan(state),
        classId,
        className: className(classId),
        phase: state.phase || 'cold',
        mode: state.activity || 'hunting',
        intent: coldIntent(state),
        region: compact.region,
        home: compact.home,
        vitals: fullVitals(state.vitals),
        party: state.party?.partyId ? {
            id: state.party.partyId,
            role: state.party.role || stats.role || 'dps',
            leaderId: coldLeaderId(state),
            leader: coldPartyLeader(state, leaderState)
        } : null,
        // The build hint follows from class, level and role alone: computed
        // for the inspected bot, never held in its state.
        build: compactBuild(GearSkillHints.forCharacter({ classId, level: state.level }, { role: stats.role || null })),
        equipment: compactColdEquipment(state),
        combat: effectiveColdCombat(state),
        adena: Number(state.adena || 0),
        exp: Number(state.exp || 0),
        sp: Number(state.sp || 0),
        timing: state.timing || {},
        counters: {
            fightsWon: Number(stats.fightsWon || 0),
            fightsResolved: Number(stats.fightsResolved || 0),
            deaths: Number(stats.deaths || 0),
            expEarned: Number(stats.expEarned || 0),
            spEarned: Number(stats.spEarned || 0),
            adenaEarned: Number(stats.adenaEarned || 0),
            partyGearReceived: Number(stats.partyGearReceived || 0)
        },
        plan: compactColdPlan(state),
        travel: stats.travel || null,
        goal: stats.acquisitionGoal || stats.goal || null,
        persona: BotPersona.of(state),
        updatedAt: state.updatedAt || 0
    };
}

function countBy(items, field) {
    return items.reduce((counts, item) => {
        const value = item[field] || 'unknown';
        counts[value] = (counts[value] || 0) + 1;
        return counts;
    }, {});
}

function buildSyntheticEvents(bots) {
    return bots
        .filter((bot) => bot.phase === 'hot')
        .slice(0, 8)
        .map((bot) => {
            const detail = bot.target?.name ? `targeting ${bot.target.name}` :
                bot.spot?.name ? `near ${bot.spot.name}` :
                bot.party?.leader?.name ? `following ${bot.party.leader.name}` :
                bot.intent;
            return {
                type: bot.mode || 'bot',
                summary: `${bot.name} is ${detail}`,
                createdAt: Date.now(),
                weight: 1
            };
        });
}

function mapCooperatively(items, mapper, sliceBudgetMs = 4) {
    const values = Array.isArray(items) ? items : [];
    const result = [];
    let index = 0;

    return new Promise((resolve) => {
        const runSlice = () => {
            const deadline = Date.now() + Math.max(1, Number(sliceBudgetMs) || 1);
            while (index < values.length && Date.now() < deadline) {
                result.push(mapper(values[index], index));
                index += 1;
            }

            if (index >= values.length) {
                resolve(result);
                return;
            }

            // Observer work is diagnostic and must yield to game/network
            // callbacks between chunks. A full 1776-bot snapshot can otherwise
            // occupy the main event loop long enough to look like player lag.
            setImmediate(runSlice);
        };

        runSlice();
    });
}

async function collectWorldActors() {
    await refreshPersistedPkIds();
    const BotManager = invoke('GameServer/Bot/BotManager');
    const LifeState = invoke('GameServer/Bot/Population/BotLifeState');

    const pkHotIds = new Set(BotManager.sessions
        .filter((session) => isPkActor(session.actor))
        .map((session) => Number(session.actor.fetchId())));
    const hotBots = BotManager.getAllBotStatuses()
        .filter((status) => status && status.available)
        .map((status) => compactHotBot(
            status,
            pkHotIds,
            BotManager.findSessionById(Number(status.id))
        ));
    const hotIds = new Set(hotBots.map((bot) => Number(bot.id)));
    // Every cached state: a cut here silently hid the least recently written
    // bots from the map while PopulationStatus counted them.
    const states = LifeState.everyState();
    const stateById = new Map(states.map((state) => [Number(state.characterId), state]));
    const stateBots = (await mapCooperatively(states, (state) => compactStateBot(
        state,
        hotIds,
        stateById.get(coldLeaderId(state))
    ))).filter(Boolean);
    const bots = [...hotBots, ...stateBots];
    const players = playerCharacterSessions().map(compactPlayer);
    return { hotBots, bots, players, states, stateById };
}

function projectionActor(actor, kind) {
    const projected = {
        id: Number(actor.id),
        kind,
        name: actor.name || (kind === 'player' ? 'Player' : 'Bot'),
        phase: kind === 'player' ? 'player' : actor.phase,
        mode: kind === 'player' ? 'player' : actor.mode,
        intent: actor.intent,
        role: kind === 'player' ? 'player' : actor.role,
        level: Number(actor.level || 1),
        classId: actor.classId,
        className: actor.className || null,
        raceId: actor.raceId,
        exp: Number(actor.exp || 0),
        adena: Number(actor.adena || 0),
        equipmentValue: Number(actor.equipmentValue || 0),
        loc: actor.loc || null,
        area: actor.area || null,
        region: actor.region || null,
        online: kind === 'player' ? !!actor.online : undefined,
        party: actor.party || null,
        staticService: kind === 'bot' ? !!actor.staticService : undefined,
        isPk: !!actor.isPk,
        blockers: actor.blockers?.includes('dead') ? ['dead'] : [],
        updatedAt: Number(actor.updatedAt || 0) || undefined
    };
    return Object.fromEntries(Object.entries(projected).filter(([, value]) => value !== undefined));
}

function projectionRow(actor) {
    return PROJECTION_FIELDS.map((field) => actor[field] ?? null);
}

function bindColdProjection() {
    if (projectionRuntime.unsubscribe) return;
    const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
    // Native worker receipts publish the cache directly; subscribeChanges is
    // only the main-thread path that also sends changes back to the worker.
    // Keep ids, not historical state objects, and compact the latest row once
    // per poll even if several receipts arrive while the Observer is idle.
    projectionRuntime.unsubscribe = LifeState.subscribePublications(({ characterId, kind }) => {
        if (kind === 'reset') projectionRuntime.coldReset = true;
        else if (Number(characterId) > 0) projectionRuntime.pendingColdIds.add(Number(characterId));
    });
    // A member's shown leader is the party row's (coldLeaderId): members write first,
    // so a poll between the two writes would keep the old name without this.
    BackgroundPartyState.subscribeChanges((party, previous) => {
        if (Number(previous?.leaderId || 0) === Number(party.leaderId)) return;
        for (const id of party.memberIds) projectionRuntime.pendingColdIds.add(Number(id));
    });
}

function refreshColdProjection() {
    if (projectionRuntime.coldReset) {
        for (const actor of WorldProjection.snapshot().actors) {
            if (actor.kind === 'bot') projectionRuntime.pendingColdIds.add(Number(actor.id));
        }
        projectionRuntime.coldReset = false;
    }
    if (!projectionRuntime.pendingColdIds.size) return;
    const clock = Diagnostics.active() ? performance.now() : null;
    const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
    const BotManager = invoke('GameServer/Bot/BotManager');
    const upserts = [], removals = [], hotIds = new Set();
    for (const id of projectionRuntime.pendingColdIds) {
        if (BotManager.findSessionById(id)) continue;
        const state = LifeState.cachedState(id);
        if (!state) {
            removals.push({ kind: 'bot', id });
            continue;
        }
        const actor = compactStateBot(state, hotIds, LifeState.cachedState(coldLeaderId(state)));
        if (actor) upserts.push(projectionActor(actor, 'bot'));
    }
    projectionRuntime.pendingColdIds.clear();
    WorldProjection.apply({ upserts, removals });
    if (clock !== null) Diagnostics.duration('observer_cold_change', performance.now() - clock);
}

async function ensureWorldProjection() {
    if (projectionRuntime.initialized) return WorldProjection.snapshot();
    if (projectionRuntime.initializing) return projectionRuntime.initializing;
    // Subscribe before the cooperative bootstrap captures its rows, so a
    // publication during collection is reconciled before returning the frame.
    bindColdProjection();
    projectionRuntime.initializing = collectWorldActors().then(({ bots, players }) => {
        const actors = [
            ...bots.map((actor) => projectionActor(actor, 'bot')),
            ...players.map((actor) => projectionActor(actor, 'player'))
        ];
        const result = WorldProjection.reset(actors);
        projectionRuntime.dynamicKeys = new Set([
            ...bots.filter((actor) => actor.phase === 'hot').map((actor) => `bot:${Number(actor.id)}`),
            ...players.map((actor) => `player:${Number(actor.id)}`)
        ]);
        projectionRuntime.initialized = true;
        return result;
    }).finally(() => {
        projectionRuntime.initializing = null;
    });
    return projectionRuntime.initializing;
}

async function refreshDynamicProjection() {
    await ensureWorldProjection();
    // Main-thread time only: the persisted PK read between the two halves is
    // its own Database operation (observer:pk-ids).
    let clock = Diagnostics.active() ? performance.now() : null;
    let busyMs = 0;
    const BotManager = invoke('GameServer/Bot/BotManager');
    const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
    const pkHotIds = new Set(BotManager.sessions
        .filter((session) => isPkActor(session.actor))
        .map((session) => Number(session.actor.fetchId())));
    const hot = BotManager.getAllBotStatuses()
        .filter((status) => status && status.available)
        .map((status) => projectionActor(compactHotBot(
            status,
            pkHotIds,
            BotManager.findSessionById(Number(status.id))
        ), 'bot'));
    const players = playerCharacterSessions().map((session) => projectionActor(compactPlayer(session), 'player'));
    const nextDynamicKeys = new Set([
        ...hot.map((actor) => `bot:${Number(actor.id)}`),
        ...players.map((actor) => `player:${Number(actor.id)}`)
    ]);
    const upserts = [...hot, ...players];
    if (clock !== null) busyMs += performance.now() - clock;
    const pkIds = await refreshPersistedPkIds();
    if (clock !== null) clock = performance.now();
    for (const id of pkIds) {
        if (nextDynamicKeys.has(`bot:${id}`)) continue;
        const state = LifeState.cachedState(id);
        if (!state) continue;
        const actor = compactStateBot(state, new Set(), LifeState.cachedState(coldLeaderId(state)));
        if (actor) upserts.push(projectionActor(actor, 'bot'));
    }
    const removals = [];
    projectionRuntime.dynamicKeys.forEach((key) => {
        if (nextDynamicKeys.has(key)) return;
        const [kind, rawId] = key.split(':');
        const id = Number(rawId);
        if (kind === 'bot') {
            const state = LifeState.cachedState(id);
            if (state) {
                const actor = compactStateBot(state, new Set(), LifeState.cachedState(coldLeaderId(state)));
                if (actor) upserts.push(projectionActor(actor, 'bot'));
                else removals.push({ kind, id });
            } else removals.push({ kind, id });
        } else removals.push({ kind, id });
    });
    projectionRuntime.dynamicKeys = nextDynamicKeys;
    refreshColdProjection();
    const applied = WorldProjection.apply({ upserts, removals });
    if (clock !== null) Diagnostics.duration('observer_dynamic', busyMs + performance.now() - clock);
    return applied;
}

async function worldBootstrap() {
    await ensureWorldProjection();
    await refreshDynamicProjection();
    const projection = WorldProjection.snapshot();
    const actors = projection.actors;
    const status = cachedWorldStatus();
    return {
        ...status,
        mammon: Mammon.snapshot(invoke('GameServer/World/World')),
        epoch: WORLD_EPOCH,
        revision: projection.revision,
        bounds: WORLD_BOUNDS,
        mapTiles: MAP_TILES,
        labels: REGION_LABELS,
        areas: WorldAreaCatalog.AREAS.map(WorldAreaCatalog.publicArea),
        classes: classCatalog(),
        actorFormat: 'row-v1',
        actorFields: PROJECTION_FIELDS,
        bots: actors.filter((actor) => actor.kind === 'bot').map(projectionRow),
        players: actors.filter((actor) => actor.kind === 'player').map(projectionRow)
    };
}

function worldStatus() {
    const PopulationStatus = invoke('GameServer/Bot/Population/PopulationStatus');
    const diagnostics = PopulationConfig.developerDiagnostics === true;
    const clock = diagnostics ? performance.now() : null;
    const memory = diagnostics ? process.memoryUsage() : null;
    const cold = diagnostics ? ColdSimulationCoordinator.snapshot() : null;
    // Coordinator retains the last worker packet across a restart. A new
    // ready/catalog handoff must finish before those stage fields are usable.
    const worker = cold?.ready === true && cold.snapshotsLoaded === true ? cold.worker : null;
    const commitQueue = worker ? cold.queue : null;
    const status = {
        epoch: WORLD_EPOCH,
        generatedAt: Date.now(),
        uptimeMs: Math.round(process.uptime() * 1000),
        raidBosses: raidBossSnapshot(),
        population: PopulationStatus.counts(),
        coldCompetition: cold ? cold.worker?.competition || null : null,
        coldCompetitionActions: cold ? cold.competitionActions || null : null,
        hotCompetitionActions: diagnostics ? HotResourceCompetition.report : null,
        clanSocial: diagnostics ? ClanSocialRuntime.summary() : null,
        runtime: memory ? {
            heapUsedMb: Math.round(memory.heapUsed / 1024 / 1024),
            rssMb: Math.round(memory.rss / 1024 / 1024),
            // The existing heartbeat's heap head excludes claimed work;
            // dirty proposals are already included in inFlight. Native age
            // readings are retained; generatedAt also dates this cached view.
            coldWorker: cold ? {
                epoch: cold.epoch ?? null,
                ready: cold.ready ?? null,
                snapshotsLoaded: cold.snapshotsLoaded ?? null,
                heartbeatAgeMs: cold.heartbeatAgeMs ?? null,
                lastLoopAt: worker?.lastLoopAt ?? null,
                states: worker?.states ?? null,
                heap: worker?.heap ?? null,
                queueHead: worker?.queueHead ? {
                    kind: worker.queueHead.kind ?? null,
                    alarmKind: worker.queueHead.alarmKind ?? null,
                    dueAt: worker.queueHead.dueAt ?? null,
                    overdue: worker.queueHead.overdue ?? null,
                    ageMs: worker.queueHead.ageMs ?? null,
                    current: worker.queueHead.current ?? null
                } : null,
                inFlight: worker?.inFlight ?? null,
                inFlightAgeMs: worker?.inFlightAgeMs ?? null,
                dirty: worker?.dirty ?? null,
                dirtyAgeMs: worker?.dirtyAgeMs ?? null,
                commanding: worker?.commanding ?? null,
                commandingAgeMs: worker?.commandingAgeMs ?? null,
                maxInFlight: worker?.maxInFlight ?? null,
                paused: worker?.paused ?? null,
                stopping: worker?.stopping ?? null,
                commitQueue: commitQueue ? {
                    depth: commitQueue.depth ?? null,
                    oldestMs: commitQueue.oldestMs ?? null,
                    p0: commitQueue.p0 ?? null,
                    p1: commitQueue.p1 ?? null,
                    p2: commitQueue.p2 ?? null
                } : null
            } : null,
            heap: PopulationStatus.heaps({ coldWorker: cold.worker }),
            developerDiagnostics: {
                main: Diagnostics.metrics(),
                worker: cold.worker?.developerDiagnostics || null,
                transport: HistoryDatabase.stats().decisionTrace || { enabled: false },
                observer: observerDiagnostics()
            },
            townNavigation: {
                paths: invoke('GameServer/Bot/AI/TownNavigation').forPool(invoke('GameServer/Geodata/PathfindingWorkerPool')).stats(),
                workers: invoke('GameServer/Geodata/PathfindingWorkerPool').stats(),
                traffic: invoke('GameServer/Bot/AI/TownTraffic').stats()
            }
        } : null
    };
    // This build's own time shows in the next one.
    if (clock !== null) Diagnostics.duration('observer_status', performance.now() - clock);
    return status;
}

// The status panel polls every 30 s per tab and reads the population counts
// (three passes over the life states, the market summary); tabs and the
// bootstrap that precedes the first poll share one build.
const WORLD_STATUS_CACHE_MS = 15000;
const cachedWorldStatus = createAgeCache(worldStatus, WORLD_STATUS_CACHE_MS);

function observerDiagnostics() {
    return {
        ...observerStats,
        worldStatusCache: cachedWorldStatus.stats(),
        clanDirectoryCache: cachedClanSnapshot.stats(),
        marketOverviewWorker: MarketTradeOverviewReader.stats()
    };
}

async function marketSnapshot() {
    const MarketSnapshot = invoke('GameServer/Bot/Economy/MarketSnapshot');
    const market = await MarketSnapshot.detail();
    const knowledge = knowledgeBaseService();
    const itemById = new Map(market.items.map((row) => {
        const detail = knowledge.itemOverview(row.selfId);
        const enriched = {
            ...row,
            name: detail?.name || row.name,
            kind: detail?.kind || row.kind,
            category: detail?.category || null,
            grade: detail?.grade || null,
            iconUrl: detail?.iconUrl || null,
            referencePrice: Number(detail?.price || 0) || null
        };
        return [Number(row.selfId), enriched];
    }));
    return {
        ...market,
        items: Array.from(itemById.values()),
        stores: market.stores.map((store) => ({
            ...store,
            items: store.items.map((line) => {
                const item = itemById.get(Number(line.selfId));
                return { ...line, name: item?.name || line.name, kind: item?.kind || line.kind };
            })
        })),
        transactions: {
            ...market.transactions,
            recent: market.transactions.recent.map((trade) => ({
                ...trade,
                itemName: itemById.get(Number(trade.selfId))?.name || trade.itemName,
                iconUrl: itemById.get(Number(trade.selfId))?.iconUrl || knowledgeBaseService().itemDetail(Number(trade.selfId))?.iconUrl || null
            }))
        }
    };
}

async function marketHistorySnapshot(selfId, range = '24h') {
    const itemId = Number(selfId);
    if (!Number.isSafeInteger(itemId) || itemId <= 0) throw new Error('invalid_market_item');
    const sevenDays = range === '7d';
    const MarketSnapshot = invoke('GameServer/Bot/Economy/MarketSnapshot');
    const history = await MarketSnapshot.history(itemId, {
        rangeMs: (sevenDays ? 7 : 1) * 24 * 60 * 60 * 1000,
        bucketMs: (sevenDays ? 24 : 1) * 60 * 60 * 1000
    });
    const detail = knowledgeBaseService().itemDetail(itemId);
    return {
        ...history,
        range: sevenDays ? '7d' : '24h',
        item: {
            selfId: itemId,
            name: detail?.name || `Item ${itemId}`,
            kind: detail?.kind || null,
            category: detail?.category || null,
            grade: detail?.grade || null,
            iconUrl: detail?.iconUrl || null
        }
    };
}

async function worldChanges(revision, mammonRevision = null) {
    await ensureWorldProjection();
    await refreshDynamicProjection();
    const clock = Diagnostics.active() ? performance.now() : null;
    const changes = { epoch: WORLD_EPOCH, ...WorldProjection.changesSince(revision) };
    if (mammonRevision !== null || changes.reset) {
        const mammon = Mammon.snapshot(invoke('GameServer/World/World'));
        if (changes.reset || mammon.revision !== mammonRevision) changes.mammon = mammon;
    }
    if (clock !== null) Diagnostics.duration('observer_changes', performance.now() - clock);
    return changes;
}

async function snapshot() {
    const LifeEvents = invoke('GameServer/Bot/Population/BotLifeEvents');
    const PopulationStatus = invoke('GameServer/Bot/Population/PopulationStatus');
    const { hotBots, bots, players } = await collectWorldActors();
    const memory = (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? process.memoryUsage() : null;

    return LifeEvents.recent(18).then((events) => ({
        generatedAt: Date.now(),
        uptimeMs: Math.round(process.uptime() * 1000),
        bounds: WORLD_BOUNDS,
        mapTiles: MAP_TILES,
        labels: REGION_LABELS,
        areas: WorldAreaCatalog.AREAS.map(WorldAreaCatalog.publicArea),
        classes: classCatalog(),
        mammon: Mammon.snapshot(invoke('GameServer/World/World')),
        raidBosses: raidBossSnapshot(),
        population: PopulationStatus.counts(),
        coldCompetition: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? invoke('GameServer/Bot/Population/ColdSimulationCoordinator').snapshot().worker?.competition || null : null,
        coldCompetitionActions: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? invoke('GameServer/Bot/Population/ColdSimulationCoordinator').snapshot().competitionActions || null : null,
        runtime: memory ? {
            heapUsedMb: Math.round(memory.heapUsed / 1024 / 1024),
            rssMb: Math.round(memory.rss / 1024 / 1024),
            townNavigation: {
                paths: invoke('GameServer/Bot/AI/TownNavigation').forPool(invoke('GameServer/Geodata/PathfindingWorkerPool')).stats(),
                workers: invoke('GameServer/Geodata/PathfindingWorkerPool').stats(),
                traffic: invoke('GameServer/Bot/AI/TownTraffic').stats()
            }
        } : null,
        players,
        bots,
        stats: {
            botsByPhase: countBy(bots, 'phase'),
            botsByMode: countBy(bots, 'mode'),
            botsByRole: countBy(bots, 'role'),
            activeTargets: hotBots.filter((bot) => bot.target).length,
            moving: hotBots.filter((bot) => bot.movement?.moving).length,
            blockers: hotBots.filter((bot) => bot.blockers?.length).length
        },
        events: events.length > 0 ? events : buildSyntheticEvents(bots)
    }));
}

function snapshotJson(now = Date.now()) {
    const ttlMs = observerCacheTtl(now);
    if (snapshotCache.json && now - snapshotCache.generatedAt < ttlMs) {
        if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) snapshotCache.hits += 1;
        return Promise.resolve(snapshotCache.json);
    }
    if (snapshotCache.inFlight) {
        if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) snapshotCache.hits += 1;
        return snapshotCache.inFlight;
    }

    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) snapshotCache.builds += 1;
    snapshotCache.inFlight = Promise.resolve()
        .then(() => snapshot())
        .then((data) => JSON.stringify(data))
        .then((json) => {
            snapshotCache.json = json;
            snapshotCache.generatedAt = Date.now();
            snapshotCache.revision += 1;
            snapshotCache.bytes = Buffer.byteLength(json);
            snapshotCache.etag = `W/"world-${snapshotCache.revision}-${snapshotCache.bytes}"`;
            return json;
        })
        .finally(() => {
            snapshotCache.inFlight = null;
        });
    return snapshotCache.inFlight;
}

async function botDetail(characterId) {
    const id = Number(characterId);
    if (!Number.isSafeInteger(id) || id <= 0) return null;

    const BotManager = invoke('GameServer/Bot/BotManager');
    const hotSession = BotManager.findSessionById(id);
    if (hotSession?.actor) {
        if (PopulationConfig.developerDiagnostics) await invoke('GameServer/Social/InteractionMemoryRuntime').ensureMany([id]);
        const status = BotManager.getBotStatus(hotSession);
        return status?.available ? compactHotDetail(status, hotSession) : null;
    }

    const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
    const state = await LifeState.findByCharacterId(id);
    if (!state) return null;
    if (PopulationConfig.developerDiagnostics) await invoke('GameServer/Social/InteractionMemoryRuntime').ensureMany([id]);

    const leaderId = coldLeaderId(state);
    let leaderState = leaderId === id ? state : null;
    if (leaderId && !leaderState) {
        const leaderSession = BotManager.findSessionById(leaderId);
        if (leaderSession?.actor) {
            const leaderStatus = BotManager.getBotStatus(leaderSession);
            leaderState = {
                characterId: leaderId,
                name: leaderSession.actor.fetchName(),
                level: leaderSession.actor.fetchLevel(),
                phase: 'hot',
                party: { role: leaderStatus?.role || null },
                stats: { classId: leaderSession.actor.fetchClassId?.(), role: leaderStatus?.role || null }
            };
        } else {
            leaderState = await LifeState.findByCharacterId(leaderId);
        }
    }
    const rows = await Database.execute(['SELECT karma, pvp, pk FROM characters WHERE id = ?', [id]]);
    return compactColdDetail({ ...state, karma: Number(rows[0]?.karma || 0), pvp: rows[0]?.pvp, pk: rows[0]?.pk }, leaderState);
}

async function actorDetail(kind, characterId) {
    const id = Number(characterId);
    if (!Number.isSafeInteger(id) || id <= 0) return null;
    if (kind === 'player') {
        const playerSession = playerCharacterSessions()
            .find((session) => Number(session.actor?.fetchId?.()) === id);
        return playerSession ? compactPlayerDetail(playerSession) : persistedPlayerDetail(id);
    }
    if (kind !== 'bot') return null;
    return botDetail(id);
}

function loopbackRequest(request) {
    const address = String(request?.socket?.remoteAddress || '');
    return address === '127.0.0.1' || address === '::1' || address === '::ffff:127.0.0.1';
}

function teleportPlayerToRaid(playerName, bossTemplateId) {
    const name = String(playerName || '').trim().toLowerCase();
    const templateId = Number(bossTemplateId);
    if (!name || !Number.isSafeInteger(templateId) || templateId <= 0) {
        return { ok: false, error: 'invalid_player_or_raid_boss' };
    }
    const World = invoke('GameServer/World/World');
    const session = (World.user?.sessions || []).find((candidate) => (
        candidate.actor?.fetchIsOnline?.() === true
        && String(candidate.actor?.fetchName?.() || '').toLowerCase() === name
    ));
    if (!session?.actor) return { ok: false, error: 'player_not_online' };
    const boss = invoke('GameServer/World/RaidEntityIndex').bossByTemplateId(World, templateId);
    if (!boss || boss.isDead?.() || boss.state?.fetchDead?.()) {
        return { ok: false, error: 'raid_boss_not_alive' };
    }
    const bossLoc = {
        locX: Number(boss.fetchLocX()),
        locY: Number(boss.fetchLocY()),
        locZ: Number(boss.fetchLocZ())
    };
    const geodata = invoke('GameServer/Geodata/GeodataEngine');
    // A large XY offset is unsafe in multilayer dungeons: the same explicit Z
    // can belong to a corridor one or two floors away. Pick the first nearby
    // point whose geodata floor matches the boss instead.
    const offsets = [
        [700, 250], [350, 0], [-350, 0], [0, 350], [0, -350],
        [200, 0], [-200, 0], [0, 200], [0, -200],
        [100, 0], [-100, 0], [0, 100], [0, -100]
    ];
    const safe = offsets.map(([dx, dy]) => {
        const locX = bossLoc.locX + dx;
        const locY = bossLoc.locY + dy;
        const locZ = Number(geodata.getHeight(locX, locY, bossLoc.locZ));
        return { locX, locY, locZ };
    }).find((point) => Math.abs(point.locZ - bossLoc.locZ) <= 96) || bossLoc;
    const destination = { ...safe, head: session.actor.fetchHead?.() || 0 };
    const moved = invoke(global.path.actor).teleportTo(session, session.actor, destination);
    return moved === false
        ? { ok: false, error: 'player_cannot_teleport' }
        : { ok: true, playerName: session.actor.fetchName(), bossTemplateId: templateId, destination };
}

function sendJson(response, data, statusCode = 200) {
    const clock = Diagnostics.active() ? performance.now() : null;
    const body = JSON.stringify(data);
    if (clock !== null) Diagnostics.duration('observer_json', performance.now() - clock);
    response.writeHead(statusCode, {
        'Content-Type': 'application/json; charset=utf-8',
        'Cache-Control': 'no-store'
    });
    response.end(body);
}

function sendSnapshotJson(request, response, json) {
    const etag = snapshotCache.etag || `W/"world-0-${Buffer.byteLength(json)}"`;
    const headers = {
        'Cache-Control': 'no-cache',
        ETag: etag,
        'X-Observer-Revision': String(snapshotCache.revision || 0)
    };
    if (String(request.headers['if-none-match'] || '') === etag) {
        response.writeHead(304, headers);
        response.end();
        return;
    }
    response.writeHead(200, {
        ...headers,
        'Content-Type': 'application/json; charset=utf-8',
        'Content-Length': Buffer.byteLength(json)
    });
    response.end(json);
}

function readJsonBody(request, maxBytes = 16384) {
    return new Promise((resolve, reject) => {
        const chunks = [];
        let bytes = 0;
        let settled = false;
        request.on('data', (chunk) => {
            if (settled) return;
            bytes += chunk.length;
            if (bytes > maxBytes) {
                settled = true;
                const error = new Error('Request body is too large');
                error.statusCode = 413;
                reject(error);
                return;
            }
            chunks.push(chunk);
        });
        request.on('end', () => {
            if (settled) return;
            try {
                const json = Buffer.concat(chunks).toString('utf8');
                resolve(json ? JSON.parse(json) : {});
            } catch (error) {
                error.statusCode = 400;
                reject(error);
            }
        });
        request.on('error', (error) => {
            if (!settled) reject(error);
        });
    });
}

function decodeClanCrestPixels(payload) {
    const width = Number(payload?.width);
    const height = Number(payload?.height);
    const encoded = String(payload?.pixels || '').trim();
    if (width !== 16 || height !== 12 || !encoded || !/^[A-Za-z0-9+/]+={0,2}$/.test(encoded)) {
        return { ok: false, code: 'invalid_crest_pixels' };
    }
    const pixels = Buffer.from(encoded, 'base64');
    if (pixels.length !== width * height * 4) return { ok: false, code: 'invalid_crest_pixels' };
    return { ok: true, width, height, pixels };
}

async function updatePlayerManagedClanCrest(clanId, payload) {
    const id = Number(clanId);
    if (!Number.isSafeInteger(id) || id <= 0) return { ok: false, code: 'invalid_clan' };
    const decoded = decodeClanCrestPixels(payload);
    if (!decoded.ok) return decoded;
    const crestData = ClanCrestService.rgbaToDxt1Dds(decoded.pixels, decoded.width, decoded.height);
    const result = await ClanService.setPlayerManagedCrest(id, crestData);
    if (!result.ok) return result;
    return {
        ok: true,
        clanId: id,
        crestId: Number(result.crestId || 0),
        crestUrl: result.crestId ? `/observer/api/clan/${id}/crest?v=${Number(result.crestId)}` : null
    };
}

async function deletePlayerManagedClanCrest(clanId) {
    const id = Number(clanId);
    if (!Number.isSafeInteger(id) || id <= 0) return { ok: false, code: 'invalid_clan' };
    const result = await ClanService.setPlayerManagedCrest(id, Buffer.alloc(0));
    return result.ok ? { ok: true, clanId: id, crestId: 0, crestUrl: null, deleted: true } : result;
}

async function generatePlayerManagedClanCrests(clanId, payload) {
    const id = Number(clanId);
    if (!Number.isSafeInteger(id) || id <= 0) return { ok: false, code: 'invalid_clan' };
    if (!ClanCrestGeneration.enabled()) return { ok: false, code: 'crest_generation_disabled' };
    const [clan] = await Database.execute([`
        SELECT clans.level FROM clans
        JOIN clan_simulation_clans simulated ON simulated.clanId = clans.id
        WHERE clans.id = ? AND simulated.mode = 'player_managed'
    `, [id], { read: true }], 'observer:clan-crest-generation');
    if (!clan) return { ok: false, code: 'target_not_player_managed' };
    if (Number(clan.level) < 3) return { ok: false, code: 'level_too_low' };
    const result = await ClanCrestGeneration.generate(payload?.prompt, payload?.monogram, payload?.monogramColor);
    if (!result.ok) return result;
    return { ok: true, candidates: result.pixels.map((pixels) => {
        const dds = ClanCrestService.rgbaToDxt1Dds(Buffer.from(pixels, 'base64'));
        const preview = browserClanCrestData(dds).toString('base64');
        return { pixels, preview };
    }) };
}

function clanCrestMutationStatus(result) {
    if (result?.ok) return 200;
    if (['target_not_player_managed', 'level_too_low', 'crest_generation_disabled'].includes(result?.code)) return 409;
    if (result?.code === 'crest_generation_busy') return 429;
    if (['crest_runtime_unavailable', 'crest_model_unavailable', 'crest_generation_failed'].includes(result?.code)) return 503;
    return 400;
}

function sendClanCrest(request, response, crest, url) {
    const etag = `W/"clan-crest-${crest.id}-${crest.data.length}"`;
    const versioned = String(url?.searchParams?.get('v') || '') === String(crest.id);
    const headers = {
        'Content-Type': 'image/bmp',
        'Content-Length': crest.data.length,
        'Cache-Control': versioned ? 'public, max-age=31536000, immutable' : 'no-cache',
        ETag: etag
    };
    if (String(request.headers['if-none-match'] || '') === etag) {
        delete headers['Content-Length'];
        response.writeHead(304, headers);
        response.end();
        return;
    }
    response.writeHead(200, headers);
    response.end(crest.data);
}

function sendFile(request, response, filePath) {
    fs.stat(filePath, (statError, stat) => {
        if (statError || !stat.isFile()) {
            response.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' });
            response.end('Not found');
            return;
        }
        const etag = `W/"asset-${stat.size}-${Math.floor(stat.mtimeMs)}"`;
        const cacheHeaders = {
            'Cache-Control': 'public, max-age=0, must-revalidate',
            ETag: etag,
            'Last-Modified': stat.mtime.toUTCString()
        };
        if (String(request.headers['if-none-match'] || '') === etag) {
            response.writeHead(304, cacheHeaders);
            response.end();
            return;
        }
        fs.readFile(filePath, (err, body) => {
            if (err) {
                response.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' });
                response.end('Not found');
                return;
            }
            response.writeHead(200, {
                ...cacheHeaders,
                'Content-Type': MIME_TYPES[path.extname(filePath)] || 'application/octet-stream',
                'Content-Length': body.length
            });
            response.end(body);
        });
    });
}

// The bare roots redirect to the application. Returns true when it answered the request.
function redirectObserverRoot(response, url) {
    if (url.pathname === '/' || url.pathname === '/observer') {
        response.writeHead(302, { Location: '/observer/' });
        response.end();
        return true;
    }
    return false;
}

// World reads: snapshots, character search, clan social state, castle sieges and world status.
function serveWorldReads(request, response, url) {
    if (url.pathname === '/observer/api/snapshot') {
        snapshotJson()
            .then((json) => sendSnapshotJson(request, response, json))
            .catch((err) => sendJson(response, { error: err.message }, 500));
        return true;
    }

    if (url.pathname === '/observer/api/world/bootstrap') {
        worldBootstrap()
            .then((data) => sendJson(response, data))
            .catch((err) => sendJson(response, { error: err.message }, 500));
        return true;
    }

    if (url.pathname === '/observer/api/characters/search') {
        if (request.method !== 'GET') { response.writeHead(405, { Allow: 'GET' }); response.end(); return true; }
        searchPlayers({ execute: (query) => Database.execute(query, 'observer:character-search'),
            query: url.searchParams.get('q'), limit: url.searchParams.get('limit'), classes: classCatalog(),
            onlineIds: playerCharacterSessions().map((session) => session.actor.fetchId()) })
            .then((characters) => sendJson(response, { characters }))
            .catch((err) => sendJson(response, { error: err.message }, 500));
        return true;
    }

    if (url.pathname === '/observer/api/clans/wars') {
        if (request.method !== 'GET') { response.writeHead(405, { Allow: 'GET' }); response.end(); return true; }
        cachedClanWarSnapshot().then(data => sendJson(response, data))
            .catch(err => sendJson(response, { error: err.message }, 500));
        return true;
    }
    if (url.pathname === '/observer/api/clans/social') {
        if (request.method !== 'GET') { response.writeHead(405, { Allow: 'GET' }); response.end(); return true; }
        sendJson(response, (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? invoke('GameServer/Clan/ClanSocialRuntime').inspect() : { enabled: false });
        return true;
    }
    if (url.pathname === '/observer/api/sieges') {
        if (request.method !== 'GET') { response.writeHead(405, { Allow: 'GET' }); response.end(); return true; }
        try {
            sendJson(response, CastleSieges.snapshot());
        } catch (err) {
            sendJson(response, { error: err.message }, 500);
        }
        return true;
    }
    if (url.pathname === '/observer/api/world/status') {
        try {
            sendJson(response, cachedWorldStatus());
        } catch (err) {
            sendJson(response, { error: err.message }, 500);
        }
        return true;
    }
    return false;
}

// Loopback-only control: teleport an online player to a live raid boss. Returns true when it answered the request.
function handleTeleportControl(request, response, url) {
    if (url.pathname === '/observer/api/control/teleport-player-to-raid') {
        if (request.method !== 'POST') {
            response.writeHead(405, { Allow: 'POST' });
            response.end();
            return true;
        }
        if (!loopbackRequest(request)) {
            sendJson(response, { ok: false, error: 'loopback_only' }, 403);
            return true;
        }
        readJsonBody(request)
            .then((payload) => teleportPlayerToRaid(payload.playerName, payload.bossTemplateId))
            .then((result) => sendJson(response, result, result.ok ? 200 : 400))
            .catch((err) => sendJson(response, { ok: false, error: err.message }, err.statusCode || 500));
        return true;
    }
    return false;
}

// Market reads: the cached market listing and one item's price history. Returns true when it answered the request.
function serveMarketReads(request, response, url) {
    if (url.pathname === '/observer/api/market') {
        if (request.method !== 'GET') {
            response.writeHead(405, { Allow: 'GET' });
            response.end();
            return true;
        }
        marketJson()
            .then((entry) => sendCachedJson(request, response, entry))
            .catch((err) => sendJson(response, { error: err.message }, 500));
        return true;
    }

    if (url.pathname === '/observer/api/market/history') {
        if (request.method !== 'GET') {
            response.writeHead(405, { Allow: 'GET' });
            response.end();
            return true;
        }
        marketHistorySnapshot(url.searchParams.get('itemId'), url.searchParams.get('range'))
            .then((data) => sendJson(response, data))
            .catch((err) => sendJson(response, { error: err.message }, /invalid_market_item/.test(err.message) ? 400 : 500));
        return true;
    }
    return false;
}

// Knowledge base reads: catalogue meta, item and NPC lists and details. Returns true when it answered the request.
function serveKnowledgeReads(response, url) {
    if (url.pathname === '/observer/api/knowledge/meta') {
        try {
            sendJson(response, knowledgeBaseService().meta());
        } catch (err) {
            sendJson(response, { error: err.message }, 500);
        }
        return true;
    }

    if (url.pathname === '/observer/api/knowledge/items') {
        try {
            sendJson(response, knowledgeBaseService().listItems(Object.fromEntries(url.searchParams)));
        } catch (err) {
            sendJson(response, { error: err.message }, 500);
        }
        return true;
    }

    const knowledgeItemMatch = url.pathname.match(/^\/observer\/api\/knowledge\/items\/(\d+)$/);
    if (knowledgeItemMatch) {
        try {
            const item = knowledgeBaseService().itemDetail(knowledgeItemMatch[1]);
            sendJson(response, item || { error: 'Item not found' }, item ? 200 : 404);
        } catch (err) {
            sendJson(response, { error: err.message }, 500);
        }
        return true;
    }

    if (url.pathname === '/observer/api/knowledge/npcs') {
        try {
            sendJson(response, knowledgeBaseService().listNpcs(Object.fromEntries(url.searchParams)));
        } catch (err) {
            sendJson(response, { error: err.message }, 500);
        }
        return true;
    }

    const knowledgeNpcMatch = url.pathname.match(/^\/observer\/api\/knowledge\/npcs\/(\d+)$/);
    if (knowledgeNpcMatch) {
        try {
            const npc = knowledgeBaseService().npcDetail(knowledgeNpcMatch[1]);
            sendJson(response, npc || { error: 'NPC not found' }, npc ? 200 : 404);
        } catch (err) {
            sendJson(response, { error: err.message }, 500);
        }
        return true;
    }
    return false;
}

// Incremental world changes, the clan list and the clan-order item search. Returns true when it answered the request.
function serveChangesAndClanReads(request, response, url) {
    if (url.pathname === '/observer/api/world/changes') {
        worldChanges(url.searchParams.get('since'), url.searchParams.get('mammon'))
            .then((data) => {
                if (!data.reset && !data.mammon && !data.upserts.length && !data.removals.length) {
                    response.writeHead(204, {
                        'Cache-Control': 'no-store',
                        'X-Observer-Epoch': data.epoch,
                        'X-Observer-Revision': String(data.revision || 0)
                    });
                    response.end();
                    return;
                }
                sendJson(response, data);
            })
            .catch((err) => sendJson(response, { error: err.message }, 500));
        return true;
    }

    if (url.pathname === '/observer/api/clans') {
        cachedClanSnapshot()
            .then((data) => sendJson(response, data))
            .catch((err) => sendJson(response, { error: err.message }, 500));
        return true;
    }

    if (url.pathname === '/observer/api/clan-order-items') {
        if (request.method !== 'GET') {
            response.writeHead(405, { Allow: 'GET' });
            response.end();
            return true;
        }
        try {
            sendJson(response, {
                query: String(url.searchParams.get('q') || ''),
                items: clanOrderItems(url.searchParams.get('q'), url.searchParams.get('limit'))
            });
        } catch (err) {
            sendJson(response, { error: err.message }, 500);
        }
        return true;
    }
    return false;
}

// Player-managed clan orders: craft preview, create, edit and state transitions. Returns true when it answered the request.
function handleClanOrderRoutes(request, response, url) {
    const craftPreviewMatch = url.pathname.match(/^\/observer\/api\/clan\/(\d+)\/craft-preview$/);
    if (craftPreviewMatch) {
        if (request.method !== 'POST') {
            response.writeHead(405, { Allow: 'POST' }); response.end(); return true;
        }
        readJsonBody(request, 32768).then(async payload => {
            const clan = await ClanGoalService.clanProjectionById(Number(craftPreviewMatch[1]));
            if (!clan || clan.state?.mode !== 'player_managed') return { ok: false, code: 'target_not_player_managed' };
            const memberIds = payload.memberIds ?? clan.state.memberIds;
            if (!Array.isArray(memberIds) || memberIds.some(id => !Number.isSafeInteger(id) || !clan.state.memberIds.includes(id))) {
                return { ok: false, code: 'invalid_clan_order_members' };
            }
            if (!Number.isSafeInteger(payload.itemId) || !Number.isSafeInteger(payload.amount)
                || payload.amount < 1 || payload.amount > 1000000) return { ok: false, code: 'invalid_clan_order_amount' };
            const current = await ClanOrderService.current(clan.id);
            const order = { id: current && current.id === payload.orderId && current.itemId === payload.itemId ? current.id : 0,
                itemId: payload.itemId, amount: payload.amount, strategy: 'craft', memberIds: [...new Set(memberIds)] };
            const plan = await require('../GameServer/Clan/ClanOrderCrafting').planFor(order, clan, payload.amount);
            const craft = compactClanCraft(plan.craft);
            return { ok: true, plan: { kind: plan.kind, reasonCode: plan.reasonCode, craft } };
        }).then(result => sendJson(response, result, result.ok ? 200 : 400))
            .catch(err => sendJson(response, { ok: false, error: err.message }, err.statusCode || 500));
        return true;
    }

    const clanOrderCreateMatch = url.pathname.match(/^\/observer\/api\/clan\/(\d+)\/orders$/);
    if (clanOrderCreateMatch) {
        if (request.method !== 'POST') {
            response.writeHead(405, { Allow: 'POST' });
            response.end();
            return true;
        }
        readJsonBody(request, 32768)
            .then((payload) => createPlayerManagedClanOrder(clanOrderCreateMatch[1], payload))
            .then((result) => sendJson(response, result, clanOrderMutationStatus(result)))
            .catch((err) => sendJson(response, { ok: false, error: err.message }, err.statusCode || 500));
        return true;
    }

    const clanOrderEditMatch = url.pathname.match(/^\/observer\/api\/clan\/(\d+)\/orders\/(\d+)$/);
    if (clanOrderEditMatch) {
        if (request.method !== 'PATCH') {
            response.writeHead(405, { Allow: 'PATCH' });
            response.end();
            return true;
        }
        readJsonBody(request, 32768)
            .then(async (payload) => {
                const clan = await ClanGoalService.clanProjectionById(Number(clanOrderEditMatch[1]));
                const result = await ClanOrderService.edit(clan, Number(clanOrderEditMatch[2]), payload);
                return result.ok ? { ...result, order: compactClanOrder(result.order), goal: compactClanGoal(result.goal) } : result;
            })
            .then((result) => sendJson(response, result, clanOrderMutationStatus(result)))
            .catch((err) => sendJson(response, { ok: false, error: err.message }, err.statusCode || 500));
        return true;
    }

    const clanOrderTransitionMatch = url.pathname.match(/^\/observer\/api\/clan\/(\d+)\/orders\/(\d+)\/(pause|resume|replan|cancel)$/);
    if (clanOrderTransitionMatch) {
        if (request.method !== 'POST') {
            response.writeHead(405, { Allow: 'POST' });
            response.end();
            return true;
        }
        readJsonBody(request)
            .then((payload) => transitionPlayerManagedClanOrder(
                clanOrderTransitionMatch[1],
                clanOrderTransitionMatch[2],
                clanOrderTransitionMatch[3],
                payload
            ))
            .then((result) => sendJson(response, result, clanOrderMutationStatus(result)))
            .catch((err) => sendJson(response, { ok: false, error: err.message }, err.statusCode || 500));
        return true;
    }
    return false;
}

// Clan crest: read (GET), replace (POST) and delete (DELETE) on one path. Returns true when it answered the request.
function handleClanCrest(request, response, url) {
    const generation = url.pathname.match(/^\/observer\/api\/clan\/(\d+)\/crest\/generate$/);
    if (generation) {
        if (request.method !== 'POST') {
            response.writeHead(405, { Allow: 'POST' });
            response.end();
            return true;
        }
        // Requiring JSON keeps cross-origin browser writes behind the CORS preflight.
        const contentType = String(request.headers['content-type'] || '').split(';', 1)[0].trim().toLowerCase();
        if (contentType !== 'application/json') {
            sendJson(response, { ok: false, code: 'invalid_crest_content_type' }, 415);
            return true;
        }
        readJsonBody(request, 2048)
            .then((payload) => generatePlayerManagedClanCrests(generation[1], payload))
            .then((result) => sendJson(response, result, clanCrestMutationStatus(result)))
            .catch((err) => sendJson(response, { ok: false, error: err.message }, err.statusCode || 500));
        return true;
    }
    const clanCrestMatch = url.pathname.match(/^\/observer\/api\/clan\/(\d+)\/crest$/);
    if (clanCrestMatch) {
        if (request.method === 'POST') {
            readJsonBody(request)
                .then((payload) => updatePlayerManagedClanCrest(clanCrestMatch[1], payload))
                .then((result) => sendJson(response, result, clanCrestMutationStatus(result)))
                .catch((err) => sendJson(response, { ok: false, error: err.message }, err.statusCode || 500));
            return true;
        }
        if (request.method === 'DELETE') {
            deletePlayerManagedClanCrest(clanCrestMatch[1])
                .then((result) => sendJson(response, result, clanCrestMutationStatus(result)))
                .catch((err) => sendJson(response, { ok: false, error: err.message }, 500));
            return true;
        }
        if (request.method !== 'GET') {
            response.writeHead(405, { Allow: 'GET, POST, DELETE' });
            response.end();
            return true;
        }
        clanCrest(clanCrestMatch[1])
            .then((crest) => crest
                ? sendClanCrest(request, response, crest, url)
                : sendJson(response, { error: 'Clan crest not found' }, 404))
            .catch((err) => sendJson(response, { error: err.message }, 500));
        return true;
    }
    return false;
}

// Detail reads: bot relationships, clan, bot, actor collections and actor detail. Returns true when it answered the request.
function serveDetailReads(request, response, url) {
    const relationshipMatch = url.pathname.match(/^\/observer\/api\/bot\/(\d+)\/relationships$/);
    if (relationshipMatch) {
        if (request.method !== 'GET') { response.writeHead(405, { Allow: 'GET' }); response.end(); return true; }
        invoke('WorldObserver/Relationships').detail(relationshipMatch[1])
            .then(data => sendJson(response, data || { error: 'Bot not found' }, data ? 200 : 404))
            .catch(err => sendJson(response, { error: err.message }, 500));
        return true;
    }

    const clanMatch = url.pathname.match(/^\/observer\/api\/clan\/(\d+)$/);
    if (clanMatch) {
        clanDetail(clanMatch[1])
            .then((data) => data
                ? sendJson(response, data)
                : sendJson(response, { error: 'Clan not found' }, 404))
            .catch((err) => sendJson(response, { error: err.message }, 500));
        return true;
    }

    const botMatch = url.pathname.match(/^\/observer\/api\/bot\/(\d+)$/);
    if (botMatch) {
        botDetail(botMatch[1])
            .then((data) => data
                ? sendJson(response, data)
                : sendJson(response, { error: 'Bot not found' }, 404))
            .catch((err) => sendJson(response, { error: err.message }, 500));
        return true;
    }

    const collectionMatch = url.pathname.match(/^\/observer\/api\/actor\/(bot|player)\/(\d+)\/(inventory|warehouse|skills|pvp|board)$/);
    if (collectionMatch) {
        if (request.method !== 'GET') { response.writeHead(405, { Allow: 'GET' }); response.end(); return true; }
        actorCollection(collectionMatch[1], Number(collectionMatch[2]), collectionMatch[3], {
            offset: Number(url.searchParams.get('offset') || 0), limit: Number(url.searchParams.get('limit') || 100)
        }).then(data => sendJson(response, data || { error: 'Character not found' }, data ? 200 : 404))
            .catch(error => sendJson(response, { error: error.message }, error.message === 'invalid_profile_collection' ? 400 : 500));
        return true;
    }

    const actorMatch = url.pathname.match(/^\/observer\/api\/actor\/(bot|player)\/(\d+)$/);
    if (actorMatch) {
        actorDetail(actorMatch[1], actorMatch[2])
            .then((data) => data
                ? sendJson(response, data)
                : sendJson(response, { error: 'Actor not found' }, 404))
            .catch((err) => sendJson(response, { error: err.message }, 500));
        return true;
    }
    return false;
}

// Static delivery: item icons, application pages and public files under /observer/. Returns true when it answered the request.
function serveStatic(request, response, url) {
    if (/^\/observer\/autopilot\/?$/.test(url.pathname)) {
        sendFile(request, response, path.join(PUBLIC_DIR, 'autopilot.html'));
        return true;
    }
    if (url.pathname === '/observer/item-icons/supplemental.json') {
        sendFile(request, response, path.join(ITEM_ICON_CATALOG_DIR, 'supplemental.json')); return true;
    }

    const itemIconMatch = url.pathname.match(/^\/observer\/item-icons\/([^/]+)$/);
    if (itemIconMatch) {
        let fileName = null;
        try {
            fileName = decodeURIComponent(itemIconMatch[1]);
        } catch (error) {
            fileName = null;
        }
        const filePath = itemIconFilePath(fileName);
        if (!filePath) {
            response.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' });
            response.end('Not found');
            return true;
        }
        sendFile(request, response, filePath);
        return true;
    }

    if (/^\/observer\/database(?:\/(?:items|npcs)(?:\/\d+)?)?\/?$/.test(url.pathname)) {
        sendFile(request, response, path.join(PUBLIC_DIR, 'knowledge-base.html'));
        return true;
    }

    if (/^\/observer\/market\/?$/.test(url.pathname)) {
        sendFile(request, response, path.join(PUBLIC_DIR, 'market.html'));
        return true;
    }

    if (/^\/observer\/(?:world|overview|characters|parties|sieges|dungeons\/[a-z0-9_-]+|rankings|raid-bosses(?:\/\d+)?|clans(?:\/\d+)?(?:\/map)?|actors\/(?:bot|player)\/\d+)\/?$/.test(url.pathname)) {
        sendFile(request, response, path.join(PUBLIC_DIR, 'index.html'));
        return true;
    }

    if (url.pathname.startsWith('/observer/')) {
        const relative = url.pathname.replace(/^\/observer\/?/, '') || 'index.html';
        const safeRelative = path.normalize(relative).replace(/^(\.\.[/\\])+/, '');
        const filePath = path.join(PUBLIC_DIR, safeRelative);
        if (!filePath.startsWith(PUBLIC_DIR)) {
            response.writeHead(403, { 'Content-Type': 'text/plain; charset=utf-8' });
            response.end('Forbidden');
            return true;
        }
        sendFile(request, response, filePath);
        return true;
    }
    return false;
}

// Checks run in this exact order; each group answers or passes the request on.
function route(request, response) {
    const url = new URL(request.url, 'http://localhost');
    if (require('./PlayerAutopilotRoutes')(request, response, url, { readJsonBody, sendJson, loopbackRequest })) return;
    if (redirectObserverRoot(response, url)) return;
    if (serveWorldReads(request, response, url)) return;
    if (handleTeleportControl(request, response, url)) return;
    if (serveMarketReads(request, response, url)) return;
    if (serveKnowledgeReads(response, url)) return;
    if (serveChangesAndClanReads(request, response, url)) return;
    if (handleClanOrderRoutes(request, response, url)) return;
    if (handleClanCrest(request, response, url)) return;
    if (serveDetailReads(request, response, url)) return;
    if (serveStatic(request, response, url)) return;

    response.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' });
    response.end('Not found');
}

const WorldObserverServer = {
    server: null,
    route,
    compactPlayer,
    compactPlayerDetail,
    compactHotBot,
    compactStateBot,
    compactColdDetail,
    compactHotDetail,
    compactClanGoal,
    compactClanStrategy,
    compactClanCraftPlan,
    compactClanOverview,
    compactClanMember,
    compactClanOrder,
    compactActorClan,
    browserClanCrestData,
    decodeClanCrestPixels,
    updatePlayerManagedClanCrest,
    deletePlayerManagedClanCrest,
    clanCrest,
    clanSnapshot,
    clanWarSnapshot,
    clanDetail,
    clanOrderItems,
    createPlayerManagedClanOrder,
    transitionPlayerManagedClanOrder,
    compactItem,
    itemIconFilePath,
    knowledgeBaseService,
    classCatalog,
    actorDetail,
    loopbackRequest,
    teleportPlayerToRaid,
    raidBossCatalog,
    raidBossSnapshot,
    equipmentValue,
    itemIconCatalogStatus() {
        const catalog = loadItemIconCatalog();
        return {
            available: catalog.available,
            itemCount: catalog.itemCount,
            error: catalog.error || null
        };
    },
    snapshotJson,
    sendSnapshotJson,
    sendFile,
    worldBootstrap,
    worldChanges,
    worldStatus,
    marketSnapshot,
    marketHistorySnapshot,
    actorCollection,
    observerCacheTtl,
    snapshotCacheStats() {
        if (!(invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true)) return { enabled: false };
        return {
            generatedAt: snapshotCache.generatedAt,
            etag: snapshotCache.etag,
            revision: snapshotCache.revision,
            bytes: snapshotCache.bytes,
            builds: snapshotCache.builds,
            hits: snapshotCache.hits,
            hasValue: !!snapshotCache.json,
            inFlight: !!snapshotCache.inFlight
        };
    },

    init() {
        if (!isEnabled() || this.server) return;

        const config = options.default.WorldObserver || {};
        const hostname = config.hostname || '127.0.0.1';
        const port = Number(config.port || 8088);

        this.server = http.createServer(route);
        this.server.listen(port, hostname, () => {
            utils.infoSuccess('Observer', 'world observer ready at http://%s:%d/observer/', hostname, port);
            ClanCrestGeneration.warmup();
        });

        this.server.on('error', (err) => {
            utils.infoWarn('Observer', 'world observer failed: %s', err.message);
        });
    },

    stopCrestGeneration: ClanCrestGeneration.stop
};

module.exports = WorldObserverServer;
