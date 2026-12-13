const assert = require('assert');
require('../src/Global');
const Data = invoke('GameServer/DataCache'); Data.init();
const Armor = invoke('GameServer/Bot/AI/BotArmorPolicy');
const Upgrade = invoke('GameServer/Bot/AI/BotEquipmentUpgrade');
const Acquisition = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const Item = invoke('GameServer/Item/Item');
const get = id => Data.items.find(item => item.selfId === id);
const set = [1101,1104,44].map(get);
assert(set.every(Boolean));
const old = set.map((item,i) => new Item(100+i,{...utils.crushOb(item),equipped:true}));
const replacementTemplate = Data.items.find(item => item.etc?.rank === 'none' && item.etc.slot === 6
    && item.stats.pDef > get(44).stats.pDef && item.stats.pDef < get(44).stats.pDef + 15 && item.template.price > 0);
assert(replacementTemplate);
const replacement = new Item(110,{...utils.crushOb(replacementTemplate),equipped:false});
const items = [...old,replacement];
const actor = { fetchClassId: () => 15, fetchLevel: () => 19,
    backpack: { fetchItems: () => items, fetchEquippedWeapon: () => null,
        fetchPaperdollId: slot => old.find(item => item.fetchSlot() === slot)?.fetchId(),
        fetchItemRaw: id => items.find(item => item.fetchId() === id) } };
const session = { actor, accountId: 'bot_armor' };
assert(Armor.score(set,'healer') > Armor.score([set[0],set[1],replacementTemplate],'healer'), 'cast speed can outweigh a small helmet defense gain');
assert(Armor.score(set,'buffer',17) > Armor.score(set,'buffer',21), 'Prophet values casting bonuses; Sword Singer uses the physical support profile');
assert.deepStrictEqual(Upgrade.findBestUpgrades(session), [], 'native equipment retains useful complete robe set');
assert.strictEqual(Upgrade.applyCandidate(session,110,{force:true}).reason,'not_an_upgrade','manual bot equip tool uses the same complete-set decision');
const inventory = Object.fromEntries([...set,replacementTemplate].map(item => [item.selfId,{selfId:item.selfId,amount:1,
    slot:item.etc.slot,equipped:item.selfId!==replacementTemplate.selfId,equippedSlots:item.selfId!==replacementTemplate.selfId?[item.etc.slot]:[]}]));
const state = { level:19,stats:{classId:15},inventory };
const cold = Acquisition.equipInventoryUpgrades(state,inventory);
assert(cold[44].equipped && !cold[replacementTemplate.selfId].equipped,'cold equipment keeps the same complete set');
assert.deepStrictEqual(Acquisition.equipInventoryUpgrades({...state,inventory:cold},cold),cold,'repeated optimization is stable');
const missing = {...inventory}; delete missing[44];
const incomplete = Acquisition.equipInventoryUpgrades({...state,inventory:missing},missing);
assert(incomplete[replacementTemplate.selfId].equipped,'missing set parts do not fabricate a set bonus');
const bow = Data.items.find(item => item.template.kind==='Weapon.Bow' && item.etc.rank==='none');
const wrongWeapon = {level:19,stats:{classId:15},inventory:{[bow.selfId]:{selfId:bow.selfId,amount:1,equipped:true,slot:bow.etc.slot}}};
assert.strictEqual(Acquisition.combatReadiness(wrongWeapon).hasWeapon,false,'hunt readiness cannot count a weapon incompatible with the planned class build');
assert.strictEqual(Acquisition.partyNeedReasonForSource(wrongWeapon,{npcLevel:1}),'missing_weapon');
const optimized = Armor.optimize([set[0],set[1],replacementTemplate],[...set,replacementTemplate],{role:'healer',budget:0});
assert(!Armor.completeSets(optimized).length,'set planning respects the acquisition budget');

