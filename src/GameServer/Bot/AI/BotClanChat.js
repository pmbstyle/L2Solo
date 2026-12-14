const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanSocialClanConstants', 'botAiPlanSocialClanSanitizeItemName', 'botAiPlanSocialClanGoalKey',
    'botAiPlanSocialClanPlanGoal', 'botAiPlanSocialClanPickWeightedIndices',
    'botAiPlanSocialClanEnqueue', 'botAiPlanSocialClanRecordDeath', 'botAiPlanSocialClanShouldFlush',
    'botAiPlanSocialClanPopEntry', 'botAiPlanSocialClanFinishInFlight', 'botAiPlanSocialClanDropInFlight',
    'botAiPlanSocialClanPruneQueue', 'botAiPlanSocialClanSnapshot', 'botAiPlanSocialClanReset'
])();
const { speech: botText } = require('./BotSpeechLanguage');
const ActorQueries = require('../../World/ActorSpatialQueries');
const Voice = invoke('GameServer/Bot/AI/BotChatVoice');
const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const ClanService = invoke('GameServer/Clan/ClanService');
const Identity = invoke('GameServer/Bot/AI/BotServiceIdentity');
const ChatterItems = require('./BotChatterItems');

const { deathWindowMs: DEATH_WINDOW_MS, eventCooldownMs: EVENT_COOLDOWN_MS, queueTtlMs: QUEUE_TTL_MS, maxPending: MAX_PENDING, maxClans: MAX_CLANS } = addon.botAiPlanSocialClanConstants();
const speakers = new Map();
let itemSource = null;
let itemNames = new Map();
const id = (source) => Number(source?.actor?.fetchId?.() || source?.characterId || 0);
const isBotSession = (s) => s?.constructor?.name === 'BotSession' || String(s?.accountId || '').startsWith('bot_');
const dropSpeakers = (seqs) => { for (const seq of seqs) speakers.delete(seq); };

function audience(source, expectedClanId = 0) {
    const World = invoke('GameServer/World/World'), checked = new Map();
    return ActorQueries.humans(World).filter((s) => {
        if (!s.accountId || String(s.accountId).startsWith('bot_') || !s.socket || typeof s.socket.write !== 'function' || s.actor?.fetchIsOnline?.() === false) return false;
        const clanId = Number(s.actor?.fetchClanId?.() || 0);
        if (!clanId || (expectedClanId && clanId !== expectedClanId)) return false;
        if (source.actor) return Number(source.actor.fetchClanId?.() || 0) === clanId;
        if (!checked.has(clanId)) checked.set(clanId, ClanService.findById(clanId)?.members?.some((m) => Number(m.id) === id(source)) || false);
        return checked.get(clanId);
    });
}

function itemName(itemId, supplied) {
    const DataCache = invoke('GameServer/DataCache');
    if (itemSource !== DataCache.items) { itemSource = DataCache.items; itemNames = new Map((itemSource || []).map((i) => [Number(i.selfId), utils.crushOb(i).name])); }
    const raw = itemNames.get(Number(itemId)) || supplied;
    return addon.botAiPlanSocialClanSanitizeItemName(raw != null ? String(raw) : undefined, ChatterItems.isRoutineSupply(itemId, raw));
}

function goalKey(goal) {
    if (!goal) return '';
    return addon.botAiPlanSocialClanGoalKey(goal.type ? String(goal.type) : undefined, goal.target?.itemId != null ? Number(goal.target.itemId) : undefined, goal.target?.itemName != null ? String(goal.target.itemName) : undefined, goal.target?.level != null ? Number(goal.target.level) : undefined, ChatterItems.isRoutineSupply(goal.target?.itemId, goal.target?.itemName));
}

function memberBot(characterId) {
    const World = invoke('GameServer/World/World');
    const session = invoke('GameServer/Bot/BotManager').findSessionById(characterId) || ActorQueries.byId(World, characterId);
    if (session) return isBotSession(session) && !Identity.isStaticService(session) && session.actor?.fetchIsOnline?.() !== false && !session.actor?.isDead?.() ? session : null;
    const cold = invoke('GameServer/Bot/Population/BotLifeState').cachedState(characterId);
    return cold?.phase === 'cold' && !Identity.isStaticService(cold) ? cold : null;
}

