const MAX_SIGNED_H = 0x7fff;
const MAX_SIGNED_H_BIGINT = BigInt(MAX_SIGNED_H);

function isRepresentable(value) {
    if (typeof value === 'bigint') return value >= 0n && value <= MAX_SIGNED_H_BIGINT;
    return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 && value <= MAX_SIGNED_H;
}

function bounded(value) {
    if (typeof value === 'bigint') {
        if (value <= 0n) return 0;
        return value >= MAX_SIGNED_H_BIGINT ? MAX_SIGNED_H : Number(value);
    }
    const number = Number(value);
    if (!Number.isFinite(number)) return 0;
    return Math.max(0, Math.min(MAX_SIGNED_H, Math.floor(number)));
}

module.exports = {
    MAX_SIGNED_H,
    isRepresentable,
    bounded
};
