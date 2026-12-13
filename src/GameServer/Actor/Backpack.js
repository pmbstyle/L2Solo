const SkillRankIndex = require('../Skills/SkillRankIndex');
const BeginnerShots = require('../Items/C4BeginnerShots');
const { ITEM: { seal: CLAN_AMBITION_SEAL } } = require('../Clan/ClanAmbitionRules');
const DiagnosticConfig = invoke('GameServer/Bot/Population/PopulationConfig');
const ConsumptionDiagnostics = require('../Bot/Economy/ConsumptionDiagnostics');
const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const ServerResponse = invoke('GameServer/Network/Response');
const BackpackModel  = invoke('GameServer/Model/Backpack');
const SkillModel     = invoke('GameServer/Model/Skill');
const Item           = invoke('GameServer/Item/Item');
const Npc            = invoke('GameServer/Npc/Npc');
const DataCache      = invoke('GameServer/DataCache');
const ConsoleText    = invoke('GameServer/ConsoleText');
const World          = invoke('GameServer/World/World');
const Database       = invoke('Database');
const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
const ShotStock      = invoke('GameServer/Inventory/ShotStock');
const SkillEffects   = invoke('GameServer/Skills/C4SkillEffects');
const C4ItemSkills   = invoke('GameServer/Items/C4ItemSkills');
const C4ExtractableItems = invoke('GameServer/Items/C4ExtractableItems');
const C4EnchantScrolls = invoke('GameServer/Items/C4EnchantScrolls');
const EnchantLimits  = invoke('GameServer/EnchantLimits');
const C4EquipmentItemSkills = invoke('GameServer/Items/C4EquipmentItemSkills');
const C4ArmorSets = invoke('GameServer/Items/C4ArmorSets');
const C4UtilityItems = invoke('GameServer/Items/C4UtilityItems');
const C4RecipeItems  = invoke('GameServer/Items/C4RecipeItems');
const C4MercTickets  = invoke('GameServer/Items/C4MercTickets');
const C4BeastItems   = invoke('GameServer/Items/C4BeastItems');
const C4SkillRules   = invoke('GameServer/Skills/C4SkillRules');
const ItemSlot        = invoke('GameServer/Item/ItemSlot');
const ManorData      = invoke('GameServer/Manor/ManorData');
const SpeckMath      = invoke('GameServer/SpeckMath');
const BotEventJournal = invoke('GameServer/Bot/AI/BotEventJournal');
const ToggleSkills    = invoke('GameServer/Skills/ToggleSkills');
const CommonCraftSkills = invoke('GameServer/Crafting/CommonCraftSkills');

const FISHING_ROD_GRADES = {
    6529: 'none',
    6530: 'D',
    6531: 'C',
    6532: 'B',
    6533: 'A',
    6534: 'S',
    7560: 'none'
};

function recordEquipmentEvent(session, item, action) {
    const Events = require('../Clan/ClanReviewEvents'), clanId = session?.actor?.fetchClanId?.();
    if (Events.tracks(clanId, item?.fetchSelfId?.())) Events.changed(clanId, 'member_gear');
    if (!session?.accountId?.startsWith?.('bot_') || !item) return;
    invoke('GameServer/Bot/Population/BotLifeState').notifyNearFacts(session, 'equip'); // lazy: cycle BotLifeState loads Backpack at its top.
    BotEventJournal.record({
        botId: session.actor?.fetchId?.(),
        eventType: action === 'equip' ? 'equipment_change' : 'equipment_removed',
        summary: `${session.actor?.fetchName?.() || 'Bot'} ${action === 'equip' ? 'equipped' : 'unequipped'} ${item.fetchName?.() || 'an item'}.`,
        weight: 2,
        dedupeKey: `${action}:${session.actor?.fetchId?.()}:${item.fetchSelfId?.()}:${item.fetchSlot?.()}`,
        coalesceWindowMs: 15000,
        meta: { selfId: item.fetchSelfId?.(), slot: item.fetchSlot?.(), action }
    });
}

const MANUFACTURE_STORE_TYPES = [5, 6];
const MIN_INT32 = -0x80000000;
const MAX_INT32 = 0x7fffffff;
const MAX_DROP_DISTANCE = 150;
const MAX_DROP_Z_DELTA = 50;

function isValidInt32(value) {
    return Number.isSafeInteger(value) && value >= MIN_INT32 && value <= MAX_INT32;
}

function finiteActorCoord(raw) {
    if (raw === null || raw === '' || typeof raw === 'boolean') return null;
    const value = Number(raw);
    return Number.isFinite(value) ? value : null;
}

function isNonStackableItem(item) {
    if (item.fetchStackable?.()) return false;
    if (item.isWearable?.()) return true;
    if (item.model && item.model.stackable === undefined) {
        const template = ItemTemplateIndex.find(DataCache.items, item.fetchSelfId?.());
        if (template) return template.etc?.stackable !== true;
        return false;
    }
    return true;
}

function validatedOwnedAmount(item, amount) {
    if (!item || item.fetchPetLocked?.()) return 0;
    const owned = item.fetchAmount?.();
    if (!Number.isSafeInteger(owned) || owned < 1 || amount > owned) return 0;
    if (amount !== 1 && isNonStackableItem(item)) return 0;
    return owned;
}

// Failures the bag refuses instead of acting on the wrong character. Each
// reason is logged once and counted (Backpack.refusals()).
const refusals = {};
function refuse(reason, detail) {
    refusals[reason] = (refusals[reason] || 0) + 1;
    if (refusals[reason] === 1) utils.infoWarn('Backpack', 'refused %s (%s); later ones are counted, not logged', reason, detail);
}

function canComputeLoad(backpack) {
    if (typeof backpack?.fetchTotalLoad !== 'function') return false;
    const items = typeof backpack.fetchItems === 'function' ? backpack.fetchItems() : backpack.items;
    return !Array.isArray(items) || items.every((entry) => typeof entry?.fetchMass === 'function');
}

function syncActorLoad(session, backpack) {
    const actor = session?.actor;
    if (!actor) return;
    if (typeof actor.statusUpdateVitals === 'function') {
        if (!canComputeLoad(actor.backpack || backpack)) return;
        actor.statusUpdateVitals(actor);
    } else if (typeof actor.setLoad === 'function' && canComputeLoad(backpack)) {
        actor.setLoad(backpack.fetchTotalLoad());
    }
}

class Backpack extends BackpackModel {
    static refusals() {
        return { ...refusals };
    }

    constructor(data) {
        // Parent inheritance
        super(data.paperdoll);
        // The character this bag belongs to. Its stack changes are saved
        // under this id, whoever the session shows by the time they land.
        this.ownerId = Number(data.id) || 0;

        data.items.forEach((item) => {
            this.insertItem(item.id, item.selfId, item);
        });
    }

    insertItem(id, selfId, item = {}) { // TODO: Price still 0 with admin shop
        DataCache.fetchItemFromSelfId(selfId, (itemDetails) => {
            if (item.slot) delete itemDetails.etc.slot; this.items.push(new Item(id, {
                ...item, ...utils.crushOb(itemDetails)
            }));
            this.inventoryRevision = Number(this.inventoryRevision || 0) + 1;
            Item.bindInventory(this);
            this.onInventoryChange?.(selfId);
        });
    }

