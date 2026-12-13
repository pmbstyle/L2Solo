'use strict';

const { isDeepStrictEqual } = require('node:util');

// Cold progression owns counts; instances retain the identity and enchant of
// copies already materialized. A purchase/drop can grow the count before a new
// physical row exists. Never copy the old item's enchant onto that new copy.
function completeInstances(item = {}) {
    // A physical stack owns its whole quantity. Per-unit identities belong
    // only to non-stackable gear, never to Adena, shots or materials.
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
        } else if (inst.equipped && Number(inst.slot) > 0) {
            slot = Number(inst.slot);
        }
        const equipped = slot > 0;
        const enchant = Math.max(0, Number(inst.enchant ?? item.enchant ?? 0) || 0);
        if (inst.enchant === enchant && inst.equipped === equipped && inst.slot === slot
            && inst.amount === 1 && item.enchant === enchant) {
            return item;
        }
        return { ...item, instances: [{ ...inst, amount: 1, enchant, equipped, slot }], enchant };
    }
    const slots = Array.isArray(item.equippedSlots)
        ? [...new Set(item.equippedSlots.map(Number).filter((slot) => slot > 0))].slice(0, amount)
        : rawInstances.filter((instance) => instance.equipped && Number(instance.slot) > 0)
            .map((instance) => Number(instance.slot)).slice(0, amount);
    // When selling surplus, keep worn copies even if they are not first in
    // instance order. Preserve the slot of each surviving equipped copy.
    const instances = rawInstances.map((instance) => ({
        ...instance, enchant: Math.max(0, Number(instance.enchant ?? item.enchant ?? 0) || 0)
    }))
        .sort((a, b) => Number(b.equipped && slots.includes(Number(b.slot)))
            - Number(a.equipped && slots.includes(Number(a.slot))))
        .slice(0, amount);
    while (instances.length < amount) instances.push({ id: null, amount: 1, enchant: 0, equipped: false, slot: 0 });
    const remaining = new Set(slots);
    for (const instance of instances) {
        const slot = Number(instance.slot);
        instance.equipped = !!instance.equipped && remaining.delete(slot);
        instance.slot = instance.equipped ? slot : 0;
        instance.amount = 1;
    }
    for (const instance of instances) {
        if (instance.equipped || !remaining.size) continue;
        instance.slot = remaining.values().next().value;
        instance.equipped = true;
        remaining.delete(instance.slot);
    }
    const enchants = [...new Set(instances.map((instance) => Number(instance.enchant || 0)))];
    return { ...item, instances, enchant: enchants.length === 1 ? enchants[0] : null };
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

// What a step did to the bag, shaped as the proposal fields main's commit
// reads (ColdSimulationOwner): bagChanged (the commit rewrites the physical
// items only then), removedItemIds, the selfIds of the stacks the step emptied
// (the commit deletes their rows), and with a moved bag changedItemIds, the
// selfIds of the stacks it added or changed (with the emptied ones the only
// stacks the commit compares with their rows while no other writer touched
// them: Database bot_items_synced). A stack with no positive amount counts as
// absent. Equal items compare raw: raw-equal implies canonical-equal, so a
// miss costs a write, never a skipped one.
function bagChange(baseInventory = {}, nextInventory = {}) {
    const base = baseInventory || {};
    const next = nextInventory || {};
    const removed = [];
    const changed = [];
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

// Two bag changes over one commit as one (main's cleanup trip after the step,
// a proposal that replaces a queued one on the same revision): every flag and
// stack either moved. A side without the stack list (a moved bag it does not
// name) leaves none: the commit then compares every stack.
function mergeBagChange(first = {}, second = {}) {
    if (first.bagChanged === false && second.bagChanged === false) return { bagChanged: false };
    const named = (change) => change.bagChanged === false || Array.isArray(change.changedItemIds);
    const removed = [...new Set([...(first.removedItemIds || []), ...(second.removedItemIds || [])])];
    return {
        bagChanged: true,
        ...(named(first) && named(second)
            ? { changedItemIds: [...new Set([...(first.changedItemIds || []), ...(second.changedItemIds || [])])] } : {}),
        ...(removed.length ? { removedItemIds: removed } : {})
    };
}

// The saved form of a bag summary (bot_life_state.inventorySummary). An item
// whose name, kind and rank are its template's (name, kind or '', rank or
// 'none': what every summary writer puts there) is saved without them and with
// `t: 1`; read back they come from the template. Any other item stays whole.
// The whole row is rewritten on every save, so this is ~1.4 KB of WAL a save.
// saved/read are the one writer and reader of the column's text; `t` lives only here.
let templateFields = new Map(), templateData = null, dataCache = null, Templates = null;
function fieldsOf(selfId) {
    dataCache ||= invoke('GameServer/DataCache');
    if (templateData !== dataCache.items) { templateFields = new Map(); templateData = dataCache.items; }
    // Keyed by the item id within one item data array: all the fields read.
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
    if (!fields || item.name !== fields.name || item.kind !== fields.kind || item.rank !== fields.rank) return item;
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
    // A template gone from the data: the fallbacks the summary writers use.
    if (fields) {
        rest.name = fields.name;
        rest.kind = fields.kind;
        rest.rank = fields.rank;
    } else {
        rest.name = `Item ${item.selfId}`;
        rest.kind = '';
        rest.rank = 'none';
    }
    return rest;
}

function saved(inventory = {}) {
    const out = {};
    for (const key in inventory || {}) out[key] = packItem(inventory[key]);
    return JSON.stringify(out);
}

// Parse a stored summary JSON string or object into a fresh plain map without
// unpacking entries that are already packed (`t: 1`). Legacy unpacked entries
// are packed in place so the serialized result matches `saved(read(raw))`.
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

// Apply a map of changed selfId -> unpacked item (or null/undefined to delete)
// directly onto a stored inventorySummary without unpacking and re-packing
// untouched items.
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

// Update a single key in a stored inventorySummary, unpacking only that key
// before invoking `updater(previousUnpacked)` and packing its returned value.
function updateEntrySaved(raw, key, updater) {
    const out = parseForPatch(raw);
    const strKey = String(key);
    const previous = Object.hasOwn(out, strKey) ? unpackItem(out[strKey]) : null;
    const next = updater(previous);
    if (next) out[strKey] = packItem(next);
    else delete out[strKey];
    return JSON.stringify(out);
}

// The summary of a row (its text, or an object already parsed): a new object
// with every item whole, {} for anything else.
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

module.exports = {
    canonicalize,
    completeInstances,
    bagChange,
    mergeBagChange,
    saved,
    patchSaved,
    updateEntrySaved,
    read
};
