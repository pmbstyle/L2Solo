'use strict';

const Floor = require('../Population/SurvivalFloor');
const ItemIndex = require('../../Item/ItemTemplateIndex');
const ShotStock = require('../../Inventory/ShotStock');

function carryRoom(state) {
    const maximum = state.maxLoad || require('../Population/ColdCombatProfile').profileFor(state, 0).maxLoad;
    return Floor.loadLimit(maximum) - Floor.stateInventory(state, invoke('GameServer/DataCache').items).load;
}

function limitTarget(state, plan, target) {
    if (!ShotStock.isPersonalShot(state, plan.selfId)) return target;
    const item = ItemIndex.find(invoke('GameServer/DataCache').items, plan.selfId);
    const mass = Number(item?.template?.mass || 0);
    if (!(mass > 0)) return target;
    const held = Number(state.inventory?.[plan.selfId]?.amount || 0) + ShotStock.beginnerAmount(state, plan);
    return Math.min(target, held + Math.max(0, Math.floor(carryRoom(state) / mass)));
}

// Keep the ordinary stock plan and its funding unless the load actually caps it.
function limitRestock(state, plan, context, kit, fixedTarget) {
    const desired = fixedTarget ?? invoke('GameServer/Bot/Economy/EconomyContext').visitStock(context, kit, 'shots').row.target;
    const limited = limitTarget(state, plan, desired);
    return limited < desired ? limited : fixedTarget;
}

module.exports = { carryRoom, limitTarget, limitRestock };
