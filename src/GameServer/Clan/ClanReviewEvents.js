'use strict';

const loadNative = require('../../NativeAddon').createRequiredLoader(['BotPopCbReviewStore']);
const ClanRules = require('./ClanRules');
const SavedSkills = require('../Bot/SavedSkills');

const PROOF_ID = ClanRules.LEVEL_REQUIREMENTS[2].itemId;
const store = new (loadNative().BotPopCbReviewStore)(PROOF_ID);
const listeners = new Set();
const reservationListeners = new Set();
let unsubscribeBoard = null, generation = 0, wake = null, relevantTree = null;
let recruitmentCount = 0, proofWaiterCount = 0, leaderCount = 0, trackedCount = 0;
const syncCounts = (c) => {
    recruitmentCount = c.recruitmentCount; proofWaiterCount = c.proofWaiterCount;
    leaderCount = c.leaderCount; trackedCount = c.trackedCount;
};

function emitChanged(clanId, cause) {
    for (const listener of listeners) {
        try { listener(clanId, cause); } catch (error) { global.utils?.infoWarn?.('ClanReview', '%s', error?.message || error); }
    }
    try { wake?.(); } catch (error) { global.utils?.infoWarn?.('ClanReview', '%s', error?.message || error); }
}

function cashLevelGoal(clan, goal = clan?.state?.goal) {
    const level = Number(clan?.level);
    return String(clan?.state?.mode || '') === 'autonomous'
        && (level === 0 || level === 1) && goal?.type === 'level'
        && goal.controlledBy !== 'player' && Number(goal.target?.level) === level + 1;
}

function changed(clanId, cause = 'clan_input') {
    const id = Number(clanId);
    if (!Number.isSafeInteger(id) || id <= 0) return false;
    const text = String(cause);
    if (!store.changed(id, text)) return false;
    emitChanged(id, text);
    return true;
}

function leaderSpChanged(leaderId, beforeSp, afterSp) {
    if (!leaderCount || !Number.isFinite(beforeSp) || !Number.isFinite(afterSp) || beforeSp < 0) return false;
    const clanId = store.leaderSpChanged(Number(leaderId), beforeSp, afterSp);
    if (clanId == null) return false;
    emitChanged(clanId, 'leader_sp');
    return true;
}

function resolveWatchDemand(clan) {
    const demand = clan.state?.recruitmentDemand;
    const owner = clan.state?.[demand?.ownerSection || 'goal'];
    if (clan.state?.mode === 'autonomous' && demand && owner && owner.status !== 'completed'
        && owner.controlledBy !== 'player' && (!demand.goalKey || demand.goalKey === owner.goalKey)) return demand;
    const scan = clan.state?.recruitmentScan;
    const scanOwner = clan.state?.[scan?.ownerSection || 'goal'];
    if (clan.state?.mode === 'autonomous' && scan && (scan.goalKey || null) === (scanOwner?.goalKey || null)
        && scanOwner?.status !== 'completed' && scanOwner?.controlledBy !== 'player') return scan;
    return null;
}

function packDemand(demand = {}) {
    const reqs = Array.isArray(demand.requirements) ? demand.requirements : [];
    return {
        classIds: (demand.classIds || []).map(Number),
        status: String(demand.status || ''),
        minLevel: Number(demand.minLevel) || 1,
        maxLevel: Number(demand.maxLevel) || 100,
        recipeIds: [...Array.from(demand.source?.recipes || [], Number), ...reqs.filter((r) => r.kind === 'craft').map((r) => Number(r.recipeId))],
        sourceIds: reqs.filter((r) => r.kind === 'spoil').map((r) => String(r.spotId)),
        skillIds: demand.skillIds ? demand.skillIds.map(Number) : undefined
    };
}

function watchRecruitment(clanId, demand = {}) {
    const res = store.watchRecruitment(Number(clanId), packDemand(demand));
    syncCounts(res.counts);
    return res.ok;
}

function unwatchRecruitment(clanId) {
    const res = store.unwatchRecruitment(Number(clanId));
    syncCounts(res.counts);
    return res.ok;
}

function syncRecruitment(clan) {
    const id = Number(clan?.id);
    if (!(id > 0)) return;
    const demand = resolveWatchDemand(clan);
    if (demand) watchRecruitment(id, demand);
    else unwatchRecruitment(id);
}

