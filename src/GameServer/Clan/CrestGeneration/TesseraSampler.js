// Tessera by Jagrat Patel (TheJagStudio), CC BY-NC 4.0.
const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPopCbTesseraInit', 'botPopCbTesseraStep', 'botPopCbTesseraToBase64'
]);

const SIZE = 16;
const PIXELS = SIZE * SIZE;
const COLORS = 512;
const VARIANTS = 4;
const BATCH = 2 * VARIANTS;
const STEPS = 16;
const asF32 = (v) => (v instanceof Float32Array ? v : Float32Array.from(v));

async function sampleCrests(ort, session, text, pooled, palette, monogram, monogramColor) {
    const native = loadNative();
    const flatPalette = new Int32Array(palette.length * 3);
    for (let i = 0; i < palette.length; i += 1) {
        flatPalette[i * 3] = palette[i][0];
        flatPalette[i * 3 + 1] = palette[i][1];
        flatPalette[i * 3 + 2] = palette[i][2];
    }
    const textF32 = asF32(text), pooledF32 = asF32(pooled);
    const tokens = new BigInt64Array(BATCH * PIXELS);
    const textBatch = new Float32Array(BATCH * textF32.length);
    const pooledBatch = new Float32Array(BATCH * pooledF32.length);
    const remaining = new Float32Array(BATCH);
    const probabilities = new Float32Array(BATCH * PIXELS * COLORS);
    const unconditional = new Uint8Array(BATCH);
    const randoms = new Float64Array(VARIANTS * 192 * 2);

    const editablePixels = native.botPopCbTesseraInit(
        flatPalette, String(monogram || ''), String(monogramColor || 'gold'),
        textF32, pooledF32, tokens, textBatch, pooledBatch, remaining, unconditional
    );
    const feeds = {
        pixels: new ort.Tensor('int64', tokens, [BATCH, PIXELS]),
        text: new ort.Tensor('float32', textBatch, [BATCH, 24, 512]),
        pooled: new ort.Tensor('float32', pooledBatch, [BATCH, 512]),
        ratio: new ort.Tensor('float32', remaining, [BATCH]),
        previous: new ort.Tensor('float32', probabilities, [BATCH, PIXELS, COLORS]),
        unconditional: new ort.Tensor('bool', unconditional, [BATCH])
    };
    for (let step = 1; step <= STEPS; step += 1) {
        const { logits } = await session.run(feeds);
        for (let i = 0; i < randoms.length; i += 1) randoms[i] = Math.random();
        native.botPopCbTesseraStep(step, editablePixels, asF32(logits.data), tokens, remaining, probabilities, randoms);
    }
    return native.botPopCbTesseraToBase64(tokens, flatPalette);
}

module.exports = { sampleCrests, VARIANTS };
