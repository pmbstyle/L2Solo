'use strict';

// A cold bot's wish network is built in the worker when it projects a resolve.
// Main then commits that state and reads the worker's decision made on exactly
// that state instead of rebuilding the network on the main thread.
const FailureLog = require('../../../FailureLog');
const { isMainThread } = require('node:worker_threads');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const Packet = require('../Economy/StatsPacket');
const RestartDecision = require('./EconomyRestartDecision');
const Sections = require('../Economy/DecisionSections');
const Situations = require('../Situations');
const PurchaseFunding = require('../Economy/PurchaseFunding');
const EconomicValuation = require('../Economy/EconomicValuation');
const Trace = require('../DecisionTrace');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopColdEconDecKindCode', 'botPopColdEconDecKindFor', 'botPopColdEconDecCompactPack',
    'botPopColdEconDecCapturePack', 'botPopColdEconDecCardWithShot', 'botPopColdEconDecSameEconomicOutput',
    'botPopColdEconDecValidateCard', 'botPopColdEconDecWatch', 'botPopColdEconDecMaterials',
    'botPopColdEconDecWish', 'botPopColdEconDecUrgency', 'botPopColdEconDecClan',
    'botPopColdEconDecShotJson', 'botPopColdEconDecActivityJson', 'botPopColdEconDecPersonalUsefulness',
    'botPopColdEconDecPreparedCardWorth', 'botPopColdEconDecUsefulnessVersion', 'botPopColdEconDecHeldFor',
    'botPopColdEconDecProgressSince', 'botPopColdEconDecRemainingToOrder', 'botPopColdEconDecMaterialHunt',
    'botPopColdEconDecOwnItemOk', 'botPopColdEconDecValidEcho', 'botPopColdEconDecAdvisoryPubHolds'
])();

const SHOT_RECIPE_WATCH = 128 | 3;
const kindCode = kind => addon.botPopColdEconDecKindCode(kind === undefined ? undefined : typeof kind === 'string' ? kind : '__other__');
const kindFor = code => { const k = addon.botPopColdEconDecKindFor(typeof code === 'number' ? code : Number.NaN); return k == null ? undefined : k; };
const numOrNan = v => (typeof v === 'number' ? v : Number.NaN);

class CompactActivity {
    constructor(leaf) {
        this.activity = leaf.activity || null; this.spotId = leaf.spotId ?? null; this.npcId = leaf.npcId ?? null;
        this.itemId = Number(leaf.itemId || (typeof leaf.object === 'number' ? leaf.object : leaf.object?.itemId) || 0);
        this.amount = Number(leaf.amount || 0); this.price = Number(leaf.price || 0);
        if (leaf.unitPrice !== undefined && leaf.unitPrice !== null) this.unitPrice = Number(leaf.unitPrice);
        if (Number(leaf.r) > 0 && Number.isFinite(Number(leaf.r))) this.r = Number(leaf.r);
        if (leaf.heldAtDecision !== undefined && leaf.heldAtDecision !== null) this.heldAtDecision = Number(leaf.heldAtDecision);
        if (leaf.rootKey) this.rootKey = leaf.rootKey;
        if (leaf.town) this.town = leaf.town;
        if (leaf.sourceType) this.sourceType = leaf.sourceType;
        if (leaf.kind) this.kind = leaf.kind;
        if (leaf.recipeId) this.recipeId = leaf.recipeId;
        if (leaf.targetId) this.targetId = leaf.targetId;
        if (leaf.funding) this.funding = true;
        if (leaf.items) this.items = leaf.items.slice(0, 8).map(Number);
        if (leaf.bids?.length) this.bids = leaf.bids.slice(0, PurchaseFunding.STEP_BIDS).map(Number);
        if (leaf.weaponBridge === true) this.weaponBridge = true;
        if (leaf.activity === 'improving' && leaf.improvement) this.improvement = { ...leaf.improvement };
    }
}

const SHOT = 32768, URGENCY_SHOTS = 2, URGENCY_POTIONS = 3, MAX_BYTES = 800, MAX_SHOT_BYTES = 128;
const COMMAND_HEADER_BYTES = Buffer.byteLength(JSON.stringify(['00000000-0000-0000-0000-000000000000', 5, Number.MAX_SAFE_INTEGER]));
const MAX_SHOT_PAYLOAD_BYTES = MAX_SHOT_BYTES - COMMAND_HEADER_BYTES;
const activityJsonOf = leaf => leaf ? JSON.stringify([leaf.activity, leaf.spotId, leaf.npcId, leaf.kind, leaf.rootKey,
    leaf.itemId, leaf.amount, leaf.price, leaf.recipeId, leaf.targetId, leaf.funding, leaf.items, leaf.improvement,
    ...(leaf.bids?.length ? [leaf.heldAtDecision ?? null, leaf.town || null, leaf.sourceType || null,
        leaf.unitPrice ?? null, leaf.r ?? null, null, leaf.bids]
        : leaf.town || leaf.sourceType || leaf.unitPrice !== undefined || leaf.r !== undefined
        ? [leaf.heldAtDecision ?? null, leaf.town || null, leaf.sourceType || null, leaf.unitPrice ?? null,
            ...(leaf.r !== undefined ? [leaf.r] : [])]
        : leaf.heldAtDecision !== undefined ? [leaf.heldAtDecision] : [])]) : undefined;

