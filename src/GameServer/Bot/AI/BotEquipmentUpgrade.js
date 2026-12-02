const ServerResponse = invoke('GameServer/Network/Response');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const BotEquipmentCompatibility = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');
const BotWeaponCompatibility = invoke('GameServer/Bot/AI/BotWeaponCompatibility');
const ArmorPolicy = invoke('GameServer/Bot/AI/BotArmorPolicy');
const { gradeForLevel, GRADES: RANK_ORDER } = invoke('GameServer/Bot/AI/GearGradeRule');
const Diagnostics = invoke('GameServer/Bot/Economy/EconomyDiagnostics');
const Item = invoke('GameServer/Model/Item');

const ARMOR_SLOTS = {
    earringRight: 1,
    earringLeft: 2,
    necklace: 3,
    ringRight: 4,
    ringLeft: 5,
    head: 6,
    weapon: 7,
    shield: 8,
    hands: 9,
    chest: 10,
    pants: 11,
    feet: 12,
    dual: 14,
    fullArmor: 15
};

const UPGRADE_COOLDOWN_MS = 5000;
// session -> the inputs of its last periodic pass that found no upgrade.
const emptyPasses = new WeakMap();

function isBotSession(session) {
    return !!session && (
        session.constructor.name === 'BotSession' ||
        String(session.accountId || '').startsWith('bot_')
    );
}

function rankAllowed(item, actor) {
    const itemRank = item.fetchRank ? item.fetchRank() : 'none';
    const itemIndex = RANK_ORDER.indexOf(itemRank);
    const actorIndex = RANK_ORDER.indexOf(gradeForLevel(actor.fetchLevel()));
    if (itemIndex < 0 || actorIndex < 0) return false;
    return itemIndex <= actorIndex;
}

function armorKindsFor(role, classId, slot) {
    const style = BotEquipmentCompatibility.armorStyleFor(role, classId);
    if ([ARMOR_SLOTS.chest, ARMOR_SLOTS.pants, ARMOR_SLOTS.fullArmor].includes(Number(slot))) {
        if (style === 'robe') return ['Armor.Fabric'];
        if (style === 'light') return ['Armor.Leather'];
        return ['Armor.Chain'];
    }
    if ([ARMOR_SLOTS.head, ARMOR_SLOTS.hands, ARMOR_SLOTS.feet].includes(Number(slot))) {
        return ['Armor.Wear'];
    }
    if ([ARMOR_SLOTS.earringRight, ARMOR_SLOTS.earringLeft, ARMOR_SLOTS.necklace, ARMOR_SLOTS.ringRight, ARMOR_SLOTS.ringLeft].includes(Number(slot))) {
        return ['Armor.Jewel'];
    }
    if (Number(slot) === ARMOR_SLOTS.shield) return ['Armor.Shield'];
    return [];
}

function isUnsafeFullBodyRobe(role, classId, item, slot) {
    return BotEquipmentCompatibility.armorStyleFor(role, classId) === 'robe' &&
        Number(slot) === ARMOR_SLOTS.fullArmor &&
        item.fetchKind() === 'Armor.Fabric' &&
        item.fetchRank?.() === 'none';
}

function isSuitableItem(actor, item, includeEquipped = false) {
    if (!item?.isWearable?.() || (!includeEquipped && item.fetchEquipped?.())) return false;
    if (!rankAllowed(item, actor)) return false;
    if (item.fetchPrice?.() <= 0) return false;

    const role = BotRoles.inferRole(actor);
    const classId = actor.fetchClassId();
    const kind = item.fetchKind();
    const slot = Number(item.fetchSlot());

    if (item.isWeapon()) {
        if (!BotWeaponCompatibility.isSuitableWeapon(
            kind,
            item.fetchName(),
            item.fetchPAtk(),
            item.fetchMAtk(),
            role,
            classId
        )) return false;
        if (slot === ARMOR_SLOTS.dual
            && !BotEquipmentCompatibility.allowsTwoHandedWeapon(kind, role, classId)) return false;
        return true;
    }

    if (item.isArmor()) {
        if (slot === ARMOR_SLOTS.shield && !BotEquipmentCompatibility.usesShield(role, classId)) return false;
        if (isUnsafeFullBodyRobe(role, classId, item, slot)) return false;
        return armorKindsFor(role, classId, slot).includes(kind);
    }

    return false;
}

