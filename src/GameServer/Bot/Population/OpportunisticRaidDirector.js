'use strict';

const Policy = require('./OpportunisticRaidPolicy');
const Supply = require('./RaidSupplyPolicy');
const SearchWork = require('./RaidSearchWork');
const Priority = require('./RaidRosterPriority');
const { RaidRosterCoverage } = require('./RaidRosterCoverage');
const { RaidSearchCounters, LIMITS } = require('./RaidSearchCounters');
const Trace = require('../DecisionTrace');

const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'ColdResHrRaidDirector',
    'coldResHrFilterRepairSurvivingBase',
    'coldResHrSortRepairRoleCandidates',
    'coldResHrClassifyForecastOutcome'
]);

const ROSTER = 9;

function knownIncompatible(a, b, assessSocial, timestamp) {
    return [[a, b], [b, a]].some(([source, target]) => {
        const r = assessSocial(
            { id: Number(source.characterId), clanId: Number(source.clanId || source.stats?.clanId || 0) },
            { id: Number(target.characterId), clanId: Number(target.clanId || target.stats?.clanId || 0) },
            {}, timestamp
        );
        return r?.ready === true && (r.disposition === 'hostile' || !!r.diplomaticEnemy
            || !!r.clanSocial?.diplomaticEnemy || Number(r.effective?.hostility || 0) >= 10);
    });
}

function gearSigOf(state) {
    const inv = state.inventory;
    let gear = '';
    if (inv && typeof inv === 'object') {
        for (const key in inv) {
            const row = inv[key];
            if (!row || !(row.equipped || row.equippedCount > 0)) continue;
            gear += `${Number(row.selfId || key)}:${Number(row.slot) || 0}:${Number(row.enchant) || 0},`;
        }
    }
    const skills = state.stats?.coldCombat?.skills;
    const skillCount = Array.isArray(skills) ? skills.length : 0;
    let skillLevelSum = 0;
    if (skillCount) for (let i = 0; i < skillCount; i++) skillLevelSum += Number(skills[i]?.level) || 0;
    return `${gear}|${skillCount}:${skillLevelSum}`;
}

class OpportunisticRaidDirector {
    constructor(deps) {
        Object.assign(this, deps);
        this._addon = loadAddon();
        const native = this._native = new this._addon.ColdResHrRaidDirector();
        this._hasFailureState = false;
        this.pool = new Map();
        this.cooldowns = new Map();
        this.encounters = {
            clear: () => native.clearEncounters(),
            delete: key => native.deleteEncounter(String(key)),
            has: key => native.hasEncounter(String(key)),
            get size() { return native.encounterCount; }
        };
        this.spawnedBosses = new Set();
        this.pendingSearch = null;
        this.now = deps.now || Date.now;
        this.running = false;
        this.active = false;
        this.started = false;
        this.lastResult = { reason: 'starting' };
        this.searchEpoch = 0;
        this.coverage = new RaidRosterCoverage();
        this.searchCounters = new RaidSearchCounters();
        const form = this.form;
        if (form) this.form = async (...args) => {
            const party = await form.apply(this, args);
            if (party) this.searchCounters.formed();
            return party;
        };
    }

    get due() { return this._native.due ?? null; }
    set due(v) { this._native.due = v == null ? undefined : String(v); }
    get pacingAt() { return this._native.pacingAt; }
    set pacingAt(v) { this._native.pacingAt = Number(v) || 0; }
    get poolAtFailure() { return this._native.poolAtFailure ?? null; }
    set poolAtFailure(v) {
        const next = v == null ? undefined : Number(v);
        this._native.poolAtFailure = next;
        this._hasFailureState = next !== undefined;
    }
    get failureStatus() { return this._native.failureStatus ?? null; }
    set failureStatus(v) { this._native.failureStatus = v == null ? undefined : String(v); }
    get nextCooldownWakeAt() { return this._native.nextCooldownWakeAt; }
    set nextCooldownWakeAt(v) { this._native.nextCooldownWakeAt = Number(v) || 0; }
    get draining() { return this._native.draining; }
    set draining(v) { this._native.draining = Boolean(v); }
    get lastFormedAt() { return this._native.lastFormedAt; }
    set lastFormedAt(v) { this._native.lastFormedAt = Number(v) || 0; }
    get lastPulseAt() { return this._native.lastPulseAt; }
    set lastPulseAt(v) { this._native.lastPulseAt = Number(v) || 0; }
    get nextForecastAt() { return this._native.nextForecastAt; }
    set nextForecastAt(v) { this._native.nextForecastAt = Number(v) || 0; }
    get rosterCursor() { return this._native.rosterCursor; }
    set rosterCursor(v) { this._native.rosterCursor = Math.max(0, Math.trunc(Number(v) || 0)); }
    get rosterWindowCursor() { return this._native.rosterWindowCursor; }
    set rosterWindowCursor(v) { this._native.rosterWindowCursor = Math.max(0, Math.trunc(Number(v) || 0)); }
    get deferredRosters() { return this._native.deferredRosters; }
    set deferredRosters(v) {
        this._native.deferredRosters = Array.isArray(v)
            ? v.map(r => Array.isArray(r) ? r.map(Number) : [])
            : [];
    }
    get keystonesAtFailure() { return this._native.keystonesAtFailure ?? null; }
    get changedSinceFailure() { return new Set(this._native.changedSinceFailureIds()); }
    get unreachableBosses() { return new Set(this._native.unreachableBossIds()); }