class CompactDecision {
    constructor(updatedAt, echo, riskWeight, activity, data, flags) {
        this.echo = echo; this.data = data;
        const view = new DataView(data);
        if (updatedAt !== undefined) view.setFloat64(8, updatedAt, true);
        if (riskWeight !== undefined) view.setFloat64(16, riskWeight, true);
        if (flags !== undefined) view.setUint32(24, flags, true);
    }
    get activity() {
        const res = addon.botPopColdEconDecActivityJson(new Uint8Array(this.data));
        if (res == null) return null;
        const row = JSON.parse(res.json);
        return new CompactActivity({ activity: row[0], spotId: row[1], npcId: row[2], kind: row[3], rootKey: row[4],
            itemId: row[5], amount: row[6], price: row[7], recipeId: row[8], targetId: row[9], funding: row[10], items: row[11],
            improvement: row[12], heldAtDecision: row[13], town: row[14], sourceType: row[15], unitPrice: row[16], r: row[17], bids: row[19],
            ...(res.weaponBridge ? { weaponBridge: true } : {}) });
    }
    get updatedAt() { return new DataView(this.data).getFloat64(8, true); }
    get riskWeight() { return new DataView(this.data).getFloat64(16, true); }
    get flags() { return new DataView(this.data).getUint32(24, true); }
    set flags(value) { if (value !== this.flags) { this.data = this.data.slice(0); new DataView(this.data).setUint32(24, value, true); } }
    get stale() { return !!(this.flags & 1); }
    set stale(value) { this.flags = value ? this.flags | 1 : this.flags & ~1; }
    get held() { return !!(this.flags & 2); }
    set held(value) { this.flags = value ? this.flags | 2 : this.flags & ~2; }
    get near() { return !!(this.flags & 4); }
    set near(value) { this.flags = value ? this.flags | 4 : this.flags & ~4; }
    get counts() { return new DataView(this.data).getUint32(0, true); }
    get inputHash() { return new DataView(this.data).getUint32(4, true); }
    get usefulness() { return new Float32Array(this.data, 28, (this.counts & 63) * 2); }
    get watch() { return addon.botPopColdEconDecWatch(new Uint8Array(this.data)).map(r => [r.itemId, r.amount, r.worth, r.kindCode]); }
    get materials() { return addon.botPopColdEconDecMaterials(new Uint8Array(this.data)).map(r => [r.itemId, r.amount]); }
    get wish() { const w = addon.botPopColdEconDecWish(new Uint8Array(this.data)); return w != null ? [w.kind, w.amount, w.price] : null; }
    get urgency() { return addon.botPopColdEconDecUrgency(new Uint8Array(this.data)); }
    get clan() { const c = addon.botPopColdEconDecClan(new Uint8Array(this.data)); return c != null ? { horizonHours: c.horizonHours, huntPerHour: c.huntPerHour, plan: c.plan ?? null } : null; }
    get shot() { const s = addon.botPopColdEconDecShotJson(new Uint8Array(this.data), Boolean(this.stale || this.held)); return s != null ? JSON.parse(s) : null; }
}

function compact(record) {
    if (record.data instanceof ArrayBuffer) {
        const result = new CompactDecision(record.updatedAt, record.echo, record.riskWeight, null, record.data, record.flags);
        if (Object.hasOwn(record, 'stale')) result.stale = record.stale;
        if (Object.hasOwn(record, 'held')) result.held = record.held;
        return result;
    }
    const leaf = record.activity;
    const buf = addon.botPopColdEconDecCompactPack({
        echoJsonLen: Buffer.byteLength(JSON.stringify(record.echo ?? null)),
        updatedAt: record.updatedAt === undefined ? 0 : Number(record.updatedAt),
        riskWeight: record.riskWeight === undefined ? 0 : Number(record.riskWeight),
        inputHash: record.inputHash >>> 0,
        usefulnessPairs: Array.from(record.usefulness || [], Number),
        watch: (record.watch || []).slice(0, 8).map(r => ({ itemId: Number(r[0]), amount: Number(r[1]), worth: Number(r[2]), kindCode: Number(r[3]) >>> 0 })),
        materials: (record.materials || []).slice(0, 8).map(r => ({ itemId: Number(r[0]), amount: Number(r[1]) })),
        wish: record.wish ? { byte0: Number(record.wish[0]) >>> 0, amount: Number(record.wish[1]), price: Number(record.wish[2]) } : undefined,
        clan: record.clan ? { horizonHours: Number(record.clan.horizonHours), huntPerHour: Number(record.clan.huntPerHour),
            itemId: Number(record.clan.plan?.itemId || 0), valueHours: Number(record.clan.plan?.valueHours || 0) } : undefined,
        shotJson: record.shot ? JSON.stringify(record.shot) : undefined,
        activityJson: activityJsonOf(leaf), weaponBridge: leaf?.weaponBridge === true, maxShotPayloadBytes: MAX_SHOT_PAYLOAD_BYTES
    });
    return new CompactDecision(record.updatedAt, record.echo, record.riskWeight, leaf, buf.buffer);
}

