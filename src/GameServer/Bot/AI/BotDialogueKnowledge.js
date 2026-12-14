const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanSocialKnowledgeConfig', 'botAiPlanSocialPageIndices', 'botAiPlanSocialEquipmentPage',
    'botAiPlanSocialSelfContextFlags', 'botAiPlanSocialClanGoals', 'botAiPlanSocialAggregateGoalMaterials',
    'botAiPlanSocialFilterRelationships', 'botAiPlanSocialReadForQuestion', 'botAiPlanSocialRecallPlan',
    'botAiPlanSocialPreviewParticipants', 'botAiPlanSocialEvalPvpOutcome', 'botAiPlanSocialGoalReply',
    'botAiPlanSocialInventoryReply', 'botAiPlanSocialRelationshipReply', 'botAiPlanSocialCombatReply',
    'botAiPlanSocialObservationEvidenceTemplate', 'botAiPlanSocialLookupPrecheck'
])();
const { speech: botText, formatList } = require('./BotSpeechLanguage');
const Protocol = require('./BotDialogueProtocol');
const { EVENT_TYPES, COMBAT_EVENT_TYPES } = require('./BotCombatMemory');
const LocalObservation = require('./BotLocalObservation');

const { pageSize: PAGE_SIZE, remoteActions: REMOTE_ACTIONS, actions: ACTIONS, topics: TOPICS, descriptors, groundingPrompt: GROUNDING_PROMPT } = addon.botAiPlanSocialKnowledgeConfig();
const actionsFor = (session) => (LocalObservation.available(session) ? ACTIONS : REMOTE_ACTIONS);
const renderReply = (segs) => segs.map((s) => (s.literal != null ? s.literal : botText(s.template, ...s.args))).join('');

function page(rows, decision) {
    const r = addon.botAiPlanSocialPageIndices(rows.map((row) => ({ name: String(row.name || ''), idStr: row.id != null || row.selfId != null ? String(row.id ?? row.selfId) : '' })), decision?.query != null ? String(decision.query) : undefined, decision?.page != null ? Number(decision.page) : undefined);
    return { page: r.page, total: r.total, hasMore: r.hasMore, rows: r.indices.map((i) => rows[i]) };
}

const item = (e) => ({ objectId: e.fetchId?.(), selfId: e.fetchSelfId?.(), name: e.fetchName?.(), count: e.fetchAmount?.(), equipped: !!e.fetchEquipped?.(), grade: e.fetchRank?.(), slot: e.fetchSlot?.(), kind: e.fetchKind?.(), enchant: e.fetchEnchantLevel?.(), pAtk: e.fetchPAtk?.(), mAtk: e.fetchMAtk?.(), pDef: e.fetchPDef?.(), mDef: e.fetchMDef?.() });
function equipmentRows(session) {
    if (session?.actor?.backpack?.fetchItems) return session.actor.backpack.fetchItems().filter((e) => e.fetchEquipped?.()).map(item);
    if (!session?.inventory || typeof session.inventory !== 'object') return null;
    return Object.values(session.inventory).flatMap((row) => Array.isArray(row.instances)
        ? row.instances.filter((i) => i.equipped).map((i) => ({ objectId: i.id, selfId: row.selfId, name: row.name, count: i.amount, equipped: true, grade: row.rank, enchant: i.enchant, slot: i.slot, kind: row.kind }))
        : !row.equipped ? [] : [{ selfId: row.selfId, name: row.name, count: row.amount, equipped: true, grade: row.rank, enchant: row.enchant, slot: row.slot, kind: row.kind }]);
}

function equipmentPage(rows, decision) {
    const r = addon.botAiPlanSocialEquipmentPage(rows.map((x) => ({ name: String(x.name || ''), idStr: x.id != null || x.selfId != null ? String(x.id ?? x.selfId) : '', slot: x.slot != null ? Number(x.slot) : undefined, kind: String(x.kind || '') })), decision?.query != null ? String(decision.query) : undefined, decision?.page != null ? Number(decision.page) : undefined);
    return { availableTotal: r.availableTotal, page: r.page, total: r.total, hasMore: r.hasMore, rows: r.indices.map((i) => rows[i]) };
}

