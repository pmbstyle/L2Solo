const SavedStats = require('../SavedStats');
const Lifecycle = require('./BackgroundPartyLifecycle');
const addon = require('../../../NativeAddon').createRequiredLoader(['botPopLeaderClaimPlan'])();

const strUndef = v => (v == null ? undefined : String(v));

// Called only inside the native transaction, after the runtime/worker fence.
// Move membership and revisions together; never rewind inventory or rewards.
function claim({ one, all, write, row: getRow, now, settleAgreement }, request) {
    const id = Number(request.characterId), playerId = Number(request.playerId);
    const authority = one(`SELECT c.clanId FROM characters c JOIN clans cl ON cl.id=c.clanId
        JOIN characters leader ON leader.id=cl.leaderId AND leader.clanId=cl.id
        WHERE c.id=? AND cl.leaderId=?`, [id, playerId]);
    if (!authority || request.isCurrent?.() !== true) return { ok: false, reason: 'clan_leader_changed' };
    const selected = getRow(id);
    if (!selected) return { ok: false, reason: 'missing_state' };
    if (request.expectedRevision !== undefined && Number(selected.simulationRevision) !== request.expectedRevision) {
        return { ok: false, reason: 'member_changed' };
    }
    if (one('SELECT 1 FROM board_trade_meetings WHERE actorA=? OR actorB=? LIMIT 1', [id, id])
        || invoke('GameServer/AfkTrade/TradeMeetingService').hasPreparation(id)) {
        return { ok: false, reason: 'trade_cancellation_pending' };
    }
    const timestamp = now(), selectedStats = SavedStats.merge(selected.statsJson, selected.mindJson);
    const partyId = selected.partyId || selectedStats.constPartySession?.groupId || selectedStats.playerPartyTakeover?.partyId;
    const party = partyId && one('SELECT * FROM bot_background_parties WHERE partyId=?', [partyId]);
    if (String(partyId || '') !== String(request.expectedPartyId || '')
        || (party?.revision ?? null) !== request.expectedPartyRevision || (party?.status || null) !== request.expectedPartyStatus) {
        return { ok: false, reason: 'party_changed' };
    }
    const ids = party ? JSON.parse(party.memberIdsJson || '[]').map(Number) : [id];
    if (!ids.includes(id)) return { ok: false, reason: 'party_changed' };
    if (request.expectedMembers && (ids.length !== request.expectedMembers.length || ids.some(m => !request.expectedMembers.includes(m)))) {
        return { ok: false, reason: 'party_changed' };
    }
    const rows = ids.map(getRow);
    if (rows.some(row => !row)) return { ok: false, reason: 'party_changed' };
    const partyStats = party ? JSON.parse(party.statsJson || '{}') : {};
    const plan = addon.botPopLeaderClaimPlan({
        characterId: id, timestamp: Number(timestamp), hasParty: Boolean(party),
        partyId: String(partyId || ''), partyStatus: String(party?.status || ''),
        partyLeaderId: Number(party?.leaderId), partyTakeoverPlayerId: Number(partyStats.playerTakeover?.playerId),
        fixedRoster: Boolean(partyStats.raidAdmission || partyStats.warOperation || partyStats.clanOperation
            || partyStats.raidEncounter || partyStats.objective?.kind === 'raid' || partyStats.objective?.sourceKind === 'raid'),
        partyMinSize: Number(request.partyMinSize),
        expectedMembers: request.expectedMembers ? Float64Array.from(request.expectedMembers, Number) : undefined,
        members: rows.map((row, idx) => {
            const stats = row ? SavedStats.merge(row.statsJson, row.mindJson) : null;
            return {
                characterId: Number(row ? row.characterId : ids[idx]), exists: Boolean(row),
                phase: String(row?.phase || ''), partyId: strUndef(row?.partyId),
                nextResolveAt: row?.nextResolveAt == null ? undefined : Number(row.nextResolveAt),
                constGroupId: strUndef(stats?.constPartySession?.groupId),
                constActive: Boolean(stats?.constPartySession?.active),
                constHasSaved: Boolean(stats?.constPartySession?.saved),
                hasConstSession: Boolean(stats?.constPartySession),
                takeoverPartyId: strUndef(stats?.playerPartyTakeover?.partyId),
                takeoverPlayerId: Number(stats?.playerPartyTakeover?.playerId)
            };
        })
    });
    if (!plan.ok) return { ok: false, reason: plan.reason ?? 'party_changed' };
    const { dissolve, leaderId, retainedIds, memberPlans } = plan, changedIds = new Set([id]);
    let payment = null;
    if (party) {
        const nextStats = { ...partyStats, ...(dissolve ? { partyBreakReason: 'clan_leader_invite' } : {}) };
        if (nextStats.agreement) nextStats.agreement = { ...nextStats.agreement, leaderId, memberIds: retainedIds,
            ...(nextStats.agreement.materialNeeds ? { materialNeeds: nextStats.agreement.materialNeeds.filter(need => retainedIds.includes(Number(need.characterId))) } : {}) };
        const proposed = { ...party, memberIdsJson: JSON.stringify(retainedIds),
            status: dissolve ? 'dissolved' : party.status, statsJson: JSON.stringify(nextStats) };
        payment = settleAgreement(party, proposed);
        const coverage = require('./BackgroundPartyComposition').roleCoverage(dissolve ? []
            : rows.filter(row => Number(row.characterId) !== id).map(row => ({ stats: SavedStats.merge(row.statsJson, row.mindJson) })));
        write(`UPDATE bot_background_parties SET memberIdsJson=?,leaderId=?,status=?,nextResolveAt=?,
            roleCoverageJson=?,statsJson=?,updatedAt=?,revision=revision+1 WHERE partyId=?`,
        [proposed.memberIdsJson, leaderId, proposed.status, dissolve ? null : party.nextResolveAt,
            JSON.stringify(coverage), payment.row.statsJson, timestamp, partyId]);
    }
    for (let i = 0; i < rows.length; i++) {
        const row = getRow(rows[i].characterId), mp = memberPlans[i];
        let stats = SavedStats.merge(row.statsJson, row.mindJson);
        const checkpoint = stats.constPartySession;
        let activity = row.activity, spotId = row.spotId;
        if (mp.released) {
            const next = Lifecycle.releaseMember({ characterId: row.characterId, phase: row.phase, activity,
                spotId, party: { partyId: row.partyId }, stats }, timestamp, 'clan_leader_invite', partyStats.objective);
            stats = next.stats; activity = next.activity; spotId = next.spotId;
            delete stats.playerPartyTakeover;
        } else stats.leaderId = leaderId;
        if (mp.constAction === 'delete') delete stats.constPartySession;
        else if (mp.constAction === 'detach') stats.constPartySession = { ...checkpoint, groupId: null,
            saved: { ...checkpoint.saved, partyId: null, fields: { ...checkpoint.saved.fields, backgroundPartyId: null, leaderId: null } } };
        else if (mp.constAction === 'update_leader') stats.constPartySession = { ...checkpoint,
            saved: { ...checkpoint.saved, fields: { ...checkpoint.saved.fields, leaderId } } };
        if (mp.forceHuntingActivity) activity = 'hunting';
        if (mp.active) {
            for (const key of ['travel', 'pvpEncounter', 'coldCompetition', 'supplyErrand', 'mammonReturn',
                'restUntil', 'partyMarketReturn', 'marketReturn', 'clanPartyObjective']) delete stats[key];
            stats.leaderId = null;
        }
        const columns = SavedStats.statsColumns(stats);
        const phase = mp.active ? 'hot' : mp.released && checkpoint && !checkpoint.active ? 'cold' : row.phase;
        write(`UPDATE bot_life_state SET phase=?,activity=?,partyId=?,spotId=?,nextResolveAt=?,statsJson=?,mindJson=?,
            updatedAt=?,simulationRevision=simulationRevision+1 WHERE characterId=?`,
        [phase, activity, mp.clearPartyId ? null : row.partyId, spotId,
            mp.active ? null : row.nextResolveAt || timestamp + 1000, columns.statsJson, columns.mindJson, timestamp, row.characterId]);
        changedIds.add(Number(row.characterId));
    }
    const operations = all("SELECT operationId FROM clan_operation_members WHERE characterId=? AND status='active'", [id]);
    for (const { operationId } of operations) {
        write("UPDATE clan_operations SET status='cancelled',reasonCode='clan_leader_invite',resolvedAt=?,updatedAt=? WHERE id=? AND status='active'",
            [timestamp, timestamp, operationId]);
        write("UPDATE clan_operation_members SET status='released',releasedAt=? WHERE operationId=? AND status='active'", [timestamp, operationId]);
    }
    return { ok: true, rows: [...changedIds].map(getRow),
        inventories: [...(payment?.touched || [])].map(characterId => ({ characterId,
            items: all('SELECT * FROM items WHERE characterId=?', [characterId]) })),
        party: party && one('SELECT * FROM bot_background_parties WHERE partyId=?', [partyId]) };
}

module.exports = { claim };
