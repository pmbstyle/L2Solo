const { contracts } = require('../Items/RecipeFieldContracts');
const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const NpcIndex = require('../World/NpcObjectIndex');

const steps = () => require('./QuestStep');
const templateName = (table, id) => ItemTemplateIndex.findStrictRequired(invoke('GameServer/DataCache')[table], id).template.name;
const capacityMessages = {
    quest_reward_slots: 'Make room in your inventory to collect the recipe.',
    quest_reward_weight: 'Lighten your load to collect the recipe.',
    quest_reward_stack: 'Your stack of this recipe is full. Clear room in the stack to collect it.'
};

function create(id) {
    const { name, npc, level, brief, hunts, pools, rewardIds } = contracts.find(row => row.id === id);
    const killNpcs = [...new Set(hunts.flatMap(hunt => hunt.targets))];
    const page = (text, actions = []) => `<html><body>${name}<br><br>${text}<br><br>${actions.join('<br>')}</body></html>`;
    const link = (event, label) => `<a action="bypass -h quest ${id} ${event}">${label}</a>`;
    const poolByEvent = new Map(pools.map((pool, index) => [`reward_${index}`, pool]));
    const isReady = (state) => hunts.every((hunt, i) => state.get('kills', [])[i] >= hunt.count);
    const abandon = link('confirm_abandon', 'Abandon the contract');

    function pendingPage(recipeId, message = '') {
        return page(`Reserved reward: ${templateName('items', recipeId)}.${message ? '<br>' + message : ''}`,
            [link('claim', 'Collect the recipe'), abandon]);
    }

    function onTalk(state) {
        if (!state.isStarted()) return page(brief, [link('start', 'Accept the contract')]);
        const pending = state.getInt('rewardId');
        if (pending) return pendingPage(pending);
        const kills = state.get('kills', []);
        const objectives = hunts.map((hunt, i) => `${hunt.name} (${hunt.targets.map(id => templateName('npcs', id)).join(', ')}): ${kills[i] || 0}/${hunt.count}`);
        const actions = isReady(state) ? [...poolByEvent].map(([event, pool]) =>
            link(event, pool.name ? `Select ${pool.name}` : 'Submit the patrol report')) : [];
        return page([brief, ...objectives].join('<br>'), [...actions, abandon]);
    }

    async function claim(state) {
        const recipeId = state.getInt('rewardId');
        if (!rewardIds.includes(recipeId)) return null;
        const actor = state.session.actor;
        const capacity = require('../Inventory/PickupCapacity').check(actor, recipeId, 1, {});
        if (capacity.reason) return pendingPage(recipeId, capacityMessages[`quest_reward_${capacity.reason}`]);
        try {
            await steps().apply(state, { gives: [[recipeId, 1]], status: 'created', variables: {}, checkCapacity: true });
        } catch (error) {
            if (capacityMessages[error.message]) return pendingPage(recipeId, capacityMessages[error.message]);
            throw error;
        }
        if (state.session.actor !== actor) return null;
        state.playSound('ItemSound.quest_finish');
        return page(`You received ${templateName('items', recipeId)}.`, [link('start', 'Take another contract')]);
    }

    return {
        id, name, npcs: [npc], startNpcs: [npc], killNpcs, clientJournal: false,
        canTalk: state => state.isStarted() || state.session.actor.fetchLevel() >= level,
        eventNpc(event) {
            return poolByEvent.has(event) || ['start', 'claim', 'confirm_abandon', 'abandon'].includes(event) ? npc : null;
        },
        onTalk,
        async onEvent(state, event) {
            if (!NpcIndex.nearbyTalkNpc(invoke('GameServer/World/World'), state.session)) return null;
            if (event === 'start') {
                if (state.isStarted() || state.session.actor.fetchLevel() < level) return null;
                await steps().apply(state, { variables: { cond: '1' } });
                state.playSound('ItemSound.quest_accept');
                return onTalk(state);
            }
            if (!state.isStarted()) return null;
            if (event === 'confirm_abandon') return page('Abandon this contract and forfeit its progress?', [
                link('abandon', 'Abandon the contract'), link('show_quest', 'Continue the contract')
            ]);
            if (event === 'abandon') {
                await steps().abandon(state);
                return onTalk(state);
            }
            if (event === 'claim') return claim(state);
            const pool = poolByEvent.get(event);
            if (!pool || state.getInt('rewardId') || !isReady(state)) return null;
            const rewardId = pool.recipes[Math.floor(Math.random() * pool.recipes.length)];
            await steps().apply(state, { variables: { ...state.variables, cond: '2', rewardId: String(rewardId) } });
            return pendingPage(rewardId);
        },
        async onKill(state, target) {
            const group = hunts.findIndex(hunt => hunt.targets.includes(target.fetchSelfId()));
            if (group < 0 || state.getInt('rewardId')) return;
            const kills = [...state.get('kills', [])];
            const count = kills[group] || 0;
            if (count >= hunts[group].count) return;
            kills[group] = count + 1;
            await steps().apply(state, { variables: { ...state.variables, kills } });
            if (isReady(state)) state.playSound('ItemSound.quest_middle');
        }
    };
}

module.exports = { create };