function clanFor(session) {
    const service = invoke('GameServer/Clan/ClanService'), member = service.clanOfMember(Number(session?.actor?.fetchId?.() || session?.characterId)), id = Number(session?.actor?.fetchClanId?.() ?? member?.id ?? 0);
    return { id, value: id ? (Number(member?.id) === id ? member : service.findById(id)) : null };
}

function lifeState(session, id) {
    if (!session.actor) return session;
    const saved = invoke('GameServer/Bot/Population/BotLifeState').cachedState(id);
    return { ...saved, ...session.coldLifeState, stats: session.coldLifeState?.stats ?? session.decisionStats ?? saved?.stats };
}

async function inspectClan(session, id) {
    const { id: clanId, value } = clanFor(session);
    if (!clanId) return { ok: true, clan: null };
    if (!value?.members?.some((e) => Number(e.id) === id)) return { ok: false, reason: 'clan_unavailable' };
    const [row] = await invoke('Database').execute(['SELECT stateJson FROM clan_simulation_clans WHERE clanId = ?', [clanId]], 'bot-dialogue:clan-state');
    const { id: currentClanId, value: clan } = clanFor(session), member = clan?.members?.find((e) => Number(e.id) === id);
    if (currentClanId !== clanId || !member) return { ok: false, reason: 'clan_membership_changed' };
    const state = row ? JSON.parse(row.stateJson) : null, stats = lifeState(session, id).stats, obj = stats?.clanPartyObjective, gear = stats?.equipmentPlan;
    const goals = addon.botAiPlanSocialClanGoals({
        goals: [state?.goal, state?.productionGoal].filter(Boolean).map((g) => ({
            goalType: String(g.type || ''), status: String(g.status || ''), progress: Number(g.progress || 0), required: Number(g.required || 0),
            goalKey: g.goalKey ? String(g.goalKey) : undefined, targetItemName: g.target?.itemName ? String(g.target.itemName) : undefined, targetItemId: g.target?.itemId != null ? Number(g.target.itemId) : undefined,
            targetLevel: g.target?.level != null ? Number(g.target.level) : undefined, targetNpcId: g.target?.npcId != null ? Number(g.target.npcId) : undefined, targetNpcName: g.target?.npcName ? String(g.target.npcName) : undefined,
            targetMemberId: g.target?.memberId != null ? Number(g.target.memberId) : undefined, planSourceId: g.plan?.sourceId != null ? Number(g.plan.sourceId) : undefined, planKind: g.plan?.kind ? String(g.plan.kind) : undefined,
            planBeneficiaryId: g.plan?.beneficiaryId != null ? Number(g.plan.beneficiaryId) : undefined, planReasonCode: g.plan?.reasonCode ? String(g.plan.reasonCode) : undefined, firstReasonCode: g.reasonCodes?.[0] ? String(g.reasonCodes[0]) : undefined,
            assignedMemberIds: Array.isArray(g.assignedMemberIds) ? g.assignedMemberIds.map(Number) : []
        })),
        clanId, charId: id, objGoalKey: obj?.clanGoalKey ? String(obj.clanGoalKey) : undefined, objClanId: obj?.clanId != null ? Number(obj.clanId) : undefined,
        objStatus: obj?.status ? String(obj.status) : undefined, objSourceKind: obj?.sourceKind ? String(obj.sourceKind) : undefined,
        gearGoalKey: gear?.clanGoal?.goalKey ? String(gear.clanGoal.goalKey) : undefined, gearClanId: gear?.clanGoal?.clanId != null ? Number(gear.clanGoal.clanId) : undefined,
        gearStatus: gear?.status ? String(gear.status) : undefined, gearStrategy: gear?.strategy ? String(gear.strategy) : undefined
    }).map((g) => ({
        type: g.goalType, status: g.status, progress: g.progress, required: g.required, itemName: g.itemName ?? undefined, itemId: g.itemId ?? undefined,
        ...(g.goalType === 'level' ? { targetMemberLevel: g.targetMemberLevel ?? undefined } : { targetLevel: g.targetLevel ?? undefined }),
        npcId: g.npcId ?? undefined, npcName: g.npcName ?? undefined, approach: g.approach ?? undefined, reason: g.reason ?? undefined,
        assignment: g.assignment ? { role: g.assignment.role, task: g.assignment.task ?? undefined } : null
    }));
    return { ok: true, clan: { id: clanId, name: clan.name, level: clan.level, position: Number(clan.leaderId) === id ? 'leader' : 'member', title: session.actor?.fetchTitle?.() ?? member.title ?? null }, strategy: state?.strategy?.status === 'active' ? state.strategy.objective : null, goals };
}