    async start() {
        this.active = true;
        this.started = false;
        const rows = await this.database.execute([`SELECT startedAt, updatedAt, memberIdsJson
            FROM bot_background_parties WHERE json_extract(statsJson, '$.objective.opportunisticRaid') = 1
            AND updatedAt >= ?`, [Date.now() - Math.max(this.config.opportunisticRaidMemberCooldownMs,
            this.config.opportunisticRaidIntervalMs)], { read: true }], 'raid-opportunity:history');
        if (!this.active) return;
        for (const row of rows) {
            this.lastFormedAt = Math.max(this.lastFormedAt, Number(row.startedAt));
            this.remember(JSON.parse(row.memberIdsJson || '[]'), Number(row.updatedAt));
        }
        this.unsubscribeLife = this.life.subscribePublications(packet => {
            if (!this.active) return;
            if (packet.kind === 'reset') {
                this.finishSearch('interrupted');
                this._native.resetWorld(this.active);
                this._hasFailureState = false;
                this.searchEpoch++;
                this.pool.clear();
                this.coverage.clear();
                this.searchCounters.pendingRosters = 0;
                return;
            }
            const id = Number(packet.characterId);
            const clock = this.clockNow();
            const state = this.life.cachedState(id);
            if (state && Policy.available(state, clock)) {
                const characterId = Number(state.characterId);
                if (!this._hasFailureState) {
                    this.pool.set(characterId, state);
                    return;
                }
                if (!this.pool.has(characterId) && this.pool.size + 1 >= this.poolAtFailure + ROSTER) {
                    this.pool.set(characterId, state);
                    this.wake('raid_opportunity');
                    return;
                }
                const level = Number(state.level) || 0;
                const classId = Number(state.classId ?? state.stats?.classId) || 0;
                const hasCash = Supply.cash(state) > 0;
                const gearSig = gearSigOf(state);
                const cooldown = this.cooldowns.get(characterId) || 0;
                this.pool.set(characterId, state);
                const fast = this._native.stepPoolPublicationUnchanged(
                    characterId, this.pool.size, level, classId, hasCash, gearSig, cooldown, clock, this.active
                );
                if (fast.woke) { this._hasFailureState = false; return; }
                if (fast.handled) return;
                const meta = this.metaFor(state, clock, level, classId, hasCash, gearSig);
                if (this._native.commitPoolPublicationMeta(
                    characterId, this.pool.size, level, classId, hasCash, gearSig,
                    String(meta.role || ''), meta.ready, cooldown, clock, this.active
                )) this._hasFailureState = false;
            } else {
                this.pool.delete(id);
                if (this._hasFailureState) this._native.onPoolRemoval(id);
            }
        }, { replay: true });
        this.unsubscribeParty = this.parties.subscribeChanges(party => {
            if (!Policy.isObjective(party.stats?.objective)) return;
            this.lastFormedAt = Math.max(this.lastFormedAt, Number(party.startedAt));
            this.remember(party.memberIds, party.status === 'dissolved' ? Date.now() : party.startedAt);
            if (party.status === 'dissolved') this.wake('raid_ended');
        });
        this.unsubscribeBoss = this.onBossChanged?.(templateId => { if (this.active) this.spawnedBosses.add(Number(templateId)); });
        await this.preparations?.start();
        if (!this.active) return;
        for (const plan of this.preparations?.snapshot() || []) {
            this.lastFormedAt = Math.max(this.lastFormedAt, plan.startedAt);
            this.remember(plan.memberIds, plan.startedAt);
        }
        this.started = true;
        this.wake('start');
    }

    clockNow(timestamp) {
        return Number.isFinite(timestamp) ? timestamp : Math.max(this.lastPulseAt, this.now());
    }

    metaFor(state, timestamp, level = Number(state.level) || 0,
        classId = Number(state.classId ?? state.stats?.classId) || 0,
        hasCash = Supply.cash(state) > 0,
        gearSig = gearSigOf(state)) {
        const role = Policy.role(state);
        const ready = !!role && hasCash && Policy.candidateReady(state, timestamp);
        return { level, classId, role, ready, hasCash, gearSig };
    }

    armFailureState(status, timestamp) {
        const entries = [];
        for (const [id, state] of this.pool) {
            const meta = this.metaFor(state, timestamp);
            entries.push({
                id,
                level: meta.level,
                classId: meta.classId,
                role: String(meta.role || ''),
                ready: Boolean(meta.ready),
                hasCash: Boolean(meta.hasCash),
                gearSig: meta.gearSig,
                cooldownUntil: this.cooldowns.get(id) || 0
            });
        }
        this._native.armFailureState(String(status), timestamp, entries);
        this._hasFailureState = true;
    }

    wake(reason) {
        this._native.wake(String(reason), this.active);
        if (this.active) this._hasFailureState = false;
    }

    stop() {
        this.finishSearch('interrupted');
        this.preparations?.stop();
        this.searchEpoch++;
        this.active = false; this.started = false;
        this.unsubscribeLife?.(); this.unsubscribeParty?.(); this.unsubscribeBoss?.();
        this.pool.clear(); this.spawnedBosses.clear();
        this._native.stop();
        this._hasFailureState = false;
        this.coverage.clear(); this.searchCounters.pendingRosters = 0;
    }

    remember(ids, at) {
        for (const id of ids || []) this.cooldowns.set(Number(id), Math.max(this.cooldowns.get(Number(id)) || 0,
            at + this.config.opportunisticRaidMemberCooldownMs));
    }

    onPreparationReleased(ids, timestamp = this.clockNow()) {
        this.remember(ids, timestamp);
        if (this.started && !this.due) this.wake('raid_ended');
    }

    snapshot() { return { pool: this.pool.size, lastFormedAt: this.lastFormedAt,
        due: this.due, pacingAt: this.pacingAt, lastResult: this.lastResult,
        preparations: this.preparations?.snapshot() || [], search: this.searchCounters.snapshot() }; }

    room(spot, catalog, alive, admitted) {
        const band = Math.floor(spot.avgLevel / 10);
        const peers = catalog.filter(s => Math.floor(s.avgLevel / 10) === band);
        const claimed = new Set(admitted.map(p => Number(p.stats?.objective?.raidBossTemplateId || 0)));
        const free = peers.filter(s => alive.has(s.raidBossTemplateId) && !claimed.has(s.raidBossTemplateId));
        return free.length - 1 >= Math.ceil(peers.length * this.config.opportunisticRaidAliveFraction);
    }

