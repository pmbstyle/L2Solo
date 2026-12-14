'use strict';

const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const DataCache = invoke('GameServer/DataCache');
const RoundLoot = require('./RoundLoot');
const GearAcquisitionPlanner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyLootRecipientScore',
    'botPartyLootDecideDrop'
])();

const templateFor = (item = {}) => ItemTemplateIndex.find(DataCache.items, item.selfId) || null;
const equipmentDrop = (item = {}) => {
    const kind = String(item.kind || templateFor(item)?.template?.kind || '');
    return kind.startsWith('Weapon.') || kind.startsWith('Armor.');
};
const projectedInventory = (state = {}, projected = new Map()) => projected.get(Number(state.characterId)) || { ...(state.inventory || {}) };

function inventoryTemplates(inventory = {}) {
    return Object.values(inventory || {}).flatMap((item) => {
        if (Number(item?.amount || 0) < 1) return [];
        const template = templateFor(item);
        return template ? [template] : [];
    });
}

function recipientScore(state, item, projected) {
    const template = templateFor(item);
    if (!template || !equipmentDrop(item)) return -Infinity;
    const role = GearAcquisitionPlanner.roleFor(state);
    const classId = Number(state.stats?.classId ?? state.classId ?? 0);
    if (!GearAcquisitionPlanner.suitable(template, state, role)) return -Infinity;
    const owned = inventoryTemplates(projectedInventory(state, projected));
    if (!GearAcquisitionPlanner.isSlotUpgrade(template, owned, role, classId)) return -Infinity;
    return addon.botPartyLootRecipientScore({
        targetSelfId: Number(state.stats?.equipmentPlan?.target?.selfId || 0),
        itemSelfId: Number(template.selfId),
        itemSlot: Number(template.etc?.slot || 0),
        itemScore: Number(GearAcquisitionPlanner.itemScore(template, role, classId)),
        partyGearReceived: Number(state.stats?.partyGearReceived || 0),
        owned: owned.map((ownedItem) => ({
            slot: Number(ownedItem.etc?.slot || 0),
            score: Number(GearAcquisitionPlanner.itemScore(ownedItem, role, classId))
        }))
    });
}

function addProjectedItem(state, item, projected) {
    projected.set(Number(state.characterId), RoundLoot.addTo(projectedInventory(state, projected), [item]));
}

function transferGearDrops(memberResults = [], { bags = [], takes = () => true } = {}) {
    const copies = memberResults.map((entry) => ({
        ...entry,
        result: {
            ...entry.result,
            patch: { ...(entry.result?.patch || {}) },
            materialize: { ...(entry.result?.materialize || {}), items: [...(entry.result?.materialize?.items || [])] }
        }
    }));
    const projected = new Map(copies.map(({ state }, index) => [Number(state.characterId), { ...(bags[index] || state.inventory || {}) }]));
    const fits = (state, item) => takes(state, projected.get(Number(state.characterId)), item);
    const transfers = [];
    let refused = 0;

    for (const { sourceIndex, source, item } of copies.flatMap((source, sourceIndex) => source.result.materialize.items.map((item) => ({ sourceIndex, source, item })))) {
        if (!equipmentDrop(item)) {
            if (fits(source.state, item)) addProjectedItem(source.state, item, projected);
            else {
                const at = source.result.materialize.items.indexOf(item);
                if (at >= 0) source.result.materialize.items.splice(at, 1);
                refused += 1;
            }
            continue;
        }
        const candidates = [];
        for (let idx = 0; idx < copies.length; idx++) {
            const entry = copies[idx];
            const score = recipientScore(entry.state, item, projected);
            if (Number.isFinite(score) && fits(entry.state, item)) {
                candidates.push({ memberIndex: idx, characterId: Number(entry.state.characterId), score });
            }
        }
        const decision = addon.botPartyLootDecideDrop(candidates, sourceIndex, candidates.length ? false : fits(source.state, item));
        if (decision.action === 'keep_source') {
            addProjectedItem(source.state, item, projected);
        } else if (decision.action === 'refuse') {
            const at = source.result.materialize.items.indexOf(item);
            if (at >= 0) source.result.materialize.items.splice(at, 1);
            refused += 1;
        } else {
            const recipient = copies[decision.recipientIndex];
            addProjectedItem(recipient.state, item, projected);
            if (Number(recipient.state.characterId) === Number(source.state.characterId)) continue;
            const index = source.result.materialize.items.indexOf(item);
            if (index >= 0) source.result.materialize.items.splice(index, 1);
            recipient.result.materialize.items.push(item);
            recipient.result.patch.stats = {
                ...(recipient.result.patch.stats || {}),
                partyGearReceived: Number(recipient.result.patch.stats?.partyGearReceived ?? recipient.state.stats?.partyGearReceived ?? 0) + 1
            };
            transfers.push({ from: source.state, to: recipient.state, item });
        }
    }
    return { memberResults: copies, transfers, refused };
}

module.exports = { equipmentDrop, recipientScore, transferGearDrops };