function inspectGoals(session, id) {
    const state = lifeState(session, id), activity = session.plan || state.activity || null, plan = state.stats?.equipmentPlan, errand = session.companionShopping || state.stats?.supplyErrand;
    const activeMaterials = ['craft', 'luxury_exchange'].includes(plan?.strategy) && !['deferred', 'complete', 'abandoned'].includes(plan.status) ? plan.materials || [] : [];
    const liveBag = activeMaterials.length ? session.actor?.backpack?.fetchItems?.() : null, hasInventory = !!(liveBag || state.inventory);
    const agg = addon.botAiPlanSocialAggregateGoalMaterials(
        activeMaterials.map((r) => ({ selfId: Number(r.selfId || 0), amount: Number(r.amount || 0) })),
        (liveBag || (activeMaterials.length ? Object.values(state.inventory || {}) : [])).map((e) => ({ selfId: Number(e.fetchSelfId?.() ?? e.selfId ?? 0), amount: Number(e.fetchAmount?.() ?? e.amount ?? 0) })), hasInventory
    );
    const items = agg.materials.length ? invoke('GameServer/World/Generics/NativeKnowledgeBase')() : null, dead = session.actor?.state?.fetchDead?.() ?? activity === 'dead';
    return {
        ok: true, activity, activityBlocker: dead ? 'dead' : activity === 'party_wait' ? 'waiting_for_party' : null,
        equipmentGoal: plan ? {
            target: plan.target, phase: plan.phase, reason: plan.reason, status: plan.status, strategy: plan.strategy,
            blocker: ['blocked', 'deferred'].includes(plan.status) ? plan.reason ?? plan.status : null, resumeLevel: plan.levelingRecovery?.resumeLevel,
            next: plan.next ? { kind: plan.next.sourceKind ?? plan.next.kind, npcName: plan.next.npcName, itemId: plan.next.itemId, amount: plan.next.amount, requiresParty: plan.requiresParty } : null,
            market: plan.strategy === 'market' && plan.market ? { town: plan.market.town, plannedPrice: plan.market.price } : null,
            materials: agg.materials.map((r) => ({ selfId: r.selfId, name: items.itemOverview(Number(r.selfId))?.name, required: r.required, inBag: r.inBag ?? undefined, missingFromBag: r.missingFromBag ?? undefined })),
            materialTypes: agg.materialTypes, materialCountsSource: agg.materials.length && hasInventory ? (liveBag ? 'current_backpack' : 'saved_backpack') : null,
            backpackUpdatedAt: agg.materials.length && !liveBag && hasInventory ? state.updatedAt : undefined
        } : null,
        supplyErrand: errand ? { kind: errand.kind, itemId: errand.itemId || errand.itemSelfId, itemName: errand.itemName, amount: errand.amount, phase: session.supplyErrandPhase || errand.phase, totalCost: errand.totalCost, expiresAt: errand.expiresAt } : null
    };
}

async function relationships(session, decision = {}) {
    const id = Number(session?.actor?.fetchId?.() || session?.characterId), memory = invoke('GameServer/Social/InteractionMemoryRuntime');
    await memory.ensureMany([id]);
    const observed = memory.inspect(id);
    if (!observed.ready) return { ok: false, reason: 'relationships_unavailable' };
    const query = String(decision.query || '').trim().normalize('NFC').toLowerCase();
    const filtered = addon.botAiPlanSocialFilterRelationships(observed.relations.map((r) => ({ kind: String(r.kind || ''), targetId: Number(r.targetId || 0), affinity: Number(r.affinity || 0), trust: Number(r.trust || 0), hostility: Number(r.hostility || 0), familiarity: Number(r.familiarity || 0), at: Number(r.at || 0) })), query, Boolean(decision.directAnswer));
    const rows = filtered.items.map(({ origIdx, relationship: rel }) => { const row = observed.relations[origIdx]; return { id: row.targetId, relationship: rel, affinity: row.affinity, trust: row.trust, hostility: row.hostility, familiarity: row.familiarity, reasons: (row.reasons || []).map((r) => ({ type: r.type, at: r.at })), lastInteractionAt: row.at }; });
    const result = page(rows, { ...decision, query: '' }), ids = (filtered.namedSearch ? rows : result.rows).map((r) => r.id);
    const names = ids.length ? await invoke('Database').execute([`SELECT id, name FROM characters WHERE id IN (${ids.map(() => '?').join(',')})`, ids]) : [];
    const byId = new Map(names.map((r) => [Number(r.id), r.name])), withName = (r) => ({ ...r, name: byId.get(r.id) || null });
    const selection = filtered.namedSearch ? page(rows.map(withName).filter((r) => r.name?.normalize('NFC').toLowerCase() === query), { ...decision, query: '' }) : { ...result, rows: result.rows.map(withName) };
    return { ok: true, source: 'personal_relationship_memory', completeHistory: false, observation: 'Recorded personal impressions, not an exhaustive list of friends or enemies.', ...selection };
}