    deleteItem(session, id, amount, callback = () => {}, diagnosticReason = null, { alreadyPersisted = false } = {}) {
        if (!session?.actor || session.actor.isDead?.()) {
            return false;
        }
        if (!Number.isSafeInteger(amount) || amount < 1) {
            return false;
        }

        let deleted = false;
        this.fetchItem(id, (item) => {
            const owned = validatedOwnedAmount(item, amount);
            if (!owned) return;
            const total = owned - amount;
            const diagnosticBefore = diagnosticReason && DiagnosticConfig.developerDiagnostics === true && session?.accountId?.startsWith?.('bot_') ? owned : null;
            this.inventoryRevision = Number(this.inventoryRevision || 0) + 1;
            if (!this.ownerId && session?.persistenceMode !== 'ephemeral') {
                refuse('unowned_bag_write', `item ${item.fetchSelfId()}`);
            }
            if (total > 0) {
                // Update memory state instantly
                item.setAmount(total);
                session.dataSendToMe(ServerResponse.itemsList(this.fetchItems()));
                syncActorLoad(session, this);
                if (diagnosticBefore !== null) ConsumptionDiagnostics.hot(session, item.fetchSelfId(), diagnosticBefore, total, diagnosticReason);
                callback(item.fetchSelfId());

                if (!alreadyPersisted && session?.persistenceMode !== 'ephemeral') {
                    CharacterWriteQueue.itemAmount(this.ownerId, item.fetchId(), total);
                }
            }
            else {
                const wasEquipped = item.fetchEquipped();
                const setSkillsBefore = wasEquipped ? C4ArmorSets.skillIds(session.actor).join(',') : '';
                if (wasEquipped) {
                    // Normalize legacy duplicate rows just like an explicit
                    // unequip, including durable removal of their equip flags.
                    this.unequipGear(session, item.fetchSlot(), { syncToggles: false });
                }
                // Update memory state instantly
                this.items = this.fetchItems().filter((ob) => ob.fetchId() !== id);
                Item.bindInventory(this);
                this.onInventoryChange?.(item.fetchSelfId());
                if (wasEquipped) {
                    // Deleting or dropping worn gear must clear its stats and
                    // visual state just like an explicit unequip.
                    invoke(path.actor).calculateStats(session, session.actor);
                    this.refreshEquipmentSkills(session, setSkillsBefore);
                    session.dataSendToMe(ServerResponse.userInfo(session.actor));
                    session.dataSendToOthers(ServerResponse.charInfo(session.actor), session.actor);
                }
                session.dataSendToMe(ServerResponse.itemsList(this.fetchItems()));
                if (!wasEquipped) syncActorLoad(session, this);
                if (diagnosticBefore !== null) ConsumptionDiagnostics.hot(session, item.fetchSelfId(), diagnosticBefore, 0, diagnosticReason);
                callback(item.fetchSelfId());

                if (!alreadyPersisted && session?.persistenceMode !== 'ephemeral') {
                    CharacterWriteQueue.itemAmount(this.ownerId, item.fetchId(), 0);
                }
            }
            deleted = true;
        });
        return deleted;
    }

    consumeSoulshot(session, callback = () => {}, selfId = null) {
        if (session.actor.isDead()) {
            return callback(false);
        }

        const plan = ShotStock.planForActorKind('soulshot', session.actor);

        const found = this.items.find(item => item.fetchSelfId() === (selfId || plan.selfId));
        const cost = invoke('GameServer/Items/C4WeaponSA').soulshotCost(this.fetchEquippedWeapon());
        if (cost > 0 && found && found.fetchAmount() >= cost) {
            const diagnosticBefore = DiagnosticConfig.developerDiagnostics === true && session?.accountId?.startsWith?.('bot_') ? found.fetchAmount() : null;
            this.deleteItem(session, found.fetchId(), cost, () => {
                if (diagnosticBefore !== null) ConsumptionDiagnostics.hot(session, found.fetchSelfId(), diagnosticBefore, diagnosticBefore - cost, 'soulshot');
                callback(true, this.shotChargeInfo(found.fetchSelfId()));
            });
        } else {
            callback(false);
        }
    }

    consumeSpiritshot(session, callback = () => {}, kind = 'spiritshot', selfId = null) {
        if (session.actor.isDead()) {
            return callback(false);
        }

        const plan = ShotStock.planForActorKind(kind, session.actor);

        const found = this.items.find(item => item.fetchSelfId() === (selfId || plan.selfId));
        const cost = this.fetchShotCost('spiritshot');
        if (cost > 0 && found && found.fetchAmount() >= cost) {
            const diagnosticBefore = DiagnosticConfig.developerDiagnostics === true && session?.accountId?.startsWith?.('bot_') ? found.fetchAmount() : null;
            this.deleteItem(session, found.fetchId(), cost, () => {
                if (diagnosticBefore !== null) ConsumptionDiagnostics.hot(session, found.fetchSelfId(), diagnosticBefore, diagnosticBefore - cost, 'spiritshot');
                callback(true, this.shotChargeInfo(found.fetchSelfId()));
            });
        } else {
            callback(false);
        }
    }

    shotChargeInfo(selfId) {
        const itemSkill = C4ItemSkills.resolve(selfId);
        return {
            selfId,
            skillId: itemSkill?.skillId || (ShotStock.SPIRITSHOT_IDS.includes(selfId) ? 2047 : 2039),
            blessedSpiritshot: ShotStock.BLESSED_SPIRITSHOT_IDS.includes(selfId)
        };
    }

    isAutoShotEnabled(actor, kind) {
        return !!this.fetchAutoShot(actor, kind);
    }

    fetchAutoShot(actor, kind) {
        if (actor.session?.botSession === true) ShotStock.refreshAutoShot(actor);
        const enabled = actor.autoSoulshots;
        if (!enabled) return null;
        for (const selfId of enabled) {
            if (ShotStock.isCompatibleWithActor(kind, selfId, actor)) return selfId;
        }
        return null;
    }

    fetchAutoSpiritshot(actor) {
        for (const kind of ['spiritshot', 'blessedSpiritshot']) {
            const selfId = this.fetchAutoShot(actor, kind);
            if (selfId) return { kind, selfId };
        }
        return null;
    }

    fetchAutoSpiritshotKind(actor) {
        return this.fetchAutoSpiritshot(actor)?.kind || null;
    }

    dropItem(session, id, amount, locX, locY, locZ) {
        if (!Number.isSafeInteger(amount) || amount < 1 || amount > MAX_INT32) return false;
        if (!isValidInt32(locX) || !isValidInt32(locY) || !isValidInt32(locZ)) return false;
        if (!session?.actor || session.actor.isDead?.()) return false;
        const actorX = finiteActorCoord(session.actor.fetchLocX?.());
        const actorY = finiteActorCoord(session.actor.fetchLocY?.());
        const actorZ = finiteActorCoord(session.actor.fetchLocZ?.());
        if (actorX === null || actorY === null || actorZ === null) return false;
        const dx = locX - actorX;
        const dy = locY - actorY;
        const dz = Math.abs(locZ - actorZ);
        if ((dx * dx) + (dy * dy) > MAX_DROP_DISTANCE * MAX_DROP_DISTANCE || dz > MAX_DROP_Z_DELTA) return false;
        const item = this.fetchItemRaw(id);
        if (!validatedOwnedAmount(item, amount)) return false;
        const selfId = item.fetchSelfId?.();
        if (selfId === CLAN_AMBITION_SEAL || BeginnerShots.isRestricted(selfId) ||
            require('../Siege/CastleServices').isRegalia(selfId)) return false;
        const petData = item.fetchPetData?.();
        const enchant = isNonStackableItem(item) ? EnchantLimits.levelOf(item) : 0;
        let dropped = false;
        this.deleteItem(session, id, amount, (deletedSelfId) => {
            dropped = true;
            World.spawnItem(session, deletedSelfId, amount, {
                locX: locX,
                locY: locY,
                locZ: locZ,
                ...(enchant > 0 ? { enchant } : {}),
                ...(petData ? { petData } : {})
            });
        });
        return dropped;
    }

    updateAmount(id, amount) {
        this.fetchItem(id, (item) => {
            if (item.fetchAmount() !== amount) this.inventoryRevision = Number(this.inventoryRevision || 0) + 1;
            item.setAmount(amount);
        });
    }

