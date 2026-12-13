'use strict';
// Worker-safe optional native Rust adapter for `GearAcquisitionPlanner` (Wave 4).
// Composes `NativePlannerCatalog` (`crates/l2-planner-core` + `l2-planner-verified`)
// directly with `BotTargetMatchupNative`'s `NativeNpcCatalog`, `NativeSpotCatalog`,
// and `NativeMatchupProfileSet` inside Rust with zero per-spot FFI hops.
//
// Zero edits to `GearAcquisitionPlanner.js` (preserves `TableFingerprint.js`).
// Pure-JS fallback is always intact and selectable via `L2NODE_DISABLE_NATIVE=1`.

const fs = require('node:fs');
const path = require('node:path');
const BotTargetMatchupNative = require('./BotTargetMatchupNative');

const ADDON_BASE_DIR = path.resolve(__dirname, '../../../../crates/l2-napi');
const ADDON_CANDIDATES = [
    path.join(ADDON_BASE_DIR, `l2_napi.${process.platform}-${process.arch}.node`),
    path.join(ADDON_BASE_DIR, 'l2_napi.node')
];
const EXPECTED_ABI = 6;
const ROUTE_META = Symbol('gear_planner_route_meta');
const SOURCE_FACT_STEP = 64;
const RAID_MIN_ROSTER_LABOR = 6;
const SPECIES_SPOT_SHIFT = 2 ** 20;
const SUPPORT_ROLES = new Set(['healer', 'buffer', 'support']);
const ARMOR_SLOTS = new Set([6, 8, 9, 10, 11, 12, 15]);
const DANGEROUS_SOLO_TAGS = new Set(['catacomb', 'party_required']);
const DANGEROUS_NAME_RE = /\b(catacomb|necropolis|cruma(?: tower)?|tower of insolence|antharas(?:'s|')? lair|lair of antharas)\b/i;
const DEEP_PARTY_NAME_RE = /\b(catacomb|necropolis|tower of insolence|antharas(?:'s|')? lair|lair of antharas)\b/i;
const CRUMA_RE = /\bcruma(?: tower)?\b/i;
const TOI_RE = /\btower of insolence\b/i;
const LOA_RE = /\b(?:antharas(?:'s|')? lair|lair of antharas)\b/i;

let addon = undefined;
let envLocked = false;
let envDisabled = false;

function loadAddon() {
    if (addon !== undefined) return addon;
    for (let i = 0; i < ADDON_CANDIDATES.length; i++) {
        if (!fs.existsSync(ADDON_CANDIDATES[i])) continue;
        try {
            const mod = require(ADDON_CANDIDATES[i]);
            if (typeof mod?.nativeAbiVersion === 'function'
                && mod.nativeAbiVersion() === EXPECTED_ABI
                && typeof mod.NativePlannerCatalog === 'function') {
                addon = mod;
                return addon;
            }
        } catch {
            // Try next platform binary path; fall back cleanly to pure JS if absent.
        }
    }
    addon = null;
    return addon;
}

function isEnabled() {
    if (envLocked ? envDisabled : process.env.L2NODE_DISABLE_NATIVE === '1') return false;
    return loadAddon() !== null;
}

let modCache = null;
function mods() {
    if (modCache) return modCache;
    modCache = {
        DataCache: invoke('GameServer/DataCache'),
        ProgressionRates: invoke('GameServer/ProgressionRates'),
        BotTargetMatchup: invoke('GameServer/Bot/AI/BotTargetMatchup'),
        LevelingRoutes: invoke('GameServer/Bot/AI/LevelingRoutes'),
        SpotRiskPolicy: invoke('GameServer/Bot/Population/SpotRiskPolicy'),
        SpotEconomics: invoke('GameServer/Bot/Economy/SpotEconomics'),
        EquipmentIncomeRoute: invoke('GameServer/Bot/Economy/EquipmentIncomeRoute'),
        BotHuntingGroundPolicy: invoke('GameServer/Bot/AI/BotHuntingGroundPolicy'),
        ColdCombatProfile: invoke('GameServer/Bot/Population/ColdCombatProfile'),
        ColdKillRewards: invoke('GameServer/Bot/Population/ColdKillRewards'),
        GearGradeRule: invoke('GameServer/Bot/AI/GearGradeRule'),
        Diagnostics: invoke('GameServer/Bot/Economy/EconomyDiagnostics'),
        EconomicTrip: invoke('GameServer/Bot/Economy/EconomicTrip'),
        PersonalGearProgression: invoke('GameServer/Bot/AI/PersonalGearProgression'),
        ItemTemplateIndex: require('../../Item/ItemTemplateIndex'),
        ClanConfig: require('../../Clan/ClanSimulationConfig'),
        SevenSignsGround: require('../../Events/SevenSigns/Ground')
    };
    return modCache;
}

// Per-worker data-owning catalog mirror (spots + NPC rewards + lazy per-item sources).
let synced = null;
const spotTowns = new WeakMap();

// Reusable scratch buffers for zero-alloc FFI calls (guarded by `evalBusy`).
let evalBusy = false;
const wishParamsF64 = new Float64Array(7);
const wishParamsI32 = new Int32Array(4);
const wishArmorU8 = new Uint8Array(6);
const wishOutStats = new Int32Array(4);
let wishOutOrdinals = new Int32Array(1024);
let wishOutYields = new Float64Array(1024);
let exclBitsBuf = new Uint8Array(256);

const bestParamsF64 = new Float64Array(12);
const bestParamsI32 = new Int32Array(3);
const bestOutI32 = new Int32Array(2);
const bestOutF64 = new Float64Array(3);
const EMPTY_U8 = new Uint8Array(0);
const EMPTY_F64 = new Float64Array(0);
const EMPTY_U32 = new Uint32Array(0);

function resetCatalogState() {
    synced = null;
}