async function selfContext(session, text, conversation = {}) {
    const { id, value } = clanFor(session), result = { clan: { id, name: value?.name || null } };
    const flags = addon.botAiPlanSocialSelfContextFlags(String(text || ''), (conversation.recentTurns || []).slice(-4).filter((t) => t.role === 'player').map((t) => String(t.text || '')));
    if (flags.wantsEquipment) { const rows = equipmentRows(session); result.equipment = rows ? { source: 'worn_equipment', ...equipmentPage(rows, {}) } : { available: false, reason: 'equipment_unknown' }; }
    if (flags.wantsRelationships) { try { result.relationships = await relationships(session); } catch { result.relationships = { ok: false, reason: 'relationships_unavailable' }; } }
    return result;
}

const persona = (subject) => { const v = invoke('GameServer/Bot/AI/BotPersona').of(subject); return v ? { primaryDrive: v.primaryDrive, archetype: v.archetype, dialogueVoice: v.dialogueVoice, textCard: v.textCard } : null; };
async function relationship(player, subject) {
    if (!player) return null;
    const memory = invoke('GameServer/Bot/AI/BotSocialMemory'), v = await memory.load(player, subject) || memory.getSnapshot(player, subject);
    return { playerId: v.playerId, playerName: v.playerName, relationship: memory.relationship(v), trust: v.trust, familiarity: v.familiarity, groupRuns: v.groupRuns, helpedInCombat: v.helpedInCombat, wipesTogether: v.wipesTogether, tradesCompleted: v.tradesCompleted, gratitude: v.gratitude, grudge: v.grudge };
}

