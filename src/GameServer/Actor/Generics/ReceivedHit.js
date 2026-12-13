const BOT_WAKEUP_THROTTLE_MS = 750;
const FailureLog = require('../../../FailureLog');
const { killEffect } = require('../../World/KillEffect');
const BotPvpMemory = require('../../Bot/AI/BotPvpMemory');
const Karma = require('../../Karma');
const EffectStats = invoke('GameServer/Effects/EffectStats');
const PvpRules = invoke('GameServer/PvpRules');

function isBotSession(session) {
    return !!(
        session &&
        session.accountId &&
        String(session.accountId).startsWith('bot_')
    );
}

function wakeBotOnDamage(victimSession, attacker) {
    if (!isBotSession(victimSession) || !victimSession.aiActive) return;

    if (attacker && attacker !== victimSession.actor && typeof attacker.fetchId === 'function') {
        victimSession.incomingThreatId = attacker.fetchId();
        victimSession.incomingThreatAt = Date.now();
    }
    invoke('GameServer/Bot/AI/PartyAwareness').invalidateThreatProjection(victimSession);

    const now = Date.now();
    if (now - Number(victimSession.lastDamageWakeAt || 0) < BOT_WAKEUP_THROTTLE_MS) return;

    victimSession.lastDamageWakeAt = now;
    // Damage needs a prompt response even if a visibility refresh woke this
    // bot a moment ago. Repeated damage is already rate-limited above.
    const BotAI = invoke('GameServer/Bot/BotAI');
    if (!BotAI.promoteForPlayerInteraction(victimSession, 'player_damage', attacker?.session)) {
        BotAI.wakeup(victimSession, { urgent: true });
    }
}

// The hit's attacker: options.source, else the session's body. source null is
// a hit with no attacker (a damage-over-time tick of the character's own
// effect or of a caster that left; Lisvus PcStatus.reduceHp with no attacker):
// the character's own rules hold (wake, stand up, death), none that needs an
// attacker (CP shield, transfer pain, PvP and help memory, the bot's wake,
// combat stance).
function damageSource(session, options = {}) {
    return options.source === null ? null : options.source ?? session?.actor;
}

function applyCombatPointShield(session, actor, hit, source) {
    const attacker = source ?? session?.actor;
    const playable = !!attacker && attacker !== actor && PvpRules.isPlayable(attacker)
        && typeof actor?.fetchCp === 'function' && typeof actor?.setCp === 'function';
    const cp = playable ? Math.max(0, Number(actor.fetchCp()) || 0) : 0;
    const shielded = PvpRules.shieldDamage(cp, hit, playable);
    if (shielded.cp !== cp) actor.setCp(shielded.cp);
    return shielded.hp;
}

function applyTransferPain(session, actor, hit) {
    const incoming = Math.max(0, Number(hit) || 0);
    const percent = Math.max(0, Math.min(100, Number(EffectStats.add(actor, 'transDam')) || 0));
    const summon = actor?.summon;
    if (!incoming || !percent || !summon || summon.state?.fetchDead?.() === true || summon.isDead?.() === true) {
        return incoming;
    }

    // Lisvus C4 uses the master's 4000-unit forget range, not the later
    // chronicles' short transfer radius. A servitor must survive the transfer.
    const distanceSquared = ['fetchLocX', 'fetchLocY', 'fetchLocZ'].reduce((sum, coord) => {
        const delta = (Number(actor[coord]?.()) || 0) - (Number(summon[coord]?.()) || 0);
        return sum + delta * delta;
    }, 0);
    if (distanceSquared > 4000 * 4000) return incoming;

    const desired = Math.floor(incoming * percent / 100);
    const summonHp = Math.max(0, Number(summon.fetchHp?.()) || 0);
    const transferred = Math.min(desired, Math.max(0, summonHp - 1));
    if (!transferred) return incoming;

    summon.setHp(summonHp - transferred);
    summon.broadcastVitals?.();
    return incoming - transferred;
}

function tauntAfterPkKill(session, victim, attacker = session?.actor) {
    if (!isBotSession(session) || !attacker || Number(attacker.fetchKarma?.() || 0) <= 0) return;

    const now = Date.now();
    if (now - Number(session.lastPkTauntAt || 0) < 15000) return;
    session.lastPkTauntAt = now;

    const victimName = victim?.fetchName?.() || 'another victim';
    const lines = [
        `${victimName}, you should have run while you could.`,
        `Another one falls. Remember the name ${attacker.fetchName()}.`,
        `${victimName} was easy prey.`
    ];
    invoke('GameServer/Bot/BotAI').say(session, lines[Math.floor(Math.random() * lines.length)]);
}

