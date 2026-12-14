'use strict';

const NativeAddon = require('../../NativeAddon');

const requireTradeAddon = NativeAddon.createRequiredLoader([
    'tradeMeetingAnchorSamePoint',
    'tradeMeetingAnchorCompatible',
    'tradeMeetingAnchorCompatibleTwo'
]);

const UNKNOWN = Object.freeze({ unknown: true });

function toNativeAnchor(anchor) {
    if (!anchor) return null;
    if (anchor === UNKNOWN || anchor.unknown === true) {
        return { unknown: true, town: undefined, locX: 0, locY: 0, locZ: 0 };
    }
    return {
        unknown: false,
        town: anchor.town == null ? undefined : String(anchor.town),
        locX: Number(anchor.locX),
        locY: Number(anchor.locY),
        locZ: Number(anchor.locZ)
    };
}

function samePoint(a, b) {
    return requireTradeAddon().tradeMeetingAnchorSamePoint(toNativeAnchor(a), toNativeAnchor(b));
}

function marker(row) {
    return row ? [row.id, row.revision, row.town, row.locX, row.locY, row.locZ] : null;
}

function fromMarker(value) {
    return Array.isArray(value) ? { town: value[2], locX: value[3], locY: value[4], locZ: value[5] } : null;
}

function of(state, playerAnchor = null) {
    return state ? fromMarker(state.stats?.tradeMeeting) : playerAnchor || null;
}

function compatible(town, anchors) {
    return requireTradeAddon().tradeMeetingAnchorCompatible(
        town == null ? null : String(town),
        anchors.map(toNativeAnchor)
    );
}

function compatibleTwo(town, aState, aPlayer, bState, bPlayer) {
    const am = aState ? aState.stats?.tradeMeeting : null;
    const bm = bState ? bState.stats?.tradeMeeting : null;
    const hasA = aState ? Array.isArray(am) : !!aPlayer;
    const hasB = bState ? Array.isArray(bm) : !!bPlayer;
    if (!hasA && !hasB) return true;
    const a = aState ? (hasA ? fromMarker(am) : null) : (aPlayer || null);
    const b = bState ? (hasB ? fromMarker(bm) : null) : (bPlayer || null);
    return requireTradeAddon().tradeMeetingAnchorCompatibleTwo(
        town == null ? null : String(town),
        toNativeAnchor(a),
        toNativeAnchor(b)
    );
}

module.exports = { UNKNOWN, samePoint, marker, fromMarker, of, compatible, compatibleTwo };
