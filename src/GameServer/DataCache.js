'use strict';

const ItemTemplateIndex = require('./Item/ItemTemplateIndex');
const validateSchema = require('jsonschema').validate;
const ClassProgression = invoke('GameServer/ClassProgression');
const RaidBossBalance = invoke('GameServer/RaidBoss/RaidBossBalance');
const GrandBosses = require('./RaidBoss/GrandBossRules');

const DataCache = {
    // validate: false loads the same files without the schema check, which only warns:
    // the cold worker re-reads the datapack the main thread checked at startup.
    init: ({ validate = true } = {}) => {
        const validateModel = (filepath) => loadModel(filepath, validate);
        const path = '../data/';
        // Generated NPC templates predate the source AI enum; merge the
        // source-backed profile before any NPC instance is spawned.
        const npcAiTypes = invoke(path + 'Npcs/ai');
        const c4LegacyMonsters = validateModel(path + 'Npcs/c4_legacy_monsters');
        const c4LegacyMonsterIds = new Set(c4LegacyMonsters.map((npc) => Number(npc.selfId)));

        DataCache.classTemplates  = validateModel(path + 'Templates/templates');
        ClassProgression.expandTemplates(DataCache.classTemplates);
        DataCache.newbieItems     = validateModel(path + 'Templates/Items/items');
        DataCache.newbieShortcuts = validateModel(path + 'Templates/Shortcuts/shortcuts');
        DataCache.newbieSpawns    = validateModel(path + 'Templates/Spawns/spawns');
        DataCache.experience      = validateModel(path + 'Templates/Experience/experience');
        DataCache.revitalize      = validateModel(path + 'Templates/Revitalize/revitalize');
        DataCache.skillTree       = validateModel(path + 'Skills/Tree/tree');
        // Loaded catalog IDs/order are fixed after expansion. Payload rows stay
        // borrowed; independently supplied/replaced sources are read fresh.
        for (const source of [DataCache.classTemplates, DataCache.newbieShortcuts, DataCache.newbieSpawns, DataCache.skillTree]) {
            ClassProgression.registerLoadedSource(source);
        }
        const C4LateTownGatekeepers = invoke('GameServer/World/C4LateTownGatekeepers');
        const C4SevenSignsDungeonTeleports = invoke('GameServer/World/C4SevenSignsDungeonTeleports');
        DataCache.npcs            = applyNpcAiTypes([
            ...validateModel(path + 'Npcs/c4_christmas'),
            ...validateModel(path + 'Npcs/c4_heine'),
            ...validateModel(path + 'Npcs/c4_goddard_rune'),
            ...validateModel(path + 'Npcs/c4_symbol_makers'),
            ...require('../../data/Pets/c4-quest-npcs.json').npcs,
            ...validateModel(path + 'Npcs/npcs').filter((npc) => npc.selfId !== 135 && !c4LegacyMonsterIds.has(Number(npc.selfId))),
            ...c4LegacyMonsters,
            ...validateModel(path + 'Npcs/summons'),
            ...validateModel(path + 'Npcs/c4_swamp_of_screams'),
            ...validateModel(path + 'Npcs/c4_garden_of_beasts'),
            ...validateModel(path + 'Npcs/c4_valley_of_saints'),
            ...validateModel(path + 'Npcs/c4_forest_of_the_dead'),
            ...validateModel(path + 'Npcs/c4_devils_isle'),
            ...validateModel(path + 'Npcs/c4_elmore_northeast_coast'),
            ...validateModel(path + 'Npcs/c4_devastated_castle'),
            ...validateModel(path + 'Npcs/c4_ketra_orc_outpost'),
            ...validateModel(path + 'Npcs/c4_varka_silenos_stronghold'),
            ...validateModel(path + 'Npcs/c4_hot_springs'),
            ...validateModel(path + 'Npcs/c4_wall_of_argos'),
            ...validateModel(path + 'Npcs/c4_shrine_of_loyalty'),
            ...validateModel(path + 'Npcs/c4_forge_of_the_gods'),
            ...validateModel(path + 'Npcs/c4_maille_lizardmen'),
            ...validateModel(path + 'Npcs/c4_fields_of_silence_and_whispers'),
            ...validateModel(path + 'Npcs/c4_alligator_island'),
            ...validateModel(path + 'Npcs/c4_heathen_camp'),
            ...validateModel(path + 'Npcs/c4_imperial_tomb'),
            ...validateModel(path + 'Npcs/c4_tower_of_insolence'),
            ...validateModel(path + 'Npcs/c4_blazing_swamp'),
            ...validateModel(path + 'Npcs/c4_devastated_castle_outskirts'),
            ...validateModel(path + 'Npcs/c4_antharas_lair'),
            ...validateModel(path + 'Npcs/c4_devils_isle_elites'),
            ...validateModel(path + 'Npcs/c4_cemetery'),
            ...validateModel(path + 'Npcs/c4_forsaken_plains'),
            ...validateModel(path + 'Npcs/c4_fields_of_massacre'),
            ...validateModel(path + 'Npcs/c4_ancient_battleground'),
            ...validateModel(path + 'Npcs/c4_tower_of_insolence_lower_floors'),
            ...validateModel(path + 'Npcs/c4_skyshadow_meadow'),
            ...validateModel(path + 'Npcs/c4_beast_farm'),
            ...validateModel(path + 'Npcs/c4_remaining_high_level_monsters'),
            ...validateModel(path + 'Npcs/c4_necropolis_of_sacrifice'),
            ...validateModel(path + 'Npcs/c4_catacomb_of_the_branded'),
            ...validateModel(path + 'Npcs/c4_catacomb_of_the_witch'),
            ...validateModel(path + 'Npcs/c4_necropolis_of_the_disciples'),
            ...validateModel(path + 'Npcs/c4_necropolis_of_saints'),
            ...validateModel(path + 'Npcs/c4_necropolis_of_patriots'),
            ...validateModel(path + 'Npcs/c4_necropolis_of_ascetics'),
            ...validateModel(path + 'Npcs/c4_necropolis_of_pilgrims'),
            ...validateModel(path + 'Npcs/c4_necropolis_of_worshipers'),
            ...validateModel(path + 'Npcs/c4_necropolis_of_martyrs'),
            ...validateModel(path + 'Npcs/c4_catacomb_of_dark_omen'),
            ...validateModel(path + 'Npcs/c4_catacomb_of_the_apostate'),
            ...validateModel(path + 'Npcs/c4_catacomb_of_the_heretics'),
            ...validateModel(path + 'Npcs/c4_catacomb_of_the_forbidden_path'),
            ...validateModel(path + 'Npcs/c4_low_level_raid_bosses'),
            ...validateModel(path + 'Npcs/c4_raid_bosses'),
            ...validateModel(path + 'Npcs/c4_raid_boss_minions'),
            ...validateModel(path + 'Npcs/c4_group_leader_minions'),
            ...validateModel(path + 'Npcs/c4_quest_content'),
            ...validateModel(path + 'Npcs/c4_mobius_monsters'),
            ...C4LateTownGatekeepers.npcs,
            ...require('./World/GiranMammon').npcs,
            ...require('./World/GiranCrystallizationStation').npcs,
            require('./World/GiantsCaveSurveyor').template,
            ...validateModel(path + 'Npcs/clan_halls'),
            ...C4SevenSignsDungeonTeleports.npcs
        ], npcAiTypes);
        const epicNpcIds = new Set(GrandBosses.data.npcs.map(row => row.selfId));
        DataCache.npcs = RaidBossBalance.weakenTemplates([
            ...DataCache.npcs.filter(row => !epicNpcIds.has(row.selfId)), ...GrandBosses.data.npcs
        ]);
        DataCache.npcSpawns       = [
            ...validateModel(path + 'Npcs/Spawns/spawns'),
            ...validateModel(path + 'Npcs/Spawns/c4_mobius_monsters'),
            ...validateModel(path + 'Npcs/Spawns/c4_low_level_raid_bosses'),
            ...validateModel(path + 'Npcs/Spawns/c4_raid_bosses'),
            ...validateModel(path + 'Npcs/Spawns/c4_quest_content'),
            ...C4LateTownGatekeepers.spawns,
            ...require('./World/GiranMammon').spawns,
            ...require('./World/GiranCrystallizationStation').spawns,
            ...validateModel(path + 'Npcs/Spawns/clan_halls'),
            ...C4SevenSignsDungeonTeleports.spawns,
            ...require('../../data/Pets/c4-quest-npcs.json').spawns,
            ...validateModel(path + 'Npcs/Spawns/c4_heine'),
            ...validateModel(path + 'Npcs/Spawns/c4_goddard_rune'),
            ...validateModel(path + 'Npcs/Spawns/c4_symbol_makers')
        ];
        DataCache.npcRewards      = [
            ...require('../../data/Pets/c4-quest-npcs.json').rewards,
            ...validateModel(path + 'Npcs/Rewards/rewards').filter((reward) => reward.selfId !== 135),
            ...validateModel(path + 'Npcs/Rewards/c4_swamp_of_screams'),
            ...validateModel(path + 'Npcs/Rewards/c4_garden_of_beasts'),
            ...validateModel(path + 'Npcs/Rewards/c4_valley_of_saints'),
            ...validateModel(path + 'Npcs/Rewards/c4_forest_of_the_dead'),
            ...validateModel(path + 'Npcs/Rewards/c4_devils_isle'),
            ...validateModel(path + 'Npcs/Rewards/c4_elmore_northeast_coast'),
            ...validateModel(path + 'Npcs/Rewards/c4_devastated_castle'),
            ...validateModel(path + 'Npcs/Rewards/c4_ketra_orc_outpost'),
            ...validateModel(path + 'Npcs/Rewards/c4_varka_silenos_stronghold'),
            ...validateModel(path + 'Npcs/Rewards/c4_hot_springs'),
            ...validateModel(path + 'Npcs/Rewards/c4_wall_of_argos'),
            ...validateModel(path + 'Npcs/Rewards/c4_shrine_of_loyalty'),
            ...validateModel(path + 'Npcs/Rewards/c4_forge_of_the_gods'),
            ...validateModel(path + 'Npcs/Rewards/c4_fields_of_silence_and_whispers'),
            ...validateModel(path + 'Npcs/Rewards/c4_maille_lizardmen'),
            ...validateModel(path + 'Npcs/Rewards/c4_alligator_island'),
            ...validateModel(path + 'Npcs/Rewards/c4_heathen_camp'),
            ...validateModel(path + 'Npcs/Rewards/c4_imperial_tomb'),
            ...validateModel(path + 'Npcs/Rewards/c4_tower_of_insolence'),
            ...validateModel(path + 'Npcs/Rewards/c4_blazing_swamp'),
            ...validateModel(path + 'Npcs/Rewards/c4_devastated_castle_outskirts'),
            ...validateModel(path + 'Npcs/Rewards/c4_antharas_lair'),
            ...validateModel(path + 'Npcs/Rewards/c4_devils_isle_elites'),
            ...validateModel(path + 'Npcs/Rewards/c4_cemetery'),
            ...validateModel(path + 'Npcs/Rewards/c4_forsaken_plains'),
            ...validateModel(path + 'Npcs/Rewards/c4_fields_of_massacre'),
            ...validateModel(path + 'Npcs/Rewards/c4_ancient_battleground'),
            ...validateModel(path + 'Npcs/Rewards/c4_tower_of_insolence_lower_floors'),
            ...validateModel(path + 'Npcs/Rewards/c4_skyshadow_meadow'),
            ...validateModel(path + 'Npcs/Rewards/c4_beast_farm'),
            ...validateModel(path + 'Npcs/Rewards/c4_mobius_monsters'),
            ...validateModel(path + 'Npcs/Rewards/c4_remaining_high_level_monsters'),
            ...validateModel(path + 'Npcs/Rewards/c4_necropolis_of_sacrifice'),
            ...validateModel(path + 'Npcs/Rewards/c4_catacomb_of_the_branded'),
            ...validateModel(path + 'Npcs/Rewards/c4_catacomb_of_the_witch'),
            ...validateModel(path + 'Npcs/Rewards/c4_necropolis_of_the_disciples'),
            ...validateModel(path + 'Npcs/Rewards/c4_necropolis_of_saints'),
            ...validateModel(path + 'Npcs/Rewards/c4_necropolis_of_patriots'),
            ...validateModel(path + 'Npcs/Rewards/c4_necropolis_of_ascetics'),
            ...validateModel(path + 'Npcs/Rewards/c4_necropolis_of_pilgrims'),
            ...validateModel(path + 'Npcs/Rewards/c4_necropolis_of_worshipers'),
            ...validateModel(path + 'Npcs/Rewards/c4_necropolis_of_martyrs'),
            ...validateModel(path + 'Npcs/Rewards/c4_catacomb_of_dark_omen'),
            ...validateModel(path + 'Npcs/Rewards/c4_catacomb_of_the_apostate'),
            ...validateModel(path + 'Npcs/Rewards/c4_catacomb_of_the_heretics'),
            ...validateModel(path + 'Npcs/Rewards/c4_catacomb_of_the_forbidden_path'),
            ...validateModel(path + 'Npcs/Rewards/c4_low_level_raid_bosses'),
            ...validateModel(path + 'Npcs/Rewards/c4_raid_bosses'),
            ...validateModel(path + 'Npcs/Rewards/c4_raid_boss_minions'),
            ...validateModel(path + 'Npcs/Rewards/c4_group_leader_minions')
        ];
        const epicDrops = new Map(GrandBosses.data.epicDrops.map(drop => [drop.npcId, drop]));
        // Build the final array before ItemTemplateIndex sees it. Replacing
        // rows in an indexed array leaves its cached ID lookups on old rows.
        DataCache.npcRewards = DataCache.npcRewards.map(reward => {
            const drop = epicDrops.get(reward.selfId);
            if (!drop) return reward;
            return { ...reward, rewards: [...reward.rewards.filter(group =>
                !group.items.some(item => item.selfId === drop.itemId)), { overall: drop.chance, epic: true,
                items: [{ selfId: drop.itemId, min: drop.min, max: drop.max, chance: 100 }] }] };
        });
        // Script-owned groups and post-death cubes cannot also exist as
        // ordinary always-on spawns. Ambient guards retain their source places.
        const ownedIds = new Set([12053, ...GrandBosses.data.ambientSpawns.map(row => row.selfId)]);
        DataCache.npcSpawns = DataCache.npcSpawns.map(area => ({ ...area,
            spawns: area.spawns.filter(spawn => !ownedIds.has(spawn.selfId)).map(spawn => (
                GrandBosses.isGrandBoss(spawn)
                    ? { ...spawn, total: 1, coords: GrandBosses.data.locations[spawn.selfId] } : spawn
            )) }));
        DataCache.npcSpawns.push({ selfId: 'c4_grand_boss_ambient', bounds: [], spawns: GrandBosses.data.ambientSpawns });
        DataCache.npcSpawns.push(require('./World/GiantsCaveSurveyor').spawn);
        DataCache.adminShop       = validateModel(path + 'Admin/Shop/shop');

        DataCache.items = [
            ...validateModel(path + 'Items/Armors/c4_christmas'),
            ...validateModel(path + 'Items/Armors/armors'),
            ...validateModel(path + 'Items/Armors/c4_b_grade'),
            ...validateModel(path + 'Items/Armors/c4_a_grade'),
            ...validateModel(path + 'Items/Armors/c4_sealed_a_grade'),
            ...validateModel(path + 'Items/Armors/c4_s_grade'),
            ...validateModel(path + 'Items/Armors/c4_unsealed'),
            ...validateModel(path + 'Items/Weapons/weapons'),
            ...validateModel(path + 'Items/Weapons/c4_special_ability_weapons'),
            ...validateModel(path + 'Items/Weapons/c4_sa_catalog'),
            ...validateModel(path + 'Items/Weapons/c4_sa_base_weapons'),
            ...validateModel(path + 'Items/Weapons/c4_s_grade'),
            ...validateModel(path + 'Items/Weapons/c4_necropolis_of_sacrifice'),
            ...validateModel(path + 'Items/Weapons/c4_raid_bosses'),
            ...validateModel(path + 'Items/Others/others'),
            ...require('./Events/SevenSigns/Catalog').items,
            ...validateModel(path + 'Items/Others/c4_christmas'),
            ...require('../../data/Items/Others/c4_castle_services.json'),
            ...validateModel(path + 'Items/Others/c4_soul_crystals'),
            ...validateModel(path + 'Items/Others/c4_sa_exchange_materials'),
            ...validateModel(path + 'Items/Others/c4_a_grade'),
            ...validateModel(path + 'Items/Others/c4_sealed_a_grade'),
            ...validateModel(path + 'Items/Others/c4_s_grade'),
            ...validateModel(path + 'Items/Others/c4_swamp_of_screams'),
            ...validateModel(path + 'Items/Others/c4_garden_of_beasts'),
            ...validateModel(path + 'Items/Others/c4_valley_of_saints'),
            ...validateModel(path + 'Items/Others/c4_forest_of_the_dead'),
            ...validateModel(path + 'Items/Others/c4_devils_isle'),
            ...validateModel(path + 'Items/Others/c4_elmore_northeast_coast'),
            ...validateModel(path + 'Items/Others/c4_devastated_castle'),
            ...validateModel(path + 'Items/Others/c4_ketra_orc_outpost'),
            ...validateModel(path + 'Items/Others/c4_varka_silenos_stronghold'),
            ...validateModel(path + 'Items/Others/c4_hot_springs'),
            ...validateModel(path + 'Items/Others/c4_wall_of_argos'),
            ...validateModel(path + 'Items/Others/c4_shrine_of_loyalty'),
            ...validateModel(path + 'Items/Others/c4_forge_of_the_gods'),
            ...validateModel(path + 'Items/Others/c4_fields_of_silence_and_whispers'),
            ...validateModel(path + 'Items/Others/c4_alligator_island'),
            ...validateModel(path + 'Items/Others/c4_heathen_camp'),
            ...validateModel(path + 'Items/Others/c4_imperial_tomb'),
            ...validateModel(path + 'Items/Others/c4_tower_of_insolence'),
            ...validateModel(path + 'Items/Others/c4_blazing_swamp'),
            ...validateModel(path + 'Items/Others/c4_devastated_castle_outskirts'),
            ...validateModel(path + 'Items/Others/c4_antharas_lair'),
            ...validateModel(path + 'Items/Others/c4_devils_isle_elites'),
            ...validateModel(path + 'Items/Others/c4_cemetery'),
            ...validateModel(path + 'Items/Others/c4_forsaken_plains'),
            ...validateModel(path + 'Items/Others/c4_fields_of_massacre'),
            ...validateModel(path + 'Items/Others/c4_ancient_battleground'),
            ...validateModel(path + 'Items/Others/c4_tower_of_insolence_lower_floors'),
            ...validateModel(path + 'Items/Others/c4_skyshadow_meadow'),
            ...validateModel(path + 'Items/Others/c4_beast_farm'),
            ...validateModel(path + 'Items/Others/c4_mobius_monsters'),
            ...validateModel(path + 'Items/Others/c4_remaining_high_level_monsters'),
            ...validateModel(path + 'Items/Others/c4_necropolis_of_sacrifice'),
            ...validateModel(path + 'Items/Others/c4_catacomb_of_the_branded'),
            ...validateModel(path + 'Items/Others/c4_catacomb_of_the_witch'),
            ...validateModel(path + 'Items/Others/c4_necropolis_of_the_disciples'),
            ...validateModel(path + 'Items/Others/c4_necropolis_of_saints'),
            ...validateModel(path + 'Items/Others/c4_necropolis_of_patriots'),
            ...validateModel(path + 'Items/Others/c4_necropolis_of_ascetics'),
            ...validateModel(path + 'Items/Others/c4_necropolis_of_pilgrims'),
            ...validateModel(path + 'Items/Others/c4_necropolis_of_worshipers'),
            ...validateModel(path + 'Items/Others/c4_necropolis_of_martyrs'),
            ...validateModel(path + 'Items/Others/c4_catacomb_of_dark_omen'),
            ...validateModel(path + 'Items/Others/c4_catacomb_of_the_apostate'),
            ...validateModel(path + 'Items/Others/c4_catacomb_of_the_heretics'),
            ...validateModel(path + 'Items/Others/c4_catacomb_of_the_forbidden_path'),
            ...validateModel(path + 'Items/Others/c4_low_level_raid_bosses'),
            ...validateModel(path + 'Items/Others/c4_raid_bosses'),
            ...validateModel(path + 'Items/Others/c4_quest_298_380_items'),
            ...validateModel(path + 'Items/Others/c4_quest_334_items'),
            ...validateModel(path + 'Items/Others/c4_recipe_scrolls'),
            ...validateModel(path + 'Items/Others/c4_group_leader_minions'),
            ...validateModel(path + 'Items/Others/c4_second_profession')
        ];

        DataCache.items.push(...GrandBosses.data.items);
        DataCache.skills = invoke('GameServer/Skills/C4SkillRules').expandSourcedLevels([
            ...validateModel(path + 'Skills/Active/active'),
            ...validateModel(path + 'Skills/Passive/passive'),
            ...validateModel(path + 'Skills/Switch/switch')
        ]);

        invoke('GameServer/Npc/NpcSkills').prepareThreats(DataCache.npcs);
        invoke('GameServer/Items/ItemAcquisitionCatalog').prepare();
        // Last step: spawn definitions borrow these rows instead of cloning
        // them. The arrays stay open (ItemTemplateIndex and tests swap or
        // append whole rows); strict-mode writers into a row now throw.
        DataCache.npcs.forEach(deepFreeze);
        DataCache.npcSpawns.forEach(deepFreeze);
        // The newbie table is read by identity (StarterItemCatalog); a creation
        // writes copies of its rows (starterRows).
        DataCache.newbieItems.forEach(deepFreeze);
        utils.infoSuccess('Datapack', 'cached');
    },

    // The shared frozen row; callers that write take fetchNpcFromSelfId's copy.
    npcRow(selfId, warn = true) {
        const row = ItemTemplateIndex.findStrict(DataCache.npcs, selfId);
        if (!row && warn) utils.infoWarn('Datapack', 'unknown Npc SelfId %d', selfId);
        return row;
    },

    fetchNpcFromSelfId(selfId, callback) {
        const row = DataCache.npcRow(selfId);
        if (row) callback(structuredClone(row));
    },

    fetchNpcRewardsFromSelfId(selfId, callback) {
        const item = structuredClone(ItemTemplateIndex.findStrict(DataCache.npcRewards, selfId));
        item ? callback(item) : utils.infoWarn('Datapack', 'unknown NpcRewards SelfId %d', selfId);
    },

    fetchItemFromSelfId(selfId, callback) {
        const item = structuredClone(ItemTemplateIndex.findStrict(DataCache.items, selfId));
        item ? callback(item) : utils.infoWarn('Datapack', 'unknown Item SelfId %d', selfId);
    },

    fetchSkillFromSelfId(selfId, callback) {
        const item = structuredClone(ItemTemplateIndex.findStrictRequired(DataCache.skills, selfId));
        item ? callback(item) : utils.infoWarn('Datapack', 'unknown Skill SelfId %d', selfId);
    },

    fetchSkillTreeFromClassId(classId, callback) {
        const item = structuredClone(ClassProgression.firstClassRow(DataCache.skillTree, classId, 'strict'));
        item ? callback(item) : utils.infoWarn('Datapack', 'unknown SkillTree ClassId %d', classId);
    }
};

function deepFreeze(value) {
    if (value === null || typeof value !== 'object' || Object.isFrozen(value)) return;
    Object.freeze(value);
    for (const key of Object.keys(value)) deepFreeze(value[key]);
}

function applyNpcAiTypes(npcs, aiTypes) {
    return npcs.map((npc) => {
        const ai = npc.template?.ai ?? aiTypes?.[String(npc.selfId)];
        if (!ai || npc.template?.ai) return npc;
        return {
            ...npc,
            template: { ...npc.template, ai }
        };
    });
}

function loadModel(filepath, validate) {
    const model  = invoke(filepath);
    if (!validate) return model;
    const path   = require('path').dirname(filepath);
    const result = validateSchema(model, invoke(path + '/.schema'));

    if (!result.valid) {
        utils.infoWarn('Cache', 'failed to parse "%s" -> %s', filepath, result.errors[0].stack);
    }
    
    return model;
}

module.exports = DataCache;