function scoreItem(actor, item) {
    const role = BotRoles.inferRole(actor);
    const kind = item.fetchKind();
    const slot = Number(item.fetchSlot());

    if (item.isWeapon()) {
        return BotWeaponCompatibility.scoreWeapon(
            item.fetchPAtk(),
            item.fetchMAtk(),
            role,
            actor.fetchClassId()
        );
    }

    if (kind === 'Armor.Jewel') return item.fetchMDef();
    if (slot === ARMOR_SLOTS.shield) return item.fetchPDef();
    return item.fetchPDef() + item.fetchBonusMp();
}

function currentItemForSlot(backpack, slot) {
    if (!backpack) return null;
    if (slot === ARMOR_SLOTS.weapon || slot === ARMOR_SLOTS.dual) {
        return backpack.fetchEquippedWeapon ? backpack.fetchEquippedWeapon() : null;
    }
    return backpack.fetchItemRaw(backpack.fetchPaperdollId(slot));
}

function currentItemForExactSlot(backpack, slot) {
    const item = currentItemForSlot(backpack, slot);
    return Number(item?.fetchSlot()) === Number(slot) ? item : null;
}

function currentScoreForSlot(actor, slot) {
    const backpack = actor.backpack;
    if (!backpack) return 0;

    if (slot === ARMOR_SLOTS.fullArmor) {
        const full = currentItemForSlot(backpack, ARMOR_SLOTS.fullArmor);
        if (full) return scoreItem(actor, full);
        const chest = currentItemForSlot(backpack, ARMOR_SLOTS.chest);
        const pants = currentItemForSlot(backpack, ARMOR_SLOTS.pants);
        return (chest ? scoreItem(actor, chest) : 0) + (pants ? scoreItem(actor, pants) : 0);
    }

    const current = currentItemForSlot(backpack, slot);
    return current && isSuitableItem(actor, current, true) ? scoreItem(actor, current) : 0;
}

function isTorsoSlot(slot) {
    return [ARMOR_SLOTS.chest, ARMOR_SLOTS.pants, ARMOR_SLOTS.fullArmor].includes(Number(slot));
}

function bestItemForSlot(actor, current, candidates, slot) {
    return candidates.reduce((best, item) => {
        if (Number(item.fetchSlot()) !== Number(slot)) return best;
        if (!best || scoreItem(actor, item) > scoreItem(actor, best)) return item;
        return best;
    }, current && isSuitableItem(actor, current, true) ? current : null);
}

function sameItem(left, right) {
    if (!left || !right) return !left && !right;
    return Number(left.fetchId()) === Number(right.fetchId());
}

function upgradeEntry(actor, item, slot) {
    return { item, slot, score: scoreItem(actor, item) };
}

function findTorsoUpgrades(actor, suitableItems) {
    const backpack = actor?.backpack;
    if (!backpack) return [];

    const candidates = suitableItems.filter((item) => isTorsoSlot(item.fetchSlot()));
    // Full-body armor is mirrored into paperdoll chest slot 10 for the client.
    // Match the item's real slot so that alias is not counted as a separate chest.
    const currentFull = currentItemForExactSlot(backpack, ARMOR_SLOTS.fullArmor);
    const currentChest = currentItemForExactSlot(backpack, ARMOR_SLOTS.chest);
    const currentPants = currentItemForExactSlot(backpack, ARMOR_SLOTS.pants);
    const bestFull = bestItemForSlot(actor, currentFull, candidates, ARMOR_SLOTS.fullArmor);
    const bestChest = bestItemForSlot(actor, currentChest, candidates, ARMOR_SLOTS.chest);
    const bestPants = bestItemForSlot(actor, currentPants, candidates, ARMOR_SLOTS.pants);
    const hasFullLayout = !!bestFull;
    const hasSplitLayout = !!bestChest && !!bestPants;
    // Even an unsuitable full-body item protects both slots until a complete
    // replacement exists. Do not trade it for a lone chest or pair of pants.
    if (currentFull && !hasFullLayout && !hasSplitLayout) return [];

    // Do not remove a complete full-body armor for a lone chest or pants item.
    // The paperdoll slots conflict, so torso upgrades must be compared as layouts.
    if (!hasFullLayout && !hasSplitLayout) {
        return [
            !sameItem(bestChest, currentChest) && bestChest
                ? upgradeEntry(actor, bestChest, ARMOR_SLOTS.chest)
                : null,
            !sameItem(bestPants, currentPants) && bestPants
                ? upgradeEntry(actor, bestPants, ARMOR_SLOTS.pants)
                : null
        ].filter(Boolean);
    }

    const fullScore = hasFullLayout ? scoreItem(actor, bestFull) : 0;
    const splitScore = hasSplitLayout
        ? scoreItem(actor, bestChest) + scoreItem(actor, bestPants)
        : 0;
    const partialSplitScore = (bestChest ? scoreItem(actor, bestChest) : 0) +
        (bestPants ? scoreItem(actor, bestPants) : 0);
    const chooseFull = hasFullLayout && (
        (!hasSplitLayout && (!!currentFull || fullScore > partialSplitScore)) ||
        (hasSplitLayout && (
            fullScore > splitScore ||
            (fullScore === splitScore && !!currentFull)
        ))
    );

    if (chooseFull) {
        return sameItem(bestFull, currentFull)
            ? []
            : [upgradeEntry(actor, bestFull, ARMOR_SLOTS.fullArmor)];
    }

    return [
        !sameItem(bestChest, currentChest)
            ? upgradeEntry(actor, bestChest, ARMOR_SLOTS.chest)
            : null,
        !sameItem(bestPants, currentPants)
            ? upgradeEntry(actor, bestPants, ARMOR_SLOTS.pants)
            : null
    ].filter(Boolean);
}

