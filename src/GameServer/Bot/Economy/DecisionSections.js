'use strict';

// Thin JS facade over Rust `l2-bot-economy-core::decision_sections` via `l2-napi`.
const FailureLog = require('../../../FailureLog');
const PurchaseFunding = require('./PurchaseFunding');
const ClanSupply = require('../../Clan/ClanSupplyPolicy');
const Stall = require('../AI/GearStall');
const CombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const ShotStock = invoke('GameServer/Inventory/ShotStock');
const HealingPotionStock = invoke('GameServer/Bot/AI/HealingPotionStock');

const native = require('../../../NativeAddon').createRequiredLoader([
    'botEcoDecisionConstants', 'botEcoDecisionHash', 'botEcoDecisionBaselineIdentity',
    'botEcoDecisionPartyIdOf', 'botEcoDecisionRoutedSourceOf', 'botEcoDecisionMoneyCrossings',
    'botEcoDecisionUnspent', 'botEcoDecisionRouteVersions', 'botEcoDecisionMovedInput',
    'botEcoDecisionKit', 'botEcoDecisionKitMoved', 'botEcoDecisionGradeOfLevel',
    'botEcoDecisionIncomeError', 'botEcoDecisionSupplyOf', 'botEcoDecisionLinesOf',
    'botEcoDecisionLineAt', 'botEcoDecisionRelationTargetIds', 'botEcoDecisionRoundView',
    'botEcoDecisionStateView', 'botEcoDecisionFactsOf', 'botEcoDecisionSemanticFacts',
    'botEcoDecisionSnapshot', 'botEcoDecisionDecisionRefusal', 'botEcoDecisionOccupationPlanned',
    'botEcoDecisionLeafVisit', 'botEcoDecisionLeafTrip'
]);

const C = native().botEcoDecisionConstants();
const FIELD_ACTIVITIES = new Set(C.fieldActivities);
const LINE_BELOW = C.lineBelow, LINE_OUT = C.lineOut;
const LINK_INPUTS = Object.freeze(Object.fromEntries(Object.entries(C.linkInputs).map(([k, spec]) => [
    k, Object.freeze({ discrete: Object.freeze(spec.discrete), continuous: Object.freeze(spec.continuous), events: Object.freeze(spec.events) })
])));

let Table = null, MarketBreak = null, Planner = null, ClanCrystalSupply = null, ClanDyeStock = null;

const optNum = v => (v == null ? undefined : Number(v));
const optStr = v => (v == null ? undefined : String(v));
const optTruthyStr = v => (v ? String(v) : undefined);
const numArr = a => (Array.isArray(a) ? a.map(v => (typeof v === 'number' ? v : NaN)) : undefined);

const hash = value => native().botEcoDecisionHash(value);
const partyIdOf = state => native().botEcoDecisionPartyIdOf(optTruthyStr(state.party?.partyId), optTruthyStr(state.partyId));

function routedSourceOf(state) {
    const plan = state.stats?.equipmentPlan;
    return native().botEcoDecisionRoutedSourceOf(
        optStr(plan?.status), typeof plan?.routedSpotId === 'string' ? plan.routedSpotId : undefined,
        optStr(plan?.next?.spotId), optTruthyStr(state.party?.partyId), optTruthyStr(state.partyId)
    ) ?? null;
}

const moneyCrossings = (wallet, baseline, bag = wallet) => native().botEcoDecisionMoneyCrossings(wallet, baseline, bag);

function unspent(baseline, wallet, bag = wallet) {
    if (!baseline) return baseline;
    const res = native().botEcoDecisionUnspent(baseline, Number(wallet), bag);
    if (!res?.changed) return baseline;
    const kept = { ...baseline };
    if (res.dropAfford) delete kept.affordAt;
    if (res.dropFunded) delete kept.fundedAt;
    if (res.dropBag) delete kept.bagAt;
    return kept;
}

const routeVersions = state => native().botEcoDecisionRouteVersions(invoke('GameServer/Bot/Economy/EconomicTrip').routeInputs(state));
const movedInput = (link, before, now, error = 0, bounds = null) =>
    native().botEcoDecisionMovedInput(String(link), before, now, Number(error), bounds ?? undefined);
