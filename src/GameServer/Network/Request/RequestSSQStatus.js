'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');

module.exports = function requestSSQStatus(session, buffer) {
    if (!session.actor || buffer?.length !== 2) return;
    const [page] = C4ProtocolNative.decodeFields(buffer, 'c').ints;
    if (page >= 1 && page <= 4) session.dataSendToMe(require('../../Events/SevenSigns').status(session.actor, page));
};
