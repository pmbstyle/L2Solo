const C4ProtocolNative = require('../../../C4ProtocolNative');
const PrivateStore = invoke('GameServer/PrivateStore');
module.exports = (session, buffer) => {
    if (!buffer || buffer.length < 5) {
        utils.infoWarn('PrivateStore', 'reject buy publish: short packet len=%d', buffer?.length || 0);
        return;
    }
    const count = C4ProtocolNative.decodeFields(buffer, 'd').ints[0];
    if (!PrivateStore.checkRowCount(session, PrivateStore.BUY, count)) return;
    if (buffer.length < 5 + count * 16) {
        utils.infoWarn('PrivateStore', 'reject buy publish for %s: len=%d count=%d', session?.actor?.fetchName?.() || 'unknown', buffer.length, count);
        return;
    }
    const flatRows = C4ProtocolNative.decodePrivateStoreListBuyRows(buffer, count);
    const rows = [];
    for (let i = 0; i < flatRows.length; i += 4) {
        rows.push({ selfId: flatRows[i], enchant: flatRows[i + 1], count: flatRows[i + 2], price: flatRows[i + 3] });
    }
    const published = PrivateStore.publishBuy(session, rows);
    const reject = () => {
        utils.infoWarn('PrivateStore', 'reject buy publish for %s: state=%d rows=%j', session?.actor?.fetchName?.() || 'unknown', session?.actor?.fetchPrivateStoreType?.() || 0, rows);
        session?.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed());
    };
    if (published && typeof published.then === 'function') {
        return published.then((ok) => { if (!ok) reject(); }).catch((error) => {
            utils.infoWarn('PrivateStore', 'async buy publish failed: %s', error.message);
            reject();
        });
    }
    if (!published) reject();
};
