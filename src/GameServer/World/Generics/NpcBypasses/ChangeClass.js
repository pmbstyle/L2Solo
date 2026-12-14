const ServerResponse = invoke('GameServer/Network/Response');
const ClassTransfer = invoke('GameServer/ClassTransfer');
const ThirdProfessionTrial = require('../../../Quest/ThirdProfessionTrial');
const TemplePriests = require('../../C4TemplePriests');
const NpcIndex = require('../../NpcObjectIndex');

const RACES = new Set(['human', 'elven', 'darkelven', 'orcdwarf']);

function nearbyPriest(session) {
    const npc = NpcIndex.nearbyTalkNpc(invoke('GameServer/World/World'), session);
    return npc && TemplePriests.handles(npc.fetchSelfId()) ? npc : null;
}

function actorBusy(session, actor) {
    if (!actor || session?.characterLeaving || session?.persistenceMode === 'ephemeral') return true;
    const isDead = typeof actor.state?.fetchDead === 'function' ? actor.state.fetchDead() : actor.isDead?.();
    if (isDead || actor.fetchIsOnline?.() === false) return true;
    if (actor.fetchPrivateStoreType?.()) return true;
    if (actor.state?.fetchCombats?.() || actor.state?.fetchHits?.() || actor.state?.fetchCasts?.()) return true;
    if (session.actor === actor && (session.activeTrade || session.trade || session.botTrade || session.activeEnchantItem)) return true;
    return false;
}

function html(session, npc, body) {
    session.dataSendToMe(ServerResponse.npcHtml(npc.fetchId(), body));
}

// Temple priests render their own data/Html/<selfId>.html; race menus are
// shared pages so the ritual text never repeats per priest.
function showFile(session, npc, filename, extraLinks = '') {
    if (!utils.fileExists(filename)) {
        utils.infoWarn('GameServer', 'html file "%s" does not exist', filename);
        return;
    }
    const page = utils.parseRawFile(filename);
    html(session, npc, extraLinks ? page.replace(/<\/body>/i, extraLinks + '</body>') : page);
    session.dataSendToMe(ServerResponse.actionFailed());
}

module.exports = async function changeClass(session, parts) {
    const actor = session?.actor;
    const talk = session?.activeNpcTalk;
    const priest = nearbyPriest(session);
    const usingAdmin = !priest && Boolean(session?.activeAdminPanel);
    const host = priest || (usingAdmin && actor ? { fetchId: () => actor.fetchId(), fetchSelfId: () => 7070 } : null);
    if (!host) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return { ok: false, reason: 'npc' };
    }

    if (parts[1] === 'menu' && RACES.has(parts[2])) {
        const trialLink = priest ? `<br><a action="bypass -h quest ${ThirdProfessionTrial.id} offer">Third Profession Field Trial</a><br>` : '';
        showFile(session, host, `data/Html/Gatekeeper/class-transfer-${parts[2]}.html`, trialLink);
        return;
    }
    if (parts[1] === 'main') {
        showFile(session, host, `data/Html/${host.fetchSelfId()}.html`);
        return;
    }

    const targetClassId = Number(parts[1]);
    if (!parts[1] || !Number.isInteger(targetClassId)) return;

    if (actorBusy(session, actor)) {
        html(session, host, '<html><body>Class Transfer:<br>You cannot change your class while in combat, trading, or busy.</body></html>');
        return { ok: false, reason: 'busy' };
    }

    // Keep ordinary bypass rejections immediate. NpcTalkResponse deliberately
    // does not await handlers, while the actual persisted transfer remains
    // asynchronous below.
    const preflight = ClassTransfer.eligibility(actor, targetClassId);
    if (!preflight.ok) {
        if (preflight.reason === 'wrong_profession') {
            html(session, host, '<html><body>Class Transfer:<br>This class transfer is not available for your current profession.</body></html>');
        }
        return preflight;
    }
    if (Number(actor.fetchLevel()) < preflight.requiredLevel) {
        html(session, host, `<html><body>Class Transfer:<br>You must be at least level <font color="LEVEL">${preflight.requiredLevel}</font> to perform this class transfer.</body></html>`);
        return { ok: false, reason: 'level', requiredLevel: preflight.requiredLevel };
    }

    // Both entry points share the character's quest queue so a simultaneous
    // level-only transfer cannot race a hand-in of the three trial marks.
    const result = await invoke('GameServer/Quest/QuestService').mutate(session, async () => {
        if (session.actor !== actor) {
            return { ok: false, reason: 'interrupted' };
        }
        if (usingAdmin) {
            if (!session.activeAdminPanel) return { ok: false, reason: 'npc' };
        } else {
            if (session.activeNpcTalk !== talk) return { ok: false, reason: 'interrupted' };
            if (!nearbyPriest(session)) return { ok: false, reason: 'npc' };
        }
        if (actorBusy(session, actor)) return { ok: false, reason: 'busy' };
        return ClassTransfer.transfer(session, targetClassId);
    });
    if (session.actor !== actor || (usingAdmin ? !session.activeAdminPanel : session.activeNpcTalk !== talk)) {
        if (result?.reason === 'npc') session.dataSendToMe?.(ServerResponse.actionFailed());
        return result;
    }
    if (!result.ok) {
        if (result.reason === 'level') {
            html(session, host, `<html><body>Class Transfer:<br>You must be at least level <font color="LEVEL">${result.requiredLevel}</font> to perform this class transfer.</body></html>`);
        } else if (result.reason === 'wrong_profession') {
            html(session, host, '<html><body>Class Transfer:<br>This class transfer is not available for your current profession.</body></html>');
        } else if (result.reason === 'persistence') {
            html(session, host, '<html><body>Class Transfer:<br>The class transfer could not be completed. Your previous profession was restored.</body></html>');
        } else if (result.reason === 'busy') {
            html(session, host, '<html><body>Class Transfer:<br>You cannot change your class while in combat, trading, or busy.</body></html>');
        } else if (result.reason === 'npc') {
            session.dataSendToMe?.(ServerResponse.actionFailed());
        }
        return result;
    }

    const className = parts.slice(2).join(' ') || 'new profession';
    html(session, host, `<html><body>Class Transfer:<br>Congratulations! You have successfully advanced your path and became a <font color="LEVEL">${className}</font>!<br><br><a action="bypass -h change-class main">Return</a></body></html>`);
    return result;
};

module.exports.statusParams = ClassTransfer.statusParams;
