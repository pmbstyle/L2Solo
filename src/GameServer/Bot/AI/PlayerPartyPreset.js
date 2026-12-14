'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanPartyNormalizePreset',
    'botAiPlanPartyDescribePreset',
    'botAiPlanPartyValidateExistingGroups',
    'botAiPlanPartyAuditRestoration'
])();
const commands = () => invoke('GameServer/Bot/AI/ClanCommandParty');
const party = () => invoke('GameServer/Bot/AI/PartyCompanionService');
const database = () => invoke('Database');
const id = session => Number(session?.actor?.fetchId?.());
const reference = session => ({ id: id(session), name: session.actor.fetchName() });

function tell(operation, message) {
    if (operation.player.actor !== operation.actor || operation.actor.fetchIsOnline?.() === false) return;
    operation.player.dataSendToMe(invoke('GameServer/Network/Response').speak(operation.actor, { kind: 0, text: message }));
}

function fail(message) {
    const error = new Error(message);
    error.playerMessage = message;
    throw error;
}

function current(operation) {
    return !operation.cancelled && operation.player.partyPresetOperation === operation
        && operation.player.actor === operation.actor && commands().authorized(operation.player);
}

function check(operation) {
    if (!current(operation)) fail('Party operation cancelled.');
}

function cancel(player) {
    if (player?.partyPresetOperation) player.partyPresetOperation.cancelled = true;
}

function normalize(value, ownerId) {
    const toMember = (row) => ({
        id: typeof row?.id === 'number' ? row.id : undefined,
        name: typeof row?.name === 'string' ? row.name : undefined
    });
    try {
        return addon.botAiPlanPartyNormalizePreset({
            validRoot: Boolean(value && typeof value === 'object'),
            version: typeof value?.version === 'number' ? value.version : undefined,
            main: Array.isArray(value?.main) ? value.main.map(toMember) : undefined,
            additional: Array.isArray(value?.additional) ? value.additional.map((g) => ({
                leaderId: typeof g?.leaderId === 'number' ? g.leaderId : undefined,
                members: Array.isArray(g?.members) ? g.members.map(toMember) : undefined
            })) : undefined
        }, Number(ownerId));
    } catch (err) {
        fail(err.message);
    }
}

function describe(player, value) {
    const roster = normalize(value, id(player));
    const groups = [...(player.commandParties?.values() || [])].filter(group => group.leaderAssigned && commands().current(group));
    return addon.botAiPlanPartyDescribePreset(
        String(player.actor.fetchName()),
        roster,
        party().membersForLeader(player).map(id),
        groups.map(group => commands().roster(group).map(id))
    );
}

async function settleParties(operation) {
    const groups = [...(operation.player.commandParties?.values() || [])].filter(group => group.active);
    await Promise.all(groups.map(group => group.pending));
    check(operation);
}

async function saveComposition(operation) {
    await settleParties(operation);
    const player = operation.player;
    const groups = [...(player.commandParties?.values() || [])].filter(group => group.active);
    if (groups.some(group => !group.leaderAssigned || !commands().current(group)))
        fail('An additional party is still assembling. Try .partysave again.');
    const main = party().membersForLeader(player);
    if (!main.length) fail('No active main party to save.');
    const roster = normalize({
        version: 1, main: main.map(reference),
        additional: groups.map(group => ({ leaderId: id(group.owner), members: commands().roster(group).map(reference) }))
    }, id(player));
    await database().savePartyPreset(id(player), roster);
    check(operation);
    tell(operation, `Saved main party (${roster.main.length + 1} members) and ${roster.additional.length} additional parties.`);
    return { ok: true, roster };
}

function existingGroups(player, roster) {
    const groups = [...(player.commandParties?.values() || [])].filter(group => group.active);
    let matchedIndices;
    try {
        matchedIndices = addon.botAiPlanPartyValidateExistingGroups(
            party().membersForLeader(player).map(id),
            groups.map(group => ({
                currentAndAssigned: Boolean(commands().current(group) && group.leaderAssigned),
                memberIds: commands().roster(group).map(id)
            })),
            roster
        );
    } catch (err) {
        fail(err.message);
    }
    return matchedIndices.map(idx => (idx != null ? groups[idx] : null));
}