// Lisvus L2PlayableInstance.doDie -> onKillUpdatePvPKarma: the acting
// player of the killer (a summon's or pet's owner) gets what PvpRules says for
// killing a character or its summon/pet; nothing inside an arena duel. A
// killed character loses its flag. Called for a character here and for a
// summon or pet by Npc Die.
function creditKill(session, source, victim) {
    if (!PvpRules.isPlayable(source) || !PvpRules.isPlayable(victim)) return null;
    const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
    const attacker = Threats.character(source), owner = Threats.character(victim);
    if (!attacker || !owner || attacker === owner
        || invoke('GameServer/World/ArenaCombatRules').suppressConsequences(attacker, owner)) return null;
    const siege = require('../../Siege/Runtime');
    if (victim === owner ? siege.recordFieldDefeat(attacker, owner) : siege.enemies(attacker, owner)) return null;
    const inActiveSiegeZone = siege.inActiveBattlefield(attacker, owner);
    const attackerSession = attacker.session || session;
    const Database = invoke('Database');
    const ServerResponse = invoke('GameServer/Network/Response');
    let outcome = PvpRules.killOutcome({ killerKarma: attacker.fetchKarma(), victimKarma: owner.fetchKarma(),
        victimFlagged: owner.fetchPvpFlag() > 0, mutualWar: invoke('GameServer/Clan/ClanWarRuntime').between(attacker, owner).mutual,
        victimIsPlayer: victim === owner });
    // C4 active Castle Siege battlefields act as PvP zones: suppress PK and
    // Karma penalties even when combatants are unregistered visitors.
    if (inActiveSiegeZone && (outcome === 'pk' || outcome === 'karma')) {
        outcome = 'none';
    }
    if (victim === owner) {
        const isBotSession = invoke('GameServer/World/World').isBotSession;
        const isPlayer = (character) => !!character.session && !isBotSession(character.session);
        const fact = invoke('GameServer/Social/PvpResponsibility').assess(attacker, victim);
        const at = Date.now();
        const encounter = attackerSession?.pvpEncounter;
        invoke('PvpJournal').hotKill({ attacker, victim, outcome, attackerKarma: attacker.fetchKarma(),
            playerInvolved: isPlayer(attacker) || isPlayer(victim), reason: `${fact.responsibility}:${fact.why || 'unknown'}`, at });
        killEffect('death.pvp_memory', () => BotPvpMemory.hotKill({
            killerId: attacker.fetchId(), victimId: victim.fetchId(), credit: outcome, at,
            encounter: encounter?.key === victim.session?.pvpEncounter?.key ? encounter : null,
            bots: [isBotSession(attackerSession) ? attacker.fetchId() : null,
                isBotSession(victim.session) ? victim.fetchId() : null].filter(Boolean)
        }).catch(error => FailureLog.note('death.pvp_memory', error)));
    }
    if (outcome !== 'none') {
        const previousKarma = attacker.fetchKarma();
        const tally = PvpRules.tallyAfterKill({ pvp: attacker.fetchPvp(), pk: attacker.fetchPk(), karma: previousKarma,
            level: attacker.fetchLevel() }, outcome, owner.fetchLevel());
        attacker.setPvp(tally.pvp);
        attacker.setPk(tally.pk);
        attacker.setKarma(tally.karma);
        if (isBotSession(attackerSession) && !Karma.closesTowns(previousKarma) && Karma.closesTowns(tally.karma)) {
            killEffect('death.pk_meeting_ads', () => invoke('GameServer/AfkTrade/AfkTradeService').merchantBecamePk(attacker.fetchId()));
        }
        attackerSession.dataSendToMe(ServerResponse.userInfo(attacker));
        attackerSession.dataSendToOthers(ServerResponse.charInfo(attacker), attacker);
        attackerSession.dataSendToOthers(ServerResponse.relationChanged(attacker), attacker);
        // A lost write rolls the tally back at the next restart: counted, the first logged.
        Database.updateCharacterPvpPkKarma(attacker.fetchId(), attacker.fetchPvp(), attacker.fetchPk(), attacker.fetchKarma())
            .catch(error => FailureLog.note('db.write:character_karma', error));
    }
    if (victim !== owner) return outcome;

    victim.setPvpFlag(0);
    if (victim.session) {
        victim.session.dataSendToMe(ServerResponse.userInfo(victim));
        victim.session.dataSendToOthers(ServerResponse.relationChanged(victim), victim);
    } else {
        attackerSession.dataSendToOthers(ServerResponse.relationChanged(victim), victim);
    }
    attackerSession.dataSendToMe(ServerResponse.relationChanged(victim));
    if (victim.session && victim.session.pvpFlagTimer) {
        clearTimeout(victim.session.pvpFlagTimer);
        victim.session.pvpFlagTimer = undefined;
    }
    tauntAfterPkKill(attackerSession, victim, attacker);
    return outcome;
}

