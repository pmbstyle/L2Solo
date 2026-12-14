const { isDeepStrictEqual } = require('node:util');
const StarterItemCatalog = invoke('GameServer/Knowledge/StarterItemCatalog');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const ProgressionCap = invoke('GameServer/Progression/ProgressionCap');
const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const SpotProfiles = invoke('GameServer/Bot/Population/SpotProfiles');
const LevelingRoutes = invoke('GameServer/Bot/AI/LevelingRoutes');
const ShotStock = invoke('GameServer/Inventory/ShotStock');
const BotClassProgression = invoke('GameServer/Bot/BotClassProgression');
const CraftShopService = invoke('GameServer/Bot/Economy/CraftShopService');
const SeedPlanner = invoke('GameServer/Bot/Population/PopulationSeedPlanner');
const BotNameGenerator = invoke('GameServer/Bot/Population/BotNameGenerator');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const BotPersona = invoke('GameServer/Bot/AI/BotPersona');
const Intake = require('./PopulationIntakePolicy');
const ClassProgression = invoke('GameServer/ClassProgression');
const eventLoopYield = require('../../EventLoopTurn');
const NativeAddon = require('../../../NativeAddon');

const loadNative = typeof NativeAddon?.createRequiredLoader === 'function'
    ? NativeAddon.createRequiredLoader([
        'coldResSgSexForIndex',
        'coldResSgRegionPool',
        'coldResSgBaseForIndex',
        'coldResSgProfileForIndex',
        'coldResSgBuildCharCreate',
        'coldResSgSelectTargetSpotIndex',
        'coldResSgPlanNameMigrations',
        'coldResSgPlanAppearanceMigrations',
        'coldResSgEvalCraftServiceRefresh',
        'coldResSgComputeStateFields',
        'coldResSgPreparePopulationBatch'
    ])
    : null;
const addon = () => {
    if (!loadNative) throw new Error('NativeAddon.createRequiredLoader is required');
    return loadNative();
};

const NAME_GENERATOR_VERSION = 3;
const APPEARANCE_VERSION = 2;
const CRAFT_SERVICE_PROFILE = { race: 4, classId: CraftShopService.STATION_CRAFTER.classId, role: 'crafter', serviceCrafter: true };
const CRAFT_SERVICE_COUNT = CraftShopService.CraftStations.length;
const CRAFT_SERVICE_INDEX_BASE = 10000;
const TRADER_PROFILE = { race: 4, classId: 53, role: 'trader' };
const TRADER_LEVEL = 19;
const TRADER_INDEX_BASE = 11000;

const numOrNaN = (value) => (value === undefined ? Number.NaN : Number(value));
const expForLevel = (level) => Number((DataCache.experience || [])[Math.max(0, Number(level || 1) - 1)] || 0);
const classInfo = (classId) => ClassProgression.firstClassRow(DataCache.classTemplates, classId, 'strict') || null;
const nameFor = (index, base = null) => BotNameGenerator.nameFor(index, base);
const sexForIndex = (index) => addon().coldResSgSexForIndex(`${index}:sex`);

function baseForIndex(index, starterRegion = null, intake = null) {
    const region = starterRegion == null ? undefined : String(starterRegion);
    if (!intake) {
        return addon().coldResSgBaseForIndex(numOrNaN(index), `${index}:sex`, region) || { sex: sexForIndex(index) };
    }
    const pool = addon().coldResSgRegionPool(region);
    return { ...Intake.choose(pool, index, intake), sex: sexForIndex(index) };
}

function profileForIndex(index, base = baseForIndex(index), seedProfile = null) {
    const serviceCrafter = Boolean(base?.serviceCrafter);
    const stationLevel = serviceCrafter ? Number(CraftShopService.stationCrafter().level) : 0;
    const seedLevel = !serviceCrafter && seedProfile?.level ? (Number(seedProfile.level) || 1) : undefined;
    const seedBand = !serviceCrafter && seedProfile?.band ? String(seedProfile.band) : undefined;
    const maxCap = seedLevel !== undefined ? Number(ProgressionCap.effectiveLevelCap()) : 0;
    return addon().coldResSgProfileForIndex(numOrNaN(index), serviceCrafter, stationLevel, seedLevel, seedBand, maxCap);
}