    finishSearch(status, timestamp = this.clockNow()) {
        const step = this._native.finishSearchStep(String(status), Boolean(this.pendingSearch));
        if (step.recordCounters) {
            this.searchCounters.finish(status);
            if (Trace.on()) Trace.record({ kind: 'raid', phase: 'search', reason: step.traceReason, outcome: status });
        }
        if (step.needsArmFailure) this.armFailureState(status, timestamp);
        this.pendingSearch = null;
        this.searchCounters.pendingRosters = step.pendingRosters;
    }

    retireRoster(ids) {
        this.searchCounters.pendingRosters = this._native.retireRoster(Float64Array.from(ids, Number));
    }

    replaceDeferredRoster(oldIds, newIds) {
        this.searchCounters.pendingRosters = this._native.replaceDeferredRoster(
            Float64Array.from(oldIds, Number), Float64Array.from(newIds, Number)
        );
    }

    async hydrateIds(ids, search, current, scheduling) {
        const yieldNow = scheduling.yieldNow || SearchWork.yieldToLoop;
        const normalized = ids.map(Number);
        const missing = [];
        for (const id of normalized) {
            if (!search.hydrated.has(id) && !missing.includes(id)) missing.push(id);
        }
        const freshById = new Map();
        for (let offset = 0; offset < missing.length; offset += 16) {
            const batch = missing.slice(offset, offset + 16);
            await this.memory.ensureMany(batch);
            if (!current()) return null;
            const rows = await this.life.statesByIds(batch);
            if (!current()) return null;
            for (const id of batch) search.hydrated.add(id);
            for (const row of rows || []) if (row) freshById.set(Number(row.characterId), row);
            this.searchCounters.add('hydratedBots', batch.length);
            await yieldNow();
            if (!current()) return null;
        }
        const loaded = new Set(missing);
        return normalized.map(id => loaded.has(id) ? freshById.get(id) : this.life.cachedState(id));
    }

    buildChoices(roster, priority, catalog, alive, claimed, scores) {
        const levels = roster.map(s => Number(s.level));
        const key = `${priority ? 'priority:' : ''}${Math.min(...levels)}:${Math.max(...levels)}`;
        const unreachable = new Set(this._native.unreachableBossIds());
        const eligible = catalog.filter(s => alive.has(s.raidBossTemplateId) && !claimed.has(s.raidBossTemplateId)
            && !unreachable.has(s.raidBossTemplateId) && roster.every(m => Policy.recruitLevelAllowed(m, s.avgLevel, s)));
        if (eligible.length > 1) {
            for (const spot of eligible) {
                if (!scores.has(spot.raidBossTemplateId)) scores.set(spot.raidBossTemplateId, Priority.targetScore(spot));
            }
        }
        const ranked = this._native.rankAndRotateBossChoices(key, eligible.map((s, index) => ({
            index,
            templateId: Number(s.raidBossTemplateId),
            avgLevel: Number(s.avgLevel),
            score: eligible.length > 1 ? Number(scores.get(s.raidBossTemplateId)) : 0
        })));
        return { key, offset: ranked.offset, cursor: 0, choices: ranked.orderedIndices.map(i => eligible[i]) };
    }

    isTransientPveOnly(roster, timestamp) {
        let hasTransient = false;
        for (const s of roster) {
            if (!s || (this.cooldowns.get(Number(s.characterId)) || 0) > timestamp) return false;
            if (Policy.candidateReady(s, timestamp)) continue;
            if (Policy.transientPveBlocked(s, timestamp)) { hasTransient = true; continue; }
            return false;
        }
        return hasTransient;
    }

