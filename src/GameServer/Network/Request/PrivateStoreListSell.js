const C4ProtocolNative = require('../../../C4ProtocolNative');
const PrivateStore = invoke('GameServer/PrivateStore');
module.exports = (session, buffer) => {
    if (!buffer || buffer.length < 9) {
        utils.infoWarn('PrivateStore', 'reject sell publish: short packet len=%d', buffer?.length || 0);
        return;
    }
    const header = C4ProtocolNative.decodeFields(buffer, 'dd').ints;
    const packageSale = header[0] === 1;
    const count = header[1];
    // The C4 client can append optional fields after the rows. Lisvus validates
    // only that every declared row is present, not that this is the exact end.
    if (!PrivateStore.checkRowCount(session, PrivateStore.SELL, count)) return;
    if (buffer.length < 9 + count * 12) {
        utils.infoWarn('PrivateStore', 'reject sell publish for %s: len=%d packaged=%s count=%d', session?.actor?.fetchName?.() || 'unknown', buffer.length, packageSale, count);
        return;
    }
    const flatRows = C4ProtocolNative.decodePrivateStoreListSellRows(buffer, count);
    const rows = [];
    for (let i = 0; i < flatRows.length; i += 3) {
        rows.push({ objectId: flatRows[i], count: flatRows[i + 1], price: flatRows[i + 2] });
    }
    const published = PrivateStore.publishSell(session, packageSale, rows);
    const reject = () => {
        utils.infoWarn('PrivateStore', 'reject sell publish for %s: state=%d rows=%j', session?.actor?.fetchName?.() || 'unknown', session?.actor?.fetchPrivateStoreType?.() || 0, rows);
        session?.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed());
    };
    if (published && typeof published.then === 'function') {
        return published.then((ok) => { if (!ok) reject(); }).catch((error) => {
            utils.infoWarn('PrivateStore', 'async sell publish failed: %s', error.message);
            reject();
        });
    }
    if (!published) reject();
};
