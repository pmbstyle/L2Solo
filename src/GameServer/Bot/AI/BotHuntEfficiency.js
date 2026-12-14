'use strict';
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Rates = invoke('GameServer/ProgressionRates');
const DataCache = invoke('GameServer/DataCache');
const Packet = require('../Economy/StatsPacket');
const NpcSellRules = invoke('GameServer/Items/NpcSellRules');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const StaticMerchantPricing = invoke('GameServer/Bot/Economy/StaticMerchantPricing');
const { SERVER_STARTED_AT } = require('../Population/Uptime');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botHuntEffSignature', 'botHuntEffRecord', 'botHuntEffRecordRound',
    'botHuntEffSampledRows', 'botHuntEffScores', 'botHuntEffBestIncome'
])();

const MAX_SPOTS = 8, MAX_AGE_MS = 6 * 60 * 60 * 1000, HOUR_MS = 60 * 60 * 1000, STAY_KILLS = 50, NOISE_Z = 2, FIT_CHECKS = 32;
const EMPTY_F64 = new Float64Array(0);
const numFinite = (v) => (typeof v === 'number' ? v : NaN);
const levelOf = (state) => Number(state.fetchLevel?.() || state.level || state.stats?.level || 1);
const botPrice = (id) => Math.max(0, Number(StaticMerchantPricing.botBuyPrice(id)) || 0);
const itemBuyPrice = (selfId) => (Number(selfId) === 57 ? 1
    : NpcSellRules.npcBuyPrice(Number(ItemTemplateIndex.find(DataCache.items, selfId)?.template?.price || 0)));

const packEffRows = (rows) => rows.map((r) => ({
    spotId: r.spotId ? String(r.spotId) : '',
    signature: typeof r.signature === 'string' ? r.signature : '',
    at: Number(r.at),
    samples: Number(r.samples || 0),
    exp: numFinite(r.exp),
    cycleMs: numFinite(r.cycleMs),
    adena: numFinite(r.adena),
    loot: numFinite(r.loot),
    costs: numFinite(r.costs),
    kills: numFinite(r.kills),
    partyRosterIsNull: r.partyRoster === null,
    partyRoster: typeof r.partyRoster === 'string' ? r.partyRoster : undefined
}));

const formatEffRow = (n) => ({
    spotId: n.spotId, signature: n.signature, at: n.at, samples: n.samples, exp: n.exp, cycleMs: n.cycleMs,
    adena: n.adena, loot: n.loot, costs: n.costs, kills: n.kills,
    partyRoster: n.partyRosterIsNull ? null : (n.partyRoster ?? null), source: n.source
});

function equippedList(state) {
    const inventory = state.inventory || {};
    const items = Array.isArray(inventory) ? inventory : Object.values(inventory);
    const equipped = [];
    for (const item of items) if (item.equipped || Number(item.equippedCount) > 0) equipped.push(`${item.selfId}:${item.enchant || 0}`);
    return equipped;
}

function situationOf(state, mode) {
    const grouped = mode ? ['party', 'duo', 'party_pve'].includes(mode)
        : Boolean(state.party?.partyId || ['party', 'duo'].includes(state.stats?.routeMode) || state.activity === 'grouped');
    return grouped ? 'party' : 'solo';
}

function signature(state, mode) {
    const rates = Rates.profile(), classId = Roles.classIdOf(state);
    return addon.botHuntEffSignature(
        classId == null ? '' : String(classId), levelOf(state), situationOf(state, mode),
        Number(rates.exp), Number(rates.adena), Number(rates.drop), Number(rates.spoil), equippedList(state)
    );
}

function lootValue(items = []) {
    let value = 0;
    for (const item of items) value += Math.max(0, Number(item.amount || 0)) * itemBuyPrice(item.selfId);
    return value;
}

function consumablePrices(state, price = botPrice) {
    const shots = invoke('GameServer/Inventory/ShotStock').planForState(state);
    const potion = invoke('GameServer/Bot/AI/HealingPotionStock').purchasePotionFor(state);
    return { shots: Math.max(0, Number(price(shots.selfId)) || 0), potions: Math.max(0, Number(price(potion.selfId)) || 0) };
}

const netIncome = (row, costs) => Number(row.adena || 0) + Number(row.loot || 0)
    - Number(row.shots || 0) * costs.shots - Number(row.potions || 0) * costs.potions;

