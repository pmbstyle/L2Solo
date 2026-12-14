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
    'botHuntEffSituationOf', 'botHuntEffSignature', 'botHuntEffLootValue',
    'botHuntEffNetIncome', 'botHuntEffConsumedCost', 'botHuntEffRecord',
    'botHuntEffNextClock', 'botHuntEffOnSpotShare', 'botHuntEffStayOf',
    'botHuntEffDisappoints', 'botHuntEffBuffPurchaseCost',
    'botHuntEffSampledRows', 'botHuntEffScores', 'botHuntEffBestIncome'
])();

const MAX_SPOTS = 8;
const MAX_AGE_MS = 6 * 60 * 60 * 1000;
const STAY_KILLS = 50;
const FIT_CHECKS = 32;
const numFinite = (v) => (typeof v === 'number' ? v : NaN);
const levelOf = (state) => Number(state.fetchLevel?.() || state.level || state.stats?.level || 1);
const botPrice = (id) => Math.max(0, Number(StaticMerchantPricing.botBuyPrice(id)) || 0);

const packEffRows = (rows) => rows.map((r) => ({
    spotId: r.spotId ? String(r.spotId) : '',
    signature: typeof r.signature === 'string' ? r.signature : '',
    at: Number(r.at),
    samples: Number(r.samples || 0),
    exp: numFinite(r.exp),
    cycleMs: numFinite(r.cycleMs),
    adena: numFinite(r.adena),
    loot: numFinite(r.loot),
    costs: Number(r.costs),
    kills: numFinite(r.kills),
    partyRosterIsNull: r.partyRoster === null,
    partyRoster: typeof r.partyRoster === 'string' ? r.partyRoster : undefined
}));

function situationOf(state, mode) {
    return addon.botHuntEffSituationOf(
        mode ? String(mode) : undefined,
        Boolean(state.party?.partyId),
        typeof state.stats?.routeMode === 'string' ? state.stats.routeMode : undefined,
        typeof state.activity === 'string' ? state.activity : undefined
    );
}

function signature(state, mode) {
    const inventory = state.inventory || {};
    const items = Array.isArray(inventory) ? inventory : Object.values(inventory);
    const equipped = [];
    for (const item of items) {
        if (item.equipped || Number(item.equippedCount) > 0) equipped.push(`${item.selfId}:${item.enchant || 0}`);
    }
    const rates = Rates.profile(), classId = Roles.classIdOf(state);
    return addon.botHuntEffSignature(
        classId == null ? '' : String(classId),
        levelOf(state),
        situationOf(state, mode),
        Number(rates.exp), Number(rates.adena), Number(rates.drop), Number(rates.spoil),
        equipped
    );
}

function lootValue(items = []) {
    if (!items.length) return 0;
    const amounts = new Float64Array(items.length), prices = new Float64Array(items.length);
    for (let i = 0; i < items.length; i++) {
        const item = items[i];
        amounts[i] = Number(item.amount || 0);
        prices[i] = Number(item.selfId) === 57 ? 1
            : NpcSellRules.npcBuyPrice(Number(ItemTemplateIndex.find(DataCache.items, item.selfId)?.template?.price || 0));
    }
    return addon.botHuntEffLootValue(amounts, prices);
}

function consumablePrices(state, price = botPrice) {
    const shots = invoke('GameServer/Inventory/ShotStock').planForState(state);
    const potion = invoke('GameServer/Bot/AI/HealingPotionStock').purchasePotionFor(state);
    return { shots: Math.max(0, Number(price(shots.selfId)) || 0), potions: Math.max(0, Number(price(potion.selfId)) || 0) };
}

const netIncome = (row, costs) => addon.botHuntEffNetIncome(
    Number(row.adena || 0), Number(row.loot || 0), Number(row.shots || 0), Number(row.potions || 0),
    Number(costs.shots), Number(costs.potions)
);

function consumedCost(state, after) {
    if (!after) return 0;
    const Shots = invoke('GameServer/Inventory/ShotStock');
    const ids = [...Shots.combatShotIds(Shots.planForState(state)), ...invoke('GameServer/Bot/AI/HealingPotionStock').POTION_IDS];
    const beforeArr = new Float64Array(ids.length), afterArr = new Float64Array(ids.length), priceArr = new Float64Array(ids.length);
    for (let i = 0; i < ids.length; i++) {
        const id = ids[i];
        beforeArr[i] = Number(state.inventory?.[id]?.amount || 0);
        afterArr[i] = Number(after[id]?.amount || 0);
        priceArr[i] = botPrice(id);
    }
    return addon.botHuntEffConsumedCost(beforeArr, afterArr, priceArr);
}