function zoneConfiguredGrade(identity, gradeRank) {
    if (CRUMA_RE.test(identity)) return gradeRank('c');
    if (TOI_RE.test(identity)) return gradeRank('b');
    if (LOA_RE.test(identity)) return gradeRank('a');
    return null;
}

function spotGroundFlags(spot, m) {
    const own = Array.isArray(spot?.tags) && spot.tagsAuthoritative !== true ? spot.tags : null;
    const baseTags = m.LevelingRoutes.tagsForSpot(spot);
    const tags = own?.length ? [...new Set([...baseTags, ...own])] : baseTags;
    const identity = [spot.id, spot.name, spot.area?.id, spot.area?.name].filter(Boolean).join(' ');
    const requiresParty = tags.some(t => DANGEROUS_SOLO_TAGS.has(String(t))) || DANGEROUS_NAME_RE.test(identity);
    const deepParty = tags.includes('catacomb') || tags.includes('deep_party') || DEEP_PARTY_NAME_RE.test(identity);
    const cfg = zoneConfiguredGrade(identity, m.GearGradeRule.rankOf);
    return {
        requiresParty,
        deepParty,
        hasConfiguredGrade: cfg !== null,
        configuredGradeRank: cfg !== null ? cfg : 0
    };
}

function buildSpeciesPairsIndex(spots) {
    const index = new Map();
    for (let at = 0; at < spots.length; at++) {
        const spot = spots[at];
        const ids = spot.npcEntries?.length
            ? spot.npcEntries.map(row => row.selfId)
            : (spot.npcSelfIds || []);
        for (let j = 0; j < ids.length; j++) {
            const key = at * SPECIES_SPOT_SHIFT + Number(ids[j]);
            if (!index.has(key)) index.set(key, index.size);
        }
    }
    return index;
}

function registerRewardIfNeeded(state, npcId, reward) {
    if (state.registeredRewards.has(npcId)) return true;
    if (state.registeredRewards.size >= 65536) return false;
    if (!reward) {
        state.registeredRewards.add(npcId);
        return true;
    }
    const drops = Array.isArray(reward.rewards) ? reward.rewards : [];
    const spoils = Array.isArray(reward.spoils) ? reward.spoils : [];
    const totalGroups = drops.length + spoils.length;
    if (drops.length > 256 || spoils.length > 256) return false;

    let totalItems = 0;
    for (let i = 0; i < drops.length; i++) {
        const len = drops[i]?.items?.length || 0;
        if (len > 512) return false;
        totalItems += len;
    }
    for (let i = 0; i < spoils.length; i++) {
        const len = spoils[i]?.items?.length || 0;
        if (len > 512) return false;
        totalItems += len;
    }

    const gF64 = new Float64Array(totalGroups);
    const gU32 = new Uint32Array(totalGroups * 3);
    const iU32 = new Uint32Array(totalItems);
    const iF64 = new Float64Array(totalItems * 3);

    let gCursor = 0;
    let iCursor = 0;
    const packGroupList = list => {
        for (let g = 0; g < list.length; g++) {
            const grp = list[g] || {};
            const items = Array.isArray(grp.items) ? grp.items : [];
            let hasAdena = false;
            const start = iCursor;
            for (let k = 0; k < items.length; k++) {
                const it = items[k] || {};
                const sid = Number(it.selfId) || 0;
                if (sid === 57) hasAdena = true;
                iU32[iCursor] = sid >= 0 && sid <= 0xFFFFFFFF ? sid : 0;
                iF64[iCursor * 3] = Number(it.chance) || 0;
                iF64[iCursor * 3 + 1] = Number(it.min) || 0;
                iF64[iCursor * 3 + 2] = Number(it.max) || 0;
                iCursor++;
            }
            const flags = (grp.epic === true ? 1 : 0) | (hasAdena ? 2 : 0);
            gF64[gCursor] = Number(grp.overall) || 0;
            gU32[gCursor * 3] = flags;
            gU32[gCursor * 3 + 1] = start;
            gU32[gCursor * 3 + 2] = items.length;
            gCursor++;
        }
    };
    packGroupList(drops);
    packGroupList(spoils);

    state.cat.registerNpcReward(npcId, drops.length, spoils.length, gF64, gU32, iU32, iF64);
    state.registeredRewards.add(npcId);
    return true;
}