function charCreateFor(template, level, loc, index, sex, needLoc = true) {
    const base = template?.vitals || {};
    const m = addon().coldResSgBuildCharCreate(
        numOrNaN(index), Number(base.maxHp || 100), Number(base.maxMp || 50),
        Number(level || 1), Number(loc?.locX || 0), Number(loc?.locY || 0), 900
    );
    return {
        appearance: { sex, face: m.face, hair: m.hair, hairColor: m.hairColor },
        vitals: { hp: m.hp, maxHp: m.maxHp, mp: m.mp, maxMp: m.maxMp },
        loc: needLoc ? { locX: m.locX, locY: m.locY, locZ: GeodataEngine.getHeight(m.locX, m.locY, Number(loc?.locZ || 0)) } : null
    };
}

function targetSpot(level, index, base = {}) {
    const state = {
        level,
        levelBand: `${Math.max(1, level - 2)}-${level + 2}`,
        stats: { role: base.role || 'dps', classId: base.classId || null, generatedIndex: index, starterRegion: base.starterRegion || null }
    };
    const allSpots = SpotProfiles.ensure();
    const profiles = SpotProfiles.spotsNearLevel(allSpots, level);
    const guided = LevelingRoutes.rankedSpots(profiles, state, { mode: 'solo' });
    const choice = addon().coldResSgSelectTargetSpotIndex(
        numOrNaN(index), Number(level),
        guided.map((c) => Number(c.score)),
        guided.map((c) => Number(c.localityPenalty)),
        guided.length ? [] : profiles.map((p) => Number(p.avgLevel)),
        guided.length ? [] : profiles.map((p) => Number(p.density))
    );
    if (choice.index < 0) return allSpots[0] || null;
    return (choice.fromGuided ? guided[choice.index].spot : profiles[choice.index]) || allSpots[0] || null;
}

function uniqueNameFor(index, attempt = 0, characterId = null, base = null) {
    if (attempt >= 150) return Promise.reject(new Error(`Unable to allocate a unique generated name for index ${index}`));
    const probeIndex = Math.max(0, Number(index) || 0) + (attempt * 37);
    const candidate = nameFor(probeIndex, base);
    return Database.fetchCharacterName(candidate).then((rows) => {
        if (!rows[0] || Number(rows[0].id) === Number(characterId)) return candidate;
        return uniqueNameFor(index, attempt + 1, characterId, base);
    });
}

function migratePopulationNames(states = []) {
    const plans = addon().coldResSgPlanNameMigrations(
        states.map((state, stateIdx) => {
            const st = state?.stats || {};
            return {
                stateIdx,
                characterId: numOrNaN(state?.characterId),
                accountName: String(state?.accountName || ''),
                nameGeneratorVersion: numOrNaN(state?.nameGeneratorVersion),
                generatedCold: Boolean(st.generatedCold),
                generatedIndex: numOrNaN(st.generatedIndex),
                hasGeneratedIndex: st.generatedIndex !== undefined && st.generatedIndex !== null,
                classId: numOrNaN(st.classId),
                storedRace: numOrNaN(st.race),
                statsServiceCrafter: Boolean(st.serviceCrafter),
                hasCraftStationId: Boolean(st.craftStationId),
                activity: state?.activity != null ? String(state.activity) : undefined,
                role: st.role != null ? String(st.role) : undefined
            };
        }),
        CRAFT_SERVICE_COUNT,
        CraftShopService.STATION_CRAFTER.classId
    );
    return plans.reduce((chain, plan) => chain.then(() => {
        const stats = states[plan.stateIdx].stats || {};
        const base = {
            ...stats,
            classId: plan.base.classId,
            race: plan.base.race ?? null,
            role: plan.base.serviceCrafter ? 'crafter' : stats.role,
            serviceCrafter: plan.base.serviceCrafter
        };
        return uniqueNameFor(plan.index, 0, plan.characterId, base)
            .then((name) => LifeState.acceptNameMetadata(plan.characterId, name, NAME_GENERATOR_VERSION));
    }), Promise.resolve()).then(() => plans.length);
}

function migratePopulationAppearances(states = []) {
    const plans = addon().coldResSgPlanAppearanceMigrations(states.map((state) => ({
        characterId: numOrNaN(state?.characterId),
        appearanceVersion: numOrNaN(state?.appearanceVersion),
        generatedCold: Boolean(state?.stats?.generatedCold),
        generatedIndex: numOrNaN(state?.stats?.generatedIndex),
        sexSeedStr: `${state?.stats?.generatedIndex}:sex`
    })));
    return cooperativeEach(plans, (plan) => LifeState.acceptAppearanceMetadata(plan.characterId, plan.sex, APPEARANCE_VERSION)
        .then((result) => { if (!result) throw new Error('generated appearance migration failed'); }))
        .then(() => plans.length);
}

