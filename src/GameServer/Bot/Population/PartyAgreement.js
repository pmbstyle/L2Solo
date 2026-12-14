'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyAgreePropose', 'botPartyAgreeSelectRecipient',
    'botPartyAgreeDescribe', 'botPartyAgreeFormationText'
])();
const RoundLoot = require('./RoundLoot');
const MODES = ['need', 'random', 'turn'];
const positive = value => Math.max(0, Number(value) || 0);
const strOrUndef = v => (v ? String(v) : undefined);

function propose(leader, members, objective, { persona, rng = Math.random, affinity = 0 } = {}) {
    const help = objective?.helpDeal;
    const base = addon.botPartyAgreePropose({
        empathy: Number(persona?.traits?.empathy ?? 0.5), commitment: Number(persona?.traits?.commitment ?? 0.5),
        rngRoll: Number(rng()), affinity: Number(affinity),
        leaderId: Number(leader.characterId), memberIds: members.map(member => Number(member.characterId)),
        helpDeal: help ? { payerId: Number(help.payerId), itemId: Number(help.itemId || 0),
            count: Number(help.count || 0), fee: Number(help.fee || 0) } : undefined
    });
    const Material = require('./CraftMaterialParty');
    return { mode: base.mode, spoil: base.spoil, ...(Material.isObjective(objective) ? Material.agreement(members, objective) : {}),
        cursor: base.cursor, leaderId: base.leaderId, memberIds: base.memberIds, ...(base.help ? { help: base.help } : {}) };
}

function allocate(memberResults, agreement, { rng = Math.random, needScore = () => -Infinity,
    bags = [], takes = () => true } = {}) {
    if (!agreement || !MODES.includes(agreement.mode) || !memberResults.length) return null;
    const copies = memberResults.map(entry => ({ ...entry, result: { ...entry.result,
        materialize: { ...entry.result.materialize, items: [] } } }));
    const projected = new Map(copies.map((entry, index) => [Number(entry.state.characterId), { ...(bags[index] || entry.state.inventory) }]));
    const fits = (entry, item) => takes(entry.state, projected.get(Number(entry.state.characterId)), item);
    let refused = 0;
    const transfers = [];
    const Material = agreement.materialNeeds ? require('./CraftMaterialParty') : null;
    const materialNeeds = agreement.materialNeeds?.slice(0, Material.MAX_MEMBERS).map(row => ({ ...row }));
    let cursor = Math.max(0, Math.floor(positive(agreement.cursor)));
    for (const source of memberResults) for (const item of source.result.materialize?.items || []) {
        let unassigned = positive(item.amount);
        if (materialNeeds) {
            for (const goal of materialNeeds.filter(row => Number(row.itemId) === Number(item.selfId))) {
                const owner = copies.find(entry => Number(entry.state.characterId) === Number(goal.characterId));
                if (!owner || !unassigned) continue;
                const inventory = projected.get(Number(owner.state.characterId));
                const count = Math.min(unassigned, Material.remaining(owner.state, goal, inventory));
                if (!(count > 0) || !fits(owner, { ...item, amount: count })) continue;
                const reward = { ...item, amount: count }; delete reward.partySpoil;
                owner.result.materialize.items.push(reward);
                goal.collected = positive(goal.collected) + count;
                projected.set(Number(owner.state.characterId), RoundLoot.addTo(inventory, [reward]));
                if (Number(owner.state.characterId) !== Number(source.state.characterId))
                    transfers.push({ from: source.state, to: owner.state, item: reward });
                unassigned -= count;
            }
            if (!unassigned) continue;
        }
        const distributedItem = unassigned === positive(item.amount) ? item : { ...item, amount: unassigned };
        const sourceIdx = copies.findIndex(entry => Number(entry.state.characterId) === Number(source.state.characterId));
        const helpOwnerIdx = agreement.help?.status === 'funded' && Number(item.selfId) === Number(agreement.help.itemId)
            ? copies.findIndex(entry => Number(entry.state.characterId) === Number(agreement.help.payerId)) : -1;
        const pick = addon.botPartyAgreeSelectRecipient({
            mode: agreement.mode, spoil: strOrUndef(agreement.spoil), hasMaterialNeeds: Boolean(materialNeeds),
            partySpoil: Boolean(item.partySpoil), copiesLen: copies.length,
            sourceIdx: sourceIdx >= 0 ? sourceIdx : undefined, helpOwnerIdx: helpOwnerIdx >= 0 ? helpOwnerIdx : undefined,
            fitting: copies.map(entry => Boolean(fits(entry, distributedItem))), cursor
        }, indices => Float64Array.from(indices, i => Number(needScore(copies[i].state, item, projected))), () => Number(rng()));
        cursor = pick.nextCursor;
        if (pick.refused || pick.recipientIdx === undefined) { refused += 1; continue; }
        const recipient = copies[pick.recipientIdx];
        const reward = { ...distributedItem }; delete reward.partySpoil;
        recipient.result.materialize.items.push(reward);
        projected.set(Number(recipient.state.characterId), RoundLoot.addTo(projected.get(Number(recipient.state.characterId)), [reward]));
        if (Number(recipient.state.characterId) !== Number(source.state.characterId))
            transfers.push({ from: source.state, to: recipient.state, item: distributedItem });
    }
    return { memberResults: copies, transfers, refused, agreement: { ...agreement, cursor, ...(materialNeeds ? { materialNeeds } : {}) } };
}

function describeInputs(goal, agreement, place, includeGoal) {
    const help = agreement?.help;
    const itemId = includeGoal && help?.fee > 0 ? help.itemId : includeGoal && goal?.itemId;
    const namedItem = itemId ? require('../../Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, itemId)?.template?.name : undefined;
    const destination = includeGoal && goal?.spotId ? invoke('GameServer/Bot/AI/BotChatLocation').describe({ spotId: goal.spotId }) : undefined;
    return { namedItem: strOrUndef(namedItem), destination: strOrUndef(destination), place: strOrUndef(place),
        hasGoalItemId: Boolean(goal?.itemId), helpFee: Number(help?.fee || 0), mode: strOrUndef(agreement?.mode) };
}
const describe = (goal, agreement, { place, includeGoal = true } = {}) => addon.botPartyAgreeDescribe(describeInputs(goal, agreement, place, includeGoal));
function formationText(name, spotId, goal, agreement) {
    const place = invoke('GameServer/Bot/AI/BotChatLocation').describe({ spotId });
    return addon.botPartyAgreeFormationText(String(name), String(place), describeInputs(goal, agreement, place, true));
}

module.exports = { MODES, propose, allocate, describe, formationText };