// Base-stat, speed, regen, evasion, and accuracy set bonuses must be valued so complete
// C4 sets (e.g. Blue Wolf Heavy, Plated Leather, Mithril Light, Doom/Demon/Blue Wolf Robe)
// beat mixed full-body/equal-P.Def loadouts while incomplete sets remain rejected.
{
    const doomPlate = get(2381);
    const bwChest = get(358);
    const bwGaiters = get(2380);
    const bwHelm = get(2416);
    const bwGloves = get(5718);
    const bwBoots = get(5734);
    assert([doomPlate, bwChest, bwGaiters, bwHelm, bwGloves, bwBoots].every(Boolean), 'B-grade heavy templates exist');

    // Positive control: incomplete Blue Wolf Heavy (missing gaiters 2380) must keep Doom Plate Armor (2381).
    const worn = [
        new Item(9900281, { ...utils.crushOb(doomPlate), equipped: true }),
        new Item(9900282, { ...utils.crushOb(bwHelm), equipped: true }),
        new Item(9900283, { ...utils.crushOb(bwGloves), equipped: true }),
        new Item(9900284, { ...utils.crushOb(bwBoots), equipped: true })
    ];
    const looseChest = new Item(9900285, { ...utils.crushOb(bwChest), equipped: false });
    const incompleteItems = [...worn, looseChest];
    const gladiator = {
        fetchClassId: () => 2,
        fetchLevel: () => 55,
        backpack: {
            fetchItems: () => incompleteItems,
            fetchEquippedWeapon: () => null,
            fetchPaperdollId: (slot) => worn.find((i) => i.fetchSlot() === slot)?.fetchId(),
            fetchItemRaw: (id) => incompleteItems.find((i) => i.fetchId() === id)
        }
    };
    const incompleteUpgrades = Upgrade.findBestUpgrades({ actor: gladiator, accountId: 'bot_headless_28' });
    assert.strictEqual(
        incompleteUpgrades.some((u) => u.item.fetchSelfId() === 358),
        false,
        'positive control: incomplete Blue Wolf set must keep Doom Plate Armor (2381)'
    );

    // Complete Blue Wolf Heavy Set (+3 STR, -1 CON, -2 DEX, +7 Speed, +5.24% HP Regen) must score above
    // mixed Doom Plate + BW head/gloves/boots and be chosen by optimize() and findBestUpgrades().
    const mixedBaseline = [doomPlate, bwHelm, bwGloves, bwBoots];
    const fullBwSet = [bwChest, bwGaiters, bwHelm, bwGloves, bwBoots];
    assert(
        Armor.score(fullBwSet, 'dps', 2) > Armor.score(mixedBaseline, 'dps', 2) + 0.01,
        `complete Blue Wolf Heavy set must score above mixed Doom Plate (${Armor.score(fullBwSet, 'dps', 2)} vs ${Armor.score(mixedBaseline, 'dps', 2)})`
    );
    const chosenBw = Armor.optimize(mixedBaseline, [...mixedBaseline, bwChest, bwGaiters], { role: 'dps', classId: 2 });
    const chosenIds = new Set(chosenBw.map((i) => Armor.view(i).id));
    assert(chosenIds.has(358) && chosenIds.has(2380), 'optimize must equip complete Blue Wolf Heavy set (358 + 2380)');

    const looseGaiters = new Item(9900286, { ...utils.crushOb(bwGaiters), equipped: false });
    const completeItems = [...worn, looseChest, looseGaiters];
    const gladiatorComplete = {
        ...gladiator,
        backpack: {
            fetchItems: () => completeItems,
            fetchEquippedWeapon: () => null,
            fetchPaperdollId: (slot) => worn.find((i) => i.fetchSlot() === slot)?.fetchId(),
            fetchItemRaw: (id) => completeItems.find((i) => i.fetchId() === id)
        }
    };
    const completeUpgrades = Upgrade.findBestUpgrades({ actor: gladiatorComplete, accountId: 'bot_headless_28' });
    assert(
        completeUpgrades.some((u) => u.item.fetchSelfId() === 358) && completeUpgrades.some((u) => u.item.fetchSelfId() === 2380),
        'findBestUpgrades must equip complete Blue Wolf Heavy set over mixed Doom Plate'
    );

    // Other C4 base-stat, evasion, speed, and regen sets must also score above identical-defense zero-bonus pieces.
    const Sets = invoke('GameServer/Items/C4ArmorSets');
    const sameDefenseProxy = (parts) => parts.map((p, idx) => ({
        selfId: 900000 + idx,
        slot: p.etc.slot,
        pDef: p.stats?.pDef || 0,
        maxMp: p.stats?.maxMp || p.etc?.mp || 0,
        price: p.template?.price || 0
    }));
    const setByName = (pattern) => {
        const entry = Sets.ARMOR_SETS.find((s) => pattern.test(s.name || ''));
        assert(entry, `armor set matching ${pattern} exists`);
        return [entry.chest, entry.legs, entry.head, entry.gloves, entry.feet].filter(Boolean).map(get);
    };
    const platedLeather = setByName(/Plated Leather/i);
    assert(Armor.score(platedLeather, 'dps', 2) > Armor.score(sameDefenseProxy(platedLeather), 'dps', 2),
        'Plated Leather (+4 STR, -1 CON) must beat equal-P.Def mixed armor for DPS');
    const mithrilLight = setByName(/Mithril Light/i);
    assert(Armor.score(mithrilLight, 'dps', 8) > Armor.score(sameDefenseProxy(mithrilLight), 'dps', 8),
        'Mithril Light (+4 Evasion) must beat equal-P.Def mixed armor for melee');
    const doomRobe = setByName(/Doom Robe/i);
    assert(Armor.score(doomRobe, 'mage', 12) > Armor.score(sameDefenseProxy(doomRobe), 'mage', 12),
        'Doom Robe (+2 INT, +7 Speed, +5.24% MP Regen) must beat equal-P.Def mixed robes for mages');
    const demonRobe = setByName(/Demon Robe/i);
    assert(Armor.score(demonRobe, 'mage', 12) > Armor.score(sameDefenseProxy(demonRobe), 'mage', 12),
        'Demon Robe (+4 INT) must beat equal-P.Def mixed robes for mages');
    const doomHeavy = setByName(/Doom Heavy/i);
    assert(Armor.score(fullBwSet, 'dps', 2) > Armor.score(doomHeavy, 'dps', 2),
        'DPS prefers Blue Wolf Heavy (+3 STR, +7 Speed) over Doom Heavy (-3 STR, +3 CON)');
    assert(Armor.score(doomHeavy, 'tank', 5) > Armor.score(fullBwSet, 'tank', 5),
        'Tank prefers Doom Heavy (+3 CON, +320 HP) over Blue Wolf Heavy (-1 CON, -2 DEX)');
}

console.log('Complete armor value, hot/cold equipment stability, budget and hunt readiness passed');