async function inspect(decision, { session, playerSession, publicChat = false, clanId: channelClanId }) {
    const actor = session?.actor, id = Number(actor?.fetchId?.() || session?.characterId);
    switch (decision.topic) {
    case 'clan': return inspectClan(session, id);
    case 'clan_history': {
        const clans = invoke('GameServer/Clan/ClanService'), clan = channelClanId ? clans.findById(channelClanId) : clans.clanOfMember(id) || clans.findById(actor?.fetchClanId?.()), clanId = Number(clan?.id || 0);
        if (!clan || Number(playerSession?.actor?.fetchClanId?.()) !== clanId || !clan.members?.some((m) => Number(m.id) === id)) return { ok: false, reason: 'clan_history_unavailable' };
        return { ok: true, source: 'public_clan_history', rows: await require('./BotClanConversationStore').recent(clanId, { limit: 6 }) };
    }
    case 'inventory': case 'equipment': {
        if (decision.topic === 'equipment') { const rows = equipmentRows(session); return rows ? { ok: true, source: actor ? 'current_equipment' : 'persistent_equipment', historyEvidence: false, ...equipmentPage(rows, decision) } : { ok: false, reason: 'equipment_unknown' }; }
        if (!actor?.backpack?.fetchItems) {
            if (!session?.inventory || typeof session.inventory !== 'object') return { ok: false, reason: 'inventory_unknown' };
            let catalogue;
            const rows = Object.values(session.inventory).map((r) => ({ selfId: r.selfId, name: r.name && r.name !== `Item ${r.selfId}` ? r.name : (catalogue ||= invoke('GameServer/World/Generics/NativeKnowledgeBase')()).itemOverview(Number(r.selfId))?.name ?? r.name, count: r.amount, equipped: !!r.equipped, grade: r.rank }));
            return { ok: true, source: 'persistent_inventory_snapshot', updatedAt: session.updatedAt || null, historyEvidence: false, observation: 'Snapshot holdings, not proof of any past encounter or drop.', ...page(rows, decision) };
        }
        return { ok: true, source: 'current_inventory', historyEvidence: false, observation: 'Current holdings only. Absence of an item does not prove a past drop, trade or encounter.', ...page(actor.backpack.fetchItems().map(item), decision) };
    }
    case 'skills': return actor?.skillset?.fetchSkills ? { ok: true, ...page(actor.skillset.fetchSkills().filter((s) => !s.fetchPassive()).map((s) => ({ id: s.fetchSelfId(), name: s.model?.name, level: s.fetchLevel(), mpCost: s.fetchConsumedMp(), range: s.fetchDistance() })), decision) } : { ok: false, reason: 'skills_unknown' };
    case 'relationship': return publicChat ? { ok: false, reason: 'private_memory' } : { ok: true, relationship: await relationship(playerSession, session) };
    case 'relationships': return publicChat ? { ok: false, reason: 'private_memory' } : relationships(session, decision);
    case 'recent_events': {
        const events = await invoke('GameServer/Bot/AI/BotEventJournal').search({ botId: id, playerId: publicChat ? null : playerSession?.actor?.fetchId?.(), limit: PAGE_SIZE });
        return { ok: true, source: 'personal_journal', completeHistory: false, observation: 'Only these recorded events are known. Missing records mean unknown, not proof an event never happened.', rows: events.map((e) => ({ type: e.eventType, summary: e.summary, at: e.updatedAt })) };
    }
    case 'goals': return inspectGoals(session, id);
    case 'party': return actor ? { ok: true, party: Protocol.compact(invoke('GameServer/Bot/AI/BotStatus').getStatus(session).party, { rows: 9, depth: 4 }) } : { ok: true, party: session?.party || null, observation: 'persistent_snapshot' };
    default: return { ok: false, reason: 'unknown_inspection_topic' };
    }
}

