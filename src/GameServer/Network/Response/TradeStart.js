const SendPacket = invoke('Packet/Send');
const WireD = invoke('Packet/WireD');
const writeTradeItem = require('./TradeItemLine');

function tradeStart(partnerActor, items) {
    const packet = new SendPacket(0x1e);
    const isTradable = invoke('GameServer/Bot/BotTradeService').isTradableItem;
    const tradableItems = (items || []).filter((item) => (
        item
        && isTradable(item)
        && WireD.isRepresentable(item.fetchId?.())
        && WireD.isRepresentable(item.fetchSelfId?.())
    ));

    packet
        .writeD(partnerActor.fetchId())
        .writeH(utils.size(tradableItems));

    tradableItems.forEach((item) => {
        writeTradeItem(packet, item);
    });

    return packet.fetchBuffer();
}

module.exports = tradeStart;