function candidateSlots(item) {
    const slot = Number(item.fetchSlot());
    if (slot === ARMOR_SLOTS.earringRight || slot === ARMOR_SLOTS.earringLeft) {
        return [ARMOR_SLOTS.earringRight, ARMOR_SLOTS.earringLeft];
    }
    if (slot === ARMOR_SLOTS.ringRight || slot === ARMOR_SLOTS.ringLeft) {
        return [ARMOR_SLOTS.ringRight, ARMOR_SLOTS.ringLeft];
    }
    return [slot];
}

function bestUpgradeSlot(actor, item, plannedScores) {
    const itemScore = scoreItem(actor, item);
    if (itemScore <= 0) return null;

    return candidateSlots(item).reduce((best, slot) => {
        const currentScore = plannedScores.get(BotEquipmentCompatibility.equipmentSlotKey(slot))
            ?? currentScoreForSlot(actor, slot);
        if (itemScore <= currentScore) return best;
        if (!best) return { slot, currentScore };
        return currentScore < best.currentScore ? { slot, currentScore } : best;
    }, null)?.slot || null;
}

// A worn item is never hidden; an unworn one reserved as a luxury-exchange
// material must stay in the backpack for the exchange.
function isReservedExchangeMaterial(session, item) {
    if (item.fetchEquipped()) return false;
    const plan = session?.coldLifeState?.stats?.equipmentPlan;
    return plan?.strategy === 'luxury_exchange'
        && Boolean(plan.materials?.some(row => Number(row.selfId) === Number(item.fetchSelfId())));
}

