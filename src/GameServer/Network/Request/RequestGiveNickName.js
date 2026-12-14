const C4ProtocolNative = require('../../../C4ProtocolNative');
const World = invoke('GameServer/World/World');
const ClanService = invoke('GameServer/Clan/ClanService');
const ServerResponse = invoke('GameServer/Network/Response');

function isLiveActorSession(session, actor) {
    return Boolean(session && actor && session.actor === actor && !session.characterLeaving && !session.socket?.destroyed);
}

function onlineSessionByName(name) {
    const lookup = String(name || '').toLowerCase();
    return (World.user?.sessions || []).find((session) => (
        String(session.actor?.fetchName?.() || '').toLowerCase() === lookup
    ));
}

function requestGiveNickName(session, buffer) {
    if (!session?.actor || session.characterLeaving) return Promise.resolve({ ok: false, code: 'no_actor' });
    if (!Buffer.isBuffer(buffer) || buffer.length < 5) {
        session.dataSendToMe?.(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: 'malformed_packet' });
    }
    let decoded;
    try {
        decoded = C4ProtocolNative.decodeFields(buffer, 'ss');
    } catch {
        session.dataSendToMe?.(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: 'malformed_packet' });
    }
    return consume(session, { name: decoded.strings[0], title: decoded.strings[1] });
}

function consume(session, data) {
    const actor = session?.actor;
    if (!actor || session.characterLeaving) {
        return Promise.resolve({ ok: false, code: 'no_actor' });
    }
    const clan = ClanService.clanForActor(actor);
    const member = clan?.members?.find((entry) => (
        String(entry.name || '').toLowerCase() === String(data.name || '').toLowerCase()
    ));
    const targetSession = member ? onlineSessionByName(member.name) : null;
    const targetActor = targetSession?.actor || null;

    if (!member || !targetActor) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: member ? 'target_offline' : 'not_member' });
    }

    return ClanService.setMemberTitle(actor, targetActor, data.title).then((result) => {
        if (!result.ok) {
            if (isLiveActorSession(session, actor)) session.dataSendToMe(ServerResponse.actionFailed());
            return result;
        }

        if (isLiveActorSession(targetSession, targetActor)) {
            targetSession.dataSendToMe(ServerResponse.userInfo(targetActor));
            targetSession.dataSendToOthers?.(ServerResponse.charInfo(targetActor), targetActor);
            targetSession.dataSendToOthers?.(ServerResponse.relationChanged(targetActor), targetActor);
        }
        return result;
    }).catch((err) => {
        utils.infoWarn('Clan', 'set clan member title failed: %s', err.message);
        if (isLiveActorSession(session, actor)) session.dataSendToMe(ServerResponse.actionFailed());
        return { ok: false, code: 'title_failed' };
    });
}

requestGiveNickName.consume = consume;
module.exports = requestGiveNickName;
