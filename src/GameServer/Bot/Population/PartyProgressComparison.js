'use strict';
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyProgressLevelHours', 'botPartyProgressEvaluate', 'botPartyProgressLean',
    'botPartyProgressPartyKills', 'botPartyProgressRosterKey', 'botPartyProgressRemainingExp',
    'botPartyProgressItemHours', 'botPartyProgressCompareParams'
])();
const BuffPolicy = invoke('GameServer/Bot/Economy/BuffServicePolicy');
const Network = invoke('GameServer/Bot/Economy/WishNetwork');
const Rewards = require('../Economy/SpotRewardExpectation');
const Packet = require('../Economy/StatsPacket');
const GameDataCatalogue = require('../../Knowledge/GameDataCatalogue');
const Material = require('./CraftMaterialParty');
const SpotEconomics = require('../Economy/SpotEconomics');
const WalkBack = require('../Economy/WalkBack');
const PartyRewardMath = invoke('GameServer/Actor/PartyRewardMath');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const PartyRisk = require('./PartySpotRiskPolicy');
const HOUR_MS = 3600000;
const GOAL_HOURS_LIMIT = 2048;
const positive = value => Math.max(0, Number(value) || 0);
const optNum = value => (value == null ? undefined : Number(value));
const optStr = value => (value ? String(value) : undefined);
const rosterKey = members => addon.botPartyProgressRosterKey(members.map(member => Number(member.characterId)));
const adventurer = state => invoke('GameServer/Bot/AI/PersonalGearProgression').adventurer(state);
const soloState = state => ({ ...state, activity: 'hunting', partyId: null,
    party: { ...state.party, partyId: null }, stats: { ...state.stats, backgroundPartyId: null, routeMode: 'solo' } });
const toEvalRoute = route => (route ? { exp: Number(route.exp), income: Number(route.income),
    riskHours: Number(route.riskHours), travelHours: Number(route.travelHours),
    spotId: optStr(route.spotId), buffPrice: Number(route.buffPrice) } : undefined);

const levelHours = (route, remaining) => addon.botPartyProgressLevelHours(
    Boolean(route), Number(route?.exp), Number(route?.riskHours), Number(remaining)) ?? null;

function evaluate({ solo, party, remaining = 0, cash = null, spendable = 0, fee = 0, rewardFee = 0,
    soloItemHours = null, partyItemHours = null, deliveryHours = partyItemHours, assemblyHours = 0, lean = 1 } = {}) {
    const out = addon.botPartyProgressEvaluate({
        solo: toEvalRoute(solo), party: toEvalRoute(party), remaining: Number(remaining),
        cash: optNum(cash), spendable: Number(spendable), fee: Number(fee), rewardFee: Number(rewardFee),
        soloItemHours: optNum(soloItemHours), partyItemHours: optNum(partyItemHours),
        deliveryHours: optNum(deliveryHours), assemblyHours: Number(assemblyHours), lean: Number(lean)
    });
    return { accept: out.accept, reason: out.reason, soloIncome: out.soloIncome ?? null,
        partyIncome: out.partyIncome ?? null, soloHours: out.soloHours ?? null, partyHours: out.partyHours ?? null,
        fee: out.fee, soloSpotId: out.soloSpotId ?? null, soloBuffPrice: out.soloBuffPrice };
}

const partyLean = state => addon.botPartyProgressLean(
    Number(invoke('GameServer/Bot/AI/BotPersona').of(state)?.traits?.sociability));

function remainingExp(state) {
    const level = Math.floor(Number(state.level) || 1);
    const cap = invoke('GameServer/Progression/ProgressionCap').effectiveLevelCap();
    const table = level >= cap ? null : invoke('GameServer/DataCache').experience;
    return addon.botPartyProgressRemainingExp(Number(state.level), Number(cap),
        optNum(table?.[level]), Number(state.stats?.exp ?? state.exp));
}

const partners = new Map();
function partnerFor(state) {
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    const level = Math.max(1, Math.min(80, Math.floor(Number(state.level) || 1)));
    const classId = Number(Table.roleClass(Roles.isHealer(state) ? 'dps' : 'healer', level));
    if (!Number.isInteger(classId)) return null;
    const key = classId * 100 + level;
    let partner = partners.get(key);
    if (!partner) partners.set(key, partner = Object.freeze(invoke('GameServer/Bot/AI/HuntCycle').referenceState(classId, level)));
    return partner;
}

