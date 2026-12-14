'use strict';

const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const Shots = invoke('GameServer/Inventory/ShotStock');
const Rules = invoke('GameServer/Skills/C4SkillRules');
const Buffs = invoke('GameServer/Bot/AI/PartyBuffLoadout');
const F = invoke('GameServer/Formulas');
const Capabilities = require('../../Clan/ClanCandidateCapabilities');
const Supply = require('./RaidSupplyPolicy');
const Priority = require('./RaidRosterPriority');
const GrandBosses = require('../../RaidBoss/GrandBossRules');
const Forecast = require('./RaidCombatAssessment');
const { prepared, tankArmor, equipmentFailures, damageEstimate } = Forecast;

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botRaidPolicyLevelAllowed', 'botRaidPolicyIsCriminal', 'botRaidPolicyRole',
    'botRaidPolicyCandidatePower', 'botRaidPolicyIsAvailable', 'botRaidPolicyCompatOk',
    'botRaidPolicyHasUniversalRaidBuffs', 'botRaidPolicyShortlistHealers',
    'botRaidPolicyComposition', 'botRaidPolicySelectReplacements',
    'botRaidPolicyRepairDeferred', 'botRaidPolicyLevelShortlist', 'botRaidPolicyRankIndices',
    'botRaidPolicyPullAdmission'
])();

const id = s => Number(s?.characterId);
const isObjective = o => o?.opportunisticRaid === true && o.sourceKind === 'raid';
const levelAllowed = (s, bossLevel, source = null) => addon.botRaidPolicyLevelAllowed(
    Number(s.level), Number(bossLevel), Number(GrandBosses.maxLevel(source, bossLevel + 8)));
// Nearby ordinary mobs can grant a level during travel or preparation.
// Keep one level before the native +8 curse boundary when recruiting.
const recruitLevelAllowed = (s, bossLevel, source = null) => levelAllowed(s, bossLevel, source)
    && addon.botRaidPolicyLevelAllowed(Number(s.level), Number(bossLevel), Number(GrandBosses.maxLevel(source, bossLevel + 7)));
const criminal = s => addon.botRaidPolicyIsCriminal(
    Boolean(s?.stats?.pkProfile || s?.pkProfile), String(s?.stats?.strategy || ''),
    Number(s?.stats?.karma ?? s?.karma), Number(s?.stats?.pk ?? s?.pk));
const role = s => {
    if (Roles.isPartyMusicFighter(s)) return addon.botRaidPolicyRole(true, '', false) ?? null;
    const inferred = String(Roles.inferRole(s) || '');
    const needHeal = inferred === 'healer' || inferred === 'buffer';
    return addon.botRaidPolicyRole(false, inferred, needHeal && Capabilities.learnedSkills(s).some(Capabilities.healingSkill)) ?? null;
};

function hasAggression(s) {
    return Capabilities.learnedSkills(s).some(skill => !skill.passive && [28, 18].includes(Number(skill.selfId)));
}

function buffMask4(s) {
    let mask = 0;
    for (const skill of Capabilities.learnedSkills(s)) {
        if (skill.passive) continue;
        const semantic = Rules.resolveCached(skill);
        if (semantic.effectType !== 'buff' || !['friendly', 'party', 'ally'].includes(semantic.target)) continue;
        const family = Buffs.family(semantic.effect, semantic.stackFamily);
        if (family !== 'might' && family !== 'shield') continue;
        mask |= (family === 'might' ? 1 : 2) << (semantic.target === 'ally' || semantic.sourceTarget === 'clan' ? 2 : 0);
        if (mask === 15) break;
    }
    return mask;
}

function memberMeta(s) {
    return {
        id: id(s), level: Number(s.level), role: role(s) ?? undefined,
        hasAggression: hasAggression(s), clanId: Number(s.clanId || s.stats?.clanId || 0),
        buffMask4: buffMask4(s)
    };
}

function rankByScore(list, getScore) {
    if (list.length < 2) return [...list];
    return Array.from(addon.botRaidPolicyRankIndices(list.map(id), list.map(s => Number(getScore(s)))), i => list[i]);
}

