const fs = require('fs');
const nodePath = require('path');
const ServerResponse = invoke('GameServer/Network/Response');

const HTML_ROOT = nodePath.resolve(__dirname, '../../../../data/Html');
const HTML_REAL_ROOT = fs.existsSync(HTML_ROOT) ? fs.realpathSync(HTML_ROOT) : HTML_ROOT;
const BYPASS_DIR = nodePath.resolve(__dirname, 'NpcBypasses');
const SAFE_HTML_TARGET = /^[A-Za-z0-9_-]+(?:\/[A-Za-z0-9_-]+)*$/;
const SAFE_BYPASS_COMMAND = /^[A-Za-z0-9_-]+$/;
const ALLOWED_BYPASS_HANDLERS = new Set(
    fs.readdirSync(BYPASS_DIR)
        .filter((name) => name.endsWith('.js'))
        .map((name) => name.slice(0, -3))
);

function isOutsideRoot(relative) {
    return !relative || relative === '..' || relative.startsWith(`..${nodePath.sep}`) || nodePath.isAbsolute(relative);
}

function resolveSafeHtmlPath(target) {
    if (typeof target !== 'string' || !SAFE_HTML_TARGET.test(target)) return null;
    const candidate = nodePath.resolve(HTML_ROOT, `${target}.html`);
    const relative = nodePath.relative(HTML_ROOT, candidate);
    if (isOutsideRoot(relative)) return null;
    if (!utils.fileExists(candidate)) return null;
    let stat;
    let realTarget;
    try {
        stat = fs.statSync(candidate);
        realTarget = fs.realpathSync(candidate);
    } catch {
        return null;
    }
    if (!stat.isFile()) return null;
    const realRelative = nodePath.relative(HTML_REAL_ROOT, realTarget);
    if (isOutsideRoot(realRelative)) return null;
    return realTarget;
}

function npcTalkResponse(session, data) {
    if (typeof data?.link !== 'string') return;
    let parts = data.link.split(' ');
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.log("npcTalkResponse link:", data.link, "parts:", parts);
    if (parts.length === 0 || !parts[0]) return;
    if (!['multisell', 'exchange-shop'].includes(parts[0])) session.activeMultiSell = null;

    if (parts[0] === 'quest') {
        const QuestService = invoke('GameServer/Quest/QuestService');
        QuestService.onEvent(session, { questId: parts[1], name: parts[2] }).catch((error) => {
            utils.infoWarn('Quest', 'failed to process quest event: %s', error.message);
            session.dataSendToMe(ServerResponse.actionFailed());
        });
        return;
    }

    if (parts[0] === 'html') {
        const activeNpc = session.activeNpcTalk;
        const questPage = /^(\d+)-quest$/.exec(parts[1] || '');
        if (questPage && activeNpc && Number(questPage[1]) === Number(activeNpc.selfId)) {
            const QuestService = invoke('GameServer/Quest/QuestService');
            const npc = {
                fetchSelfId: () => activeNpc.selfId,
                fetchId: () => activeNpc.objectId
            };
            QuestService.onTalk(session, npc).then((handled) => {
                if (handled) return;
                session.dataSendToMe(ServerResponse.npcHtml(
                    activeNpc.objectId,
                    '<html><body>You are either not on a quest that involves this NPC, or you don\'t meet this NPC\'s minimum quest requirements.<br></body></html>'
                ));
                session.dataSendToMe(ServerResponse.actionFailed());
            }).catch((error) => {
                utils.infoWarn('Quest', 'failed to open NPC quest dialog: %s', error.message);
                session.dataSendToMe(ServerResponse.actionFailed());
            });
            return;
        }

        const safeFilename = resolveSafeHtmlPath(parts[1]);
        if (safeFilename) {
            session.dataSendToMe(
                ServerResponse.npcHtml(activeNpc?.objectId ?? session.actor?.fetchId?.() ?? 0, utils.parseRawFile(safeFilename))
            );
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }
        utils.infoWarn('GameServer', 'html file "%s" does not exist or is not allowed', String(parts[1] ?? ''));
        return;
    }

    if (!SAFE_BYPASS_COMMAND.test(parts[0])) {
        utils.infoWarn('GameServer', 'Rejected invalid bypass command: %s', parts[0]);
        return;
    }

    // Convert spinal/snake case commands into PascalCase dynamic load routes
    const command = parts[0].replace(/[-_]([a-z])/g, (g) => g[1].toUpperCase());
    const handlerName = command.charAt(0).toUpperCase() + command.slice(1);
    if (!ALLOWED_BYPASS_HANDLERS.has(handlerName)) {
        utils.infoWarn('GameServer', 'Unhandled bypass command: %s', parts[0]);
        return;
    }

    try {
        const handler = invoke(`GameServer/World/Generics/NpcBypasses/${handlerName}`);
        if (typeof handler !== 'function') {
            utils.infoWarn('GameServer', 'Unhandled bypass command: %s', parts[0]);
            return;
        }
        const result = handler(session, parts);
        // Async bypasses (BotFriends) fail the same way as sync ones, not as an unhandled rejection.
        if (result && typeof result.catch === 'function') {
            result.catch((err) => utils.infoWarn('GameServer', 'Unhandled bypass command: %s, error: %s', parts[0], err?.message));
        }
    } catch (err) {
        utils.infoWarn('GameServer', 'Unhandled bypass command: %s, error: %s', parts[0], err.message);
    }
}

npcTalkResponse.items = { nextId: 10000000 };

module.exports = npcTalkResponse;
