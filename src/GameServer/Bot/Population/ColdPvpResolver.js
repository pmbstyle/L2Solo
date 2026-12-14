'use strict';
// Bounded, deterministic skirmishes. No actors, SQL, timers or population scans.
const Profile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const { combat } = invoke('GameServer/Bot/Population/BackgroundResolver');
const Rules = invoke('GameServer/Skills/C4SkillRules');
const Aid = require('../../Social/OpponentAidPolicy');
const Config = require('./PopulationConfig');
const Visible = require('../../Social/VisibleStrength');
const Tendency = require('../AI/TendencyRoll');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const DeathExperience = invoke('GameServer/Progression/DeathExperience');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botColdPvpConstants',
    'botColdPvpAllowed',
    'botColdPvpOwnSide',
    'botColdPvpClearlyWeaker',
    'botColdPvpOpenGate',
    'botColdPvpWindowBudget',
    'botColdPvpPickTurn',
    'botColdPvpApplyHit',
    'botColdPvpFinalize'
])();
const { clearGap: CLEAR_GAP, maxActions: MAX_ACTIONS, maxDurationMs: MAX_DURATION_MS, recoveryMs: RECOVERY_MS } = addon.botColdPvpConstants();
const clamp = (n, low, high) => Math.max(low, Math.min(high, n));
const clan = (state) => Number(state.stats?.clanId || state.clanId || 0);
const normAggression = (v) => (v === undefined || v === null || String(v).trim() === '' ? 0.5 : Number(v));
const optNum = (v) => (v == null ? undefined : (n => (Number.isFinite(n) ? n : undefined))(Number(v)));

function allowed(sides, war = false) {
    const pack = (side) => side.members.map((s) => {
        const locX = typeof s.loc?.locX === 'number' ? s.loc.locX : Number.NaN;
        const locY = typeof s.loc?.locY === 'number' ? s.loc.locY : Number.NaN;
        return {
            phaseCold: s.phase === 'cold', hp: Number(s.vitals?.hp ?? Number.NaN), locX, locY,
            inPeaceZone: Number.isFinite(locX) && Number.isFinite(locY) ? utils.isInPeaceZone(locX, locY, s.loc.locZ) : false,
            clanId: clan(s)
        };
    });
    return addon.botColdPvpAllowed(pack(sides[0]), pack(sides[1]), Boolean(war));
}

function ownSide(states, timestamp, coarse = false) {
    return addon.botColdPvpOwnSide(states.map((s) => {
        const p = Profile.fightProfile(s, timestamp);
        const look = Visible.stateLook(s);
        return {
            hp: Number(s.vitals?.hp), maxHp: p.maxHp, cp: p.cp, maxCp: p.maxCp, mp: Number(s.vitals?.mp), maxMp: p.maxMp,
            manaDependent: Roles.shouldRestForMana(s), look: { weapon: look.weapon, glow: look.glow, body: look.body },
            people: Visible.statePeople(s, timestamp)
        };
    }), Boolean(coarse));
}

const clearlyWeaker = (own, other, timestamp) => addon.botColdPvpClearlyWeaker(ownSide(own, timestamp, true), Visible.stateSide(other, timestamp));

