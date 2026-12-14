'use strict';
const { isDeepStrictEqual } = require('node:util');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botInvSummaryCompletePlan', 'botInvSummaryMergeBagChange',
    'botInvSummaryCanPack', 'botInvSummaryUnpackMeta'
])();
const optStr = value => (value == null ? undefined : String(value));

function completeInstances(item = {}) {
    if (item.stackable === true) return item;
    const rawInstances = item.instances;
    if (!Array.isArray(rawInstances)) return item;
    const amount = Math.max(0, Math.floor(Number(item.amount) || 0));
    if (amount === 1 && rawInstances.length === 1) {
        const inst = rawInstances[0];
        let slot = 0;
        if (Array.isArray(item.equippedSlots)) {
            for (let i = 0; i < item.equippedSlots.length; i++) {
                const s = Number(item.equippedSlots[i]);
                if (s > 0) { slot = s; break; }
            }
        } else if (inst.equipped && Number(inst.slot) > 0) slot = Number(inst.slot);
        const equipped = slot > 0;
        const enchant = Math.max(0, Number(inst.enchant ?? item.enchant ?? 0) || 0);
        if (inst.enchant === enchant && inst.equipped === equipped && inst.slot === slot
            && inst.amount === 1 && item.enchant === enchant) return item;
        return { ...item, instances: [{ ...inst, amount: 1, enchant, equipped, slot }], enchant };
    }
    const plan = addon.botInvSummaryCompletePlan({
        amount: Number(item.amount), hasEquippedSlots: Array.isArray(item.equippedSlots),
        equippedSlots: Array.isArray(item.equippedSlots) ? item.equippedSlots.map(Number) : [],
        instances: rawInstances.map(inst => ({
            equipped: Boolean(inst.equipped), slot: Number(inst.slot),
            enchant: Number(inst.enchant ?? item.enchant ?? 0)
        }))
    });
    const instances = plan.rows.map(row => (row.sourceIndex < 0
        ? { id: null, amount: 1, enchant: 0, equipped: row.equipped, slot: row.slot }
        : { ...rawInstances[row.sourceIndex], amount: 1, enchant: row.enchant, equipped: row.equipped, slot: row.slot }));
    return { ...item, instances, enchant: plan.enchant ?? null };
}

function canonicalize(inventory = {}) {
    const summary = {};
    if (!inventory || typeof inventory !== 'object') return summary;
    for (const key in inventory) {
        const item = inventory[key];
        if (!item || !Number.isFinite(Number(item.amount)) || Number(item.amount) <= 0) continue;
        summary[key] = completeInstances(item);
    }
    return summary;
}

function bagChange(baseInventory = {}, nextInventory = {}) {
    const base = baseInventory || {}, next = nextInventory || {}, removed = [], changed = [];
    for (const key in base) {
        const item = base[key];
        if (!item || !(Number(item.amount) > 0)) continue;
        const after = next[key];
        if (!after || !(Number(after.amount) > 0)) removed.push(Number(item.selfId || key));
    }
    for (const key in next) {
        const after = next[key];
        if (!after || !(Number(after.amount) > 0)) continue;
        const item = base[key];
        if (after === item) continue;
        if (!item || !(Number(item.amount) > 0) || !isDeepStrictEqual(after, item)) changed.push(Number(after.selfId || key));
    }
    if (!removed.length && !changed.length) return { bagChanged: false };
    return removed.length ? { bagChanged: true, changedItemIds: changed, removedItemIds: removed }
        : { bagChanged: true, changedItemIds: changed };
}

function mergeBagChange(first = {}, second = {}) {
    if (first.bagChanged === false && second.bagChanged === false) return { bagChanged: false };
    const res = addon.botInvSummaryMergeBagChange(
        { bagChanged: first.bagChanged !== false, hasChangedIds: Array.isArray(first.changedItemIds),
            changedItemIds: (first.changedItemIds || []).map(Number), removedItemIds: (first.removedItemIds || []).map(Number) },
        { bagChanged: second.bagChanged !== false, hasChangedIds: Array.isArray(second.changedItemIds),
            changedItemIds: (second.changedItemIds || []).map(Number), removedItemIds: (second.removedItemIds || []).map(Number) }
    );
    return {
        bagChanged: res.bagChanged,
        ...(res.includeChanged ? { changedItemIds: res.changedItemIds } : {}),
        ...(res.removedItemIds.length ? { removedItemIds: res.removedItemIds } : {})
    };
}

