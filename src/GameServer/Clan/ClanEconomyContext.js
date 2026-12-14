'use strict';
const ItemSources = require('../Items/ItemAcquisitionCatalog');

const { WishNetwork, fundable: fundableWish } = require('../Bot/Economy/WishNetwork');
const HallPolicy = require('../ClanHall/Policy');
const Rules = require('./ClanRules');
const Contributions = invoke('GameServer/Clan/ClanContributionPolicy');
const WishProviders = require('../Bot/Economy/WishProviders');
const Packet = require('../Bot/Economy/StatsPacket');
const loadNative = require('../../NativeAddon').createRequiredLoader([
    'botPopClanEconTreasury', 'botPopClanEconRestFraction', 'botPopClanEconEvaluateHalls',
    'botPopClanEconBudgetFor', 'botPopClanEconHallBid'
]);
const addon = loadNative();
const engine = new WishNetwork();
const positive = value => Math.max(0, Number(value) || 0);
const trait = (persona, name) => Math.max(0, Math.min(1, Number(persona?.traits?.[name] ?? 0.5)));

function treasury(rows = []) {
    if (!rows.length) return 0;
    return addon.botPopClanEconTreasury(
        Float64Array.from(rows, row => Number(row?.selfId)),
        Float64Array.from(rows, row => Number(row?.amount)),
        Float64Array.from(rows, row => Number(row?.reservedAmount))
    );
}