function track(clan) {
    const id = Number(clan?.id);
    if (!(id > 0)) return;
    const wanted = [];
    for (const goal of [clan.state?.goal, clan.state?.productionGoal]) {
        if (goal?.status === 'completed') continue;
        const itemId = Number(goal?.target?.itemId || goal?.target?.selfId);
        if (itemId > 0) wanted.push(itemId);
        for (const item of goal?.plan?.craft?.materials || []) if (Number(item.selfId) > 0) wanted.push(Number(item.selfId));
    }
    for (const member of clan.members || []) {
        const plan = member.stats?.equipmentPlan;
        for (const itemId of [plan?.target?.selfId, plan?.next?.itemId]) if (Number(itemId) > 0) wanted.push(Number(itemId));
        for (const item of plan?.materials || []) if (Number(item.selfId) > 0) wanted.push(Number(item.selfId));
    }
    const level = Number(clan.level);
    const reqSp = ClanRules.LEVEL_REQUIREMENTS[level]?.sp;
    const demand = resolveWatchDemand(clan);
    syncCounts(store.track({
        clanId: id, level, mode: String(clan.state?.mode || ''), leaderId: Number(clan.leaderId),
        requiredSp: reqSp !== undefined ? Number(reqSp) : undefined, cashLevelGoal: cashLevelGoal(clan),
        wantedItemIds: wanted, watchDemand: demand ? packDemand(demand) : undefined
    }));
}

function boardChanged(change) {
    if (!proofWaiterCount) return;
    const hasSelfIds = Boolean(change.selfIds);
    const selfIds = hasSelfIds ? Float64Array.from(change.selfIds, Number) : new Float64Array(0);
    for (const id of store.boardChanged(Boolean(change.reset), change.ready === true, hasSelfIds, selfIds)) {
        emitChanged(id, 'offer_posted');
    }
}

function syncRelevantSkills() {
    const Data = invoke('GameServer/DataCache');
    if (relevantTree === Data.skills) return;
    relevantTree = Data.skills;
    const ids = [254, 42, 172, 239];
    const Rules = invoke('GameServer/Skills/C4SkillRules');
    for (const skill of Data.skills || []) {
        if (skill.template?.passive) continue;
        const rule = Rules.resolve({ selfId: skill.selfId, level: 1 });
        if (rule.effectType === 'buff' || [Rules.HEAL, Rules.HEAL_HOT, Rules.HOT, Rules.HEAL_PERCENT,
            Rules.DAMAGE, Rules.DAMAGE_EFFECT, Rules.DRAIN, Rules.DEATH_LINK, Rules.BLOW].includes(rule.skillType)) {
            ids.push(Number(skill.selfId));
        }
    }
    store.setRelevantSkills(Float64Array.from(ids));
}

function commitCandidateInputs() {
    const { notifiedClans, flippedReservations } = store.commitCandidateInputs();
    for (const clanId of notifiedClans) emitChanged(clanId, 'recruitment_input');
    if (flippedReservations.length) {
        for (const listener of reservationListeners) {
            try { listener(flippedReservations); } catch (error) { global.utils?.infoWarn?.('ClanReview', '%s', error?.message || error); }
        }
    }
}

const watchedCandidate = (classId, level, available, clanId) => (
    available && recruitmentCount > 0 ? store.watchedCandidate(Number(classId), Number(level), true, Number(clanId)) : false
);

function candidateInput(classId, level, available, clanId, skillId = null) {
    if (!available || !recruitmentCount) return;
    if (skillId !== null) {
        if (!watchedCandidate(classId, level, true, clanId)) return;
        syncRelevantSkills();
    }
    store.candidateInput(Number(classId), Number(level), true, Number(clanId), skillId !== null ? Number(skillId) : undefined);
}

function recipeInput(classId, level, available, clanId, recipeId) {
    if (!available || !recruitmentCount) return;
    store.recipeInput(Number(classId), Number(level), true, Number(clanId), Number(recipeId));
}