function candidatePower(s) {
    if (role(s) !== 'damage') {
        return addon.botRaidPolicyCandidatePower(false, Number(Gear.combatReadiness(s).effectiveLevel), Number(s.level), 0, 1);
    }
    const weapon = Object.values(s.inventory || {}).find(i => (i.equipped || i.equippedCount > 0) && [7, 14].includes(Number(i.slot)));
    const item = require('../../Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, weapon?.selfId);
    const stats = item?.stats;
    const cycle = F.normalAttackMs(Number(stats?.atkSpd || 300), { bow: item?.template?.kind === 'Weapon.Bow', reuseDelay: stats?.reuseDelay ?? 1500 });
    return addon.botRaidPolicyCandidatePower(true, 0, Number(s.level), Number(stats?.pAtk || 0), Number(cycle));
}

function available(s, timestamp = Date.now(), preparationId = null) {
    if (!s?.accountName || s.phase !== 'cold' || !(Number(s.level) >= 20)
        || !['hunting', 'resting', 'party_wait'].includes(s.activity)
        || s.party?.partyId || s.partyId || !(Number(s.vitals?.hp) > 0)) return false;
    const rawCid = Number(s.classId ?? s.stats?.classId);
    const classId = Number.isInteger(rawCid) && rawCid >= 0 && rawCid <= 0x7fffffff ? rawCid : -1;
    const held = Supply.held(s, timestamp);
    return addon.botRaidPolicyIsAvailable({
        hasAccountName: true, phase: s.phase, level: Number(s.level), classId, activity: s.activity,
        hasParty: false, hp: Number(s.vitals.hp), hasSiege: Boolean(Supply.siege(s, timestamp)),
        hasHeld: Boolean(held), heldMatchesPrep: Boolean(held && held.id === preparationId), criminal: criminal(s),
        hasBlocker: Boolean(s.stats?.travel || s.stats?.tradeMeeting || s.stats?.supplyErrand
            || s.stats?.warehouseWorkflow || s.stats?.pvpEncounter || s.stats?.pveEncounter
            || s.stats?.clanPartyObjective || s.stats?.playerPartyTakeover),
        strategy: String(s.stats?.strategy || ''), partyRequestPriority: String(s.stats?.partyRequest?.priority || ''),
        waitUntil: Number(s.stats?.coldCompetition?.wait?.until), timestamp: Number(timestamp)
    });
}

function candidateReady(s, timestamp = Date.now()) {
    if (!available(s, timestamp) || !role(s) || !(Supply.cash(s) > 0)) return false;
    if (role(s) === 'tank') return tankArmor(s).length === 0;
    const readiness = Gear.combatReadiness(s);
    if (role(s) !== 'damage') return true;
    const shot = Shots.planForState(s);
    return readiness.hasWeapon && shot.perAction > 0;
}

function compatible(a, b, assess, timestamp) {
    return [[a, b], [b, a]].every(([source, target]) => {
        const r = assess({ id: id(source), clanId: Number(source.clanId || source.stats?.clanId || 0) },
            { id: id(target), clanId: Number(target.clanId || target.stats?.clanId || 0) }, {}, timestamp);
        return addon.botRaidPolicyCompatOk(r?.ready === true, String(r?.disposition || ''),
            Boolean(r?.diplomaticEnemy), Boolean(r?.clanSocial?.diplomaticEnemy), Number(r?.effective?.hostility || 0));
    });
}

function shortlistHealers(pool, kept, limit) {
    if (!(limit > 0)) return [];
    const filtered = (pool || []).filter(Boolean);
    if (!filtered.length) return [];
    const lim = Number.isFinite(limit) ? Math.min(filtered.length, Math.ceil(limit)) : filtered.length;
    const keptMetas = (kept || []).filter(Boolean).map(memberMeta);
    if (keptMetas.length && addon.botRaidPolicyHasUniversalRaidBuffs(keptMetas)) {
        const out = [], seen = new Set();
        for (const h of filtered) {
            const sid = id(h);
            if (!seen.has(sid)) { seen.add(sid); out.push(h); if (out.length >= lim) break; }
        }
        return out;
    }
    const indices = addon.botRaidPolicyShortlistHealers(filtered.map(memberMeta), keptMetas, lim);
    return Array.from(indices, i => filtered[i]);
}

function transientPveBlocked(s, timestamp = Date.now()) {
    if (!s?.stats?.pveEncounter) return false;
    return candidateReady({ ...s, stats: { ...s.stats, pveEncounter: null } }, timestamp);
}

function selectReplacements(kept, candidates = {}, { excludeKeys = null } = {}) {
    const keptClean = (kept || []).filter(Boolean), poolSource = candidates || {};
    const tanks = (poolSource.tank || []).filter(Boolean);
    const healers = (poolSource.healer || []).filter(Boolean);
    const damage = (poolSource.damage || []).filter(Boolean);
    const picks = addon.botRaidPolicySelectReplacements(
        keptClean.map(memberMeta), tanks.map(memberMeta), healers.map(memberMeta),
        damage.map(memberMeta), excludeKeys ? Array.from(excludeKeys) : []
    );
    if (!picks) return null;
    const pools = [keptClean, tanks, healers, damage];
    return picks.map(p => pools[p.source][p.index]);
}

function composition(members) {
    return addon.botRaidPolicyComposition(members.map(memberMeta));
}

function* levelShortlist(ranked, limit) {
    const n = Number(limit);
    const lim = n > 0 ? (Number.isFinite(n) ? Math.min(ranked.length, Math.ceil(n)) : ranked.length) : 0;
    const indices = lim && ranked.length ? addon.botRaidPolicyLevelShortlist(ranked.map(s => Number(s.level)), lim) : [];
    const selected = [];
    for (const idx of indices) { selected.push(ranked[idx]); yield; }
    return selected;
}

// Checkpoint after each equipment/shot inspection, power calculation and
// shortlist entry. Roles and scores never outlive this pass.
function* candidateSteps(candidates, cooldowns, tankCursor, timestamp, coverage = null, deferred = [], drainOnly = false) {
    const pool = [], tanks = [], byId = new Map();
    for (const s of candidates) {
        if ((cooldowns.get(id(s)) || 0) <= timestamp && candidateReady(s, timestamp)) {
            pool.push(s); byId.set(id(s), s);
            if (role(s) === 'tank') tanks.push(s);
        }
        yield;
    }
    const offset = tanks.length ? (tankCursor || 0) % tanks.length : 0;
    const anchors = [...tanks.slice(offset), ...tanks.slice(0, offset)].slice(0, 8);
    const priorityPass = !drainOnly && coverage && coverage.passes++ % 2 === 0;
    let priorityTank;
    if (priorityPass && tanks.length) {
        const scores = new Map();
        for (const tank of tanks) { scores.set(id(tank), Priority.facts(tank, 'tank', timestamp).score); yield; }
        const ranked = rankByScore(tanks, t => scores.get(id(t)));
        priorityTank = ranked[coverage.priorityCursor++ % ranked.length];
        yield;
    }
    const deferredTanks = [];
    if (coverage && deferred.length) {
        for (const ids of deferred) {
            if (ids.length === 9 && ids.some(k => !byId.has(k))) {
                const tank = byId.get(ids[0]);
                if (tank && role(tank) === 'tank' && hasAggression(tank)) deferredTanks.push(tank);
            }
            yield;
        }
    }
    const rawHealers = [], rawDamage = [], power = new Map(), hints = new Map();
    const searchAnchors = drainOnly ? deferredTanks : [...anchors, ...(priorityTank ? [priorityTank] : []), ...deferredTanks];
    for (const s of pool) {
        if (searchAnchors.some(t => Math.abs(t.level - s.level) <= 7)) {
            const wanted = role(s);
            if (wanted === 'healer' || wanted === 'damage') {
                power.set(id(s), candidatePower(s));
                if (priorityTank && Math.abs(priorityTank.level - s.level) <= 7) hints.set(id(s), Priority.facts(s, wanted, timestamp));
                (wanted === 'healer' ? rawHealers : rawDamage).push(s);
            }
        }
        yield;
    }
    const healers = rankByScore(rawHealers, s => power.get(id(s))); yield;
    const damage = rankByScore(rawDamage, s => power.get(id(s))); yield;
    if (coverage) {
        const levels = list => {
            const result = new Map();
            for (const state of list) result.set(state.level, (result.get(state.level) || 0) + 1);
            return result;
        };
        const healingLevels = levels(healers), damageLevels = levels(damage), proposals = [], selected = new Map(), rejected = {};
        const count = (map, low, high) => {
            let total = 0;
            for (let level = low; level <= high; level++) total += map.get(level) || 0;
            return total;
        };
        const seen = new Set();
        let priorityKey = null;
        const pick = members => {
            const key = members.map(id).sort((a, b) => a - b).join(':');
            if (seen.has(key)) return false;
            seen.add(key); proposals.push(members);
            for (const member of members) selected.set(id(member), member);
            return true;
        };
        if (priorityTank) {
            const upper = coverage.window(id(priorityTank), u => count(healingLevels, priorityTank.level + u - 7, priorityTank.level + u) >= 2
                && count(damageLevels, priorityTank.level + u - 7, priorityTank.level + u) >= 6);
            if (upper !== null) {
                for (const window of [upper, upper === 7 ? 6 : upper + 1]) {
                    const healing = [], rawFighters = [], low = priorityTank.level + window - 7, high = priorityTank.level + window;
                    for (const [list, target] of [[healers, healing], [damage, rawFighters]]) for (const state of list) {
                        if (state.level >= low && state.level <= high) target.push(state);
                        yield;
                    }
                    const pair = yield* Priority.supportPair(healing, hints);
                    const fighters = rankByScore(rawFighters, s => hints.get(id(s)).score); yield;
                    if (pair && fighters.length >= 6) {
                        const members = [priorityTank, ...pair, ...fighters.slice(0, 6)];
                        if (pick(members) && priorityKey === null) priorityKey = members.map(id).join(':');
                    }
                }
            }
        }
        const freshCount = proposals.length;
        if (deferred.length) {
            let healerMetas, damageMetas;
            for (const ids of deferred) {
                const members = [];
                for (const key of ids) { members.push(byId.get(key)); yield; }
                if (members.length === 9 && members.every(Boolean)) {
                    pick(members);
                } else if (members[0] && role(members[0]) === 'tank' && hasAggression(members[0])) {
                    healerMetas ||= healers.map(memberMeta);
                    damageMetas ||= damage.map(memberMeta);
                    const picks = addon.botRaidPolicyRepairDeferred(
                        members.map(m => (m ? { present: true, ...memberMeta(m) } : { present: false, id: 0, level: 0, hasAggression: false, clanId: 0, buffMask4: 0 })),
                        healerMetas, damageMetas, Array.from(seen)
                    );
                    if (picks) {
                        const pools = [members, [], healers, damage];
                        pick(picks.map(p => pools[p.source][p.index]));
                    }
                }
                if (proposals.length === 8) break;
            }
        }
        const draining = drainOnly || proposals.length > freshCount;
        let examined = 0;
        for (const tank of anchors) {
            if (proposals.length === 8 || draining) break;
            examined++;
            const upper = coverage.window(id(tank), u => count(healingLevels, tank.level + u - 7, tank.level + u) >= 2
                && count(damageLevels, tank.level + u - 7, tank.level + u) >= 6);
            if (upper === null) { rejected.raid_roles_missing = (rejected.raid_roles_missing || 0) + 1; yield; continue; }
            const healing = [], fighters = [], low = tank.level + upper - 7, high = tank.level + upper;
            let firstLevel = Infinity, lastLevel = 0;
            for (const [list, selectedRole] of [[healers, healing], [damage, fighters]]) {
                for (const s of list) {
                    if (s.level >= low && s.level <= high) {
                        selectedRole.push(s); firstLevel = Math.min(firstLevel, s.level); lastLevel = Math.max(lastLevel, s.level);
                    }
                    yield;
                }
            }
            pick([tank, ...coverage.members(id(tank), `${firstLevel}:${lastLevel}`, healing, fighters)]);
            yield;
        }
        return { candidates: [...selected.values()], proposals, rejected, tankCursor: offset + examined, priorityKey };
    }
    const selectedHealers = yield* levelShortlist(healers, 40);
    const selectedDamage = yield* levelShortlist(damage, 112);
    return { candidates: [...anchors, ...selectedHealers, ...selectedDamage], tankCursor: offset + 8 };
}

// Hydrate only the chosen combinations, then fail closed on current kits,
// membership and relationships. Eight proposals need at most 72 fresh rows
// and 288 bidirectional relationship checks, regardless of population size.
function* proposalSteps(proposals, hydrated, assess, timestamp, counters) {
    const byId = new Map(hydrated.map(s => [id(s), s])), result = [];
    for (const proposal of proposals) {
        const members = proposal.map(s => byId.get(id(s)));
        if (members.some(s => !s || !candidateReady(s, timestamp))) {
            counters?.reject('assembly', 'raid_members_changed'); yield; continue;
        }
        if (!composition(members).ready) {
            counters?.reject('assembly', 'raid_roles_or_learned_skills_missing'); yield; continue;
        }
        let agrees = true;
        for (let i = 0; i < members.length && agrees; i++) {
            for (let j = i + 1; j < members.length; j++) {
                counters?.add('socialChecks');
                agrees = compatible(members[i], members[j], assess, timestamp);
                yield;
                if (!agrees) break;
            }
        }
        if (agrees) result.push(members);
        else counters?.reject('assembly', 'raid_social_conflict');
        yield;
    }
    return result;
}

// Bounded roster search starts with the available adventurers, before looking
// at any boss. Every added member agrees with every existing member.
function* rosterSteps(candidates, assess, timestamp = Date.now(), limit = 8, windowCursor = 0) {
    const pool = [], power = new Map();
    for (const s of candidates) { if (candidateReady(s, timestamp)) pool.push(s); yield; }
    for (const s of pool) { power.set(id(s), candidatePower(s)); yield; }
    const ranked = rankByScore(pool, s => power.get(id(s)));
    const result = [], seen = new Set(), windows = [0, 3, 7], offset = windowCursor % windows.length;
    const tanks = pool.filter(s => role(s) === 'tank');
    for (const upper of [...windows.slice(offset), ...windows.slice(0, offset)]) {
        for (const tank of tanks) {
            const members = [tank];
            for (const wanted of ['healer', 'healer', ...Array(6).fill('damage')]) {
                let next;
                for (const s of ranked) {
                    if (role(s) !== wanted || members.includes(s)
                        || s.level < tank.level + upper - 7 || s.level > tank.level + upper
                        || Math.max(...members.map(m => m.level), s.level) - Math.min(...members.map(m => m.level), s.level) > 7) {
                        yield; continue;
                    }
                    let agrees = true;
                    for (const peer of members) {
                        agrees = compatible(s, peer, assess, timestamp);
                        yield;
                        if (!agrees) break;
                    }
                    if (agrees) { next = s; break; }
                }
                if (!next) break;
                members.push(next);
            }
            const key = members.map(id).sort((a, b) => a - b).join(':');
            if (composition(members).ready && !seen.has(key)) { result.push(members); seen.add(key); }
            if (result.length >= limit) return result;
            yield;
        }
    }
    return result;
}

function rosters(...args) {
    const steps = rosterSteps(...args);
    let next;
    do { next = steps.next(); } while (!next.done);
    return next.value;
}

function assessment(members, spot, options = {}) {
    return Forecast.assessment(members, spot, { ...options, roleFor: role,
        compositionReady: composition(members).ready, levelAllowed: (member, level) => levelAllowed(member, level, spot) });
}

// Re-read after the worker fences, before publishing any native actors. A new
// weapon needs a fresh forecast; a changed stock never inherits old readiness.
function pullAdmission(members, objective) {
    if (members.some(criminal)) return 'raid_composition_or_pk';
    const kits = objective.assessment?.kits, shotPlans = objective.assessment?.shotPlans;
    return addon.botRaidPolicyPullAdmission(members.map(s => {
        const meta = memberMeta(s);
        const kitMatches = kits?.find(([key]) => key === meta.id)?.[1] === Combat.kitEvents(s).join(':');
        let shotMatchesAndStocked = true;
        if (meta.role !== 'healer') {
            const expected = shotPlans?.find(p => p.id === meta.id);
            const plan = Shots.planForState(s);
            shotMatchesAndStocked = Boolean(expected && plan.selfId === expected.selfId && plan.perAction === expected.perAction
                && Number(s.inventory?.[plan.selfId]?.amount || 0) + Shots.beginnerAmount(s, plan) >= expected.required);
        }
        return { meta, isCriminal: false, levelAllowed: levelAllowed(s, objective.sourceLevel, objective), kitMatches, shotMatchesAndStocked };
    })) ?? null;
}

module.exports = { isObjective, levelAllowed, recruitLevelAllowed, available, criminal, compatible, role, hasAggression, transientPveBlocked, shortlistHealers, selectReplacements, candidatePower, candidateReady, composition, candidateSteps, proposalSteps, rosterSteps, rosters, prepared, tankArmor, equipmentFailures, damageEstimate, assessment, pullAdmission };