    async repairRoster(queue, originalRoster, timestamp, search, current, scheduling, allOriginalReady, hydrateConstrained = false) {
        const assessSocial = this.memory.assess.bind(this.memory);
        const director = this;
        const remainingSocial = () => Math.max(0, LIMITS.socialChecks - (director.searchCounters.last?.socialChecks || 0));
        const hydrateBudget = Math.max(0, LIMITS.hydratedBots - search.hydrated.size);
        const basePrep = this._addon.coldResHrFilterRepairSurvivingBase(
            originalRoster.map(s => {
                if (!s) return { id: 0, level: 0, role: '', ready: false, cooldownActive: true, hasAggression: false, hydrated: false };
                const id = Number(s.characterId);
                const role = String(Policy.role(s) || '');
                return {
                    id,
                    level: Number(s.level),
                    role,
                    ready: (this.cooldowns.get(id) || 0) <= timestamp && Policy.candidateReady(s, timestamp),
                    cooldownActive: (this.cooldowns.get(id) || 0) > timestamp,
                    hasAggression: role === 'tank' ? Boolean(Policy.hasAggression(s)) : false,
                    hydrated: search.hydrated.has(id)
                };
            }),
            hydrateBudget,
            Boolean(hydrateConstrained)
        );
        if (basePrep.empty) {
            return { roster: null, transientOnly: !hydrateConstrained && this.isTransientPveOnly(originalRoster, timestamp),
                alreadyRejected: hydrateConstrained };
        }
        const base = basePrep.baseIndices.map(i => originalRoster[i]);
        let { minLevel, maxLevel } = basePrep;
        let kept = base;
        if (queue.validated) {
            const keptResult = await SearchWork.run((function* () {
                const accepted = [];
                for (const s of base) {
                    let agrees = true;
                    for (const peer of accepted) {
                        if (remainingSocial() <= 0) return { budgetExhausted: true, kept: accepted };
                        director.searchCounters.add('socialChecks');
                        agrees = Policy.compatible(s, peer, assessSocial, timestamp);
                        yield;
                        if (!agrees) break;
                    }
                    if (agrees) accepted.push(s);
                }
                return { budgetExhausted: false, kept: accepted };
            })(), scheduling);
            if (!keptResult || !current()) return null;
            if (keptResult.budgetExhausted) {
                return { roster: null, transientOnly: false, alreadyRejected: true };
            }
            kept = keptResult.kept;
            if (!kept.length || (allOriginalReady && kept.length < 2)) {
                return { roster: null, transientOnly: false, alreadyRejected: false,
                    rejection: allOriginalReady ? 'raid_social_conflict' : 'raid_members_changed' };
            }
            minLevel = Math.min(...kept.map(s => Number(s.level)));
            maxLevel = Math.max(...kept.map(s => Number(s.level)));
        }
        const keptIds = new Set(kept.map(s => Number(s.characterId)));
        const need = {
            tank: 1 - kept.filter(s => Policy.role(s) === 'tank').length,
            healer: 2 - kept.filter(s => Policy.role(s) === 'healer').length,
            damage: 6 - kept.filter(s => Policy.role(s) === 'damage').length
        };
        const totalNeeded = need.tank + need.healer + need.damage;
        if (!totalNeeded) {
            return { roster: null, transientOnly: false, alreadyRejected: hydrateConstrained };
        }
        const unhydratedKept = kept.filter(s => !search.hydrated.has(Number(s.characterId))).length;
        if (unhydratedKept > hydrateBudget) {
            return { roster: null, transientOnly: false, alreadyRejected: hydrateConstrained };
        }
        const minSocialNeeded = queue.validated
            ? totalNeeded * (9 - totalNeeded) + (totalNeeded * (totalNeeded - 1)) / 2
            : 36;
        if (remainingSocial() < minSocialNeeded) {
            return { roster: null, transientOnly: false, alreadyRejected: true };
        }
        const replHydrateBudget = hydrateBudget - unhydratedKept;
        const otherQueueTanks = new Set();
        const excludeKeys = new Set(search.assessed);
        for (const q of search.queues) {
            if (q !== queue && (!q.choices || q.cursor < q.choices.length) && q.ids.length) {
                if (need.tank > 0) otherQueueTanks.add(Number(q.ids[0]));
                excludeKeys.add([...q.ids].map(Number).sort((a, b) => a - b).join(':'));
            }
        }
        const lowBound = maxLevel - 7, highBound = minLevel + 7;
        const poolIds = [...this.pool.keys()];
        const shortlistCaps = { tank: 12, healer: 16, damage: 24 };
        const sortRole = (list, r, scores) => director._addon.coldResHrSortRepairRoleCandidates(
            list.map((s, index) => {
                const cid = Number(s.characterId);
                return { index, id: cid, hydrated: search.hydrated.has(cid),
                    inOtherQueueTank: otherQueueTanks.has(cid), score: Number(scores.get(cid)) };
            }),
            r === 'tank',
            replHydrateBudget < totalNeeded
        ).map(i => list[i]);
        const candidates = await SearchWork.run((function* () {
            const raw = { tank: [], healer: [], damage: [] };
            for (const poolId of poolIds) {
                const numId = Number(poolId);
                if (!keptIds.has(numId) && (director.cooldowns.get(numId) || 0) <= timestamp
                    && (replHydrateBudget > 0 || search.hydrated.has(numId))) {
                    const s = director.life.cachedState(numId);
                    if (s && Policy.candidateReady(s, timestamp)) {
                        const lvl = Number(s.level);
                        if (lvl >= lowBound && lvl <= highBound) {
                            const r = Policy.role(s);
                            if (r && need[r] > 0 && (r !== 'tank' || Policy.hasAggression(s))) {
                                raw[r].push(s);
                            }
                        }
                    }
                }
                yield;
            }
            if (raw.tank.length < need.tank || raw.healer.length < need.healer || raw.damage.length < need.damage) {
                return null;
            }
            const shortlisted = { tank: [], healer: [], damage: [] };
            for (const r of ['tank', 'healer', 'damage']) {
                if (!need[r]) continue;
                const powerScores = new Map();
                for (const s of raw[r]) {
                    powerScores.set(Number(s.characterId), Policy.candidatePower(s));
                    yield;
                }
                const rankedRaw = sortRole(raw[r], r, powerScores);
                yield;
                const capped = r === 'healer'
                    ? Policy.shortlistHealers(rankedRaw, kept, shortlistCaps.healer)
                    : rankedRaw.slice(0, shortlistCaps[r]);
                let filtered = [];
                const targetCount = need[r] + (r === 'healer' ? 4 : 3);
                for (const s of capped) {
                    const candId = Number(s.characterId);
                    let blocked = false;
                    if (search.hydrated.has(candId)) {
                        for (const peer of kept) {
                            if (remainingSocial() <= minSocialNeeded) break;
                            director.searchCounters.add('socialChecks');
                            if (knownIncompatible(s, peer, assessSocial, timestamp)) { blocked = true; break; }
                            yield;
                        }
                    }
                    if (!blocked) filtered.push(s);
                    yield;
                    if (filtered.length >= targetCount && !queue.priority) break;
                }
                if (filtered.length < need[r]) return null;
                if (queue.priority) {
                    const prioScores = new Map();
                    for (const s of filtered) {
                        prioScores.set(Number(s.characterId), Priority.facts(s, r, timestamp).score);
                        yield;
                    }
                    filtered = sortRole(filtered, r, prioScores);
                    yield;
                }
                shortlisted[r] = filtered;
            }
            return shortlisted;
        })(), scheduling);
        if (!current()) return null;
        if (!candidates) {
            return { roster: null, transientOnly: !hydrateConstrained && this.isTransientPveOnly(originalRoster, timestamp),
                alreadyRejected: hydrateConstrained };
        }
        let assembled = Policy.selectReplacements(kept, candidates, { excludeKeys });
        if (assembled) {
            const unhydratedCount = assembled.filter(s => !search.hydrated.has(Number(s.characterId))).length;
            if (unhydratedCount > hydrateBudget) {
                const hydratedOnly = {
                    tank: candidates.tank.filter(s => search.hydrated.has(Number(s.characterId))),
                    healer: candidates.healer.filter(s => search.hydrated.has(Number(s.characterId))),
                    damage: candidates.damage.filter(s => search.hydrated.has(Number(s.characterId)))
                };
                assembled = Policy.selectReplacements(kept, hydratedOnly, { excludeKeys });
            }
        }
        if (!assembled) {
            return { roster: null, transientOnly: !hydrateConstrained && this.isTransientPveOnly(originalRoster, timestamp),
                alreadyRejected: hydrateConstrained };
        }
        if (remainingSocial() < minSocialNeeded) {
            return { roster: null, transientOnly: false, alreadyRejected: true };
        }
        const assembledIds = assembled.map(s => Number(s.characterId));
        const hydrated = await this.hydrateIds(assembledIds, search, current, scheduling);
        if (!hydrated || !current()) return null;
        if (!queue.validated) {
            const accepted = await SearchWork.run(Policy.proposalSteps([hydrated], hydrated,
                assessSocial, timestamp, this.searchCounters), scheduling);
            if (!accepted || !current()) return null;
            if (!accepted.length) {
                return { roster: null, transientOnly: false, alreadyRejected: true };
            }
            if (accepted[0].some(s => (this.cooldowns.get(Number(s.characterId)) || 0) > timestamp)) {
                return { roster: null, transientOnly: false, alreadyRejected: false, rejection: 'raid_members_changed' };
            }
            return { roster: accepted[0], transientOnly: false, alreadyRejected: false };
        }
        const stillReady = hydrated.every(s => s && (this.cooldowns.get(Number(s.characterId)) || 0) <= timestamp
            && Policy.candidateReady(s, timestamp)) && Policy.composition(hydrated).ready;
        if (!stillReady) {
            return { roster: null, transientOnly: false, alreadyRejected: false, rejection: 'raid_members_changed' };
        }
        const compatible = await SearchWork.run((function* () {
            for (let i = 0; i < hydrated.length; i++) {
                const idI = Number(hydrated[i].characterId);
                for (let j = i + 1; j < hydrated.length; j++) {
                    const idJ = Number(hydrated[j].characterId);
                    if (keptIds.has(idI) && keptIds.has(idJ)) continue;
                    if (remainingSocial() <= 0) return 'budget';
                    director.searchCounters.add('socialChecks');
                    if (!Policy.compatible(hydrated[i], hydrated[j], assessSocial, timestamp)) return false;
                    yield;
                }
            }
            return true;
        })(), scheduling);
        if (compatible === null || !current()) return null;
        if (compatible === 'budget') {
            return { roster: null, transientOnly: false, alreadyRejected: true };
        }
        if (!compatible) {
            return { roster: null, transientOnly: false, alreadyRejected: false, rejection: 'raid_social_conflict' };
        }
        return { roster: hydrated, transientOnly: false, alreadyRejected: false };
    }

