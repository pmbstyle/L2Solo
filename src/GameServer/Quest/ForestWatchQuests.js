const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const NpcIndex = require('../World/NpcObjectIndex');

const MATHIAS = 8340;
const SIRIUS = 8346;
const TELSON = 8592;
const ILYANA = 8320;
const MIN_LEVEL = 65;

const chapters = [
    {
        id: 1002,
        name: 'A Lamp Gone Dark',
        brief: 'The road watch has stopped answering the lamps outside Rune. Before I send anyone down the road, I need to know where our patrol was last seen.',
        startNpc: MATHIAS,
        stages: [
            { npc: ILYANA, text: 'Ask Gatekeeper Ilyana, at the Rune town square, when the patrol left.', label: 'Ask about the patrol' },
            { npc: SIRIUS, text: 'Ilyana saw a runner leave ahead of the patrol. Tell Guard Sirius at the town gate, where the runner was due back.', label: 'Report the sighting' }
        ],
        closing: 'That was our courier. The watch can hold the gate while you search the forest entrance.',
        reward: { adena: 10000, exp: 100000, sp: 4000 }
    },
    {
        id: 1003,
        name: 'The Missing Dispatch',
        brief: 'The courier carried our last road survey. Search the approach to the Forest of the Dead where the raiders scattered his dispatches.',
        startNpc: SIRIUS,
        stages: [
            {
                npc: MATHIAS,
                text: 'Search the approach to the Forest of the Dead. Ilyana can send you to the entrance. Bring your field report to Captain Mathias in Rune.',
                label: 'Hand over the recovered report',
                hunts: [{ name: 'Forest approach', targets: [1551, 1552, 1557, 1561], count: 6 }]
            }
        ],
        closing: 'The new survey explains the missing signals. Two lamp housings were smashed. Have our crafters make replacements.',
        reward: { adena: 24000, exp: 240000, sp: 9000 }
    },
    {
        id: 1004,
        name: 'Iron for the Lanterns',
        brief: 'Telson can replace the lamps. The watch will pay for the iron and coal if you bring the supplies to his workshop.',
        startNpc: MATHIAS,
        stages: [
            {
                npc: TELSON,
                text: "Deliver the materials to Chief Golem Crafter Telson at Rune's smithy.",
                label: 'Deliver the lantern materials',
                takes: [[1869, 6], [1870, 12]]
            }
        ],
        closing: 'I will have the housings fitted before the next patrol. Check both approaches while my crew is still in town.',
        reward: { adena: 26000, exp: 180000, sp: 7000 }
    },
    {
        id: 1005,
        name: 'Two Sides of the Road',
        brief: 'The crew will light the new lamps once both approaches are clear. Ask Ilyana where the patrol should leave the main road.',
        startNpc: TELSON,
        stages: [
            { npc: ILYANA, text: 'Check the route with Gatekeeper Ilyana in Rune before leaving for the forest.', label: 'Review the two approaches' },
            {
                npc: SIRIUS,
                text: 'Clear both approaches in the Forest of the Dead. The two patrols can be completed in either order. Report to Guard Sirius in Rune.',
                label: 'Report both patrols',
                hunts: [
                    { name: 'Lower approach', targets: [1563, 1564], count: 4 },
                    { name: 'Upper approach', targets: [1567, 1570, 1571], count: 4 }
                ]
            }
        ],
        closing: 'Both lamps are burning. We can reopen the road as soon as the deeper forest is safe for the first convoy.',
        reward: { adena: 34000, exp: 350000, sp: 13000 }
    },
    {
        id: 1006,
        name: 'The First Convoy',
        brief: 'The first convoy is waiting at the gate. Clear the road ahead of it and let the captain know when it is time to leave.',
        startNpc: SIRIUS,
        stages: [
            {
                npc: MATHIAS,
                text: 'Clear the undead ahead of the convoy in the deeper Forest of the Dead. Give the all-clear to Captain Mathias in Rune.',
                label: 'Give the convoy the all-clear',
                hunts: [
                    { name: 'Deep road', targets: [1574, 1576, 1577, 1578, 1579], count: 4 },
                    { name: 'Vampire patrol', targets: [1582, 1585, 1587, 1588, 1589], count: 6 }
                ]
            }
        ],
        closing: 'The first wagons are through. The watch will keep the lamps lit and the road open.',
        reward: { adena: 50000, exp: 500000, sp: 19000 }
    }
];

const templateName = (table, id) => ItemTemplateIndex.findStrictRequired(invoke('GameServer/DataCache')[table], id).template.name;
const link = (id, event, label) => `<a action="bypass -h quest ${id} ${event}">${label}</a>`;
const steps = () => require('./QuestStep');