function cardWithShot(before, shot) {
    if (!shot && !(before.counts & SHOT)) return before;
    const out = addon.botPopColdEconDecCardWithShot(new Uint8Array(before.data), Buffer.byteLength(JSON.stringify(before.echo ?? null)),
        shot ? JSON.stringify(shot) : undefined, MAX_SHOT_PAYLOAD_BYTES);
    return out != null ? compact({ echo: before.echo, data: out.buffer }) : null;
}

function stateEcho(state = {}) {
    const stats = state.stats || {};
    return [Number(stats.decisionSeq || 0), Number(stats.activityLeaf || 0), stats.wishFocus?.[0] ?? null];
}
function echoHolds(state, echo) {
    return Array.isArray(echo) && !buildWoken(state) && !Sections.decisionRefusal(state || {}, echo[0], echo[1], echo[2]);
}
const buildWoken = state => !!((Number(state?.stats?.woken) || 0) & Situations.BITS.build);
const validEcho = echo => Array.isArray(echo) && echo.length === 3
    && addon.botPopColdEconDecValidEcho(numOrNan(echo[0]), numOrNan(echo[1]), echo[2] === null, typeof echo[2] === 'string' ? echo[2] : undefined);

function heldFor(state, itemId) {
    return addon.botPopColdEconDecHeldFor(Number(state?.inventory?.[itemId]?.amount || 0), Number(state?.acceptedIncoming?.[itemId] || 0));
}
function progressSince(leaf, state, decided = state, itemId = leaf?.itemId) {
    const id = Number(itemId), hasHeld = leaf?.heldAtDecision !== undefined && leaf?.heldAtDecision !== null;
    return addon.botPopColdEconDecProgressSince(hasHeld, hasHeld ? Number(leaf.heldAtDecision) : 0,
        Number(state?.inventory?.[id]?.amount || 0), Number(state?.acceptedIncoming?.[id] || 0),
        Number(decided?.inventory?.[id]?.amount || 0), Number(decided?.acceptedIncoming?.[id] || 0));
}
function remainingToOrder(leaf, state, decided = state, itemId = leaf?.itemId) {
    const id = Number(itemId), hasHeld = leaf?.heldAtDecision !== undefined && leaf?.heldAtDecision !== null;
    return addon.botPopColdEconDecRemainingToOrder(Number(leaf?.amount), hasHeld, hasHeld ? Number(leaf.heldAtDecision) : 0,
        Number(state?.inventory?.[id]?.amount || 0), Number(state?.acceptedIncoming?.[id] || 0),
        Number(decided?.inventory?.[id]?.amount || 0), Number(decided?.acceptedIncoming?.[id] || 0));
}
function materialHunt(leaf) {
    return addon.botPopColdEconDecMaterialHunt(typeof leaf?.activity === 'string' ? leaf.activity : undefined,
        leaf?.funding === true, numOrNan(leaf?.itemId), numOrNan(leaf?.amount));
}
function heldAtDecisionOf(leaf, state) {
    const own = ownItem(leaf);
    return leaf?.heldAtDecision ?? (own === null ? undefined : heldFor(state, own));
}
function ownItem(leaf) {
    return addon.botPopColdEconDecOwnItemOk(typeof leaf?.activity === 'string' ? leaf.activity : undefined,
        leaf?.funding === true, numOrNan(leaf?.itemId), numOrNan(leaf?.amount),
        typeof leaf?.improvement?.kind === 'string' ? leaf.improvement.kind : undefined) ? leaf.itemId : null;
}