let PartyRequestPlannerMod = null;
function heldSoloRoute(state, spots, timestamp, values = null) {
    if ((PartyRequestPlannerMod ||= require('./PartyRequestPlanner')).supportWithoutGround(state, spots)) return null;
    return invoke('GameServer/Bot/Economy/EquipmentIncomeRoute').heldRoute(soloState(state), { spots, timestamp, values });
}
const soloValues = (state, timestamp) => invoke('GameServer/Bot/Economy/EquipmentIncomeRoute').valuesFor(soloState(state), timestamp);

function partyRoute(state, hour, spot, values) {
    const row = hour && spot && values.evaluate(spot, true, hour);
    if (!row) return null;
    const share = invoke('GameServer/Bot/AI/BotHuntEfficiency').onSpotShare(state);
    return { ...hour, income: row.income * share, exp: positive(row.exp) * share,
        deaths: positive(row.deaths) * share, riskHours: positive(row.riskHours) * share };
}

function soloRoute(state, spots, timestamp, peers = [], choice = heldSoloRoute(state, spots, timestamp)) {
    const Hunt = invoke('GameServer/Bot/AI/BotHuntEfficiency');
    const standalone = soloState(state);
    if (!choice) return null;
    const row = choice.row, share = Hunt.onSpotShare(state);
    let best = { ...row, income: choice.earning * share, exp: positive(row.exp) * share, deaths: positive(row.deaths) * share,
        riskHours: positive(row.riskHours) * share, spotId: choice.spot.id,
        travelHours: WalkBack.tripHours(state.loc, choice.spot, state, spots), source: 'solo_route', buffPrice: 0 };
    const Offer = invoke('GameServer/Bot/Economy/ColdBuffOffer');
    const Match = invoke('GameServer/Bot/AI/BotTargetMatchup');
    for (const provider of peers.slice(0, 9)) {
        if (!Offer.available(provider) || provider.spotId !== choice.spot.id || standalone.spotId !== choice.spot.id) continue;
        const buff = Offer.select(provider, standalone, timestamp);
        if (!buff) continue;
        const price = BuffPolicy.priceFor({ provider, recipient: standalone, mp: buff.mpCost, count: buff.selected.length, town: false });
        if (price > positive(state.adena) * 0.25 || price > BuffPolicy.incomeForTenMinutes(standalone) * 0.8) continue;
        const effects = Offer.effectsFor(buff.selected, timestamp);
        const duration = Math.min(...effects.map(effect => effect.durationMs)) / HOUR_MS;
        const boosted = withEffects(standalone, effects);
        const profiles = Match.stateProfiles(boosted, { timestamp, buffed: true });
        if (!Match.spotMatchup(choice.spot, profiles, { soloSafety: true }).eligible) continue;
        const baseDamage = Match.damageRate(Match.stateProfiles(standalone, { timestamp, buffed: true }));
        const gain = baseDamage > 0 ? Match.damageRate(profiles) / baseDamage : 1;
        const boost = Math.min(gain, 300 / Math.max(1, row.kills));
        const income = (row.income * boost - price / duration) * share;
        if (income > best.income) best = { ...best, income, exp: positive(row.exp) * boost * share, buffPrice: price, source: 'paid_buff' };
        break;
    }
    return best;
}

function withEffects(state, effects) {
    const Loadout = invoke('GameServer/Bot/AI/PartyBuffLoadout');
    const families = new Set(effects.map(effect => Loadout.family(effect.key, effect.stackFamily)));
    return { ...state, stats: { ...state.stats, coldCombat: { ...state.stats?.coldCombat,
        effects: [...(state.stats?.coldCombat?.effects || []).filter(effect => !families.has(Loadout.family(effect.key, effect.stackFamily))), ...effects] } } };
}

const partyKills = cycles => addon.botPartyProgressPartyKills(
    cycles.filter(Boolean).map(c => ({ fight: Number(c.fight), rest: Number(c.rest), walk: Number(c.walk), cap: Number(c.cap) })));

