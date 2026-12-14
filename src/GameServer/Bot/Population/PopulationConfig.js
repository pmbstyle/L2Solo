'use strict';

const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPopMaConfigEnvKeys',
    'botPopMaConfigResolve'
]);

const HOT_HYSTERESIS = 1400;

function packOverrides(source, defaults) {
    if (!source || typeof source !== 'object') return [];
    const out = [];
    for (const [key, value] of Object.entries(source)) {
        if (!Object.prototype.hasOwnProperty.call(defaults, key) || value === undefined) continue;
        const kind = typeof defaults[key];
        out.push({
            key,
            isNullOrEmpty: value === null || value === '',
            boolVal: kind === 'boolean' && (typeof value === 'boolean' || value === 0 || value === 1) ? Boolean(value) : undefined,
            numVal: kind === 'number' && value !== null && value !== '' ? Number(value) : undefined,
            strVal: value === null ? undefined : (typeof value === 'string' ? value : kind === 'string' ? String(value) : undefined)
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
const base = native.botPopMaConfigResolve([], []);
const defaults = base.defaults;
const fileEntries = packOverrides(global.options?.default?.BotPopulation, defaults);
const envEntries = packEnv(envBindings);
const PopulationConfig = fileEntries.length || envEntries.length
    ? native.botPopMaConfigResolve(fileEntries, envEntries).config
    : base.config;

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