let templateFields = new Map(), templateData = null, dataCache = null, Templates = null;
function fieldsOf(selfId) {
    dataCache ||= invoke('GameServer/DataCache');
    if (templateData !== dataCache.items) { templateFields = new Map(); templateData = dataCache.items; }
    let fields = templateFields.get(selfId);
    if (fields === undefined) {
        Templates ||= invoke('GameServer/Item/ItemTemplateIndex');
        const template = Number.isSafeInteger(selfId) && selfId > 0 ? Templates.find(templateData || [], selfId) : null;
        const name = template?.template?.name;
        fields = typeof name === 'string' ? { name, kind: template.template.kind || '', rank: template.etc?.rank || 'none' } : null;
        templateFields.set(selfId, fields);
    }
    return fields;
}

function packItem(item) {
    if (!item || typeof item !== 'object' || (item.t !== undefined && Object.hasOwn(item, 't'))) return item;
    const fields = fieldsOf(Number(item.selfId));
    if (!addon.botInvSummaryCanPack(false, optStr(item.name), optStr(item.kind), optStr(item.rank),
        optStr(fields?.name), optStr(fields?.kind), optStr(fields?.rank))) return item;
    const rest = {};
    for (const key in item) if (key !== 'name' && key !== 'kind' && key !== 'rank') rest[key] = item[key];
    rest.t = 1;
    return rest;
}

function unpackItem(item) {
    if (!item || item.t !== 1 || (item.name !== undefined && Object.hasOwn(item, 'name'))) return item;
    const rest = {};
    for (const key in item) if (key !== 't') rest[key] = item[key];
    const fields = fieldsOf(Number(item.selfId));
    const meta = addon.botInvSummaryUnpackMeta(Number(item.selfId),
        optStr(fields?.name), optStr(fields?.kind), optStr(fields?.rank));
    rest.name = meta.name;
    rest.kind = meta.kind;
    rest.rank = meta.rank;
    return rest;
}

function saved(inventory = {}) {
    const out = {};
    for (const key in inventory || {}) out[key] = packItem(inventory[key]);
    return JSON.stringify(out);
}

function parseForPatch(raw) {
    let parsed = raw;
    if (typeof raw === 'string') {
        try { parsed = JSON.parse(raw || '{}'); } catch { return {}; }
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {};
        for (const key in parsed) {
            const entry = parsed[key];
            if (entry && typeof entry === 'object' && entry.t !== 1) parsed[key] = packItem(entry);
        }
        return parsed;
    }
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {};
    const out = {};
    for (const key in parsed) out[key] = packItem(parsed[key]);
    return out;
}

function patchSaved(raw, ids, physical) {
    const out = parseForPatch(raw);
    for (let i = 0; i < ids.length; i++) {
        const id = ids[i];
        const entry = physical[id];
        if (entry) out[id] = packItem(entry);
        else delete out[id];
    }
    return JSON.stringify(out);
}

function updateEntrySaved(raw, key, updater) {
    const out = parseForPatch(raw);
    const strKey = String(key);
    const previous = Object.hasOwn(out, strKey) ? unpackItem(out[strKey]) : null;
    const next = updater(previous);
    if (next) out[strKey] = packItem(next);
    else delete out[strKey];
    return JSON.stringify(out);
}

function read(raw) {
    let parsed = raw;
    if (typeof raw === 'string') {
        try { parsed = JSON.parse(raw || '{}'); } catch { return {}; }
    }
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {};
    const out = {};
    for (const key in parsed) out[key] = unpackItem(parsed[key]);
    return out;
}

module.exports = { canonicalize, completeInstances, bagChange, mergeBagChange, saved, patchSaved, updateEntrySaved, read };
