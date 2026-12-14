const TargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup');
const Pull = invoke('GameServer/Bot/AI/BotPullEstimate');
const BotTargetMatchupNative = require('./BotTargetMatchupNative');
// lazy: HealingPotionStock reaches the economy, which loads this module's readers.
let PotionStock;
const potionStock = () => PotionStock || (PotionStock = invoke('GameServer/Bot/AI/HealingPotionStock'));

// Readiness to start a voluntary solo fight, resting like a player:
// a bot sits when the HP and MP it has now do not carry it through a bad fight
// with this mob above the line where it would reach for a potion
// (HealingPotionStock.useThreshold, the one the fight drinks by): a potion is
// the answer to a fight gone wrong, not part of the plan, as a C4 player sits
// down between mobs instead of drinking every fight. The attacks count only
// the MP they may spend (BotTargetMatchup.spendableMp: a healer keeps its
// heals' share). The longer the fight, the more can go wrong in it (misses,
// a mob's skill, a neighbour that joins), so the damage it must cover grows
// with the fight's expected length: by FIGHT_MARGIN_SECONDS a second fight's
// worth. Emergency retreat thresholds govern an existing fight and must not be
// used to admit the next one. Hot (HuntingState) and cold (BackgroundResolver)
// read this one rule, evaluated in pure-safe Rust (`l2-matchup-core`).
const FIGHT_MARGIN_SECONDS = 60;

// The owners at the HP above their potion line and the MP they have, once per
// scan; pet: the one beside the bot now, kept at its own HP. An owner at or
// below its line has no HP to fight on (evaluate: not ready).
const wholeBars = new WeakMap();
function atWholeBar(profiles) {
    let remaining = wholeBars.get(profiles);
    if (!remaining) wholeBars.set(profiles, remaining = atVitals(profiles, Infinity, Infinity,
        profiles.find(profile => profile.servitor === true) || null));
    return remaining;
}
// hp, mp: Infinity for a whole bar (atWholeBar).
function atVitals(profiles, hp, mp, pet = null) {
    const owners = profiles.filter(profile => profile.servitor !== true);
    const remaining = TargetMatchup.ownersAtVitals(owners, hp, mp);
    // Each receiver its own line on its own bar (a copy of ownersAtVitals' own).
    remaining.forEach((profile, index) => {
        const bar = Number(owners[index].maxHp);
        if (profile !== owners[index] && bar > 0 && Number.isFinite(profile.maxHp)) profile.maxHp -= potionLine(owners[index]) * bar;
    });
    if (pet) remaining.push(pet);
    return BotTargetMatchupNative.registerVitalsOverlay(
        remaining,
        profiles,
        hp,
        mp,
        true,
        pet ? BotTargetMatchupNative.PET_MODE_OVERRIDE_FIRST : BotTargetMatchupNative.PET_MODE_NONE,
        pet
    );
}
// The owner's potion line, once per profile object (a cold round's fights and
// a hot scan share theirs).
const lines = new WeakMap();
function potionLine(owner) {
    let line = lines.get(owner);
    if (line === undefined) lines.set(owner, line = potionStock().useThreshold(owner));
    return line;
}
// attacksOf: as soloSurvival's.
function evaluate(remaining, target, attacksOf = undefined) {
    return BotTargetMatchupNative.evaluateReadiness(
        remaining,
        target,
        attacksOf && attacksOf !== TargetMatchup.channels ? attacksOf : null
    );
}
// Direct zero-copy fast path for compiled matchup profile arrays at dynamic vitals.
// Respects runtime monkey-patches of `atVitals` / `evaluate` (e.g. offline `hunt-lift.js`).
function evaluateAtVitals(profiles, hp, mp, pet, target, pullSize = 1) {
    if (exportsObj.atVitals !== atVitals || exportsObj.evaluate !== evaluate) {
        const pull = Number(pullSize) > 1 ? Number(pullSize) : 1;
        const usual = Pull.pullView({ ...target, pull: 1 }, pull);
        return exportsObj.evaluate(exportsObj.atVitals(profiles, hp, mp, pet), usual);
    }
    return BotTargetMatchupNative.evaluateReadinessAtVitals(profiles, hp, mp, pet, target, pullSize);
}

const exportsObj = { FIGHT_MARGIN_SECONDS, atVitals, atWholeBar, evaluate, evaluateAtVitals };
module.exports = exportsObj;