const kit = state => native().botEcoDecisionKit(CombatProfile.kitEvents(state), CombatProfile.gearOf(state), state);
const kitMoved = (before, after) => native().botEcoDecisionKitMoved(
    optNum(before?.stats?.wishSections?.build), optNum(after?.stats?.wishSections?.build)
);

function halfLifeOf(state) {
    const Learning = invoke('GameServer/Bot/AI/KnowledgeLearning');
    return Learning.knowledgeEnabled() ? Learning.halfLifeOf(native().botEcoDecisionGradeOfLevel(Number(state.level))) : 1;
}

function incomeError(state, persona) {
    const Learning = invoke('GameServer/Bot/AI/KnowledgeLearning');
    return native().botEcoDecisionIncomeError(Learning.knowledgeEnabled(), optNum(persona?.understanding),
        optNum(state.stats?.lifelongKills), optNum(state.stats?.fightsWon), halfLifeOf(state));
}

function baselineIdentity(baseline) {
    try { return native().botEcoDecisionBaselineIdentity(baseline) ?? null; }
    catch (error) { FailureLog.note('economy.codec:baseline_identity', error); return null; }
}

function supplyInput(state) {
    const earning = invoke('GameServer/Bot/Economy/EquipmentIncomeRoute').spotUseOf(state);
    const plan = ShotStock.planForState(state), potionId = Number(HealingPotionStock.purchasePotionFor(state).selfId);
    return { kitRates: numArr(state.stats?.kitRates), shotsPerHour: Number(earning?.shotsPerHour) || 0,
        potionsPerHour: Number(earning?.potionsPerHour) || 0, shotId: Number(plan.selfId),
        shotInventoryAmount: Number(state.inventory?.[plan.selfId]?.amount) || 0,
        shotBeginnerAmount: ShotStock.beginnerAmount(state, plan), potionId,
        potionInventoryAmount: Number(state.inventory?.[potionId]?.amount) || 0 };
}

const supplyOf = state => native().botEcoDecisionSupplyOf(supplyInput(state));
const linesOf = supply => native().botEcoDecisionLinesOf(supply);
const lineAt = (lines, kind) => native().botEcoDecisionLineAt(Number(lines) || 0, String(kind));
const relationTargetIds = (state, memory = null) => native().botEcoDecisionRelationTargetIds(memory?.relations, state.stats?.relations);

function inTownZone(loc) {
    return !!loc && loc.locX != null && loc.locY != null
        && Number.isFinite(Number(loc.locX)) && Number.isFinite(Number(loc.locY))
        && typeof globalThis.utils?.isInTownZone === 'function'
        && globalThis.utils.isInTownZone(loc.locX, loc.locY);
}

function outleveledInputs(state, earning) {
    const table = (Table ||= invoke('GameServer/Bot/AI/SpotValueTable')), partyId = partyIdOf(state);
    if (earning?.spotId != null) return { earningSpotId: String(earning.spotId),
        earningOutleveled: Number(table.outleveled(earning.spotId, state.level)) || 0,
        partyId, inTownZone: false, activity: optStr(state?.activity), stateOutleveled: 0 };
    const inTown = inTownZone(state?.loc);
    const stateOutleveled = state?.spotId != null && !partyId && !inTown
        && (state.activity === 'hunting' || state.activity === 'resting')
        ? Number(table.outleveled(state.spotId, state.level)) || 0 : 0;
    return { earningOutleveled: 0, stateSpotId: optStr(state?.spotId), partyId, inTownZone: inTown,
        activity: optStr(state?.activity), stateOutleveled };
}

function roundView(state, kitHashes = null, was = null, moved = null) {
    const readSupply = !was || Boolean(moved?.supply), readBag = !was || Boolean(moved?.bag);
    const emptySupply = { shotsPerHour: 0, potionsPerHour: 0, shotId: 0, shotInventoryAmount: 0,
        shotBeginnerAmount: 0, potionId: 0, potionInventoryAmount: 0 };
    return native().botEcoDecisionRoundView({
        level: Number(state.level) || 0, outleveledInput: outleveledInputs(state, state.stats?.earning),
        fightsWon: Stall.killsOf(state), stallKills: Stall.stallKills(state),
        supplyInput: readSupply ? supplyInput(state) : emptySupply,
        bagNeed: readBag ? Number((MarketBreak ||= invoke('GameServer/Bot/Population/PartyMarketBreak')).bagFact(state, kitHashes)) || 0 : 0
    }, was ?? undefined, moved ? { supply: Boolean(moved.supply), bag: Boolean(moved.bag) } : undefined);
}

