'use strict';

const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPopRaidPrioTankScore', 'botPopRaidPrioDamageWindow', 'botPopRaidPrioDamageScore',
    'botPopRaidPrioBuffBenefit', 'botPopRaidPrioHealerScore', 'botPopRaidPrioTargetScore'
]);
const addon = loadNative();
const Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const Shots = invoke('GameServer/Inventory/ShotStock');
const Rules = invoke('GameServer/Skills/C4SkillRules');
const Buffs = invoke('GameServer/Bot/AI/PartyBuffLoadout');
const F = invoke('GameServer/Formulas');
const Items = require('../../Item/ItemTemplateIndex');
const Supply = require('./RaidSupplyPolicy');
const Requirements = invoke('GameServer/Skills/SkillRequirements');
const Classes = invoke('GameServer/ClassProgression');
const Enchant = invoke('GameServer/Items/C4EnchantRules');
const Henna = invoke('GameServer/Henna/HennaRules');
const Capabilities = require('../../Clan/ClanCandidateCapabilities');
const Healing = require('./RaidHealingEstimate');
const guardsByBoss = new Map();
for (const row of require('../../../../data/Npcs/Minions/c4_raid_bosses.json')) {
    const id = Number(row.bossId);
    if (!guardsByBoss.has(id)) guardsByBoss.set(id, []);
    guardsByBoss.get(id).push(row);
}

// Candidate ordering hints: native attack facts and the indexed shot book,
// without combat simulations or social reads.
// Admission still hydrates all nine and runs the unchanged native forecast.
function facts(state, role, timestamp = Date.now()) {
    let armor = 0, weapon, weaponAttack = 0;
    const armorKinds = [], worn = new Map(), data = invoke('GameServer/DataCache');
    for (const row of Object.values(state.inventory || {})) {
        if (!(row.amount > 0) || !(row.equipped || row.equippedCount > 0)) continue;
        const item = Items.find(data.items, row.selfId), slots = Gear.equippedSlotsFor(row, item?.etc?.slot);
        const adapter = { ...row, slot: slots[0] ?? item?.etc?.slot, rank: item?.etc?.rank, model: { kind: item?.template?.kind },
            isWeapon: () => String(item?.template?.kind).startsWith('Weapon.') };
        for (const slot of slots) worn.set(slot, item?.template?.kind);
        if (slots.some(slot => [0, 6, 9, 10, 11, 12, 13, 15].includes(slot)))
            armor += Number(item?.stats?.pDef || 0) + Enchant.statBonus(adapter, 'pDef');
        if (String(item?.template?.kind).startsWith('Armor.')) armorKinds.push(item.template.kind);
        if (slots.some(slot => [7, 14].includes(slot))) {
            weapon = item; weaponAttack = Number(item?.stats?.pAtk || 0) + Enchant.statBonus(adapter, 'pAtk');
        }
    }
    if (role === 'tank') return { score: addon.botPopRaidPrioTankScore(armor, Number(state.vitals?.maxHp) || 0) };
    if (role === 'damage') {
        const template = Classes.firstClassRow(data.classTemplates || [], Number(state.stats?.classId || state.classId)) || {};
        const base = { ...template.base, ...template.stats, ...state.stats?.coldCombat?.base };
        const henna = Henna.totals(state.stats?.hennas || []), captured = state.stats?.coldCombat?.henna || {};
        for (const key of ['STR', 'DEX']) base[key.toLowerCase()] = Number(base[key.toLowerCase()] || 20)
            + Number(henna[key] || 0) - Number(captured[key] || 0);
        let attackAdd = 0, attackMul = 1, speedMul = 1;
        const gear = { weaponKind: weapon?.template?.kind || '', armorKinds, shield: worn.has(8),
            setKind: Requirements.wornSetKind(worn.get(15), worn.get(10), worn.get(11)) };
        for (const skill of Combat.skillsFor(state)) {
            if (!skill.passive) continue;
            for (const stats of Requirements.passiveStats(Rules.resolveCached({ selfId: skill.selfId, level: skill.level }), gear,
                { hp: 1, maxHp: 1, moving: false, walking: false, seated: false, night: false })) {
                attackAdd += Number(stats.pAtkAdd || 0); attackMul *= Number(stats.pAtkMul || 1);
                speedMul *= Number(stats.pAtkSpdMul || 1);
            }
        }
        // Allow for party haste while ranking the wallet's shot duration.
        const speed = F.calcAtkSpd(Number(base.dex || 20), Number(weapon?.stats?.atkSpd || 300)) * speedMul * 1.5;
        const shot = Shots.planForState(state);
        const stock = Number(state.inventory?.[shot.selfId]?.amount || 0) + Shots.beginnerAmount(state, shot);
        const win = addon.botPopRaidPrioDamageWindow(Number(speed), Boolean(weapon?.template?.kind === 'Weapon.Bow'),
            Number(weapon?.stats?.reuseDelay || 1500), stock, Number(shot.perAction));
        const purchasable = win.missing ? Supply.quote(state, shot.selfId, win.missing, { timestamp, money: Supply.cash(state) })?.units || 0 : 0;
        const attack = F.calcPAtk(Number(state.level), Number(base.str || 20), weaponAttack) * attackMul + attackAdd;
        // No shot stock still leaves real weapon damage; it must not collapse
        // every otherwise different DD to the same zero ordering hint.
        return { score: addon.botPopRaidPrioDamageScore(Number(attack), win.cycle, stock, Number(purchasable), Number(shot.perAction)) };
    }
    const buffs = new Map();
    let efficiency = 0;
    for (const skill of Combat.skillsFor(state)) {
        if (skill.passive) continue;
        efficiency = Math.max(efficiency, Healing.efficiency(skill, Math.max(0, Number(state.vitals?.maxHp) || 0)));
        const semantic = Rules.resolveCached(skill), stats = semantic?.stats || {};
        if (!Capabilities.mainBuffSkill(skill)) continue;
        const benefit = addon.botPopRaidPrioBuffBenefit(Number(stats.pAtkMul || 1), Number(stats.pDefMul || 1),
            Number(stats.maxHpMul || 1), Number(stats.pAtkSpdMul || 1), Number(stats.pCritDamageMul || 1),
            Number(stats.pCritRateMul || 1), Number(stats.pCritRateAdd || 0));
        if (!benefit) continue;
        const family = Buffs.family(semantic.effect, semantic.stackFamily);
        buffs.set(family, Math.max(buffs.get(family) || 0, benefit));
    }
    return { score: addon.botPopRaidPrioHealerScore(Number(efficiency), Number(state.vitals?.maxMp) || 0), buffs };
}