function create(id) {
    const index = chapters.findIndex(chapter => chapter.id === id);
    const chapter = chapters[index];
    const next = chapters[index + 1];
    const previous = chapters[index - 1];
    const npcs = [...new Set([chapter.startNpc, ...chapter.stages.map(stage => stage.npc)])];
    const lastStage = chapter.stages.at(-1);
    const killNpcs = [...new Set(chapter.stages.flatMap(stage => (stage.hunts || []).flatMap(hunt => hunt.targets)))];
    const page = (text, actions = []) => `<html><body>${chapter.name}<br><br>${text}<br><br>${actions.join('<br>')}</body></html>`;
    const currentStage = state => chapter.stages[state.getInt('cond') - 1];
    const allowed = state => state.session.actor.fetchLevel() >= MIN_LEVEL
        && (!previous || state.session.questStates.get(previous.id)?.isCompleted());

    function progress(state, stage) {
        const materials = new Map(steps().heldItems(state, (stage.takes || []).map(([item]) => item)));
        const kills = state.get('kills', []);
        const objectives = [
            ...(stage.hunts || []).map((hunt, i) => ({
                label: `${hunt.name} (${[...new Set(hunt.targets.map(target => templateName('npcs', target)))].join(', ')})`,
                have: kills[i] || 0, need: hunt.count
            })),
            ...(stage.takes || []).map(([item, need]) => ({
                label: templateName('items', item), have: Math.min(need, materials.get(item) || 0), need
            }))
        ];
        return { objectives, ready: objectives.every(({ have, need }) => have >= need) };
    }

    function completedPage(state, npcId) {
        const nextState = next ? state.session.questStates?.get(next.id) : null;
        const canContinue = Boolean(
            next
            && next.startNpc === npcId
            && state.session.actor.fetchLevel() >= MIN_LEVEL
            && !nextState?.isStarted()
            && !nextState?.isCompleted()
        );
        return page(chapter.closing, canContinue
            ? [link(next.id, 'show_quest', `Continue with ${next.name}`)] : []);
    }

    function onTalk(state, npc) {
        const npcId = Number(npc.fetchSelfId());
        if (state.isCompleted()) return completedPage(state, npcId);
        if (!state.isStarted()) return page(chapter.brief, [link(id, 'start', 'Accept the assignment')]);
        const stage = currentStage(state);
        if (!stage) return page('This assignment cannot continue. You can abandon it and start again.',
            [link(id, 'confirm_abandon', 'Abandon the assignment')]);
        const { objectives, ready } = progress(state, stage);
        const actions = [];
        if (ready && npcId === stage.npc) actions.push(link(id, 'advance', stage.label));
        actions.push(link(id, 'confirm_abandon', 'Abandon the assignment'));
        return page([stage.text, ...objectives.map(row => `${row.label}: ${row.have}/${row.need}`)].join('<br>'), actions);
    }

    return {
        id,
        name: chapter.name,
        npcs,
        startNpcs: [chapter.startNpc],
        killNpcs,
        clientJournal: false,
        canTalk(state, npc) {
            if (state.isCompleted()) {
                if (Number(npc.fetchSelfId()) !== lastStage.npc) return false;
                if (!next) return true;
                const nextState = state.session.questStates?.get(next.id);
                return !nextState?.isStarted() && !nextState?.isCompleted();
            }
            return state.isStarted() || allowed(state);
        },
        eventNpc(event) {
            if (event === 'start') return chapter.startNpc;
            if (['advance', 'confirm_abandon', 'abandon'].includes(event)) return npcs;
            return null;
        },
        onTalk,
        async onEvent(state, event) {
            const npc = NpcIndex.nearbyTalkNpc(invoke('GameServer/World/World'), state.session);
            if (!npc) return null;
            if (event === 'start') {
                if (state.isStarted() || state.isCompleted() || !allowed(state)) return null;
                await steps().apply(state, { variables: { cond: '1' } });
                state.playSound('ItemSound.quest_accept');
                return onTalk(state, npc);
            }
            if (!state.isStarted()) return null;
            if (event === 'confirm_abandon') return page('Abandon this chapter and clear its progress?', [
                link(id, 'abandon', 'Abandon this chapter'), link(id, 'show_quest', 'Continue this chapter')
            ]);
            if (event === 'abandon') {
                await steps().abandon(state);
                return page('You abandoned this chapter. You may accept it again from the original quest giver.');
            }
            const stage = currentStage(state);
            if (stage?.npc !== npc.fetchSelfId() || !progress(state, stage).ready) return null;
            const complete = stage === lastStage;
            const reward = chapter.reward;
            const adena = complete ? Math.floor(reward.adena * invoke('GameServer/ProgressionRates').profile().questAdena) : 0;
            await steps().apply(state, {
                takes: stage.takes,
                gives: adena > 0 ? [[57, adena]] : [],
                exp: complete ? reward.exp : 0,
                sp: complete ? reward.sp : 0,
                status: complete ? 'completed' : 'started',
                variables: complete ? {} : { cond: String(state.getInt('cond') + 1) }
            });
            state.playSound(complete ? 'ItemSound.quest_finish' : 'ItemSound.quest_middle');
            return complete ? completedPage(state, Number(npc.fetchSelfId())) : onTalk(state, npc);
        },
        async onKill(state, npc) {
            const hunts = currentStage(state)?.hunts;
            if (!hunts) return;
            const index = hunts.findIndex(hunt => hunt.targets.includes(npc.fetchSelfId()));
            if (index < 0) return;
            const kills = [...state.get('kills', [])];
            const have = kills[index] || 0;
            if (have >= hunts[index].count) return;
            kills[index] = have + 1;
            await steps().apply(state, { variables: { ...state.variables, kills } });
            if (hunts.every(({ count }, i) => kills[i] >= count)) state.playSound('ItemSound.quest_middle');
        }
    };
}

module.exports = { create };
