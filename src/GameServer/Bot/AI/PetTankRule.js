'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader(['botAiCombatPetTankOwnerWaits', 'botAiCombatPetTankOwnerCap'])();
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Diagnostics = require('../Economy/EconomyDiagnostics');
let TargetMatchup = null;
const targetMatchup = () => TargetMatchup || (TargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup'));

const binds = (value) => Roles.isSummoner(value) || Roles.isNecromancer(value);
const ownerWaits = ({ petCanTake, onOwner, ownerHate, petHate, nextHit, petHit }) =>
    addon.botAiCombatPetTankOwnerWaits(Boolean(petCanTake), Boolean(onOwner), Number(ownerHate), Number(petHate), Number(nextHit), Number(petHit));
const ownerCap = (petDamage, ownerHit) => addon.botAiCombatPetTankOwnerCap(Number(petDamage), Number(ownerHit));

function winsAlone({ profiles, hp, mp, enemy }) {
    const Matchup = targetMatchup();
    const wins = Matchup.soloSurvival(Matchup.ownersAtVitals(profiles, hp, mp), { ...enemy, engaged: true }).eligible === true;
    if (Diagnostics.active()) Diagnostics.count('pet_tank', wins ? 'strikes_alone' : 'recasts_under_mob', 'all');
    return wins;
}

module.exports = { binds, ownerWaits, ownerCap, winsAlone };
