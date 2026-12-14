const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPvpRiskSameClan', 'botPvpRiskSameParty', 'botPvpRiskIsCombatAlly',
    'botPvpRiskEvaluate', 'botPvpRiskRatio', 'botPvpRiskCombatStrength',
    'botPvpRiskDefenseDecision'
])();
const Config = require('../Population/PopulationConfig');
const Aggression = require('../../Social/PvpAggression');
const Visible = require('../../Social/VisibleStrength');

const actorId = (actor) => Number(actor?.fetchId?.()) || 0;
const sameClan = (a, b) => addon.botPvpRiskSameClan(Number(a?.fetchClanId?.()) || 0, Number(b?.fetchClanId?.()) || 0);

function sameParty(aSession, bSession) {
    if (!aSession || !bSession) return false;
    const aLeader = aSession.partyCompanion === true ? aSession.followPlayerSession : aSession;
    const bLeader = bSession.partyCompanion === true ? bSession.followPlayerSession : bSession;
    const aParty = aSession.coldLifeState?.party?.partyId;
    const bParty = bSession.coldLifeState?.party?.partyId;
    return addon.botPvpRiskSameParty(
        true, Boolean(aLeader && aLeader === bLeader),
        Boolean(aSession.partyCompanion), Boolean(bSession.partyCompanion),
        aParty ? String(aParty) : null, bParty ? String(bParty) : null
    );
}

function isCombatAlly(botSession, otherSession, threat) {
    const bot = botSession?.actor, other = otherSession?.actor, valid = Boolean(bot && other);
    return addon.botPvpRiskIsCombatAlly(
        valid, valid && other === bot, actorId(other), actorId(threat),
        valid && Boolean(other.fetchIsOnline?.()), valid && Boolean(other.state?.fetchDead?.()),
        valid && (sameClan(bot, other) || sameParty(botSession, otherSession)),
        valid ? Number(otherSession.currentTargetId || other.fetchDestId?.() || 0) : 0
    );
}

function evaluate(context = {}) {
    const visible = Visible.canWin({
        own: { look: context.ownLook, people: Math.max(1, Number(context.ownPeople) || 1) },
        other: { look: context.threatLook, people: Math.max(1, Number(context.threatPeople) || 1), strength: context.threatStrength },
        traits: context.traits, fear: context.fear || 0, knowledge: context.knowledge
    });
    return addon.botPvpRiskEvaluate({
        hpRatio: Number(context.hpRatio) || 0,
        mpRatio: Number(context.mpRatio) || 0,
        allies: Number(context.allies) || 0,
        role: typeof context.role === 'string' ? context.role : '',
        targetedByThreat: Boolean(context.targetedByThreat),
        willing: Boolean(Visible.willing(visible, context.key, 'pk_sighting')),
        verdict: String(visible.verdict || ''),
        aggression: Aggression.normalize(Config.pvpAggression)
    });
}

function combatStrength(actor, { includeSummon = true } = {}) {
    const level = Math.max(1, Number(actor?.fetchLevel?.() || 1));
    const gearValue = invoke('GameServer/Item/EquipmentValue').liveEquipmentValue(actor);
    const hp = Number(actor?.fetchHp?.() || 0), maxHp = Number(actor?.fetchMaxHp?.());
    const mp = Number(actor?.fetchMp?.() || 0), maxMp = Number(actor?.fetchMaxMp?.());
    const cp = Number(actor?.fetchCp?.() || 0), maxCp = Number(actor?.fetchMaxCp?.());
    const hpRatio = addon.botPvpRiskRatio(hp, maxHp, 1);
    const mpRatio = addon.botPvpRiskRatio(mp, maxMp, 1);
    const cpRatio = addon.botPvpRiskRatio(cp, maxCp, 0);
    const manaDependent = invoke('GameServer/Bot/AI/BotRoles').shouldRestForMana(actor);
    const Potions = invoke('GameServer/Bot/AI/HealingPotionStock');
    const potionStock = (actor?.backpack?.fetchItems?.() || []).reduce((sum, item) => {
        const potion = Potions.POTIONS.find((entry) => entry.selfId === Number(item.fetchSelfId?.() || item.selfId));
        return sum + (potion ? potion.heal * Math.min(3, Math.max(0, Number(item.fetchAmount?.() ?? item.amount ?? 0))) : 0);
    }, 0);
    const summon = actor?.summon || actor?.pet;
    const summonPower = includeSummon && summon && !summon.state?.fetchDead?.() && !summon.isDead?.()
        ? combatStrength(summon, { includeSummon: false }).power : 0;
    return addon.botPvpRiskCombatStrength({
        level, gearValue, hp, maxHp: maxHp || 0, mp, maxMp: maxMp || 0, cp, maxCp: maxCp || 0,
        resources: Visible.resources(hpRatio, cpRatio, mpRatio, manaDependent),
        offense: Number(manaDependent ? actor?.fetchCollectiveMAtk?.() : actor?.fetchCollectivePAtk?.()) || 0,
        speed: Number(manaDependent ? actor?.fetchCollectiveCastSpd?.() : actor?.fetchCollectiveAtkSpd?.()) || 0,
        pDef: Number(actor?.fetchCollectivePDef?.()) || 0,
        mDef: Number(actor?.fetchCollectiveMDef?.()) || 0,
        potionStock, summonPower
    });
}

