'use strict';
// A spot's reputation: "that camp is held, and by whom", the spot aggregate's own record of
// its arrivals, known to a bot by hearsay: a hold is heard at the bot's town arrival (C4's
// shout and trade chat, heard in town; our choice), so a bot knows a held record only when
// the spot became held before its last town arrival; a clearing is known at once. Its own
// sight is its outing's contest_lost mark (SpotRiskPolicy), not this record.
// Written only at an arrival over a spot's room or well under it (the worker's arrivalContest,
// far and near arrivals alike): an over-room arrival counts one more contested arrival and
// takes the holder (the best look standing there, the largest unit) from the units it met; an
// arrival finding the spot at CLEAR of its room or less clears the record. No clock: a spot
// is held after HELD contested arrivals, until an arrival finds it clear. Read when a solo bot
// chooses a spot (SpotSearch.rank's filter, through reader: the earning search, the plan's
// source at route time, the leveling goal): a held spot repels a bot that looks weaker than
// its holder, has fewer people, or looks even and is more cautious than assertive; never the
// spot it stands on. The store lives on the worker (the only writer: arrivals, and town
// arrivals through heard, far and near); main writes none, so its searches read none.
// Records and hearings start empty at a worker start (rebuilt in HELD arrivals and the next
// town visits).
// Transitions are traced with the spot as subject (spot_reputation: held, cleared).
const Visible = require('../../Social/VisibleStrength');
const Trace = require('../DecisionTrace');
const Situations = require('../Situations');
const addon = require('../../../NativeAddon').createRequiredLoader(['BotPopSpotRecordsStore', 'botPopSpotRecArrived', 'botPopSpotRecRepels'])();
const store = new addon.BotPopSpotRecordsStore(), heardKnown = new Set();
let arrivingCount = 0, hasHolds = false;
// Contested arrivals before a spot is held, and the room share at or under which an arrival clears it.
const HELD = 5, CLEAR = 0.8;

const packLook = (l) => ({ weapon: Number(l?.weapon ?? 0), glow: Number(l?.glow ?? 0), body: Number(l?.body ?? 0) });
const packUnit = (u) => {
    const members = Array.from(u?.members || []);
    return {
        memberCount: (u?.members?.length ?? members.length) >>> 0,
        memberLooks: members.map((m) => packLook(Visible.stateLook(m)))
    };
};
const packRecord = (r) => (r ? {
    contested: Number(r.contested || 0),
    holder: r.holder ? { look: packLook(r.holder.look), people: (r.holder.people || 0) >>> 0 } : undefined,
    heldSeq: r.heldSeq ? Number(r.heldSeq) : undefined
} : undefined);
const optNum = (v) => (v == null ? undefined : Number(v));

function arrived(record, pressure, units) {
    if (pressure <= CLEAR) return null;
    if (!(pressure > 1)) return record;
    return addon.botPopSpotRecArrived(packRecord(record), Number(pressure), Array.from(units || [], packUnit)) ?? null;
}

function repels(record, unit) {
    if (!(record?.contested >= HELD)) return false;
    return addon.botPopSpotRecRepels(packRecord(record), {
        look: packLook(unit.look), people: typeof unit?.people === 'number' ? unit.people : Number(unit?.people),
        caution: optNum(unit.traits?.caution), assertiveness: optNum(unit.traits?.assertiveness)
    });
}

function note(spotId, pressure, units) {
    const id = String(spotId);
    const res = store.note(id, Number(pressure), pressure > 1 ? Array.from(units || [], packUnit) : []);
    hasHolds = res.hasHolds;
    if (res.traceKind === 1 && Trace.on()) Trace.record({ kind: 'raise', name: 'spot_reputation', reason: 'held', spot: id, people: res.people });
    else if (res.traceKind === 2 && Trace.on()) Trace.record({ kind: 'raise', name: 'spot_reputation', reason: 'cleared', spot: id, contested: res.contested });
}

function heard(botId, proposalId = null) {
    const id = Number(botId);
    const res = store.heard(id, proposalId ? String(proposalId) : undefined);
    arrivingCount = res.arrivingCount;
    if (res.known) heardKnown.add(id);
    if (res.noted) Situations.note('spot:heard');
}

function acked(results) {
    if (!arrivingCount || !results) return;
    const items = Array.from(results, (r) => ({
        characterId: Number(r?.characterId), ok: Boolean(r?.ok),
        proposalId: r?.proposalId ? String(r.proposalId) : undefined
    }));
    if (!items.length) return;
    const res = store.acked(items);
    arrivingCount = res.arrivingCount;
    for (const id of res.heardBotIds) heardKnown.add(id);
    for (let i = 0; i < res.count; i++) Situations.note('spot:heard');
}

function reader(state, persona) {
    if (!hasHolds || !heardKnown.has(Number(state.characterId))) return null;
    const blocked = store.repelledSpots(Number(state.characterId), String(state.spotId ?? ''),
        packLook(Visible.stateLook(state)), optNum(persona?.traits?.caution), optNum(persona?.traits?.assertiveness));
    if (blocked == null) return null;
    const set = new Set(blocked);
    return (spotId) => set.has(String(spotId));
}

function clear() { store.clear(); arrivingCount = 0; hasHolds = false; heardKnown.clear(); }
module.exports = { arrived, repels, note, heard, acked, reader, clear, HELD, CLEAR };