function enqueue(source, topic, values, eventKey, now, extra = {}) {
    if (Config.clanChatEnabled === false || !id(source) || Identity.isStaticService(source)) return false;
    const players = audience(source, extra.clanId);
    if (!players.length) return false;
    const clanId = Number(players[0].actor.fetchClanId());
    const speaker = source.actor ? source : { characterId: id(source), name: source.name, persona: Voice.profile(source) };
    const res = addon.botAiPlanSocialClanEnqueue({
        clanId, sourceId: id(source), topic, valuesItem: values.item != null ? String(values.item) : undefined,
        valuesLevel: values.level != null ? Number(values.level) : undefined, valuesName: values.name != null ? String(values.name) : undefined,
        eventKey, now, goal: extra.goal ?? undefined, join: extra.join ?? undefined, help: extra.help ?? undefined, task: extra.task ?? undefined
    });
    dropSpeakers(res.removedSeqs);
    if (res.seq == null) return false;
    speakers.set(res.seq, speaker);
    flush(now, true);
    return true;
}

function flush(now = Date.now(), immediate = false) {
    const begin = addon.botAiPlanSocialClanShouldFlush(now, immediate, Config.clanChatEnabled !== false);
    dropSpeakers(begin.clearedSeqs);
    if (!begin.run) return;
    for (const clanId of begin.clanIds) {
        let pop;
        while (((pop = addon.botAiPlanSocialClanPopEntry(clanId, now)), dropSpeakers(pop.expiredSeqs), pop.entry)) {
            const entry = pop.entry;
            let speaker = speakers.get(entry.seq);
            const drop = () => { speakers.delete(entry.seq); addon.botAiPlanSocialClanDropInFlight(entry.seq); };
            if (entry.join) {
                const clan = ClanService.findById(clanId);
                if (!clan?.members?.some((m) => Number(m.id) === entry.join.newcomerId)) { drop(); continue; }
                if (entry.topic === 'welcome') {
                    let responder;
                    while (entry.join.replies.length && !responder) {
                        const cid = entry.join.replies.shift(), cand = clan.members.some((m) => Number(m.id) === cid) ? memberBot(cid) : null;
                        if (cand && audience(cand, clanId).length) responder = cand;
                    }
                    if (!responder) { drop(); continue; }
                    speaker = responder;
                } else {
                    const newcomer = memberBot(entry.join.newcomerId);
                    if (!newcomer) { drop(); continue; }
                    speaker = newcomer;
                }
            }
            if (!speaker || (entry.help && !helpStillGrouped(entry.help)) || (entry.task && !taskStillGrouped(entry.task))) { drop(); continue; }
            if (entry.goal && goalKey(invoke('GameServer/Bot/Goals/NeedsEvaluator').shownGoal(invoke('GameServer/Bot/Population/BotLifeState').cachedState(id(speaker)))) !== entry.goal) { drop(); continue; }
            const players = audience(speaker, clanId);
            if (!players.length) { drop(); continue; }
            const values = { ...(entry.valuesItem != null ? { item: entry.valuesItem } : {}), ...(entry.valuesLevel != null ? { level: entry.valuesLevel } : {}), ...(entry.valuesName != null ? { name: entry.valuesName } : {}) };
            const text = Voice.line(`clan.${entry.topic}`, speaker, values, entry.join?.texts || []);
            if (!text) { drop(); continue; }
            const actor = speaker.actor || { fetchId: () => id(speaker), fetchName: () => speaker.name };
            const packet = invoke('GameServer/Network/Response').speak(actor, { kind: 4, text });
            let delivered = 0;
            for (const p of players) { try { p.dataSendToMe(packet); delivered += 1; } catch (error) { utils.infoWarn('BotClanChat', 'delivery failed: %s', error.message); } }
            let requeued = false;
            if (delivered) {
                if (['struggling_solo', 'struggling_group'].includes(entry.topic)) invoke('GameServer/Bot/Population/ClanPartyHelp').request(id(speaker), clanId, now);
                if (Config.developerDiagnostics === true) console.info('BotClanChat :: %s clan=%s topic=%s recipients=%s text=%s', actor.fetchName(), clanId, entry.topic, delivered, JSON.stringify(text));
                requeued = addon.botAiPlanSocialClanFinishInFlight(clanId, entry.seq, entry.join ? entry.join.replies : undefined, true, text, Number(Config.clanChatMinIntervalMs || 15000), Math.random(), now);
            }
            if (!requeued) drop();
            break;
        }
        addon.botAiPlanSocialClanPruneQueue(clanId, now);
    }
}

