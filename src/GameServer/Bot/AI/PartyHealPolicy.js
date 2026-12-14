const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiCombatPartyHealConstants', 'botAiCombatPartyHealEmergency',
    'botAiCombatPartyHealRaidPriority', 'botAiCombatPartyHealScore'
])();
const C = addon.botAiCombatPartyHealConstants();
const emergency = (missingHp, maxHp) => addon.botAiCombatPartyHealEmergency(Number(missingHp), Number(maxHp));
const raidPriority = (hpRatio, isRaidTank) => addon.botAiCombatPartyHealRaidPriority(Number(hpRatio), Boolean(isRaidTank));
const score = ({ missingHp, maxHp, power, cost, castMs, periodic = false, ticks = 1, recipients = 1 }) =>
    addon.botAiCombatPartyHealScore(Number(missingHp), Number(maxHp), Number(power), Number(cost), Number(castMs), Boolean(periodic), Number(ticks), Number(recipients));

module.exports = { HEAL_BELOW: C.healBelow, RAID_TANK_HEAL_BELOW: C.raidTankHealBelow, RAID_TANK_RESCUE_AT: C.raidTankRescueAt, emergency, raidPriority, score };