    async discover(timestamp, scheduling) {
        const current = scheduling.current;
        const drainOnly = this.draining;
        this.searchCounters.begin(timestamp, this.due);
        const shortlist = await SearchWork.run(Policy.candidateSteps([...this.pool.values()],
            this.cooldowns, this.tankCursor, timestamp, this.coverage, this.deferredRosters, drainOnly), scheduling);
        if (!shortlist || !current()) return;
        this.tankCursor = shortlist.tankCursor;
        for (const [reason, count] of Object.entries(shortlist.rejected))
            for (let i = 0; i < count; i++) this.searchCounters.reject('assembly', reason);
        for (const roster of shortlist.proposals) this.searchCounters.roster(roster);
        const endCheck = this._native.observeDiscoveryShortlist(drainOnly, Boolean(shortlist.proposals.length), shortlist.candidates.length);
        this.searchCounters.pendingRosters = endCheck.pendingRosters;
        if (endCheck.action === 'complete_mid_wake') {
            this.searchCounters.finish('complete');
            if (Trace.on()) Trace.record({ kind: 'raid', phase: 'search', reason: String(this.due || ''), outcome: 'complete' });
            this.pendingSearch = null;
            return;
        }
        if (endCheck.action === 'complete') { this.finishSearch('complete', timestamp); return; }
        if (endCheck.action === 'no_candidates') {
            this.searchCounters.reject('assembly', 'raid_candidates_small');
            this.lastResult = { reason: 'raid_candidates_small', count: shortlist.candidates.length };
            this.finishSearch('no_candidates', timestamp); return;
        }
        if (endCheck.action === 'no_roster') {
            this.lastResult = { reason: 'raid_compatible_roster_missing' };
            this.finishSearch('no_roster', timestamp); return;
        }
        const proposalsIds = shortlist.proposals.map(r => r.map(s => Number(s.characterId)));
        const prioIds = shortlist.priorityKey ? Float64Array.from(shortlist.priorityKey.split(':'), Number) : undefined;
        const ordered = this._native.orderDiscoveryQueues(proposalsIds, prioIds);
        this.searchCounters.pendingRosters = proposalsIds.length;
        const queues = ordered.map(q => ({
            ids: q.ids, priority: q.priority,
            validated: false, deferredOnce: false, key: null, offset: 0, cursor: 0, choices: null
        }));
        this.pendingSearch = { queues, cursor: 0, remaining: LIMITS.forecasts,
            assessed: new Set(), hydrated: new Set(), scores: new Map(), proposedCount: 0 };
    }