function resolve({ sides, roles, timestamp, rng, personaFor, step = null, openingSide = 1, key = null, wars = null, war = false }) {
    if (!allowed(sides, war)) return { started: false, reason: 'pvp_protected_context' };
    if (war && !wars?.between(clan(sides[0].principal), clan(sides[1].principal)).mutual) return { started: false, reason: 'war_changed' };
    const agg = normAggression(Config.pvpAggression);
    if (addon.botColdPvpOpenGate(Boolean(step?.resuming), false, 0, agg) === 'pvp_passive') return { started: false, reason: 'pvp_passive' };
    const fighters = sides.flatMap((side, index) => side.members
        .filter((state) => state.vitals?.hp > 0 && (state.characterId === side.principal.characterId || roles.get(state.characterId) === 'support'))
        .map((state) => {
            const profile = Profile.fightProfile(state, timestamp);
            return {
                state, side: index, profile, id: state.characterId,
                caution: clamp(Number(personaFor(state)?.traits?.caution ?? 0.5), 0, 1),
                vitals: { hp: clamp(state.vitals.hp, 0, profile.maxHp), maxHp: profile.maxHp, mp: clamp(state.vitals.mp, 0, profile.maxMp), maxMp: profile.maxMp },
                cp: step ? clamp(Number(state.stats?.coldCombat?.cp ?? profile.cp), 0, profile.maxCp) : profile.cp,
                readyAt: step?.resuming ? Math.max(0, Number(state.stats?.coldPvp?.readyAt || timestamp) - timestamp) : index === openingSide ? 0 : 100,
                flagged: Number(state.stats?.coldPvp?.flagUntil || 0) > timestamp,
                flagUntil: Number(state.stats?.coldPvp?.flagUntil || 0),
                lastVictimId: Number(state.stats?.coldPvp?.lastVictimId || 0),
                lastVictimAt: Number(state.stats?.coldPvp?.lastVictimAt || 0),
                cooldowns: { ...(state.stats?.coldCombat?.cooldowns || {}) },
                ...combat.coldChargeState(state, timestamp),
                kills: [], attacks: 0, skills: 0, heals: 0, preparations: 0
            };
        }));
    if (!step?.resuming) {
        const involved = (side) => fighters.filter((f) => f.side === side).map((f) => f.state);
        const weaker = clearlyWeaker(involved(openingSide), involved(1 - openingSide), timestamp);
        const gateKey = key || `cold_open:${sides[openingSide].principal.characterId}:${sides[1 - openingSide].principal.characterId}:${timestamp}`;
        const blocked = addon.botColdPvpOpenGate(false, weaker, Tendency.roll(gateKey, 'open'), agg);
        if (blocked) return { started: false, reason: blocked };
    }
    const n = fighters.length;
    let mutualWarMatrix;
    if (war) {
        mutualWarMatrix = new Array(n * n);
        for (let i = 0; i < n; i++) for (let j = 0; j < n; j++) {
            mutualWarMatrix[i * n + j] = Boolean(wars?.between(clan(fighters[i].state), clan(fighters[j].state)).mutual);
        }
    }
    const { windowMs, actionBudget } = addon.botColdPvpWindowBudget(Boolean(step), Number(step?.until ?? 0), Number(step?.expiresAt ?? 0),
        timestamp, step?.maxActions == null ? undefined : Number(step.maxActions));
    let time = 0, actions = 0, losingSide = null, outcome = 'disengaged';
    const incidents = new Map(), help = new Map(), opponentAid = new Map();
    const incident = (victim, attacker, killed = false) => {
        const k = `${victim.id}:${attacker.id}`;
        incidents.set(k, { sourceId: victim.id, targetId: attacker.id, targetName: String(attacker.state.name || ''), killed: killed || incidents.get(k)?.killed || false });
    };
    const turnFighters = fighters.map((f) => ({ id: f.id, side: f.side, hp: f.vitals.hp, maxHp: f.vitals.maxHp, readyAt: f.readyAt, caution: f.caution }));
    const turnInput = {
        fighters: turnFighters, actions: 0, actionBudget, windowMs, timestamp, hasStep: Boolean(step),
        stepResuming: Boolean(step?.resuming), stepExpiresAt: Number(step?.expiresAt ?? 0),
        side0PrincipalId: sides[0].principal.characterId, side1PrincipalId: sides[1].principal.characterId,
        mutualWarMatrix, aggression: agg
    };
    while (actions < actionBudget) {
        for (let i = 0; i < n; i++) { turnFighters[i].hp = fighters[i].vitals.hp; turnFighters[i].readyAt = fighters[i].readyAt; }
        turnInput.actions = actions;
        const turn = addon.botColdPvpPickTurn(turnInput);
        if (turn.kind === 'stop') { if (turn.stopTime != null) time = turn.stopTime; outcome = turn.outcome; losingSide = turn.losingSide ?? null; break; }
        const next = fighters[turn.attackerIdx], target = fighters[turn.targetIdx];
        const opponents = turn.opponentIndices.map((i) => fighters[i]);
        time = next.readyAt;
        actions++;
        combat.expireCharges(next, timestamp + time);
        const allies = fighters.filter((f) => f.side === next.side);
        const heal = combat.chooseHeal(next.profile, allies, next.vitals.mp, next.cooldowns, timestamp + time, next);
        const policy = { pvp: true, party: sides[next.side].members.length > 1, hp: next.vitals.hp };
        const preparation = heal ? null : combat.chooseChargeSkill(next.profile, next.vitals.mp, next.cooldowns, timestamp + time, next.charges, policy);
        const selected = heal || preparation ? null : combat.chooseSkill(next.profile, next.vitals.hp, next.vitals.mp, next.cooldowns, timestamp + time, next.charges, rng, policy);
        const skill = heal?.skill || preparation || selected?.skill;
        const delay = combat.actionDelayMs(next.profile, skill);
        if (!step && time + delay > MAX_DURATION_MS) { next.readyAt = MAX_DURATION_MS + 1; continue; }
        if (skill) { combat.spendSkill(next, skill, timestamp + time); next.skills++; }
        if (preparation) {
            combat.addCharges(next, 1, Rules.resolve(preparation).maxCharges, timestamp + time);
            next.preparations++;
        } else if (heal) {
            for (const event of combat.applyAllyHeal(next, allies, heal, null, timestamp + time)) {
                help.set(`${event.sourceId}:${event.targetId}:${event.type}`, event);
                const recipient = allies.find((f) => f.id === event.sourceId);
                const victim = opponents.find((f) => f.id === Aid.victimId(recipient, next.id, timestamp + time));
                if (victim) opponentAid.set(`${victim.id}:${next.id}`, { sourceId: victim.id, targetId: next.id, type: 'aided_opponent' });
            }
            next.heals++;
        } else {
            next.attacks++;
            incident(target, next);
            const at = timestamp + time;
            const rawDamage = combat.attackDamage(next, selected, target.profile, rng, { at });
            combat.settleCharges(next, skill ? Rules.resolve(skill) : {}, at);
            const targetRescued = fighters.find((f) => f.id === target.lastVictimId && f.side === next.side && f.id !== next.id);
            const attackerRescued = fighters.find((f) => f.id === next.lastVictimId && f.side === target.side && f.id !== target.id);
            const hit = addon.botColdPvpApplyHit({
                timestamp, time, delay, rawDamage, hasSkill: Boolean(skill),
                targetReflectDam: skill ? 0 : Number(Profile.hitStatAdd(target, 'reflectDam', at)),
                attackerBow: next.profile.equipment?.weaponKind === 'Weapon.Bow', war: Boolean(war), hasStep: Boolean(step),
                attackerIdx: turn.attackerIdx, attackerSide: next.side, attackerHp: next.vitals.hp, attackerCp: next.cp,
                attackerKarma: Number(next.state.stats?.karma || 0), attackerFlagged: next.flagged, attackerFlagUntil: next.flagUntil,
                attackerLastVictimId: next.lastVictimId, attackerLastVictimAt: next.lastVictimAt,
                targetIdx: turn.targetIdx, targetId: target.id, targetSide: target.side, targetHp: target.vitals.hp,
                targetMaxHp: target.vitals.maxHp, targetCp: target.cp, targetKarma: Number(target.state.stats?.karma || 0),
                targetFlagged: target.flagged, targetLastVictimId: target.lastVictimId, targetLastVictimAt: target.lastVictimAt,
                mutualWar: war ? mutualWarMatrix[turn.attackerIdx * n + turn.targetIdx] : Boolean(wars?.between(clan(next.state), clan(target.state)).mutual),
                targetSideOtherAlive: fighters.some((f, idx) => idx !== turn.targetIdx && f.side === target.side && f.vitals.hp > 0),
                attackerSideOtherAlive: fighters.some((f, idx) => idx !== turn.attackerIdx && f.side === next.side && f.vitals.hp > 0),
                targetRescuedId: targetRescued ? targetRescued.id : undefined, targetRescuedHp: targetRescued?.vitals.hp || 0,
                targetRescuedMaxHp: targetRescued?.vitals.maxHp || 0,
                attackerRescuedId: attackerRescued ? attackerRescued.id : undefined, attackerRescuedHp: attackerRescued?.vitals.hp || 0,
                attackerRescuedMaxHp: attackerRescued?.vitals.maxHp || 0
            });
            next.vitals.hp = hit.attackerHp; next.cp = hit.attackerCp; next.flagged = hit.attackerFlagged;
            next.flagUntil = hit.attackerFlagUntil; next.lastVictimId = hit.attackerLastVictimId; next.lastVictimAt = hit.attackerLastVictimAt;
            target.vitals.hp = hit.targetHp; target.cp = hit.targetCp;
            if (hit.recoilIncident) incident(next, target);
            for (const h of hit.helpEvents) help.set(`${h.sourceId}:${fighters[h.targetIdx].id}:helped_in_combat`, { sourceId: h.sourceId, targetId: fighters[h.targetIdx].id, type: 'helped_in_combat' });
            for (const k of hit.kills) {
                const killer = fighters[k.killerIdx], victim = fighters[k.victimIdx];
                incident(victim, killer, true);
                killer.kills.push({ victimId: victim.id, victimLevel: victim.state.level, outcome: k.outcome });
            }
            if (hit.breakLoop) { losingSide = hit.losingSide ?? null; outcome = hit.outcome; time = hit.time; break; }
        }
        next.readyAt = time + delay;
    }
    if (!step?.resuming && !fighters.some((f) => f.attacks || f.preparations)) return { started: false, reason: 'no_hostile_action' };
    const incidentList = [...incidents.values()];
    const fin = addon.botColdPvpFinalize({
        timestamp, time, hasStep: Boolean(step), stepUntil: Number(step?.until ?? 0), stepExpiresAt: Number(step?.expiresAt ?? 0),
        actions, actionBudget, losingSide: losingSide ?? undefined, outcome, stepSeen: step?.seen || [], incidents: incidentList,
        fighters: fighters.map((f) => ({
            id: f.id, hp: f.vitals.hp, cp: f.cp, readyAt: f.readyAt, flagged: f.flagged, flagUntil: f.flagUntil,
            lastVictimId: f.lastVictimId, lastVictimAt: f.lastVictimAt, charges: f.charges,
            chargeExpiresAt: optNum(f.chargeExpiresAt), priorDeaths: Number(f.state.stats?.deaths || 0),
            priorEnemies: (f.state.stats?.pvpEnemies || []).map((e) => ({
                id: Number(e.id), name: String(e.name || ''), attacks: Number(e.attacks || 0), kills: Number(e.kills || 0),
                lastAttackAt: optNum(e.lastAttackAt), lastSeenAt: Number(e.lastSeenAt || 0), lastKillAt: optNum(e.lastKillAt)
            }))
        }))
    });
    const PeopleKnowledge = require('../../Social/PeopleKnowledge');
    const updates = new Map(fighters.map((f, idx) => {
        const fo = fin.fighters[idx];
        const next = { ...f.state, activity: fo.activity, vitals: f.vitals,
            stats: { ...PeopleKnowledge.statsAfter(f.state.stats, key), deaths: fo.deaths, restUntil: fo.restUntil, pvpEnemies: fo.pvpEnemies,
                coldPvp: { at: fo.coldPvpAt, until: fo.coldPvpUntil, outcome: fo.coldPvpOutcome, lastVictimId: fo.lastVictimId,
                    lastVictimAt: fo.lastVictimAt, readyAt: fo.readyAt, flagUntil: fo.flagUntil,
                    ...(fo.recoverUntil !== undefined ? { recoverUntil: fo.recoverUntil } : {}) },
                coldCombat: { ...(f.state.stats?.coldCombat || { ...Profile.seedSnapshot(f.state, timestamp), effects: f.profile.effects }),
                    cp: fo.cp, cpAt: fo.cpAt, cooldowns: fo.dead ? {} : f.cooldowns, charges: fo.charges,
                    chargeExpiresAt: fo.chargeExpiresAt ?? null, ...(fo.dead ? { effects: [], charges: 0, chargeExpiresAt: null, summon: null } : {}) } } };
        const killer = fighters.find((other) => other.kills.some((k) => k.victimId === f.id));
        return [f.id, fo.dead ? DeathExperience.applyColdDeath(next, { timestamp, cold: true, killerPlayable: true,
            clanWar: !!killer && !!wars?.between(clan(killer.state), clan(f.state)).outgoing }).state : next];
    }));
    return { started: true, ongoing: fin.ongoing, outcome: fin.outcome, durationMs: fin.durationMs, until: fin.until, losingSide, updates,
        incidents: incidentList, help: [...help.values()], opponentAid: [...opponentAid.values()], fighters: fighters.map((f) => ({ id: f.id, side: f.side,
            hp: f.vitals.hp, mp: f.vitals.mp, cp: f.cp, attacks: f.attacks, skills: f.skills,
            preparations: f.preparations, charges: f.charges, heals: f.heals, kills: f.kills })), actions };
}

module.exports = { resolve, allowed, ownSide, clearlyWeaker, CLEAR_GAP, MAX_ACTIONS, MAX_DURATION_MS, RECOVERY_MS };
