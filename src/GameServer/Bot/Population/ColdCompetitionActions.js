'use strict';
const DiagnosticConfig = require('./PopulationConfig');
const { EVENT_TTL_MS: TTL_MS } = require('./SpotContest');

const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botCompetitionSelectCandidates',
    'botCompetitionValidateApply',
    'botCompetitionRouteAction',
    'botCompetitionLoopGate',
    'botCompetitionMode',
    'botCompetitionClassifyOutcome',
    'NativeCompetitionSpotCache'
]);
const addon = loadNative();

const WAIT_MS = 15000;
const count = (map, key) => { if (!DiagnosticConfig.developerDiagnostics) return; map[key] = (map[key] || 0) + 1; };

class ColdCompetitionActions {
    constructor({ life, owner, memory, parties, personaFor = () => ({ traits: {} }), onState = () => {}, canRun = () => true, participantAllowed = () => true,
        conflictsEnabled = () => false, pvpEnabled = () => false, incrementalPvp = false, onEncounter = () => {}, contestContextAllowed = () => false, now = Date.now, budgetNow = () => performance.now(),
        releaseForecasts = () => {} }) {
        Object.assign(this, { life, owner, memory, parties, personaFor, onState, canRun, participantAllowed, conflictsEnabled, pvpEnabled, contestContextAllowed, now });
        Object.assign(this, { incrementalPvp, onEncounter, budgetNow, releaseForecasts });
        this.stopping = false;
        this.running = null;
        this.lastScanAt = 0;
        this._spotCache = new addon.NativeCompetitionSpotCache();
        this.report = { mode: 'cooperation', applied: 0, rejected: 0, contests: 0, revenges: 0, clanWars: 0, deescalated: 0, pvpFights: 0, pvpDeaths: 0, pkKills: 0, budgetSkipped: 0, recent: [] };
        Object.assign(this.report, { attempted: 0, decisionRefreshes: 0, decisionRecomputes: 0, rejectedReasons: {}, rejectionExamples: [], skippedActions: {}, pvpRejected: {}, pvpSuppressed: {}, pvpCompleted: 0, pvpOutcomes: {}, pvpExtensions: 0, pvpExtendedMs: 0 });
    }
    submit(forecast, options = {}) {
        if (this.stopping || this.running || !forecast || (!options.framed && forecast.at <= this.lastScanAt) || !this.canRun()) return false;
        const releaseForecasts = options.releaseForecasts || this.releaseForecasts;
        const raw = forecast.events || forecast.recent || [];
        const sel = addon.botCompetitionSelectCandidates(
            raw.map(e => ({ at: Number(e.at), action: String(e.action || ''), pvpIntent: Boolean(e.pvpIntent) })),
            Number(forecast.at), Number(this.lastScanAt), Boolean(options.framed),
            Boolean(this.conflictsEnabled()), Boolean(this.pvpEnabled())
        );
        this.lastScanAt = sel.nextLastScanAt;
        const candidates = sel.selectedIndices.map(i => raw[i]);
        this.running = (async () => {
            const started = this.budgetNow();
            const slots = { attempted: 0, applied: 0 };
            const skipped = [];
            let open = true;
            for (const event of candidates) {
                if (!open || slots.applied >= 4 || slots.attempted >= 8) { skipped.push(event); continue; }
                open = addon.botCompetitionLoopGate(slots.applied, slots.attempted, this.stopping, !this.stopping && Boolean(this.canRun()), this.budgetNow() - started);
                if (!open) { skipped.push(event); continue; }
                slots.attempted++; DiagnosticConfig.developerDiagnostics && (this.report.attempted++);
                let result;
                try { result = await this.apply(event); }
                catch (error) { result = { ok: false, reason: 'action_error', error: error.message }; }
                if (result.ok) slots.applied++;
                const tags = addon.botCompetitionClassifyOutcome(
                    Boolean(result.ok), Boolean(result.deescalated), Boolean(result.pvp), Boolean(result.encounter),
                    String(event.action || ''), Boolean(event.pvpIntent), String(result.reason || ''),
                    String(result.detail || ''), String(result.pvpReason || ''), String(result.outcome || '')
                );
                if (DiagnosticConfig.developerDiagnostics) this.report[result.ok ? 'applied' : 'rejected']++;
                if (tags.rejectedReasonKey !== undefined) count(this.report.rejectedReasons, tags.rejectedReasonKey);
                if (DiagnosticConfig.developerDiagnostics && !result.ok && result.detail) {
                    this.report.rejectionExamples = [...this.report.rejectionExamples.filter(e => e.detail !== result.detail), {
                        at: this.now(), key: event.key, action: event.action, pvpIntent: Boolean(event.pvpIntent),
                        spotId: event.spotId, reason: result.reason, detail: result.detail, ...result.rejectionContext
                    }].slice(-16);
                }
                if (tags.pvpRejectedKey !== undefined) count(this.report.pvpRejected, tags.pvpRejectedKey);
                if (tags.pvpSuppressedKey !== undefined) count(this.report.pvpSuppressed, tags.pvpSuppressedKey);
                if (DiagnosticConfig.developerDiagnostics && tags.kindCounter !== undefined) this.report[tags.kindCounter]++;
                if (DiagnosticConfig.developerDiagnostics && result.ok && result.pvp) {
                    this.report.pvpFights++;
                    const kills = result.combat.fighters.flatMap(f => f.kills);
                    this.report.pvpDeaths += kills.length;
                    this.report.pkKills += kills.filter(k => k.outcome === 'pk').length;
                    if (tags.pvpCompleted) { this.report.pvpCompleted++; count(this.report.pvpOutcomes, tags.pvpOutcomeKey); }
                }
                if (DiagnosticConfig.developerDiagnostics && result.ok && event.spotId) {
                    this._spotCache.record(String(event.spotId), this.now(), tags.recordSpotContest, Boolean(result.pvp));
                }
                if (DiagnosticConfig.developerDiagnostics) this.report.recent = [...this.report.recent, { key: event.key, at: this.now(), actorId: event.actor.id,
                    peerId: event.peer.id, spotId: event.spotId, action: event.action, ...result }].slice(-12);
            }
            DiagnosticConfig.developerDiagnostics && (this.report.budgetSkipped += skipped.length);
            for (const event of skipped) count(this.report.skippedActions, event.pvpIntent ? 'pvp' : event.action);
            if (skipped.length) releaseForecasts(skipped);
        })().finally(() => { this.running = null; });
        return true;
    }
    async apply(event) {
        const now = this.now();
        const check = addon.botCompetitionValidateApply(
            Boolean(event.key), Number(event.at), now, Number(event.actor?.id), Number(event.peer?.id),
            String(event.action || ''), Number(event.pressure)
        );
        if (!check.valid) return { ok: false, reason: 'invalid_or_expired' };
        if (check.needsRefresh) {
            const current = require('./ColdConflictDecision').refresh(event, this, now);
            if (current.recomputed) DiagnosticConfig.developerDiagnostics && (this.report.decisionRecomputes++);
            if (!current.event) return { ok: false, reason: current.reason, decision: current.decision };
            event = current.event;
            if (current.refreshed) DiagnosticConfig.developerDiagnostics && (this.report.decisionRefreshes++);
        }
        const participants = [event.actor, event.peer];
        if (!participants.every(p => this.participantAllowed(p.id))) return { ok: false, reason: 'hot_handoff_fenced' };
        const route = addon.botCompetitionRouteAction(
            String(event.action || ''), participants.some(p => p.partyId), event.pvpIntent === true,
            Boolean(this.conflictsEnabled()), Boolean(this.pvpEnabled())
        );
        if (!route.dispatch) return { ok: false, reason: 'forecast_only' };
        return require('./ColdPartyConflict').apply({ ...this, event, waitMs: route.waitMs });
    }
    async stop() { this.stopping = true; if (this.running) await this.running; }
    recordPvpStep(result) {
        if (!DiagnosticConfig.developerDiagnostics) return;
        if (result.ok && result.extensionMs > 0) {
            this.report.pvpExtensions++;
            this.report.pvpExtendedMs += result.extensionMs;
        }
        const kills = result.combat?.fighters.flatMap(f => f.kills) || [];
        this.report.pvpDeaths += kills.length;
        this.report.pkKills += kills.filter(k => k.outcome === 'pk').length;
        if (!result.encounter) { this.report.pvpCompleted++; count(this.report.pvpOutcomes, result.outcome || 'finished'); }
        this.report.lastPvpStep = { at: this.now(), ...result };
    }
    snapshot() {
        if (!DiagnosticConfig.developerDiagnostics) return { enabled: false };
        const snap = this._spotCache.snapshot();
        return {
            ...this.report,
            spotActivity: snap.rows.map(r => ({ ...r, lastPvpAt: r.lastPvpAt ?? null })),
            spotActivityEvicted: snap.evicted,
            mode: addon.botCompetitionMode(Boolean(this.conflictsEnabled()), Boolean(this.pvpEnabled()))
        };
    }
}
module.exports = { ColdCompetitionActions, TTL_MS, WAIT_MS };