    useItem(session, id) {
        this.fetchItem(id, (item) => {
            if (C4MercTickets.resolve(item.fetchSelfId())) {
                const actor = session.actor;
                const fail = error => {
                    if (session.actor === actor && !session.characterLeaving) {
                        session.dataSendToMe(ServerResponse.speak(actor, { kind: 0, text: error.message }));
                    }
                };
                try { require('../Siege/CastleServices').placeMercenary(session, item).catch(fail); }
                catch (error) { fail(error); }
                return;
            }
            if (item.isWearable()) {
                if (item.fetchEquipped()) {
                    this.unequipGear(session, item.fetchSlot());
                    return;
                }
                const castle = require('../Siege/CastleServices');
                if (castle.isRegalia(item.fetchSelfId()) && !castle.canWearRegalia(session.actor, item.fetchSelfId())) return;
                if (invoke('GameServer/Pets/PetInventory').gear[item.fetchSelfId()]) return;
                const slot = ItemSlot.slotFor(item);
                if (slot !== item.fetchSlot()) item.setSlot(slot);
                this.equipGear(session, item);
            }
            else {
                const shotKind = ShotStock.kindForSelfId(item.fetchSelfId());
                if (shotKind) {
                    if (!ShotStock.isCompatibleWithActor(shotKind, item.fetchSelfId(), session.actor)) return;
                    if ((shotKind === 'soulshot' && session.actor.soulshotLoaded) ||
                        (shotKind !== 'soulshot' && session.actor.spiritshotLoaded)) return;
                    const charge = (success, shot = {}) => {
                        if (!success) return;
                        if (shotKind === 'soulshot') session.actor.soulshotLoaded = true;
                        else {
                            session.actor.spiritshotLoaded = true;
                            session.actor.blessedSpiritshotLoaded = !!shot.blessedSpiritshot;
                        }
                        session.dataSendToMeAndOthers(
                            ServerResponse.skillStarted(session.actor, session.actor.fetchId(), {
                                fetchSelfId: () => shot.skillId,
                                fetchCalculatedHitTime: () => 0,
                                fetchReuseTime: () => 0
                            }),
                            session.actor
                        );
                    };
                    if (shotKind === 'soulshot') this.consumeSoulshot(session, charge, item.fetchSelfId());
                    else this.consumeSpiritshot(session, charge, shotKind, item.fetchSelfId());
                    return;
                }

                const beastItem = C4BeastItems.resolve(item.fetchSelfId());
                if (beastItem && this.useBeastItem(session, item, beastItem)) {
                    return;
                }

                const utilityItem = C4UtilityItems.resolve(item.fetchSelfId());
                if (utilityItem && this.useUtilityItem(session, item, utilityItem)) {
                    return;
                }

                const recipeItem = C4RecipeItems.resolve(item.fetchSelfId());
                if (recipeItem && this.useRecipeItem(session, id, recipeItem)) {
                    return;
                }

                const extractableItem = C4ExtractableItems.resolve(item.fetchSelfId());
                if (extractableItem && this.useExtractableItem(session, id, extractableItem)) {
                    return;
                }

                const enchantScroll = C4EnchantScrolls.resolve(item.fetchSelfId());
                if (enchantScroll && this.useEnchantScrollItem(session, item, enchantScroll)) {
                    return;
                }

                const itemSkill = C4ItemSkills.resolve(item.fetchSelfId());
                if (itemSkill && this.useSkillItem(session, id, itemSkill)) {
                    return;
                }

                // Tattoo dyes open the class symbol window, mirroring the RequestHennaList flow.
                const HennaService = invoke('GameServer/Henna/HennaService');
                if (HennaService.isTattooDye(item.fetchSelfId())) {
                    HennaService.sendHennaList(session);
                    return;
                }

                utils.infoWarn('GameServer', 'unhandled item action');
            }
        });
    }

    useRecipeItem(session, id, recipeItem) {
        if (MANUFACTURE_STORE_TYPES.includes(Number(session.actor.fetchPrivateStoreType?.() || 0))) {
            return true;
        }

        if (this.hasRecipe(session.actor, recipeItem.recipeId)) {
            return true;
        }

        const craftLevel = recipeItem.type === 'dwarven'
            ? this.fetchDwarvenCraftLevel(session.actor)
            : this.fetchCommonCraftLevel(session.actor);

        if (craftLevel < recipeItem.level) {
            return true;
        }

        this.deleteItem(session, id, 1, () => {
            this.registerRecipe(session.actor, recipeItem);
        });
        return true;
    }

    useBeastItem(session, item, beastItem) {
        if (beastItem.handler === 'BeastSpice') {
            return this.useBeastSpiceItem(session, item, beastItem);
        }

        if (beastItem.handler === 'BeastSoulShot' || beastItem.handler === 'BeastSpiritShot') {
            return this.useBeastShotItem(session, item, beastItem);
        }

        return false;
    }

    useBeastSpiceItem(session, item, beastItem) {
        const skill = this.buildItemSkill(beastItem);
        const target = this.fetchSelectedNpcTarget(session);
        if (!skill || !this.canFeedBeastTarget(session.actor, target, skill)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return true;
        }

        if (session.actor.state.fetchCasts()) {
            return true;
        }

        return this.castItemSkill(session, target, skill, () => {
            if (session.actor.isDead() || !this.canFeedBeastTarget(session.actor, target, skill)) {
                return;
            }

            this.deleteItem(session, item.fetchId(), beastItem.consumeCount || 1, () => {
                target.feedBeast?.(session.actor, item.fetchSelfId());
            });
        });
    }

    useBeastShotItem(session, item, beastItem) {
        const pet = this.fetchActivePet(session);
        if (!pet || this.isPetDead(pet)) {
            return true;
        }

        if (beastItem.handler === 'BeastSoulShot' && this.fetchPetShotCharge(pet, 'soulshot')) {
            return true;
        }

        if (beastItem.blessed && session.actor.isInOlympiadMode?.()) {
            return true;
        }

        const cost = this.fetchPetShotCost(pet, beastItem.charge);
        if (cost <= 0 || item.fetchAmount() < cost) {
            return true;
        }

        const skill = this.buildItemSkill(beastItem);
        this.deleteItem(session, item.fetchId(), cost, () => {
            this.setPetShotCharge(pet, beastItem.charge, beastItem.blessed);
            if (skill) {
                session.dataSendToMeAndOthers(ServerResponse.skillStarted(pet, pet.fetchId(), skill), pet);
            }
        });
        return true;
    }

    fetchActivePet(session) {
        return session.actor.fetchPet?.()
            || session.actor.getPet?.()
            || session.actor.pet
            || session.actor.summon
            || session.pet
            || session.summon
            || null;
    }

    isPetDead(pet) {
        return pet.isDead?.() === true || pet.state?.fetchDead?.() === true;
    }

    fetchPetShotCost(pet, charge) {
        const value = charge === 'spiritshot'
            ? pet.fetchSpiritShotsPerHit?.() ?? pet.getSpiritShotsPerHit?.() ?? pet.spiritShotsPerHit
            : pet.fetchSoulShotsPerHit?.() ?? pet.getSoulShotsPerHit?.() ?? pet.soulShotsPerHit;
        return Math.max(1, Number(value) || 1);
    }

    fetchPetShotCharge(pet, charge) {
        const value = charge === 'spiritshot'
            ? pet.fetchChargedSpiritShot?.() ?? pet.getChargedSpiritShot?.() ?? pet.chargedSpiritShot
            : pet.fetchChargedSoulShot?.() ?? pet.getChargedSoulShot?.() ?? pet.chargedSoulShot;
        return !!value;
    }

    setPetShotCharge(pet, charge, blessed = false) {
        if (charge === 'spiritshot') {
            pet.setChargedSpiritShot?.(blessed ? 'blessed' : true);
            pet.chargedSpiritShot = blessed ? 'blessed' : true;
            return;
        }

        pet.setChargedSoulShot?.(true);
        pet.chargedSoulShot = true;
    }

    canFeedBeastTarget(actor, target, skill) {
        if (!target || target === actor) {
            return false;
        }
        if (target.isFeedableBeast?.() !== true && target.fetchFeedableBeast?.() !== true && target.feedableBeast !== true) {
            return false;
        }
        return this.isInSkillRange(actor, target, skill);
    }

    fetchRecipeBook(actor, type) {
        const property = type === 'dwarven' ? 'dwarvenRecipes' : 'commonRecipes';
        const store = actor.model || actor;
        if (!Array.isArray(store[property])) {
            store[property] = [];
        }
        return store[property];
    }

