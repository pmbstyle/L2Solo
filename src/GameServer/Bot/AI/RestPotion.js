'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader(['botAiCombatRestPotionBetweenFights', 'botAiCombatRestPotionStockUse'])();
const ColdRest = invoke('GameServer/Bot/Population/ColdRest'), Diagnostics = require('../Economy/EconomyDiagnostics');
const Packet = require('../Economy/StatsPacket'), Formulas = invoke('GameServer/Formulas');
const HealingPotionStock = invoke('GameServer/Bot/AI/HealingPotionStock'), Pricing = invoke('GameServer/Bot/Economy/StaticMerchantPricing');
const RestPolicy = invoke('GameServer/Bot/AI/RestPolicy'), Utility = invoke('GameServer/Bot/AI/BotCombatUtility');

const RESTED = RestPolicy.THRESHOLDS.rested, DRINKS = HealingPotionStock.POTIONS.filter((p) => p.hot), NO_USE = Object.freeze({ use: 0, hours: 0 });

function betweenFights(actor, { stats = null, inventory = null, pet = null, use = undefined } = {}) {
    const hour = Number(Packet.hourAdena(stats?.money)), missing = RESTED.hp * actor.fetchMaxHp() - actor.fetchHp();
    if (!(hour > 0) || !(missing > 0)) return null;
    const seatedHp = Utility.seatedHpPerMs(actor);
    if (!(seatedHp > 0)) return null;
    const drinks = DRINKS.map((p) => ({ heal: p.heal, price: Pricing.botBuyPrice(p.selfId), held: HealingPotionStock.heldAmount(actor, inventory, p.selfId) }));
    const idx = addon.botAiCombatRestPotionBetweenFights(Number(actor.fetchHp()), Number(actor.fetchMaxHp()),
        Number(actor.fetchMp()), Number(actor.fetchMaxMp()), seatedHp, Utility.seatedMpPerMs(actor), Formulas.REGEN_TICK_MS,
        RestPolicy.sitsForMana(actor), hour, Math.max(0, Number(Packet.lineOf(stats?.kitRates, use ?? stats?.earning, 'potions')) || 0), drinks);
    return idx != null && RestPolicy.petRested(pet?.()) ? DRINKS[idx] : null;
}

function tryBetweenFights(session, bot, pet = null) {
    if (bot.state?.fetchCasts?.()) return false;
    const stats = invoke('GameServer/Bot/AI/DecisionEvents').statsFor(session), life = session.coldLifeState;
    const use = life ? invoke('GameServer/Bot/Economy/EquipmentIncomeRoute').spotUseOf({ ...life, stats }) : undefined;
    const potion = betweenFights(bot, { stats, pet, use });
    if (!potion || HealingPotionStock.activePotionHot(bot) || !HealingPotionStock.drinkFromBag(session, bot, potion, HealingPotionStock.actorInventory(bot))) return false;
    Diagnostics.count('rest_potion', 'drink', 'hot');
    session.lastCombatDecision = { action: 'use_healing_potion', reason: 'rest_saved', itemId: potion.selfId, itemName: potion.name, hp: Number(bot.fetchHp()), maxHp: Number(bot.fetchMaxHp()), targetId: null, at: Date.now() };
    return true;
}

function stockUse(state, { row, potion, hour, timestamp }) {
    if (!(row?.rest > 0) || !(row.kph > 0) || !(potion?.heal > 0)) return NO_USE;
    const regen = ColdRest.coldRestRegenPerTick(state, { timestamp });
    const res = addon.botAiCombatRestPotionStockUse(Number(row.rest), Number(row.kph), Number(row.hpLost), Number(row.mpLost),
        Number(potion.heal), Number(potion.price), Number(hour), Number(state.vitals?.maxHp), Number(regen.hp), Number(regen.mp),
        Formulas.REGEN_TICK_MS, RestPolicy.sitsForMana(state), HealingPotionStock.HOT_MS);
    return res.use > 0 ? res : NO_USE;
}

module.exports = { betweenFights, tryBetweenFights, stockUse };
