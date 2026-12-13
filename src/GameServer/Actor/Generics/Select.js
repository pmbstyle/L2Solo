const ServerResponse = invoke('GameServer/Network/Response');
const World          = invoke('GameServer/World/World');
const DataCache      = invoke('GameServer/DataCache');
const Item           = invoke('GameServer/Item/Item');
const AttackRange    = invoke('GameServer/Actor/AttackRange');
const SummonControl  = invoke('GameServer/Npc/SummonControl');
const TradeService   = invoke('GameServer/Bot/TradeService');
const merchantPurchaseItems = invoke('GameServer/Network/MerchantPurchaseItems');

const PRIVATE_STORE_INTERACT_RANGE = 150;
const OPEN_STORE_TYPES = new Set([1, 3, 5]);

function merchantDemandRows(actor, store) {
    const rows = [];

    TradeService.nativeStoreItems(store).forEach((storeItem) => {
        const inventoryItem = actor.backpack.fetchItems().find((item) => (
            item.fetchSelfId() === storeItem.selfId &&
            !item.fetchEquipped() &&
            item.fetchSelfId() !== 57
        ));

        if (inventoryItem) {
            const quote = TradeService.storeSaleQuote(store, storeItem, actor, inventoryItem);
            rows.push({
                item: inventoryItem,
                amount: Math.min(inventoryItem.fetchAmount(), quote.count),
                price: quote.price
            });
            return;
        }

        DataCache.fetchItemFromSelfId(storeItem.selfId, (item) => {
            rows.push({
                item: new Item(storeItem.objectId, {
                    ...utils.crushOb(item),
                    amount: 0,
                    price: storeItem.price
                }),
                amount: 0,
                price: storeItem.price
            });
        });
    });

    return rows;
}

function sendNotTrading(session) {
    session.dataSendToMe(ServerResponse.speak(session.actor, { kind: 0, text: "This merchant is not trading right now." }));
    session.dataSendToMe(ServerResponse.actionFailed());
}

function openMerchantTradeWindow(session, merchant, { nativeSell = false } = {}) {
    const store = merchant.fetchPrivateStore && merchant.fetchPrivateStore();
    if (!store || !store.items || store.items.length === 0) {
        sendNotTrading(session);
        return;
    }

    TradeService.refreshStorePrices(store, session.actor);
    store.revision = Math.max(1, Number(store.revision || 1));
    session.activeAdminShop = null;
    session.activeNpcShop = null;
    session.activeNpcSellShop = null;
    session.activeMerchantTrade = {
        merchant,
        store,
        revision: store.revision,
        packageSale: store.packageSale === true,
        prices: Object.fromEntries(TradeService.nativeStoreItems(store).map((line) => [Number(line.selfId), Number(line.price)]))
    };
    session.viewedPrivateStoreSeller = merchant;

    if (store.storeType === 1) {
        const useNativeSell = nativeSell || store.nativePlayerStore === true || store.kind === 'player';
        session.dataSendToMe(useNativeSell
            ? ServerResponse.privateStoreListSell(merchant, session.actor)
            : ServerResponse.purchaseList(
                merchantPurchaseItems(store),
                session.actor.backpack.fetchTotalAdena()
            ));
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    if (store.storeType === 3) {
        const rows = merchantDemandRows(session.actor, store);
        session.activeMerchantTrade.saleQuotes = new Map(rows.map(row => [row.item.fetchId(),
            { selfId: row.item.fetchSelfId(), price: row.price, amount: row.amount }]));
        // Finish the interaction before opening WTB so the C4 client can move
        // while keeping the buyer targeted, as with manufacture windows.
        session.dataSendToMe(ServerResponse.actionFailed());
        session.dataSendToMe(ServerResponse.privateStoreListBuy(
            merchant,
            rows,
            session.actor.backpack.fetchTotalAdena()
        ));
    }
}

function privateStoreTitle(actor) {
    return actor.fetchPrivateStore?.()?.title || actor.fetchTitle() || '';
}

function sendPrivateStoreMessage(session, actor) {
    const storeType = actor.fetchPrivateStoreType?.();
    const title = privateStoreTitle(actor);
    if (storeType === 3) {
        session.dataSendToMe(ServerResponse.privateStoreBuyMsg(actor, title));
    } else if (storeType === 1) {
        session.dataSendToMe(ServerResponse.privateStoreMsg(actor, title));
    } else if (storeType === 5) {
        session.dataSendToMe(ServerResponse.recipeShopMsg(actor));
    }
}

function openManufactureWindow(session, crafter) {
    session.viewedPrivateStoreSeller = crafter;
    // C4 treats a manufacture list as an interaction, not a store-state update.
    // Finish that interaction before opening the list so selecting another target
    // is not blocked by the client after the window is closed.
    session.dataSendToMe(ServerResponse.actionFailed());
    session.dataSendToMe(ServerResponse.recipeShopSellList(crafter, session.actor));
}

function changeSelection(actor, targetId) {
    actor.selectionGeneration = (Number(actor.selectionGeneration) || 0) + 1;
    actor.automation?.cancelPlayerInteractApproach?.(actor);
    actor.setDestId(targetId);
}

function canInteractWithStore(actor, { requireStanding = false } = {}) {
    if (actor.isDead?.() || actor.state?.fetchDead?.()) return false;
    if (Number(actor.fetchPrivateStoreType?.() || 0) !== 0) return false;
    if (!invoke('GameServer/Effects/EffectRestrictions').canUseBasicAction(actor)) return false;
    if (requireStanding && actor.state?.fetchSeated?.() === true) return false;
    return true;
}

function interactWithStore(session, actor, merchant, isCurrent, openCallback) {
    if (!isCurrent() || session.characterLeaving || session.socket?.destroyed) return;
    if (!canInteractWithStore(actor)) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }
    if (AttackRange.distance2d(actor, merchant) <= PRIVATE_STORE_INTERACT_RANGE) {
        openCallback();
        return;
    }
    if (!canInteractWithStore(actor, { requireStanding: true }) || !actor.automation?.scheduleAction) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }
    actor.automation.scheduleAction(session, actor, merchant, PRIVATE_STORE_INTERACT_RANGE, () => {
        if (!isCurrent() || session.characterLeaving || session.socket?.destroyed) return;
        if (!canInteractWithStore(actor)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }
        if (Number(actor.fetchDestId?.()) !== Number(merchant.fetchId())) return;
        if (AttackRange.distance2d(actor, merchant) > PRIVATE_STORE_INTERACT_RANGE) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }
        openCallback();
    }, { action: 'interact' });
}