function record(state, { spotId, cycleMs, exp = 0, adena = 0, loot = 0, costs = 0, kills = 0, partyRoster = null, timestamp = Date.now() }) {
    const prior = Array.isArray(state.stats?.huntEfficiency) ? state.stats.huntEfficiency : [];
    const key = signature(state);
    const opposite = signature(state, situationOf(state) === 'solo' ? 'party' : 'solo');
    const res = addon.botHuntEffRecord(
        packEffRows(prior), key, opposite, spotId ? String(spotId) : '',
        Number(cycleMs), numFinite(exp), Number(adena), Number(loot), Number(costs), Number(kills),
        partyRoster === null, typeof partyRoster === 'string' ? partyRoster : undefined, Number(timestamp)
    );
    const kept = res.keptIndices.map((i) => prior[i]);
    if (!res.next) return kept;
    const n = res.next;
    return [{
        spotId: n.spotId, signature: n.signature, at: n.at, samples: n.samples, exp: n.exp, cycleMs: n.cycleMs,
        adena: n.adena, loot: n.loot, costs: n.costs, kills: n.kills,
        partyRoster: n.partyRosterIsNull ? null : (n.partyRoster ?? null), source: n.source
    }, ...kept];
}

function nextClock(state, timestamp, cycleMs, startedAt) {
    const clock = state.stats?.huntClock;
    const c = addon.botHuntEffNextClock(
        Number(clock?.at || 0), Number(clock?.cycleMs || 0), Number(clock?.onSpot || 0), Number(clock?.total || 0),
        Number(state.timing?.lastHotAt || 0), Number(timestamp), Number(cycleMs), Number(startedAt)
    );
    return { at: c.at, cycleMs: c.cycleMs, onSpot: c.onSpot, total: c.total };
}

function onSpotShare(state) {
    const clock = state?.stats?.huntClock;
    return addon.botHuntEffOnSpotShare(Number(clock?.onSpot || 0), Number(clock?.total || 0));
}

function stayOf(state, round) {
    const stay = state.stats?.stay;
    const res = addon.botHuntEffStayOf(
        Boolean(state.party?.partyId || state.partyId),
        round.spotId == null ? undefined : String(round.spotId),
        Number(round.kills), Number(round.adena), Number(round.loot), Number(round.costs), Number(round.cycleMs),
        typeof stay?.spotId === 'string' ? stay.spotId : undefined,
        Number(stay?.kills || 0), Number(stay?.net || 0), Number(stay?.ms || 0), stay?.judged === true, Boolean(stay)
    );
    return res ? { spotId: res.spotId ?? null, kills: res.kills, net: res.net, ms: res.ms, judged: res.judged } : null;
}

const disappoints = (stay, earning) => addon.botHuntEffDisappoints(
    Boolean(stay), Boolean(stay?.judged), Number(stay?.kills), Number(stay?.ms), Number(stay?.net),
    typeof stay?.spotId === 'string' ? stay.spotId : undefined,
    earning?.spotId ? String(earning.spotId) : undefined, Number(earning?.expected)
);

function buffPurchaseCost(state, timestamp) {
    const purchase = state.stats?.lastBuffServicePurchase;
    return addon.botHuntEffBuffPurchaseCost(
        Number(purchase?.at || 0), Number(purchase?.price || 0), Number(state.stats?.huntClock?.at || 0), Number(timestamp)
    );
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
    const cycleMs = Math.max(0, Number(result.nextResolveAt || 0) - timestamp);
    const huntClock = nextClock(state, timestamp, cycleMs, startedAt);
    const round = { spotId: spotId || debug.spotId, cycleMs, exp, timestamp,
        adena: Number(result.materialize?.adena || 0), loot: lootValue(result.materialize?.items || []),
        costs: consumedCost(state, result.patch?.inventory) + buffPurchaseCost(state, timestamp),
        kills: Number(debug.wins || 0), partyRoster: debug.partyRoster || null,
        share: onSpotShare({ stats: { huntClock } }) };
    return { ...life, huntEfficiency: record(state, round), huntClock, stay: stayOf(state, round) };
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
