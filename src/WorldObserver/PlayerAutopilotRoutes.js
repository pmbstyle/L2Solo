const base = '/observer/api/autopilot';

function error(statusCode, message) { throw Object.assign(new Error(message), { statusCode }); }

function routes(request, response, url, { readJsonBody, sendJson, loopbackRequest }) {
    if (!url.pathname.startsWith(base + '/')) return false;
    const op = url.pathname.slice(base.length + 1);
    const method = op === 'status' ? 'GET' : 'POST';
    async function respond() {
        if (!['status', 'start', 'stop'].includes(op)) error(404, 'Unknown command.');
        if (!loopbackRequest(request)) error(403, 'Open autopilot on the computer running the game server.');
        if (request.method !== method) { response.setHeader('Allow', method); error(405, 'Method not allowed.'); }
        const Autopilot = require('../GameServer/PlayerAutopilot/Runtime');
        if (method === 'POST') {
            if (request.headers['content-type']?.split(';')[0] !== 'application/json') error(415, 'Expected JSON.');
            const input = await readJsonBody(request, 2048);
            const id = input?.characterId;
            const account = await Autopilot.characterAccount(id);
            if (op === 'start') await Autopilot.start(account, id, input.goal);
            else await Autopilot.stop(account, id);
        }
        return Autopilot.overview();
    }
    respond().then(result => sendJson(response, result)).catch(err => {
        if (!err.statusCode) utils.infoWarn('Autopilot', 'observer request failed: %s', err.stack || err);
        sendJson(response, { error: err.statusCode ? err.message : 'Autopilot request failed.' }, err.statusCode || 500);
    });
    return true;
}

module.exports = routes;
