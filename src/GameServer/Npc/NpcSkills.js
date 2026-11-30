const SkillRankIndex = require('../Skills/SkillRankIndex');
const SkillModel = invoke('GameServer/Model/Skill');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');

const activeSkills = require('../../../data/Skills/Active/active.json');
const passiveSkills = require('../../../data/Skills/Passive/passive.json');
const npcActiveSkills = require('../../../data/Npcs/Skills/active.json');
const c4SwampSkills = require('../../../data/Npcs/Skills/c4_swamp_of_screams_templates.json');
const c4GardenSkills = require('../../../data/Npcs/Skills/c4_garden_of_beasts_templates.json');
const c4ValleySkills = require('../../../data/Npcs/Skills/c4_valley_of_saints_templates.json');
const c4ForestSkills = require('../../../data/Npcs/Skills/c4_forest_of_the_dead_templates.json');
const c4DevilsIsleSkills = require('../../../data/Npcs/Skills/c4_devils_isle_templates.json');
const c4NecropolisSacrificeSkills = require('../../../data/Npcs/Skills/c4_necropolis_of_sacrifice_templates.json');
const c4DevastatedCastleSkills = require('../../../data/Npcs/Skills/c4_devastated_castle_templates.json');
const c4KetraOrcOutpostSkills = require('../../../data/Npcs/Skills/c4_ketra_orc_outpost_templates.json');
const c4VarkaSilenosStrongholdSkills = require('../../../data/Npcs/Skills/c4_varka_silenos_stronghold_templates.json');
const c4HotSpringsSkills = require('../../../data/Npcs/Skills/c4_hot_springs_templates.json');
const c4WallOfArgosSkills = require('../../../data/Npcs/Skills/c4_wall_of_argos_templates.json');
const c4ForgeOfTheGodsSkills = require('../../../data/Npcs/Skills/c4_forge_of_the_gods_templates.json');
const c4FieldsSkills = require('../../../data/Npcs/Skills/c4_fields_of_silence_and_whispers_templates.json');
const c4HeathenCampSkills = require('../../../data/Npcs/Skills/c4_heathen_camp_templates.json');
const c4ImperialTombSkills = require('../../../data/Npcs/Skills/c4_imperial_tomb_templates.json');
const c4LowLevelRaidBossSkills = require('../../../data/Npcs/Skills/c4_low_level_raid_bosses_templates.json');
const c4RaidBossSkills = require('../../../data/Npcs/Skills/c4_raid_bosses_templates.json');
const c4RaidBossMinionSkills = require('../../../data/Npcs/Skills/c4_raid_boss_minions_templates.json');
const c4GroupLeaderMinionSkills = require('../../../data/Npcs/Skills/c4_group_leader_minions_templates.json');
const c4MobiusMonsterSkills = require('../../../data/Npcs/Skills/c4_mobius_monsters_templates.json');
const c4LegacyMonsterSkillTemplates = require('../../../data/Npcs/Skills/c4_legacy_monster_templates.json');
const c4LegacyMonsterSkillRows = require('../../../data/Npcs/Skills/c4_legacy_monsters.json');
const c4LegacyMonsterIds = new Set(c4LegacyMonsterSkillRows.map((row) => Number(row.npcId)));
const phantomSummons = require('../../../data/Npcs/Skills/c4_phantom_summons.json');
const phantomSummonIds = new Set(phantomSummons.rows.map(row => row.npcId));
const npcSkillRows = [
    ...require('../Siege/Rules').guardSkills,
    ...require('../../../data/Pets/c4-quest-npcs.json').skills,
    ...require('../../../data/Npcs/Skills/skills.json').filter((row) => !c4LegacyMonsterIds.has(Number(row.npcId)) && !phantomSummonIds.has(Number(row.npcId))),
    ...phantomSummons.rows,
    ...c4LegacyMonsterSkillRows,
    ...require('../../../data/Npcs/Skills/c4_swamp_of_screams.json'),
    ...require('../../../data/Npcs/Skills/c4_garden_of_beasts.json'),
    ...require('../../../data/Npcs/Skills/c4_valley_of_saints.json'),
    ...require('../../../data/Npcs/Skills/c4_forest_of_the_dead.json'),
    ...require('../../../data/Npcs/Skills/c4_devils_isle.json'),
    ...require('../../../data/Npcs/Skills/c4_elmore_northeast_coast.json'),
    ...require('../../../data/Npcs/Skills/c4_devastated_castle.json'),
    ...require('../../../data/Npcs/Skills/c4_ketra_orc_outpost.json'),
    ...require('../../../data/Npcs/Skills/c4_varka_silenos_stronghold.json'),
    ...require('../../../data/Npcs/Skills/c4_hot_springs.json'),
    ...require('../../../data/Npcs/Skills/c4_wall_of_argos.json'),
    ...require('../../../data/Npcs/Skills/c4_shrine_of_loyalty.json'),
    ...require('../../../data/Npcs/Skills/c4_forge_of_the_gods.json'),
    ...require('../../../data/Npcs/Skills/c4_fields_of_silence_and_whispers.json'),
    ...require('../../../data/Npcs/Skills/c4_alligator_island.json'),
    ...require('../../../data/Npcs/Skills/c4_heathen_camp.json'),
    ...require('../../../data/Npcs/Skills/c4_imperial_tomb.json'),
    ...require('../../../data/Npcs/Skills/c4_tower_of_insolence.json'),
    ...require('../../../data/Npcs/Skills/c4_blazing_swamp.json'),
    ...require('../../../data/Npcs/Skills/c4_devastated_castle_outskirts.json'),
    ...require('../../../data/Npcs/Skills/c4_antharas_lair.json'),
    ...require('../../../data/Npcs/Skills/c4_devils_isle_elites.json'),
    ...require('../../../data/Npcs/Skills/c4_cemetery.json'),
    ...require('../../../data/Npcs/Skills/c4_forsaken_plains.json'),
    ...require('../../../data/Npcs/Skills/c4_fields_of_massacre.json'),
    ...require('../../../data/Npcs/Skills/c4_ancient_battleground.json'),
    ...require('../../../data/Npcs/Skills/c4_tower_of_insolence_lower_floors.json'),
    ...require('../../../data/Npcs/Skills/c4_skyshadow_meadow.json'),
    ...require('../../../data/Npcs/Skills/c4_beast_farm.json'),
    ...require('../../../data/Npcs/Skills/c4_mobius_monsters.json'),
    ...require('../../../data/Npcs/Skills/c4_remaining_high_level_monsters.json'),
    ...require('../../../data/Npcs/Skills/c4_necropolis_of_sacrifice.json'),
    ...require('../../../data/Npcs/Skills/c4_catacomb_of_the_branded.json'),
    ...require('../../../data/Npcs/Skills/c4_catacomb_of_the_witch.json'),
    ...require('../../../data/Npcs/Skills/c4_necropolis_of_the_disciples.json'),
    ...require('../../../data/Npcs/Skills/c4_necropolis_of_saints.json'),
    ...require('../../../data/Npcs/Skills/c4_necropolis_of_patriots.json'),
    ...require('../../../data/Npcs/Skills/c4_necropolis_of_ascetics.json'),
    ...require('../../../data/Npcs/Skills/c4_necropolis_of_pilgrims.json'),
    ...require('../../../data/Npcs/Skills/c4_necropolis_of_worshipers.json'),
    ...require('../../../data/Npcs/Skills/c4_necropolis_of_martyrs.json'),
    ...require('../../../data/Npcs/Skills/c4_catacomb_of_dark_omen.json'),
    ...require('../../../data/Npcs/Skills/c4_catacomb_of_the_apostate.json'),
    ...require('../../../data/Npcs/Skills/c4_catacomb_of_the_heretics.json'),
    ...require('../../../data/Npcs/Skills/c4_catacomb_of_the_forbidden_path.json'),
    ...require('../../../data/Npcs/Skills/c4_low_level_raid_bosses.json'),
    ...require('../../../data/Npcs/Skills/c4_raid_bosses.json'),
    ...require('../../../data/Npcs/Skills/c4_raid_boss_minions.json'),
    ...require('../../../data/Npcs/Skills/c4_group_leader_minions.json')
];