function ensureCatalog(Planner, spots, m, requireMatchupHandles) {
    const mod = loadAddon();
    if (!mod || !Array.isArray(spots) || !spots.length || spots.length > 65536) return null;
    const sourceIndex = Planner.sourceIndexFor(spots);
    if (!sourceIndex) return null;

    const matchupBridge = requireMatchupHandles ? BotTargetMatchupNative.getMatchupCatalogState() : null;
    if (requireMatchupHandles && !matchupBridge) return null;

    const rewardsRef = m.DataCache.npcRewards;
    const rewardsLen = Array.isArray(rewardsRef) ? rewardsRef.length : -1;
    const npcsRef = m.DataCache.npcs;
    const npcsLen = Array.isArray(npcsRef) ? npcsRef.length : -1;
    const matchupEpoch = matchupBridge ? matchupBridge.epoch : -1;

    if (synced
        && synced.spotsRef === spots
        && synced.spotsLen === spots.length
        && synced.sourceIndexRef === sourceIndex
        && synced.rewardsRef === rewardsRef
        && synced.rewardsLen === rewardsLen
        && synced.npcsRef === npcsRef
        && synced.npcsLen === npcsLen
        && (!requireMatchupHandles || (synced.hasMatchupHandles && synced.matchupEpoch === matchupEpoch))) {
        return { state: synced, sourceIndex, matchupBridge };
    }

    const cat = new mod.NativePlannerCatalog();
    const spotIndexBySpot = new WeakMap();
    const spotIndexById = new Map();
    const speciesPairs = buildSpeciesPairsIndex(spots);
    const metaF64 = new Float64Array(6);
    const metaI32 = new Int32Array(3);
    const startEpoch = matchupBridge ? matchupBridge.epoch : -1;

    for (let i = 0; i < spots.length; i++) {
        const spot = spots[i];
        if (!spot || typeof spot !== 'object') return null;

        let matchupHandle = -1;
        let spotEntryIdxByNpc = null;
        if (matchupBridge) {
            const hasEntries = Array.isArray(spot.npcEntries) && spot.npcEntries.length > 0;
            if (hasEntries) {
                const spotRec = matchupBridge.ensureSpot(spot);
                if (!spotRec) return null;
                matchupHandle = spotRec.handle;
                spotEntryIdxByNpc = new Map();
                for (let e = 0; e < spot.npcEntries.length; e++) {
                    const sid = Number(spot.npcEntries[e].selfId);
                    if (!spotEntryIdxByNpc.has(sid)) spotEntryIdxByNpc.set(sid, e);
                }
            } else if (Array.isArray(spot.npcSelfIds) && spot.npcSelfIds.length > 0) {
                const spotRec = matchupBridge.ensureSpot(spot);
                if (!spotRec) return null;
                matchupHandle = spotRec.handle;
            }
            if (matchupBridge.epoch !== startEpoch) return null;
        }

        const gFlags = spotGroundFlags(spot, m);
        const lc = spot.levelCounts;
        const lcKeys = lc && typeof lc === 'object' ? Object.keys(lc) : [];
        const hasLevelCounts = lcKeys.length > 0;
        if (lcKeys.length > 256) return null;
        const levelKeysBuf = new Int32Array(lcKeys.length);
        const levelValsBuf = new Float64Array(lcKeys.length);
        for (let k = 0; k < lcKeys.length; k++) {
            const lk = Number(lcKeys[k]);
            if (!Number.isInteger(lk)) return null;
            levelKeysBuf[k] = lk;
            levelValsBuf[k] = Number(lc[lcKeys[k]]) || 0;
        }

        // Pack species links for `(spot, npcId)` in exact order.
        const spIds = spot.npcEntries?.length
            ? spot.npcEntries.map(row => Number(row.selfId))
            : (spot.npcSelfIds || []).map(Number);
        const uniqueSp = [];
        const seenSp = new Set();
        for (let s = 0; s < spIds.length; s++) {
            const sid = spIds[s];
            if (!Number.isInteger(sid) || sid < 0 || sid > 0xFFFFFFFF || seenSp.has(sid)) continue;
            seenSp.add(sid);
            uniqueSp.push(sid);
        }
        if (uniqueSp.length > 256) return null;
        const speciesU32 = new Uint32Array(uniqueSp.length * 3);
        const hasNpcEntries = Array.isArray(spot.npcEntries) && spot.npcEntries.length > 0;
        for (let s = 0; s < uniqueSp.length; s++) {
            const sid = uniqueSp[s];
            const pairIdx = speciesPairs.get(i * SPECIES_SPOT_SHIFT + sid);
            let entryIdx = 0xFFFFFFFF;
            if (hasNpcEntries) {
                const foundIdx = spotEntryIdxByNpc ? spotEntryIdxByNpc.get(sid) : undefined;
                entryIdx = foundIdx !== undefined ? foundIdx : 0xFFFFFFFF;
            } else if (matchupBridge) {
                if (!matchupBridge.ensureNpc(sid)) return null;
                entryIdx = 0xFFFFFFFE;
            }
            speciesU32[s * 3] = sid;
            speciesU32[s * 3 + 1] = pairIdx !== undefined ? pairIdx : 0xFFFFFFFF;
            speciesU32[s * 3 + 2] = entryIdx;
        }

        const avgLv = Number(spot.avgLevel) || 0;
        const minLv = Number(spot.minLevel) || 0;
        const maxLv = Number(spot.maxLevel) || 0;
        const gMin = spot.minLevel ?? spot.avgLevel;
        const gMax = spot.maxLevel ?? spot.avgLevel ?? spot.minLevel;
        metaF64[0] = avgLv;
        metaF64[1] = minLv;
        metaF64[2] = maxLv;
        metaF64[3] = Number(spot.density) || 0;
        metaF64[4] = gMin !== undefined && gMin !== null ? Number(gMin) : Number.NaN;
        metaF64[5] = gMax !== undefined && gMax !== null ? Number(gMax) : Number.NaN;

        const sevenSignsSeal = m.SevenSignsGround.sealFor(spot) & 3;
        metaI32[0] = (spot.raidBoss === true ? 1 : 0)
            | (hasLevelCounts ? 2 : 0)
            | (gFlags.requiresParty ? 4 : 0)
            | (gFlags.deepParty ? 8 : 0)
            | (gFlags.hasConfiguredGrade ? 16 : 0)
            | (sevenSignsSeal << 5);
        metaI32[1] = gFlags.configuredGradeRank;
        metaI32[2] = matchupHandle;

        const idx = cat.pushSpot(String(spot.id ?? ''), metaF64, metaI32, levelKeysBuf, levelValsBuf, speciesU32);
        spotIndexBySpot.set(spot, idx);
        const sidKey = String(spot.id ?? '');
        const existingIdx = spotIndexById.get(sidKey);
        if (existingIdx === undefined) spotIndexById.set(sidKey, idx);
        else if (Array.isArray(existingIdx)) existingIdx.push(idx);
        else spotIndexById.set(sidKey, [existingIdx, idx]);
    }

    const npcTemplateLevelById = new Map();
    if (Array.isArray(npcsRef)) {
        for (let i = 0; i < npcsRef.length; i++) {
            const npc = npcsRef[i];
            if (npc) npcTemplateLevelById.set(Number(npc.selfId), Number(npc.template?.level || 0));
        }
    }

    synced = {
        cat,
        spotsRef: spots,
        spotsLen: spots.length,
        sourceIndexRef: sourceIndex,
        rewardsRef,
        rewardsLen,
        npcsRef,
        npcsLen,
        hasMatchupHandles: !!matchupBridge,
        matchupEpoch: matchupBridge ? matchupBridge.epoch : -1,
        speciesPairsSize: speciesPairs.size,
        spotIndexBySpot,
        spotIndexById,
        npcTemplateLevelById,
        registeredRewards: new Set(),
        registeredItems: new Map()
    };
    return { state: synced, sourceIndex, matchupBridge };
}