function prepare(members, { objective, party, spots, timestamp } = {}) {
    spots ||= invoke('GameServer/Bot/Population/SpotProfiles').ensure();
    const spotId = objective?.spotId || party?.spotId || members[0]?.spotId;
    const spot = invoke('GameServer/Bot/AI/SpotIndex').spotById(spots, spotId);
    if (!spot || spot.raidBoss || !members.length || members.length > 9) return { rows: new Map(), spots, timestamp, spot };
    const Hunt = invoke('GameServer/Bot/AI/BotHuntEfficiency');
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    const Match = invoke('GameServer/Bot/AI/BotTargetMatchup');
    const key = rosterKey(members);
    const spoilerIndex = members.findIndex(member => Roles.isSpoiler(member));
    const level = Math.max(...members.map(member => positive(member.level)));
    const Offer = invoke('GameServer/Bot/Economy/ColdBuffOffer');
    const providers = members.filter(member => BuffPolicy.serviceClass(member)).slice(0, 1).map(soloState);
    const buffed = members.map(member => {
        const recipient = soloState(member);
        for (const provider of providers) {
            const choice = Offer.select(provider, recipient, timestamp);
            if (choice) return withEffects(member, Offer.effectsFor(choice.selected, timestamp));
        }
        return member;
    });
    const signs = require('../../Events/SevenSigns/Ground');
    const seal = signs.sealFor(spot);
    const price = seal && signs.trainingPrice(members);
    const estimate = price && require('./SevenSignsHunt').forecast(spot, buffed, timestamp, price);
    if (seal && (signs.verdict(seal, members[0], members) === false || price && !estimate)) {
        return { rows: new Map(), spots, timestamp, spot, roster: key };
    }
    const healed = members.map((member, index) => !Roles.shouldRestForMana(member)
        && members.some((peer, other) => other !== index && Roles.isHealer(peer)));
    const lines = estimate ? [] : members.map(member => {
        const own = Table.roleFor(member), options = { spoilSkillLevel: Rewards.spoilSkillLevel(member) };
        const Shots = invoke('GameServer/Inventory/ShotStock');
        const shots = Shots.shotRows(Shots.planForState(member));
        const row = Table.value(spot.id, own, member.level, shots, options);
        if (row || !(PartyRequestPlannerMod ||= require('./PartyRequestPlanner')).supportWithoutGround(member, spots)) return { role: own, shots, row };
        return { role: 'dps', shots: false, row: Table.value(spot.id, 'dps', member.level, false, options) };
    });
    const values = lines.map(line => line.row);
    const cycles = members.map((member, index) => {
        if (!values[index]) return null;
        const cycle = Table.cycle(spot.id, lines[index].role, member.level, lines[index].shots,
            { spoilSkillLevel: Rewards.spoilSkillLevel(member) });
        if (!(cycle?.kph > 0) || !(cycle.fight > 0)) return null;
        let fight = cycle.fight;
        if (buffed[index] !== member) {
            const damage = Match.damageRate(Match.stateProfiles(member, { timestamp, buffed: true }));
            const gain = damage > 0 ? Match.damageRate(Match.stateProfiles(buffed[index], { timestamp, buffed: true })) / damage : 1;
            fight /= Math.max(1, gain);
        }
        const rest = positive(cycle.rest);
        return { fight, rest: healed[index] ? 0 : rest, walk: 3600 / cycle.kph - cycle.fight - rest, cap: positive(cycle.cap) };
    });
    const gross = estimate || Table.value(spot.id, 'dps', level, true) || Table.value(spot.id, 'mage', level, true);
    const safe = !!estimate || Match.spotMatchup(spot, Match.stateProfiles(buffed[0],
        { timestamp, capacityStates: buffed, mode: 'party', buffed: true }), { soloSafety: true }).eligible;
    const forecast = estimate ? 0 : partyKills(cycles);
    const crowd = Table.huntShare(Math.max(0, ...values.map(row => positive(row?.production))), 1, forecast);
    if (crowd < 1) invoke('GameServer/Bot/Economy/EconomyDiagnostics').count('party_value', 'crowd', 'cut');
    const kills = estimate ? estimate.kills : forecast * crowd;
    const rate = cycles.reduce((sum, cycle) => sum + (cycle ? 1 / cycle.fight : 0), 0);
    const expShares = gross?.kills > 0 && kills > 0 ? PartyRewardMath.sharesForLevels(members.map(member => positive(member.level) || 1),
        kills * positive(gross.exp) / gross.kills, 0) : [];
    const expOf = new Map(expShares.map(share => [share.index, share.exp]));
    const window = party ? PartyRisk.spotRisk(party) : null;
    const seen = String(window?.spotId) === String(spot.id) && window.windowFights > 0
        ? positive(window.windowDeaths) / window.windowFights / members.length : null;
    const rows = new Map();
    for (let index = 0; index < members.length; index++) {
        const member = members[index], raw = values[index];
        const share = cycles[index] && rate > 0 ? 1 / cycles[index].fight / rate : 0;
        const deathsOf = hourKills => seen !== null ? hourKills * seen
            : healed[index] || !(raw?.kills > 0) ? 0 : positive(raw.deaths) / raw.kills * kills * share;
        const observed = Hunt.sampledRows(member, timestamp, 'party')
            .find(sample => sample.spotId === spot.id && sample.partyRoster === key);
        if (observed) {
            const perHour = HOUR_MS / observed.cycleMs, hourKills = positive(observed.kills) * perHour;
            rows.set(member.characterId, { measured: true, kills: hourKills, exp: positive(observed.exp) * perHour,
                adena: positive(observed.adena) * perHour, loot: positive(observed.loot) * perHour,
                costs: positive(observed.costs) * perHour, deaths: deathsOf(hourKills), spotId, source: 'own_party', travelHours: 0 });
            continue;
        }
        if (estimate) {
            rows.set(member.characterId, { kills, exp: positive(expOf.get(index)), adena: estimate.adena / members.length,
                loot: estimate.loot / members.length + (index === spoilerIndex ? estimate.spoil : 0),
                shots: estimate.shots.get(member.characterId) || 0, potions: 0,
                deaths: deathsOf(kills), spotId, source: 'seven_signs_party',
                travelHours: WalkBack.tripHours(member.loc, spot, member, spots) });
            continue;
        }
        if (!safe || !gross?.kills || !raw?.kills || !share || !kills) continue;
        const expected = Rewards.value(spot, level, { spoilSkillLevel: index === spoilerIndex ? Rewards.spoilSkillLevel(member) : 0,
            spoilerLevel: member.level });
        const drop = expected ? expected.drop : (gross.dropLoot ?? gross.loot) / gross.kills;
        const spoil = expected?.spoil || 0;
        rows.set(member.characterId, { kills, exp: positive(expOf.get(index)),
            adena: kills * (expected?.adena ?? gross.adena / gross.kills) / members.length, loot: kills * (drop / members.length + spoil),
            shots: kills * share * positive(raw.shots) / raw.kills, potions: kills * share * positive(raw.potions) / raw.kills,
            deaths: deathsOf(kills), spotId, source: 'table_party', travelHours: WalkBack.tripHours(member.loc, spot, member, spots) });
    }
    return { rows, spots, timestamp, spot, roster: key };
}