function consumedCost(state, after) {
    if (!after) return 0;
    const Shots = invoke('GameServer/Inventory/ShotStock');
    const ids = [...Shots.combatShotIds(Shots.planForState(state)), ...invoke('GameServer/Bot/AI/HealingPotionStock').POTION_IDS];
    let total = 0;
    for (const id of ids) total += Math.max(0, Number(state.inventory?.[id]?.amount || 0) - Number(after[id]?.amount || 0)) * botPrice(id);
    return total;
}

function record(state, { spotId, cycleMs, exp = 0, adena = 0, loot = 0, costs = 0, kills = 0, partyRoster = null, timestamp = Date.now() }) {
    const prior = Array.isArray(state.stats?.huntEfficiency) ? state.stats.huntEfficiency : [];
    const res = addon.botHuntEffRecord(
        packEffRows(prior), signature(state), signature(state, situationOf(state) === 'solo' ? 'party' : 'solo'),
        spotId ? String(spotId) : '', Number(cycleMs), numFinite(exp), Number(adena), Number(loot), Number(costs), Number(kills),
        partyRoster === null, typeof partyRoster === 'string' ? partyRoster : undefined, Number(timestamp)
    );
    const kept = res.keptIndices.map((i) => prior[i]);
    return res.next ? [formatEffRow(res.next), ...kept] : kept;
}

function onSpotShare(state) {
    const total = Number(state?.stats?.huntClock?.total || 0);
    return !(total > 0) ? 1 : Math.max(0, Math.min(1, Number(state.stats.huntClock.onSpot || 0) / total));
}

function disappoints(stay, earning) {
    if (!stay || stay.judged || !(stay.kills >= STAY_KILLS) || !(stay.ms > 0)) return false;
    if (!earning?.spotId || String(earning.spotId) !== stay.spotId || !(earning.expected > 0)) return false;
    return stay.net / stay.ms * HOUR_MS < earning.expected * (1 - NOISE_Z / Math.sqrt(stay.kills));
}

function buffPurchaseCost(state, timestamp) {
    const purchase = state.stats?.lastBuffServicePurchase, at = Number(purchase?.at || 0);
    return at > Number(state.stats?.huntClock?.at || 0) && at <= timestamp ? Math.max(0, Number(purchase?.price || 0)) : 0;
}