function ensureItemSourcesRegistered(Planner, state, itemId, entries) {
    const id = Number(itemId);
    if (!Number.isInteger(id) || id < 0 || id > 0xFFFFFFFF) return false;
    const prev = state.registeredItems.get(id);
    if (prev && prev.entriesRef === entries && prev.entriesLen === entries.length) return true;
    if (entries.length > 16384) return false;

    const n = entries.length;
    const recU32 = new Uint32Array(n * 4);
    const recF64 = new Float64Array(n * 8);

    for (let i = 0; i < n; i++) {
        const entry = entries[i];
        const spot = entry?.spot;
        const spotIdx = spot ? state.spotIndexBySpot.get(spot) : undefined;
        if (spotIdx === undefined) return false;
        const npcId = Number(entry.reward?.selfId);
        if (!Number.isInteger(npcId) || npcId < 0 || npcId > 0xFFFFFFFF) return false;
        if (!registerRewardIfNeeded(state, npcId, entry.reward)) return false;

        const raidBoss = spot.raidBoss === true;
        const kindCode = entry.kind === 'spoil' ? 1 : entry.kind === 'raid' ? 2 : 0;
        const huntable = Planner.isBotEligibleSourceNpcId(npcId);
        const est = spot.raidEstimate || null;
        const flags = kindCode
            | (raidBoss ? 4 : 0)
            | (huntable ? 8 : 0)
            | (est ? 16 : 0);

        recU32[i * 4] = i;
        recU32[i * 4 + 1] = spotIdx;
        recU32[i * 4 + 2] = npcId;
        recU32[i * 4 + 3] = flags;

        const npcLevel = Number(entry.npcLevel || spot.avgLevel || 1);
        const spotLevel = Number(spot.avgLevel || 1);
        const raidRosterSize = raidBoss ? Math.max(RAID_MIN_ROSTER_LABOR, Number(spot.raidRosterSize || 0)) : 0;
        const rawNpcLevel = state.npcTemplateLevelById.get(npcId) || 0;
        recF64[i * 8] = npcLevel;
        recF64[i * 8 + 1] = spotLevel;
        recF64[i * 8 + 2] = raidRosterSize;
        recF64[i * 8 + 3] = est ? Number(est.successChance) : 0;
        recF64[i * 8 + 4] = est ? Number(est.preparationSeconds) : 0;
        recF64[i * 8 + 5] = est ? Number(est.fightSeconds) : 0;
        recF64[i * 8 + 6] = est ? Number(est.recoverySeconds) : 0;
        recF64[i * 8 + 7] = rawNpcLevel;
    }

    state.cat.setItemSources(id, n, recU32, recF64);
    state.registeredItems.set(id, { entriesRef: entries, entriesLen: n });
    return true;
}

function computeGroundBotSummary(state, grouped, m) {
    const level = Math.max(1, Number.isFinite(Number(state.level)) ? Number(state.level) : 1);
    let weaponRank = -1;
    const armorAtLeast = new Uint8Array(6);

    let rows;
    if (Array.isArray(state.stats?.equipment)) {
        rows = state.stats.equipment;
    } else if (Array.isArray(state.equipment)) {
        rows = state.equipment;
    } else {
        const inv = state.inventory;
        rows = Array.isArray(inv) ? inv : Object.values(inv || {});
    }
    const implicitEquipped = Array.isArray(state.stats?.equipment);
    const gradeRank = m.GearGradeRule.rankOf;

    for (let i = 0; i < rows.length; i++) {
        const item = rows[i];
        if (!item) continue;
        const equipped = typeof item.fetchEquipped === 'function'
            ? item.fetchEquipped() === true
            : ((implicitEquipped && !Object.prototype.hasOwnProperty.call(item, 'equipped')) ? true : item.equipped === true)
                || Number(item.equippedCount || 0) > 0
                || (item.equippedSlots || []).length > 0;
        if (!equipped) continue;
        const kind = String(typeof item.fetchKind === 'function' ? item.fetchKind() : (item.kind || item.template?.kind || ''));
        const slot = Number(typeof item.fetchSlot === 'function' ? item.fetchSlot() : (item.slot || item.etc?.slot || 0)) || 0;
        const rawRank = typeof item.fetchRank === 'function' ? item.fetchRank() : (item.rank || item.etc?.rank || 'none');
        const rank = gradeRank(rawRank);
        const isWpn = kind.startsWith('Weapon.') || slot === 7 || slot === 14;
        if (isWpn && weaponRank < 0) weaponRank = rank;
        if (ARMOR_SLOTS.has(slot)) {
            const cap = Math.min(5, Math.max(0, rank));
            for (let g = 0; g <= cap; g++) {
                if (armorAtLeast[g] < 255) armorAtLeast[g]++;
            }
        }
    }
    return { grouped, level, weaponRank, armorAtLeast };
}

function packExcludedSpotBits(state, excludedSet, useLocal) {
    if (!excludedSet || excludedSet.size === 0) return EMPTY_U8;
    const byteLen = (state.spotsLen + 7) >> 3;
    let buf;
    if (useLocal) {
        buf = new Uint8Array(byteLen);
    } else {
        if (exclBitsBuf.length < byteLen) exclBitsBuf = new Uint8Array(Math.max(byteLen, 256));
        buf = exclBitsBuf.subarray(0, byteLen);
        buf.fill(0);
    }
    for (const rawId of excludedSet) {
        const entry = state.spotIndexById.get(String(rawId));
        if (entry === undefined) continue;
        if (Array.isArray(entry)) {
            for (let i = 0; i < entry.length; i++) {
                const idx = entry[i];
                buf[idx >> 3] |= 1 << (idx & 7);
            }
        } else {
            buf[entry >> 3] |= 1 << (entry & 7);
        }
    }
    return buf;
}