function lookup(decision, service = invoke('GameServer/World/Generics/NativeKnowledgeBase')()) {
    const pre = addon.botAiPlanSocialLookupPrecheck(String(decision.topic || ''), Number(decision.entityId || 0), decision.query != null ? String(decision.query) : undefined, decision.page != null ? Number(decision.page) : undefined);
    if (pre.listKind) {
        const res = pre.listKind === 'items' ? service.listItems({ q: pre.query, page: pre.currentPage, limit: PAGE_SIZE, exactFirst: true })
            : pre.listKind === 'skills' ? service.listSkills({ q: pre.query, page: pre.currentPage, limit: PAGE_SIZE }) : service.listNpcs({ q: pre.query, page: pre.currentPage, limit: PAGE_SIZE });
        return { ok: true, source: 'server_catalogue', page: res.page, total: res.total, hasMore: res.page < res.pages, rows: res.items.map((r) => ({ id: r.id, name: r.name, level: r.level, grade: r.grade, kind: r.kind, price: r.price, raidBoss: r.raidBoss })) };
    }
    let entityId = pre.entityId || 0;
    if (pre.needsItemResolve) {
        const found = service.listItems({ q: pre.query, limit: PAGE_SIZE, exactFirst: true }), exact = found.items.find((r) => r.name.toLowerCase() === pre.query.toLowerCase());
        if (exact || found.total === 1) entityId = Number((exact || found.items[0]).id);
        else return { ok: false, reason: 'ambiguous_item_name', candidates: found.items.map((r) => ({ id: r.id, name: r.name })) };
    } else if (pre.errorReason) return { ok: false, reason: pre.errorReason };
    if (decision.topic === 'skill') { const skill = service.skillDetail(entityId); return skill ? { ok: true, source: 'server_catalogue', skill } : { ok: false, reason: 'skill_not_found' }; }
    if (decision.topic === 'item' || decision.topic === 'item_sources') {
        const r = service.itemDetail(entityId);
        if (!r) return { ok: false, reason: 'item_not_found' };
        if (decision.topic === 'item') return { ok: true, source: 'server_catalogue', item: { id: r.id, name: r.name, grade: r.grade, kind: r.kind, stats: r.stats, template: r.template } };
        const sources = ['drops', 'spoils'].flatMap((method) => (r.sources?.[method] || []).map((x) => ({ method, npcId: x.id, name: x.name, level: x.level, chancePercent: x.chancePercent, expectedAmountPerKill: x.expectedAmountPerKill, availability: x.availability })));
        return { ok: true, source: 'server_catalogue', item: { id: r.id, name: r.name }, ...page(sources, { ...decision, query: '' }), rateProfile: r.rateProfile, observation: 'Catalog sources are possibilities, not a live sighting or personal encounter.' };
    }
    if (decision.topic === 'npc') {
        const r = service.npcDetail(entityId);
        return r ? { ok: true, source: 'server_catalogue', npc: { id: r.id, name: r.name, level: r.level, raidBoss: r.raidBoss, weaknesses: r.weaknesses, locations: (r.spawns || []).slice(0, 3).map((x) => ({ period: x.period, points: x.mapPoints?.slice(0, 2), respawnSeconds: x.respawnSeconds })) }, observation: 'Spawn definitions only. Current life, occupancy and personal experience are unknown.' } : { ok: false, reason: 'npc_not_found' };
    }
    if (decision.topic === 'recipes' || decision.topic === 'recipe') {
        const cat = service.catalogue();
        if (!cat.capabilities().recipes) return { ok: false, reason: 'recipes_unavailable' };
        if (decision.topic === 'recipe') { const row = cat.recipe(entityId); return row ? { ok: true, source: 'server_catalogue', id: row.recipeId, productId: row.productId, amount: row.productCount, chancePercent: row.successRate, ...page((cat.ingredientsForRecipe(entityId) || []).map((p) => ({ ...p, name: service.itemOverview(p.selfId)?.name })), { ...decision, query: '' }) } : { ok: false, reason: 'recipe_not_found' }; }
        return { ok: true, source: 'server_catalogue', ...page((cat.recipesForProduct(entityId) || []).map((r) => ({ id: r.recipeId, name: r.name, productId: r.productId, amount: r.productCount, chancePercent: r.successRate, ingredientCount: cat.ingredientsForRecipe(r.recipeId)?.length, instruction: 'Read topic=recipe with this id for paginated ingredient quantities.' })), { ...decision, query: '' }) };
    }
    return { ok: false, reason: 'unknown_catalogue_topic' };
}

function readForQuestion(message = '') {
    const dec = addon.botAiPlanSocialReadForQuestion(String(message || ''));
    return dec ? { action: dec.action, ...(dec.topic != null ? { topic: dec.topic } : {}), ...(dec.query != null ? { query: dec.query } : {}), ...(dec.directAnswer ? { directAnswer: true } : {}), ...(dec.answerOnly ? { answerOnly: true } : {}) } : null;
}

function observationReply(view) {
    if (!view.ok) return botText("I can't see who or what is nearby from here.");
    const people = view.people.slice(0, 3).map((r) => r.name), mobs = view.mobs.slice(0, 3).map((r) => r.name);
    const threats = view.threats.slice(0, 2).map((r) => r.name + ' ' + botText(addon.botAiPlanSocialObservationEvidenceTemplate(String(r.evidence || ''))));
    return [people.length ? botText("I can see {0} nearby.", formatList(people)) : botText("I don't see anyone nearby."),
        mobs.length ? botText("Mobs I can see include {0}.", formatList(mobs)) : botText("I don't see any mobs."),
        threats.length ? formatList(threats) + '.' : botText("I don't see an immediate threat.")].join(' ');
}