// Each member supplies its own visible wishes and hour, evaluated by the same
// economy as its individual purchases. Only the clan's purse pays this queue.
function build(clan, { warehouse = [], memberContexts = [], equipment = [], halls = [], proofOffer = null } = {}) {
    halls = halls.map(hall => ({ ...HallPolicy.definition(hall.id), ...hall }));
    const members = clan.members || [];
    const Strategy = require('./ClanStrategyPolicy');
    const strategy = Strategy.active(clan);
    const leaderIndex = members.findIndex(member => Number(member.characterId ?? member.id) === Number(clan.leaderId ?? clan.state?.leaderId));
    const persona = memberContexts[Math.max(0, leaderIndex)]?.persona || members[Math.max(0, leaderIndex)]?.persona || {};
    const mean = values => values.length ? values.reduce((sum, value) => sum + positive(value), 0) / values.length : 0;
    const horizons = memberContexts.map(context => positive(context.clanHorizon));
    const horizon = Math.max(1, mean(horizons));
    const income = memberContexts.reduce((sum, context) => sum + positive(context.hunt?.perHour), 0)
        * Contributions.duesRate(memberContexts.map(context => context.persona?.traits || {}));
    const wallet = treasury(warehouse);
    const owned = halls.find(hall => Number(hall.ownerId) === Number(clan.id));
    const reserve = owned ? HallPolicy.reserve(owned, owned.functions || {}) : 0;
    const nodes = [];
    const level = Number(clan.level) || 0;
    const requirement = Rules.LEVEL_REQUIREMENTS[level];
    if (requirement && level <= 2) {
        const price = level <= 1 ? Contributions.scaledAdenaRequirement(level) : positive(proofOffer?.price);
        const held = requirement.itemId && warehouse.some(row => Number(row.selfId) === requirement.itemId
            && positive(row.amount) > positive(row.reservedAmount));
        if (!held) nodes.push({ key: `clan-level:${level + 1}`, need: 'status', object: { kind: 'level', level: level + 1, itemId: requirement.itemId || 0 },
            valueHours: horizon * Math.max(1, Rules.memberLimit(level + 1) - Rules.memberLimit(level)) * trait(persona, 'ambition'),
            paths: [{ kind: 'market', activity: 'clan_level', price, available: level <= 1 || !!proofOffer }] });
    }
    for (const entry of equipment) {
        const memberIndex = members.findIndex(member => Number(member.characterId ?? member.id) === Number(entry.memberId));
        const context = memberContexts[memberIndex];
        const id = Number(entry.plan?.target?.selfId || entry.itemId);
        if (!ItemSources.hasSource(id)) continue;
        const usefulness = positive(context?.clanItemUsefulness?.(id) ?? context?.itemUsefulness?.(id));
        if (!id || usefulness <= 0) continue;
        nodes.push({ key: `clan-item:${entry.memberId}:${id}`, need: 'care',
            object: { kind: 'equipment', itemId: id, memberId: Number(entry.memberId) }, valueHours: usefulness,
            paths: [{ kind: entry.plan?.strategy || 'market', activity: 'clan_equipment',
                price: Math.max(0, positive(entry.plan?.bridgeCost ?? entry.plan?.market?.price)
                    - positive(invoke('GameServer/Bot/Economy/PurchaseFunding').spendable(members[memberIndex] || {}, 0, { free: true }))),
                costHours: positive(entry.costHours), available: entry.plan?.status !== 'blocked' }] });
    }
    if (owned) {
        const wanted = HallPolicy.desired(owned, members), installed = owned.functions || {};
        const next = Object.entries(wanted).find(([kind, amount]) => positive(installed[kind]) < amount);
        if (next) {
            const activation = Math.max(0, HallPolicy.fee(owned, ...next) - (HallPolicy.fee(owned, next[0], positive(installed[next[0]])) || 0));
            const price = HallPolicy.reserve(owned, { ...installed, [next[0]]: next[1] }) - reserve + activation;
            nodes.push({ key: `clan-hall-upgrade:${owned.id}:${next[0]}:${next[1]}`, need: 'care',
                object: { kind: 'hall_upgrade', hallId: Number(owned.id), function: next[0], level: next[1] },
                valueHours: horizon * members.length * (next[1] - positive(installed[next[0]])) / 100,
                paths: [{ kind: 'hall_upgrade', activity: 'clan_hall', price }] });
        }
    }
    const hallValues = new Map();
    const openHalls = !owned && level >= 2 ? halls.filter(h => !Number(h.ownerId)).map(hall => {
        const upgrades = HallPolicy.desired(hall, members);
        return { hallId: Number(hall.id), ownerId: 0, town: String(hall.town || '').toLowerCase(),
            grade: Number(hall.grade), minimumBid: Number(hall.minimumBid),
            upgradeHp: Number(upgrades.hp || 0), upgradeMp: Number(upgrades.mp || 0),
            maintenance: Number(HallPolicy.reserve(hall, upgrades)) };
    }) : [];
    const hallEval = openHalls.length ? addon.botPopClanEconEvaluateHalls({
        clanId: Number(clan.id), horizon: Number(horizon), memberCount: members.length >>> 0,
        ambition: persona?.traits?.ambition == null ? undefined : Number(persona.traits.ambition),
        strategyHallId: strategy?.objective === 'clan_hall' ? Number(strategy.target.hallId) : undefined,
        memberHorizons: Float64Array.from(horizons),
        memberRestFractions: Float64Array.from(memberContexts, c => Number(c.hunt?.restFraction || 0)),
        memberTowns: members.map(m => String(HallPolicy.memberTown(m) || '')), halls: openHalls
    }) : null;
    if (hallEval) for (const h of hallEval.halls) hallValues.set(h.hallId, { valueHours: h.valueHours, maintenance: h.maintenance });
    const chosenMeta = hallEval?.chosenHallId != null ? hallEval.halls.find(h => h.hallId === hallEval.chosenHallId) : null;
    const chosenHall = chosenMeta ? { key: `clan-hall:${chosenMeta.hallId}`, need: 'status',
        object: { kind: 'hall', hallId: chosenMeta.hallId }, valueHours: chosenMeta.valueHours,
        paths: [{ kind: 'auction', activity: 'clan_hall', price: chosenMeta.price }] } : null;
    const selected = nodes.sort((a, b) => b.valueHours / Math.max(1, b.paths[0].price)
        - a.valueHours / Math.max(1, a.paths[0].price) || a.key.localeCompare(b.key)).slice(0, chosenHall ? 11 : 12);
    if (chosenHall) selected.push(chosenHall);
    const eligible = selected.filter(node => Strategy.spendingAllowed(clan, node.object.kind)
        && (!strategy || strategy.objective !== 'clan_hall' || node.object.kind !== 'hall'
            || Number(node.object.hallId) === Number(strategy.target.hallId)));
    const inputKey = JSON.stringify([wallet, reserve, level, persona, eligible, strategy?.objective, strategy?.target,
        memberContexts.map(context => context.inputKey), clan.state?.goal?.economy?.focus]);
    const network = engine.build({ actorKey: `clan:${clan.id}`, inputKey, nodes: eligible, roots: eligible.map(node => node.key),
        wallet, refillReserve: reserve, persona, hourAdena: income,
        playedHours: mean(members.map(member => member.stats?.playedHours)),
        previous: clan.state?.goal?.economy || { focus: clan.state?.wishFocus, dormant: clan.state?.dormantWishes },
        moneyPaths: income > 0 ? [{ kind: 'dues', activity: 'clan_dues', incomePerHour: income }] : [] });
    const packedQueue = network.queue.map(w => ({
        key: String(w.key), kind: String(w.object.kind),
        targetId: Number(w.object.itemId ?? w.object.hallId), memberId: Number(w.object.memberId),
        fundable: Boolean(fundableWish(w)), funded: Boolean(w.funded),
        price: Number(w.price), valueHours: Number(w.valueHours)
    }));
    const budgetFor = (kind, id, memberId) => addon.botPopClanEconBudgetFor(
        packedQueue, Number(wallet), Number(reserve), String(kind),
        id === undefined ? undefined : Number(id), memberId === undefined ? undefined : Number(memberId)
    );
    const hallBid = hall => {
        const value = hallValues.get(Number(hall.id));
        return value ? addon.botPopClanEconHallBid(
            packedQueue, Number(wallet), Number(reserve), Number(network.moneyPrice),
            Number(hall.id), `clan-hall:${hall.id}`, Number(value.maintenance)
        ) : 0;
    };
    return { actorKey: `clan:${clan.id}`, inputKey, wallet, reserve, incomePerHour: income, network,
        focusObject: eligible.find(node => node.key === network.focus?.[0])?.object || null,
        moneyPrice: network.moneyPrice, hourAdena: network.hourAdena, persona, budgetFor, hallBid,
        preferredHall: hallEval?.preferredHallId != null ? halls.find(hall => Number(hall.id) === hallEval.preferredHallId) || null : null,
        hall: chosenHall && Strategy.spendingAllowed(clan, 'hall') ? halls.find(hall => Number(hall.id) === chosenHall.object.hallId) : null,
        statsPacket: { wishFocus: network.focus, dormantWishes: network.dormant } };
}

