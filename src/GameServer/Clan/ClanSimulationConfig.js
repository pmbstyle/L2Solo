'use strict';

const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanSimConfigEnvBindings', 'clanSimConfigResolve'
]);

function packOverrides(source, bindings) {
    if (!source || typeof source !== 'object') return [];
    const out = [];
    for (let i = 0; i < bindings.length; i += 1) {
        const key = bindings[i].key;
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
    for (let i = 0; i < bindings.length; i += 1) {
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
const bindings = native.clanSimConfigEnvBindings();
module.exports = native.clanSimConfigResolve(
    packOverrides(global.options?.default?.ClanSimulation, bindings),
    packEnv(bindings)
);