function itemHours(state, spot, kills, goal, members, agreement) {
    const npcId = Number(goal?.npcId), itemId = Number(goal?.itemId);
    if (!spot || !npcId || !itemId || !(kills > 0)) return null;
    const Catalogue = GameDataCatalogue.native();
    const reward = Catalogue.rewardForNpc(npcId), npc = Catalogue.npc(npcId);
    if (!reward || !npc) return null;
    const Planner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const next = state.stats?.equipmentPlan?.next;
    const spoil = goal.sourceKind === 'spoil' || goal.strategy === 'spoil' || Number(next?.itemId) === itemId && next.kind === 'spoil';
    const owners = agreement?.materialNeeds ? Material.needs(members, { spotId: spot.id }, agreement)
        .filter(row => Number(row.itemId) === itemId) : [];
    const ownNeed = owners.find(row => row.characterId === Number(state.characterId));
    const allowMaterialSpoil = agreement?.spoil === 'need' && ownNeed?.sourceKind === 'spoil'
        && Number(ownNeed.npcId) === npcId && Boolean(Material.partySpoiler(members));
    const killerLevel = Math.max(...members.map(member => Number(member.level)));
    const expectedYield = Planner.itemDropYield(reward, itemId, spoil ? 'spoil' : 'drop',
        { npcLevel: Number(npc.template?.level || spot.avgLevel), killerLevel }).expectedYield;
    const { count, totalCount } = Catalogue.spotNpcWeights(spot, npcId);
    const reserved = agreement?.help?.status === 'funded' && Number(agreement.help.payerId) === Number(state.characterId)
        && Number(agreement.help.itemId) === itemId;
    const totalNeedAmount = owners.reduce((sum, row) => sum + row.amount, 0);
    return addon.botPartyProgressItemHours({
        kills: Number(kills), expectedYield: Number(expectedYield),
        sourceCount: Number(count), totalCount: Number(totalCount),
        spoil: Boolean(spoil), isSpoiler: Boolean(Roles.isSpoiler(state)), allowMaterialSpoil,
        ownNeedAmount: Number(ownNeed?.amount || 0), totalNeedAmount: Number(totalNeedAmount),
        reserved: Boolean(reserved), memberCount: members.length,
        amount: Number(goal.amount || (Number(next?.itemId) === itemId ? next.amount : 1))
    }) ?? null;
}