function recalledCombat(row, result, { botId, playerId, publicChat, names, preview }) {
    const meta = row.meta, facts = { ...result, occurredAt: new Date(row.updatedAt).toISOString(), participantCount: meta.participantIds.length }, shared = !!playerId && meta.participantIds.includes(playerId);
    if (EVENT_TYPES.raid.includes(row.eventType)) {
        const won = Array.isArray(meta.winningParticipantIds) ? meta.winningParticipantIds.includes(botId) : undefined;
        return { ...facts, bossName: meta.bossName, outcome: row.eventType === 'raid_defeated' ? 'defeated' : 'failed', ...(won !== undefined ? { resultForBot: won ? 'won' : 'participated', defeatedByBotParty: won } : {}), ...(!publicChat ? { speakerParticipationConfirmed: shared, otherParticipants: preview.map(names).filter(Boolean) } : {}) };
    }
    const ev = addon.botAiPlanSocialEvalPvpOutcome(meta.sides, botId, String(meta.scope || ''), String(meta.outcome || ''), meta.losingSide != null ? Number(meta.losingSide) : undefined);
    const outcome = { ...facts, scope: meta.scope, outcome: meta.outcome, resultForBot: ev.resultForBot, retreatingSide: ev.retreatingSide ?? undefined, killCount: meta.kills.length };
    if (publicChat || ev.botSide < 0) return outcome;
    const onSide = (idx) => preview.filter((pid) => meta.sides[idx].includes(pid)).map(names).filter(Boolean);
    return { ...outcome, speakerParticipationConfirmed: shared, ...(shared ? { speakerSide: meta.sides[ev.botSide].includes(playerId) ? 'ally' : 'opponent' } : {}), allies: onSide(ev.botSide), opponents: onSide(1 - ev.botSide), sideCounts: [meta.sides[ev.botSide].length, meta.sides[1 - ev.botSide].length], kills: meta.kills.slice(0, PAGE_SIZE).map(({ killerId, victimId, credit }) => ({ killer: killerId === botId ? 'self' : names(killerId) || null, victim: victimId === botId ? 'self' : names(victimId) || null, credit })) };
}

async function recall(decision, { session, playerSession, playerMessage = '', publicChat }) {
    const botId = Number(session?.actor?.fetchId?.() || session?.characterId), playerId = publicChat ? null : Number(playerSession?.actor?.fetchId?.()) || null;
    const day = new Date(); day.setHours(0, 0, 0, 0); const todayStart = day.getTime(); day.setDate(day.getDate() - 1);
    const plan = addon.botAiPlanSocialRecallPlan(String(decision.query || ''), String(playerMessage || ''), Boolean(decision.directAnswer), playerId ?? undefined, todayStart, day.getTime());
    const search = invoke('GameServer/Bot/AI/BotEventJournal').search;
    const criteria = { botId, playerId, combatKind: plan.combatKind ?? undefined, matchParticipantNames: !publicChat, ...(plan.since != null ? { since: plan.since, before: plan.before } : {}), ...(plan.limit != null ? { limit: plan.limit } : {}), withParticipant: plan.withParticipant ?? null };
    let query = plan.primaryQuery, rows = await search({ ...criteria, query });
    if (!rows.length && plan.fallbackQuery) { query = plan.fallbackQuery; rows = await search({ ...criteria, query }); }
    const participantPreview = new Map(), nameIds = new Set();
    for (const row of rows) {
        if (publicChat || !COMBAT_EVENT_TYPES.includes(row.eventType) || !Array.isArray(row.meta?.participantIds)) continue;
        const preview = addon.botAiPlanSocialPreviewParticipants(row.meta.participantIds, row.matchedParticipantIds || [], row.meta.sides ?? undefined, (row.meta.kills || []).map((k) => ({ killerId: Number(k.killerId), victimId: Number(k.victimId) })), botId, playerId ?? undefined);
        participantPreview.set(row, preview);
        for (const pid of preview) nameIds.add(pid);
        for (const { killerId, victimId } of (row.meta.kills || []).slice(0, PAGE_SIZE)) { if (killerId !== botId) nameIds.add(killerId); if (victimId !== botId) nameIds.add(victimId); }
    }
    const ids = [...nameIds], names = ids.length ? await invoke('Database').execute([`SELECT id, name FROM characters WHERE id IN (${ids.map(() => '?').join(',')})`, ids], 'bot-activity:combat-participant-names').catch(() => []) : [];
    const nameById = new Map(names.map(({ id, name }) => [Number(id), name]));
    const result = rows.map((row) => {
        const base = { id: row.id, type: row.eventType, summary: row.summary, at: row.updatedAt };
        return !COMBAT_EVENT_TYPES.includes(row.eventType) || !Array.isArray(row.meta?.participantIds) ? base : recalledCombat(row, base, { botId, playerId, publicChat, names: (pid) => nameById.get(pid), preview: participantPreview.get(row) || [] });
    });
    const only = result.length === 1 ? result[0] : null, response = { ok: true, source: 'personal_journal', rows: result };
    if (!rows.length) return plan.rememberWhenEmpty ? { ...response, terminalReply: botText("I don't remember that.") } : { ...response, ok: false, reason: 'no_match_for_current_question' };
    if (plan.direct && result.every((r) => r.outcome && COMBAT_EVENT_TYPES.includes(r.type))) {
        return {
            ...response, replyReason: only ? 'recorded_combat_outcome' : 'multiple_recorded_events',
            terminalReply: only ? renderReply(addon.botAiPlanSocialCombatReply({
                isRaid: EVENT_TYPES.raid.includes(only.type), outcome: only.outcome ?? undefined, bossName: only.bossName ?? undefined,
                defeatedByBotParty: typeof only.defeatedByBotParty === 'boolean' ? only.defeatedByBotParty : undefined,
                speakerParticipationConfirmed: Boolean(only.speakerParticipationConfirmed), allies: only.allies || [], opponents: only.opponents || [],
                retreatingSide: only.retreatingSide ?? undefined, scope: only.scope ?? undefined, resultForBot: only.resultForBot ?? undefined, query, publicChat: Boolean(publicChat)
            })) : botText("I remember more than one fight like that. Which one do you mean?")
        };
    }
    return response;
}

