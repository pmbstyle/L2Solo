const addon = require('../../../NativeAddon').createRequiredLoader(['botAiDialogueBudgetCreate'])();
const engine = addon.botAiDialogueBudgetCreate();
const AREA_INTERVAL_MS = 45000, SPEAKER_INTERVAL_MS = 120000, TOPIC_INTERVAL_MS = 300000;
const objIds = new WeakMap();
let nextObjId = 1;
function speakerKey(v) {
    if (typeof v === 'number') return `n:${v}`;
    if (typeof v === 'string') return `s:${v}`;
    if (!v || typeof v !== 'object') return `x:${String(v)}`;
    const id = v.actor?.fetchId?.();
    if (id) return typeof id === 'number' ? `n:${id}` : `s:${id}`;
    return objIds.get(v) || (objIds.set(v, `o:${nextObjId}`), `o:${nextObjId++}`);
}
function coords(session) {
    const x = Number(session?.actor?.fetchLocX?.()), y = Number(session?.actor?.fetchLocY?.());
    return Number.isFinite(x) && Number.isFinite(y) ? [true, x, y] : [false, 0, 0];
}
module.exports = {
    AREA_INTERVAL_MS, SPEAKER_INTERVAL_MS, TOPIC_INTERVAL_MS,
    canSend: (s, key, now = Date.now()) => s?.actor ? engine.canSend(speakerKey(s), ...coords(s), String(key), Number(now)) : false,
    record: (s, key, now = Date.now(), reply = false) => engine.record(speakerKey(s), ...coords(s), String(key), Number(now), !!reply),
    canReply: (s, now = Date.now()) => engine.canReply(speakerKey(s), Number(now)),
    recordSpeaker: (id, now = Date.now()) => engine.recordSpeaker(speakerKey(id), Number(now)),
    reset: () => engine.reset()
};
