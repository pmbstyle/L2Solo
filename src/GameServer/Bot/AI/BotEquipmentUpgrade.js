const addon = require('../../../NativeAddon').createRequiredLoader([
    'botEquipUpgradeCanApplyNow',
    'botEquipUpgradeScoreItem',
    'botEquipUpgradeFindBest',
    'botEquipUpgradeListSafeLoadouts',
    'botEquipUpgradeSafeCandidate'
])();
const ServerResponse = invoke('GameServer/Network/Response');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const { gradeForLevel, GRADES: RANK_ORDER } = invoke('GameServer/Bot/AI/GearGradeRule');
const Diagnostics = invoke('GameServer/Bot/Economy/EconomyDiagnostics');
const Item = invoke('GameServer/Model/Item');

function rankAllowed(item, actor) {
    const itemRank = item.fetchRank ? item.fetchRank() : 'none';
    const itemIndex = RANK_ORDER.indexOf(itemRank);
    const actorIndex = RANK_ORDER.indexOf(gradeForLevel(actor.fetchLevel()));
    return itemIndex >= 0 && actorIndex >= 0 && itemIndex <= actorIndex;
}

const PAPERDOLL_CHECK_SLOTS = [1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 15];
const PAIRED_RIGHT_SLOTS = new Set([1, 4]);
const emptyPasses = new WeakMap();

const optClassId = (v) => {
    if (v === null || v === undefined || v === '') return undefined;
    const n = Number(v);
    return Number.isInteger(n) && n >= 0 ? n : undefined;
};

function reservedSelfIdsFor(session) {
    const plan = session?.coldLifeState?.stats?.equipmentPlan;
    if (plan?.strategy !== 'luxury_exchange' || !plan.materials?.length) return null;
    return new Set(plan.materials.map((row) => Number(row.selfId)));
}

function toEquipItem(item, reservedIds) {
    const equipped = Boolean(item?.fetchEquipped?.());
    const selfId = Number(item?.fetchSelfId?.() ?? 0);
    const rawPrice = item?.fetchPrice?.();
    const rawSlot = Number(item?.fetchSlot?.());
    return {
        id: Number(item?.fetchId?.() ?? 0),
        selfId,
        name: String(item?.fetchName?.() ?? ''),
        kind: String(item?.fetchKind?.() ?? ''),
        rank: item?.fetchRank ? String(item.fetchRank() ?? '') : 'none',
        slot: Number.isFinite(rawSlot) ? Math.trunc(rawSlot) : 0,
        pAtk: Number(item?.fetchPAtk?.() ?? 0),
        mAtk: Number(item?.fetchMAtk?.() ?? 0),
        pDef: Number(item?.fetchPDef?.() ?? 0),
        mDef: Number(item?.fetchMDef?.() ?? 0),
        bonusMp: Number(item?.fetchBonusMp?.() ?? 0),
        price: rawPrice === undefined ? undefined : Number(rawPrice),
        wearable: Boolean(item?.isWearable?.()),
        equipped,
        isWeapon: Boolean(item?.isWeapon?.()),
        isArmor: Boolean(item?.isArmor?.()),
        reservedExchange: !equipped && reservedIds !== null && reservedIds.has(selfId)
    };
}

function buildEquipContext(session, items) {
    const actor = session?.actor;
    const backpack = actor?.backpack;
    const reservedIds = reservedSelfIdsFor(session);
    const mappedItems = items.map((item) => toEquipItem(item, reservedIds));
    const extraItems = [];

    const resolveSlotItem = (slotItem) => {
        if (!slotItem) return undefined;
        let idx = items.indexOf(slotItem);
        if (idx >= 0) return idx;
        const targetId = Number(slotItem.fetchId?.() ?? 0);
        idx = mappedItems.findIndex((row) => row.id === targetId);
        if (idx >= 0) return idx;
        extraItems.push(toEquipItem(slotItem, null));
        return mappedItems.length + extraItems.length - 1;
    };

    const equippedWeapon = backpack?.fetchEquippedWeapon
        ? resolveSlotItem(backpack.fetchEquippedWeapon())
        : undefined;
    const paperdollSlots = [];
    if (backpack?.fetchPaperdollId && backpack?.fetchItemRaw) {
        for (const slot of PAPERDOLL_CHECK_SLOTS) {
            const idx = resolveSlotItem(backpack.fetchItemRaw(backpack.fetchPaperdollId(slot)));
            if (idx !== undefined) paperdollSlots.push({ slot, index: idx });
        }
    }

    return {
        role: BotRoles.inferRole(actor),
        classId: optClassId(actor?.fetchClassId?.()),
        armorClassId: optClassId(BotRoles.classIdOf(actor)),
        level: Number(actor?.fetchLevel?.() ?? 1),
        hasBackpack: Boolean(backpack),
        items: mappedItems,
        equippedWeapon,
        paperdollSlots,
        extraItems: extraItems.length ? extraItems : undefined
    };
}

function scoreItem(actor, item) {
    return addon.botEquipUpgradeScoreItem(
        BotRoles.inferRole(actor),
        optClassId(actor?.fetchClassId?.()),
        toEquipItem(item, null)
    );
}