function select(session, actor, data) {
    if (require('../../Siege/Thrones').select(session, actor, data.id)) return;
    const Generics = invoke(path.actor);
    const moveGeneration = Number(actor.moveRequestGeneration || 0);
    const selectionGeneration = Number(actor.selectionGeneration || 0);
    const isCurrent = () => session.actor === actor
        && Number(actor.moveRequestGeneration || 0) === moveGeneration
        && Number(actor.selectionGeneration || 0) === selectionGeneration;
    // AI target refreshes are not client double-clicks. Combat planners
    // choose whether to cast, finish with a weapon, or hold their attack.
    const selectionOnly = session?.constructor?.name === 'BotSession'
        || String(session?.accountId || '').startsWith('bot_');
    if (selectionOnly && Number(actor.fetchDestId()) === Number(data.id)) return;

    if (actor.fetchId() === data.id) { // Click on self
        changeSelection(actor, actor.fetchId());
        session.dataSendToMe(ServerResponse.destSelected(actor.fetchDestId()));
        session.dataSendToMe(ServerResponse.relationChanged(actor));
        return;
    }

    const afkProjection = invoke('GameServer/AfkTrade/AfkTradeService').findProjection(data.id);
    if (afkProjection) {
        const merchant = afkProjection.actor;
        if (merchant.fetchId() !== actor.fetchDestId()) {
            changeSelection(actor, merchant.fetchId());
            session.dataSendToMe(ServerResponse.destSelected(actor.fetchDestId()));
            session.dataSendToMe(ServerResponse.relationChanged(merchant));
            return;
        }
        const initialStoreType = Number(merchant.fetchPrivateStoreType?.() || 0);
        if (initialStoreType && !OPEN_STORE_TYPES.has(initialStoreType)) {
            sendNotTrading(session);
            return;
        }
        interactWithStore(session, actor, merchant, isCurrent, () => {
            const liveProjection = invoke('GameServer/AfkTrade/AfkTradeService').findProjection(merchant.fetchId());
            if (!liveProjection) {
                sendNotTrading(session);
                return;
            }
            if (AttackRange.distance2d(actor, liveProjection.actor) > PRIVATE_STORE_INTERACT_RANGE) {
                session.dataSendToMe(ServerResponse.actionFailed());
                return;
            }
            sendPrivateStoreMessage(session, liveProjection.actor);
            openMerchantTradeWindow(session, liveProjection.actor);
        });
        return;
    }

    // Check BotManager sessions first (bots may not be in World.user.sessions)
    const BotManager = invoke('GameServer/Bot/BotManager');
    const botSession = BotManager.sessions.find(s => Number(s.actor?.fetchId()) === Number(data.id));

    if (botSession) {
        const user = botSession.actor;
        invoke('GameServer/Bot/BotAI').promoteForPlayerInteraction(botSession, 'player_selected', session);
        if (user.fetchId() !== actor.fetchDestId()) { // First click on bot
            changeSelection(actor, user.fetchId());
            session.dataSendToMe(ServerResponse.destSelected(actor.fetchDestId()));
            session.dataSendToMe(ServerResponse.relationChanged(user));
            return;
        }
        // Second click on bot
        if (user.fetchPrivateStoreType && user.fetchPrivateStoreType() !== 0) {
            if (!OPEN_STORE_TYPES.has(Number(user.fetchPrivateStoreType()))) {
                sendNotTrading(session);
                return;
            }
            interactWithStore(session, actor, user, isCurrent, () => {
                const storeType = Number(user.fetchPrivateStoreType?.() || 0);
                if (!BotManager.sessions.includes(botSession) || botSession.actor !== user
                    || user.fetchIsOnline?.() === false || user.isDead?.() || user.state?.fetchDead?.()
                    || !OPEN_STORE_TYPES.has(storeType)) {
                    sendNotTrading(session);
                    return;
                }
                utils.infoWarn('Select', 'Second click on bot "%s" with private store type %d. Plan: %s', user.fetchName(), storeType, botSession.plan);
                session.viewedPrivateStoreSeller = user;
                const isMerchantBot = botSession.plan === 'merchant';
                if (storeType === 5) {
                    openManufactureWindow(session, user);
                } else if (isMerchantBot) {
                    utils.infoSuccess('Select', 'Opening native merchant trade window for bot "%s"', user.fetchName());
                    sendPrivateStoreMessage(session, user);
                    openMerchantTradeWindow(session, user);
                } else if (storeType === 1) {
                    sendPrivateStoreMessage(session, user);
                    openMerchantTradeWindow(session, user, { nativeSell: true });
                } else if (storeType === 3) {
                    sendPrivateStoreMessage(session, user);
                    openMerchantTradeWindow(session, user);
                }
            });
            return;
        }
        // A configured merchant with its store closed (restocking) is not a target.
        if (botSession.plan === 'merchant') {
            sendNotTrading(session);
            return;
        }
        Generics.attackRequest(session, actor, data);
        return;
    }

    // Fallback to World lookups for non-bot entities
    World.fetchNpc(data.id).then((npc) => {
        if (session.actor !== actor) return;
        // Another AI pass can select this target while the lookup is pending.
        if (selectionOnly && Number(actor.fetchDestId()) === Number(npc.fetchId())) return;
        if (npc.fetchId() !== actor.fetchDestId()) { // First click on a Creature
            changeSelection(actor, npc.fetchId());
            session.dataSendToMe(ServerResponse.destSelected(actor.fetchDestId(), actor.fetchLevel() - npc.fetchLevel()));
            actor.statusUpdateVitals(npc);
        }
        else { // Second click on same Creature
            if (!isCurrent()) return;
            if (npc.fetchIsSummon?.() === true && Number(npc.fetchOwnerId?.()) === Number(actor.fetchId())) {
                SummonControl.showStatusWindow(session, actor, npc);
                return;
            }

            Generics.attackRequest(session, actor, data);
        }
    }).catch(() => {
        World.fetchItem(data.id).then(() => {
            if (isCurrent()) Generics.pickupRequest(session, actor, data);
        }).catch(() => {
            World.fetchUser(data.id).then((user) => {
                if (session.actor !== actor) return;
                if (selectionOnly && Number(actor.fetchDestId()) === Number(user.fetchId())) return;
                if (user.fetchId() !== actor.fetchDestId()) { // First click on a User
                    changeSelection(actor, user.fetchId());
                    session.dataSendToMe(ServerResponse.destSelected(actor.fetchDestId()));
                    session.dataSendToMe(ServerResponse.relationChanged(user));
                }
                else { // Second click on same User
                    if (!isCurrent()) return;
                    if (user.fetchPrivateStoreType && user.fetchPrivateStoreType() !== 0) {
                        if (!OPEN_STORE_TYPES.has(Number(user.fetchPrivateStoreType()))) {
                            sendNotTrading(session);
                            return;
                        }
                        interactWithStore(session, actor, user, isCurrent, () => {
                            const storeType = Number(user.fetchPrivateStoreType?.() || 0);
                            if (user.fetchIsOnline?.() === false || user.isDead?.() || user.state?.fetchDead?.()
                                || !OPEN_STORE_TYPES.has(storeType)) {
                                sendNotTrading(session);
                                return;
                            }
                            session.viewedPrivateStoreSeller = user;
                            if (storeType === 1) {
                                sendPrivateStoreMessage(session, user);
                                openMerchantTradeWindow(session, user, { nativeSell: true });
                            } else if (storeType === 3) {
                                sendPrivateStoreMessage(session, user);
                                openMerchantTradeWindow(session, user);
                            } else if (storeType === 5) {
                                openManufactureWindow(session, user);
                            }
                        });
                        return;
                    }
                    Generics.attackRequest(session, actor, data);
                }
            }).catch(() => {
                if (!isCurrent()) return;
                // C4 keeps a clicked object's Action pending until the server
                // answers. A stale ground object must not lock client input.
                session.dataSendToMe(ServerResponse.actionFailed());
                session.dataSendToMe(ServerResponse.deleteOb(data.id));
                utils.infoWarn('GameServer', 'unknown World Id %d', data.id);
            });
        });
    });
}

module.exports = select;
