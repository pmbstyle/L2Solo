'use strict';

const PREFIX = 'L2SOLO_SIEGE_TACTICS_V1\n';
const text = (value, size) => String(value ?? '').replace(/[\u0000-\u001f\u007f]/g, ' ').slice(0, size);
const xyz = point => [point.locX, point.locY, point.locZ].map(Math.round);

function encode(model, castleId, revision, message) {
    const plan = model?.plan;
    const waiting = model?.parties.find(group => group.members.some(member => member.action === 'siege_waiting_for_ranged'));
    const notice = waiting && `${waiting.leader}'s party needs ranged support. Reinforce its clear order.`;
    const lines = [['state', revision, castleId, text(model?.castle, 24), Number(Boolean(model?.active)),
        Number(Boolean(model?.registered)), Number(Boolean(model?.ready)),
        text(message || notice || (model?.defending ? 'Castle defense: hold a post or choose a field objective to counterattack.' : ''), 96)]];
    if (model?.registered) {
        for (const group of model.parties) {
            lines.push(['party', group.key, text(group.leader, 24), text(group.excluded?.join(', '), 80)]);
            for (const member of group.members) lines.push(['member', group.key, member.id, text(member.name, 24), ...xyz(member.loc),
                Number(member.alive), Number(member.engineer), text(member.action, 28)]);
        }
        for (const target of model.targets) {
            // Keep the low six V1 bits intact. The remaining bits carry the shared passage ID.
            const flags = (target.done ? 1 : 0) | (target.wall ? 2 : 0) | (target.golem ? 4 : 0) | (target.clear ? 8 : 0)
                | (target.holdOnly ? 16 : 0) | (target.passageOpen ? 32 : 0) | ((target.passageId || 0) << 6);
            lines.push(['target', target.key, text(target.label, 36), ...xyz(target.point), flags]);
        }
        for (const order of plan?.active || []) {
            lines.push(['active', order.id, order.kind, order.target, order.groups.join(','), order.engineer || 0, order.backup || 0]);
        }
    }
    const payload = PREFIX + lines.map(fields => fields.join('\t')).join('\n');
    if (payload.length <= 8192) return payload;
    return PREFIX + ['state', revision, castleId, text(model?.castle, 24), 0, 0, 0, 'Formation exceeds the C4 window capacity.'].join('\t');
}

module.exports = { PREFIX, encode };