function soloItemRouteHours(state, spots, goal, timestamp) {
    const spot = invoke('GameServer/Bot/AI/SpotIndex').spotById(spots, goal?.spotId);
    if (!spot || spot.raidBoss || !Number(goal?.itemId)) return null;
    const standalone = soloState(state);
    const Match = invoke('GameServer/Bot/AI/BotTargetMatchup');
    const Routes = invoke('GameServer/Bot/AI/LevelingRoutes');
    if (!Routes.isSpotAllowedForState(spot, standalone, { timestamp, mode: 'solo',
        matchupProfiles: Match.stateProfiles(standalone, { timestamp }) })) return null;
    const Hunt = invoke('GameServer/Bot/AI/BotHuntEfficiency');
    const evaluateSpot = SpotEconomics.create(standalone, { timestamp, moneyWeight: 1 });
    const choices = [true, false].map(shots => evaluateSpot(spot, shots)).filter(row => row?.income > 0)
        .map(row => itemHours(state, spot, row.kills * Hunt.onSpotShare(state), goal, [state]))
        .filter(hours => hours !== null);
    return choices.length ? Math.min(...choices) + WalkBack.tripHours(state.loc, spot, state, spots) : null;
}

function focusedItem(state) {
    const focus = state.stats?.wishFocus?.[0];
    return String(focus).startsWith('power:') ? Network.rootItem(focus) : 0;
}

function goalOf(state, members, objective, agreement) {
    const materialParty = Material.isObjective(objective);
    const materialGoal = materialParty ? Material.needs(members, objective, agreement)
        .find(row => row.characterId === Number(state.characterId)) : null;
    const request = state.stats?.partyRequest;
    const asked = request && !require('./PartyRequestPlanner').meetsAtSpot(request) ? request : null;
    const goal = materialGoal || asked || state.stats?.equipmentPlan?.next || objective;
    const focused = focusedItem(state);
    return { materialGoal, goal, final: materialParty ? !!materialGoal
        : Number(goal?.itemId) > 0 && (!focused || focused === Number(goal.itemId)) };
}

const goalHours = new Map();
function soloGoalHours(state, aim, spots, timestamp) {
    if (aim.materialGoal?.materialSoloHours != null) return aim.materialGoal.materialSoloHours;
    if (!aim.final) return null;
    const goal = aim.goal, id = Number(state.characterId) || 0;
    const key = `${state.stats?.earning?.at ?? 'none'}:${goal.spotId}:${goal.npcId}:${goal.itemId}:${goal.strategy}:${goal.amount || 1}`;
    let kept = goalHours.get(id);
    if (kept?.key !== key || kept.spots !== spots) kept = { key, spots, hours: soloItemRouteHours(state, spots, goal, timestamp) };
    goalHours.delete(id); goalHours.set(id, kept);
    if (goalHours.size > GOAL_HOURS_LIMIT) {
        goalHours.delete(goalHours.keys().next().value);
        invoke('GameServer/Bot/Economy/EconomyDiagnostics').count('party_goal_hours', 'evicted');
    }
    return kept.hours ?? null;
}

