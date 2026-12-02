const Gear = require('../Bot/AI/GearAcquisitionPlanner');
const Route = require('../Bot/Population/BotRoute');

function choose(state, permissions, spots, market = {}, economyInputs = {}) {
    const timestamp = Date.now();
    const economy = require('../Bot/Economy/EconomyContext').forState(state, {
        ...economyInputs, spots, timestamp, decide: true, fullReview: permissions.changeEquipment, caller: 'player_autopilot'
    });
    const leaf = economy.network.activity;
    const offers = permissions.marketTrade ? market : { findNpcOffer: () => null, findMarketOffer: () => null };
    const equipmentPlan = permissions.changeEquipment ? Gear.planFor(state, { ...offers, spots, timestamp }) : null;
    const hunter = { ...state, stats: { ...state.stats, equipmentPlan } };
    const hunt = !permissions.marketTrade && equipmentPlan?.next?.spotId
        ? { activity: 'hunting', spotId: equipmentPlan.next.spotId, npcId: equipmentPlan.next.npcId }
        : leaf;
    const huntSpot = Route.huntSpot(hunter, hunt, { spots, timestamp }) || null;
    const card = require('../Bot/Population/ColdEconomyDecision').capture(economy, hunter);
    const stock = economy.stock('shots');
    const { money, kitRates, decisionSeq, activityLeaf } = economy.statsPacket;
    return { equipmentPlan, huntSpot, card, budget: { money, kitRates, decisionSeq, activityLeaf },
        shots: { itemId: stock.itemId, ownedUsePerHour: stock.ownedUsePerHour,
        beginnerUsePerHour: stock.beginnerUsePerHour, paidUsePerHour: stock.paidUsePerHour } };
}

module.exports = { choose };