// Two linear scans favour complementary learned buffs over two copies of
// the same loadout. This never adds unlearned skills or bypasses composition.
function* supportPair(healers, scores) {
    const selected = [], supplied = new Map();
    for (let i = 0; i < 2; i++) {
        let best, value = -Infinity;
        for (const state of healers) {
            if (!selected.includes(state)) {
                const hint = scores.get(state.characterId);
                let score = hint.score;
                for (const [family, benefit] of hint.buffs)
                    score += Math.max(0, benefit - (supplied.get(family) || 0));
                if (score > value) { best = state; value = score; }
            }
            yield;
        }
        if (!best) return null;
        selected.push(best);
        for (const [family, benefit] of scores.get(best.characterId).buffs)
            supplied.set(family, Math.max(supplied.get(family) || 0, benefit));
    }
    return selected;
}

function targetScore(spot) {
    const templates = invoke('GameServer/DataCache').npcs;
    const npc = Items.find(templates, spot.raidBossTemplateId);
    if (!npc) return Infinity;
    const guards = [];
    // Cheap template-only hint: work to clear the encounter times its opening
    // attack pressure. Use the same maximum guard counts as admission. Exact
    // weapon matchups, regeneration and respawning waves stay in the forecast.
    for (const row of guardsByBoss.get(Number(npc.selfId)) || []) {
        const count = Number(row.max || row.min || 0);
        if (!count) continue;
        const guard = Items.find(templates, row.minionId);
        if (!guard) return Infinity;
        guards.push({ ...Combat.npcCombatStats(guard), count });
    }
    return addon.botPopRaidPrioTargetScore(Combat.npcCombatStats(npc), guards);
}

module.exports = { facts, supportPair, targetScore };