function viewExtras(state, recipes = null) {
    const stats = state.stats || {}, kitHashes = CombatProfile.kitEvents(state);
    return {
        kitHashes, gear: CombatProfile.gearOf(state),
        recipes: Array.isArray(recipes) ? recipes.map(Number) : undefined,
        recovery: Number(invoke('GameServer/Bot/Population/SpotRiskPolicy').recoveryFor(state)?.levelPenalty) || 0,
        outleveled: outleveledInputs(state, stats.earning), supply: supplyInput(state),
        bagNeed: Number((MarketBreak ||= invoke('GameServer/Bot/Population/PartyMarketBreak')).bagFact(state, kitHashes)) || 0,
        outgrown: routedSourceOf(state) == null ? 0 : Number((Planner ||= invoke('GameServer/Bot/AI/GearAcquisitionPlanner')).sourceFloorsBelow(state, stats.equipmentPlan)) || 0,
        requestIdentity: optStr(ClanSupply.requestIdentity(state)), hasWarehouse: Boolean(ClanSupply.hasWarehouse(state)),
        crystalIdentity: stats.equipmentPlan?.clanGoal?.clanId ? (ClanCrystalSupply ||= require('./ClanCrystalSupply')).identity(state) : undefined,
        dyeVersion: Number((ClanDyeStock ||= require('../../Clan/ClanDyeStock')).version(state))
    };
}

function stateView(state, recipes = null) {
    const view = native().botEcoDecisionStateView(state, viewExtras(state, recipes));
    view.stats.travel = state.stats?.travel;
    view.stats.relations = state.stats?.relations;
    return view;
}

const factsOf = (view, memory = null) => native().botEcoDecisionFactsOf(view, memory?.relations);
const semanticFacts = (state, memory = null, recipes = null) =>
    native().botEcoDecisionSemanticFacts(state, viewExtras(state, recipes), memory?.relations);

function snapshot(state, context, money = null, facts = null) {
    const stats = state.stats || {}, effKitRates = context.statsPacket?.kitRates || stats.kitRates;
    const effEarning = context.earning !== undefined ? context.earning : stats.earning;
    const effState = { ...state, stats: { ...stats, ...(effKitRates ? { kitRates: effKitRates } : {}), ...(context.earning !== undefined ? { earning: context.earning } : {}) } };
    const potions = context.stock?.('potions'), Learning = invoke('GameServer/Bot/AI/KnowledgeLearning');
    return native().botEcoDecisionSnapshot(state, context, {
        buyOrderEscrow: Number(money?.buyOrderEscrow || 0), adena: PurchaseFunding.budget(state),
        potions: potions ? { current: Number(potions.current), line: Number(potions.line), survivalPrice: Number(potions.survivalPrice) } : undefined,
        supplyInput: supplyInput(effState), outleveledInput: outleveledInputs(state, effEarning),
        knowledgeEnabled: Learning.knowledgeEnabled(), incomeHalfLife: halfLifeOf(state)
    }, facts || semanticFacts(state));
}

const decisionRefusal = (state, decisionSeq, activityLeaf, focus) =>
    native().botEcoDecisionDecisionRefusal(state, decisionSeq, activityLeaf, focus);
const occupationPlanned = (state, leaf) => native().botEcoDecisionOccupationPlanned(state, leaf);
const leafVisit = (state, leaf) => native().botEcoDecisionLeafVisit(state, leaf);
const leafTrip = (leaf, town, forced) => native().botEcoDecisionLeafTrip(leaf, town, Boolean(forced));

module.exports = { FIELD_ACTIVITIES, partyIdOf, routedSourceOf, moneyCrossings, unspent, LINK_INPUTS, routeVersions, movedInput, stateView, roundView, kit, kitMoved, incomeError,
    baselineIdentity, snapshot, semanticFacts, factsOf, relationTargetIds, LINE_BELOW, LINE_OUT, lineAt, supplyOf, linesOf, occupationPlanned, leafVisit, leafTrip, hash, decisionRefusal };