    async forecastOne(timestamp, admitted, current) {
        const search = this.pendingSearch, catalog = this.catalog.all(), alive = this.catalog.liveTemplateIds();
        const claimed = new Set(admitted.map(p => Number(p.stats?.objective?.raidBossTemplateId || 0)));
        const scheduling = { ...this.searchScheduling, current };
        const assessSocial = this.memory.assess.bind(this.memory);
        const totalQueues = search.queues.length;
        const isActiveQueue = q => !q.choices || q.cursor < q.choices.length;
        const retireQueue = q => {
            q.choices = [];
            q.cursor = 0;
            this.retireRoster(q.ids);
        };
        for (let tried = 0; tried < totalQueues; tried++) {
            const queue = search.queues[search.cursor++ % totalQueues];
            if (!isActiveQueue(queue)) continue;
            let roster = queue.ids.map(id => this.life.cachedState(id));
            this.searchCounters.add('revalidatedBots', roster.length);
            const allReady = roster.every(s => s && (this.cooldowns.get(Number(s.characterId)) || 0) <= timestamp
                && Policy.candidateReady(s, timestamp));
            let readyForTargets = false, hydrateConstrained = false, repairAllReady = allReady;
            if (!queue.validated && allReady) {
                const unhydratedCount = queue.ids.filter(id => !search.hydrated.has(id)).length;
                if (search.hydrated.size + unhydratedCount > LIMITS.hydratedBots) {
                    hydrateConstrained = true;
                } else if ((this.searchCounters.last?.socialChecks || 0) + 36 > LIMITS.socialChecks) {
                    retireQueue(queue);
                    continue;
                } else {
                    const hydrated = await this.hydrateIds(queue.ids, search, current, scheduling);
                    if (!hydrated || !current()) return;
                    const postHydrateReady = hydrated.every(s => s && (this.cooldowns.get(Number(s.characterId)) || 0) <= timestamp
                        && Policy.candidateReady(s, timestamp));
                    if (!postHydrateReady) {
                        roster = hydrated;
                        repairAllReady = false;
                    } else {
                        const accepted = await SearchWork.run(Policy.proposalSteps([hydrated], hydrated,
                            assessSocial, timestamp, this.searchCounters), scheduling);
                        if (!accepted || !current()) return;
                        if (accepted.length) {
                            if (accepted[0].some(s => (this.cooldowns.get(Number(s.characterId)) || 0) > timestamp)) {
                                this.searchCounters.reject('assembly', 'raid_members_changed');
                                retireQueue(queue);
                                continue;
                            }
                            roster = accepted[0];
                            queue.validated = true;
                            search.proposedCount++;
                            this.searchCounters.add('rostersProposed');
                            readyForTargets = true;
                        } else {
                            retireQueue(queue);
                            continue;
                        }
                    }
                }
            } else if (queue.validated && allReady && Policy.composition(roster).ready
                && roster.every((s, i) => roster.slice(i + 1).every(peer => Policy.compatible(s, peer, assessSocial, timestamp)))) {
                readyForTargets = true;
            }
            if (!readyForTargets) {
                const repaired = await this.repairRoster(queue, roster, timestamp, search, current, scheduling, repairAllReady, hydrateConstrained);
                if (!repaired || !current()) return;
                if (repaired.roster) {
                    roster = repaired.roster;
                    const nextIds = roster.map(s => Number(s.characterId));
                    this.replaceDeferredRoster(queue.ids, nextIds);
                    queue.ids = nextIds;
                    queue.choices = null;
                    queue.cursor = 0;
                    queue.deferredOnce = false;
                    if (!queue.validated) {
                        queue.validated = true;
                        search.proposedCount++;
                        this.searchCounters.add('rostersProposed');
                    }
                } else if (repaired.transientOnly && !queue.deferredOnce
                    && search.queues.some(q => q !== queue && isActiveQueue(q))) {
                    queue.deferredOnce = true;
                    continue;
                } else {
                    if (!repaired.alreadyRejected) this.searchCounters.reject('assembly', repaired.rejection || 'raid_members_changed');
                    retireQueue(queue);
                    continue;
                }
            }
            if (!queue.choices) {
                const built = this.buildChoices(roster, queue.priority, catalog, alive, claimed, search.scores);
                queue.key = built.key;
                queue.offset = built.offset;
                queue.cursor = 0;
                queue.choices = built.choices;
                if (!queue.choices.length) {
                    this.searchCounters.reject('target', 'raid_no_eligible_boss');
                    this.retireRoster(queue.ids);
                    continue;
                }
            }
            const startCursor = queue.cursor, targets = [];
            let inspected = startCursor;
            while (inspected < queue.choices.length && targets.length < LIMITS.targetCandidates) {
                const next = queue.choices[inspected++];
                if (inspected % 8 === 0) {
                    await (this.searchScheduling?.yieldNow || SearchWork.yieldToLoop)();
                    if (!current()) return;
                }
                if (!alive.has(next.raidBossTemplateId) || claimed.has(next.raidBossTemplateId)
                    || !roster.every(m => Policy.recruitLevelAllowed(m, next.avgLevel, next))) continue;
                if (!this.room(next, catalog, alive, admitted)) { this.searchCounters.reject('target', 'raid_alive_reserve'); continue; }
                if (!this.bossFree(next)) { this.searchCounters.reject('target', 'raid_boss_busy'); continue; }
                targets.push(next);
            }
            if (!targets.length) { queue.cursor = inspected; this.retireRoster(queue.ids); continue; }
            const admissionNow = Math.max(timestamp, this.now());
            const pressure = this.forecastPressure?.(admissionNow) || { ready: true, lagMs: 0, utilization: 0, pendingGoals: 0 };
            this.searchCounters.pacing.pressure = { ...pressure };
            const allowed = this._native.forecastAdmission(
                admissionNow, Boolean(this.canWork()), Boolean(pressure.ready),
                Number(pressure.lagMs), Number(pressure.utilization), !pressure.pendingGoals
            );
            if (!allowed) {
                this.searchCounters.pacing.loadDeferrals++;
                this.lastResult = { reason: 'raid_worker_busy' };
                search.cursor--; return;
            }
            if (!current()) { search.cursor--; return; }
            const key = [...queue.ids].sort((a, b) => a - b).join(':');
            if (!search.assessed.has(key)) { search.assessed.add(key); this.searchCounters.add('rostersAssessed'); }
            let spot = targets[0];
            const assessment = await this.assess(roster, spot, timestamp, { fundSupplies: true, targets });
            if (!current()) return;
            const selected = assessment.targetSelection;
            if (selected?.fullForecast) spot = targets.find(s => s.raidBossTemplateId === selected.bossId);
            if (!spot) { this.finishSearch('invalid_target_selection', timestamp); return; }
            const spotIdx = queue.choices.indexOf(spot);
            const outcome = this._addon.coldResHrClassifyForecastOutcome(
                Boolean(assessment.ready),
                String(assessment.reason || ''),
                Array.isArray(assessment.reasons) ? assessment.reasons.map(String) : [],
                selected ? Boolean(selected.fullForecast) : undefined,
                inspected,
                queue.choices.length,
                startCursor,
                spotIdx >= 0 ? spotIdx : undefined
            );
            if (outcome.swapIndex != null) {
                const idx = outcome.swapIndex;
                [queue.choices[startCursor], queue.choices[idx]] = [queue.choices[idx], queue.choices[startCursor]];
            }
            queue.cursor = outcome.queueCursor;
            this.searchCounters.forecast(assessment, selected?.bossId ?? spot.raidBossTemplateId);
            const budgetOut = this._native.consumeForecastBudget(
                Number(assessment.workMs), Number(pressure.utilization), Number(pressure.lagMs), Math.max(timestamp, this.now())
            );
            this.searchCounters.cpuBudget.availableMs = budgetOut.availableMs;
            this.searchCounters.cpuBudget.debtMs = budgetOut.debtMs;
            this.searchCounters.pacing.nextForecastAt = budgetOut.nextForecastAt;
            queue.deferredOnce = false;
            this.retireRoster(queue.ids);
            this._native.updateBossCursor(queue.key, queue.offset, queue.cursor, queue.choices.length);
            this.lastResult = { ...assessment, bossId: selected?.bossId ?? spot.raidBossTemplateId,
                members: roster.map(s => ({ id: s.characterId, name: s.name, level: s.level })) };
            search.remaining--;
            if (assessment.ready && this.canWork() && this.bossFree(spot)) {
                const objective = { status: 'open', priority: 'required', reason: 'opportunistic_raid', sourceKind: 'raid',
                    opportunisticRaid: true, raidBoss: true, raidBossTemplateId: spot.raidBossTemplateId,
                    npcId: spot.raidBossTemplateId, sourceLevel: spot.avgLevel, spotId: spot.id,
                    minPartySize: 9, maxPartySize: 9, requestedAt: timestamp,
                    expiresAt: timestamp + this.config.opportunisticRaidExpeditionMs, assessment };
                const needsSupplies = assessment.supplies?.some(s => s.missing > 0);
                const party = needsSupplies ? await this.preparations?.reserve(roster, objective, timestamp)
                    : await this.form(roster, objective);
                if (!current()) return;
                if (Trace.on()) Trace.record({ kind: 'raid', bot: Number(roster[0]?.characterId), phase: 'forming',
                    outcome: !party ? 'refused' : needsSupplies ? 'preparing' : 'formed',
                    party: party?.partyId ? String(party.partyId) : undefined, npcId: Number(spot.raidBossTemplateId), members: roster.length });
                if (party) {
                    if (needsSupplies) this.searchCounters.add('preparationsStarted');
                    this.lastFormedAt = Math.max(timestamp, Number(party.startedAt || 0));
                    this.remember(party.memberIds, this.lastFormedAt);
                    this.lastResult = { ...this.lastResult, ...(needsSupplies
                        ? { reason: 'raid_preparing_supplies', preparationId: party.id } : { formedPartyId: party.partyId }) };
                    this.finishSearch(needsSupplies ? 'preparing' : 'formed', timestamp); return;
                }
                this.searchCounters.reject('admission', needsSupplies ? 'raid_preparation_refused' : 'raid_formation_refused');
            }
            if (budgetOut.cpuExhausted) this.finishSearch('forecast_cpu_budget', timestamp);
            else if (!search.remaining) this.finishSearch('forecast_budget', timestamp);
            else this.searchCounters.finish('waiting_pace');
            return;
        }
        for (const q of search.queues) {
            if (q.deferredOnce && isActiveQueue(q)) {
                this.searchCounters.reject('assembly', 'raid_members_changed');
                retireQueue(q);
            }
        }
        if (!search.proposedCount) {
            this.lastResult = { reason: 'raid_compatible_roster_missing' };
            this.finishSearch('no_roster', timestamp);
            return;
        }
        this.finishSearch('complete', timestamp);
    }

