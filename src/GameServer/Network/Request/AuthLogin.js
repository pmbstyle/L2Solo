'use strict';

const Shared         = invoke('GameServer/Network/Shared');
const C4ProtocolNative = require('../../../C4ProtocolNative');
const AccountName    = invoke('AccountName');

function authLogin(session, buffer) {
    if (!session || session.accountId || session.actor || session.authPending || session.characterLeaving || session.socket?.destroyed) {
        return;
    }
    if (!Buffer.isBuffer(buffer)) {
        return dropSession(session, new Error('invalid login packet buffer'));
    }

    let decoded;
    try {
        decoded = C4ProtocolNative.decodeFields(buffer, 'sdd');
    } catch (error) {
        return dropSession(session, error);
    }

    const rawUsername = decoded.strings[0];
    const username = AccountName.resolve(rawUsername);

    // The client may hand over the same garbage the login server refused to
    // accept. An unusable name has no account, so drop the connection.
    if (!username) {
        return dropSession(session, new Error(
            `unusable account name in login packet: ${JSON.stringify(rawUsername)}`
        ));
    }

    return consume(session, {
        username: username,
        key2: decoded.ints[0],
        key1: decoded.ints[1]
    });
}

function consume(session, data) {
    session.authPending = true;
    let pending;
    try {
        pending = require('../../PlayerAutopilot/Runtime').enterGame(data, (account) => {
            if (session.socket?.destroyed || session.characterLeaving || session.accountId || session.actor) return;
            session.setAccountId(account);
            return Shared.fetchCharacters(session.accountId).then((characters) => {
                if (session.socket?.destroyed || session.characterLeaving || session.actor) return;
                Shared.enterCharacterHall(session, characters);
            });
        });
    } catch (error) {
        session.authPending = false;
        dropSession(session, error);
        return;
    }

    if (!pending || typeof pending.then !== 'function') {
        session.authPending = false;
        return pending;
    }

    return Promise.resolve(pending).then(
        () => {
            session.authPending = false;
        },
        (error) => {
            session.authPending = false;
            dropSession(session, error);
        }
    );
}

function dropSession(session, error) {
    session.error?.(error);
    session.socket?.destroy?.();
}

module.exports = authLogin;
