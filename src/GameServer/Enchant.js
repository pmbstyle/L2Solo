const ItemTemplateIndex = require('./Item/ItemTemplateIndex');
const InventoryMutationQueue = require('./Inventory/InventoryMutationQueue');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const ServerResponse = invoke('GameServer/Network/Response');
const ConsoleText = invoke('GameServer/ConsoleText');
const EnchantRules = invoke('GameServer/Items/C4EnchantRules');
const EnchantLimits = invoke('GameServer/EnchantLimits');
const EconomyNative = require('./EconomyNative');
const ToggleSkills = invoke('GameServer/Skills/ToggleSkills');

function send(session, packet) {
    session?.dataSendToMe?.(packet);
}

function sendFailure(session) {
    send(session, ServerResponse.enchantResult(2));
}

function sendSuccessMessage(session, item, oldLevel) {
    if (oldLevel > 0) {
        ConsoleText.transmit(session, 63, [
            { kind: ConsoleText.kind.number, value: oldLevel },
            { kind: ConsoleText.kind.item, value: item.fetchSelfId() }
        ]);
    } else {
        ConsoleText.transmit(session, 62, [
            { kind: ConsoleText.kind.item, value: item.fetchSelfId() }
        ]);
    }
}

function sendBreakMessage(session, item, oldLevel) {
    ConsoleText.transmit(session, oldLevel > 0 ? 65 : 64, oldLevel > 0
        ? [
            { kind: ConsoleText.kind.number, value: oldLevel },
            { kind: ConsoleText.kind.item, value: item.fetchSelfId() }
        ]
        : [{ kind: ConsoleText.kind.item, value: item.fetchSelfId() }]);
}

function crystalTemplate(selfId) {
    return ItemTemplateIndex.find(DataCache.items, selfId);
}

function removeFromMemory(backpack, item) {
    if (item.fetchEquipped?.()) {
        backpack.unequipPaperdoll(item.fetchSlot());
        item.setEquipped(false);
    }
    backpack.items = backpack.fetchItems().filter((entry) => entry.fetchId() !== item.fetchId());
}

function updateScrollMemory(backpack, scroll, amount) {
    if (amount > 0) {
        scroll.setAmount(amount);
    } else {
        backpack.items = backpack.fetchItems().filter((entry) => entry.fetchId() !== scroll.fetchId());
    }
}

function updateCrystalMemory(backpack, result) {
    const existing = backpack.fetchItemRaw(result.crystalItemId)
        || backpack.fetchItemFromSelfId(result.crystalId);
    if (existing) {
        existing.setAmount(result.crystalTotal);
        return;
    }
    backpack.insertItem(result.crystalItemId, result.crystalId, {
        amount: result.crystalTotal,
        equipped: false,
        slot: 0,
        enchant: 0
    });
}

function refresh(session) {
    const actor = session.actor;
    send(session, ServerResponse.itemsList(actor.backpack.fetchItems()));
    try {
        ToggleSkills.syncEquipment(session, actor);
    } catch (error) {
        utils.infoWarn('Enchant', 'failed to sync toggles for %s: %s', actor.fetchName?.() || actor.fetchId?.(), error.message);
    }
    try {
        send(session, ServerResponse.userInfo(actor));
        session.dataSendToOthers?.(ServerResponse.charInfo(actor), actor);
    } catch (error) {
        utils.infoWarn('Enchant', 'failed to refresh user info for %s: %s', actor.fetchName?.() || actor.fetchId?.(), error.message);
    }
}

function configFor(options = {}) {
    return EnchantRules.configWith({
        ...(globalThis.options?.default?.Enchant || {}),
        ...(options.config || {}),
        ...options
    });
}

function enchant(session, objectId, options = {}) {
    const actor = session?.actor;
    if (!actor || session?.characterLeaving) {
        if (session && !session.characterLeaving) {
            session.activeEnchantItem = null;
            sendFailure(session);
        }
        return Promise.resolve({ ok: false, result: 'invalid' });
    }
    const targetQueue = InventoryMutationQueue.target(actor);
    return InventoryMutationQueue.run(targetQueue, () => runEnchant(session, actor, objectId, options));
}

