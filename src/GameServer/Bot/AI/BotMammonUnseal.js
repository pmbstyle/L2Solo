const refreshPartyMemberships = require('../../World/PartyMembershipPublication');
const InventoryMutationQueue = require('../../Inventory/InventoryMutationQueue');
const Item = invoke('GameServer/Item/Item');
const Catalog = invoke('GameServer/Items/C4Unseal');
const Mammon = invoke('GameServer/World/GiranMammon');
const Karma = invoke('GameServer/Karma');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Compatibility = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const BotErrands = invoke('GameServer/Bot/Population/BotErrands');
const TownRespawn = invoke('GameServer/World/TownRespawn');
// A Mammon trip waits for every other errand to finish, as the other trips do.
const BUSY_FLAGS = ['marketReturn', 'partyMarketReturn', 'craftReturn', 'craftStationId',
    'supplyErrand', 'pvpEncounter'];

function recipeFor(selfId, state) {
    const selected = state.stats?.equipmentPlan;
    if (Number(selected?.unseal?.sourceId) === Number(selfId)
        && Number(selected.target?.selfId) === Number(selected.unseal.productId)) {
        const recipe = Catalog.resolve(selfId, selected.unseal.productId);
        if (recipe) return recipe;
    }
    const style = Compatibility.armorStyleFor(Roles.inferRole(state),Roles.classIdOf(state));
    return Catalog.options(selfId).find(r => !r.style || r.style === style) || null;
}
const { permanentSmith } = require('../../Events/SevenSigns/Rules');
// Pushkin in Giran offers C4 multisell 1002 even during Seven Signs.
const { pushkin } = invoke('GameServer/Items/C4DualSwordCombinations').STATIONS;
function station() {
    return permanentSmith() ? Mammon : pushkin;
}
function eligible(smith, id) {
    return smith === Mammon || Catalog.townSource(id);
}
function candidate(state) {
    const smith = station();
    return Catalog.sealedHeld(state.inventory, item => eligible(smith, item.selfId) && recipeFor(item.selfId,state));
}
function plan(session,bot,town,state) {
    if (town?.name !== 'Giran') return null;
    const smith = station();
    const item = bot.backpack.fetchItems().find(i=>eligible(smith, i.fetchSelfId()) && recipeFor(i.fetchSelfId(),state));
    if (!item) return null;
    const npc = (invoke('GameServer/World/World').npc?.spawns || []).find(n=>!n.sevenSigns && n.fetchSelfId()===smith.npcId);
    if (!npc) return null;
    const recipe = recipeFor(item.fetchSelfId(),state);
    return {kind:'mammon_unseal',objectId:item.fetchId(),productId:recipe.productId,itemName:item.fetchName(),
        target:{actorId:npc.fetchId(),npcSelfId:smith.npcId,name:npc.fetchName(),town:'Giran',
            locX:npc.fetchLocX(),locY:npc.fetchLocY(),locZ:npc.fetchLocZ()}};
}
async function execute(session,bot,errand) {
    if (!String(session.accountId||'').startsWith('bot_') || session.actor !== bot
        || session.companionShopping !== errand || session.plan !== 'shopping') throw Error('unseal_errand_interrupted');
    const Service = invoke('GameServer/Items/MammonUnsealService');
    return InventoryMutationQueue.run(InventoryMutationQueue.target(bot), async () => {
        if (session.actor !== bot || session.companionShopping !== errand || session.plan !== 'shopping') throw Error('unseal_errand_interrupted');
        const oldTalk = session.activeNpcTalk;
        try {
            session.activeNpcTalk = {objectId:errand.target.actorId,selfId:errand.target.npcSelfId};
            Service.nearby(session);
            const item = bot.backpack.fetchItemRaw(errand.objectId);
            if (!item) throw Error('unseal_item_missing');
            if (item.fetchEquipped()) bot.backpack.unequipGear(session,item.fetchSlot());
            await Service.exchange(session,errand.objectId,errand.productId,() => {
                if (session.actor !== bot || session.companionShopping !== errand || session.plan !== 'shopping') throw Error('unseal_errand_interrupted');
            });
            if (bot.backpack) {
                Item.bindInventory(bot.backpack);
                bot.backpack.inventoryRevision = Number(bot.backpack.inventoryRevision || 0) + 1;
            }
            invoke('GameServer/Bot/AI/BotEquipmentUpgrade').applyBestUpgrades(session,{force:true});
            session.coldLifeState = {...session.coldLifeState,inventory:Life.inventorySummaryFromItems(bot.backpack.fetchItems())};
            refreshPartyMemberships([session], invoke);
            if (!candidate(session.coldLifeState) && session.coldLifeState.stats?.mammonReturn) {
                session.coldLifeState.stats = {...session.coldLifeState.stats,mammonReturn:null};
            }
            return {completed:true};
        } finally { session.activeNpcTalk = oldTalk; }
    });
}
// Cold solo bots use the existing SoE/gatekeeper transit model. Party members
// wait for a town errand instead of abandoning their group to cross the map;
// a shopping bot finishes its market steps first.
function beginTravel(state, timestamp = Date.now(), { fromCraft = false } = {}) {
    const selected = state.stats?.equipmentPlan;
    const continuation = fromCraft && selected?.strategy === 'craft'
        && Number(selected.target?.selfId) === Number(selected.unseal?.productId)
        && Number(state.inventory?.[selected.unseal?.sourceId]?.amount) > 0
        && Catalog.resolve(selected.unseal.sourceId, selected.unseal.productId);
    const busyFlags = continuation ? BUSY_FLAGS.filter(key => !['craftReturn', 'marketReturn', 'partyMarketReturn'].includes(key)) : BUSY_FLAGS;
    if (state.phase !== 'cold' || state.activity !== 'hunting'
        || state.party?.partyId || state.partyId || Karma.closesTowns(state.stats?.karma)
        || BotErrands.busyWith(state, busyFlags)
        || !candidate(state)) return null;
    const smith = station();
    const nearestTown = TownRespawn.getClosestTown(state.loc?.locX,state.loc?.locY,state.loc?.locZ);
    return invoke('GameServer/Bot/Population/ColdTrip').toTown(state, {to:{...smith.loc},
        townName:'Giran',regionName:'Giran',viaTown:nearestTown?.name || null,
        arrivalActivity:'crafting',reason:'mammon_unseal',stationId:smith.npcName || 'Blacksmith of Mammon'},
        timestamp, { mammonReturn: continuation && state.stats?.craftReturn
            || {loc:{...state.loc},spotId:state.spotId,regionName:state.currentRegion},
            ...(continuation ? { craftReturn: null } : {}) });
}
async function finish(state,timestamp=Date.now()) {
    if (state.activity !== 'crafting' || !state.stats?.mammonReturn) return null;
    const Database = invoke('Database');
    const target = state.stats.mammonReturn;
    const smith = station();
    const near = Math.hypot(state.loc.locX-smith.loc.locX,state.loc.locY-smith.loc.locY)<=200
        && Math.abs(state.loc.locZ-smith.loc.locZ)<=200;
    const converted = new Map();
    if (near) {
        for (const item of await Database.fetchItems(state.characterId, 'mammon_unseal')) {
            if (!eligible(smith, item.selfId)) continue;
            const recipe = recipeFor(item.selfId,state);
            if (!recipe || Number(item.amount)!==1) continue;
            if (item.equipped) await Database.updateItemEquipState(state.characterId,item.id,false,item.slot);
            await Database.unsealInventoryItem(state.characterId,item.id,recipe.productId);
            converted.set(item.selfId,(converted.get(item.selfId)||0)+1);
        }
    }
    // Retain unrelated virtual loot; replace only the converted source counts.
    const inventory = {...state.inventory};
    for (const [selfId,amount] of converted) {
        const previous = inventory[selfId];
        if (Number(previous?.amount)>amount) inventory[selfId] = {...previous,amount:previous.amount-amount,equipped:false,equippedSlots:[]};
        else delete inventory[selfId];
    }
    const refreshed = await Life.refreshInventory({...state,inventory},{equip:true});
    const returnTown = TownRespawn.getClosestTown(target.loc?.locX,target.loc?.locY,target.loc?.locZ);
    return invoke('GameServer/Bot/Population/ColdTrip').toSpot(refreshed, {from:{...state.loc},to:{...target.loc},
        townName:returnTown?.name || target.regionName || 'Hunting Ground',regionName:target.regionName,
        viaTown:returnTown?.name || null,spotId:target.spotId,
        arrivalActivity:'hunting',arrivalEvent:'returned_to_spot',reason:'mammon_unseal_return'},
        timestamp, {extraStats:{mammonReturn:null}});
}
module.exports = {recipeFor,candidate,plan,execute,beginTravel,finish};