    hasRecipe(actor, recipeId) {
        return ['dwarven', 'common'].some((type) => (
            this.fetchRecipeBook(actor, type).some((recipe) => Number(recipe.recipeId) === Number(recipeId))
        ));
    }

    registerRecipe(actor, recipeItem) {
        const recipe = {
            recipeId: recipeItem.recipeId,
            recipeItemId: recipeItem.recipeItemId,
            level: recipeItem.level,
            productId: recipeItem.productId,
            productCount: recipeItem.productCount,
            successRate: recipeItem.successRate,
            mpCost: recipeItem.mpCost
        };
        this.fetchRecipeBook(actor, recipeItem.type).push(recipe);
        Database.setCharacterRecipe(actor.fetchId(), recipe.recipeId, recipeItem.type).then(() => {
            invoke('GameServer/Bot/Economy/CraftWorkshopService').recipesChanged(actor.fetchId());
        }).catch((error) => {
            utils.infoWarn('Crafting', 'failed to persist recipe %d for %s: %s', recipe.recipeId, actor.fetchName?.() || actor.fetchId(), error.message || error);
        });
    }

    fetchDwarvenCraftLevel(actor) {
        const createItem = actor.skillset?.fetchSkill?.(172);
        if (createItem?.fetchLevel) {
            return createItem.fetchLevel();
        }
        if (typeof actor.fetchDwarvenCraftLevel === 'function') {
            return Number(actor.fetchDwarvenCraftLevel()) || 0;
        }
        return actor.fetchIsCrafter?.() ? 1 : 0;
    }

    fetchCommonCraftLevel(actor) {
        if (typeof actor.fetchCommonCraftLevel === 'function') {
            return Number(actor.fetchCommonCraftLevel()) || 0;
        }
        const createCommonItem = actor.skillset?.fetchSkill?.(1320);
        if (createCommonItem?.fetchLevel) {
            return createCommonItem.fetchLevel();
        }
        return CommonCraftSkills.levelForCharacter(actor.fetchLevel?.());
    }

    useExtractableItem(session, id, extractableItem) {
        const products = C4ExtractableItems.rollProducts(extractableItem);
        this.deleteItem(session, id, 1, () => {
            products.forEach((item) => {
                World.purchaseItem(session, item.selfId, item.amount);
            });
        });
        return true;
    }

    useEnchantScrollItem(session, item, enchantScroll) {
        if (session.actor.state.fetchCasts()) {
            return true;
        }

        session.activeEnchantItem = {
            itemId: item.fetchId(),
            selfId: item.fetchSelfId(),
            enchantScroll
        };
        session.dataSendToMe(ServerResponse.chooseInventoryItem(item.fetchSelfId()));
        return true;
    }

    useUtilityItem(session, item, utilityItem) {
        switch (utilityItem.handler) {
            case 'WorldMap':
                session.dataSendToMe(ServerResponse.showMap(item.fetchSelfId()));
                return true;
            case 'Calculator':
                session.dataSendToMe(ServerResponse.showCalculator(item.fetchSelfId()));
                return true;
            case 'RollingDice':
                session.dataSendToMeAndOthers(
                    ServerResponse.dice(session.actor, item.fetchSelfId(), this.rollDiceNumber()),
                    session.actor
                );
                return true;
            case 'Book':
                session.dataSendToMe(ServerResponse.npcHtml(0, this.fetchBookHtml(item.fetchSelfId())));
                session.dataSendToMe(ServerResponse.actionFailed());
                return true;
            case 'SevenSignsRecord':
                session.dataSendToMe(require('../Events/SevenSigns').status(session.actor));
                return true;
            case 'SpecialXMas':
                session.dataSendToMe(ServerResponse.showXMasSeal(item.fetchSelfId()));
                return true;
            default:
                return false;
        }
    }

    rollDiceNumber() {
        return Math.floor(Math.random() * 6) + 1;
    }

    fetchBookHtml(selfId) {
        const filename = `data/html/help/${selfId}.htm`;
        const htmlPath = this.fetchBookHelpPath(selfId);
        if (!htmlPath) {
            return `<html><body>My Text is missing:<br>${filename}</body></html>`;
        }
        return utils.parseRawFile(htmlPath);
    }

    fetchBookHelpPath(selfId) {
        const candidates = [
            `data/html/help/${selfId}.htm`,
            `data/Html/help/${selfId}.htm`,
            `tmp/vendor/l2j-lisvus/datapack/data/html/help/${selfId}.htm`
        ];
        return candidates.find((filename) => utils.fileExists(filename));
    }

    useSkillItem(session, id, itemSkill) {
        const skill = this.buildItemSkill(itemSkill);
        if (!skill) {
            return false;
        }

        if (session.actor.canUseSkill?.(skill) === false) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return true;
        }

        if (['corpse_player', 'corpse_pet'].includes(skill.fetchTargetKind())) {
            return this.useResurrectionItem(session, id, itemSkill, skill);
        }

        if (itemSkill.handler === 'FishShots') {
            return this.useFishShotItem(session, id, itemSkill, skill);
        }

        if (itemSkill.handler === 'SummonItems') {
            return this.useSummonItem(session, id, itemSkill, skill);
        }

        if (itemSkill.handler === 'PetFood' || skill.fetchSkillType() === C4SkillRules.FEED_PET) {
            return this.usePetFoodItem(session, id, itemSkill, skill);
        }

        if (skill.fetchSkillType() === C4SkillRules.DRAIN_SOUL) {
            return this.useDrainSoulItem(session, id, itemSkill, skill);
        }

        if (skill.fetchSkillType() === C4SkillRules.SOW) {
            return this.useSowingItem(session, id, itemSkill, skill);
        }

        if (skill.fetchSkillType() === C4SkillRules.HARVEST) {
            return this.useHarvestingItem(session, id, itemSkill, skill);
        }

        if (skill.fetchSkillType() === C4SkillRules.CLEANSE && skill.fetchTargetKind() !== 'self') {
            return this.useTargetedCleanseItem(session, id, itemSkill, skill);
        }

        if (skill.fetchTargetKind() !== 'self') {
            return false;
        }

        if (session.actor.state.fetchCasts()) {
            return true;
        }

