const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPopCbMonogramColors', 'botPopCbNormalizeMonogram',
    'botPopCbNormalizeMonogramColor', 'botPopCbMonogramTokens'
]);

function normalizeMonogram(value) {
    if (value === undefined) return '';
    return typeof value === 'string' ? loadNative().botPopCbNormalizeMonogram(value) : null;
}

function normalizeMonogramColor(value) {
    if (value === undefined || value === '') return 'gold';
    return typeof value === 'string' ? loadNative().botPopCbNormalizeMonogramColor(value) : null;
}

function monogramTokens(letter, palette, width, height, color = 'gold') {
    const tokens = new Map();
    if (!letter) return tokens;
    const flat = new Int32Array(palette.length * 3);
    for (let i = 0; i < palette.length; i += 1) {
        flat[i * 3] = palette[i][0];
        flat[i * 3 + 1] = palette[i][1];
        flat[i * 3 + 2] = palette[i][2];
    }
    const pairs = loadNative().botPopCbMonogramTokens(
        String(letter), flat, width | 0, height | 0, color === undefined || color === null ? undefined : String(color)
    );
    for (let i = 0; i < pairs.length; i += 2) tokens.set(pairs[i], BigInt(pairs[i + 1]));
    return tokens;
}

module.exports = {
    monogramColors: loadNative().botPopCbMonogramColors(),
    normalizeMonogram,
    normalizeMonogramColor,
    monogramTokens
};