function savedCapabilitiesChanged(classId, level, available, clanId, before, after) {
    if (!watchedCandidate(classId, level, available, clanId) || before === after) return;
    syncRelevantSkills();
    const learned = (raw) => {
        const [skills, source] = JSON.parse(raw);
        return Array.isArray(skills) && !['tree', 'unresolved'].includes(source) ? SavedSkills.unpack(skills) : [];
    };
    store.savedCapabilitiesDiff(
        Number(classId), Number(level), true, Number(clanId),
        learned(before).map((s) => ({ selfId: Number(s.selfId), sig: JSON.stringify(s) })),
        learned(after).map((s) => ({ selfId: Number(s.selfId), sig: JSON.stringify(s) }))
    );
}

function attach(connection) {
    const rows = connection.prepare("SELECT characterId, COUNT(*) AS count FROM main.clan_operation_members WHERE status = 'active' GROUP BY characterId").all();
    store.setActiveReservations(Float64Array.from(rows, (r) => Number(r.characterId)), Float64Array.from(rows, (r) => Number(r.count)));
    connection.function('clan_op_reservation_delta', (characterId, delta) => { store.recordReservationDelta(Number(characterId), Number(delta)); return null; });
    connection.function('clan_candidate_recipe', (classId, level, available, clanId, recipeId) => { recipeInput(classId, level, available, clanId, recipeId); return null; });
    connection.function('clan_candidate_input', (classId, level, available, clanId, skillId) => { candidateInput(classId, level, available, clanId, skillId); return null; });
    connection.function('clan_candidate_watched', (classId, level, available, clanId) => Number(watchedCandidate(classId, level, available, clanId)));
    connection.function('clan_candidate_saved_capability', (classId, level, available, clanId, before, after) => {
        savedCapabilitiesChanged(classId, level, available, clanId, before, after); return null;
    });
    const call = (prefix) => `SELECT clan_candidate_input(${prefix}.classId,${prefix}.level,${prefix}.joinAvailability,${prefix}.clanId,NULL);`;
    const byId = (id, skillId = 'NULL') => `SELECT clan_candidate_input(classId,level,joinAvailability,clanId,${skillId})
        FROM bot_party_candidate_projection WHERE characterId = ${id};`;
    const recipeById = (prefix) => `SELECT clan_candidate_recipe(classId,level,joinAvailability,clanId,${prefix}.recipeId)
        FROM bot_party_candidate_projection WHERE characterId=${prefix}.characterId;`;
    connection.exec(`
        CREATE TEMP TRIGGER clan_candidate_added AFTER INSERT ON main.bot_party_candidate_projection BEGIN ${call('NEW')} END;
        CREATE TEMP TRIGGER clan_candidate_removed AFTER DELETE ON main.bot_party_candidate_projection BEGIN ${call('OLD')} END;
        CREATE TEMP TRIGGER clan_candidate_available AFTER UPDATE OF classId,level,clanId,joinAvailability ON main.bot_party_candidate_projection
        WHEN OLD.classId IS NOT NEW.classId OR OLD.level IS NOT NEW.level OR OLD.clanId IS NOT NEW.clanId
            OR OLD.joinAvailability IS NOT NEW.joinAvailability BEGIN ${call('OLD')} ${call('NEW')} END;
        CREATE TEMP TRIGGER clan_candidate_skills_added AFTER INSERT ON main.skills BEGIN ${byId('NEW.characterId', 'NEW.selfId')} END;
        CREATE TEMP TRIGGER clan_candidate_skills_removed AFTER DELETE ON main.skills BEGIN ${byId('OLD.characterId', 'OLD.selfId')} END;
        CREATE TEMP TRIGGER clan_candidate_skills_updated AFTER UPDATE OF level ON main.skills
        WHEN OLD.level IS NOT NEW.level BEGIN ${byId('NEW.characterId', 'NEW.selfId')} END;
        CREATE TEMP TRIGGER clan_candidate_recipe_added AFTER INSERT ON main.character_recipes BEGIN ${recipeById('NEW')} END;
        CREATE TEMP TRIGGER clan_candidate_recipe_removed AFTER DELETE ON main.character_recipes BEGIN ${recipeById('OLD')} END;
        CREATE TEMP TRIGGER clan_candidate_recipe_updated AFTER UPDATE OF recipeId,characterId ON main.character_recipes
        WHEN OLD.recipeId IS NOT NEW.recipeId OR OLD.characterId IS NOT NEW.characterId BEGIN ${recipeById('OLD')} ${recipeById('NEW')} END;
        CREATE TEMP TRIGGER clan_candidate_gear_added AFTER INSERT ON main.items WHEN NEW.equipped <> 0 BEGIN ${byId('NEW.characterId')} END;
        CREATE TEMP TRIGGER clan_candidate_gear_removed AFTER DELETE ON main.items WHEN OLD.equipped <> 0 BEGIN ${byId('OLD.characterId')} END;
        CREATE TEMP TRIGGER clan_candidate_gear_updated AFTER UPDATE OF equipped,enchant,selfId,characterId ON main.items
        WHEN (OLD.equipped <> 0 OR NEW.equipped <> 0) AND (OLD.equipped IS NOT NEW.equipped OR OLD.enchant IS NOT NEW.enchant
            OR OLD.selfId IS NOT NEW.selfId OR OLD.characterId IS NOT NEW.characterId) BEGIN ${byId('OLD.characterId')} ${byId('NEW.characterId')} END;
        CREATE TEMP TRIGGER clan_candidate_reserve_added AFTER INSERT ON main.clan_operation_members
        WHEN NEW.status = 'active' BEGIN SELECT clan_op_reservation_delta(NEW.characterId, 1); ${byId('NEW.characterId')} END;
        CREATE TEMP TRIGGER clan_candidate_reserve_updated AFTER UPDATE OF status, characterId ON main.clan_operation_members
        WHEN OLD.status IS NOT NEW.status OR OLD.characterId IS NOT NEW.characterId BEGIN
            SELECT CASE WHEN OLD.status = 'active' THEN clan_op_reservation_delta(OLD.characterId, -1) END;
            SELECT CASE WHEN NEW.status = 'active' THEN clan_op_reservation_delta(NEW.characterId, 1) END;
            ${byId('OLD.characterId')}
            ${byId('NEW.characterId')}
        END;
        CREATE TEMP TRIGGER clan_candidate_reserve_removed AFTER DELETE ON main.clan_operation_members
        WHEN OLD.status = 'active' BEGIN SELECT clan_op_reservation_delta(OLD.characterId, -1); ${byId('OLD.characterId')} END;
        CREATE TEMP TRIGGER clan_candidate_meeting_added AFTER INSERT ON main.board_trade_participants
        WHEN NEW.meetingId IS NOT NULL BEGIN ${byId('NEW.characterId')} END;
        CREATE TEMP TRIGGER clan_candidate_meeting_updated AFTER UPDATE OF meetingId ON main.board_trade_participants
        WHEN OLD.meetingId IS NOT NEW.meetingId BEGIN ${byId('NEW.characterId')} END;
        CREATE TEMP TRIGGER clan_candidate_meeting_removed AFTER DELETE ON main.board_trade_participants
        WHEN OLD.meetingId IS NOT NULL BEGIN ${byId('OLD.characterId')} END;
        CREATE TEMP TRIGGER clan_candidate_saved_skills AFTER UPDATE OF statsJson ON main.bot_life_state
        WHEN OLD.statsJson IS NOT NEW.statsJson AND EXISTS (
            SELECT 1 FROM bot_party_candidate_projection p WHERE p.characterId=NEW.characterId
            AND clan_candidate_watched(p.classId,p.level,p.joinAvailability,p.clanId)=1)
        BEGIN
            SELECT clan_candidate_saved_capability(p.classId,p.level,p.joinAvailability,p.clanId,
                json_extract(OLD.statsJson,'$.coldCombat.skills','$.coldCombat.skillSource'),
                json_extract(NEW.statsJson,'$.coldCombat.skills','$.coldCombat.skillSource'))
            FROM bot_party_candidate_projection p WHERE p.characterId=NEW.characterId;
        END;
    `);
}