function opponentsOf(session, threats) {
    const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
    const opponents = new Map(threats.map((actor) => [actorId(actor), actor]));
    for (const threat of threats) for (const member of Threats.members(threat.session)) {
        if (member.actor !== session.actor && !sameParty(session, member) && !sameClan(session.actor, member.actor)
            && !Threats.inPeace(member.actor) && Threats.distance(threat, member.actor) <= Threats.PARTY_RADIUS) {
            opponents.set(actorId(member.actor), member.actor);
        }
    }
    return opponents;
}

function condition(actor) {
    const maxCp = Number(actor?.fetchMaxCp?.() || 0);
    return Visible.condition(
        addon.botPvpRiskRatio(Number(actor?.fetchHp?.() || 0), Number(actor?.fetchMaxHp?.()), 1),
        addon.botPvpRiskRatio(Number(actor?.fetchCp?.() || 0), maxCp, 0),
        addon.botPvpRiskRatio(Number(actor?.fetchMp?.() || 0), Number(actor?.fetchMaxMp?.()), 1),
        invoke('GameServer/Bot/AI/BotRoles').shouldRestForMana(actor), maxCp > 0
    );
}

function fearOf(actor, others, now = Date.now()) {
    const Memory = invoke('GameServer/Social/InteractionMemoryRuntime');
    const self = actorId(actor);
    let fear = 0;
    for (const other of others) {
        const id = actorId(other);
        if (self > 0 && id > 0 && id !== self) fear = Math.max(fear, Visible.fear(Memory.assess({ id: self }, { id }, {}, now)));
    }
    return fear;
}

function defenseDecision(session, threats, { allyAllowed = () => true, key = null } = {}) {
    const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
    const allies = Threats.members(session).filter((m) => m !== session && allyAllowed(m)
        && !Threats.inPeace(m.actor) && Threats.distance(session.actor, m.actor) <= Threats.PARTY_RADIUS);
    const opponents = opponentsOf(session, threats);
    const voice = invoke('GameServer/Bot/AI/BotChatVoice');
    const persona = voice.profile(session);
    const traits = {
        caution: voice.trait(session, 'caution'),
        assertiveness: voice.trait(session, 'assertiveness'),
        empathy: voice.trait(session, 'empathy')
    };
    const own = [session.actor, ...allies.map((m) => m.actor)];
    const pets = (actors) => actors.reduce((sum, actor) => sum + Visible.actorPeople(actor) - 1, 0);
    const verdict = Visible.canWin({
        own: { look: Visible.best(own.map(Visible.actorLook)), people: own.length + pets(own),
            strength: own.reduce((sum, actor) => sum + condition(actor), 0) + pets(own) },
        other: Visible.actorSide([...opponents.values()]),
        traits, fear: fearOf(session.actor, threats),
        knowledge: persona ? { source: session, persona, key: key || `defense:${actorId(session.actor)}:${actorId(threats[0])}` } : null
    });
    const fight = Visible.willing(verdict, ...(key || ['defense', actorId(session.actor), actorId(threats[0]), Date.now()]));
    const d = addon.botPvpRiskDefenseDecision(Boolean(fight), traits.caution, voice.trait(session, 'resilience'));
    return {
        action: d.action, score: verdict.ratio, chance: verdict.chance, verdict: verdict.verdict,
        allyIds: allies.map((m) => actorId(m.actor)), enemyIds: [...opponents.keys()],
        requiredRatio: verdict.required, reasons: d.reasons,
        criticalFleeChance: Aggression.retreatChance(d.baseRetreatChance, Config.pvpAggression)
    };
}

function sighting(session, pk, now = Date.now()) {
    const voice = invoke('GameServer/Bot/AI/BotChatVoice');
    const threat = Visible.actorSide([...opponentsOf(session, [pk]).values()]);
    const persona = voice.profile(session);
    return {
        ownLook: Visible.actorLook(session.actor), ownPeople: Visible.actorPeople(session.actor),
        threatLook: threat.look, threatPeople: threat.people, threatStrength: threat.strength,
        traits: persona?.traits, fear: fearOf(session.actor, [pk], now),
        knowledge: persona ? { source: session, persona, key: `sighting:${actorId(session.actor)}:${actorId(pk)}:${now}` } : null
    };
}

module.exports = { evaluate, sighting, isCombatAlly, sameClan, sameParty, combatStrength, defenseDecision, opponentsOf, fearOf };