function writeReadyFact(fact, kind, spotId, npcId, itemId, units, expectedYield,
    perHour, hours, valueHours, netHourCost, town, tripHours, tripFees, costHours) {
    fact.kind = kind; fact.spotId = spotId; fact.npcId = npcId;
    fact.itemId = itemId; fact.units = units; fact.expectedYield = expectedYield;
    fact.status = 'ready'; fact.perHour = perHour; fact.hours = hours;
    fact.valueHours = valueHours; fact.netHourCost = netHourCost;
    fact.town = town; fact.tripHours = tripHours; fact.tripFees = tripFees;
    fact.costHours = costHours;
    return fact;
}

function readinessSoloParams(readiness) {
    const hardParty = !readiness.hasWeapon || (SUPPORT_ROLES.has(readiness.role) && readiness.armorCount < 2);
    if (hardParty) return { hardParty: true, soloBound: -Infinity };
    return {
        hardParty: false,
        soloBound: Number.isNaN(readiness.effectiveLevel) ? Infinity : readiness.effectiveLevel
    };
}

function materializeFromEntry(entry, chance, expectedYield, m) {
    const { reward, spot, kind } = entry;
    const raidBoss = spot?.raidBoss === true;
    const npcLevel = Number(entry.npcLevel || spot?.avgLevel || 1);
    const spotLevel = Number(spot?.avgLevel || 1);
    return {
        npcId: Number(reward.selfId),
        npcName: reward.template?.name || `NPC ${reward.selfId}`,
        kind,
        chance,
        expectedYield,
        spotId: spot.id,
        spotLevel,
        npcLevel,
        capacity: m.LevelingRoutes.capacityForSpot(spot),
        sourceKind: raidBoss ? 'raid' : kind,
        raidBoss,
        sharedEncounter: spot?.sharedEncounter === true,
        raidEstimate: spot?.raidEstimate || null,
        raidRosterSize: raidBoss ? Math.max(RAID_MIN_ROSTER_LABOR, Number(spot.raidRosterSize || 0)) : null,
        raidBossTemplateId: raidBoss ? Number(spot.raidBossTemplateId || reward.selfId) : null
    };
}

function bestDirectSourceForItem(Planner, itemId, spots, state = {}, options = {}) {
    if (!isEnabled() || options.sourceCache || !Array.isArray(spots) || !spots.length) return undefined;
    const m = mods();
    const item = m.ItemTemplateIndex.find(m.DataCache.items, Number(itemId));
    if (m.PersonalGearProgression.marketOnly(state, item)) return null;
    if (m.PersonalGearProgression.isCGradeHelmet(item)) return null;

    // If a custom `sourceAllowed` function was supplied (not the exact
    // `ClanEquipmentPlanner` `spoilSourceAllowed` wrapper), fall back to JS.
    const isTaggedSpoilAllowed = typeof options.sourceAllowed === 'function'
        && Array.isArray(options.spoilProviders)
        && options.sourceAllowed.__spoilProviders === options.spoilProviders;
    if (typeof options.sourceAllowed === 'function' && !isTaggedSpoilAllowed) return undefined;
    const allowRaid = options.allowRaidSources === true;
    // When raid sources are allowed with spoilProviders, delegate to JS so
    // `ClanEquipmentPartyPolicy.raidLevelAllowed` / `GrandBossRules.maxLevel` stays authoritative.
    if (isTaggedSpoilAllowed && allowRaid) return undefined;

    const ctx = ensureCatalog(Planner, spots, m, false);
    if (!ctx) return undefined;
    const { state: catState, sourceIndex } = ctx;
    const entries = sourceIndex.get(Number(itemId)) || [];
    if (!entries.length) return null;
    if (!ensureItemSourcesRegistered(Planner, catState, itemId, entries)) return undefined;

    const spoilCapable = options.spoilCapable === true || Planner.roleFor(state) === 'spoiler';
    const readiness = Planner.combatReadiness(state);
    const { hardParty, soloBound } = readinessSoloParams(readiness);
    const economicLower = Boolean(state.economicLower || m.EquipmentIncomeRoute.economicHunt(state));
    const hasMaxSource = Number.isFinite(options.maxSourceLevel);
    const clanCrafting = !!options.clanCrafting;
    const soloMode = !['party', 'duo'].includes(m.LevelingRoutes.modeForState(state, { mode: options.mode }));
    const habitEnabled = !clanCrafting && soloMode;

    const listed = options.excludedSpotIds;
    const excluded = listed instanceof Set ? listed : Array.isArray(listed) ? new Set(listed.map(String)) : null;

    // Optional structured spoilProviders filter (`ClanEquipmentPartyPolicy.spoilSourceAllowed`).
    const spoilFilterActive = isTaggedSpoilAllowed;
    let spoilLevels = EMPTY_F64;
    let spoilDenied = EMPTY_U32;
    const maxGap = Number(m.ClanConfig.operationMaxTargetLevelGap || 6);
    if (spoilFilterActive) {
        const providers = options.spoilProviders;
        if (providers.length > 256) return undefined;
        spoilLevels = new Float64Array(providers.length);
        const deniedList = [];
        for (let p = 0; p < providers.length; p++) {
            const prov = providers[p];
            spoilLevels[p] = Number(prov?.level || 0);
            const backoffs = prov?.stats?.clanHuntBackoffs;
            if (Array.isArray(backoffs) && backoffs.length) {
                for (let b = 0; b < backoffs.length; b++) {
                    if (m.SpotRiskPolicy.markActive(backoffs[b], prov)) {
                        const sEntry = catState.spotIndexById.get(String(backoffs[b].spotId));
                        if (sEntry === undefined) continue;
                        if (Array.isArray(sEntry)) {
                            for (let k = 0; k < sEntry.length; k++) deniedList.push(p, sEntry[k]);
                        } else {
                            deniedList.push(p, sEntry);
                        }
                        if (deniedList.length > 32768) return undefined;
                    }
                }
            }
        }
        if (deniedList.length) spoilDenied = Uint32Array.from(deniedList);
    }

    const rates = m.ProgressionRates.profile();
    const useLocal = evalBusy;
    if (!useLocal) evalBusy = true;
    try {
        const exclBits = packExcludedSpotBits(catState, excluded, useLocal);
        const pF = useLocal ? new Float64Array(12) : bestParamsF64;
        const pI = useLocal ? new Int32Array(3) : bestParamsI32;
        const oI = useLocal ? new Int32Array(2) : bestOutI32;
        const oF = useLocal ? new Float64Array(3) : bestOutF64;

        const optEst = options.raidEstimate || null;
        pF[0] = Number(state.level || 0);
        pF[1] = soloBound;
        pF[2] = hasMaxSource ? Number(options.maxSourceLevel) : 0;
        pF[3] = Number(options.raidRosterSize || 0);
        pF[4] = optEst ? Number(optEst.successChance) : 0;
        pF[5] = optEst ? Number(optEst.preparationSeconds) : 0;
        pF[6] = optEst ? Number(optEst.fightSeconds) : 0;
        pF[7] = optEst ? Number(optEst.recoverySeconds) : 0;
        pF[8] = rates.drop;
        pF[9] = rates.spoil;
        pF[10] = rates.adena;
        pF[11] = rates.epicDrop;

        pI[0] = (spoilCapable ? 1 : 0)
            | (allowRaid ? 2 : 0)
            | (hardParty ? 4 : 0)
            | (economicLower ? 8 : 0)
            | (hasMaxSource ? 16 : 0)
            | (clanCrafting ? 32 : 0)
            | (habitEnabled ? 64 : 0)
            | (optEst ? 128 : 0)
            | (spoilFilterActive ? 256 : 0);
        pI[1] = maxGap;
        pI[2] = 0;

        const charIdStr = state.characterId === undefined || state.characterId === null
            ? '' : String(state.characterId);

        const found = catState.cat.bestSourceForItem(
            Number(itemId),
            charIdStr,
            pF,
            pI,
            exclBits,
            spoilLevels,
            spoilDenied,
            oI,
            oF
        );
        if (!found) return null;
        if (options.countHabit === true && oI[1] === 1) {
            invoke('GameServer/Bot/Situations').note('spot:habit:other');
        }
        return materializeFromEntry(entries[oI[0]], oF[0], oF[1], m);
    } finally {
        if (!useLocal) evalBusy = false;
    }
}