function recordRound(state, result, { spotId, exp = 0, timestamp = Date.now(), startedAt = SERVER_STARTED_AT } = {}) {
    const debug = result?.debug || {};
    const Valuation = invoke('GameServer/Bot/Economy/EconomicValuation');
    const Learning = invoke('GameServer/Bot/AI/KnowledgeLearning');
    const losses = debug.deaths || (state.activity !== 'dead' && result.patch?.activity === 'dead' ? 1 : 0);
    const life = Valuation.progressStats(state, { timestamp, startedAt, kills: debug.wins, losses,
        lossHours: losses > 0 ? Valuation.liveDeathHours(invoke('GameServer/Bot/Economy/EconomyContext').basics(state, { timestamp }).deathHours) : 0,
        risky: !!state.stats?.pvpIntent, persona: invoke('GameServer/Bot/AI/BotPersona').of(state), knowledgeEnabled: Learning.knowledgeEnabled() });
    if (!(Number(debug.combatMs) > 0 || Number(debug.fights) > 0)) return life;
    const items = result.materialize?.items || [], afterInv = result.patch?.inventory;
    let lootAmounts = EMPTY_F64, lootPrices = EMPTY_F64;
    if (items.length) {
        lootAmounts = new Float64Array(items.length);
        lootPrices = new Float64Array(items.length);
        for (let i = 0; i < items.length; i++) { lootAmounts[i] = Number(items[i].amount || 0); lootPrices[i] = itemBuyPrice(items[i].selfId); }
    }
    let beforeAmounts = EMPTY_F64, afterAmounts = EMPTY_F64, consumablePricesArr = EMPTY_F64;
    if (afterInv) {
        const Shots = invoke('GameServer/Inventory/ShotStock');
        const ids = [...Shots.combatShotIds(Shots.planForState(state)), ...invoke('GameServer/Bot/AI/HealingPotionStock').POTION_IDS];
        beforeAmounts = new Float64Array(ids.length);
        afterAmounts = new Float64Array(ids.length);
        consumablePricesArr = new Float64Array(ids.length);
        for (let i = 0; i < ids.length; i++) {
            beforeAmounts[i] = Number(state.inventory?.[ids[i]]?.amount || 0);
            afterAmounts[i] = Number(afterInv[ids[i]]?.amount || 0);
            consumablePricesArr[i] = botPrice(ids[i]);
        }
    }
    const prior = Array.isArray(state.stats?.huntEfficiency) ? state.stats.huntEfficiency : [];
    const rates = Rates.profile(), classId = Roles.classIdOf(state), roundSpotId = spotId || debug.spotId;
    const clock = state.stats?.huntClock, purchase = state.stats?.lastBuffServicePurchase, stay = state.stats?.stay;
    const out = addon.botHuntEffRecordRound({
        prior: packEffRows(prior),
        classId: classId == null ? '' : String(classId),
        level: levelOf(state),
        hasPartyId: Boolean(state.party?.partyId),
        routeMode: typeof state.stats?.routeMode === 'string' ? state.stats.routeMode : undefined,
        activity: typeof state.activity === 'string' ? state.activity : undefined,
        rateExp: Number(rates.exp), rateAdena: Number(rates.adena), rateDrop: Number(rates.drop), rateSpoil: Number(rates.spoil),
        equipped: equippedList(state),
        spotId: roundSpotId == null ? undefined : String(roundSpotId),
        cycleMs: Math.max(0, Number(result.nextResolveAt || 0) - timestamp),
        exp: numFinite(exp),
        adena: Number(result.materialize?.adena || 0),
        kills: Number(debug.wins || 0),
        partyRosterIsNull: !debug.partyRoster,
        partyRoster: debug.partyRoster ? String(debug.partyRoster) : undefined,
        lootAmounts, lootPrices, beforeAmounts, afterAmounts, consumablePrices: consumablePricesArr,
        purchaseAt: Number(purchase?.at || 0), purchasePrice: Number(purchase?.price || 0),
        clockAt: Number(clock?.at || 0), clockCycleMs: Number(clock?.cycleMs || 0),
        clockOnSpot: Number(clock?.onSpot || 0), clockTotal: Number(clock?.total || 0),
        hotAt: Number(state.timing?.lastHotAt || 0), startedAt: Number(startedAt), timestamp: Number(timestamp),
        inParty: Boolean(state.party?.partyId || state.partyId),
        hasPrevStay: Boolean(stay),
        prevStaySpotId: typeof stay?.spotId === 'string' ? stay.spotId : undefined,
        prevStayKills: Number(stay?.kills || 0), prevStayNet: Number(stay?.net || 0),
        prevStayMs: Number(stay?.ms || 0), prevStayJudged: stay?.judged === true
    });
    const kept = out.keptIndices.map((i) => prior[i]);
    const huntEfficiency = out.next ? [formatEffRow(out.next), ...kept] : kept;
    const c = out.huntClock;
    const s = out.stay;
    return {
        ...life,
        huntEfficiency,
        huntClock: { at: c.at, cycleMs: c.cycleMs, onSpot: c.onSpot, total: c.total },
        stay: s ? { spotId: s.spotId ?? null, kills: s.kills, net: s.net, ms: s.ms, judged: s.judged } : null
    };
}

function sampledRows(state, timestamp, mode) {
    const rows = state.stats?.huntEfficiency;
    if (!Array.isArray(rows) || !rows.length) return [];
    return addon.botHuntEffSampledRows(packEffRows(rows), signature(state, mode), Number(timestamp)).map((i) => rows[i]);
}

function scores(state, timestamp = Date.now(), mode) {
    const rows = state.stats?.huntEfficiency;
    if (!Array.isArray(rows) || !rows.length) return new Map();
    return new Map(addon.botHuntEffScores(packEffRows(rows), signature(state, mode), Number(timestamp)).map((e) => [e.spotId, e.score]));
}

function bestIncome(rows, share = 1) {
    if (!rows?.length) return null;
    const b = addon.botHuntEffBestIncome(packEffRows(rows), Number(share));
    return b ? { spotId: b.spotId, perHour: b.perHour, perKill: b.perKill, expPerHour: b.expPerHour, moneyPerHour: b.moneyPerHour } : null;
}