// These action skills belong to temporary servitors, but their NPC templates
// are generated from class summon skills rather than ordinary spawn rows.
// Keep their sourced level-one definitions here until the NPC-skill datapack
// importer covers all generated servitor templates.
const summonActionSkills = [
    { selfId: 4137, template: { name: 'Hydro Screw', passive: false, spell: true, distance: 500 }, time: { hitTime: 4000, reuse: 8000, buff: 0 }, levels: [{ level: 1, power: 9, mp: 18, hp: 0, itemId: 0, itemCount: 0 }] },
    { selfId: 4139, template: { name: 'Boom Attack', passive: false, spell: true, distance: -1 }, time: { hitTime: 6000, reuse: 8000, buff: 0 }, levels: [{ level: 1, power: 52, mp: 0, hp: 0, itemId: 0, itemCount: 0 }] },
    { selfId: 4230, template: { name: 'Wild Cannon', passive: false, spell: false, distance: 2500 }, time: { hitTime: 10000, reuse: 10500, buff: 0 }, levels: [{ level: 1, power: 532048, mp: 0, hp: 0, itemId: 0, itemCount: 0 }] },
    { selfId: 4378, template: { name: 'Self Damage Shield', passive: false, spell: false, distance: -1 }, time: { hitTime: 1800, reuse: 60000, buff: 60000 }, levels: [{ level: 1, power: 0, mp: 12, hp: 0, itemId: 0, itemCount: 0 }] }
];