function findBestUpgrades(session) {
    const items = session?.actor?.backpack?.fetchItems ? session.actor.backpack.fetchItems() : [];
    if (!items.length) return [];
    const picks = addon.botEquipUpgradeFindBest(buildEquipContext(session, items));
    return picks.map((pick) => (pick.stopgap
        ? { item: items[pick.index], slot: pick.slot, score: pick.score, stopgap: true }
        : { item: items[pick.index], slot: pick.slot, score: pick.score }));
}

function canApplyNow(session, options = {}) {
    const actor = session?.actor;
    if (!actor?.backpack) return false;
    return addon.botEquipUpgradeCanApplyNow({
        hasSession: Boolean(session),
        playerAutopilot: Boolean(session.playerAutopilot),
        canChangeEquipment: Boolean(session.autopilotPermissions?.changeEquipment),
        characterLeaving: Boolean(session.characterLeaving),
        force: Boolean(options.force),
        constructorName: typeof session.constructor?.name === 'string' ? session.constructor.name : undefined,
        accountId: String(session.accountId || ''),
        hasBackpack: true,
        isDead: Boolean(actor.isDead?.()),
        hasHits: Boolean(actor.state?.fetchHits?.()),
        hasCasts: Boolean(actor.state?.fetchCasts?.()),
        lastCheckAt: session.lastEquipmentUpgradeCheckAt ? Number(session.lastEquipmentUpgradeCheckAt) : undefined,
        nowMs: Date.now()
    });
}

function refreshAfterEquipment(session, upgrades) {
    const actor = session.actor;
    if (session.playerAutopilot) invoke('GameServer/Inventory/ShotStock').enableAutoShot(actor);
    else invoke('GameServer/Clan/ClanConsumableSupply').afterWeaponChange(actor, upgrades.map(({ slot }) => slot), 'BotGear');

    if (session.dataSendToOthers) session.dataSendToOthers(ServerResponse.charInfo(actor), actor);
    if (session.dataSendToMe) session.dataSendToMe(ServerResponse.itemsList(actor.backpack.fetchItems()));
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) {
        console.info('BotGear :: %s equipped upgrades: %s', actor.fetchName(), upgrades.map(({ item }) => item.fetchName()).join(', '));
    }
}

function applyUpgradeEntries(session, upgrades) {
    const actor = session.actor;
    upgrades.forEach(({ item, slot }) => {
        if (Number(item.fetchSlot()) !== Number(slot)) item.setSlot(slot);
        if (PAIRED_RIGHT_SLOTS.has(Number(slot)) && actor.backpack.fetchPaperdollId(slot)) {
            actor.backpack.unequipGear(session, slot);
            item.setSlot(slot);
        }
        actor.backpack.equipGear(session, item);
    });
    refreshAfterEquipment(session, upgrades);
    return upgrades;
}

function upgradeInputs(session) {
    const actor = session.actor;
    const backpack = actor.backpack;
    const items = backpack.fetchItems?.() || [];
    return [items, items.length, backpack.inventoryRevision, backpack.equipmentRevision,
        actor.fetchLevel?.(), actor.fetchClassId?.(), session.coldLifeState?.stats?.equipmentPlan];
}

function sameInputs(left, right) {
    if (!left || left.length !== right.length) return false;
    for (let index = 0; index < left.length; index += 1) if (left[index] !== right[index]) return false;
    return true;
}

function applyBestUpgrades(session, options = {}) {
    if (!canApplyNow(session, options)) return [];
    session.lastEquipmentUpgradeCheckAt = Date.now();
    const inputs = upgradeInputs(session);
    if (!options.force && sameInputs(emptyPasses.get(session), inputs)) {
        Diagnostics.count('hot_gear', 'skipped', 'same_inputs');
        return [];
    }
    const upgrades = findBestUpgrades(session);
    Diagnostics.count('hot_gear', 'scanned', upgrades.length ? 'upgrade' : 'none');
    if (upgrades.length === 0) {
        Item.bindInventory(session.actor.backpack, inputs[0]);
        emptyPasses.set(session, inputs);
        return [];
    }
    emptyPasses.delete(session);
    return applyUpgradeEntries(session, upgrades);
}

function listSafeLoadouts(session) {
    const items = session?.actor?.backpack?.fetchItems ? session.actor.backpack.fetchItems() : [];
    if (!items.length) return [];
    return addon.botEquipUpgradeListSafeLoadouts(buildEquipContext(session, items));
}

function applyCandidate(session, itemId, options = {}) {
    if (!canApplyNow(session, options)) return { applied: false, reason: 'unsafe_combat_state' };
    session.lastEquipmentUpgradeCheckAt = Date.now();
    const items = session.actor.backpack.fetchItems ? session.actor.backpack.fetchItems() : [];
    const res = addon.botEquipUpgradeSafeCandidate(buildEquipContext(session, items), Number(itemId || 0));
    if (res.reason) return { applied: false, reason: res.reason };
    const entry = { item: items[res.index], slot: res.slot, score: res.score };
    applyUpgradeEntries(session, [entry]);
    return {
        applied: true,
        reason: 'equipment_equipped',
        itemId: entry.item.fetchId(),
        name: entry.item.fetchName(),
        slot: entry.slot,
        score: entry.score
    };
}

module.exports = {
    applyCandidate,
    applyBestUpgrades,
    findBestUpgrades,
    listSafeLoadouts,
    rankAllowed,
    scoreItem
};