    async pulse(timestamp = Date.now()) {
        if (!this.active || this.running) return;
        this.running = true;
        this.lastPulseAt = timestamp;
        const epoch = this.searchEpoch, current = () => this.active && this.searchEpoch === epoch;
        try {
            await this.maintain(timestamp);
            if (!current()) return;
            for (const id of this.spawnedBosses) {
                this.spawnedBosses.delete(id);
                if (this.bossAlive?.(id)) {
                    this._native.onBossSpawned(id, this.active);
                    if (this.active) this._hasFailureState = false;
                }
            }
            const preCheck = this._native.prePulseCheck(timestamp, this.active, this.config.opportunisticRaidIntervalMs, 0, 0x7fffffff);
            if (this._hasFailureState && this.poolAtFailure === null) this._hasFailureState = false;
            if (!preCheck) return;
            const admitted = [...this.parties.admitted(), ...(this.preparations?.admitted() || [])];
            if (admitted.filter(p => Policy.isObjective(p.stats?.objective)).length >= this.config.opportunisticRaidMaxParties) {
                this.due = null; return;
            }
            const pressure = this.forecastPressure?.(timestamp) || { ready: true, lagMs: 0, utilization: 0, pendingGoals: 0 };
            this.searchCounters.pacing.pressure = { ...pressure };
            const gate = this._native.pulseAdmitAndBudget(
                timestamp, Boolean(this.pendingSearch), Boolean(this.canWork()), Boolean(pressure.ready),
                Number(pressure.lagMs), Number(pressure.utilization), !pressure.pendingGoals
            );
            this.searchCounters.cpuBudget.availableMs = gate.availableMs;
            this.searchCounters.cpuBudget.debtMs = gate.debtMs;
            if (!gate.proceed) {
                if (gate.loadDeferral) this.searchCounters.pacing.loadDeferrals++;
                if (gate.deferredSearch) this.searchCounters.cpuBudget.deferredSearches++;
                this.lastResult = { reason: gate.reason };
                return;
            }
            if (!this.pendingSearch) {
                await this.discover(timestamp, { ...this.searchScheduling, current });
                if (!current() || !this.pendingSearch) return;
            }
            await this.forecastOne(timestamp, admitted, current);
        } finally {
            this.searchCounters.pacing.nextForecastAt = this.nextForecastAt;
            this.running = false;
        }
    }