const summonActionSkillIds = new Map([
    [13, [4079]],
    [299, [4230]],
    [301, [4139]],
    [1276, [4378]],
    [1277, [4137]],
    [1278, [4138, 4259]]
]);

const skillTemplates = new Map(
    [...activeSkills, ...passiveSkills, ...npcActiveSkills, ...c4LegacyMonsterSkillTemplates, ...c4SwampSkills, ...c4GardenSkills, ...c4ValleySkills, ...summonActionSkills, ...c4ForestSkills, ...c4DevilsIsleSkills, ...c4NecropolisSacrificeSkills, ...c4DevastatedCastleSkills, ...c4KetraOrcOutpostSkills, ...c4VarkaSilenosStrongholdSkills, ...c4HotSpringsSkills, ...c4WallOfArgosSkills, ...c4ForgeOfTheGodsSkills, ...c4FieldsSkills, ...c4HeathenCampSkills, ...c4ImperialTombSkills, ...c4LowLevelRaidBossSkills, ...c4RaidBossSkills, ...c4RaidBossMinionSkills, ...c4GroupLeaderMinionSkills, ...c4MobiusMonsterSkills, ...require('../../../data/Pets/c4-skills.json').skills, ...phantomSummons.templates]
        .map((skill) => [Number(skill.selfId), skill])
);

const skillsByNpc = new Map();
const epic = require('../../../data/RaidBoss/c4_grand_bosses.json');
const epicIds = new Set(epic.npcs.map(row => row.selfId));
epic.skillTemplates.forEach(row => skillTemplates.set(row.selfId, row));
npcSkillRows.forEach((row) => {
    if (epicIds.has(Number(row.npcId))) return;
    const npcId = Number(row.npcId);
    if (!skillsByNpc.has(npcId)) {
        skillsByNpc.set(npcId, []);
    }
    skillsByNpc.get(npcId).push({
        skillId: Number(row.skillId),
        level: Number(row.level) || 1
    });
});
epic.skillRows.forEach(row => {
    if (!skillsByNpc.has(row.npcId)) skillsByNpc.set(row.npcId, []);
    skillsByNpc.get(row.npcId).push(row);
});

const COMBAT_SKILL_TYPES = new Set([
    C4SkillRules.DAMAGE,
    C4SkillRules.DAMAGE_EFFECT,
    C4SkillRules.DEATH_LINK,
    C4SkillRules.FATAL,
    C4SkillRules.DRAIN,
    C4SkillRules.BLOW,
    C4SkillRules.EFFECT,
    C4SkillRules.HOT,
    C4SkillRules.AGGRO_DAMAGE,
    C4SkillRules.GET_PLAYER
]);

function instantiate(row) {
    const template = skillTemplates.get(row.skillId);
    if (!template) {
        return null;
    }

    const levels = template.levels || [];
    const level = SkillRankIndex.findOrPosition(levels, row.level);

    if (!level) {
        return null;
    }

    return new SkillModel({
        ...utils.crushOb(template),
        ...level
    });
}

function forNpc(npc) {
    const rows = (skillsByNpc.get(Number(npc.fetchSelfId?.())) || []).map(row => ({ ...row }));
    const actionSkillIds = summonActionSkillIds.get(Number(npc.fetchSummonSkillId?.())) || [];
    actionSkillIds.forEach((skillId) => {
        if (!rows.some((row) => row.skillId === skillId)) {
            rows.push({ skillId, level: 1 });
        }
    });

    if (npc.fetchIsPet?.()) {
        const ids = { 12311: [4710, 4711], 12526: [4710, 4711], 12312: [4712, 4713], 12527: [4712, 4713],
            12780: [4717, 4718], 12781: [4717, 4718], 12782: [4717, 4718] }[Number(npc.fetchSelfId())] || [];
        const level = invoke('GameServer/Pets/PetRules').skillLevel(npc.fetchLevel());
        for (const id of ids) {
            const previous = rows.find(row => row.skillId === id);
            if (previous) previous.level = level;
            else rows.push({ skillId: id, level });
        }
    }
    return rows
        .map(instantiate)
        .filter(Boolean);
}