function awardBaseGear(characterId, classId) {
    const rows = StarterItemCatalog.starterRows(DataCache.newbieItems, classId, DataCache.items);
    return Database.fetchItems(characterId, 'seeder_base_gear').then((existing) => {
        const existingIds = new Set((existing || []).map((item) => Number(item.selfId)));
        return Promise.all(rows.filter((row) => !existingIds.has(Number(row.selfId)))
            .map((row) => Database.setItem(characterId, row)));
    });
}

function awardBaseSkills(characterId, classId) {
    const skillTree = ClassProgression.firstClassRow(DataCache.skillTree, classId, 'strict');
    const levelOne = (skillTree?.skills || []).filter((skill) => skill.levels.find((level) => level.pLevel === 1));
    return Database.fetchSkills(characterId).then((existing) => {
        const existingIds = new Set((existing || []).map((skill) => Number(skill.selfId)));
        return Promise.all(levelOne.filter((skill) => !existingIds.has(Number(skill.selfId))).map((skill) => {
            const details = ItemTemplateIndex.findStrictRequired(DataCache.skills, skill.selfId);
            if (!details) return Promise.resolve(null);
            const owned = { ...skill, levels: skill.levels.filter((level) => level.pLevel === 1) };
            return Database.setSkill({ ...details, ...owned, passive: details.passive ?? owned.passive ?? false, level: 1 }, characterId);
        }));
    });
}

function awardProfileSkills(characterId, classId, level) {
    const targetLevel = Math.max(1, Number(level) || 1);
    return targetLevel <= 1 ? Promise.resolve() : BotClassProgression.reconcile({ characterId, classId, level: targetLevel });
}

function ensureAdena(characterId, amount) {
    return Database.fetchItems(characterId, 'seeder_adena').then((existing) => {
        if ((existing || []).some((item) => Number(item.selfId) === 57)) return null;
        return Database.setItem(characterId, { selfId: 57, name: 'Adena', amount });
    });
}

function ensureBaseLoadout(characterId, classId, adena, level = 1, starterShots = true) {
    return awardBaseGear(characterId, classId)
        .then(() => awardBaseSkills(characterId, classId))
        .then(() => awardProfileSkills(characterId, classId, level))
        .then((progression) => {
            const resolvedClassId = Number(progression?.classId || classId);
            return ensureAdena(characterId, adena)
                .then(() => starterShots ? ShotStock.ensureStarterStock(characterId, resolvedClassId) : null)
                .then(() => ({ classId: resolvedClassId }));
        });
}

function ensureAccount(username) {
    return Database.fetchUserPassword(username).then((rows) => rows[0] ? false : Database.createAccount(username, 'botpass').then(() => true));
}

