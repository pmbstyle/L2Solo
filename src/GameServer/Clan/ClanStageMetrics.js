const DiagnosticConfig = require('../Bot/Population/PopulationConfig');
const addon = require('../../NativeAddon').createRequiredLoader(['clanRulesExtStageSnapshot'])();
const SAMPLE_LIMIT = 256;

function record(samples, stage, durationMs) {
    if (!DiagnosticConfig.developerDiagnostics || !(samples instanceof Map) || !stage) return;
    const ms = Number(durationMs);
    if (!Number.isFinite(ms)) return;
    const key = String(stage);
    let list = samples.get(key);
    if (!list) { list = []; samples.set(key, list); }
    list.push(Math.max(0, ms));
    if (list.length > SAMPLE_LIMIT) list.shift();
}

function snapshot(samples) {
    if (!DiagnosticConfig.developerDiagnostics) return { enabled: false };
    if (!(samples instanceof Map)) return {};
    const entries = [...samples.entries()].map(([stage, values]) => ({
        stage: String(stage),
        values: Float64Array.from(values || [], Number)
    }));
    return Object.fromEntries(addon.clanRulesExtStageSnapshot(entries).map((row) => [
        row.stage,
        { count: row.count, avgMs: row.avgMs, p95Ms: row.p95Ms, maxMs: row.maxMs }
    ]));
}

module.exports = { record, snapshot };