let firstStep = null;
function firstStepHours() {
    if (firstStep === null) {
        const { PARTY_RESOLVE_MIN_MS, PARTY_RESOLVE_SPREAD_MS } = require('./BackgroundPartyResolver');
        firstStep = (PARTY_RESOLVE_MIN_MS + PARTY_RESOLVE_SPREAD_MS / 2) / HOUR_MS;
    }
    return firstStep;
}

function compare(state, peers, options = {}) {
    if (!adventurer(state) || options.objective?.clanGoalKey || options.objective?.sourceKind === 'raid') return null;
    if (!state.spotId || !Number.isFinite(Number(state.stats?.classId ?? state.classId))) return null;
    const members = [state, ...peers];
    const prepared = options.prepared || prepare(members, options);
    const id = Number(state.characterId), hour = prepared.rows.get(state.characterId);
    let values = null;
    const reader = () => values ||= soloValues(state, prepared.timestamp);
    const held = options.solo?.has(id) ? options.solo.get(id) : heldSoloRoute(state, prepared.spots, prepared.timestamp,
        hour ? reader() : null);
    const solo = soloRoute(state, prepared.spots, prepared.timestamp, peers, held);
    const party = hour ? partyRoute(state, hour, prepared.spot, reader()) : null;
    if (options.objective?.reason === require('./SevenSignsHunt').LEVELING) {
        const answer = evaluate({ solo, party, remaining: remainingExp(state), lean: partyLean(state),
            assemblyHours: options.party ? 0 : positive(party?.travelHours) + firstStepHours() });
        return { ...answer, at: prepared.timestamp, soloSource: solo?.source || null, partySource: party?.source || null };
    }
    const materialParty = Material.isObjective(options.objective);
    const agreement = materialParty ? options.party?.stats?.agreement || Material.agreement(members, options.objective)
        : options.party?.stats?.agreement;
    const aim = goalOf(state, members, options.objective, agreement), { materialGoal, goal } = aim;
    const afford = state.stats?.wishSections?.affordAt;
    const help = options.party?.stats?.agreement?.help || options.objective?.helpDeal;
    const helpers = help?.status === 'funded' && Array.isArray(help.helperIds)
        ? help.helperIds.filter(helperId => members.some(member => Number(member.characterId) === Number(helperId))) : null;
    const params = addon.botPartyProgressCompareParams({
        adena: Number(state.adena), refillReserve: Number(Packet.refillReserve(state.stats?.money)),
        hasMaterialGoal: Boolean(materialGoal), materialCash: optNum(materialGoal?.materialCash),
        affordKind: optStr(afford?.kind), affordAt: Number(afford?.at),
        helpStatus: optStr(help?.status), helpPayerId: Number(help?.payerId), stateId: id,
        helpFee: Number(help?.fee), helpRemaining: optNum(help?.remaining),
        hasHelpers: Boolean(helpers), helpersCount: helpers ? helpers.length : 0,
        stateIsHelper: Boolean(helpers?.some(helperId => Number(helperId) === id)),
        peersLen: peers.length, hasParty: Boolean(options.party),
        partyTravelHours: Number(party?.travelHours), firstStepHours: firstStepHours()
    });
    const partyItemHours = aim.final ? itemHours(state, prepared.spot, party?.kills, goal, members, agreement) : null;
    const soloItemHours = soloGoalHours(state, aim, prepared.spots, prepared.timestamp);
    const payerState = members.find(member => Number(member.characterId) === Number(help?.payerId));
    const deliveryGoal = materialParty ? Material.needs(members, options.objective, agreement)
        .find(row => row.characterId === Number(help?.payerId)) : options.objective;
    const deliveryHours = payerState ? itemHours(payerState, prepared.spot, party?.kills, deliveryGoal, members, agreement) : null;
    const answer = evaluate({ solo, party, remaining: remainingExp(state), cash: params.cash ?? null,
        spendable: params.spendable, fee: params.fee, soloItemHours, partyItemHours,
        deliveryHours, rewardFee: params.rewardFee, lean: partyLean(state), assemblyHours: params.assemblyHours });
    return { ...answer, at: prepared.timestamp, soloSource: solo?.source || null, partySource: party?.source || null };
}

module.exports = { compare, prepare, evaluate, levelHours, partyLean, partnerFor, heldSoloRoute, soloRoute, itemHours, soloItemRouteHours, focusedItem, goalOf, soloGoalHours, rosterKey, soloState };