async function execute(decision, context) {
    try {
        if (decision.action === 'recall_event') return await recall(decision, context);
        if (decision.action === 'look_around') { const view = LocalObservation.read(context.session); return decision.directAnswer ? { ...view, terminalReply: observationReply(view), replyReason: 'local_observation' } : view; }
        const result = decision.action === 'inspect_self' ? await inspect(decision, context) : decision.action === 'lookup_game' ? lookup(decision) : decision.action === 'find_item_sources' ? lookup({ ...decision, topic: 'item_sources' }) : { ok: false, reason: 'unknown_read_tool' };
        if (decision.directAnswer && decision.topic === 'goals') {
            const g = result.equipmentGoal;
            return { ...result, replyReason: 'goal_status', terminalReply: renderReply(addon.botAiPlanSocialGoalReply({ targetName: (typeof g?.target === 'string' ? g.target : g?.target?.name) ?? undefined, goalStatus: g?.status ?? undefined, errandItemName: result.supplyErrand?.itemName ?? undefined, materials: (g?.materials || []).filter((m) => m.name).map((m) => ({ name: String(m.name), inBag: Number(m.inBag || 0), required: Number(m.required || 0), missingFromBag: m.missingFromBag != null ? Number(m.missingFromBag) : undefined })), activityBlocker: result.activityBlocker ?? undefined, message: String(context.playerMessage || '') })) };
        }
        if (decision.directAnswer && decision.topic === 'inventory') return { ...result, replyReason: 'inventory_status', terminalReply: renderReply(addon.botAiPlanSocialInventoryReply(Boolean(result.ok), Boolean(result.hasMore), (result.rows || []).map((r) => ({ name: String(r.name || ''), count: Number.isFinite(r.count) ? r.count : undefined })), String(decision.query || ''))) };
        if (decision.directAnswer && decision.topic === 'relationships') { const row = result.rows?.[0]; return { ...result, replyReason: 'relationship_memory', terminalReply: renderReply(addon.botAiPlanSocialRelationshipReply(result.reason ?? undefined, row?.relationship ?? undefined, (row?.reasons || []).map((r) => String(r.type || '')), String(context.playerMessage || ''))) }; }
        return Protocol.compact(result, { rows: PAGE_SIZE });
    } catch {
        const terminalReply = decision.directAnswer ? { look_around: botText("I can't see who or what is nearby from here."), inspect_self: botText("I can't check that right now."), recall_event: botText("I can't confirm how that went.") }[decision.action] : undefined;
        return { ok: false, reason: 'knowledge_unavailable', ...(terminalReply ? { terminalReply, replyReason: 'knowledge_unavailable' } : {}) };
    }
}

module.exports = { ACTIONS, TOPICS, actionsFor, descriptors, GROUNDING_PROMPT, execute, inspect, lookup, persona, relationship, selfContext, readForQuestion };