function committedMember(previous = {}, state = {}) {
    const clanId = Number(state.stats?.clanId || 0);
    if (!(clanId > 0)) return;
    const levelUp = Number(state.level) > Number(previous.level);
    const spUp = leaderCount > 0 && Number.isFinite(previous.sp) && Number.isFinite(state.sp) && previous.sp >= 0 && state.sp > previous.sp;
    const prevB = recruitmentCount > 0 ? previous.stats?.clanHuntBackoffs : null;
    const nextB = recruitmentCount > 0 ? state.stats?.clanHuntBackoffs : null;
    const hasBackoff = prevB !== nextB && (Boolean(prevB?.length) || Boolean(nextB?.length));
    const flippedItems = [];
    const prevInv = previous.inventory, nextInv = state.inventory;
    if (trackedCount > 0 && prevInv !== nextInv && (prevInv || nextInv)) {
        if (prevInv) for (const k in prevInv) if (Number(prevInv[k]?.amount || 0) > 0 && !(Number(nextInv?.[k]?.amount || 0) > 0)) flippedItems.push(Number(k));
        if (nextInv) for (const k in nextInv) if (Number(nextInv[k]?.amount || 0) > 0 && !(Number(prevInv?.[k]?.amount || 0) > 0)) flippedItems.push(Number(k));
    }
    if (!levelUp && !spUp && !hasBackoff && !flippedItems.length) return;
    const packB = (rows) => (rows || []).map((r) => ({ spotId: String(r?.spotId), json: String(JSON.stringify(r)) }));
    for (const ev of store.committedMemberApply(
        clanId, Number(state.characterId),
        Number.isFinite(previous.sp) ? previous.sp : Number.NaN,
        Number.isFinite(state.sp) ? state.sp : Number.NaN,
        Number(previous.level), Number(state.level),
        hasBackoff ? packB(prevB) : [], hasBackoff ? packB(nextB) : [],
        Float64Array.from(flippedItems)
    )) emitChanged(ev.clanId, ev.cause);
}

