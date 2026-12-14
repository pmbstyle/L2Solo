'use strict';
const addon = require('../../../NativeAddon').createRequiredLoader(['botAiCombatDangerAggregateEnemy'])();
const TargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup'), DecisionEvents = invoke('GameServer/Bot/AI/DecisionEvents');
const HealingPotionStock = invoke('GameServer/Bot/AI/HealingPotionStock'), Packet = require('../Economy/StatsPacket');
const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness'), Diagnostics = invoke('GameServer/Bot/Economy/EconomyDiagnostics');
const EscapePolicy = invoke('GameServer/Bot/AI/BotEscapePolicy'), DangerRule = invoke('GameServer/Bot/AI/DangerRule');

const ATTACKER_RADIUS = 900;
const npcHp = (npc) => Math.max(0, Number(npc.fetchHp?.() || 0));
const npcPAtk = (npc, view) => Math.max(0, Number(npc.matchupTarget?.pAtk ?? npc.fetchCollectivePAtk?.() ?? npc.fetchPAtk?.() ?? view.pAtk) || 0)
    * Math.max(1, Number(npc.matchupTarget?.atkSpd ?? npc.fetchCollectiveAtkSpd?.() ?? npc.fetchAtkSpd?.() ?? 253) || 253);
const attackersOf = (actor, target, near = null) => [target, ...PartyAwareness.npcsAttackingActor(actor, ATTACKER_RADIUS, near).filter((n) => n !== target && n.fetchId?.() !== target.fetchId?.())];

function decidedDanger(session) {
    const economy = DecisionEvents.held(session);
    if (!economy?.decided) return null;
    const packet = economy.statsPacket?.dangerPrice, deathHours = packet ? Packet.deathHours(packet) : economy.deathHours;
    return deathHours >= 0 ? { economy, deathHours, riskWeight: packet ? Packet.riskWeight(packet) : economy.riskWeight } : null;
}

function enemyOn(actor, target, attackers = attackersOf(actor, target)) {
    const view = TargetMatchup.targetView(target);
    const agg = addon.botAiCombatDangerAggregateEnemy(Number(view.atkSpd || 253), Float64Array.from(attackers, npcHp), Float64Array.from(attackers, (n) => npcPAtk(n, view)));
    return { ...view, maxHp: agg.maxHp, pAtk: agg.pAtk, atkSpd: agg.atkSpd, pull: agg.pull, engaged: true };
}

function forActor(session, actor, target, options = {}) {
    session.dangerMoment = undefined;
    const danger = decidedDanger(session);
    if (!danger || !target) return null;
    const economy = danger.economy, hp = Number(actor.fetchHp?.() || 0), maxHp = Number(actor.fetchMaxHp?.() || 0);
    const mp = Number(actor.fetchMp?.() || 0), maxMp = Number(actor.fetchMaxMp?.() || 0);
    const profiles = TargetMatchup.atVitals(options.profiles || TargetMatchup.actorProfiles([actor]), hp, mp);
    const attackers = options.attackers || attackersOf(actor, target), enemy = enemyOn(actor, target, attackers);
    const potion = options.potion === null || actor.state?.fetchCasts?.() || HealingPotionStock.activePotionHot(actor) ? null
        : HealingPotionStock.selectPotion(options.bag ? options.bag() : HealingPotionStock.actorInventory(actor), hp, maxHp, actor, { dangerMoment: true });
    const heldPotion = potion ? { heal: potion.heal, price: HealingPotionStock.purchasePotionFor(actor).price } : null;
    const packetPrice = Number(Packet.moneyPrice(economy.statsPacket?.money) || 0);
    const moneyPrice = economy.moneyPrice > 0 ? economy.moneyPrice : packetPrice > 0 ? packetPrice : null;
    const targetId = Number(target.fetchId?.() ?? 0);
    if (moneyPrice === null) Diagnostics.count('danger_moment', 'no_price', 'all');
    const moment = DangerRule.moment({ profiles, enemy, hp, maxHp, mp, maxMp, level: actor.fetchLevel?.(), classId: actor.fetchClassId?.(),
        attacked: options.attacked !== false, canEscape: EscapePolicy.assess(session, actor, attackers).possible, potion: heldPotion,
        deathHours: danger.deathHours, moneyPrice, riskWeight: danger.riskWeight, botId: actor.fetchId?.(), targetId });
    session.dangerMoment = moment ? { targetId, action: moment.action } : undefined;
    return moment;
}

const applies = (session, actor) => (Number(actor.fetchHp?.() || 0) < Number(actor.fetchMaxHp?.() || 0) && decidedDanger(session)) ? true : (session.dangerMoment = undefined, false);
const counted = (action) => (action ? (Diagnostics.count('danger_moment', action === 'drank' ? 'drink' : action, 'all'), action) : null);

function take(session, actor, target, options = {}) {
    if (!target || !applies(session, actor)) { if (!target) session.dangerMoment = undefined; return null; }
    const profiles = options.profiles || TargetMatchup.actorProfiles([actor]), attackers = options.attackers || attackersOf(actor, target, options.near);
    let inventory = null;
    const bag = () => inventory || (inventory = HealingPotionStock.actorInventory(actor));
    const moment = forActor(session, actor, target, { profiles, attackers, attacked: options.attacked, bag });
    if (moment?.action !== 'drink') return counted(moment?.action);
    return HealingPotionStock.tryUseInCombat(session, actor, target, { dangerMoment: true, inventory: bag() }) ? counted('drank')
        : counted(forActor(session, actor, target, { profiles, attackers, attacked: options.attacked, potion: null })?.action);
}

module.exports = { ATTACKER_RADIUS, enemyOn, forActor, applies, take };