function ensureCharacter(username, index, base = baseForIndex(index), seedProfile = null) {
    return Database.fetchCharacters(username).then((characters) => {
        if (characters[0]) {
            const character = characters[0];
            const profile = profileForIndex(index, base, seedProfile);
            const level = base.serviceCrafter ? profile.level : ProgressionCap.clampLevel(character.level || profile.level);
            const exp = ProgressionCap.clampTotalExperience(character.exp || expForLevel(level));
            const lowered = !base.serviceCrafter && Number(character.level) > level;
            const adena = Number(character.adena || Math.round(level * 85));
            const classId = base.serviceCrafter ? base.classId : character.classId;
            const classChanged = Number(character.classId) !== Number(classId);
            const classReady = classChanged || lowered
                ? Database.deleteSkills(character.id).then(() => Database.updateCharacterClassId(character.id, classId))
                : Promise.resolve();
            const levelReady = base.serviceCrafter
                ? classReady.then(() => Database.updateCharacterExperience(character.id, level, expForLevel(level), Math.round(level * level * 3)))
                : level !== Number(character.level) || exp !== Number(character.exp)
                    ? classReady.then(() => Database.updateCharacterExperience(character.id, level, exp, Number(character.sp || 0)))
                    : classReady;
            return levelReady
                .then(() => ensureBaseLoadout(character.id, classId, adena, level, false))
                .then(() => Database.fetchCharacters(username))
                .then((reconciledCharacters) => {
                    const reconciled = reconciledCharacters[0] || character;
                    return {
                        character: base.serviceCrafter
                            ? { ...reconciled, classId, level, adena, exp: expForLevel(level), sp: Math.round(level * level * 3) }
                            : { ...reconciled, adena },
                        created: false,
                        base
                    };
                });
        }

        const template = classInfo(base.classId);
        const levelProfile = profileForIndex(index, base, seedProfile);
        const level = levelProfile.level;
        const spot = seedProfile?.spot || targetSpot(level, index, base);
        const created = charCreateFor(template, level, spot?.center || { locX: 0, locY: 0, locZ: 0 }, index, base.sex);
        return uniqueNameFor(index, 0, null, base).then((name) => {
            const charData = { name, race: base.race, classId: base.classId, ...created.appearance, ...created.vitals, ...created.loc };
            return Database.createCharacter(username, charData).then((packet) => {
                const character = {
                    id: Number(packet.insertId), username, ...charData, level,
                    exp: expForLevel(level), sp: Math.round(level * level * 3), adena: Math.round(level * 85)
                };
                return Database.updateCharacterExperience(character.id, level, character.exp, character.sp)
                    .then(() => ensureBaseLoadout(character.id, base.classId, character.adena, level))
                    .then(() => Database.fetchCharacters(username))
                    .then((reconciledCharacters) => ({
                        character: reconciledCharacters[0] || character, created: true, base, spot, levelProfile,
                        vitals: created.vitals, loc: created.loc
                    }));
            });
        });
    });
}

function stateFor(character, index, seedMeta = {}) {
    const base = seedMeta.base || baseForIndex(index);
    const classId = Number(character.classId || base.classId);
    const levelProfile = seedMeta.levelProfile || profileForIndex(index, base, seedMeta.seedProfile);
    const level = ProgressionCap.clampLevel(character.level || levelProfile.level);
    const spot = base.serviceCrafter ? null : seedMeta.spot || targetSpot(level, index, { ...base, classId });
    const created = (!seedMeta.loc || !seedMeta.vitals)
        ? charCreateFor(!seedMeta.vitals ? classInfo(base.classId) : null, level, spot?.center || { locX: character.locX, locY: character.locY, locZ: character.locZ }, index, base.sex, !seedMeta.loc)
        : null;
    const loc = seedMeta.loc || created.loc;
    const vitals = seedMeta.vitals || created.vitals;
    const now = Date.now();
    const derived = addon().coldResSgComputeStateFields(
        numOrNaN(index), level, Number(character.sp || 0), Number(character.adena || 0), Boolean(base.serviceCrafter), now
    );

    const initial = {
        characterId: Number(character.id),
        accountName: character.username || derived.accountName,
        name: character.name || nameFor(index, base),
        nameGeneratorVersion: NAME_GENERATOR_VERSION,
        appearanceVersion: APPEARANCE_VERSION,
        level,
        exp: ProgressionCap.clampTotalExperience(Number(character.exp || expForLevel(level))),
        sp: derived.sp,
        adena: derived.adena,
        phase: 'cold',
        activity: derived.activity,
        homeRegion: 'Wandering',
        currentRegion: derived.currentRegion,
        spotId: spot?.id || null,
        loc,
        vitals,
        levelBand: derived.levelBand,
        timing: { activityStartedAt: now, nextResolveAt: derived.nextResolveAt, lastResolvedAt: null, lastHotAt: null },
        party: { partyId: null, role: base.role, leaderId: null },
        stats: {
            role: base.role, classId, race: Number(base.race), route: spot?.route || null,
            classProgressionLevel: level, classProgressionClassId: classId, generatedCold: true, generatedIndex: index,
            levelBand: levelProfile.band, populationWave: seedMeta.populationWave || null, starterRegion: seedMeta.starterRegion || null
        },
        inventory: { 57: { selfId: 57, name: 'Adena', amount: derived.adena } }
    };
    if (!base.serviceCrafter) return initial;

    const craftShop = CraftShopService.profileFor(initial);
    return {
        ...initial,
        loc: { ...craftShop.loc },
        stats: { ...initial.stats, craftStationId: craftShop.stationId, craftShop }
    };
}