async function restoreComposition(operation) {
    const player = operation.player;
    const [row] = await database().fetchPartyPreset(id(player));
    check(operation);
    if (!row) fail('No saved party composition. Use .partysave first.');
    let decoded;
    try { decoded = JSON.parse(row.rosterJson); } catch { fail('Invalid saved party composition. Use .partysave again.'); }
    const roster = normalize(decoded, id(player));
    await settleParties(operation);
    const groups = existingGroups(player, roster);
    const savedMembers = [...roster.main, ...roster.additional.flatMap(group => group.members)];
    const rows = await database().execute(['SELECT id, name FROM characters WHERE id IN (' + savedMembers.map(() => '?').join(',') + ')',
        savedMembers.map(member => member.id)], 'party-preset:characters');
    check(operation);
    const names = new Map(rows.map(member => [Number(member.id), member.name]));
    const unavailable = [];
    const missing = (member, reason) => {
        if (!unavailable.some(entry => entry.id === member.id))
            unavailable.push({ ...member, name: names.get(member.id) || member.name, reason });
    };
    const world = invoke('GameServer/World/World');
    const operationCurrent = () => current(operation);
    tell(operation, 'Restoring saved parties...');
    for (const member of roster.main) {
        check(operation);
        if (party().membersForLeader(player).some(session => id(session) === member.id)) continue;
        const name = names.get(member.id);
        if (!name) { missing(member, 'character_missing'); continue; }
        const accepted = await world.inviteBotByName(player, operation.actor, name, undefined, 'party_restore',
            { isCurrent: operationCurrent });
        check(operation);
        if (!accepted || !party().membersForLeader(player).some(session => id(session) === member.id)) missing(member, 'invite_refused');
    }
    for (let index = 0; index < roster.additional.length; index++) {
        check(operation);
        const saved = roster.additional[index];
        const leader = saved.members.find(member => member.id === saved.leaderId);
        const leaderName = names.get(saved.leaderId);
        if (!leaderName || !party().membersForLeader(player).length) {
            missing(leader, leaderName ? 'main_party_unavailable' : 'character_missing');
            continue;
        }
        let group = groups[index];
        if (!group) {
            const before = new Set(player.commandParties?.keys() || []);
            commands().handleCommand(player, `.createparty ${leaderName}`, operationCurrent);
            group = [...(player.commandParties?.values() || [])].find(candidate => !before.has(candidate.number));
            groups[index] = group;
            if (group) await group.pending;
            check(operation);
            if (!group?.active || !commands().current(group) || id(group.owner) !== saved.leaderId) {
                missing(leader, 'leader_unavailable');
                continue;
            }
        } else {
            if (!commands().roster(group).some(session => id(session) === saved.leaderId)) {
                await commands().recruit(group, leaderName, operationCurrent);
                check(operation);
            }
            if (!group.active || !commands().current(group) || !commands().roster(group).some(session => id(session) === saved.leaderId)) {
                missing(leader, 'leader_unavailable');
                continue;
            }
            if (id(group.owner) !== saved.leaderId) commands().handleCommand(player, `.leader-p${group.number} ${leaderName}`);
        }
        for (const member of saved.members) {
            check(operation);
            if (!commands().current(group)) break;
            if (commands().roster(group).some(session => id(session) === member.id)) continue;
            const name = names.get(member.id);
            if (!name) { missing(member, 'character_missing'); continue; }
            await commands().recruit(group, name, operationCurrent);
            check(operation);
            if (!commands().roster(group).some(session => id(session) === member.id)) missing(member, 'invite_refused');
        }
    }
    check(operation);
    // Later invitations yield to chat and lifecycle actions; audit all parties together.
    const audit = addon.botAiPlanPartyAuditRestoration(
        roster,
        party().membersForLeader(player).map(id),
        roster.additional.map((_, index) => {
            const group = groups[index];
            const active = Boolean(group && commands().current(group));
            return {
                present: active,
                number: active ? Number(group.number) : 0,
                ownerId: active ? id(group.owner) : 0,
                memberIds: active ? commands().roster(group).map(id) : []
            };
        }),
        unavailable,
        [...names.entries()].map(([charId, charName]) => ({ id: charId, name: String(charName) }))
    );
    for (const msg of audit.messages) tell(operation, msg);
    return { ok: true, complete: audit.complete, main: audit.mainCount, additional: audit.additional, unavailable: audit.unavailable };
}

function start(player, action) {
    const operation = { player, actor: player?.actor, action, cancelled: false };
    if (!commands().authorized(player)) {
        if (operation.actor) tell(operation, 'A clan leader is required to save or restore parties.');
        return Promise.resolve({ ok: false, reason: 'not_clan_leader' });
    }
    if (player.partyPresetOperation) {
        tell(operation, 'A party save or restore is already in progress.');
        return Promise.resolve({ ok: false, reason: 'busy' });
    }
    player.partyPresetOperation = operation;
    operation.promise = (async () => {
        try { return await (action === 'save' ? saveComposition(operation) : restoreComposition(operation)); }
        catch (error) {
            const cancelled = !current(operation);
            if (player.partyPresetOperation === operation)
                tell(operation, cancelled ? 'Party operation cancelled.' : error.playerMessage || 'Could not save or restore parties. Try again.');
            if (!cancelled && !error.playerMessage) utils.infoWarn('PartySave', '%s failed: %s', action, error.message);
            return { ok: false, reason: cancelled ? 'cancelled' : error.playerMessage ? 'unavailable' : 'error' };
        } finally {
            if (player.partyPresetOperation === operation) delete player.partyPresetOperation;
        }
    })();
    return operation.promise;
}

function handleCommand(player, text) {
    const match = /^\.(partysave|partyrestore)$/i.exec(String(text || '').trim());
    if (!match) return false;
    start(player, match[1].toLowerCase() === 'partysave' ? 'save' : 'restore');
    return true;
}

module.exports = { save: player => start(player, 'save'), restore: player => start(player, 'restore'), describe, cancel, handleCommand };
