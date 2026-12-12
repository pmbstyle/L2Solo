const ServerResponse = invoke('GameServer/Network/Response');
const Item           = invoke('GameServer/Item/Item');
const DataCache      = invoke('GameServer/DataCache');
const EnchantLimits  = invoke('GameServer/EnchantLimits');
const GroundItems    = require('../GroundItems');

function spawnItem(session, selfId, amount, coords, onSpawn) {
    DataCache.fetchItemFromSelfId(selfId, (itemDetails) => {
        const template = utils.crushOb(itemDetails);
        const enchant = template.stackable === true ? 0 : EnchantLimits.clampLevel(coords?.enchant);
        const item = new Item(this.items.nextId++, { ...template, ...coords, enchant });
        item.setAmount(amount);
        GroundItems.put(this.items, item);
        const packet = ServerResponse.spawnItem(item);
        if (session) session.dataSendToMeAndOthers(packet, item);
        else this.fetchVisibleUsers(null, item).forEach(recipient => recipient.dataSendToMe(packet));
        onSpawn?.(item);
    });
}

module.exports = spawnItem;