async function runEnchant(session, expectedActor, objectId, options = {}) {
    if (!session || session.actor !== expectedActor || session.characterLeaving) {
        return { ok: false, result: 'invalid' };
    }
    const actor = expectedActor;
    const backpack = actor?.backpack;
    const active = session.activeEnchantItem;
    const scroll = active ? backpack?.fetchItemRaw?.(active.itemId) : null;
    const target = backpack?.fetchItemRaw?.(objectId);
    const scrollRule = EnchantRules.resolveScroll(scroll?.fetchSelfId?.() || active?.selfId);
    const config = configFor(options);
    const finish = () => { if (session && session.actor === actor) session.activeEnchantItem = null; };

    if (!actor || !backpack || !active || !scroll || !target || !scrollRule
        || session.characterLeaving
        || session.activeTrade || session.trade || session.botTrade
        || Number(scroll.fetchSelfId()) !== Number(active.selfId)
        || scroll.fetchAmount() < 1
        || actor.isDead?.()
        || actor.fetchMounted?.() || actor.mounted
        || Number(actor.fetchPrivateStoreType?.() || 0) !== 0
        || actor.state?.fetchCasts?.()
        || actor.state?.fetchHits?.()
        || !EnchantRules.validTarget(target, scrollRule)) {
        finish();
        if (session && session.actor === actor && !session.characterLeaving) sendFailure(session);
        return { ok: false, result: 'invalid' };
    }

    const category = EnchantRules.categoryOf(target);
    const oldLevel = EnchantLimits.levelOf(target);
    const max = EnchantLimits.maxFor(category, config);
    if (oldLevel >= max) {
        finish();
        sendFailure(session);
        return { ok: false, result: 'invalid' };
    }

    const isSafe = EnchantRules.isSafe(target, oldLevel, config);
    const chance = isSafe
        ? 100
        : EnchantRules.chanceFor(category, scrollRule.scrollType, config, target);
    const random = typeof options.rng === 'function' ? options.rng : Math.random;
    const rolled = (Number(random()) * 100) < chance;
    const outcome = EconomyNative.applyEnchant(
        oldLevel,
        isSafe ? oldLevel + 1 : 0,
        max,
        rolled,
        scrollRule.scrollType === 'blessed'
    );
    if (!outcome) {
        finish();
        sendFailure(session);
        return { ok: false, result: 'invalid' };
    }
    const result = outcome.broken ? 'break' : (outcome.level > oldLevel ? 'success' : 'blessed-fail');
    const nextLevel = outcome.broken ? oldLevel : outcome.level;
    const crystalId = EnchantRules.CRYSTAL_IDS[EnchantRules.gradeOf(target)];
    const crystalAmount = result === 'break'
        ? Math.max(1, EnchantRules.crystalCount(target, oldLevel) - Math.floor((Number(target.fetchCristals?.() || 0) + 1) / 2))
        : 0;
    const crystal = crystalTemplate(crystalId);

    try {
        const persisted = await Database.enchantInventoryItem(actor.fetchId(), {
            scrollId: scroll.fetchId(),
            scrollSelfId: scroll.fetchSelfId(),
            targetId: target.fetchId(),
            targetSelfId: target.fetchSelfId(),
            expectedEnchant: oldLevel,
            result,
            enchantLevel: nextLevel,
            crystalId,
            crystalName: crystal?.template?.name || '',
            crystalAmount
        });

        const sameSession = session.actor === actor && !session.characterLeaving;
        updateScrollMemory(backpack, scroll, persisted.scrollAmount);
        if (result === 'success') {
            target.setEnchantLevel(nextLevel);
            backpack.visibleLook = null; // the weapon glow may change
            if (sameSession) {
                sendSuccessMessage(session, target, oldLevel);
                send(session, ServerResponse.enchantResult(0));
            }
        } else if (result === 'blessed-fail') {
            target.setEnchantLevel(0);
            backpack.visibleLook = null;
            if (sameSession) {
                ConsoleText.transmit(session, 1517);
                send(session, ServerResponse.enchantResult(2));
            }
        } else {
            if (sameSession) sendBreakMessage(session, target, oldLevel);
            removeFromMemory(backpack, target);
            if (sameSession) {
                ConsoleText.transmit(session, ConsoleText.caption.earnedAmountOf, [
                    { kind: ConsoleText.kind.item, value: crystalId },
                    { kind: ConsoleText.kind.number, value: crystalAmount }
                ]);
            }
            updateCrystalMemory(backpack, persisted);
            if (sameSession) send(session, ServerResponse.enchantResult(1));
        }

        Item.bindInventory(backpack);
        backpack.inventoryRevision = Number(backpack.inventoryRevision || 0) + 1;
        if (sameSession) {
            try {
                invoke(path.actor).calculateStats(session, actor);
            } catch (error) {
                utils.infoWarn('Enchant', 'failed to recalculate stats for %s: %s', actor.fetchName?.() || actor.fetchId?.(), error.message);
            }
            refresh(session);
        }
        finish();
        return { ok: true, result, enchant: nextLevel, crystalAmount };
    } catch (error) {
        utils.infoWarn('Enchant', 'failed for %s: %s', actor.fetchName?.() || actor.fetchId?.(), error.message);
        finish();
        if (session && session.actor === actor && !session.characterLeaving) {
            sendFailure(session);
        }
        return { ok: false, result: 'error', error };
    }
}

module.exports = { enchant };
