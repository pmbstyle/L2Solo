const Trial = require('../ThirdProfessionTrial');
const Priests = require('../../World/C4TemplePriests');
const NpcIndex = require('../../World/NpcObjectIndex');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const QuestNative = require('../../../QuestNative');

const name = 'Third Profession Field Trial';
const page = (text, actions = []) => `<html><body>${name}<br><br>${text}<br><br>${actions.join('<br>')}</body></html>`;
const refreshLink = `<a action="bypass -h quest ${Trial.id} refresh">Refresh profession skills</a>`;
const steps = () => require('../QuestStep');

function buildCtx(state) {
    const actor = state.session?.actor;
    const rawClass = actor?.fetchClassId?.() ?? actor?.classId;
    const rawLevel = actor?.fetchLevel?.() ?? actor?.level;
    return {
        status: QuestNative.stateStatus(state),
        classId: QuestNative.toExactIntOr(rawClass, -1),
        level: QuestNative.toFiniteIntOr(rawLevel, 0),
        cond: state.getInt?.('cond') ?? 0,
        kills: state.getInt?.('kills') ?? 0,
        targetClassId: state.getInt?.('targetClassId') ?? 0,
        variables: QuestNative.objectToKv(state.variables),
    };
}

function resolveKillNpcNames() {
    const npcs = invoke('GameServer/DataCache')?.npcs;
    return Trial.killNpcs.map((id) => ({
        id,
        name: ItemTemplateIndex.findStrict(npcs, id)?.template?.name || String(id),
    }));
}

function onTalk(state) {
    const ctx = buildCtx(state);
    const npcNames = ctx.status === 'started' ? resolveKillNpcNames() : [];
    return QuestNative.thirdProfOnTalk(ctx, npcNames);
}

async function finish(state) {
    const session = state.session;
    const actor = session.actor;
    const { classId, variables } = await invoke('Database').completeThirdProfessionTrial(actor.fetchId());
    state.state = 'completed';
    state.variables = variables;
    actor.setClassId(classId);
    if (session.actor !== actor) return null;
    return refresh(state, true);
}

async function refresh(state, celebrate) {
    const session = state.session;
    const actor = session.actor;
    try {
        await invoke('GameServer/ClassTransfer').refresh(session, { restoreVitals: celebrate, celebrate });
    } catch (error) {
        utils.infoWarn('Character', 'third profession refresh failed for %s: %s', actor.fetchName(), error.message);
        return session.actor === actor ? page('Your promotion is saved. Use this link to load your profession skills.', [refreshLink]) : null;
    }
    if (session.actor !== actor) return null;
    if (celebrate) state.playSound('ItemSound.quest_finish');
    return onTalk(state);
}

module.exports = {
    id: Trial.id,
    name,
    npcs: Priests.ids,
    startNpcs: Priests.ids,
    killNpcs: Trial.killNpcs,
    clientJournal: false,
    eventNpc: (event) => (QuestNative.thirdProfIsValidEvent(event) ? Priests.ids : null),
    canTalk: (state) => QuestNative.thirdProfCanTalk(buildCtx(state)),
    onTalk,
    async onEvent(state, event) {
        if (!NpcIndex.nearbyTalkNpc(invoke('GameServer/World/World'), state.session)) return null;
        const ev = String(event);
        const ctx = buildCtx(state);
        const npcNames = (ev === 'start' || ev === 'report' || (ev === 'offer' && ctx.status === 'started'))
            ? resolveKillNpcNames()
            : [];
        const outcome = QuestNative.thirdProfOnEvent(ctx, ev, npcNames);
        if (outcome.kind === 'none') return null;
        if (outcome.kind === 'html') return outcome.html ?? null;
        if (outcome.kind === 'finish') return finish(state);
        if (outcome.kind === 'refresh') return refresh(state, false);
        if (outcome.kind === 'abort') {
            await steps().abandon(state);
            return outcome.html ?? null;
        }
        await steps().apply(state, QuestNative.stepToApplyOptions(outcome.step));
        if (outcome.sound) state.playSound(outcome.sound);
        return outcome.html ?? null;
    },
    async onKill(state, npc) {
        const outcome = QuestNative.thirdProfOnKill(buildCtx(state), npc.fetchSelfId());
        if (outcome.kind !== 'step') return;
        await steps().apply(state, QuestNative.stepToApplyOptions(outcome.step));
        if (outcome.sound) state.playSound(outcome.sound);
    },
};