function findBestUpgrades(session) {
    const actor = session?.actor;
    const items = (actor?.backpack?.fetchItems ? actor.backpack.fetchItems() : []).filter(item => !isReservedExchangeMaterial(session, item));
    const suitableItems = items.filter((item) => isSuitableItem(actor, item));
    const torsoUpgrades = findTorsoUpgrades(actor, suitableItems);
    // Keyed by paperdoll group (equipmentSlotKey): one- and two-handed weapons
    // compete for the same hands, so a weapon is an upgrade only over the best
    // weapon already planned or worn.
    const plannedScores = new Map();
    const usedIds = new Set();

    const otherUpgrades = suitableItems
        .filter((item) => !isTorsoSlot(item.fetchSlot()))
        .sort((a, b) => scoreItem(actor, b) - scoreItem(actor, a) || b.fetchPrice() - a.fetchPrice())
        .reduce((upgrades, item) => {
            if (usedIds.has(item.fetchId())) return upgrades;

            const slot = bestUpgradeSlot(actor, item, plannedScores);
            if (!slot) return upgrades;

            const itemScore = scoreItem(actor, item);
            usedIds.add(item.fetchId());
            plannedScores.set(BotEquipmentCompatibility.equipmentSlotKey(slot), itemScore);

            upgrades.push({ item, slot, score: itemScore });
            return upgrades;
        }, []);

    // No weapon worn and none its role uses in the bag: the best weapon it owns
    // (stopgapWeapon, the cold equip's rule too), marked stopgap: wearing what it owns
    // is no reason to take one (ClanWarehouseEquipmentPolicy).
    if (!actor.backpack.fetchEquippedWeapon?.()
        && !otherUpgrades.some(({ slot }) => slot === ARMOR_SLOTS.weapon || slot === ARMOR_SLOTS.dual)) {
        const pick = BotWeaponCompatibility.stopgapWeapon(items.flatMap((item) => (
            item.isWeapon?.() && rankAllowed(item, actor)
                ? [{ item, kind: item.fetchKind(), pAtk: item.fetchPAtk(), mAtk: item.fetchMAtk(),
                    price: item.fetchPrice(), id: Number(item.fetchSelfId()) }] : []
        )), BotRoles.inferRole(actor), actor.fetchClassId());
        if (pick) otherUpgrades.push({ item: pick.item, slot: Number(pick.item.fetchSlot()), score: scoreItem(actor, pick.item), stopgap: true });
    }
    // C4 paperdoll: a two-handed weapon holds both hands, so no shield beside it.
    // The weapon is chosen first by score and the shield follows it (our choice,
    // as the cold equip and the gear plan do).
    const weaponSlot = otherUpgrades.find(({ slot }) => BotEquipmentCompatibility.isWeaponSlot(slot))?.slot
        ?? actor.backpack.fetchEquippedWeapon?.()?.fetchSlot();
    const handUpgrades = otherUpgrades.filter(({ slot }) => slot !== ARMOR_SLOTS.shield
        || !BotEquipmentCompatibility.equipmentReplacementConflict(weaponSlot, ARMOR_SLOTS.shield));
    const ordinary = [...torsoUpgrades, ...handUpgrades];
    const availableArmor = items.filter(item => isSuitableItem(actor,item,true) && ArmorPolicy.ARMOR_SLOTS.has(Number(item.fetchSlot())));
    const currentArmor = availableArmor.filter(item => item.fetchEquipped());
    const proposed = new Map(currentArmor.map(item => [Number(item.fetchSlot()),item]));
    for (const {item,slot} of ordinary) {
        if (!ArmorPolicy.ARMOR_SLOTS.has(slot)) continue;
        if (slot === 15) { proposed.delete(10); proposed.delete(11); }
        else if (slot === 10 || slot === 11) proposed.delete(15);
        proposed.set(slot,item);
    }
    // Preserve ordinary per-slot behavior when no complete set is available.
    if (!ArmorPolicy.completeSets(availableArmor).length) return ordinary;
    const role = BotRoles.inferRole(actor);
    const classId = BotRoles.classIdOf(actor);
    let chosen = ArmorPolicy.optimize([...proposed.values()],availableArmor,{role,classId});
    if (ArmorPolicy.score(currentArmor,role,classId) >= ArmorPolicy.score(chosen,role,classId)) chosen = currentArmor;
    return [...ordinary.filter(({slot}) => !ArmorPolicy.ARMOR_SLOTS.has(slot)),
        ...chosen.filter(item => !item.fetchEquipped()).map(item => ({item,slot:Number(item.fetchSlot()),score:scoreItem(actor,item)}))];
}

function canApplyNow(session, options = {}) {
    if (session?.playerAutopilot && (!session.autopilotPermissions?.changeEquipment || session.characterLeaving)) return false;
    if (!options.force && !isBotSession(session)) return false;
    const actor = session?.actor;
    if (!actor?.backpack || actor.isDead?.()) return false;
    if (actor.state?.fetchHits?.() || actor.state?.fetchCasts?.()) return false;
    if (!options.force && session.lastEquipmentUpgradeCheckAt && Date.now() - session.lastEquipmentUpgradeCheckAt < UPGRADE_COOLDOWN_MS) return false;
    return true;
}