function huntIncome(state, timestamp = Date.now(), mode, fits = null) {
    const sampled = sampledRows(state, timestamp, mode);
    const own = bestIncome(fits ? sampled.filter((row) => fits(row.spotId)) : sampled, onSpotShare(state));
    if (own?.perHour > 0) {
        if (fits && Diagnostics.active()) Diagnostics.count('hunt', 'fit',
            bestIncome(sampled, onSpotShare(state))?.spotId === own.spotId ? 'kept' : 'swap');
        return { ...own, source: 'own' };
    }
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    const rewardOptions = { spoilSkillLevel: require('../Economy/SpotRewardExpectation').spoilSkillLevel(state) };
    const tableRole = Table.roleFor(state), level = levelOf(state);
    const Shots = invoke('GameServer/Inventory/ShotStock');
    const shots = Shots.shotRows(Shots.planForState(state));
    const currentFits = !state.spotId || !fits || fits(state.spotId);
    const current = state.spotId && currentFits && Table.value(state.spotId, tableRole, level, shots, rewardOptions);
    const costs = consumablePrices(state);
    const ranked = (s) => Table.rankedIncome(tableRole, level, costs, -7, s, rewardOptions);
    let progress = current || Table.best(tableRole, level, shots);
    let row = current && netIncome(current, costs) > 0 ? current : incomeRow(state, costs);
    const rowUnfit = fits && row && !fits(row.spotId || state.spotId);
    const progressUnfit = fits && progress && !fits(progress.spotId || state.spotId);
    if (rowUnfit || progressUnfit) {
        const list = ranked(shots).length ? ranked(shots) : ranked(false);
        let earning = null, leveling = null;
        for (let at = 0; at < Math.min(list.length, FIT_CHECKS); at++) {
            const entry = list[at];
            if (!fits(entry.spotId)) continue;
            earning ||= entry;
            if (!leveling || entry.exp > leveling.exp) leveling = entry;
            if (!progressUnfit) break;
        }
        if (!earning) { Diagnostics.count('hunt', 'fit', 'none'); return huntIncome(state, timestamp, mode); }
        if (rowUnfit) row = earning;
        if (progressUnfit) progress = leveling;
        Diagnostics.count('hunt', 'fit', 'swap');
    } else if (fits) Diagnostics.count('hunt', 'fit', currentFits ? 'kept' : 'swap');
    if (!row) return { perHour: 0, perKill: 0, expPerHour: 0, moneyPerHour: 0, source: 'unavailable' };
    const income = netIncome(row, costs);
    return { perHour: income * onSpotShare(state), perKill: row.kills > 0 ? income / row.kills : 0,
        moneyPerHour: Number(row.adena || 0) + Number(row.loot || 0),
        expPerHour: (progress?.exp || 0) * onSpotShare(state), source: 'table',
        spotId: row.spotId || state.spotId, progressSpotId: progress?.spotId || state.spotId,
        useShots: row.useShots === false ? false : shots };
}

function incomeRow(state, costs = consumablePrices(state)) {
    const table = invoke('GameServer/Bot/AI/SpotValueTable');
    const rewardOptions = { spoilSkillLevel: require('../Economy/SpotRewardExpectation').spoilSkillLevel(state) };
    const tableRole = table.roleFor(state), level = levelOf(state);
    const Shots = invoke('GameServer/Inventory/ShotStock');
    const shots = Shots.shotRows(Shots.planForState(state));
    return table.rankedIncome(tableRole, level, costs, -7, shots, rewardOptions)[0]
        || table.rankedIncome(tableRole, level, costs, -7, false, rewardOptions)[0] || null;
}

function huntHour(hunt, state = {}) {
    if (Number(hunt?.perHour) > 0) return Number(hunt.perHour);
    const costs = consumablePrices(state), row = incomeRow(state, costs);
    return Math.max(1, row ? netIncome(row, costs) : 0);
}

function hourValue(state, timestamp = Date.now(), mode) {
    const hunt = huntIncome(state, timestamp, mode);
    const packetHour = !mode && Number(Packet.hourAdena(state.stats?.money));
    return { perHour: packetHour > 0 ? packetHour : huntHour(hunt, state), perKill: hunt.perKill, expPerHour: hunt.expPerHour, source: hunt.source };
}

function observe() {}
function resetLevelBands() {}

module.exports = { record, recordRound, disappoints, STAY_KILLS, scores, signature, situationOf, lootValue, hourValue, onSpotShare, observe,
    resetLevelBands, consumablePrices, netIncome, consumedCost, buffPurchaseCost, huntHour, huntIncome, incomeRow, estimate: huntIncome, sampledRows, bestIncome, MAX_SPOTS, MAX_AGE_MS, SERVER_STARTED_AT };
