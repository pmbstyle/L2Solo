'use strict';

// Where a new trade meeting can take place. An actor with an accepted meeting
// is anchored at it (its earliest accepted one, TradeMeeting.anchor): every
// further deal of that actor meets at the anchor's point, so a deal is
// possible only when each anchored side is anchored in the deal's town and
// both anchors are one point. Our rule, not C4 (C4 has no deferred meetings).
// One rule for the offer choosers (PartyAdmission.personalOfferAllowed: hot,
// cold, main and worker, over the life-state marker) and the native
// preparation (TradeMeetingService.prepareTrade, over the fresh meeting rows).
// A side whose participant row names a meeting that is no longer accepted.
const UNKNOWN = Object.freeze({ unknown: true });
const samePoint = (a, b) => a.town === b.town && a.locX === b.locX && a.locY === b.locY && a.locZ === b.locZ;
// The life-state marker stats.tradeMeeting = [meetingId, revision, town, locX, locY, locZ]
// (TradeMeeting.fence writes it; readers of [0]/[1] predate the anchor).
function marker(row) {
    return row ? [row.id, row.revision, row.town, row.locX, row.locY, row.locZ] : null;
}
// TradeMeetingService.init rewrites markers saved before they carried their
// anchor (TradeMeeting.remark), so every marker read here has one.
function fromMarker(value) {
    return Array.isArray(value) ? { town: value[2], locX: value[3], locY: value[4], locZ: value[5] } : null;
}
// A bot's anchor is its life-state marker; a player (no life state) has the
// anchor TradeMeetingService publishes for it (playerAnchor, worker table 'player_anchors').
function of(state, playerAnchor = null) {
    return state ? fromMarker(state.stats?.tradeMeeting) : playerAnchor || null;
}
// anchors: one per side, null when the side has no accepted meeting.
function compatible(town, anchors) {
    let first = null;
    for (const anchor of anchors) {
        if (!anchor) continue;
        if (anchor === UNKNOWN || !town || anchor.town !== town || first && !samePoint(first, anchor)) return false;
        first ||= anchor;
    }
    return true;
}
function compatibleTwo(town, aState, aPlayer, bState, bPlayer) {
    const am = aState ? aState.stats?.tradeMeeting : null;
    const bm = bState ? bState.stats?.tradeMeeting : null;
    const hasA = aState ? Array.isArray(am) : !!aPlayer;
    const hasB = bState ? Array.isArray(bm) : !!bPlayer;
    if (!hasA && !hasB) return true;
    const a = aState ? (hasA ? fromMarker(am) : null) : (aPlayer || null);
    const b = bState ? (hasB ? fromMarker(bm) : null) : (bPlayer || null);
    if (a) {
        if (a === UNKNOWN || !town || a.town !== town) return false;
        if (b && (b === UNKNOWN || !samePoint(a, b))) return false;
    } else if (b) {
        if (b === UNKNOWN || !town || b.town !== town) return false;
    }
    return true;
}
module.exports = { UNKNOWN, samePoint, marker, fromMarker, of, compatible, compatibleTwo };