function safeCandidate(session, itemId) {
    const actor = session?.actor;
    const items = actor?.backpack?.fetchItems ? actor.backpack.fetchItems() : [];
    const item = items.find((candidate) => Number(candidate.fetchId?.()) === Number(itemId || 0));
    if (!item) return { item: null, slot: null, reason: 'item_not_found' };
    if (isReservedExchangeMaterial(session, item)) return { item, slot: null, reason: 'reserved_exchange_material' };
    if (!isSuitableItem(actor, item)) return { item, slot: null, reason: 'incompatible_item' };
    if (ArmorPolicy.ARMOR_SLOTS.has(Number(item.fetchSlot()))
        && ArmorPolicy.completeSets(items.filter(candidate => isSuitableItem(actor,candidate,true))).length) {
        const planned = findBestUpgrades(session).filter(entry => ArmorPolicy.ARMOR_SLOTS.has(entry.slot));
        const selected = planned.find(entry => Number(entry.item.fetchId()) === Number(itemId));
        if (!selected) return { item, slot: null, reason: 'not_an_upgrade' };
        if (planned.length > 1) return { item, slot: null, reason: 'requires_equipment_optimization' };
        return { ...selected, reason: null };
    }

    if (isTorsoSlot(item.fetchSlot())) {
        const torsoUpgrades = findTorsoUpgrades(actor, items.filter((candidate) => isSuitableItem(actor, candidate)));
        const upgrade = torsoUpgrades.find(({ item: candidate }) => Number(candidate.fetchId()) === Number(itemId));
        if (!upgrade) return { item, slot: null, reason: 'not_an_upgrade' };
        if (torsoUpgrades.length > 1) {
            return { item, slot: null, reason: 'requires_equipment_optimization' };
        }
        return { ...upgrade, reason: null };
    }

    const slot = bestUpgradeSlot(actor, item, new Map());
    if (!slot) return { item, slot: null, reason: 'not_an_upgrade' };
    return { item, slot, score: scoreItem(actor, item), reason: null };
}

function refreshAfterEquipment(session, upgrades) {
    const actor = session.actor;
    // A weapon upgrade can change both the grade and the compatible shot kind.
    // Restock and re-enable after equipping; bots cannot send a client hotbar
    // toggle themselves.
    if (session.playerAutopilot) invoke('GameServer/Inventory/ShotStock').enableAutoShot(actor);
    else invoke('GameServer/Clan/ClanConsumableSupply').afterWeaponChange(actor, upgrades.map(({ slot }) => slot), 'BotGear');

    if (session.dataSendToOthers) {
        session.dataSendToOthers(ServerResponse.charInfo(actor), actor);
    }
    if (session.dataSendToMe) {
        session.dataSendToMe(ServerResponse.itemsList(actor.backpack.fetchItems()));
    }

    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info(
        "BotGear :: %s equipped upgrades: %s",
        actor.fetchName(),
        upgrades.map(({ item }) => item.fetchName()).join(', ')
    );
}

function applyUpgradeEntries(session, upgrades) {
    const actor = session.actor;
    upgrades.forEach(({ item, slot }) => {
        if (Number(item.fetchSlot()) !== Number(slot)) {
            item.setSlot(slot);
        }
        if ([ARMOR_SLOTS.earringRight, ARMOR_SLOTS.ringRight].includes(Number(slot)) && actor.backpack.fetchPaperdollId(slot)) {
            actor.backpack.unequipGear(session, slot);
            item.setSlot(slot);
        }
        actor.backpack.equipGear(session, item);
    });
    refreshAfterEquipment(session, upgrades);
    return upgrades;
}

// What findBestUpgrades reads: the bag (its array and size, which direct
// writers replace or change, and the native inventory revision), the worn gear
// (equipment revision), level and class (grade, role) and the exchange plan
// that reserves materials. The bag key is the one SurvivalFloor keeps for its
// bag view; an in-place amount or enchant change bumps the revisions only on a
// bound bag, so a held mark binds it (Item.bindInventory).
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
    // The periodic pass repeats an empty answer until one of its inputs moves.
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
    const upgrades = findBestUpgrades(session);
    const torsoUpgrades = upgrades.filter(({ item }) => isTorsoSlot(item.fetchSlot()));
    return upgrades
        .filter(({ item }) => !isTorsoSlot(item.fetchSlot()) || torsoUpgrades.length === 1)
        .map(({ item, slot, score }) => ({
            itemId: item.fetchId(),
            selfId: item.fetchSelfId(),
            name: item.fetchName(),
            slot,
            score,
            rank: item.fetchRank?.() || 'none',
            kind: item.fetchKind()
        }));
}

function applyCandidate(session, itemId, options = {}) {
    if (!canApplyNow(session, options)) return { applied: false, reason: 'unsafe_combat_state' };
    session.lastEquipmentUpgradeCheckAt = Date.now();
    const candidate = safeCandidate(session, itemId);
    if (candidate.reason) return { applied: false, reason: candidate.reason };
    applyUpgradeEntries(session, [candidate]);
    return {
        applied: true,
        reason: 'equipment_equipped',
        itemId: candidate.item.fetchId(),
        name: candidate.item.fetchName(),
        slot: candidate.slot,
        score: candidate.score
    };
}

module.exports = {
    applyCandidate,
    applyBestUpgrades,
    findBestUpgrades,
    listSafeLoadouts,
    scoreItem
};
