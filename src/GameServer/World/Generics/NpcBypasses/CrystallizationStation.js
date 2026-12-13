const InventoryMutationQueue = require('../../../Inventory/InventoryMutationQueue');
const Service = invoke('GameServer/Items/CrystallizationStationService');
const Item = invoke('GameServer/Item/Item');
const Response = invoke('GameServer/Network/Response');
const Station = require('../../GiranCrystallizationStation');
module.exports = async function crystallizationStation(session, parts) {
    const actor = session?.actor;
    try {
        if (!actor || session.characterLeaving) throw Error('Crystallization unavailable.');
        if (parts[1] === 'apply' && parts.length === 3) {
            await InventoryMutationQueue.run(InventoryMutationQueue.target(actor), async () => {
                if (session.actor !== actor || session.characterLeaving) throw Error('Crystallization unavailable.');
                const reward = await Service.crystallize(session, parts[2]);
                if (actor.backpack) {
                    Item.bindInventory(actor.backpack);
                    actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
                }
                if (session.actor === actor && !session.characterLeaving) {
                    Service.menu(session, 0, `Received ${reward.net} ${reward.crystalName}. Service fee: ${reward.fee}.`);
                }
            });
        } else if (parts[1] === 'preview' && parts.length === 3) Service.preview(session, Number(parts[2]));
        else if (parts[1] === 'page' && parts.length === 3) Service.menu(session, Number(parts[2]));
        else if (parts.length === 1) Service.menu(session);
        else throw Error('Unknown crystallization service.');
    } catch (error) {
        const message = 'Crystallization unavailable. Speak to the nearby station outside combat, trade or enchanting. Unequip the item and select it again.';
        if (session && session.actor === actor && !session.characterLeaving) {
            session.dataSendToMe(Response.actionFailed());
            try { Service.menu(session, 0, message); }
            catch {
                const talk = session.activeNpcTalk;
                if (Number(talk?.selfId) === Station.npcId) {
                    session.dataSendToMe(Response.npcHtml(talk.objectId, `<html><body>Crystallization Station:<br>${message}</body></html>`));
                }
            }
        }
        utils.infoWarn('CrystallizationStation', 'request rejected: %s', error.message);
    }
};