function receivedHit(session, actor, hit, options = {}) {
    if (invoke('GameServer/Effects/EffectStore').hasDebuff(actor, 'petrification')) return;
    const Generics = invoke(path.actor);
    const EffectRestrictions = invoke('GameServer/Effects/EffectRestrictions');
    const victimSession = actor?.session;
    const source = damageSource(session, options);
    const ArenaCombatRules = invoke('GameServer/World/ArenaCombatRules');
    if (source && source !== actor && !ArenaCombatRules.canInteract(source, actor)) return;
    if (Number(hit) > 0) {
        if (!ArenaCombatRules.suppressConsequences(source, actor) && Number(actor.fetchClanId?.()) > 0
            && (Number(source?.fetchClanId?.()) > 0 || Number(source?.fetchOwnerId?.()) > 0)) {
            invoke('GameServer/Clan/ClanWarRuntime').recordCombat(source, actor);
        }
        invoke('GameServer/Bot/AI/BotPvpThreats').record(actor, source);
    }
    const siegeGuard = source?.siegeType === 'guard';
    const cpBefore = siegeGuard ? Number(actor.fetchCp?.() || 0) : 0;
    const afterTransfer = source && !options.transferPainApplied
        ? applyTransferPain(session, actor, hit)
        : hit;
    const hpDamage = source ? applyCombatPointShield(session, actor, afterTransfer, source) : hit;
    if (source && hit > 0 && actor.attack?.activeCast?.skill?.fetchSelfId?.() === require('../../Siege/Rules').SEAL) {
        actor.attack.abortCast(actor.session || session, actor, { interruptedBy: source, damage: hit });
    }

    if (options.wakeSleep !== false) {
        EffectRestrictions.wakeOnDamage(actor, victimSession || session);
    }
    const hpBefore = actor.fetchHp();
    if (Number(hit) > 0 && source && !source.fetchKind && !actor.fetchKind) {
        const Knowledge = require('../../Social/PeopleKnowledge');
        Knowledge.recordActor(actor, source); Knowledge.recordActor(source, actor);
    }
    actor.setHp(Math.max(0, hpBefore - hpDamage)); // HP bar would disappear if less than zero
    if (siegeGuard) {
        const damage = hpBefore - actor.fetchHp() + cpBefore - Number(actor.fetchCp?.() || 0);
        if (damage > 0) source.siegeLastHit = { at: Date.now(), memberId: actor.fetchId() };
    }
    invoke('GameServer/Social/CombatHelpMemory').recordDamage(source, actor, hpBefore - actor.fetchHp());
    actor.statusUpdateVitals(actor);

    // On hit, actor should stand-up
    if (actor.state.fetchSeated()) {
        Generics.basicAction(session, actor, { actionId: 0 });
    }

    // Bummer
    if (actor.fetchHp() <= 0) {
        killEffect('death.defeat_memory', () => invoke('GameServer/Social/CombatHelpMemory').recordDefeat(source, actor));
        const killer = invoke('GameServer/Bot/AI/BotPvpThreats').character(source);
        if (killer && !ArenaCombatRules.suppressConsequences(killer, actor)) {
            killEffect('death.enemy_memory', () => invoke('GameServer/Bot/AI/BotEnemyMemory').record(actor, killer, true));
        }
        if (hpBefore > 0 && !actor.fetchKind) killEffect('death.pvp_credit', () => creditKill(session, source, actor));

        Generics.die(session, actor, { source, killer });
        return;
    }

    if (source) {
        wakeBotOnDamage(victimSession, source);
        invoke('GameServer/Bot/AI/RaidHealQueue').wakeOnDamage(victimSession, source, hpBefore);
    }
    actor.automation.replenishVitals(actor);
    if (source) Generics.enterCombatState(session, actor);
}

module.exports = receivedHit;
module.exports.applyCombatPointShield = applyCombatPointShield;
module.exports.creditKill = creditKill;
module.exports.applyTransferPain = applyTransferPain;
