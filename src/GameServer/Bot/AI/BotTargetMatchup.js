const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const Rules = invoke('GameServer/Skills/C4SkillRules');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const WeaponMask = invoke('GameServer/Skills/WeaponMask');
const PetHealRule = invoke('GameServer/Bot/AI/PetHealRule');
const PetTankRule = invoke('GameServer/Bot/AI/PetTankRule');
const Pull = invoke('GameServer/Bot/AI/BotPullEstimate');
const HitRules = invoke('GameServer/Combat/HitRules');
const CombatantView = invoke('GameServer/Combat/CombatantView');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const { fnv1a32 } = require('../Fnv1a');
const BotTargetMatchupNative = require('./BotTargetMatchupNative');

const MIN_EFFICIENCY = 0.15;
// The weakness stats a hit's damage reads (HitRules.targetModifier).
const { DAMAGE_VULN_STATS } = HitRules;
const DAMAGE_TYPES = new Set([Rules.DAMAGE, Rules.DAMAGE_EFFECT, Rules.DRAIN,
    Rules.DEATH_LINK, Rules.FATAL, Rules.BLOW]);
const number = (value, fallback = 1) => Number.isFinite(Number(value)) ? Number(value) : fallback;
const positive = value => Math.max(1, number(value));
let DataCacheModule, ColdCombatProfile;
const dataCache = () => DataCacheModule || (DataCacheModule = invoke('GameServer/DataCache'));
const coldCombatProfile = () => ColdCombatProfile
    || (ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile'));
let ClassPolicy;
const classPolicy = () => ClassPolicy || (ClassPolicy = invoke('GameServer/Bot/AI/BotClassPolicy'));

function npcTemplate(id) {
    return ItemTemplateIndex.findLastByLength(dataCache().npcs, id, npcTemplate);
}

// A scan owns this snapshot: do not retain live effects, equipment or learned
// skills across decisions. Cold callers already own an immutable profile.
// The numbers the cold fight's profile gives its hits (hit roll, critical,
// spread, shield: ColdCombatProfile.attackerView, defenderView), live.
function actorProfile(actor) {
    const backpack = actor.backpack;
    return {
        classId: actor.fetchClassId?.(), characterId: Roles.botCharacterId(actor), level: actor.fetchLevel?.(),
        role: Roles.combatRoleFor(actor),
        pAtk: actor.fetchCollectivePAtk?.() ?? actor.fetchPAtk?.(),
        mAtk: actor.fetchCollectiveMAtk?.() ?? actor.fetchMAtk?.(),
        atkSpd: actor.fetchCollectiveAtkSpd?.() ?? actor.fetchAtkSpd?.() ?? 300,
        castSpd: actor.fetchCollectiveCastSpd?.() ?? actor.fetchCastSpd?.() ?? 333,
        maxMp: actor.fetchMaxMp?.(), weaponMask: WeaponMask.weaponMaskFor(actor),
        maxHp: actor.fetchMaxHp?.(),
        pDef: actor.fetchCollectivePDef?.() ?? actor.fetchPDef?.(),
        mDef: actor.fetchCollectiveMDef?.() ?? actor.fetchMDef?.(),
        accur: actor.fetchCollectiveAccur?.() ?? actor.fetchAccur?.(),
        evasion: actor.fetchCollectiveEvasion?.() ?? actor.fetchEvasion?.(),
        critical: actor.fetchCollectiveCritical?.() ?? actor.fetchCritical?.(),
        str: actor.fetchStr?.(), dex: actor.fetchDex?.(),
        equipment: { weaponKind: backpack?.fetchTotalWeaponKind?.(), pAtkRnd: backpack?.fetchTotalWeaponPAtkRnd?.(),
            attackReuseDelay: backpack?.fetchEquippedWeapon?.()?.fetchAttackReuseDelay?.(),
            shieldPDef: backpack?.fetchTotalShieldPDef?.(), shieldRate: backpack?.fetchTotalShieldRate?.() },
        skills: (actor.skillset?.skills || actor.skillset?.fetchSkills?.() || []).map(skill => ({
            selfId: skill.fetchSelfId?.(), level: skill.fetchLevel?.(),
            reuseReady: actor.canUseSkill?.(skill) !== false,
            semantic: skill.fetchSemantic?.() || {}, passive: skill.fetchPassive?.(),
            spell: skill.fetchSpell?.(), power: skill.fetchPower?.(), mp: skill.fetchConsumedMp?.(),
            hitTime: skill.fetchHitTime?.(), reuse: skill.fetchReuseTime?.(), distance: skill.fetchDistance?.()
        }))
    };
}

function actorProfiles(actors) {
    return actors.filter(Boolean).flatMap(actor => {
        const profile = actorProfile(actor);
        if (actor.summon && !actor.summon.isDead?.() && !actor.summon.state?.fetchDead?.()) {
            return [profile, { ...actorProfile(actor.summon), role: 'dps', servitor: true,
                hp: Number(actor.summon.fetchHp?.() ?? actor.summon.fetchMaxHp?.()) || undefined,
                ...petHealFields(profile, actor.fetchMp?.()) }];
        }
        return coldProfiles(profile, { vitals: { mp: actor.fetchMp?.() } });
    });
}

// The servitor beside a cold bot's profile at timestamp: its living saved
// summon with the HP it has left, else the one a summoner casts first (MP and
// reuse allow it: BackgroundResolver.startColdSummon), which strikes, and
// lets its owner act again, after the summon's cast (summonCastMs); null
// without either. coldProfiles builds the gate's pair with it, and a solo
// fight's readiness reads it anew before each fight (a pet dead or raised
// since the round's profiles were built).
// A pet's owner heals it (PetHealRule): its best heal and the
// MP that pays for it, the fields sideLifetime reads; none without a heal.
// The owner's heal numbers once per profile object.
const petSustains = new WeakMap();
function petHealFields(profile, ownerMp) {
    let petSustain = petSustains.get(profile);
    if (petSustain === undefined) {
        const Cold = coldCombatProfile();
        petSustains.set(profile, petSustain = PetHealRule.sustainOf(profile.skills, record => Cold.actionDelayMs(profile, record)));
    }
    return petSustain ? { petSustain, ownerMp: number(ownerMp, profile.maxMp) } : {};
}

function servitorProfile(profile, state = {}, timestamp = Date.now()) {
    const summon = state.stats?.coldCombat?.summon;
    const Cold = coldCombatProfile();
    const healed = () => petHealFields(profile, state.vitals?.mp);
    // lazy: worker ColdSummonProfile loads ColdCombatProfile, resolved on first use (coldCombatProfile).
    const Summon = () => invoke('GameServer/Bot/Population/ColdSummonProfile');
    if (summon?.active && number(summon.hp, summon.maxHp) > 0 && summon.expiresAt > timestamp) {
        return { ...Summon().fullSummon(profile, summon), role: 'dps', skills: [], soloDamageReceiver: false, servitor: true, ...healed() };
    }
    if (!Roles.isSummoner(profile)) return null;
    const skill = Cold.summonSkills(profile).find(s => s.reuseReady !== false
        && number(s.mp, 0) <= number(state.vitals?.mp, profile.maxMp)
        && number(state.stats?.coldCombat?.cooldowns?.[s.selfId], 0) <= timestamp);
    return skill ? { ...Summon()(profile, Cold.summonDetails(skill)),
        role: 'dps', skills: [], soloDamageReceiver: false, servitor: true, summonCastMs: Cold.actionDelayMs(profile, skill),
        ...healed() } : null;
}

// options.shot: the shot supply the caller's fight already holds
// (BackgroundResolver: its fighter's), instead of a second read of the stock;
// options.servitor: likewise its servitorProfile (stateProfiles).
function coldProfiles(profile, state = {}, timestamp = Date.now(), options = {}) {
    const profiles = [{ ...profile, skills: (profile.skills || []).map(skill => ({
        ...skill, semantic: skill.semantic || Rules.resolveCached(skill)
    })) }];
    const servitor = 'servitor' in options ? options.servitor : servitorProfile(profile, state, timestamp);
    if (servitor) profiles.push(servitor);
    // The shot the fight loads from the bot's stock (ColdCombatProfile.shotSupply).
    if (state.inventory) profiles[0].shot = 'shot' in options ? options.shot : coldCombatProfile().shotSupply(state, timestamp);
    const role = profile.role || Roles.combatRoleFor(profile);
    if (role === 'mage' || role === 'healer') {
        profiles[0].soloAttackScores = invoke('GameServer/Bot/Population/ColdClassPolicy')
            .soloAttackScores(profiles[0], { summon: profiles.length > 1 });
    }
    return profiles;
}

// The kind of shot a fight loads: 0 none, 1 soulshot, 2 spiritshot, 3 blessed.
function shotKind(shot) {
    return !shot ? 0 : shot.blessedSpiritshot ? 3 : shot.spiritshot ? 2 : 1;
}

// What of a bot's solo profile array (stateProfiles) moves with no build
// section: whether the bot is alive (a dead bot has no profiles), the summon
// beside it (coldProfiles: its live cold summon, or the servitor a summoner
// can cast now) and the kind of shot it holds. -1 dead, else the summon's npc
// id (0 alone, 1 for a live summon whose profile names none, the hot path's
// actorProfile) over the shot kind in the low two bits.
function profileKey(profiles) {
    if (!profiles.length) return -1;
    return (profiles.length > 1 ? Number(profiles[1].npcId) || 1 : 0) * 4 + shotKind(profiles[0].shot);
}
const shotKindOfKey = key => key & 3;

// The weakness stats a kit's hits read (HitRules.targetModifier): its weapon's
// and each skill's.
function profileStats(profiles) {
    return [...new Set((profiles || []).flatMap(profile => [HitRules.weaponVulnStat(profile.equipment?.weaponKind, '', true),
        ...(profile.skills || []).map(skill => {
            const trait = (skill.semantic || Rules.resolve(skill)).trait;
            return skill.spell ? HitRules.elementVulnStat(trait) : HitRules.weaponVulnStat(profile.equipment?.weaponKind, trait, true);
        })]).filter(Boolean))];
}

function skillStats(actor) {
    return profileStats([{ equipment: { weaponKind: actor.backpack?.fetchTotalWeaponKind?.() },
        skills: (actor.skillset?.skills || []).map(skill => ({
            spell: skill.fetchSpell?.(), semantic: skill.fetchSemantic?.() || {}
        })) }]);
}

function targetView(target, stats = DAMAGE_VULN_STATS) {
    if (!target || typeof target.fetchHp !== 'function') return target || {};
    // ColdClassPolicy supplies the same projection as native target scans.
    if (target.matchupTarget) return target.matchupTarget;
    // Native effect evaluation loads World/GameTime; cold workers must use
    // their serialized target stats without importing the live world.
    const EffectStats = invoke('GameServer/Effects/EffectStats');
    const vulnerabilities = {};
    for (const stat of stats) {
        vulnerabilities[stat] = EffectStats.multiplier(target, stat, 1);
    }
    const pDef = target.fetchCollectivePDef?.() ?? target.fetchPDef?.();
    const mDef = target.fetchCollectiveMDef?.() ?? target.fetchMDef?.();
    // The cold fight's monster (ColdCombatProfile.npcCombatStats of its
    // template: its skills by selfId, hit roll, critical, reach, run speed,
    // resists), its live HP and buffed numbers over it.
    const template = npcTemplate(target.fetchSelfId?.());
    const cold = template ? coldCombatProfile().npcCombatStats(template) : null;
    return { ...cold, vulnerabilities: { ...cold?.vulnerabilities, ...vulnerabilities }, pDef, mDef,
        undead: (target.fetchUndead?.() ?? cold?.undead) === true,
        race: String(target.fetchRace?.() ?? target.model?.race ?? cold?.race ?? '').toLowerCase(),
        level: target.fetchLevel?.() ?? cold?.level, maxHp: target.fetchMaxHp?.() ?? cold?.maxHp,
        pAtk: target.fetchCollectivePAtk?.() ?? target.fetchPAtk?.() ?? cold?.pAtk,
        mAtk: target.fetchCollectiveMAtk?.() ?? target.fetchMAtk?.() ?? cold?.mAtk,
        atkSpd: target.fetchCollectiveAtkSpd?.() ?? target.fetchAtkSpd?.() ?? cold?.atkSpd,
        castSpd: target.fetchCollectiveCastSpd?.() ?? target.fetchCastSpd?.() ?? cold?.castSpd,
        basePDef: target.fetchPDef?.() ?? pDef, baseMDef: target.fetchMDef?.() ?? mDef };
}

// A hit's modifier on a target view: the fight's terms (HitRules.targetModifier:
// weaknesses, the attacker's race and undead bonuses; bonus(stat) the
// attacker's multiplier) times the target's defence buffs (its base defence
// over the buffed one: channels hit the base). skill: a skill, not a normal
// attack (only a skill reads the dagger weakness).
function modifier(target, semantic = {}, magic = false, kind = '', skill = true, bonus = () => 1) {
    const vuln = HitRules.targetModifier({ magic, skill, trait: semantic.trait, weaponKind: kind, race: target.race, undead: target.undead === true },
        stat => coldCombatProfile().npcVulnerability(target, stat), bonus);
    const base = magic ? target.baseMDef : target.basePDef;
    const defense = magic ? target.mDef : target.pDef;
    return vuln * (number(base, 0) > 0 && number(defense, 0) > 0 ? base / defense : 1);
}

// A cold profile's multiplier of a stat (a race or undead bonus, the blow
// rate), once per profile object (a profile is fixed once built): its
// passives and effects now.
const bonuses = new WeakMap();
function profileBonus(profile) {
    let held = bonuses.get(profile);
    if (!held) bonuses.set(profile, held = new Map());
    return stat => {
        if (!held.has(stat)) held.set(stat, coldCombatProfile().statMultiplier(profile, stat, Date.now()));
        return held.get(stat);
    };
}

// The executor's pick (BotCombatUtility) ranks one actor's attacks on one
// target: its race and undead bonuses multiply all its physical hits alike and
// stay out (a hot actor's effects are not read in the cold worker).
function skillModifier(actor, target, skill, view = targetView(target)) {
    return modifier(view, skill.fetchSemantic?.(), skill.fetchSpell?.() === true,
        actor.backpack?.fetchTotalWeaponKind?.() || '');
}

// The plain damage rates of a kit (HuntCycle's kit ratio, which applies the
// hit roll itself): a profile's auto-attack at the cold fight's attack cycle
// (ColdCombatProfile.normalAttackMs) and a spell of `power` against a
// target's defence, and a target's hits against a profile. The solo gate
// reads the fight's expected hits instead (channels, soloSurvival).
function attackRate(profile, target) {
    const perSecond = 1000 / coldCombatProfile().normalAttackMs(profile.atkSpd ? profile : { ...profile, atkSpd: 300 });
    return 70 * positive(profile.pAtk) / positive(target.basePDef || target.pDef) * perSecond;
}
function spellDamage(profile, target, power) {
    return 91 * Math.sqrt(positive(profile.mAtk)) * power / positive(target.baseMDef || target.mDef);
}
function spellRate(profile, target, power, hitTime = 3000) {
    return spellDamage(profile, target, power) / Math.max(0.5, number(hitTime, 3000) / 1000 * 333 / positive(profile.castSpd || 333));
}
function incomingRate(target, profile) {
    return 70 * target.pAtk / profile.pDef * positive(target.atkSpd || 253) / 500;
}

// A profile's attacks on a target, each as the cold fight strikes it: its
// expected hit (HitRules.expected*: hit roll, critical, shield, the shot it
// loads) over the action's time (ColdCombatProfile.actionDelayMs, a weapon
// cycle, a servitor's swing), against the target's base defence (modifier:
// its weaknesses and defence buffs). An area skill hits every mob of a pull.
// weight: damage per second; hit: of one action on one mob; struck: the mobs
// it hits; survivalWeight: bounded by the skill's reuse; damageBudget: what
// the MP bar pays for; area: an area skill on a pull.
// spendableMp: the MP its attacks may spend (channels).
function channelContext(profile, target, shot = profile.shot) {
    const Cold = coldCombatProfile();
    const kind = profile.equipment?.weaponKind || '';
    return { Cold, shot, kind, bow: kind === 'Weapon.Bow', attacker: Cold.attackerView(profile), bonus: profileBonus(profile),
        defender: CombatantView.view({ pDef: positive(target.basePDef || target.pDef), mDef: positive(target.baseMDef || target.mDef),
            dex: target.dex, shieldPDef: target.shieldPDef, shieldRate: target.shieldRate }) };
}

function normalChannel(profile, target, { Cold, shot: supply, kind, bow, attacker, defender, bonus }) {
    const shot = Cold.actionShot(supply, null);
    const hit = HitRules.expectedMelee(attacker, defender, { soulshot: shot?.soulshot === true, bow,
        hitChance: Cold.expectedHitChance(profile.accur, target.evasion) });
    const swingMs = profile.servitor ? Cold.summonAttackMs(profile) : Cold.normalAttackMs(profile);
    return { weight: hit * 1000 / swingMs, hit, modifier: modifier(target, {}, false, kind, false, bonus), magic: false, normal: true };
}

function skillChannel(profile, target, skill, { Cold, shot: supply, kind, bow, attacker, defender, bonus, spendableMp = number(profile.maxMp, 0) }) {
    const semantic = skill.semantic || Rules.resolve(skill);
    const magic = skill.spell === true;
    // At full HP, as the gate judges (Death Link and Fatal by the caster's HP: HitRules.skillPower).
    const power = Math.max(0, HitRules.skillPower(semantic, number(skill.power ?? semantic.power, 0), 1, 1));
    if (!power) return null;
    // An area skill hits every mob of a pull (BotPullEstimate.pullView).
    const area = Rules.hitsArea(semantic) && number(target.pull, 1) > 1;
    const struck = area ? number(target.pull) : 1;
    const shot = Cold.actionShot(supply, skill);
    const blow = semantic.skillType === Rules.BLOW;
    const hit = magic
        ? HitRules.expectedMagicSkill(attacker, defender, { power, spiritshot: shot?.spiritshot === true,
            blessedSpiritshot: shot?.blessedSpiritshot === true })
            // The level-fail roll a nuke or a drain makes (HitRules.rollsMagicLevel).
            * (HitRules.rollsMagicLevel(semantic, true) ? HitRules.magicLevelChance(semantic, profile.level, target.level) / 100 : 1)
        : HitRules.expectedPhysicalSkill(attacker, defender, { power, blow, bow, soulshot: shot?.soulshot === true,
            skillCritRate: HitRules.physicalSkillCritRate(semantic, profile.str),
            landChance: blow ? HitRules.blowLandChance(semantic, { dex: profile.dex, front: true,
                rateMul: bonus('blowRateMul') }) / 100 : 1 });
    const hitDamage = struck * hit;
    const weight = hitDamage * 1000 / Cold.actionDelayMs(profile, skill, shot?.spiritshot === true);
    return { weight, hit, struck, modifier: modifier(target, semantic, magic, kind, true, bonus), magic, area,
        soloScore: profile.soloAttackScores?.[skill.selfId],
        survivalWeight: Math.min(weight, hitDamage / Math.max(0.25, number(skill.reuse, 0) / 1000)),
        damageBudget: number(skill.mp, 0) > 0
            ? Math.floor(spendableMp / skill.mp) * hitDamage : Infinity };
}

// The MP a profile's attacks may spend: what it has now (mp, atVitals; else a
// full bar) above the share an offensive skill leaves (BotClassPolicy's
// reserve, the executor's own, BotCombatUtility): a solo healer keeps a
// quarter of its bar for its heals and fights with its weapon below it. A
// servitor has no such rule. 0 without a known bar.
function spendableMp(profile, role) {
    const maxMp = number(profile.maxMp, 0);
    if (!(maxMp > 0)) return 0;
    const mp = Math.min(maxMp, number(profile.mp, maxMp));
    if (profile.servitor === true) return mp;
    let reserve = mpReserves.get(profile);
    if (reserve === undefined) {
        const Policy = classPolicy();
        mpReserves.set(profile, reserve = Policy.offensiveMpReserve(Policy.profileFor(profile, { mode: 'solo_pve' }), role));
    }
    return Math.max(0, mp - reserve * maxMp);
}
// The reserve share per profile object (fixed once built; a scan's atVitals
// copy is one object for all its candidates): dies with the profile.
const mpReserves = new WeakMap();

function channels(profile, target) {
    const role = profile.role || Roles.combatRoleFor(profile);
    const context = channelContext(profile, target);
    context.spendableMp = spendableMp(profile, role);
    const result = [];
    if (role !== 'mage') result.push(normalChannel(profile, target, context));
    for (const skill of profile.skills || []) {
        const semantic = skill.semantic || Rules.resolve(skill);
        if (skill.passive || !DAMAGE_TYPES.has(semantic.skillType) || semantic.target !== 'enemy'
            || semantic.notUsedInC4 || (role === 'mage' && skill.spell !== true)
            || (semantic.undeadOnly && target.undead !== true)
            || (number(profile.maxMp, 0) > 0 && number(skill.mp, 0) > context.spendableMp)
            || (semantic.requires?.weaponsAllowed && !(semantic.requires.weaponsAllowed & profile.weaponMask))
            || (context.bow && number(semantic.castRange ?? skill.distance, 0) < 400)) continue;
        const channel = skillChannel(profile, target, skill, context);
        if (channel) result.push(channel);
    }
    return result;
}

// The expected damage of a profile's next action on one mob of target: skill,
// or its weapon hit (PetTankRule prices the hit before the cast). shot: the
// supply its fight holds, else the profile's.
function expectedHit(profile, target, skill = null, shot = profile.shot) {
    const context = channelContext(profile, target, shot);
    const channel = skill ? skillChannel(profile, target, skill, context) : normalChannel(profile, target, context);
    return channel ? channel.hit * channel.modifier : 0;
}

// expectedHit for a live actor (hot): skill by its id, a pet or a bot alike.
function actorHit(actor, target, skill = null) {
    const profile = actorProfile(actor);
    const id = skill?.fetchSelfId?.();
    return expectedHit(profile, target, id === undefined ? null : profile.skills.find(record => record.selfId === id) || null);
}

// attacksOf: channels, or a caller's per-target list of them (npcVerdict).
function evaluate(profiles, target, attacksOf = channels) {
    let neutral = 0, effective = 0;
    for (const profile of profiles || []) {
        const attacks = attacksOf(profile, target);
        if (!attacks.length) continue; // Missing legacy skill data is not immunity.
        neutral += Math.max(...attacks.map(a => a.weight));
        effective += Math.max(...attacks.map(a => a.weight * a.modifier));
    }
    const efficiency = neutral > 0 ? effective / neutral : 1;
    return { efficiency, eligible: efficiency > MIN_EFFICIENCY,
        penalty: Math.round(Math.max(0, 1 - efficiency) * 900),
        reason: efficiency <= MIN_EFFICIENCY ? 'target_resistance' : 'target_efficiency' };
}

// Full-health readiness, not an estimate of the current injured fight. Keep
// headroom for misses, interrupted casts and the retreat before zero HP.
// Missing legacy projections remain neutral until real stats are available.
// The fight the bot meets (BackgroundResolver.resolveFight), in expectation:
// the bot lives its HP over the target's mean action damage
// (ColdMobAction.incomingPerSecond: hits, criticals, skills), plus the
// opening it strikes before a melee monster closes in
// (ColdCombatProfile.openingMs; none on a mob already in the fight,
// target.engaged); a servitor still to be raised strikes, and its owner acts,
// only after the summon's cast. Each attacker deals its best attack over that
// time; areaShare: the share of that damage by area skills, which keeps a
// pull's mobs standing together (Pull.repack).
// A bot's solo profiles at the HP and MP it has left: a pet keeps its own HP.
// The HP left is the life the gate counts (maxHp); the bar stays whole, the
// MP left is mp (spendableMp: the reserve is a share of the whole bar).
function atVitals(profiles, hp, mp) {
    const derived = profiles.map(profile => profile.soloDamageReceiver === false || profile.servitor === true ? profile
        : { ...profile, maxHp: Math.min(profile.maxHp, hp), mp: Math.min(profile.maxMp, mp) });
    return BotTargetMatchupNative.registerVitalsOverlay(
        derived, profiles, hp, mp, false, BotTargetMatchupNative.PET_MODE_COMPILED
    );
}
// A bot's solo profiles for a spot it picks ahead, not for the fight of this
// moment: its pet up at full HP and its own MP full, so the summoner has a pet
// (no cooldown, cast MP or cast time stands in the way), with the shots it
// holds now (the array can be an older search's, EquipmentIncomeRoute).
function readyProfiles(profiles, state, timestamp) {
    const owner = profiles[0];
    if (!owner || !state.inventory) return profiles;
    const shot = coldCombatProfile().shotSupply(state, timestamp);
    const summon = state.stats?.coldCombat?.summon;
    if (profiles.length === 1 && !summon?.active && !Roles.isSummoner(owner)) {
        return shotKind(owner.shot) === shotKind(shot) ? profiles : [{ ...owner, shot }];
    }
    const ready = coldProfiles(owner, { inventory: state.inventory, vitals: {},
        stats: { coldCombat: { summon: summon && { ...summon, hp: summon.maxHp } } } }, timestamp, { shot });
    if (ready[1]) ready[1].summonCastMs = 0;
    return ready;
}
// What a solo bot's matchup verdicts read of it, as one string: a verdict
// kept over a spot stands while this reads the same. The solo array
// (stateProfiles at a timestamp, heldSolo's inputs) is the kit (the stored
// profile, one object while ColdCombatProfile.kitEvents' parts hold: class,
// level, gear, hennas, skills, capture), survivalKnown, the shot and the
// servitor: of the shot the verdicts read the kind (actionShot), of the
// servitor its profile at this moment (HP, MP, cooldowns, a summon's
// expiry). ready: readyProfiles over that array, where the servitor is a live
// summon's record at full HP, else the one a summoner raises (its kit's).
// 'dead': no profiles. Null: no stored solo array stands for the state (a
// live actor, no character id or timestamp, no bag for the ready read).
function soloVerdictKey(state, timestamp, ready = false) {
    if (typeof state.fetchHp === 'function' || !(Number(state.characterId) > 0) || !Number.isFinite(timestamp)
        || !state.inventory) return null;
    if (state.vitals?.hp === 0 || state.activity === 'dead') return 'dead';
    const Cold = coldCombatProfile();
    const kitHashes = Cold.kitEvents(state);
    const kit = Cold.profileFor(state, timestamp, { kitHashes });
    let servitor;
    if (ready) {
        const summon = state.stats?.coldCombat?.summon;
        servitor = summon?.active && number(summon.maxHp, 0) > 0 && summon.expiresAt > timestamp
            ? JSON.stringify({ ...summon, hp: undefined }) : Roles.isSummoner(kit) ? 'summoner' : '';
    } else servitor = JSON.stringify(servitorProfile(kit, state, timestamp)) ?? '';
    // A servitor's record in 53 bits, as the kit store names a kit: a key kept per bot stays small.
    if (servitor.length > 16) servitor = fnv1a32(servitor) * 2 ** 21 + (fnv1a32(servitor, 0x9e3779b9) & 0x1fffff);
    return `${kitHashes.join(',')}|${survivalKnown(state) ? 1 : 0}|${shotKind(Cold.shotSupply(state, timestamp))}|${servitor}`;
}
// readyProfiles of a body near a player, from the live actor: its living pet at
// full HP, else the one it can raise, MP, reuse and cast time aside.
function actorReadyProfiles(actor) {
    const profiles = actorProfiles([actor]);
    if (!profiles.length) return profiles;
    const pet = actor.summon && !actor.summon.isDead?.() && !actor.summon.state?.fetchDead?.();
    if (pet && profiles[1]) return [profiles[0], { ...profiles[1], hp: undefined }];
    const ready = coldProfiles(profiles[0], { vitals: {} });
    if (ready[1]) ready[1].summonCastMs = 0;
    return ready;
}
// The bot's side with no pet, at the HP and MP it has left.
function ownersAtVitals(profiles, hp, mp) {
    const derived = profiles
        .filter(profile => profile.servitor !== true)
        .map(profile => profile.soloDamageReceiver === false ? profile
            : { ...profile, maxHp: Math.min(profile.maxHp, hp), mp: Math.min(profile.maxMp, mp) });
    return BotTargetMatchupNative.registerVitalsOverlay(
        derived, profiles, hp, mp, false, BotTargetMatchupNative.PET_MODE_NONE
    );
}
// The pair PetTankRule binds: one owner of a class that sends a pet ahead and
// its one pet, their indices in profiles; null for anything else (a party's
// tank holds its mob: the owner fights).
function soloPair(profiles) {
    if (!profiles || profiles.length !== 2) return null;
    const pet = profiles.findIndex(profile => profile.servitor === true);
    return pet >= 0 && PetTankRule.binds(profiles[1 - pet]) ? { owner: 1 - pet, pet } : null;
}
// The best damage per second of a list of attacks.
function bestRate(attacks) {
    let best = 0;
    for (const attack of attacks) best = Math.max(best, (attack.survivalWeight ?? attack.weight) * attack.modifier);
    return best;
}

// The survival ratio and encounter-readiness gate are owned by the Rust
// `l2-matchup-core` engine (`BotTargetMatchupNative`), sharing one rule across
// cold fights, hot scans, DangerRule, PetTankRule, and spot verdicts.
const SOLO_GATE_MARGIN = 1.0;

function soloSurvival(profiles, target, minimum = SOLO_GATE_MARGIN, attacksOf = channels) {
    return BotTargetMatchupNative.soloSurvival(
        profiles, target, minimum, attacksOf && attacksOf !== channels ? attacksOf : null
    );
}

// The route's gate: would the bot, whole, start this fight alone
// (BotEncounterReadiness, the rule a hunting bot admits its next mob by)?
function soloCanHunt(profiles, target, { maxTargetLevel, npcLevel, attacksOf = channels } = {}) {
    const customAttacks = attacksOf && attacksOf !== channels ? attacksOf : null;
    return BotTargetMatchupNative.soloCanHunt(
        profiles,
        target,
        { maxTargetLevel, npcLevel, attacksOf: customAttacks },
        (p, t) => evaluate(p, t, attacksOf)
    );
}

// The one judgement of a pull, hot and cold (BotPullEstimate): the mob with
// the size that comes with it, as one fight. A cold fight judges each size of
// its spawn group (entryVerdict), a hot bot the pack before it.
function pullVerdict(profiles, target, size, options = {}) {
    return soloCanHunt(profiles, Pull.pullView(target, wholePull(size)), options);
}
function wholePull(size) {
    return Math.max(1, Math.round(Number(size) || 1));
}

// Optimistic solo spot upper-bound prefilter delegated to Rust `l2-matchup-core`.
function soloSpotUpperBound(profiles) {
    return BotTargetMatchupNative.soloSpotUpperBound(profiles);
}

// options.buffed: the fight profile (buffs and night at options.timestamp)
// instead of the bot's kit profile; options.store: handed to the profile
// (false: a what-if state under the bot's id).
function stateProfiles(state, options = {}) {
    if (options.matchupProfiles) return options.matchupProfiles;
    const states = (options.capacityStates?.length ? options.capacityStates : [state])
        .filter(member => member.vitals?.hp !== 0 && member.activity !== 'dead');
    // Do not invent the other members of an incomplete party projection.
    if (options.mode === 'party' && states.length === 1) return [];
    const [member] = states;
    if (states.length === 1 && typeof member.fetchHp !== 'function' && options.buffed !== true && options.store !== false
        && Number(member.characterId) > 0 && Number.isFinite(options.timestamp)) return heldSolo(member, options.timestamp);
    return states.flatMap(member => typeof member.fetchHp === 'function' ? actorProfiles([member])
        : coldProfiles({ ...matchupKit(member, options), survivalKnown: survivalKnown(member) }, member, options.timestamp));
}
function matchupKit(member, options) {
    const Cold = coldCombatProfile();
    return Cold.withBuildSite('matchup', () => (options.buffed === true ? Cold.fightProfile : Cold.profileFor)(
        member, options.timestamp, { store: options.store }));
}
// Partial route projections must not turn an invented default class/build
// into evidence that the real character is too weak.
const survivalKnown = member => !!member.stats?.coldCombat || Number.isFinite(Number(member.stats?.classId ?? member.classId));

// The solo kit arrays the latest readers built (stateProfiles), newest last.
// A step's readers of one bot at one timestamp (income route, source routes,
// spot search, spot gates) share one array and so its verdicts (npcVerdicts,
// spotMatchups) instead of a new array each. An array serves only while every
// input it was built from reads the same now: the stored kit profile
// (ColdCombatProfile.profileFor: the same object while the kit hash holds),
// survivalKnown, the timestamp, the shot supply and the servitor (both read
// anew and compared value by value). A state changed in place after a read (a
// restock plan's virtual purchase, a wound, a pet) or a copy that differs
// reads its own. Kept by count, not by bot: at most HELD_PROFILES, the oldest
// dropped with its verdicts (a spot search leaves ~100 KB of them on its
// array: kept per bot they would grow with the population).
const HELD_PROFILES = 8;
const heldProfiles = [];
function heldSolo(state, timestamp) {
    const kit = matchupKit(state, { timestamp }), known = survivalKnown(state);
    const shot = state.inventory ? coldCombatProfile().shotSupply(state, timestamp) : undefined;
    // The stored profile stands for the spread one coldProfiles reads: the
    // servitor reads no survivalKnown.
    const servitor = servitorProfile(kit, state, timestamp);
    for (let at = heldProfiles.length - 1; at >= 0; at--) {
        const held = heldProfiles[at];
        if (held.kit !== kit || held.timestamp !== timestamp || held.known !== known
            || !sameData(held.shot, shot) || !sameData(held.servitor, servitor)) continue;
        if (Diagnostics.active()) Diagnostics.count('matchup_profiles', 'held', 'hit');
        return held.profiles;
    }
    const profiles = coldProfiles({ ...kit, survivalKnown: known }, state, timestamp, { shot, servitor });
    heldProfiles.push({ kit, timestamp, known, shot, servitor, profiles });
    if (heldProfiles.length > HELD_PROFILES) heldProfiles.shift();
    if (Diagnostics.active()) Diagnostics.count('matchup_profiles', 'held', 'built');
    return profiles;
}
// Plain data equal value by value, keys in the same order.
function sameData(left, right) {
    if (Object.is(left, right)) return true;
    if (!left || !right || typeof left !== 'object' || typeof right !== 'object'
        || Array.isArray(left) !== Array.isArray(right)) return false;
    const keys = Object.keys(left), others = Object.keys(right);
    if (keys.length !== others.length) return false;
    for (let at = 0; at < keys.length; at++) {
        if (keys[at] !== others[at] || !sameData(left[keys[at]], right[keys[at]])) return false;
    }
    return true;
}

// Spawn-group pull verdicts, spot shares, and spot matchup evaluation are owned
// by the Rust `l2-matchup-core` engine (`BotTargetMatchupNative`).
function speciesPulls(profiles, entry, options = {}) {
    return BotTargetMatchupNative.speciesPulls(profiles, entry, options);
}

function spotShares(profiles, spot, options = {}) {
    return BotTargetMatchupNative.spotShares(profiles, spot, options);
}

// The spot holds nothing the profiles may fight: every group the verdict knows
// is refused (spotShares). Unknown (null) is no proof.
function admitsNone(shares) {
    if (!shares) return false;
    for (const share of shares.values()) if (share > 0) return false;
    return true;
}

function spotMatchup(spot, profiles, options = {}) {
    return BotTargetMatchupNative.spotMatchup(spot, profiles, options);
}

// A fixed attack envelope, shared with the survival gate. Admission may
// compare native buff effects without running an encounter simulation.
function damageRate(profiles, target = {}) {
    const rates = profiles.map(profile => bestRate(channels(profile, target)));
    const pair = soloPair(profiles);
    if (pair) rates[pair.owner] = Math.min(rates[pair.owner], rates[pair.pet]);
    return rates.reduce((sum, rate) => sum + rate, 0);
}

module.exports = { MIN_EFFICIENCY, SOLO_GATE_MARGIN, actorProfiles, coldProfiles, buildReferenceProfiles: coldProfiles, servitorProfile, profileKey, shotKind, sameData, shotKindOfKey, readyProfiles, actorReadyProfiles, targetView, skillModifier, channels, damageRate, attackRate, spellRate, incomingRate, soloVerdictKey,
    profileStats, skillStats, evaluate, atVitals, ownersAtVitals, soloSurvival, soloCanHunt, pullVerdict, soloSpotUpperBound, stateProfiles, spotMatchup, speciesPulls, spotShares, admitsNone, expectedHit, actorHit };