function combatSkillsFor(npc) {
    return forNpc(npc).filter((skill) => {
        if (skill.fetchPassive?.()) return false;
        if (skill.fetchSemantic?.().notUsedInC4) return false;
        if (!COMBAT_SKILL_TYPES.has(skill.fetchSkillType?.())) return false;
        if (!['enemy', 'self'].includes(skill.fetchTargetKind?.())) return false;
        if (
            skill.fetchTargetKind?.() === 'enemy' &&
            Number(skill.fetchDistance?.()) < 0 &&
            skill.fetchSemantic?.().sourceTarget !== 'aura'
        ) return false;
        return true;
    });
}

// Prepared once with the datapack; zero is unknown, one physical, three mixed.
// Retain only numeric membership, never the temporary native skill models.
let threatMembership = new Uint8Array(0);
function prepareThreats(npcs) {
    const maximum = npcs.reduce((value, npc) => Math.max(value, Number(npc.selfId)), 0);
    const prepared = new Uint8Array(maximum + 1);
    for (const npc of npcs) {
        const id = Number(npc.selfId);
        if (prepared[id]) continue;
        const actor = { fetchSelfId: () => id, fetchLevel: () => npc.template.level,
            fetchMaxHp: () => npc.vitals?.maxHp || 1, fetchHp: () => npc.vitals?.maxHp || 1 };
        prepared[id] = combatSkillsFor(actor).some(skill => skill.fetchSpell() && skill.fetchTargetKind() === 'enemy') ? 3 : 1;
    }
    threatMembership = prepared;
}
function threatFor(npcId) { return threatMembership[Number(npcId)] || 0; }
function threatBytes() { return threatMembership.byteLength; }

const templatePassives = new Map();
const emptyPassives = Object.freeze([]);
function passiveSkillsFor(npc) {
    // Pets can change rank with level, and summons add their own action rows.
    const dynamic = npc.fetchIsPet?.() || npc.fetchIsSummon?.() || npc.fetchSummonSkillId?.();
    const npcId = dynamic ? null : Number(npc.fetchSelfId?.());
    if (!dynamic) {
        if (!skillsByNpc.has(npcId)) return emptyPassives;
        const held = templatePassives.get(npcId);
        if (held) return held;
    }
    const skills = forNpc(npc).filter((skill) => skill.fetchPassive?.() === true);
    if (dynamic) return skills;
    // A rank overlays the flattened template. Never retain a borrowed nested
    // rank value or freeze the owner's already-shared semantic graph.
    if (skills.some(skill => Object.values(skill.model).some(value => value !== null
        && (typeof value === 'object' || typeof value === 'function')))) return skills;
    for (const skill of skills) {
        Object.freeze(skill.model);
        Object.freeze(skill);
    }
    Object.freeze(skills);
    templatePassives.set(npcId, skills);
    return skills;
}

function maxHpMultiplierFor(npc) {
    return passiveSkillsFor(npc).reduce((total, skill) => {
        const value = Number(skill.fetchSemantic?.().stats?.maxHpMul);
        return Number.isFinite(value) && value > 0 ? total * value : total;
    }, 1);
}

// Cold combat has datapack templates rather than live NPCs. Preserve its
// first permanent-skill projection per numeric NPC ID for this process;
// live pets/servitors still resolve their current skills through forNpc.
const templateMaxHpMultipliers = new Map();
function templateMaxHpMultiplierFor(npc) {
    const npcId = Number(npc?.selfId || 0);
    if (!npcId) return 1;
    if (!templateMaxHpMultipliers.has(npcId)) {
        const reference = {
            fetchSelfId: () => npcId,
            fetchSummonSkillId: () => Number(npc?.summonSkillId || 0)
        };
        templateMaxHpMultipliers.set(npcId, maxHpMultiplierFor(reference));
    }
    return templateMaxHpMultipliers.get(npcId);
}

module.exports = {
    forId: (skillId, level = 1) => instantiate({ skillId, level }),
    prepareThreats,
    threatFor,
    threatBytes,
    forNpc,
    combatSkillsFor,
    passiveSkillsFor,
    maxHpMultiplierFor,
    templateMaxHpMultiplierFor
};