    observeProgress(party, boss, sessions, timestamp) {
        const minions = [];
        for (const npc of this.raidEntities?.(boss) || []) {
            if (npc === boss) continue;
            minions.push({ id: Number(npc.fetchId()), hp: Number(npc.fetchHp()), maxHp: Number(npc.fetchMaxHp()) });
        }
        const landedAts = [];
        let anyPrepared = false;
        for (const session of sessions) {
            if (session.raidPreparationComplete) anyPrepared = true;
            const outcome = session.lastSupportOutcome;
            if (outcome?.outcome === 'landed') landedAts.push(Number(outcome.at));
        }
        return this._native.observeProgress(
            String(party.partyId), Number(party.stats?.hotLifecycle?.startedAt) || timestamp,
            Number(boss.fetchHp()), minions, Float64Array.from(landedAts), anyPrepared, timestamp
        );
    }

    async maintain(timestamp) {
        timestamp ??= Date.now();
        if (!this.active || this.maintaining) return;
        this.maintaining = true;
        try {
            if (this.preparations && this.canWork()) await this.preparations.maintain(timestamp);
            const parties = this.parties.admitted().filter(p => Policy.isObjective(p.stats?.objective));
            this._native.prunePartyTracking(parties.map(p => String(p.partyId)));
            for (const party of parties) {
                const objective = party.stats.objective;
                if (party.status === 'active') {
                    if (!this.canWork()) continue;
                    const states = await this.life.statesByIds(party.memberIds);
                    if (objective.expiresAt <= timestamp || states.length !== 9
                        || states.some(s => !Policy.levelAllowed(s, objective.sourceLevel, objective))) {
                        await this.dissolve(party, 'raid_unavailable'); continue;
                    }
                    const spot = this.catalog.findById(objective.spotId);
                    if (!this.assembly.ready(party, states, spot)) continue;
                    await this.memory.ensureMany(party.memberIds);
                    const social = states.every((s, i) => states.slice(i + 1).every(peer =>
                        Policy.compatible(s, peer, this.memory.assess.bind(this.memory), timestamp)));
                    const check = await this.assess(states, spot, timestamp);
                    if (!check.ready && /^(party_goal_|worker_|raid_assessment_unavailable)/.test(check.reason || '')) continue;
                    if (!social || !check.ready || !this.bossFree(spot, party.partyId, party.memberIds)) {
                        await this.dissolve(party, 'raid_unavailable'); continue;
                    }
                    const latest = this.parties.find(party.partyId);
                    if (!latest || latest.status !== 'active' || !this.active) continue;
                    await this.parties.createOrUpdate({ ...latest, stats: { ...latest.stats,
                        objective: { ...latest.stats.objective, assessment: check } } });
                    const activated = await this.hot.activate(party.partyId, 'opportunistic_raid', { raidFanout: false });
                    this.lastResult = { reason: activated.ok ? 'raid_combat_activated' : activated.reason,
                        detail: activated.detail, partyId: party.partyId, bossId: objective.raidBossTemplateId };
                    if (activated.ok) this._native.clearPlacementFailure(String(party.partyId));
                    else if (activated.reason === 'party_no_safe_placement') {
                        const fail = this._native.recordPlacementFailure(String(party.partyId), Number(objective.raidBossTemplateId));
                        if (fail.unreachable) {
                            this.lastResult.reason = 'raid_boss_unreachable';
                            await this.dissolve(party, 'raid_boss_unreachable');
                        }
                    }
                    continue;
                }
                const sessions = this.sessions().filter(s => s.hotBackgroundPartyId === party.partyId);
                const boss = this.bossFor(objective.raidBossTemplateId);
                const defeated = this.defeated(objective.raidBossTemplateId);
                if (!boss || boss.isDead?.()) {
                    if (!defeated || defeated.updatedAt < party.startedAt) {
                        if (sessions[0]) await this.hot.abandonRaid(sessions[0], 'raid_unavailable', timestamp);
                        continue;
                    }
                    if (sessions.some(s => invoke('GameServer/Bot/AI/PartyCompanionService').collectingGroundLoot(s))) continue;
                    if (this.canFinish?.(sessions) === false) continue;
                    sessions.forEach(s => this.ai.stop(s));
                    const result = await this.hot.cooldown(party.partyId, 'raid_defeated', { ignoreVisibility: true, raidFanout: false });
                    if (result.ok) await this.dissolve(this.parties.find(party.partyId) || party, 'raid_defeated');
                    continue;
                }
                if (party.stats?.raidEncounter?.status === 'failed') continue;
                const progress = this.observeProgress(party, boss, sessions, timestamp);
                const stalled = timestamp - progress.progressAt > 8 * 60000;
                if (stalled || objective.expiresAt <= timestamp
                    || sessions.some(s => !Policy.levelAllowed({ level: s.actor.fetchLevel() }, objective.sourceLevel, objective)
                        || Number(s.actor.fetchKarma?.()) > 0 || Number(s.actor.fetchPk?.()) > 0)) {
                    if (sessions[0]) await this.hot.abandonRaid(sessions[0], stalled ? 'raid_no_progress' : 'raid_admission_expired', timestamp);
                    continue;
                }
                for (const session of sessions) {
                    session.populationHotAt = timestamp;
                    this.lod.promote(session, 'opportunistic_raid', timestamp);
                }
            }
        } finally { this.maintaining = false; }
    }
}

module.exports = { OpportunisticRaidDirector };