function memberRestFraction(member) {
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    const role = Table.roleFor(member), level = Math.max(1, Number(member.level) || 1);
    const shots = member.stats?.earning?.shots !== false, spotId = member.stats?.earning?.spotId || member.spotId;
    let row = spotId ? Table.cycle(spotId, role, level, shots) : null;
    if (!row) {
        const fallbackSpot = Table.best(role, level, shots, 'exp')?.spotId;
        if (fallbackSpot) row = Table.cycle(fallbackSpot, role, level, shots);
    }
    return row ? addon.botPopClanEconRestFraction(Number(row.fight || 0), Number(row.rest || 0)) : 0;
}

function forClan(clan, inputs = {}) {
    const Economy = invoke('GameServer/Bot/Economy/EconomyContext');
    const Valuation = invoke('GameServer/Bot/Economy/EconomicValuation');
    const Decisions = invoke('GameServer/Bot/Population/ColdSimulationCoordinator').economyDecisions;
    // The basics' own clock: the review's, else now.
    const timestamp = Number(inputs.timestamp || Date.now());
    const hallRows = inputs.halls || [];
    const needsHallValuation = Number(clan.level) >= 2
        && hallRows.some(hall => !Number(hall.ownerId))
        && !hallRows.some(hall => Number(hall.ownerId) === Number(clan.id));
    const memberContexts = (clan.members || []).map(member => {
        const numbers = Decisions.clanNumbers(member.characterId ?? member.id);
        const memberPersona = member.persona || Economy.personaOf(member, {});
        // ARCH-NOTE: a complete cold decision already supplies the member's
        // hour and horizon, its published packet the hours a death costs.
        // Compute its network-free fallback only on demand, at most once in
        // this clan review; retain no additional member cache.
        let fallback;
        const basics = () => fallback ??= Economy.clanMemberBasics(member, { persona: memberPersona, timestamp: inputs.timestamp });
        const clanHorizon = numbers?.horizonHours ?? Valuation.stageHours(member, basics().hunt.expPerHour, memberPersona);
        const published = Packet.deathHours(member.stats?.dangerPrice);
        const deathHours = () => Number.isFinite(published) ? published : basics().deathHours;
        const clanItemUsefulness = id => {
            if (!ItemSources.hasSource(id)) return 0;
            if (Number(id) === Number(numbers?.plan?.itemId)) return positive(numbers.plan.valueHours);
            const item = require('../Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, id);
            if (!item?.etc?.slot) return 0;
            const gain = WishProviders.gearGain(member, item, timestamp);
            return Math.max(0, (gain.attack + gain.defence * deathHours()) * clanHorizon);
        };
        return { persona: memberPersona, clanHorizon,
            hunt: { perHour: numbers?.huntPerHour ?? basics().hunt.perHour,
                ...(needsHallValuation ? { restFraction: memberRestFraction(member) } : {}) },
            // ARCH-NOTE: Address the member decision, without retaining its
            // multi-KB network key. The clan's unchanged event-key lottery
            // gets a new seed; values and funding stay identical.
            inputKey: `${member.characterId ?? member.id}:${numbers?.updatedAt ?? member.updatedAt ?? 0}`,
            clanItemUsefulness };
    });
    const equipment = inputs.equipment || (clan.members || []).flatMap(member => member.stats?.equipmentPlan
        ? [{ memberId: member.characterId ?? member.id, plan: member.stats.equipmentPlan }] : []);
    const proofOffer = Object.hasOwn(inputs, 'proofOffer') ? inputs.proofOffer : Number(clan.level) === 2
        ? invoke('GameServer/Bot/Economy/MarketOpportunity').bestOffer(Rules.LEVEL_REQUIREMENTS[2].itemId, {
            budget: Infinity,
            accept: candidate => !candidate.conditional && candidate.custodyPolicy !== 1
        }) : null;
    return build(clan, { ...inputs, proofOffer, equipment, memberContexts });
}
module.exports = { build, forClan, treasury, reset: () => engine.clear() };