function onJoined(source, clanId, now = Date.now()) {
    if (Config.clanChatEnabled === false) return false;
    const speaker = source?.actor && isBotSession(source) ? source : memberBot(id(source));
    if (!speaker || !audience(speaker, clanId).length) return false;
    const clan = ClanService.findById(clanId);
    if (!clan?.members?.some((m) => Number(m.id) === id(speaker))) return false;
    const candidates = [...new Set(clan.members.map((m) => Number(m.id)))].filter((cid) => cid !== id(speaker)).map(memberBot).filter((b) => b && audience(b, clanId).length);
    const weights = candidates.map((b) => Voice.styleWeight(b, 'social') + Voice.styleWeight(b, 'warm'));
    const picks = addon.botAiPlanSocialClanPickWeightedIndices(weights, Math.random(), candidates.map(() => Math.random()));
    const replies = picks.map((idx) => id(candidates[idx]));
    return enqueue(speaker, 'joined', {}, 'joined', now, { clanId: Number(clanId), join: { newcomerId: id(speaker), name: speaker.actor?.fetchName?.() || speaker.name, replies, texts: [] } });
}

function onGoal(source, goal, previous, now = Date.now()) {
    if (!goal) return false;
    const sanitized = ['upgrade_gear', 'buy_craft_material'].includes(goal.type) ? itemName(goal.target?.itemId, goal.target?.itemName) : '';
    const plan = addon.botAiPlanSocialClanPlanGoal({
        goalType: goal.type ? String(goal.type) : undefined, itemId: goal.target?.itemId != null ? Number(goal.target.itemId) : undefined,
        itemName: goal.target?.itemName != null ? String(goal.target.itemName) : undefined, level: goal.target?.level != null ? Number(goal.target.level) : undefined,
        sourceLevel: Number(source.level || 0), prevGoalType: previous?.type ? String(previous.type) : undefined,
        prevItemId: previous?.target?.itemId != null ? Number(previous.target.itemId) : undefined,
        prevItemName: previous?.target?.itemName != null ? String(previous.target.itemName) : undefined,
        prevLevel: previous?.target?.level != null ? Number(previous.target.level) : undefined,
        isRoutine: ChatterItems.isRoutineSupply(goal.target?.itemId, goal.target?.itemName),
        prevIsRoutine: ChatterItems.isRoutineSupply(previous?.target?.itemId, previous?.target?.itemName), sanitizedItem: sanitized
    });
    if (!plan.ok) return false;
    const values = { ...(plan.item != null ? { item: plan.item } : {}), ...(plan.level != null ? { level: plan.level } : {}) };
    return enqueue(source, plan.topic, values, plan.eventKey, now, { goal: plan.goalKey });
}

function onDecision(state, card, previous, now = Date.now()) {
    if (!(Config.clanChatEnabled !== false && !!id(state) && audience(state).length > 0)) return false;
    const view = invoke('GameServer/Bot/Population/ColdEconomyDecision').view;
    const goal = (d) => invoke('GameServer/Bot/Goals/NeedsEvaluator').goal(state, { economy: view(state, d), now });
    return onGoal(state, goal(card), goal(previous), now);
}

function onDeath(source, token, now = Date.now()) {
    if (Config.clanChatEnabled === false || !id(source) || !token || !audience(source).length) return false;
    if (!addon.botAiPlanSocialClanRecordDeath(id(source), String(token), now)) return false;
    return enqueue(source, source.partyCompanion || source.party?.partyId || source.activity === 'grouped' ? 'struggling_group' : 'struggling_solo', {}, 'struggling', now);
}

function onResolved(source, events = [], now = Date.now()) {
    flush(now);
    for (const event of events) {
        if (event.type !== 'death') continue;
        const cid = Number(event.characterId || id(source)), current = invoke('GameServer/Bot/Population/BotLifeState').cachedState(cid) || (cid === id(source) ? source : null);
        if (current?.phase === 'cold' && Number(current.stats?.deaths || 0) > 0) onDeath(current, `cold:${current.stats.deaths}`, now);
    }
}