function hydrateColdCombatProfile(state) {
    return LifeState.refreshInventory(state, { equip: true })
        .then((refreshed) => Database.fetchSkills(refreshed.characterId).then((skills) => ({
            ...refreshed,
            stats: { ...(refreshed.stats || {}), coldCombat: ColdCombatProfile.legacySnapshot(refreshed, skills) }
        })));
}

function craftServiceSeedState(existingState, seedState) {
    if (!existingState) return { state: seedState, shouldSeedState: true };
    return {
        state: {
            ...existingState,
            level: seedState.level, exp: seedState.exp, sp: seedState.sp,
            activity: 'crafting', currentRegion: 'Giran',
            stats: { ...(existingState.stats || {}), ...(seedState.stats || {}) }
        },
        shouldSeedState: !existingState.stats?.craftShop
    };
}

function cooperativeEach(items, worker, options = {}) {
    const values = Array.isArray(items) ? items : [];
    const clock = typeof options.now === 'function' ? options.now : Date.now;
    const yieldNow = typeof options.yield === 'function' ? options.yield : eventLoopYield;
    const sliceMs = Math.max(1, Number(options.sliceMs ?? Config.schedulerSliceMs) || 12);
    let sliceStartedAt = clock();
    return values.reduce((chain, value, index) => chain.then(async () => {
        if (index > 0 && clock() - sliceStartedAt >= sliceMs) {
            await yieldNow();
            sliceStartedAt = clock();
        }
        return worker(value, index);
    }), Promise.resolve());
}

