'use strict';

// Thin JS facade over `l2-bot-travel-core::travel_ways` (`BotTownTrafficEngine`).
const DiagnosticConfig = require('../Population/PopulationConfig');
const Corridor = invoke('GameServer/Geodata/TownPathCorridor');
const Geodata = invoke('GameServer/Geodata/GeodataEngine');

const addon = require('../../../NativeAddon').createRequiredLoader(['botTownTrafficCreate'])();
const MAX_CANDIDATES = 48;

class TownTraffic {
    constructor() {
        this._native = addon.botTownTrafficCreate();
    }

    get windowAt() { return this._native.getWindowAt(); }
    set windowAt(v) { this._native.setWindowAt(Number(v)); }
    get spentMs() { return this._native.getSpentMs(); }
    set spentMs(v) { this._native.setSpentMs(Number(v)); }

    remove(id) {
        this._native.remove(Number(id));
    }

    update(id, point, to = point, speed = 0, now = Date.now()) {
        this._native.update(
            Number(id), Number(point.locX), Number(point.locY), Number(point.locZ),
            Number(to.locX), Number(to.locY), Number(speed), Number(now)
        );
    }

    neighbors(id, point, now = Date.now()) {
        return this._native.neighbors(
            Number(id), Number(point.locX), Number(point.locY), Number(point.locZ),
            Number(now), Boolean(DiagnosticConfig.developerDiagnostics)
        );
    }

    steer(session, actor, point, to, nearestPlayer, now = Date.now()) {
        const dx = Number(to.locX) - Number(point.locX);
        const dy = Number(to.locY) - Number(point.locY);
        const steerAt = Number(session.townSteerAt || 0);
        if (Number(nearestPlayer) > 1500 || Number(now) < steerAt || (dx * dx + dy * dy) < 10000) {
            return null;
        }
        const started = performance.now();
        const diag = Boolean(DiagnosticConfig.developerDiagnostics);
        const begin = this._native.steerBegin(
            Number(actor?.fetchId?.()), Number(actor?.fetchCollectiveRunSpd?.() || 120),
            steerAt,
            Number(point.locX), Number(point.locY), Number(point.locZ),
            Number(to.locX), Number(to.locY),
            Number(nearestPlayer), Number(now), started, diag
        );
        if (begin.status === 0 || begin.status === 1) {
            if (begin.status === 1) session.townSteerAt = begin.nextSteerAt;
            return null;
        }
        session.townSteerAt = begin.nextSteerAt;
        if (begin.status === 2) {
            this._native.steerFinish(0, performance.now() - started, diag);
            return null;
        }
        const cands = begin.candidatesXy;
        try {
            for (let i = 0; i + 1 < cands.length; i += 2) {
                if (performance.now() - started + begin.spentMs >= 1) break;
                const cx = cands[i], cy = cands[i + 1];
                const cz = Geodata.getHeight(cx, cy, point.locZ);
                if (Math.abs(cz - point.locZ) > 32) continue;
                const candidate = { locX: cx, locY: cy, locZ: cz };
                if (Corridor.clearSegment(point, candidate) && Corridor.clearSegment(candidate, to)) {
                    this._native.steerFinish(1, performance.now() - started, diag);
                    return { point: candidate };
                }
            }
            this._native.steerFinish(2, performance.now() - started, diag);
            return { waitMs: begin.waitMs };
        } catch (error) {
            this._native.steerFinish(0, performance.now() - started, diag);
            throw error;
        }
    }

    stats() {
        return DiagnosticConfig.developerDiagnostics ? this._native.stats() : { enabled: false };
    }
}

const traffic = new TownTraffic();
module.exports = traffic;
module.exports.TownTraffic = TownTraffic;
module.exports.MAX_CANDIDATES = MAX_CANDIDATES;