        const coords = itemSkill.teleport === 'skillCoords' ? this.resolveItemTeleportCoords(session.actor, itemSkill, skill) : null;
        if (itemSkill.teleport === 'skillCoords' && !coords) {
            return true;
        }
        const cast = () => this.castItemSkill(session, session.actor, skill, () => {
            if (session.actor.isDead()) {
                return;
            }
            if (coords) {
                const TeleportTo = invoke('GameServer/Actor/Generics/TeleportTo');
                TeleportTo(session, session.actor, coords);
                return;
            }
            this.applySelfItemSkill(session, skill);
        });
        // C4 (Lisvus ItemSkills, ScrollOfEscape): the item is spent when it
        // is used, before the cast; a cancelled cast does not give it back.
        if (coords || itemSkill.consume) {
            this.deleteItem(session, id, 1, cast, coords ? 'item_skill' : 'potion');
        } else {
            cast();
        }
        return true;
    }

    resolveItemTeleportCoords(actor, itemSkill, skill) {
        if (itemSkill.teleport === 'skillCoords') {
            return skill.fetchTeleportCoords?.() || null;
        }
        return null;
    }

    usePetFoodItem(session, id, itemSkill, skill) {
        if (session.actor.isFlying?.()) {
            this.fetchItem(id, item => require('../Pets/PetMount').feedWyvern(session, item, skill));
            return true;
        }
        const eater = this.fetchPetFoodEater(session);
        if (!eater || !this.canEatPetFood(eater, itemSkill)) {
            return true;
        }

        const feed = Number(skill.fetchSemantic().feed) || 0;
        session.actor.markSkillReuse?.(skill);
        this.deleteItem(session, id, itemSkill.consumeCount || 1, () => {
            this.applyPetFood(eater, feed);
            session.dataSendToMeAndOthers(ServerResponse.skillStarted(eater, eater.fetchId(), skill), eater);
        }, 'item_skill');
        return true;
    }

    fetchPetFoodEater(session) {
        const actor = session.actor;
        if (actor.isPet?.() === true || actor.fetchIsPet?.() === true || actor.petInstance === true) {
            return actor;
        }

        if (actor.isMounted?.() === true || actor.fetchMounted?.() === true || actor.mounted === true) {
            return actor;
        }

        if (actor.pet?.fetchIsPet?.() === true && actor.pet.state?.fetchDead?.() !== true) {
            return actor.pet;
        }

        return null;
    }

    canEatPetFood(eater, itemSkill) {
        if (typeof eater.canEatPetFood === 'function') {
            return eater.canEatPetFood(itemSkill);
        }

        const allowed = itemSkill.foodFor || [];
        const categories = this.fetchPetFoodCategories(eater);
        return allowed.some((category) => categories.includes(category));
    }

    fetchPetFoodCategories(eater) {
        if (Array.isArray(eater.petFoodCategories)) {
            return eater.petFoodCategories;
        }
        if (Array.isArray(eater.fetchPetFoodCategories?.())) return eater.fetchPetFoodCategories();
        if (typeof eater.fetchPetFoodCategories === 'function') {
            return eater.fetchPetFoodCategories() || [];
        }

        const category = eater.fetchPetFoodCategory?.() || eater.petFoodCategory || eater.mountType || eater.kind;
        return category ? [String(category)] : [];
    }

    applyPetFood(eater, feed) {
        if (typeof eater.setCurrentFeed === 'function' && typeof eater.fetchCurrentFeed === 'function') {
            eater.setCurrentFeed(eater.fetchCurrentFeed() + feed);
        } else if (typeof eater.setCurrentFed === 'function' && typeof eater.fetchCurrentFed === 'function') {
            eater.setCurrentFed(eater.fetchCurrentFed() + feed);
        } else {
            eater.currentFeed = (Number(eater.currentFeed) || 0) + feed;
        }
        eater.broadcastStatusUpdate?.();
        eater.statusUpdateVitals?.(eater);
    }

    useFishShotItem(session, id, itemSkill, skill) {
        const weapon = this.fetchEquippedWeapon();
        if (!this.isFishingRod(weapon)) {
            return true;
        }

        if (weapon.model?.chargedFishShot || weapon.chargedFishShot) {
            return true;
        }

        if (this.normalizeGrade(this.fetchFishingRodGrade(weapon)) !== this.normalizeGrade(itemSkill.grade)) {
            return true;
        }

        session.actor.markSkillReuse?.(skill);
        this.deleteItem(session, id, 1, () => {
            if (weapon.model) {
                weapon.model.chargedFishShot = true;
            }
            weapon.chargedFishShot = true;
            session.dataSendToMeAndOthers(ServerResponse.skillStarted(session.actor, session.actor.fetchId(), skill), session.actor);
        }, 'item_skill');
        return true;
    }

    useSummonItem(session, id, itemSkill, skill) {
        if (Number(itemSkill.summonType) === 1) {
            return this.usePetSummonItem(session, id, itemSkill, skill);
        }

        if (Number(itemSkill.summonType) !== 0 || !itemSkill.npcId) {
            return true;
        }

        if (session.actor.state.fetchCasts()) {
            return true;
        }

        session.actor.markSkillReuse?.(skill);
        DataCache.fetchNpcFromSelfId(itemSkill.npcId, (npcData) => {
            const npc = new Npc(World.npc.nextId++, {
                ...utils.crushOb(npcData),
                locX: session.actor.fetchLocX(),
                locY: session.actor.fetchLocY(),
                locZ: session.actor.fetchLocZ(),
                head: session.actor.fetchHead?.() || 0
            });

            this.deleteItem(session, id, itemSkill.consumeCount || 1, () => {
                World.npc.spawns.push(npc);
                World.addNpcToGrid(npc);
                require('../Events/Christmas').trackTree(World, npc);
                session.dataSendToMeAndOthers(ServerResponse.npcInfo(npc), npc);
            }, 'item_skill');
        });

        return true;
    }

    usePetSummonItem(session, id, itemSkill, skill) {
        if (!itemSkill.npcId || session.actor.fetchPrivateStoreType?.() || session.activeTrade || session.botTrade || this.fetchActivePet(session) || session.actor.isMounted?.() || session.actor.mounted) {
            return true;
        }

        if (
            session.actor.isSitting?.() ||
            session.actor.inObserverMode?.() ||
            session.actor.isInOlympiadMode?.() ||
            session.actor.isAttackingNow?.() ||
            session.actor.isRooted?.()
        ) {
            return true;
        }

        const summonPet = session.summonPetFromItem || session.actor.summonPetFromItem;

        if (session.actor.state.fetchCasts()) {
            return true;
        }

        return this.castItemSkill(session, session.actor, skill, () => {
            if (session.actor.isDead() || !this.fetchItemRaw(id)) {
                return;
            }
            const payload = {
                itemObjectId: id,
                itemSkill,
                npcId: itemSkill.npcId,
                skill
            };

            if (typeof summonPet === 'function') {
                summonPet.call(session.actor, session, payload);
                return;
            }

            this.spawnPetFromItem(session, payload);
        });
    }

    spawnPetFromItem(session, payload) {
        const spawn = (npcData) => {
            const resolvedNpcData = npcData || this.petNpcFallback(payload.npcId);
            if (!resolvedNpcData || this.fetchActivePet(session) || session.actor.isDead?.()) {
                return;
            }

            const controlItem = this.fetchItemRaw(payload.itemObjectId);
            if (!controlItem || session.actor.backpack !== this || session.actor.pet || session.activeTrade || session.actor.fetchPrivateStoreType?.()) return;
            const PetRuntime = invoke('GameServer/Pets/PetRuntime');
            const npc = PetRuntime.create(session, controlItem, utils.crushOb(resolvedNpcData));
            if (!npc) return;

            World.npc.spawns.push(npc);
            World.addNpcToGrid(npc);
            session.actor.pet = npc;
            session.pet = npc;
            session.dataSendToMeAndOthers?.(ServerResponse.npcInfo(npc), npc);

            const SummonControl = invoke('GameServer/Npc/SummonControl');
            PetRuntime.start(npc);
            if (!npc.state.fetchDead()) {
                SummonControl.startFollowOwner(session, session.actor, npc);
                SummonControl.startPetFeed(session, session.actor, npc);
            }
        };

        const cachedNpc = ItemTemplateIndex.find(DataCache.npcs, payload.npcId);
        spawn(cachedNpc ? structuredClone(cachedNpc) : null);
    }

    petFoodCategoriesForNpc(npcId) {
        const id = Number(npcId);
        if (id === 12077 || id === 12564) return ['wolf'];
        if ([12311, 12312, 12313].includes(id)) return ['hatchling'];
        if ([12526, 12527, 12528].includes(id)) return ['strider'];
        if ([12780, 12781, 12782].includes(id)) return ['baby'];
        return [];
    }

    petNpcFallback(npcId) {
        const fallbackNpcIds = {
            12526: 12311,
            12527: 12312,
            12528: 12313,
            12564: 12077,
            12780: 12077,
            12781: 12077,
            12782: 12077
        };
        const names = {
            12526: 'Strider of Wind',
            12527: 'Strider of Star',
            12528: 'Strider of Twilight',
            12564: 'Sin Eater',
            12780: 'Baby Buffalo',
            12781: 'Baby Kookaburra',
            12782: 'Baby Cougar'
        };
        const fallback = ItemTemplateIndex.find(DataCache.npcs, fallbackNpcIds[Number(npcId)]);
        if (!fallback) return null;
        const cloned = structuredClone(fallback);
        cloned.selfId = Number(npcId);
        if (names[Number(npcId)]) cloned.template.name = names[Number(npcId)];
        return cloned;
    }

    isFishingRod(item) {
        if (!item) {
            return false;
        }
        if (FISHING_ROD_GRADES[Number(item.fetchSelfId?.())]) {
            return true;
        }
        return String(item.fetchKind?.() || '').toLowerCase().includes('fishingrod');
    }

    fetchFishingRodGrade(item) {
        return FISHING_ROD_GRADES[Number(item.fetchSelfId?.())] || item.fetchRank?.() || 'none';
    }

    normalizeGrade(grade) {
        const value = String(grade || 'none').trim();
        if (!value || value === '0' || value.toLowerCase() === 'none') {
            return 'none';
        }
        return value.toUpperCase();
    }

    useSowingItem(session, id, itemSkill, skill) {
        const item = this.fetchItemRaw(id);
        const seedId = item?.fetchSelfId?.();
        const target = this.fetchSelectedNpcTarget(session);
        if (!seedId || !this.canSowTarget(session.actor, target, skill, seedId)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return true;
        }

        if (session.actor.state.fetchCasts()) {
            return true;
        }

        const mpCost = Number(skill.fetchConsumedMp()) || 0;
        if (!this.canSpendSkillMp(session.actor, mpCost)) {
            return true;
        }

        this.setManorSeedPending(target, seedId, session.actor);
        return this.castItemSkill(session, target, skill, () => {
            if (session.actor.isDead()) {
                this.clearManorSeedPending(target, session.actor, seedId);
                return;
            }
            if (!this.canSowTarget(session.actor, target, skill, seedId, { allowPending: true })) {
                this.clearManorSeedPending(target, session.actor, seedId);
                return;
            }
            if (!this.spendSkillMp(session.actor, mpCost)) {
                this.clearManorSeedPending(target, session.actor, seedId);
                return;
            }

            this.deleteItem(session, id, 1, () => {
                if (ManorData.sowSuccessChance(seedId, session.actor.fetchLevel?.(), target.fetchLevel?.()) >= Math.random() * 99) {
                    this.setManorSeeded(target);
                } else {
                    this.clearManorSeedPending(target, session.actor, seedId);
                }
            }, 'item_skill');
        });
    }

    useHarvestingItem(session, id, itemSkill, skill) {
        const target = this.fetchSelectedNpcTarget(session);
        if (!this.canHarvestTarget(session.actor, target, skill)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return true;
        }

        if (session.actor.state.fetchCasts()) {
            return true;
        }

        const mpCost = Number(skill.fetchConsumedMp()) || 0;
        if (!this.canSpendSkillMp(session.actor, mpCost)) {
            return true;
        }

        return this.castItemSkill(session, target, skill, () => {
            if (session.actor.isDead() || !this.canHarvestTarget(session.actor, target, skill)) {
                return;
            }
            if (!this.spendSkillMp(session.actor, mpCost)) {
                return;
            }
            if (ManorData.harvestSuccessChance(session.actor.fetchLevel?.(), target.fetchLevel?.()) < Math.random() * 99) {
                return;
            }

            this.takeManorHarvest(target).forEach((item) => {
                World.purchaseItem(session, item.selfId, item.amount);
            });
        });
    }

    useTargetedCleanseItem(session, id, itemSkill, skill) {
        const target = this.fetchSelectedPlayableTarget(session);
        if (!this.canCleanseTarget(session.actor, target, skill)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return true;
        }

        if (session.actor.state.fetchCasts()) {
            return true;
        }

        // Spent at use, as every C4 ItemSkills item (Lisvus ItemSkills).
        this.deleteItem(session, id, 1, () => this.castItemSkill(session, target, skill, () => {
            if (session.actor.isDead() || !this.canCleanseTarget(session.actor, target, skill)) {
                return;
            }
            SkillEffects.execute(session, session.actor, target, skill, {
                magicSkill: skill.fetchSpell(),
                rng: () => Math.random(),
                attack: { clearLoadedShot() {} }
            });
        }), 'item_skill');
        return true;
    }

    // An item skill is the caster's own cast, like any other C4 skill cast
    // (Scroll of Escape is skill 2013 with a 20 s hit time). It runs on the
    // caster's attack timers, so whatever cancels a cast cancels it: a stun,
    // Restart, a disconnect (the actor destructor clears those timers). It
    // lands only while the same character is still casting with this bag in
    // the session; `land` may then use session.actor as that character.
    castItemSkill(session, target, skill, land) {
        const actor = session.actor;
        const castTime = skill.fetchHitTime() || 0;
        actor.markSkillReuse?.(skill);
        actor.state.setCasts(true);
        // The active cast tells a hit whether it may break it (a spell only).
        const cast = { target, skill, landsAt: Date.now() + castTime };
        actor.attack.activeCast = cast;
        session.dataSendToMeAndOthers(ServerResponse.skillStarted(actor, target.fetchId(), skill), actor);
        if (castTime > 0) {
            session.dataSendToMe(ServerResponse.skillDurationBar(castTime));
        }

        const finish = () => {
            if (session.actor !== actor || actor.backpack !== this) {
                // The destructor clears the timers of a character that left,
                // so reaching this means a teardown path skipped it.
                refuse('item_cast_after_leave', `skill ${skill.fetchSelfId?.()}`);
                return;
            }
            if (actor.attack.activeCast === cast) actor.attack.activeCast = null;
            // Cancelled without clearing the timer: some bot travel states
            // reset the casting flag alone (HuntingState relocation expiry).
            if (!actor.state.fetchCasts()) return;
            actor.state.setCasts(false);
            land();
        };

        if (castTime > 0) {
            actor.attack.queueTimer(finish, castTime);
        } else {
            finish();
        }

        return true;
    }

    canSowTarget(actor, target, skill, seedId, options = {}) {
        if (!ManorData.seedById(seedId)) {
            return false;
        }
        if (!target || target === actor || target.fetchAttackable?.() !== true || target.isDead?.() || target.state?.fetchDead?.() === true) {
            return false;
        }
        if (target.fetchKind?.() === 'Boss') {
            return false;
        }
        // C4 (Lisvus Seed/Sow, L2Attackable.setSeeded): only a sown mob
        // refuses a seed. A seed still being cast is no reservation: the next
        // sow takes the mark over and the earlier cast lands on nothing. So a
        // sow cancelled by a stun, Esc or Restart, whose cast never returns
        // to clear its mark, does not lock the mob.
        if (this.isManorSeeded(target)) {
            return false;
        }
        if (options.allowPending && !this.isOwnPendingManorSeed(actor, target, seedId)) {
            return false;
        }
        return this.isInSkillRange(actor, target, skill);
    }

    canHarvestTarget(actor, target, skill) {
        if (!target || target === actor || target.fetchAttackable?.() !== true || !target.isDead?.()) {
            return false;
        }
        if (!this.isManorSeeded(target)) {
            return false;
        }
        const seederId = this.fetchManorSeederId(target);
        if (seederId && seederId !== Number(actor.fetchId?.())) {
            return false;
        }
        return this.isInSkillRange(actor, target, skill);
    }

    canCleanseTarget(actor, target, skill) {
        if (!target || target.state?.fetchDead?.() === true || target.isDead?.()) {
            return false;
        }
        return this.isInSkillRange(actor, target, skill);
    }

    isInSkillRange(actor, target, skill) {
        if (
            typeof actor.fetchLocX !== 'function' ||
            typeof actor.fetchLocY !== 'function' ||
            typeof actor.fetchLocZ !== 'function' ||
            typeof target.fetchLocX !== 'function' ||
            typeof target.fetchLocY !== 'function' ||
            typeof target.fetchLocZ !== 'function'
        ) {
            return true;
        }

        const distance = new SpeckMath.Point3D(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ()).distance(
            new SpeckMath.Point3D(target.fetchLocX(), target.fetchLocY(), target.fetchLocZ())
        );
        const range = Number(skill.fetchSemantic().castRange ?? skill.fetchDistance()) || 0;
        return range <= 0 || distance <= range;
    }

    canSpendSkillMp(actor, mpCost) {
        return mpCost <= 0 || typeof actor.fetchMp !== 'function' || actor.fetchMp() >= mpCost;
    }

    spendSkillMp(actor, mpCost) {
        if (!this.canSpendSkillMp(actor, mpCost)) {
            return false;
        }
        if (mpCost > 0 && typeof actor.fetchMp === 'function' && typeof actor.setMp === 'function') {
            actor.setMp(Math.max(0, actor.fetchMp() - mpCost));
            actor.statusUpdateVitals?.(actor);
        }
        return true;
    }

    setManorSeedPending(target, seedId, actor) {
        if (typeof target.setManorSeedPending === 'function') {
            return target.setManorSeedPending(seedId, actor);
        }
        target.model = target.model || {};
        target.model.manor = {
            seedId,
            seeder: actor,
            seederId: Number(actor?.fetchId?.()) || 0,
            seeded: false,
            harvestItems: []
        };
        return true;
    }

    clearManorSeedPending(target, actor, seedId) {
        if (typeof target.clearManorSeedPending === 'function') {
            return target.clearManorSeedPending(seedId, actor);
        }
        if (this.isOwnPendingManorSeed(actor, target, seedId)) {
            target.model.manor = undefined;
        }
    }

    setManorSeeded(target) {
        if (typeof target.setManorSeeded === 'function') {
            return target.setManorSeeded();
        }
        target.model = target.model || {};
        if (!target.model.manor?.seedId) {
            return false;
        }
        target.model.manor.seeded = true;
        target.model.manor.harvestItems = ManorData.harvestItems(target.model.manor.seedId, target.fetchLevel?.(), target);
        return true;
    }

    isManorSeeded(target) {
        return target.isManorSeeded?.() === true || target.model?.manor?.seeded === true;
    }

    fetchManorSeedId(target) {
        return Number(target.fetchManorSeedId?.() || target.model?.manor?.seedId) || 0;
    }

    fetchManorSeederId(target) {
        return Number(target.fetchManorSeederId?.() || target.model?.manor?.seederId) || 0;
    }

    isOwnPendingManorSeed(actor, target, seedId) {
        const manor = target.model?.manor;
        return !!manor && manor.seeded !== true && Number(manor.seedId) === Number(seedId) && Number(manor.seederId) === Number(actor.fetchId?.());
    }

    takeManorHarvest(target) {
        if (typeof target.takeManorHarvest === 'function') {
            return target.takeManorHarvest();
        }
        const items = target.model?.manor?.harvestItems || [];
        if (target.model?.manor) {
            target.model.manor.harvestItems = [];
        }
        return items;
    }

    useDrainSoulItem(session, id, itemSkill, skill) {
        const actor = session.actor;
        const crystal = this.fetchItemRaw(id);
        const progression = invoke('GameServer/Items/SoulCrystalProgression');
        const target = this.fetchSelectedNpcTarget(session);
        if (!this.canDrainSoulTarget(session.actor, target, skill)) {
            return true;
        }
        if (!progression.canUse(session, crystal, target)) return true;

        if (session.actor.state.fetchCasts()) {
            return true;
        }

        const mpCost = Number(skill.fetchConsumedMp()) || 0;
        if (typeof session.actor.fetchMp === 'function' && session.actor.fetchMp() < mpCost) {
            return true;
        }

        return this.castItemSkill(session, target, skill, () => {
            if (actor.isDead() || actor.fetchIsOnline?.() === false || !progression.canUse(session, crystal, target)) {
                return;
            }
            if (!this.canDrainSoulTarget(session.actor, target, skill)) {
                return;
            }

            if (typeof actor.fetchMp === 'function' && actor.fetchMp() < mpCost) return;

            if (mpCost > 0 && typeof session.actor.fetchMp === 'function' && typeof session.actor.setMp === 'function') {
                session.actor.setMp(Math.max(0, session.actor.fetchMp() - mpCost));
                session.actor.statusUpdateVitals?.(session.actor);
            }

            SkillEffects.execute(session, session.actor, target, skill, {
                magicSkill: skill.fetchSpell(),
                soulCrystalItemId: id,
                attack: { clearLoadedShot() {} }
            });
        });
    }

    useResurrectionItem(session, id, itemSkill, skill) {
        const target = this.fetchSelectedResurrectionTarget(session, skill);
        if (!this.canResurrectTarget(session.actor, target, skill)) {
            return true;
        }

        if (session.actor.state.fetchCasts()) {
            return true;
        }

        const startCast = () => this.castItemSkill(session, target, skill, () => {
            if (session.actor.isDead()) {
                return;
            }
            if (!this.canResurrectTarget(session.actor, target, skill)) {
                return;
            }
            this.applyResurrection(session, target, Number(skill.fetchPower?.()) || 0);
        });

        // The skill's item consume is taken when the cast starts (Lisvus
        // doCast), as for every spent item skill.
        if (itemSkill.consume) {
            const consumeCount = skill.fetchSemantic().itemConsumeCount || itemSkill.consumeCount || 1;
            this.deleteItem(session, id, consumeCount, startCast, 'item_skill');
        } else {
            startCast();
        }

        return true;
    }

    buildItemSkill(itemSkill) {
        const skillData = ItemTemplateIndex.findStrictRequired(DataCache.skills, itemSkill.skillId);
        if (!skillData) {
            return null;
        }

        const level = Number(itemSkill.level) || 1;
        const levelData = SkillRankIndex.findStrict(skillData.levels ?? [], level) || {};
        return new SkillModel({
            ...utils.crushOb(skillData),
            ...levelData,
            level
        });
    }

    applySelfItemSkill(session, skill) {
        SkillEffects.execute(session, session.actor, session.actor, skill, {
            magicSkill: skill.fetchSpell(),
            rng: () => Math.random(),
            attack: { clearLoadedShot() {} }
        });
    }

    fetchSelectedPlayableTarget(session) {
        const targetId = session.actor.fetchDestId?.();
        if (targetId === undefined || targetId === null) {
            return null;
        }

        const BotManager = invoke('GameServer/Bot/BotManager');
        const botSession = BotManager.findSessionById(Number(targetId));
        if (botSession?.actor) {
            return botSession.actor;
        }

        const userSession = (World.user?.sessions || []).find((ob) => Number(ob.actor?.fetchId?.()) === Number(targetId));
        return userSession?.actor || null;
    }

    fetchSelectedResurrectionTarget(session, skill) {
        if (skill.fetchTargetKind() === 'corpse_pet') {
            return this.fetchSelectedNpcTarget(session);
        }
        return this.fetchSelectedPlayableTarget(session);
    }

    fetchSelectedNpcTarget(session) {
        const targetId = session.actor.fetchDestId?.();
        if (targetId === undefined || targetId === null) {
            return null;
        }

        return (World.npc?.spawns || []).find((npc) => Number(npc.fetchId?.()) === Number(targetId)) || null;
    }

    canDrainSoulTarget(actor, target, skill) {
        if (!target || target === actor) {
            return false;
        }
        if (target.fetchAttackable?.() !== true) {
            return false;
        }
        if (target.isDead?.() || target.state?.fetchDead?.() === true) {
            return false;
        }

        const maxHp = Number(target.fetchMaxHp?.()) || 0;
        const hp = Number(target.fetchHp?.()) || 0;
        if (maxHp > 0 && hp > maxHp / 2) {
            return false;
        }

        if (
            typeof actor.fetchLocX === 'function' &&
            typeof actor.fetchLocY === 'function' &&
            typeof actor.fetchLocZ === 'function' &&
            typeof target.fetchLocX === 'function' &&
            typeof target.fetchLocY === 'function' &&
            typeof target.fetchLocZ === 'function'
        ) {
            const distance = new SpeckMath.Point3D(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ()).distance(
                new SpeckMath.Point3D(target.fetchLocX(), target.fetchLocY(), target.fetchLocZ())
            );
            const range = Number(skill.fetchSemantic().castRange ?? skill.fetchDistance()) || 0;
            if (range > 0 && distance > range) {
                return false;
            }
        }

        return true;
    }

    canResurrectTarget(actor, target, skill) {
        if (!target || target === actor) {
            return false;
        }

        if (target.state?.fetchDead?.() !== true) {
            return false;
        }

        const targetKind = skill.fetchTargetKind();
        if (targetKind === 'corpse_pet' && target.fetchIsPet?.() !== true) {
            return false;
        }
        if (targetKind === 'corpse_player' && target.fetchIsPet?.() === true) {
            return false;
        }

        const distance = new SpeckMath.Point3D(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ()).distance(
            new SpeckMath.Point3D(target.fetchLocX(), target.fetchLocY(), target.fetchLocZ())
        );
        const range = Number(skill.fetchSemantic().castRange ?? skill.fetchDistance()) || 0;
        return range <= 0 || distance <= range;
    }

    applyResurrection(session, target, recovery = 0) {
        if (typeof target.revive === 'function') {
            target.revive({ restoreExpPercent: recovery });
            return;
        }

        if (target.fetchIsPet?.() === true) {
            invoke('GameServer/Npc/SummonControl').revivePet(session, target, recovery);
            return;
        }

        const targetSession = target.session;
        if (targetSession) {
            invoke(path.actor).revive(targetSession, target, { restoreExpPercent: recovery });
        }
    }

    fetchShotCost(kind) {
        const weapon = this.fetchEquippedWeapon ? this.fetchEquippedWeapon() : null;
        const cost = kind === 'spiritshot'
            ? weapon?.fetchSpiritshot?.()
            : weapon?.fetchSoulshot?.();
        return Math.max(0, Number(cost) || 0);
    }

    syncEquipmentItemSkills(actor) {
        return [
            ...C4EquipmentItemSkills.sync(actor, this.fetchItems()),
            ...C4ArmorSets.sync(actor, this.fetchItems())
        ];
    }

    refreshEquipmentSkills(session, setSkillsBefore) {
        const actor = session.actor;
        ToggleSkills.syncEquipment(session, actor);
        if (C4ArmorSets.skillIds(actor).join(',') !== setSkillsBefore) {
            session.dataSendToMe(ServerResponse.skillsList(actor.skillset?.fetchSkills?.() || [], actor));
        }
    }

    paperdollSlotsForItem(itemId) {
        if (!this.paperdoll || itemId === undefined || itemId === null) {
            return [];
        }
        return Object.keys(this.paperdoll)
            .filter((key) => /^\d+$/.test(key) && this.paperdoll[key]?.id === itemId)
            .map(Number);
    }

    clearStalePaperdollSlots(itemId, keepSlot = null) {
        const equip = this.equipment;
        let cleared = false;
        for (const paperdollSlot of this.paperdollSlotsForItem(itemId)) {
            if (paperdollSlot === keepSlot || (keepSlot === equip.armor && paperdollSlot === equip.chest)) {
                continue;
            }
            this.paperdoll[paperdollSlot] = {};
            cleared = true;
        }
        if (cleared) {
            this.equipmentChanged();
            this.visibleLook = null;
        }
    }

    equipGear(session, item) {
        if (session.actor.isDead()) {
            return;
        }

        const itemId = item.fetchId();
        const slot   = item.fetchSlot();
        const equip  = this.equipment;
        const alreadyEquippedInSlot = item.fetchEquipped()
            && this.paperdoll?.[slot]?.id === itemId
            && (slot !== equip.armor || this.paperdoll?.[equip.chest]?.id === itemId);
        if (alreadyEquippedInSlot) {
            this.clearStalePaperdollSlots(itemId, slot);
            return;
        }

        const setSkillsBefore = C4ArmorSets.skillIds(session.actor).join(',');

        if (slot === equip.weapon || slot === equip.shield) {
            this.unequipGear(session, equip.dual, { syncToggles: false });
        }
        else // Unequip both hands
        if (slot === equip.dual) {
            this.unequipGear(session, equip.weapon, { syncToggles: false });
            this.unequipGear(session, equip.shield, { syncToggles: false });
        }
        else // Unequip one-piece armor
        if (slot === equip.chest || slot === equip.pants) {
            this.unequipGear(session, equip.armor, { syncToggles: false });
        }
        else // Unequip top and bottom armor
        if (slot === equip.armor) {
            this.unequipGear(session, equip.chest, { syncToggles: false });
            this.unequipGear(session, equip.pants, { syncToggles: false });
        }
        else // Check if ear place is taken
        if (slot === equip.earr || slot === equip.earl) {
            const otherSlot = slot === equip.earr ? equip.earl : equip.earr;
            if (!item.fetchEquipped() && this.paperdoll?.[slot]?.id && this.paperdoll[slot].id !== itemId && !this.paperdoll?.[otherSlot]?.id) {
                item.setSlot(otherSlot);
            }
        }
        else // Check if fin place is taken
        if (slot === equip.fr || slot === equip.fl) {
            const otherSlot = slot === equip.fr ? equip.fl : equip.fr;
            if (!item.fetchEquipped() && this.paperdoll?.[slot]?.id && this.paperdoll[slot].id !== itemId && !this.paperdoll?.[otherSlot]?.id) {
                item.setSlot(otherSlot);
            }
        }

        const newSlot = item.fetchSlot();
        this.clearStalePaperdollSlots(itemId, newSlot);
        if (item.fetchEquipped()) {
            item.setEquipped(false);
        }
        this.unequipGear(session, newSlot, { syncToggles: false });
        this.equipPaperdoll(newSlot, itemId, item.fetchSelfId());
        item.setEquipped(true);

        // Persist every successful equip, including an empty paperdoll slot.
        // Previously only unequipping an existing item scheduled persistence,
        // so a newly equipped weapon could be reloaded as unequipped and then
        // treated as warehouse stock on a later shopping pass.
        this.updateDatabaseTimer(session.actor.fetchId(), [item]);

        ConsoleText.transmit(session, ConsoleText.caption.equipped, [
            { kind: ConsoleText.kind.item, value: item.fetchSelfId() }
        ]);

        // Recalculate
        invoke(path.actor).calculateStats(session, session.actor);
        this.refreshEquipmentSkills(session, setSkillsBefore);
        recordEquipmentEvent(session, item, 'equip');
    }

    unequipGear(session, slot, options = {}) {
        if (!options.allowDead && session.actor.isDead()) {
            return false;
        }

        // Old saves can contain more than one equipped item in a single slot.
        // Clear every conflicting row, not only the one currently represented
        // in paperdoll, so a hidden weapon cannot reappear after relogging.
        const equippedItems = this.fetchItems().filter((item) =>
            item.isWearable() && item.fetchEquipped() && item.fetchSlot() === slot
        );
        if (equippedItems.length === 0) {
            return false;
        }

        const refreshSkills = options.syncToggles !== false;
        const setSkillsBefore = refreshSkills ? C4ArmorSets.skillIds(session.actor).join(',') : '';
        // Unequip from actor
        this.unequipPaperdoll(slot);
        equippedItems.forEach((item) => {
            this.clearStalePaperdollSlots(item.fetchId());
            item.setEquipped(false);

            if (!options.quiet) {
                ConsoleText.transmit(session, ConsoleText.caption.unequipped, [
                    { kind: ConsoleText.kind.item, value: item.fetchSelfId() }
                ]);
            }
        });
        this.updateDatabaseTimer(session.actor.fetchId(), equippedItems);

        // Move removed gear to the beginning of inventory (legacy behavior).
        const removedIds = new Set(equippedItems.map((item) => item.fetchId()));
        this.items = [
            ...equippedItems,
            ...this.items.filter((item) => !removedIds.has(item.fetchId()))
        ];

        // Recalculate once for the complete slot change.
        invoke(path.actor).calculateStats(session, session.actor);
        if (refreshSkills) this.refreshEquipmentSkills(session, setSkillsBefore);
        equippedItems.forEach((item) => recordEquipmentEvent(session, item, 'unequip'));
        return true;
    }

    updateDatabaseTimer(characterId, changedItems = this.items.filter((ob) => ob.isWearable())) {
        clearTimeout(this.dbTimer);
        // Equipment must reach the write queue before this actor can cool or
        // visit a warehouse. A delayed timer leaves a window where the DB
        // still says that a freshly equipped item is unequipped.
        return Promise.all(changedItems.map((item) => (
            Database.updateItemEquipState(
                characterId,
                item.fetchId(),
                item.fetchEquipped(),
                item.fetchEquipped() ? item.fetchSlot() : 0
            )
                .catch((error) => utils.infoWarn('Backpack', 'failed to persist equipment for %s: %s', characterId, error.message))
        )));
    }
}

module.exports = Backpack;