function capture(economy, state, seen = state) {
    const leaf = economy?.network?.activity || null, queue = economy?.network?.queue || [];
    const urgent = economy?.network?.gap || queue.find(row => row.key === economy?.network?.focus?.[0]) || queue[0];
    const wish = queue.find(row => row.key === leaf?.rootKey) || null;
    const missingPairs = [];
    const visit = (plan, depth = 0) => {
        if (!plan || depth > 8) return;
        if (plan.kind === 'craft' || plan.improvement) for (const row of plan.requirements || []) {
            const gap = Math.max(0, Number(row.plan?.missingAmount || 0));
            if (row.key?.startsWith('item:') && row.amount > 0 && gap > 0) missingPairs.push({ id: Number(row.key.slice(5)), value: gap });
        }
        for (const row of plan.requirements || []) visit(row.plan, depth + 1);
    };
    if (economy?.network?.quantityPrepared) for (const row of queue) visit(row.plan);
    const activity = leaf ? new CompactActivity(leaf) : null;
    const held = activity ? heldAtDecisionOf(activity, seen) : undefined;
    if (held !== undefined) activity.heldAtDecision = held;
    if (activity?.activity === 'shopping') PurchaseFunding.stampRatio(activity, wish);
    let clan = null;
    if (Number(state?.stats?.clanId) > 0 && economy?.hunt) {
        const horizonHours = economy.horizonHours ?? EconomicValuation.stageHours(state, economy.hunt.expPerHour, economy.persona);
        const itemId = Number(state.stats.equipmentPlan?.target?.selfId || 0);
        let valueHours = itemId ? Math.max(0, Number(economy.itemUsefulness(itemId)) || 0) : 0;
        if (itemId && !valueHours) {
            const item = invoke('GameServer/Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, itemId);
            if (item?.etc?.slot) {
                const gain = invoke('GameServer/Bot/Economy/WishProviders').gearGain(state, item, economy.timestamp);
                valueHours = Math.max(0, (gain.attack + gain.defence * economy.deathHours) * horizonHours);
            }
        }
        clan = { horizonHours, huntPerHour: economy.hunt.perHour, plan: itemId ? { itemId, valueHours } : null };
    }
    const demandPairs = [];
    for (const [k, v] of economy?.network?.demands || []) if (k.startsWith('item:') && v > 0) demandPairs.push({ id: Number(k.slice(5)), value: Number(v) });
    const echo = economy?.network ? [Number(economy.network.decisionSeq || 0), Number(economy.network.activityLeaf || 0),
        economy.network.focus?.[0] ?? null] : stateEcho(state);
    const updatedAt = Number(state?.updatedAt || 0), riskWeight = Number(economy?.riskWeight) || 0;
    const buf = addon.botPopColdEconDecCapturePack({
        echoJsonLen: Buffer.byteLength(JSON.stringify(echo ?? null)), updatedAt, riskWeight, inputKey: String(economy?.inputKey || ''),
        urgentKey: typeof urgent?.key === 'string' ? urgent.key : undefined, wishPresent: Boolean(wish),
        wishKindPresent: wish?.object?.kind !== undefined,
        wishKind: typeof wish?.object?.kind === 'string' ? wish.object.kind : wish?.object?.kind === undefined ? undefined : '__other__',
        wishAmount: Number(wish?.object?.amount || 0), wishPrice: Number(wish?.price || 0),
        projectionPairs: [...(economy?.projection?.values || [])].map(([id, value]) => ({ id: Number(id), value: Number(value) })),
        demandPairs,
        watchList: (economy?.watchList || []).map(row => ({
            itemId: Number(row.itemId), amount: Number(row.amount), worth: Number(row.worth), valueHours: Number(row.valueHours),
            kindPresent: row.kind !== undefined,
            kind: typeof row.kind === 'string' ? row.kind : row.kind === undefined ? undefined : '__other__',
            shotRecipeInvestment: row.shotRecipeInvestment === true
        })),
        missingPairs,
        filledPairs: [...(economy?.network?.filled || [])].map(([id, value]) => ({ id: Number(id), value: Number(value) })),
        clan: clan ? { horizonHours: Number(clan.horizonHours), huntPerHour: Number(clan.huntPerHour),
            itemId: Number(clan.plan?.itemId || 0), valueHours: Number(clan.plan?.valueHours || 0) } : undefined,
        shotJson: economy?.shot ? JSON.stringify(economy.shot) : undefined,
        activityJson: activityJsonOf(activity), weaponBridge: activity?.weaponBridge === true, maxShotPayloadBytes: MAX_SHOT_PAYLOAD_BYTES
    });
    const decision = new CompactDecision(updatedAt, echo, riskWeight, activity, buf.buffer);
    if (Diagnostics.active()) Diagnostics.count('ready_card', 'build', 'decision_pack');
    if (Trace.detailed(state?.characterId)) Trace.detail({ owner: state.characterId,
        caller: 'cold_decision_capture', trigger: 'decision_pack', phase: 'decision_preparation',
        reason: 'prepared_card', inputHash: decision.inputHash, revision: state.simulation?.revision,
        decisionSeq: economy?.network?.decisionSeq, activityLeaf: economy?.network?.activityLeaf,
        wishKey: activity?.rootKey, item: activity?.itemId, planned: activity?.amount,
        owned: activity?.heldAtDecision, quote: activity?.price, town: activity?.town,
        source: activity?.sourceType || activity?.kind, npcId: activity?.npcId, recipeId: activity?.recipeId });
    return decision;
}

function personalUsefulness(value, state, understanding, enabled, id) {
    return addon.botPopColdEconDecPersonalUsefulness(Number(value), state?.characterId == null ? '' : String(state.characterId),
        id == null ? '' : String(id), Number(understanding ?? 0.3), Boolean(enabled));
}
function preparedCardWorth(decision, id, state, moneyPrice, understanding, enabled) {
    if (!decision || decision.stale || !(moneyPrice > 0) || !decision.data) return Number.NaN;
    return addon.botPopColdEconDecPreparedCardWorth(new Uint8Array(decision.data), Number(id), Number(moneyPrice),
        state?.characterId == null ? '' : String(state.characterId), id == null ? '' : String(id),
        Number(understanding ?? 0.3), Boolean(enabled));
}
function usefulnessVersion(decision) {
    if (!decision) return null;
    const out = addon.botPopColdEconDecUsefulnessVersion(true, Boolean(decision.stale),
        decision.data instanceof ArrayBuffer ? new Uint8Array(decision.data) : undefined);
    return out.kind === 'none' ? 'none' : out.kind === 'null' ? null : out.hash;
}

let basicsKeys = null;
const PERSONAL = new Set(['persona', 'price', 'timestamp']);
function view(state, decision, deps = {}, preparedBase = null) {
    const board = deps.board || (isMainThread ? invoke('GameServer/AfkTrade/AfkTradeService').boardIndex() : null);
    const timestamp = Number(deps.timestamp || Date.now());
    const baseDeps = deps.board === board && deps.timestamp === timestamp ? deps : { ...deps, board, timestamp };
    let base = preparedBase, light = null;
    const personal = () => base || (light ||= invoke('GameServer/Bot/Economy/EconomyContext').personal(state, baseDeps));
    const basics = () => {
        if (base) return base;
        base = invoke('GameServer/Bot/Economy/EconomyContext').basics(state, baseDeps);
        basicsKeys ||= Object.keys(base);
        return base;
    };
    const packet = state.stats?.money, valid = Packet.hasMoney(packet);
    if (!valid || !basicsKeys) basics();
    const hourAdena = valid ? Number(Packet.hourAdena(packet)) : base.hourAdena;
    const moneyPrice = valid ? Number(Packet.moneyPrice(packet)) : hourAdena > 0 ? 1 / hourAdena : 0;
    const known = id => {
        const pairs = decision?.usefulness || [];
        for (let i = 0; i < pairs.length; i += 2) if (pairs[i] === Number(id)) return pairs[i + 1];
        return null;
    };
    const enabled = deps.knowledgeEnabled ?? invoke('GameServer/Bot/AI/KnowledgeLearning').knowledgeEnabled();
    const certified = new Map((decision?.watch || []).filter(row => row[3] === SHOT_RECIPE_WATCH).map(row => [row[0], row[2]]));
    const itemUsefulness = id => certified.has(Number(id)) ? certified.get(Number(id)) * moneyPrice
        : personalUsefulness(known(id) || 0, state, personal().persona.understanding, enabled, id);
    const activity = decision?.activity || null;
    const wish = decision?.wish ? { object: { kind: kindFor(decision.wish[0]), amount: decision.wish[1] }, price: decision.wish[2] } : null;
    const publishedHorizon = () => Packet.gapHorizonHours(state.stats?.kitRates);
    const gapHorizonHours = () => !decision?.urgency ? 0 : Number.isFinite(publishedHorizon()) ? publishedHorizon()
        : decision.urgency === URGENCY_SHOTS || decision.urgency === URGENCY_POTIONS ? 0
            : EconomicValuation.stageHours(state, basics().hunt.expPerHour, basics().persona);
    let kit = preparedBase;
    const kitOf = () => kit ||= invoke('GameServer/Bot/Economy/EconomyContext').keptKit(state, baseDeps);
    const own = { state, hourAdena, moneyPrice, refillReserve: valid ? Number(Packet.refillReserve(packet)) : base.refillReserve,
        board, network: { activity }, activity, wish,
        watchList: (decision?.watch || []).map(row => ({ itemId: row[0], amount: row[1], worth: row[2], kind: kindFor(row[3]),
            ...(row[3] === SHOT_RECIPE_WATCH ? { shotRecipeInvestment: true } : {}) })),
        materials: decision?.materials || [], inputHash: decision?.inputHash || 0, decided: !!decision,
        itemUsefulness, worth: id => certified.has(Number(id)) ? certified.get(Number(id))
            : known(id) !== null && moneyPrice > 0 ? itemUsefulness(id) / moneyPrice : personal().price(id),
        stock: kind => kitOf().stock(kind), kitCost: (id, unitPrice) => kitOf().kitCost(id, unitPrice) };
    if (base) return { ...base, ...own, gapHorizonHours: gapHorizonHours() };
    const economy = {};
    const lazy = (key, get) => Object.defineProperty(economy, key, { enumerable: true, configurable: true, get,
        set: value => { Object.defineProperty(economy, key, { value, writable: true, enumerable: true, configurable: true }); } });
    for (const key of basicsKeys) if (!Object.hasOwn(own, key)) lazy(key, () => (PERSONAL.has(key) ? personal() : basics())[key]);
    Object.assign(economy, own);
    lazy('gapHorizonHours', () => (economy.gapHorizonHours = gapHorizonHours()));
    return economy;
}
function nearView(state, decision, deps = {}) {
    const economy = view(state, decision, deps);
    economy.worth = id => economy.moneyPrice > 0 ? economy.itemUsefulness(id) / economy.moneyPrice : null;
    return economy;
}
function economyFor(state, deps = {}) {
    if (!isMainThread) return invoke('GameServer/Bot/Economy/EconomyContext').forState(state, deps);
    if (state?.phase === 'cold') return view(state,
        (deps.decisions || invoke('GameServer/Bot/Population/ColdSimulationCoordinator').economyDecisions).decided(state), deps);
    const World = invoke('GameServer/World/World');
    const session = World.registeredActorById(state?.characterId)?.session;
    return session?.actor && World.isBotSession(session) ? invoke('GameServer/Bot/AI/DecisionEvents').held(session) : nearView(state, null, deps);
}
function advisory(economy, state, activity = state.activity) {
    const card = capture(economy, state), eventProof = economy?.eventProof?.() || null;
    const Economy = eventProof ? invoke('GameServer/Bot/Economy/EconomyContext') : null;
    const packet = economy?.statsPacket, diagnostic = Diagnostics.active();
    if (!eventProof) { if (diagnostic) Diagnostics.count('card', 'drop', 'no_proof'); return null; }
    if (diagnostic) {
        const total = card.data.byteLength;
        Diagnostics.count('card', 'size', total <= 2048 ? 'le2k' : total <= 4096 ? '2-4k' : total <= 8192 ? '4-8k' : '8k+');
        if (total > MAX_BYTES) Diagnostics.count('card', 'drop', 'oversize_card');
    }
    if (card.data.byteLength > MAX_BYTES) return null;
    const accepted = { card, eventProof, characterId: Number(state.characterId), decisionSeq: packet ? Number(packet.decisionSeq || 0) : undefined,
        activityLeaf: packet ? Number(packet.activityLeaf || 0) : undefined,
        focus: packet ? packet.wishFocus?.[0] ?? null : undefined, baseline: packet?.wishSections,
        decided: packet ? { wishFocus: packet.wishFocus, dormantWishes: packet.dormantWishes, craftHold: packet.craftHold } : null,
        activity, mp: Number(state.vitals?.mp), preparedMp: Number(state.vitals?.mp) };
    const restartProof = Economy.restartEventProof(eventProof, accepted);
    accepted.saved = restartProof ? RestartDecision.encode({ ...accepted, eventProof: restartProof },
        Sections.baselineIdentity(accepted.baseline)) : null;
    if (diagnostic) Diagnostics.count('card', 'restart', accepted.saved ? 'armed' : restartProof ? 'oversize' : 'unarmed');
    if (packet) packet.wishAdvisory = accepted.saved;
    if (publishedPacket(state, packet)) state.stats.wishAdvisory = accepted.saved;
    return accepted;
}
function restoreAdvisory(state, timestamp = Date.now()) {
    const baseline = state.stats?.wishSections;
    const decoded = RestartDecision.decode(state.stats?.wishAdvisory, timestamp, MAX_BYTES, Number(state.characterId),
        baseline, Sections.baselineIdentity(baseline));
    if (!decoded) return null;
    if (Buffer.byteLength(JSON.stringify({ wishAdvisory: decoded.saved })) > RestartDecision.MAX_BYTES) return null;
    if (Sections.decisionRefusal(state, decoded.decisionSeq, decoded.activityLeaf, decoded.focus)) return null;
    const { data, ...accepted } = decoded;
    const card = readAdvisoryCard({ echo: [decoded.decisionSeq, decoded.activityLeaf, decoded.focus], data });
    if (!card) return null;
    const eventProof = invoke('GameServer/Bot/Economy/EconomyContext').restoreEventProof(accepted.eventProof, { ...accepted, card });
    if (!eventProof) { if (Diagnostics.active()) Diagnostics.count('card', 'drop', 'restart_prefix'); return null; }
    if (card.activity === null && (accepted.activityLeaf !== 0 || eventProof.activity !== null)) return null;
    if (Diagnostics.active()) Diagnostics.count('card', 'restart', 'candidate');
    return { ...accepted, eventProof, card, preparedMp: accepted.mp };
}
function publishedPacket(state, packet) {
    if (!packet?.wishSections || state.stats?.wishSections !== packet.wishSections) return false;
    return !Sections.decisionRefusal(state, Number(packet.decisionSeq || 0), Number(packet.activityLeaf || 0), packet.wishFocus?.[0] ?? null);
}
function readAdvisoryCard(record) {
    try {
        if (!validEcho(record?.echo)) return null;
        const data = record.data instanceof ArrayBuffer ? record.data : RestartDecision.cardData(record.data, MAX_BYTES);
        if (!data || !addon.botPopColdEconDecValidateCard(new Uint8Array(data))) return null;
        const card = compact({ echo: record.echo.slice(), data });
        const activity = card.activity;
        if (activity !== null && !activity?.activity) return null;
        void card.usefulness; void card.watch; void card.materials; void card.shot;
        return card;
    } catch (error) { FailureLog.note('economy.codec:advisory_card', error); return null; }
}
function advisoryMatches(state, accepted, carried = false) {
    if (!accepted || accepted.characterId !== Number(state?.characterId)) return false;
    return !Sections.decisionRefusal(state, accepted.decisionSeq, accepted.activityLeaf, accepted.focus)
        || pendingCommit(state, accepted, carried);
}
const unlanded = (state, accepted) => !!accepted?.decided && Number(state?.stats?.decisionSeq || 0) === accepted.decisionSeq - 1;
function pendingCommit(state, accepted, carried) { return carried === true && unlanded(state, accepted); }
function noteDropped(state, accepted) {
    if (Diagnostics.active() && unlanded(state, accepted)) Diagnostics.count('card', 'drop', 'commit_unlanded');
}
function advisoryPublicationHolds(state, advice, previous = null, carried = false) {
    return addon.botPopColdEconDecAdvisoryPubHolds(advisoryMatches(state, advice, carried),
        Number(previous?.baseline?.at), Number(advice?.baseline?.at), Number(state?.updatedAt || 0),
        Number(advice?.card?.updatedAt), Number(state?.stats?.wishSections?.at));
}
function refusal(state, accepted, deps = {}, options = {}) {
    if (!accepted || !accepted.card) return 'no_card';
    if (accepted.characterId !== undefined && accepted.characterId !== Number(state.characterId)) return 'no_card';
    if (!accepted.baseline) return 'no_sections';
    if (!accepted.eventProof) return 'no_card';
    const Economy = invoke('GameServer/Bot/Economy/EconomyContext');
    const leaf = accepted.card.activity;
    const completedNull = leaf === null && accepted.activityLeaf === 0 && accepted.eventProof.activity === null;
    if (!leaf && !completedNull) {
        if (Diagnostics.active()) Diagnostics.count('card', 'leaf_kind_check', 'none');
        return 'leaf_kind';
    }
    const identity = Economy.proofIdentity(state, accepted.eventProof, leaf);
    if (identity && !(identity === 'decision_seq' && pendingCommit(state, accepted, options.carried))) return identity;
    if (state.incomingPending) return 'incoming';
    if (Situations.reactive(state) && !Economy.heldBuild(state, deps)) return 'no_held';
    if (!options.afterResult && state.activity === 'traveling'
        && !invoke('GameServer/Bot/Population/BackgroundResolver').travelRecord(state.stats.travel)) return 'travel_record';
    return '';
}
function canReuse(state, accepted, deps = {}, options = {}) { return !refusal(state, accepted, deps, options); }
function refreshAdvisory(state, accepted, deps = {}, options = {}) {
    const refused = refusal(state, accepted, deps, options);
    if (refused) { options.why?.push(refused); return null; }
    const decision = compact({ data: accepted.card.data.slice(0), updatedAt: Number(state.updatedAt || 0),
        echo: [accepted.decisionSeq, accepted.activityLeaf, accepted.focus], flags: 0 });
    const economy = view(state, decision, deps);
    economy.inputKey = String(decision.inputHash);
    economy.served = true;
    economy.shot = decision.shot;
    economy.wallet = PurchaseFunding.budget(state, deps.buyOrderEscrow);
    const pending = pendingCommit(state, accepted, options.carried);
    if (pending && Diagnostics.active()) Diagnostics.count('card', 'pending', 'served');
    const held = pending ? { ...accepted.decided, decisionSeq: accepted.decisionSeq,
        activityLeaf: accepted.activityLeaf } : state.stats;
    economy.statsPacket = { wishFocus: held.wishFocus, dormantWishes: held.dormantWishes, craftHold: held.craftHold,
        decisionSeq: held.decisionSeq, activityLeaf: held.activityLeaf, money: state.stats.money,
        kitRates: state.stats.kitRates, dangerPrice: state.stats.dangerPrice, wishSections: accepted.baseline,
        wishAdvisory: accepted.saved || null };
    Situations.decided(state.stats, 'build', { caller: deps.caller || 'card', served: true });
    Object.assign(economy.network, { focus: held.wishFocus, dormant: held.dormantWishes,
        decisionSeq: held.decisionSeq, activityLeaf: held.activityLeaf });
    Object.defineProperty(economy, 'eventProof', { value: () => accepted.eventProof });
    return { economy, decision, advisory: { ...accepted, card: decision } };
}
function sameEconomicOutput(before, after) {
    return addon.botPopColdEconDecSameEconomicOutput(new Uint8Array(before.data), new Uint8Array(after.data));
}
function current(state, entry) {
    return !!entry && !entry.stale && (state?.phase === 'hot' || entry.updatedAt === Number(state?.updatedAt || 0) && echoHolds(state, entry.echo));
}
function stepLeaf(plan) {
    if (plan?.economy) return plan.economy.network?.activity ?? null;
    return plan?.economyDecision ? compact(plan.economyDecision).activity : null;
}
function told(state, card, previous) {
    if (state?.phase !== 'cold' || !previous || previous.near || card.echo?.[0] === previous.echo?.[0]) return;
    invoke('GameServer/Bot/AI/BotClanChat').onDecision(state, card, previous);
}
class ColdEconomyDecisions {
    constructor() {
        this.byId = new Map();
        this.hits = Diagnostics.active() ? 0 : null;
        this.misses = Diagnostics.active() ? 0 : null;
    }
    accept(characterId, decision, committed = null, state = null) {
        const id = Number(characterId);
        if (!id) return;
        const incoming = decision ? compact(decision) : null;
        const bagChanged = !!committed?.settled || !!committed?.pkDrops?.length;
        if (Diagnostics.active() && incoming && Number.isFinite(Number(incoming.updatedAt))) {
            const previous = this.byId.get(id);
            Diagnostics.count('ready_card', 'publication', !previous ? 'first_card'
                : previous.updatedAt === incoming.updatedAt ? 'same_clock' : 'updated_at');
            const same = previous ? sameEconomicOutput(previous, incoming) : null;
            Diagnostics.count('ready_card', same === null ? 'comparison_unavailable' : same ? 'unchanged' : 'changed',
                same === null ? previous ? 'wide_packet' : 'not_retained' : 'economic_output');
            if (Trace.detailed(id)) {
                const activity = incoming.activity;
                Trace.detail({ owner: id, caller: 'cold_decision_accept', phase: 'decision_publication',
                    trigger: bagChanged ? 'native_bag_changed' : 'state_publication',
                    reason: same === null ? 'comparison_unavailable' : same ? 'economic_output_unchanged' : 'economic_output_changed',
                    inputHash: incoming.inputHash, wishKey: activity?.rootKey, item: activity?.itemId,
                    planned: activity?.amount, quote: activity?.price, source: activity?.sourceType || activity?.kind,
                    town: activity?.town, npcId: activity?.npcId, recipeId: activity?.recipeId });
            }
        }
        if (incoming && Number.isFinite(Number(incoming.updatedAt))) {
            const card = incoming;
            card.stale = bagChanged || buildWoken(state);
            const previous = this.byId.get(id);
            this.byId.set(id, card);
            told(state, card, previous);
        } else if (this.byId.has(id)) this.byId.get(id).stale = true;
        return incoming;
    }
    decided(state) {
        const diagnostic = Diagnostics.active();
        if (diagnostic) Diagnostics.count('ready_card', 'request');
        const decision = this.byId.get(Number(state?.characterId));
        if (this.matches(state, decision)) {
            if (diagnostic) { this.hits += 1; Diagnostics.count('ready_card', 'hit', decision.held ? 'held_command' : 'same_inputs'); }
            return decision;
        }
        if (diagnostic) {
            this.misses += 1;
            Diagnostics.count('ready_card', 'miss', !decision ? 'not_published' : decision.stale ? 'stale_card'
                : decision.updatedAt !== Number(state?.updatedAt || 0) ? 'state_publication' : 'input_dependency_changed');
        }
        return null;
    }
    matches(state, decision) { return !!decision && (decision.held || current(state, decision)); }
    acceptNear(characterId, decision) { const card = this.accept(characterId, decision); if (card) card.near = true; return card; }
    inspect(state) { return this.byId.get(Number(state?.characterId)) || null; }
    activity(state) { return this.decided(state)?.activity || null; }
    hold(id, decision, state = null) {
        if (!decision) return;
        const card = compact(decision); card.held = true;
        const previous = this.byId.get(Number(id));
        this.byId.set(Number(id), card);
        told(state, card, previous);
    }
    release(id, moved = true) { const decision = this.byId.get(Number(id)); if (decision) { decision.held = false; decision.stale ||= moved; } }
    forget(id) { if (this.byId.delete(Number(id)) && Diagnostics.active()) Diagnostics.count('ready_card', 'eviction', 'owner_release'); }
    size() { return this.byId.size; }
    clanNumbers(id) { const entry = this.byId.get(Number(id)), clan = entry?.clan; return clan ? { ...clan, updatedAt: entry.updatedAt } : null; }
    clear() { if (Diagnostics.active() && this.byId.size) Diagnostics.count('ready_card', 'eviction', 'reset', this.byId.size); this.byId.clear(); }
}

module.exports = { stepLeaf, personalUsefulness, preparedCardWorth, usefulnessVersion, capture, heldFor, heldAtDecisionOf, progressSince, remainingToOrder, materialHunt, ownItem, stateEcho, echoHolds, CompactActivity, ColdEconomyDecisions, economyFor, view, nearView, advisory, restoreAdvisory, readAdvisoryCard, advisoryPublicationHolds, noteDropped, sameEconomicOutput, current, canReuse, refusal, refreshAdvisory, cardWithShot, kindCode, kindFor, compact,
    MAX_BYTES, MAX_SHOT_BYTES, COMMAND_HEADER_BYTES, MAX_SHOT_PAYLOAD_BYTES };