const helpStillGrouped = (h) => {
    const party = invoke('GameServer/Bot/Population/BackgroundPartyState').find(h.partyId), clan = ClanService.findById(h.clanId);
    return party?.status === 'active' && [h.helperId, h.requesterId].every((c) => party.memberIds?.map(Number).includes(c) && clan?.members?.some((m) => Number(m.id) === c));
};
const taskStillGrouped = (t) => {
    const party = invoke('GameServer/Bot/Population/BackgroundPartyState').find(t.partyId), clan = ClanService.findById(t.clanId);
    return party?.status === 'active' && party.stats?.objective?.clanGoalKey === t.goalKey && t.members.every((c) => party.memberIds?.map(Number).includes(c) && clan?.members?.some((m) => Number(m.id) === c));
};
const onPartyHelp = (helper, requester, party, clanId, now = Date.now()) => !!helper && !!requester && !!party && helpStillGrouped({ helperId: id(helper), requesterId: id(requester), partyId: party.partyId, clanId }) && enqueue(helper, 'party_help', { name: requester.name }, `party_help:${id(requester)}`, now, { clanId, help: { helperId: id(helper), requesterId: id(requester), partyId: party.partyId, clanId } });

function onClanTask(party, members, now = Date.now()) {
    const obj = party?.stats?.objective;
    if (!obj?.clanGoalKey || !obj.clanId || !party.leaderId) return false;
    const source = members.find((m) => id(m) === Number(party.leaderId)), companions = members.filter((m) => id(m) !== Number(party.leaderId)), item = itemName(obj.itemId);
    if (!source || !companions.length || !item) return false;
    const task = { partyId: party.partyId, clanId: Number(obj.clanId), goalKey: obj.clanGoalKey, members: members.map(id).sort((a, b) => a - b) };
    const names = companions.map((m) => m.name).filter(Boolean);
    if (!taskStillGrouped(task) || names.length !== companions.length) return false;
    let shown = names.slice(0, 2);
    const renderNames = () => shown.length < names.length ? botText("{0} and {1} others", shown.join(', '), names.length - shown.length) : shown.length === 1 ? shown[0] : botText("{0} and {1}", shown[0], shown[1]);
    if (renderNames().length + item.length > 75) shown = names.slice(0, 1);
    return enqueue(source, obj.sourceKind === 'spoil' ? 'task_spoil' : 'task_hunt', { name: renderNames(), item }, `clan_task:${task.goalKey}:${obj.itemId}:${task.members.join(',')}`, now, { clanId: task.clanId, task });
}

function onWarehouse(source, result, clanId, now = Date.now()) {
    const r = result?.ok && result.received, name = r && itemName(r.selfId, r.name);
    return !!name && enqueue(source, 'warehouse', { item: `${Number(r.enchant) > 0 ? `+${Number(r.enchant)} ` : ''}${name}` }, `warehouse:${r.id}:${source.stats?.clanGearExchangeRevision || 0}`, now, { clanId: Number(clanId) });
}

function onWithdrawal(source, result, now = Date.now()) {
    if (!result?.ok || result.code !== 'warehouse_withdraw_applied' || !result.ledgerId || Number(result.amount) <= 0) return false;
    const name = itemName(result.selfId);
    return !!name && enqueue(source, 'warehouse', { item: Number(result.amount) > 1 ? `${Number(result.amount)} ${name}` : name }, `withdrawal:${result.ledgerId}`, now, { clanId: Number(result.clanId) });
}

const safe = (cb) => (...args) => { try { return cb(...args); } catch (error) { utils.infoWarn('BotClanChat', 'chatter skipped: %s', error.message); return false; } };
module.exports = {
    onGoal: safe(onGoal), onDecision: safe(onDecision), onDeath: safe(onDeath), onResolved: safe(onResolved), onWarehouse: safe(onWarehouse),
    onClanTask: safe(onClanTask), onPartyHelp: safe(onPartyHelp), onWithdrawal: safe(onWithdrawal), onJoined: safe(onJoined), flush: safe(flush), goalKey,
    DEATH_WINDOW_MS, EVENT_COOLDOWN_MS, QUEUE_TTL_MS, MAX_PENDING, MAX_CLANS,
    snapshot() { return addon.botAiPlanSocialClanSnapshot(); },
    reset() { addon.botAiPlanSocialClanReset(); speakers.clear(); }
};