async function start(_life, board, onWake) {
    wake = onWake;
    if (unsubscribeBoard) return;
    const token = ++generation;
    unsubscribeBoard = board.subscribeBoardChanges(boardChanged);
    const clans = await invoke('GameServer/Clan/ClanSimulationService').autonomousClanProjection();
    if (token !== generation) return;
    for (const clan of clans) { track(clan); changed(clan.id, 'startup'); }
}

function stop() {
    generation++; unsubscribeBoard?.(); unsubscribeBoard = null; wake = null;
    store.stop();
    recruitmentCount = 0; proofWaiterCount = 0; leaderCount = 0; trackedCount = 0;
}

function candidateCheckpoint() {
    const cp = store.candidateCheckpoint();
    return {
        candidates: cp.hasCandidates ? new Set(cp.candidates) : null,
        reservations: cp.hasReservations ? new Map(cp.reservationIds.map((id, i) => [id, cp.reservationDeltas[i]])) : null
    };
}

function restoreCandidateCheckpoint(cp) {
    if (!cp) return store.restoreCandidateCheckpoint(undefined);
    const hasCandidates = cp.candidates != null, hasReservations = cp.reservations != null;
    store.restoreCandidateCheckpoint({
        hasCandidates,
        candidates: hasCandidates ? [...cp.candidates] : [],
        hasReservations,
        reservationIds: hasReservations ? [...cp.reservations.keys()] : [],
        reservationDeltas: hasReservations ? [...cp.reservations.values()] : []
    });
}

module.exports = {
    changed, track, untrack: (clanId) => syncCounts(store.untrack(Number(clanId))),
    untrackLeader: (clanId) => syncCounts(store.forgetLeader(Number(clanId))),
    watchRecruitment, unwatchRecruitment,
    syncRecruitment, recruitmentCount: () => recruitmentCount,
    beginCandidateCommit: () => store.beginCandidateCommit(), commitCandidateInputs,
    discardCandidateCommit: () => store.discardCandidateCommit(),
    candidateCheckpoint, restoreCandidateCheckpoint,
    attach, isOperationReserved: (characterId) => store.isOperationReserved(Number(characterId)),
    clearReservations: () => store.clearReservations(),
    subscribeOperationReservations(listener) { reservationListeners.add(listener); return () => reservationListeners.delete(listener); },
    cashLevelGoal, leaderSpChanged,
    tracks: (clanId, selfId) => store.tracks(Number(clanId), Number(selfId)),
    trackedItems: (clanId) => new Set(store.trackedItems(Number(clanId))),
    committedMember, start, stop, drain: async (_database, limit = 64) => store.drain(Number(limit)),
    pending: () => store.pending(),
    subscribe(listener) { listeners.add(listener); return () => listeners.delete(listener); }
};