const GeneratedColdSeeder = {
    running: false,
    nextPopulationIndex: Date.now(),

    awardBaseGear,
    awardProfileSkills,
    craftServiceSeedState,
    baseForIndex,
    sexForIndex,
    migratePopulationAppearances,
    migratePopulationNames,
    APPEARANCE_VERSION,
    nameFor,
    cooperativeEach,

    ensureCraftServices() {
        if (require('../Economy/ProductionPolicy').buyersDisabled()) return Promise.resolve({ created: 0, seeded: 0 });
        let created = 0;
        let seeded = 0;
        const slots = Array.from({ length: CRAFT_SERVICE_COUNT }, (_, slot) => slot);
        return cooperativeEach(slots, (slot) => {
            const index = CRAFT_SERVICE_INDEX_BASE + slot;
            const username = `bot_craft_${String(slot + 1).padStart(2, '0')}`;
            const base = { ...CRAFT_SERVICE_PROFILE, sex: sexForIndex(index) };
            return ensureAccount(username)
                .then(() => ensureCharacter(username, index, base))
                .then((result) => LifeState.findByCharacterId(result.character.id).then((existingState) => {
                    const seedState = stateFor(result.character, index, { ...result, base });
                    const { state } = craftServiceSeedState(existingState, seedState);
                    const craftShop = CraftShopService.profileFor({
                        ...state,
                        stats: { ...(state.stats || {}), craftStationId: CraftShopService.stationForSlot(slot).id }
                    });
                    const refresh = addon().coldResSgEvalCraftServiceRefresh({
                        hasExisting: Boolean(existingState),
                        hasExistingCraftShop: Boolean(existingState?.stats?.craftShop),
                        existingCraftStationId: existingState?.stats?.craftStationId != null ? String(existingState.stats.craftStationId) : undefined,
                        existingShopStationId: existingState?.stats?.craftShop?.stationId != null ? String(existingState.stats.craftShop.stationId) : undefined,
                        shopStationId: String(craftShop.stationId),
                        existingShopX: numOrNaN(existingState?.stats?.craftShop?.loc?.locX),
                        existingShopY: numOrNaN(existingState?.stats?.craftShop?.loc?.locY),
                        existingShopZ: numOrNaN(existingState?.stats?.craftShop?.loc?.locZ),
                        shopX: numOrNaN(craftShop.loc?.locX),
                        shopY: numOrNaN(craftShop.loc?.locY),
                        shopZ: numOrNaN(craftShop.loc?.locZ),
                        existingRecipes: (existingState?.stats?.craftShop?.entries || []).map((e) => numOrNaN(e?.recipeId)),
                        shopRecipes: (craftShop.entries || []).map((e) => numOrNaN(e?.recipeId)),
                        existingPhase: existingState?.phase != null ? String(existingState.phase) : undefined,
                        existingX: numOrNaN(existingState?.loc?.locX),
                        existingY: numOrNaN(existingState?.loc?.locY),
                        existingZ: numOrNaN(existingState?.loc?.locZ),
                        existingLevel: numOrNaN(existingState?.level),
                        stateLevel: Number(state.level),
                        existingClassId: numOrNaN(existingState?.stats?.classId),
                        stateClassId: Number(state.stats?.classId || 0),
                        existingActivity: existingState?.activity != null ? String(existingState.activity) : undefined,
                        existingRegion: existingState?.currentRegion != null ? String(existingState.currentRegion) : undefined
                    });
                    const { shouldSeedState, needsStationRefresh, needsServiceProfile } = refresh;
                    return CraftShopService.ensureRecipes(state.characterId, craftShop)
                        .then(() => {
                            if (existingState && existingState.phase !== 'cold') return existingState;
                            return Database.fetchItems(state.characterId, 'generated_craft_service').then((items) => {
                                if (!existingState) {
                                    const held = LifeState.inventoryStateFromItems(state, items);
                                    return LifeState.upsertState({
                                        ...held,
                                        loc: { ...craftShop.loc },
                                        stats: { ...(held.stats || {}), craftStationId: craftShop.stationId, craftShop }
                                    }, 'generated_craft_service');
                                }
                                const held = LifeState.inventoryStateFromItems(existingState, items);
                                const needsBagRefresh = !isDeepStrictEqual(
                                    LifeState.normalizeInventoryStackability(held.inventory),
                                    LifeState.normalizeInventoryStackability(existingState.inventory))
                                    || held.adena !== existingState.adena;
                                if (!(shouldSeedState || needsStationRefresh || needsServiceProfile || needsBagRefresh)) return existingState;
                                const profile = shouldSeedState || needsServiceProfile;
                                return LifeState.writeHeldFields(existingState, {
                                    stats: {
                                        ...(profile ? seedState.stats : {}),
                                        ...(needsStationRefresh ? { craftStationId: craftShop.stationId, craftShop } : {}),
                                        ...(needsBagRefresh ? { equipment: held.stats.equipment } : {})
                                    },
                                    columns: {
                                        ...(profile ? { level: state.level, exp: state.exp, sp: state.sp,
                                            activity: state.activity, currentRegion: state.currentRegion } : {}),
                                        ...(needsStationRefresh ? { locX: craftShop.loc.locX, locY: craftShop.loc.locY,
                                            locZ: craftShop.loc.locZ } : {}),
                                        ...(needsBagRefresh ? { adena: held.adena } : {})
                                    },
                                    inventory: needsBagRefresh ? held.inventory : null
                                }, 'generated_craft_service').then((saved) => (saved && needsStationRefresh
                                    ? Database.updateCharacterLocation(saved.characterId, craftShop.loc).then(() => saved)
                                    : saved));
                            });
                        })
                        .then((saved) => (saved?.phase === 'cold' && LifeState.cachedState(saved.characterId)
                            ? invoke('GameServer/Bot/Economy/CraftWorkshopService').publishListing(LifeState.cachedState(saved.characterId))
                                .then(() => saved)
                            : saved))
                        .then((saved) => {
                            if (saved && result.created) created += 1;
                            if (saved && shouldSeedState) seeded += 1;
                            return saved;
                        });
                }));
        }).then(() => this.ensureStationTraders()).then((traders) => ({
            created: created + traders.created, seeded: seeded + traders.seeded }));
    },

    ensureStationTraders() {
        const SupplierRoles = invoke('GameServer/Bot/Economy/SupplierRoles');
        const ListingService = invoke('GameServer/Bot/Economy/ColdMarketListingService');
        let created = 0;
        let seeded = 0;
        return cooperativeEach(SupplierRoles.SEATS, ({ slot, town }) => {
            const index = TRADER_INDEX_BASE + slot;
            const username = `bot_trade_${String(slot + 1).padStart(2, '0')}`;
            const base = { ...TRADER_PROFILE, sex: sexForIndex(index) };
            const center = ListingService.townCenter(town);
            const seedProfile = { level: TRADER_LEVEL, band: 'station_trader', spot: { id: null, center } };
            return ensureAccount(username)
                .then(() => ensureCharacter(username, index, base, seedProfile))
                .then((result) => LifeState.findByCharacterId(result.character.id).then((existing) => {
                    if (existing) return existing;
                    const initial = stateFor(result.character, index, { ...result, base, seedProfile });
                    return LifeState.upsertState({
                        ...initial,
                        activity: 'merchant', homeRegion: town, currentRegion: town, loc: { ...center },
                        timing: { ...initial.timing, nextResolveAt: null },
                        stats: { ...initial.stats, generatedCold: false, stationTrader: { slot, town },
                            shopTown: { town, at: Date.now() } }
                    }, 'generated_station_trader').then(async (saved) => {
                        if (saved && result.created) created += 1;
                        if (!saved) return saved;
                        seeded += 1;
                        await invoke('GameServer/Bot/AI/DecisionEvents').raiseFar(saved.characterId,
                            [{ name: 'arrived_town' }], 'station_trader_seated');
                        return saved;
                    });
                }));
        }).then(() => ({ created, seeded }));
    },

    seedPopulation() {
        const limit = Math.max(0, Number(Config.maxPlayingPopulation || 0));
        if (!limit || this.running) return Promise.resolve({ created: 0, seeded: 0, total: 0, limit });

        this.running = true;
        return Promise.resolve()
            .then(() => migratePopulationNames(LifeState.populationSeedStates()))
            .then(() => migratePopulationAppearances(LifeState.everyState()))
            .then(() => {
                const states = LifeState.populationSeedStates();
                const plan = SeedPlanner.plan(SpotProfiles.ensure(), states, limit, Config.starterBotsPerRace);
                const batch = plan.missing.slice(0, SeedPlanner.seedBatchSize(plan, Config.generatedColdBatchSize));
                const classCounts = Intake.classCounts(states, ClassProgression);
                const prepared = addon().coldResSgPreparePopulationBatch(
                    batch.map((spot) => ({ starterRegion: String(spot.starterRegion || ''), minLevel: Number(spot.minLevel || 1) })),
                    Object.entries(classCounts).map(([classId, count]) => ({ classId: Number(classId), count: Number(count || 0) })),
                    Object.entries(plan.regionalTargets || {}).map(([region, target]) => ({ region, target: Number(target || 0) })),
                    Number(plan.wave || 0),
                    this.nextPopulationIndex
                );
                this.nextPopulationIndex += batch.length;
                let created = 0;
                let seeded = 0;
                return cooperativeEach(batch, (spot, i) => {
                    const prep = prepared[i];
                    const base = baseForIndex(prep.index, spot.starterRegion, {
                        typeCounts: BotPersona.typeCounts(), classCounts, total: plan.targetPopulation, classTotal: prep.classTotal
                    });
                    const seedProfile = { spot, level: prep.level, band: prep.band };
                    return ensureAccount(prep.username)
                        .then(() => ensureCharacter(prep.username, prep.index, base, seedProfile))
                        .then((result) => {
                            const state = stateFor(result.character, prep.index, {
                                ...result, seedProfile, populationWave: plan.wave, starterRegion: spot.starterRegion,
                                spot, loc: result.loc || charCreateFor(null, prep.level, spot.center, prep.index, base.sex).loc
                            });
                            return hydrateColdCombatProfile(state)
                                .then((profiledState) => BotPersona.ensure(profiledState, { archetype: base.archetype }).then(() => profiledState))
                                .then((profiledState) => LifeState.upsertState(profiledState, 'population_wave_seed'))
                                .then((saved) => {
                                    if (saved && result.created) created += 1;
                                    if (saved) {
                                        seeded += 1;
                                        classCounts[base.classId] = Number(classCounts[base.classId] || 0) + 1;
                                    }
                                    return saved;
                                });
                        });
                }).then(() => this.ensureCraftServices()).then((services) => ({
                    created: created + services.created,
                    seeded,
                    total: plan.population + seeded,
                    limit,
                    targetPopulation: plan.targetPopulation,
                    averageLevel: plan.averageLevel,
                    wave: plan.wave,
                    eligible: plan.eligible.length,
                    remaining: Math.max(0, plan.missing.length - seeded)
                }));
            }).catch((err) => {
                utils.infoWarn('BotSeed', 'generated cold seed failed: %s', err.message);
                return { created: 0, seeded: 0, total: 0, limit, error: err.message };
            }).finally(() => {
                this.running = false;
            });
    },

    seedToTarget() {
        return this.seedPopulation();
    }
};

module.exports = GeneratedColdSeeder;