function install(Planner, installOptions = {}) {
    if (!Planner || typeof Planner !== 'object') return false;
    if (installOptions?.lockEnv) {
        envLocked = true;
        envDisabled = process.env.L2NODE_DISABLE_NATIVE === '1';
    }
    if (Planner.__nativeInstalled) return true;
    if (!isEnabled()) return false;

    const origSourceRouteReader = Planner.sourceRouteReader;
    const origSourceFacts = Planner.sourceFacts;
    const origBestSourceForPlan = Planner.bestSourceForPlan;

    function nativeSourceRouteReader(state, options = {}) {
        const timestamp = options.timestamp ?? Date.now();
        const forwardedOptions = options.timestamp === undefined ? { ...options, timestamp } : options;
        const reader = origSourceRouteReader(state, forwardedOptions);
        if (!isEnabled() || typeof reader !== 'function') return reader;
        const m = mods();
        const ground = options.ground || null;
        const spots = ground ? ground.spots : (options.spots || []);
        const economicHunt = m.EquipmentIncomeRoute.economicHunt(state);
        const soloOptions = { timestamp, mode: 'solo' };
        const targetLevel = m.LevelingRoutes.safetyOptions(state, soloOptions).maxTargetLevel ?? 0;
        const grouped = m.BotHuntingGroundPolicy.isParty(state, { mode: 'solo' });
        const excluded = m.SpotRiskPolicy.excludedSpotIdsForStates([state], timestamp);
        const boundGroundCells = ground ? ground.cells : null;
        const boundCells = ground ? (economicHunt ? ground.economicCells : ground.cells) : null;
        const readProfiles = () => m.BotTargetMatchup.readyProfiles(
            options.matchupProfiles || m.BotTargetMatchup.stateProfiles(state, soloOptions),
            state,
            timestamp
        );
        let cachedProfiles = null;
        let groundBot = null;
        let localCells = null;

        Object.defineProperty(reader, ROUTE_META, {
            enumerable: false,
            configurable: true,
            value: {
                state,
                spots,
                ground,
                hasGroundOption: !!ground,
                boundGroundCells,
                boundCells,
                economicHunt,
                targetLevel,
                grouped,
                excluded,
                getProfiles: () => (cachedProfiles ||= readProfiles()),
                getGroundBot: () => (groundBot ||= computeGroundBotSummary(state, grouped, m)),
                getLocalCells: () => (localCells ||= new Uint8Array((spots.length + 3) >> 2))
            }
        });
        return reader;
    }

    function* nativeSourceFacts(state = {}, itemId, units = 1, options = {}) {
        const bestForWish = options.bestForWish;
        if (!isEnabled() || !bestForWish || options.counts) {
            return yield* origSourceFacts(state, itemId, units, options);
        }
        const m = mods();
        if (m.Diagnostics.active()) {
            return yield* origSourceFacts(state, itemId, units, options);
        }
        const spots = options.spots || [];
        if (!Array.isArray(spots) || !spots.length) {
            return yield* origSourceFacts(state, itemId, units, options);
        }

        // Resolve or build route reader metadata.
        let routeMeta;
        if (options.routeAllowed) {
            routeMeta = options.routeAllowed[ROUTE_META];
            if (!routeMeta || routeMeta.spots !== spots) {
                return yield* origSourceFacts(state, itemId, units, options);
            }
        } else {
            const reader = nativeSourceRouteReader(state, { ...options, timestamp: options.timestamp ?? Date.now() });
            routeMeta = reader[ROUTE_META];
            if (!routeMeta) return yield* origSourceFacts(state, itemId, units, options);
        }

        const profiles = routeMeta.getProfiles();
        const ctx = ensureCatalog(Planner, spots, m, true);
        if (!ctx) return yield* origSourceFacts(state, itemId, units, options);
        const { state: catState, sourceIndex, matchupBridge } = ctx;

        const nativeProfiles = profiles && profiles.length
            ? matchupBridge.compileProfiles(profiles)
            : null;
        if (profiles && profiles.length && !nativeProfiles) {
            return yield* origSourceFacts(state, itemId, units, options);
        }
        // Empty profiles list: fall back to JS (rare fixture edge case).
        if (!nativeProfiles) {
            return yield* origSourceFacts(state, itemId, units, options);
        }

        const entries = sourceIndex.get(Number(itemId)) || [];
        if (!entries.length) return [];
        if (!ensureItemSourcesRegistered(Planner, catState, itemId, entries)) {
            return yield* origSourceFacts(state, itemId, units, options);
        }

        const maxTargetLv = matchupBridge.normalizeMaxTargetLevel(routeMeta.targetLevel || null);
        if (maxTargetLv < 0) return yield* origSourceFacts(state, itemId, units, options);

        const ground = routeMeta.ground;
        if (ground && ground.cells !== routeMeta.boundGroundCells) {
            return yield* origSourceFacts(state, itemId, units, options);
        }
        let groundCells;
        let speciesCells = EMPTY_U8;
        let hasSpeciesCells = false;
        if (ground) {
            groundCells = routeMeta.boundCells || (routeMeta.economicHunt
                ? (ground.economicCells ||= new Uint8Array(ground.cells.length))
                : ground.cells);
            if (routeMeta.hasGroundOption && catState.speciesPairsSize > 0) {
                ground.species ||= new Uint8Array((catState.speciesPairsSize + 3) >> 2);
                speciesCells = ground.species;
                hasSpeciesCells = true;
            }
        } else {
            groundCells = routeMeta.getLocalCells();
        }

        const spoiler = options.spoiler !== undefined
            ? !!options.spoiler
            : Boolean(m.ColdKillRewards.spoilerFor(state, { skills: m.ColdCombatProfile.skillsFor(state) }));
        const readiness = Planner.combatReadiness(state);
        const { hardParty, soloBound } = readinessSoloParams(readiness);
        const groundBot = routeMeta.getGroundBot();
        const sevenSignsDeniedMask = (m.SevenSignsGround.verdict(1, routeMeta.state) === false ? 1 : 0)
            | (m.SevenSignsGround.verdict(2, routeMeta.state) === false ? 2 : 0);
        const rates = m.ProgressionRates.profile();

        let survivorsCount = 0;
        let eligibleCount = 0;
        let outOrds;
        let outYlds;

        const useLocal = evalBusy;
        if (!useLocal) evalBusy = true;
        try {
            const exclBits = packExcludedSpotBits(catState, routeMeta.excluded, useLocal);
            const pF = useLocal ? new Float64Array(7) : wishParamsF64;
            const pI = useLocal ? new Int32Array(4) : wishParamsI32;
            const arm = useLocal ? new Uint8Array(6) : wishArmorU8;
            const st = useLocal ? new Int32Array(4) : wishOutStats;

            pF[0] = Number(state.level || 0);
            pF[1] = soloBound;
            pF[2] = groundBot.level;
            pF[3] = rates.drop;
            pF[4] = rates.spoil;
            pF[5] = rates.adena;
            pF[6] = rates.epicDrop;

            pI[0] = (options.economicLower ? 1 : 0)
                | (hardParty ? 2 : 0)
                | (spoiler ? 4 : 0)
                | (bestForWish.spoilOnly ? 8 : 0)
                | (routeMeta.economicHunt ? 16 : 0)
                | (groundBot.grouped ? 32 : 0)
                | (hasSpeciesCells ? 64 : 0)
                | (sevenSignsDeniedMask << 7);
            pI[1] = maxTargetLv;
            pI[2] = groundBot.weaponRank;
            pI[3] = 0;
            arm.set(groundBot.armorAtLeast);

            outOrds = useLocal ? new Int32Array(Math.max(64, entries.length)) : wishOutOrdinals;
            outYlds = useLocal ? new Float64Array(Math.max(64, entries.length)) : wishOutYields;
            if (!useLocal && outOrds.length < entries.length) {
                const cap = Math.max(entries.length, 1024);
                wishOutOrdinals = new Int32Array(cap);
                wishOutYields = new Float64Array(cap);
                outOrds = wishOutOrdinals;
                outYlds = wishOutYields;
            }

            let rc = catState.cat.filterWishSourceCandidates(
                Number(itemId),
                pF,
                pI,
                arm,
                exclBits,
                groundCells,
                speciesCells,
                nativeProfiles,
                matchupBridge.spotCat,
                matchupBridge.cat,
                outOrds,
                outYlds,
                st
            );
            if (rc < 0) {
                // Retry with exact required capacity if scratch overflowed.
                const needed = st[0];
                outOrds = new Int32Array(needed);
                outYlds = new Float64Array(needed);
                rc = catState.cat.filterWishSourceCandidates(
                    Number(itemId),
                    pF,
                    pI,
                    arm,
                    exclBits,
                    groundCells,
                    speciesCells,
                    nativeProfiles,
                    matchupBridge.spotCat,
                    matchupBridge.cat,
                    outOrds,
                    outYlds,
                    st
                );
                if (rc < 0) return yield* origSourceFacts(state, itemId, units, options);
            }
            survivorsCount = rc;
            eligibleCount = st[2];

            // Copy out survivors before releasing `evalBusy` so generator yields stay re-entrancy safe.
            if (!useLocal && survivorsCount > 0) {
                outOrds = outOrds.slice(0, survivorsCount);
                outYlds = outYlds.slice(0, survivorsCount);
            }
        } finally {
            if (!useLocal) evalBusy = false;
        }

        // Evaluate `spotValue(spot)` + `trip(town)` ONLY on the tiny survivor set in exact ordinal order.
        const timestamp = options.timestamp ?? Date.now();
        const spotValue = options.spotValue || m.SpotEconomics.create(state, { timestamp });
        const trips = options.trips || new Map();
        const current = String(state.stats?.travel?.spotId || state.spotId || null);
        const progressionRequired = bestForWish.progressionRequired;
        const spoilOnly = bestForWish.spoilOnly;
        const hourAdena = bestForWish.hourAdena;
        const factItemId = Number(itemId);

        let best = null;
        let bestCost = Infinity;
        let yieldedTurns = 0;

        for (let i = 0; i < survivorsCount; i++) {
            if (i % SOURCE_FACT_STEP === 0) {
                yieldedTurns++;
                yield 'source';
            }
            const ordinal = outOrds[i];
            const expectedYield = outYlds[i];
            const entry = entries[ordinal];
            const spot = entry.spot;
            const row = spotValue(spot);
            const perHour = Number(row?.kills) * expectedYield
                * Number(entry.sourceCount || 0) / Math.max(1, Number(entry.totalCount || 0));
            if (!(perHour > 0) || !Number.isFinite(row.valueHours)) continue;

            let trip = { known: true, hours: 0, fees: 0 };
            let town = null;
            if (String(spot.id) !== current) {
                if (spotTowns.has(spot)) {
                    town = spotTowns.get(spot);
                } else {
                    town = spot.center ? (yield* m.EconomicTrip.regionalTown(spot.center))?.name || null : null;
                    spotTowns.set(spot, town);
                }
                if (town && !trips.has(town)) {
                    trips.set(town, options.trip
                        ? options.trip.details(town)
                        : yield* m.EconomicTrip.details(state, town));
                }
                trip = town ? trips.get(town) : { known: false };
            }
            if (!trip?.known) continue;
            if (spoilOnly && entry.kind !== 'spoil') continue;

            const hours = units / perHour;
            const valueHours = row.valueHours;
            const netHourCost = Math.max(0, 1 - valueHours);
            const tripHours = trip.hours;
            const tripFees = trip.fees;
            const costHours = hours * netHourCost + tripHours;
            const cost = progressionRequired ? hours + tripHours + tripFees / Math.max(1, hourAdena) : costHours;
            if (best && !(cost < bestCost)) continue;
            bestCost = cost;
            best = writeReadyFact(best || {}, entry.kind, spot.id, Number(entry.reward.selfId),
                factItemId, units, expectedYield, perHour, hours, valueHours, netHourCost,
                town, tripHours, tripFees, costHours);
        }

        const plannedSteps = Math.ceil(eligibleCount / SOURCE_FACT_STEP);
        for (let step = yieldedTurns; step < plannedSteps; step++) yield 'source';
        return best ? [best] : [];
    }

    function nativeBestSourceForPlan(state = {}, plan = {}, spots = [], options = {}) {
        // Fast path for clan crafting / non-unlisted plans where Rust evaluates
        // sourceForItem + bestSourceForState in 1 call (zero array materialization).
        if (!isEnabled() || options.unlisted === true || options.sourceCache || !Array.isArray(spots) || !spots.length) {
            return origBestSourceForPlan(state, plan, spots, options);
        }
        const m = mods();
        // Skip solo plans that need `soloPlanSourceReader` (route matchup reader).
        const needsSoloReader = !options.sourceAllowed
            && plan?.status === 'active'
            && (plan.strategy === 'direct_drop' || plan.strategy === 'craft')
            && Boolean(plan.next?.spotId) && Boolean(plan.next?.npcId)
            && !state.party?.partyId && !state.partyId
            && !['party', 'duo'].includes(m.LevelingRoutes.modeForState(state, options))
            && !plan.requiresParty
            && !(plan.partyNeed && plan.partyNeed !== 'solo_ok')
            && !options.clanCrafting
            && plan.next.sourceKind !== 'raid'
            && !plan.next.raidBoss;
        if (needsSoloReader) {
            return origBestSourceForPlan(state, plan, spots, options);
        }
        if (!Planner.acquisitionTargetAllowed(state, plan)) return null;
        if (Planner.levelingRecoveryFor(state, plan, options.timestamp)) return null;
        if (plan?.status !== 'active') return null;
        if (plan.strategy === 'craft' && Number(plan.next?.requiredTotal || 0) > 0
            && Number(state.inventory?.[plan.next.itemId]?.amount || 0) >= Number(plan.next.requiredTotal)) {
            return null;
        }
        const itemId = plan.strategy === 'direct_drop'
            ? Number(plan.target?.selfId || 0)
            : Number(plan.next?.itemId || 0);
        if (!itemId) return null;
        const result = bestDirectSourceForItem(Planner, itemId, spots, state, options);
        if (result === undefined) return origBestSourceForPlan(state, plan, spots, options);
        return result;
    }

    Planner.sourceRouteReader = nativeSourceRouteReader;
    Planner.sourceFacts = nativeSourceFacts;
    Planner.bestSourceForPlan = nativeBestSourceForPlan;
    Planner.__nativeInstalled = true;
    Planner.__uninstallNative = () => {
        Planner.sourceRouteReader = origSourceRouteReader;
        Planner.sourceFacts = origSourceFacts;
        Planner.bestSourceForPlan = origBestSourceForPlan;
        delete Planner.__nativeInstalled;
        delete Planner.__uninstallNative;
        envLocked = false;
        envDisabled = false;
    };
    return true;
}

module.exports = {
    install,
    isEnabled,
    resetCatalogState,
    bestDirectSourceForItem,
    spotHabitRoll: (charId, spotId) => {
        const mod = loadAddon();
        if (!mod) return null;
        return mod.spotHabitRollNative(charId === undefined || charId === null ? '' : String(charId), String(spotId ?? ''));
    }
};
