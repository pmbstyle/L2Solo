const C4ProtocolNative = require('../../../C4ProtocolNative');
const ClanService = invoke('GameServer/Clan/ClanService');
const ServerResponse = invoke('GameServer/Network/Response');

function isLiveActorSession(session, actor) {
    return Boolean(session && actor && session.actor === actor && !session.characterLeaving && !session.socket?.destroyed);
}

function requestOustPledgeMember(session, buffer) {
    if (!session?.actor || session.characterLeaving) return Promise.resolve({ ok: false, code: 'no_actor' });
    if (!Buffer.isBuffer(buffer) || buffer.length < 3) {
        session.dataSendToMe?.(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: 'malformed_packet' });
    }
    let decoded;
    try {
        decoded = C4ProtocolNative.decodeFields(buffer, 's');
    } catch {
        session.dataSendToMe?.(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: 'malformed_packet' });
    }

    return consume(session, { name: decoded.strings[0] });
}

function consume(session, data) {
    const actor = session?.actor;
    if (!actor || session.characterLeaving) {
        return Promise.resolve({ ok: false, code: 'no_actor' });
    }
    const clan = ClanService.clanForActor(actor);
    if (!clan || !ClanService.isLeader(actor, clan)) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: 'not_authorized' });
    }

    const member = clan.members.find((entry) => entry.name.toLowerCase() === String(data.name || '').toLowerCase());
    const targetSession = member ? ClanService.onlineSessionByActorId(member.id) : null;
    const targetActor = targetSession?.actor;
    if (!member || Number(member.id) === Number(actor.fetchId())) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: member ? 'leader_cannot_leave' : 'not_member' });
    }

    return ClanService.removeMemberById(clan, member.id, { force: true, actor: targetActor }).then((result) => {
        if (!result.ok) {
            if (isLiveActorSession(session, actor)) session.dataSendToMe(ServerResponse.actionFailed());
            return result;
        }
        if (isLiveActorSession(targetSession, targetActor)) {
            targetSession.dataSendToMe(ServerResponse.userInfo(targetActor));
            targetSession.dataSendToMe(ServerResponse.pledgeShowMemberListDelete(member.name));
            targetSession.dataSendToOthers?.(ServerResponse.charInfo(targetActor), targetActor);
            targetSession.dataSendToOthers?.(ServerResponse.relationChanged(targetActor), targetActor);
        }
        ClanService.onlineSessions(result.clan).forEach((memberSession) => {
            memberSession.dataSendToMe(ServerResponse.pledgeShowMemberListDelete(member.name));
            memberSession.dataSendToMe(ServerResponse.pledgeShowInfoUpdate(result.clan));
        });
        return result;
    }).catch((err) => {
        utils.infoWarn('Clan', 'oust clan member failed: %s', err.message);
        if (isLiveActorSession(session, actor)) session.dataSendToMe(ServerResponse.actionFailed());
        return { ok: false, code: 'oust_failed' };
    });
}

requestOustPledgeMember.consume = consume;
module.exports = requestOustPledgeMember;
