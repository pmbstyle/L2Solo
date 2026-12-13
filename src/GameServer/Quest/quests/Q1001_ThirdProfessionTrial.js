const Trial = require('../ThirdProfessionTrial');
const Priests = require('../../World/C4TemplePriests');
const NpcIndex = require('../../World/NpcObjectIndex');
const ClassProgression = require('../../ClassProgression');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');

const name = 'Third Profession Field Trial';
const page = (text, actions = []) => `<html><body>${name}<br><br>${text}<br><br>${actions.join('<br>')}</body></html>`;
const link = (event, label) => `<a action="bypass -h quest ${Trial.id} ${event}">${label}</a>`;
const refreshLink = link('refresh', 'Refresh profession skills');
const npcName = id => ItemTemplateIndex.findStrictRequired(invoke('GameServer/DataCache').npcs, id)?.template.name || String(id);
const steps = () => require('../QuestStep');

function activeRoute(state) {
    const route = Trial.forClass(state.session.actor.fetchClassId());
    return route?.classId === state.getInt('targetClassId') ? route : undefined;
}

function onTalk(state) {
    const actor = state.session.actor;
    if (state.isCompleted()) {
        const targetId = state.getInt('targetClassId');
        const target = ClassProgression.getThirdClass(targetId);
        return page(target ? `You passed the field trial and earned the rank of ${target.name}.` : 'You passed the field trial.',
            target && actor.fetchClassId() === targetId ? [refreshLink] : []);
    }

    if (!state.isStarted()) {
        const route = Trial.forClass(actor.fetchClassId());
        if (!route) return page('This field trial is open to characters who are ready to advance from their second profession.');
        if (actor.fetchLevel() < Trial.minLevel) return page(`Return at level ${Trial.minLevel} to begin the field trial for ${route.className}.`);
        return page(`Your assignment is <font color="LEVEL">${route.assignment.name}</font>. Complete both patrols to earn your promotion to ${route.className}. Any temple priest with a class transfer menu can review your progress.`,
            [link('start', 'Accept the assignment')]);
    }

    const route = activeRoute(state);
    const abandon = link('confirm_abandon', 'Abandon the assignment');
    if (!route) return page('Your current profession no longer matches this assignment.', [abandon]);
    const phase = state.getInt('cond');
    const stage = route.assignment.stages[phase - 1];
    if (!stage) return page('This assignment cannot continue. You can abandon it and start again.', [abandon]);
    const kills = state.getInt('kills');
    const actions = [];
    const underLevel = actor.fetchLevel() < Trial.minLevel;
    if (kills >= stage.count && !underLevel) {
        actions.push(phase === route.assignment.stages.length
            ? link('finish', `Advance to ${route.className}`)
            : link('report', 'Report in and start the next patrol'));
    }
    actions.push(abandon);
    const levelNote = kills >= stage.count && underLevel
        ? `<br>Return at level ${Trial.minLevel} to ${phase === route.assignment.stages.length ? `advance to ${route.className}` : 'continue to the next patrol'}.`
        : '';
    return page(`${route.assignment.name}<br>Patrol ${phase} of ${route.assignment.stages.length} in <font color="LEVEL">${stage.area}</font>.<br>`
        + `Defeat any of these targets: ${[...new Set(stage.targets.map(npcName))].join(', ')}.<br>`
        + `Defeated: ${kills}/${stage.count}.${levelNote}`, actions);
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

const events = new Set(['offer', 'start', 'report', 'finish', 'confirm_abandon', 'abandon', 'refresh']);
module.exports = {
    id: Trial.id,
    name,
    npcs: Priests.ids,
    startNpcs: Priests.ids,
    killNpcs: Trial.killNpcs,
    // The stock client has no quest text for this server-authored assignment.
    clientJournal: false,
    eventNpc: event => events.has(event) ? Priests.ids : null,
    canTalk: state => state.isStarted() || state.isCompleted()
        || (state.session.actor.fetchLevel() >= Trial.minLevel && Boolean(Trial.forClass(state.session.actor.fetchClassId()))),
    onTalk,
    async onEvent(state, event) {
        const session = state.session;
        const actor = session.actor;
        if (!NpcIndex.nearbyTalkNpc(invoke('GameServer/World/World'), session)) return null;
        if (event === 'offer') return onTalk(state);
        if (event === 'refresh' && state.isCompleted()) {
            const targetId = state.getInt('targetClassId');
            if (ClassProgression.getThirdClass(targetId) && actor.fetchClassId() === targetId) return refresh(state, false);
        }
        if (event === 'start') {
            const route = Trial.forClass(actor.fetchClassId());
            if (state.isStarted() || state.isCompleted() || !route || actor.fetchLevel() < Trial.minLevel) return null;
            await steps().apply(state, { variables: { cond: '1', kills: '0', targetClassId: String(route.classId) } });
            state.playSound('ItemSound.quest_accept');
            return onTalk(state);
        }
        if (!state.isStarted()) return null;
        if (event === 'confirm_abandon') return page('Abandon this assignment and clear your progress?', [
            link('abandon', 'Abandon assignment'), link('offer', 'Continue assignment')
        ]);
        if (event === 'abandon') {
            await steps().abandon(state);
            return onTalk(state);
        }
        const route = activeRoute(state);
        if (!route || actor.fetchLevel() < Trial.minLevel) return null;
        if (event === 'finish' && Trial.readyToFinish(route, state.variables)) return finish(state);
        const phase = state.getInt('cond');
        const stages = route.assignment.stages;
        if (event !== 'report' || phase < 1 || phase >= stages.length || state.getInt('kills') !== stages[phase - 1].count) return null;
        await steps().apply(state, { variables: { ...state.variables, cond: String(phase + 1), kills: '0' } });
        state.playSound('ItemSound.quest_middle');
        return onTalk(state);
    },
    async onKill(state, npc) {
        const route = activeRoute(state);
        const stage = route?.assignment.stages[state.getInt('cond') - 1];
        const kills = state.getInt('kills');
        if (!stage?.targets.includes(npc.fetchSelfId()) || kills >= stage.count) return;
        await steps().apply(state, { variables: { ...state.variables, kills: String(kills + 1) } });
        if (kills + 1 === stage.count) state.playSound('ItemSound.quest_middle');
    }
};
