'use strict';

const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPopMaConfigEnvKeys',
    'botPopMaConfigResolve'
]);

const HOT_HYSTERESIS = 1400;

function packOverrides(source) {
    if (!source || typeof source !== 'object') return [];
    const out = [];
    const keys = Object.keys(source);
    for (let i = 0; i < keys.length; i++) {
        const key = keys[i];
        const value = source[key];
        if (value === undefined) continue;
        out.push({
            key,
            isNullOrEmpty: value === null || value === '',
            boolVal: typeof value === 'boolean' ? value : undefined,
            numVal: value === null || value === '' ? undefined : Number(value),
            strVal: value === null ? undefined : String(value)
        });
    }
    return out;
}

function packEnv(bindings) {
    const out = [];
    for (let i = 0; i < bindings.length; i++) {
        const { key, envKey } = bindings[i];
        const value = process.env[envKey];
        if (value === undefined) continue;
        out.push({
            key,
            isNullOrEmpty: value === '',
            boolVal: undefined,
            numVal: value === '' ? undefined : Number(value),
            strVal: String(value)
        });
    }
    return out;
}

const native = loadNative();
const envBindings = native.botPopMaConfigEnvKeys();
const { config: PopulationConfig, defaults } = native.botPopMaConfigResolve(
    packOverrides(global.options?.default?.BotPopulation),
    packEnv(envBindings)
);

Object.defineProperty(PopulationConfig, 'workerResourceLimits', {
    value: (heapKey, youngKey) => ({
        maxOldGenerationSizeMb: Math.max(128, Number(PopulationConfig[heapKey]) || defaults[heapKey]),
        maxYoungGenerationSizeMb: Math.max(48, Number(PopulationConfig[youngKey]) || defaults[youngKey])
    })
});

Object.defineProperty(PopulationConfig, 'keepHotRadius', {
    value: (config = PopulationConfig) => Math.max(
        Number(config.cooldownRadius) || 0,
        (Number(config.activationRadius) || 0) + HOT_HYSTERESIS
    )
});

module.exports = PopulationConfig;
