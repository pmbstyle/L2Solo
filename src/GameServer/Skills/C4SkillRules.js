const petSkillRules = require('../../../data/Pets/c4-skills.json').rules;
const DAMAGE = 'damage';
const DAMAGE_EFFECT = 'damageEffect';
const DEATH_LINK = 'deathLink';
const FATAL = 'fatal';
const DRAIN = 'drain';
const HEAL = 'heal';
const HEAL_PERCENT = 'healPercent';
const BALANCE_LIFE = 'balanceLife';
const HEAL_HOT = 'healHot';
const HEAL_STATIC = 'healStatic';
const HOT = 'hot';
const EFFECT = 'effect';
const PASSIVE = 'passive';
const BLOW = 'blow';
const CLEANSE = 'cleanse';
const HEAL_CLEANSE = 'healCleanse';
const MANA_RECHARGE = 'manaRecharge';
const MANA_HEAL = 'manaHeal';
const MANA_HOT = 'manaHot';
const COMBAT_POINT_HEAL = 'combatPointHeal';
const COMBAT_POINT_DAMAGE = 'combatPointDamage';
const CREATE_ITEM = 'createItem';
const GIVE_SP = 'giveSp';
const RESURRECT = 'resurrect';
const RECALL = 'recall';
const SOULSHOT = 'soulshot';
const SPIRITSHOT = 'spiritshot';
const SUMMON = 'summon';
const GET_PLAYER = 'getPlayer';
const SUMMON_PET = 'summonPet';
const FEED_PET = 'feedPet';
const BEAST_FEED = 'beastFeed';
const ENCHANT_WEAPON = 'enchantWeapon';
const ENCHANT_ARMOR = 'enchantArmor';
const COSMETIC_FACE_LIFT = 'cosmeticFaceLift';
const COSMETIC_HAIR_COLOR = 'cosmeticHairColor';
const COSMETIC_HAIR_STYLE = 'cosmeticHairStyle';
const DUMMY = 'dummy';
const NOT_DONE = 'notDone';
const AGGRO_DAMAGE = 'aggroDamage';
const AGGRO_REMOVE = 'aggroRemove';
const AGGRO_REDUCE = 'aggroReduce';
const AGGRO_REDUCE_CHAR = 'aggroReduceChar';
const CANCEL = 'cancel';
const BANE = 'bane';
const CHARGE = 'charge';
const UNLOCK = 'unlock';
const SWEEP = 'sweep';
const SPOIL = 'spoil';
const SEED = 'seed';
const DRAIN_SOUL = 'drainSoul';
const SOW = 'sow';
const HARVEST = 'harvest';
const TAKE_CASTLE = 'takeCastle';
const SIEGE_FLAG = 'siegeFlag';

// Lisvus C4 datapack/data/stats/skills at fdc7e33a: skills with explicit
// nextActionAttack=true and their recovery before the weapon loop starts.
// A zero means an automatic attack with no recovery, not a missing flag.
const NEXT_ACTION_ATTACK_COOL_TIME = Object.freeze({
    1: 167, 3: 720, 5: 167, 9: 280, 16: 720, 17: 217, 29: 296,
    30: 720, 81: 440, 92: 300, 96: 720, 100: 720, 120: 296,
    190: 720, 223: 720, 245: 720, 254: 0, 255: 720, 260: 720,
    261: 133, 263: 720, 279: 0, 280: 0,
    281: Object.freeze([...Array(20).fill(440), ...Array(17).fill(391)]),
    284: 440, 302: 0, 315: 1080, 321: 720, 342: 0, 344: 0,
    345: 0, 346: 0, 348: 0, 352: 0, 353: 0, 362: 0, 2097: 0,
    4068: 0, 4079: 0, 4137: 0, 4230: 0, 4260: 0, 4261: 0,
    4708: 0, 4709: 0, 4710: 0, 4712: 0
});

const SONG_DANCE = Object.freeze({ isDance: true, nextDanceCost: 30 });
const DUAL_SWORD_DANCE = Object.freeze({
    ...SONG_DANCE,
    requires: { weaponsAllowed: 512, itemKind: 'Dual Sword' }
});

// Lisvus stack families used by the local effect rules. Keeping the source family
// separate from the local effect key preserves source stack families without
// collapsing unrelated multi-stat buffs such as Prophecies and Chant of Victory.
const STACK_FAMILY_BY_SKILL_ID = Object.freeze({
    76: 'possession', 83: 'possession', 109: 'possession',
    282: 'possession', 292: 'possession', 298: 'possession',
    77: 'pAtk', 91: 'pDef',
    72: 'MagicDefUp', 123: 'MagicDefUp', 1006: 'MagicDefUp', 1008: 'MagicDefUp',
    1036: 'MagicDefUp', 1139: 'MagicDefUp', 4349: 'MagicDefUp', 4396: 'MagicDefUp', 4627: 'MagicDefUp',
    1311: 'MaxHPUp', 4324: 'MaxHPUp', 4347: 'MaxHPUp', 4394: 'MaxHPUp',
    1104: 'pAtkSpdDown', 1206: 'pAtkSpdDown', 4055: 'pAtkSpdDown', 4070: 'pAtkSpdDown',
    1339: 'multiple_debuff', 1340: 'multiple_debuff', 1341: 'multiple_debuff',
    1342: 'multiple_debuff', 1343: 'multiple_debuff',
    1346: 'CoV', 1347: 'CoV', 1348: 'CoV', 1349: 'CoV',
    81: 'Stun',
    86: 'DmgShield', 1232: 'DmgShield', 1238: 'DmgShield', 1284: 'DmgShield', 2077: 'DmgShield',
    4163: 'DmgShield', 4176: 'DmgShield', 4214: 'DmgShield', 4378: 'DmgShield',
    4028: 'pAtk', 4030: 'pAtk', 4029: 'pDef', 4031: 'pDef', 4211: 'pAtk', 4212: 'pDef',
    230: 'SpeedUp',
    1002: 'mAtkSpeedUp', 1003: 'pAtk', 1004: 'mAtkSpeedUp', 1005: 'pDef',
    1007: 'pAtk', 1009: 'pDef', 1010: 'pDef', 1040: 'pDef', 1059: 'mAtk',
    1068: 'pAtk', 1085: 'mAtkSpeedUp', 1086: 'pAtkSpeedUp', 1140: 'pDef',
    1141: 'pAtkSpeedUp', 1144: 'SpeedUp', 1145: 'mAtk', 1146: 'pAtk',
    1204: 'SpeedUp', 1229: 'life_force_orc', 1251: 'pAtkSpeedUp', 1256: 'life_force_orc', 4097: 'life_force_orc',
    1282: 'SpeedUp', 1359: 'SpeedUp',
    1358: 'pDef', 1360: 'pDef', 1361: 'SpeedUp', 1365: 'mAtk',
    1355: 'CoV', 1356: 'CoV', 1357: 'CoV', 1363: 'CoV',
    2011: 'SpeedUp', 2012: 'pAtkSpeedUp',
    2001: 'hp_recover', 2002: 'hp_recover', 2031: 'hp_recover', 2032: 'hp_recover',
    2033: 'SpeedUp', 2034: 'SpeedUp', 2035: 'pAtkSpeedUp', 2037: 'hp_recover', 2053: 'mAtkSpeedUp',
    2054: 'pAtkSpeedUp', 2056: 'mAtk', 2057: 'pAtk', 2058: 'SpeedUp', 2059: 'pDef',
    2169: 'mAtkSpeedUp', 4074: 'pAtkSpeedUp', 4173: 'pAtk', 4174: 'pDef',
    4175: 'pAtkSpeedUp', 4213: 'pAtkSpeedUp', 4317: 'pAtk', 4322: 'SpeedUp',
    4327: 'pAtkSpeedUp', 4329: 'mAtkSpeedUp', 4331: 'mAtk', 4342: 'SpeedUp',
    4355: 'mAtkSpeedUp', 4356: 'mAtk', 4357: 'pAtkSpeedUp', 4391: 'SpeedUp',
    4400: 'mAtkSpeedUp', 4401: 'mAtk', 4402: 'pAtkSpeedUp', 4644: 'pAtkSpeedUp',
    // Lisvus stackType (datapack stats/skills) shared by prophet, chant, Paagrio
    // and scroll buffs. C4 CancelLesserEffect: one slot per type, the higher
    // stackOrder wins and an equal one replaces.
    1240: 'accuracyUp', 1249: 'accuracyUp', 1309: 'accuracyUp', 2010: 'accuracyUp', 2050: 'accuracyUp',
    1242: 'cAtk', 1253: 'cAtk', 1364: 'cAtk', 2051: 'cAtk',
    1077: 'rCrit', 1308: 'rCrit', 2052: 'rCrit',
    1087: 'rEvas', 1252: 'rEvas', 1260: 'rEvas', 2055: 'rEvas',
    1268: 'vampRage', 1310: 'vampRage',
    1062: 'berserk', 1261: 'berserk', 4099: 'berserk',
    1243: 'shieldProbUp', 1250: 'shieldProbUp',
    303: 'max_mp_up', 1048: 'max_mp_up',
    1354: 'resist_debuff_dispel', 1362: 'resist_debuff_dispel',
    139: 'OrcBuff', 176: 'OrcBuff',
    1073: 'max_breath_up', 2076: 'max_breath_up',
    2231: 'valakas_item', 2232: 'valakas_item',
    4111: 'turn_stone'
});

const STACK_ORDER_BY_SKILL_ID = Object.freeze({
    81: 1,
    361: 2,
    362: 2,
    1339: 1, 1340: 1, 1341: 1, 1342: 1, 1343: 1,
    1346: 1, 1347: 1, 1348: 1, 1349: 2,
    4055: 3, 4070: 3,
    4097: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
    4111: 30,
    4176: 99, 4211: 99, 4212: 99, 4214: 99,
    1358: 10,
    1359: 99,
    1360: 10,
    1361: 99,
    1355: 1,
    1356: 1,
    1357: 1,
    1363: 2,
    2001: 2,
    2002: 1.5,
    2031: 1,
    2032: 2,
    2037: 3,
    2056: 2,
    2077: 20,
    4173: 99,
    4174: 99,
    4175: 99,
    4213: 99,
    // Lisvus stackOrder of the stack types above, per skill level where it rises.
    1240: [2, 3, 4], 1249: [2, 3, 4], 1309: [2, 3, 4], 2010: 2, 2050: 5,
    1242: [1.3, 1.4, 1.5], 1253: [1.3, 1.4, 1.5], 1364: 1.5, 2051: 2,
    1077: [0.2, 0.25, 0.3], 1308: [0.2, 0.25, 0.3], 2052: 0.3,
    1087: [2, 3, 4], 1252: [2, 3, 4], 1260: [2, 3, 4], 2055: 8,
    1268: [6, 7, 8, 9], 1310: [6, 7, 8, 9],
    1062: [1, 2], 1261: [1, 2], 4099: [1, 2],
    1243: [1.3, 1.4, 1.5, 1.6, 1.7, 1.8], 1250: [1.3, 1.4, 1.5],
    303: [1.1, 1.15, 1.2, 1.25], 1048: [1.1, 1.15, 1.2, 1.25, 1.3, 1.35],
    1354: 1, 1362: 1,
    139: 1, 176: 1,
    1073: [5, 7], 2076: 5,
    2231: 1, 2232: 1
});

const CONTROL_STACK_FAMILY_BY_EFFECT = Object.freeze({
    stun: 'Stun',
    root: 'Root',
    silence: 'silence',
    paralyze: 'paralyze'
});

// Curse of Shade and its aura share one debuff slot in Lisvus C4.
const curseOfShade = {
    skillType: AGGRO_DAMAGE, trait: 'debuff', target: 'enemy', effect: 'curse_of_shade', effectType: 'debuff',
    baseLandRate: 100, stackFamily: 'CurseShade', stackOrder: 100,
    statsByLevel: { pDefMul: [0.94, 0.92, 0.90], mDefMul: [0.95, 0.92, 0.90] }
};

const RULES = {
    // Lisvus effect time is one period; lifetime is count * time. NPC support
    // skills also need their periodic payload/stat bonuses, not name inference.
    4028: {skillType: EFFECT,trait: 'buff',effect: 'enhance_p_atk',effectType: 'buff',target: 'self',isMagic: false,ssBoost: 0,baseLandRate: 100,durationMs: 1200000,mpConsumeByLevel: [10,18,33],hitTime: 1800,reuseTime: 8000,stackFamily: 'pAtk',stackOrderByLevel: [1.08,1.12,1.15],statsByLevel: {pAtkMul: [1.08,1.12,1.15]}},
    4029: {skillType: EFFECT,trait: 'buff',effect: 'enhance_p_def',effectType: 'buff',target: 'self',isMagic: false,ssBoost: 0,baseLandRate: 100,durationMs: 1200000,mpConsumeByLevel: [10,18,33],hitTime: 1800,reuseTime: 8000,stackFamily: 'pDef',stackOrderByLevel: [1.08,1.12,1.15],statsByLevel: {pDefMul: [1.08,1.12,1.15]}},
    4030: {skillType: EFFECT,trait: 'buff',effect: 'enhance_p_atk',effectType: 'buff',target: 'self',isMagic: true,ssBoost: 0,baseLandRate: 100,durationMs: 1200000,mpConsumeByLevel: [10,18,33],hitTime: 2500,reuseTime: 8000,castRange: 400,effectRange: 900,stackFamily: 'pAtk',stackOrderByLevel: [1.08,1.12,1.15],statsByLevel: {pAtkMul: [1.08,1.12,1.15]}},
    4031: {skillType: EFFECT,trait: 'buff',effect: 'enhance_p_def',effectType: 'buff',target: 'self',isMagic: true,ssBoost: 0,baseLandRate: 100,durationMs: 1200000,mpConsumeByLevel: [10,18,33],hitTime: 2500,reuseTime: 8000,castRange: 400,effectRange: 900,stackFamily: 'pDef',stackOrderByLevel: [1.08,1.12,1.15],statsByLevel: {pDefMul: [1.08,1.12,1.15]}},
    4176: {skillType: EFFECT,trait: 'buff',effect: 'boss_reflect_damage',effectType: 'buff',target: 'self',isMagic: false,ssBoost: 0,baseLandRate: 100,durationMs: 60000,mpConsumeByLevel: [8,11,15,20,25,30,34,36,38,38,39,40],magicLevelByLevel: [14,24,34,44,54,64,74,79,84,89,94,99],levelDepend: 1,hitTime: 1500,castRange: 700,effectRange: 1200,stackFamily: 'DmgShield',stackOrder: 99,stats: {reflectDam: 20}},
    4182: {skillType: EFFECT,trait: 'poison',effect: 'poison',effectType: 'debuff',target: 'enemy',isMagic: true,ssBoost: 0,durationMs: 30000,sourceTarget: 'aura',radius: 200,baseLandRateByLevel: [2,3,4,5,6,7,8,8,9,9,10,10],mpConsumeByLevel: [17,29,39,53,67,83,97,103,108,112,115,116],magicLevelByLevel: [14,24,34,44,54,64,74,79,84,89,94,99],levelDepend: 1,hitTime: 3300,dot: {count: 10,intervalMs: 3000,damageByLevel: [12,18,24,31,38,44,48,48,49,49,48,48]}},
    4188: {skillType: EFFECT,trait: 'bleed',effect: 'bleed',effectType: 'debuff',target: 'enemy',isMagic: false,ssBoost: 0,durationMs: 20000,sourceTarget: 'aura',radius: 200,baseLandRateByLevel: [2,3,4,5,6,7,8,8,9,9,10,10],mpConsumeByLevel: [17,29,39,53,67,83,97,103,108,112,115,116],magicLevelByLevel: [14,24,34,44,54,64,74,79,84,89,94,99],levelDepend: 1,hitTime: 3300,dot: {count: 10,intervalMs: 2000,damageByLevel: [9,13,17,22,27,31,34,34,35,35,34,34]}},
    4198: {skillType: EFFECT,trait: 'poison',effect: 'poison',effectType: 'debuff',target: 'enemy',isMagic: false,ssBoost: 0,durationMs: 30000,baseLandRateByLevel: [2,3,4,5,6,7,8,8,9,9,10,10],mpConsumeByLevel: [17,29,39,53,67,83,97,103,108,112,115,116],magicLevelByLevel: [14,24,34,44,54,64,74,79,84,89,94,99],levelDepend: 1,hitTime: 2500,castRange: 750,effectRange: 1250,dot: {count: 10,intervalMs: 3000,damageByLevel: [12,18,24,31,38,44,48,48,49,49,48,48]}},
    4204: {skillType: EFFECT,trait: 'bleed',effect: 'bleed',effectType: 'debuff',target: 'enemy',isMagic: false,ssBoost: 0,durationMs: 20000,baseLandRateByLevel: [2,3,4,5,6,7,8,8,9,9,10,10],mpConsumeByLevel: [17,29,39,53,67,83,97,103,108,112,115,116],magicLevelByLevel: [14,24,34,44,54,64,74,79,84,89,94,99],levelDepend: 1,hitTime: 2500,castRange: 750,effectRange: 1250,dot: {count: 10,intervalMs: 2000,damageByLevel: [9,13,17,22,27,31,34,34,35,35,34,34]}},
    4210: {skillType: HOT,trait: 'heal',effect: 'life_chant',effectType: 'buff',target: 'self',isMagic: false,ssBoost: 0,baseLandRate: 100,durationMs: 15000,sourceTarget: 'clan',mpConsumeByLevel: [43,69,99,134,173,207,239,250,258,262,262,263],magicLevelByLevel: [14,24,34,44,54,64,74,79,84,89,94,99],levelDepend: 1,hitTime: 2000,stackFamily: 'life_force_others',stackOrderByLevel: [11,12,13,14,15,16,17,17,18,18,19,19],hot: {count: 15,intervalMs: 1000,healByLevel: [127,217,345,508,697,860,942,965,974,968,951,940]}},
    4211: {skillType: EFFECT,trait: 'buff',effect: 'boss_might',effectType: 'buff',target: 'self',isMagic: false,ssBoost: 0,baseLandRate: 100,durationMs: 60000,sourceTarget: 'clan',mpConsumeByLevel: [6,10,13,18,23,28,33,35,36,38,39,39],magicLevelByLevel: [14,24,34,44,54,64,74,79,84,89,94,99],levelDepend: 1,hitTime: 1500,stackFamily: 'pAtk',stackOrder: 99,stats: {pAtkMul: 1.5}},
    4212: {skillType: EFFECT,trait: 'buff',effect: 'boss_shield',effectType: 'buff',target: 'self',isMagic: false,ssBoost: 0,baseLandRate: 100,durationMs: 60000,sourceTarget: 'clan',mpConsumeByLevel: [6,10,13,18,23,28,33,35,36,38,39,39],magicLevelByLevel: [14,24,34,44,54,64,74,79,84,89,94,99],levelDepend: 1,hitTime: 1500,stackFamily: 'pDef',stackOrder: 99,stats: {pDefMul: 1.5}},
    4213: {skillType: EFFECT,trait: 'buff',effect: 'boss_haste',effectType: 'buff',target: 'self',isMagic: false,ssBoost: 0,baseLandRate: 100,durationMs: 60000,sourceTarget: 'clan',mpConsumeByLevel: [6,10,13,18,23,28,33,35,36,38,39,39],magicLevelByLevel: [14,24,34,44,54,64,74,79,84,89,94,99],levelDepend: 1,hitTime: 1500,stackFamily: 'pAtkSpeedUp',stackOrder: 99,stats: {pAtkSpdMul: 1.5}},
    4214: {skillType: EFFECT,trait: 'buff',effect: 'boss_reflect_damage',effectType: 'buff',target: 'self',isMagic: false,ssBoost: 0,baseLandRate: 100,durationMs: 60000,sourceTarget: 'clan',mpConsumeByLevel: [6,10,13,18,23,28,33,35,36,38,39,39],magicLevelByLevel: [14,24,34,44,54,64,74,79,84,89,94,99],levelDepend: 1,hitTime: 1500,stackFamily: 'DmgShield',stackOrder: 99,stats: {reflectDam: 20}},
    4784: {skillType: HOT,trait: 'heal',effect: 'boss_chant_of_life',effectType: 'buff',target: 'self',isMagic: true,ssBoost: 0,baseLandRate: 100,durationMs: 15000,sourceTarget: 'clan',mpConsumeByLevel: [43,69,99,134,173,207,239,250,258,262,262,263],magicLevelByLevel: [14,24,34,44,54,64,75,79,84,89,94,99],hitTime: 2000,stackFamily: 'life_force_others',stackOrderByLevel: [11,12,13,14,15,16,17,17,18,18,19,19],hot: {count: 15,intervalMs: 1000,healByLevel: [118,202,322,473,667,833,919,958,974,968,951,940]}},
    4785: {skillType: HOT,trait: 'heal',effect: 'boss_chant_of_life',effectType: 'buff',target: 'self',isMagic: true,ssBoost: 0,baseLandRate: 100,durationMs: 15000,sourceTarget: 'clan',mpConsumeByLevel: [43,69,99,134,173,207,239,250,258,262,262,263],magicLevelByLevel: [14,24,34,44,54,64,75,79,84,89,94,99],hitTime: 2000,stackFamily: 'life_force_others',stackOrderByLevel: [11,12,13,14,15,16,17,17,18,18,19,19],hot: {count: 15,intervalMs: 1000,healByLevel: [99,171,272,400,563,703,776,809,826,833,832,827]}},
    4786: {skillType: HOT,trait: 'heal',effect: 'boss_chant_of_life',effectType: 'buff',target: 'self',isMagic: true,ssBoost: 0,baseLandRate: 100,durationMs: 15000,sourceTarget: 'clan',mpConsumeByLevel: [43,69,99,134,173,207,239,250,258,262,262,263],magicLevelByLevel: [14,24,34,44,54,64,75,79,84,89,94,99],hitTime: 2000,stackFamily: 'life_force_others',stackOrderByLevel: [11,12,13,14,15,16,17,17,18,18,19,19],hot: {count: 15,intervalMs: 1000,healByLevel: [53,91,145,214,301,375,414,431,439,444,443,440]}},
    4788: {skillType: HOT,trait: 'heal',effect: 'boss_chant_of_life',effectType: 'buff',target: 'self',isMagic: true,ssBoost: 0,baseLandRate: 100,durationMs: 15000,sourceTarget: 'clan',mpConsumeByLevel: [43,69,99,134,173,207,239,250,258,262,262,263],magicLevelByLevel: [14,24,34,44,54,64,75,79,84,89,94,99],hitTime: 2000,stackFamily: 'life_force_others',stackOrderByLevel: [11,12,13,14,15,16,17,17,18,18,19,19],hot: {count: 15,intervalMs: 1000,healByLevel: [47,80,127,187,263,329,363,379,387,390,389,388]}},
    // Offensive NPC skills previously misclassified as self buffs by name inference.
    // Source: L2J Lisvus datapack/data/stats/skills, matched by skill ID.
    4034: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'water', isMagic: true, ssBoost: 1, effect: 'slow', effectType: 'debuff', effectTrait: 'slow', baseLandRate: 60, durationMs: 120000, powerByLevel: [11, 16, 23, 31, 41, 51, 61, 66, 70, 73, 76, 78], mpConsumeByLevel: [13, 20, 27, 35, 45, 55, 65, 69, 73, 75, 77, 78], magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], levelDepend: 1, hitTime: 3100, reuseTime: 8000, castRange: 600, effectRange: 1100, stats: {runSpdMul: 0.7}, stackFamily: 'RunSpeedDown', stackOrder: 0.7},
    4033: {skillType: DAMAGE, target: 'enemy', trait: 'magic', isMagic: true, ssBoost: 1, effect: null, effectType: null, powerByLevel: [18, 26, 38, 52, 68, 85, 102, 110, 116, 122, 126, 129], mpConsumeByLevel: [18, 29, 40, 53, 68, 83, 98, 104, 109, 113, 115, 117], magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], levelDepend: 1, hitTime: 4000, reuseTime: 8000, sourceTarget: 'aura', radius: 200},
    4153: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'magic', isMagic: true, ssBoost: 1, effect: 'slow', effectType: 'debuff', effectTrait: 'slow', baseLandRate: 90, durationMs: 120000, powerByLevel: [11, 16, 23, 31, 41, 51, 61, 66, 70, 73, 76, 78], mpConsumeByLevel: [13, 20, 27, 35, 45, 55, 65, 69, 73, 75, 77, 78], magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], levelDepend: 1, hitTime: 3100, reuseTime: 3000, castRange: 600, effectRange: 1100, stats: {runSpdMul: 0.7}, stackFamily: 'RunSpeedDown', stackOrder: 0.7},
    4249: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'water', isMagic: false, ssBoost: 1, effect: 'slow', effectType: 'debuff', effectTrait: 'slow', baseLandRate: 60, durationMs: 120000, powerByLevel: [4, 5, 8, 11, 15, 19, 24, 24, 24, 24, 24, 24], mpConsumeByLevel: [13, 20, 27, 35, 45, 55, 65, 69, 73, 75, 77, 78], magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], levelDepend: 1, hitTime: 1500, castRange: 1000, effectRange: 1500, stats: {runSpdMul: 0.7}, stackFamily: 'RunSpeedDown', stackOrder: 0.7},
    4746: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [26, 68, 188, 491, 1268, 2479, 3834, 4519, 5242, 6037, 6889, 7675], mpConsumeByLevel: [18, 25, 35, 47, 59, 72, 83, 88, 91, 93, 95, 96], hitTime: 830, castRange: 40, effectRange: 200, stackFamily: 'Stun', stackOrder: 1},
    4180: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [61, 163, 447, 1169, 2942, 5686, 8732, 10131, 11622, 13182, 14784, 16398], mpConsumeByLevel: [18, 25, 35, 47, 59, 72, 83, 88, 91, 93, 95, 96], magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], levelDepend: 1, hitTime: 830, castRange: 40, effectRange: 200, stackFamily: 'Stun', stackOrder: 1},
    4728: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [23, 60, 165, 429, 1109, 2172, 3362, 3971, 4614, 5313, 6047, 6756], mpConsumeByLevel: [18, 25, 35, 47, 59, 72, 83, 88, 91, 93, 95, 96], hitTime: 830, castRange: 40, effectRange: 200, stackFamily: 'Stun', stackOrder: 1},
    4745: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [48, 128, 352, 920, 2377, 4645, 7195, 8490, 9855, 11350, 12936, 14430], mpConsumeByLevel: [18, 25, 35, 47, 59, 72, 83, 88, 91, 93, 95, 96], hitTime: 830, castRange: 40, effectRange: 200, stackFamily: 'Stun', stackOrder: 1},
    4724: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [56, 151, 417, 1089, 2816, 5504, 8522, 10060, 11622, 13182, 14784, 16398], mpConsumeByLevel: [18, 25, 35, 47, 59, 72, 83, 88, 91, 93, 95, 96], hitTime: 830, castRange: 40, effectRange: 200, stackFamily: 'Stun', stackOrder: 1},
    4726: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [26, 68, 188, 491, 1268, 2479, 3834, 4519, 5242, 6037, 6889, 7675], mpConsumeByLevel: [18, 25, 35, 47, 59, 72, 83, 88, 91, 93, 95, 96], hitTime: 830, castRange: 40, effectRange: 200, stackFamily: 'Stun', stackOrder: 1},
    4196: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'water', isMagic: false, ssBoost: 1, effect: 'slow', effectType: 'debuff', effectTrait: 'slow', baseLandRate: 60, durationMs: 120000, powerByLevel: [13, 19, 26, 35, 45, 56, 65, 69, 73, 75, 77, 79], mpConsumeByLevel: [12, 19, 26, 35, 45, 55, 65, 69, 72, 75, 77, 78], magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], levelDepend: 1, hitTime: 2300, castRange: 750, effectRange: 1250, stats: {runSpdMul: 0.7}, stackFamily: 'RunSpeedDown', stackOrder: 0.7},
    4169: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [61, 163, 447, 1169, 2942, 5686, 8732, 10131, 11622, 13182, 14784, 16398], mpConsumeByLevel: [18, 25, 35, 47, 59, 72, 83, 88, 91, 93, 95, 96], magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], levelDepend: 1, hitTime: 830, castRange: 40, effectRange: 200, stackFamily: 'Stun', stackOrder: 1},
    4725: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [48, 128, 352, 920, 2377, 4645, 7195, 8490, 9855, 11350, 12936, 14430], mpConsumeByLevel: [18, 25, 35, 47, 59, 72, 83, 88, 91, 93, 95, 96], hitTime: 830, castRange: 40, effectRange: 200, stackFamily: 'Stun', stackOrder: 1},
    4744: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [56, 151, 417, 1089, 2816, 5504, 8522, 10060, 11622, 13182, 14784, 16398], mpConsumeByLevel: [18, 25, 35, 47, 59, 72, 83, 88, 91, 93, 95, 96], hitTime: 830, castRange: 40, effectRange: 200, stackFamily: 'Stun', stackOrder: 1},
    4727: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [24, 64, 176, 461, 1189, 2326, 3598, 4245, 4928, 5682, 6461, 7215], mpConsumeByLevel: [18, 25, 35, 47, 59, 72, 83, 88, 91, 93, 95, 96], hitTime: 830, castRange: 40, effectRange: 200, stackFamily: 'Stun', stackOrder: 1},
    4760: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [138, 372, 1029, 2687, 6943, 13568, 21015, 24795, 28785, 33149, 37783, 42148], mpConsumeByLevel: [36, 50, 69, 93, 118, 143, 166, 175, 182, 186, 189, 192], hitTime: 4500, castRange: 900, effectRange: 1400, stackFamily: 'Stun', stackOrder: 1},
    4761: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [74, 198, 548, 1434, 3704, 7241, 11196, 13197, 15309, 17634, 20122, 22415], mpConsumeByLevel: [36, 50, 69, 93, 118, 143, 166, 175, 182, 186, 189, 192], hitTime: 4500, castRange: 900, effectRange: 1400, stackFamily: 'Stun', stackOrder: 1},
    4199: {skillType: EFFECT, target: 'enemy', trait: 'debuff', isMagic: false, ssBoost: 1, effect: 'decrease_p_atk', effectType: 'debuff', effectTrait: 'debuff', baseLandRate: 90, durationMs: 90000, power: 90, mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], levelDepend: 1, hitTime: 2500, castRange: 750, effectRange: 1250, statsByLevel: {pAtkMul: [0.83, 0.8, 0.8, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77]}, stackFamily: 'pAtkDown', stackOrderByLevel: [0.83, 0.8, 0.8, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77]},
    4208: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'stun', effectType: 'debuff', effectTrait: 'shock', baseLandRate: 80, durationMs: 9000, powerByLevel: [176, 475, 1304, 3414, 8592, 16607, 25504, 29589, 33944, 38501, 43180, 47895], mpConsumeByLevel: [36, 50, 69, 93, 118, 143, 166, 175, 182, 186, 189, 192], magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], levelDepend: 1, hitTime: 4500, castRange: 900, effectRange: 1400, stackFamily: 'Stun', stackOrder: 1},
    4206: {skillType: EFFECT, target: 'enemy', trait: 'debuff', isMagic: false, ssBoost: 1, effect: 'decrease_max_mp', effectType: 'debuff', effectTrait: 'debuff', baseLandRate: 90, durationMs: 30000, mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], levelDepend: 1, hitTime: 2500, castRange: 750, effectRange: 1250, statsByLevel: {maxMpAdd: [-2, -2, -2, -2, -2, -4, -5, -7, -8, -10, -12, -12]}},
    // C4 grand-boss script casts and permanent vulnerabilities (Lisvus fdc7e33a).
    4020: { skillType: HEAL, target: 'friendly', trait: 'heal', isMagic: true, power: 10845, hitTime: 3000, castRange: 600, effectRange: 1100, aggroPoints: 100 },
    4024: { skillType: HEAL, target: 'friendly', trait: 'heal', isMagic: true, power: 10845, hitTime: 3000, castRange: 600, effectRange: 1100, aggroPoints: 100 },
    4021: { skillType: PASSIVE, target: 'self', trait: 'passive', stats: { fireVuln: 1.5, bowWpnVuln: 0.2 } },
    4062: { skillType: PASSIVE, target: 'self', trait: 'passive', stats: { fireVuln: 2, bowWpnVuln: 0.2 } },
    4516: { skillType: HEAL, target: 'friendly', trait: 'heal', isMagic: true, power: 5600, hitTime: 2000, reuseTime: 8000, castRange: 600, effectRange: 1100, magicLevel: 99, aggroPoints: 100 },
    4017: {skillType: DAMAGE, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: null, effectType: null, power: 271, hitTime: 1300, coolTime: 500, sourceTarget: 'aura', radius: 250},
    4018: {skillType: DAMAGE_EFFECT, target: 'enemy', trait: 'physical', isMagic: false, ssBoost: 1, effect: 'slow', effectType: 'debuff', effectTrait: 'slow', baseLandRate: 70, durationMs: 120000, power: 542, levelDepend: 3, hitTime: 2200, coolTime: 500, castRange: 500, effectRange: 1000, stats: {runSpdMul: 0.5}, stackFamily: 'RunSpeedDown', stackOrder: 0.5},
    // Lisvus NPC debuffs: explicit semantics prevent fallback self buffs.
    4019: { skillType: EFFECT, trait: 'slow', effect: 'slow', effectType: 'debuff', target: 'enemy', isMagic: false, baseLandRate: 40, levelDepend: 3, durationMs: 120000, hitTime: 1700, coolTime: 500, castRange: 800, effectRange: 1300, sourceTarget: 'area', radius: 205, stackFamily: 'RunSpeedDown', stackOrder: 0.5, stats: { runSpdMul: 0.5 } },
    4037: { skillType: EFFECT, trait: 'debuff', effect: 'weaken_p_atk', effectType: 'debuff', target: 'enemy', isMagic: true, baseLandRate: 70, levelDepend: 1, durationMs: 15000, magicLevelByLevel: [30, 70], mpConsumeByLevel: [27, 65], hitTime: 1500, reuseTime: 8000, castRange: 600, effectRange: 1100, stackFamily: 'pAtkDown', stackOrderByLevel: [0.8, 0.77], statsByLevel: { pAtkMul: [0.8, 0.77] } },
    4038: { skillType: EFFECT, trait: 'debuff', effect: 'decrease_atk_spd', effectType: 'debuff', target: 'enemy', isMagic: true, baseLandRate: 80, levelDepend: 1, durationMs: 15000, magicLevelByLevel: [10, 20, 30, 50, 70], mpConsumeByLevel: [13, 20, 27, 45, 65], hitTime: 1500, reuseTime: 8000, castRange: 600, effectRange: 1100, stackFamily: 'pAtkSpdDown', stackOrderByLevel: [1, 2, 2, 3, 3], statsByLevel: { pAtkSpdMul: [0.83, 0.8, 0.8, 0.77, 0.77] } },
    4183: { skillType: EFFECT, trait: 'debuff', effect: 'weaken_p_atk', effectType: 'debuff', target: 'enemy', isMagic: false, baseLandRate: 90, levelDepend: 1, durationMs: 15000, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], hitTime: 3300, sourceTarget: 'aura', radius: 200, stackFamily: 'pAtkDown', stackOrderByLevel: [0.83, 0.8, 0.8, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77], statsByLevel: { pAtkMul: [0.83, 0.8, 0.8, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77] } },
    4184: { skillType: EFFECT, trait: 'debuff', effect: 'decrease_atk_spd', effectType: 'debuff', target: 'enemy', isMagic: false, baseLandRate: 90, levelDepend: 1, durationMs: 15000, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], hitTime: 3300, sourceTarget: 'aura', radius: 200, stackFamily: 'pAtkSpdDown', stackOrderByLevel: [1, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 3], statsByLevel: { pAtkSpdMul: [0.83, 0.8, 0.8, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77] } },
    4187: { skillType: EFFECT, trait: 'slow', effect: 'slow', effectType: 'debuff', target: 'enemy', isMagic: false, baseLandRate: 50, levelDepend: 1, durationMs: 120000, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], hitTime: 3300, sourceTarget: 'aura', radius: 200, stackFamily: 'RunSpeedDown', stackOrderByLevel: [0.85, 0.7, 0.7, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5], statsByLevel: { runSpdMul: [0.85, 0.7, 0.7, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5] } },
    4189: { skillType: EFFECT, trait: 'paralyze', effect: 'paralyze', effectType: 'debuff', target: 'enemy', isMagic: false, baseLandRate: 30, levelDepend: 1, durationMs: 120000, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], hitTime: 3300, sourceTarget: 'aura', radius: 200 },
    4190: { skillType: EFFECT, trait: 'debuff', effect: 'decrease_max_mp', effectType: 'debuff', target: 'enemy', isMagic: false, baseLandRate: 90, levelDepend: 1, durationMs: 30000, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], hitTime: 3300, sourceTarget: 'aura', radius: 200, statsByLevel: { maxMpAdd: [-2, -2, -2, -2, -2, -4, -5, -7, -8, -10, -12, -12] } },
    4200: { skillType: EFFECT, trait: 'debuff', effect: 'decrease_atk_spd', effectType: 'debuff', target: 'enemy', isMagic: false, baseLandRate: 90, levelDepend: 1, durationMs: 15000, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], hitTime: 2500, castRange: 750, effectRange: 1250, stackFamily: 'pAtkSpdDown', stackOrderByLevel: [1, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 3], statsByLevel: { pAtkSpdMul: [0.83, 0.8, 0.8, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77] } },
    4203: { skillType: EFFECT, trait: 'slow', effect: 'slow', effectType: 'debuff', target: 'enemy', isMagic: false, baseLandRate: 50, levelDepend: 1, durationMs: 120000, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], hitTime: 2500, castRange: 750, effectRange: 1250, stackFamily: 'RunSpeedDown', stackOrderByLevel: [0.85, 0.7, 0.7, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5], statsByLevel: { runSpdMul: [0.85, 0.7, 0.7, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5] } },
    4205: { skillType: EFFECT, trait: 'paralyze', effect: 'paralyze', effectType: 'debuff', target: 'enemy', isMagic: false, baseLandRate: 30, levelDepend: 1, durationMs: 120000, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], hitTime: 2500, castRange: 750, effectRange: 1250 },
    4705: { ...curseOfShade, effectRange: 900 },
    4706: { ...curseOfShade, sourceTarget: 'aura', radius: 200 },
    4707: { skillType: HEAL, trait: 'heal', target: 'friendly', effectRange: 1100,
        aggroPointsByLevel: [541, 611, 659, 666, 669, 673, 676, 679, 681, 684, 687, 689, 692] },
    4713: { skillType: HEAL, trait: 'heal', target: 'self', isMagic: true, ssBoost: 1, castRange: -1 },
    4717: { skillType: HEAL, trait: 'heal', target: 'owner', isMagic: true, ssBoost: 1, castRange: 600 },
    4718: { skillType: HEAL, trait: 'heal', target: 'owner', isMagic: true, ssBoost: 1, castRange: 600 },
    // Native C4 raid-boss guards. These are applied by RaidCurse at the
    // combat boundary, but keeping the sourced skill semantics here preserves
    // the canonical skill ids for packets/effect tooling.
    4215: { skillType: EFFECT, trait: 'silence', effect: 'silence', effectType: 'debuff', target: 'enemy', baseLandRate: 100, dispellable: false, stats: { physicalMute: true, magicMute: true } },
    4515: { skillType: EFFECT, trait: 'paralyze', effect: 'paralyze', effectType: 'debuff', target: 'enemy', baseLandRate: 100, dispellable: false },
    1001: {
        skillType: EFFECT,
        trait: 'buff',
        effect: 'soul_cry',
        effectType: 'buff',
        target: 'self',
        baseLandRate: 100,
        operateType: 'toggle',
        mpInitialConsumeByLevel: [2, 3, 5, 6, 7, 9, 11, 11, 13, 14],
        toggleMpConsumeByLevel: [3, 6, 9, 12, 15, 18, 21, 24, 27, 30],
        toggleIntervalMs: 3000,
        statsByLevel: { pAtkAdd: [4.5, 14, 33.5, 66.5, 90.5, 141.5, 208.5, 247.0, 310.0, 375.5] }
    },
    1: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, overHit: true, requires: { weaponsAllowed: 512, itemKind: 'Dual Sword' } },
    2: { skillType: EFFECT, trait: 'confusion', effect: 'confusion', effectType: 'debuff', target: 'enemy', baseLandRate: 80, mobOnly: true, castRange: 600, effectRange: 1100 },
    3: { skillType: DAMAGE, trait: 'sword', ssBoost: 1, overHit: true, requires: { weaponsAllowed: 2060 } },
    4: { skillType: EFFECT, trait: 'buff', effect: 'dash', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [204, 438], statsByLevel: { runSpdAdd: [40, 66] } },
    5: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, requires: { weaponsAllowed: 512, itemKind: 'Dual Sword', charges: 2, condition: 128, conditionValue: 2 } },
    6: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, requires: { weaponsAllowed: 524, charges: 1, condition: 128, conditionValue: 1 } },
    7: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'area', radius: 205, ssBoost: 1, requires: { weaponsAllowed: 524, charges: 1, condition: 128, conditionValue: 1 } },
    8: { skillType: CHARGE, trait: 'charge', target: 'self', ssBoost: 0, maxChargesByLevel: [1, 2, 3, 4, 5, 6, 7], aggroPoints: 200, requires: { weaponsAllowed: 524 } },
    9: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'front_area', radius: 200, ssBoost: 1, requires: { weaponsAllowed: 524, charges: 1, condition: 128, conditionValue: 1 } },
    10: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    11: { skillType: AGGRO_REDUCE_CHAR, trait: 'derangement', target: 'enemy', ssBoost: 0, baseLandRate: 50 },
    12: { skillType: EFFECT, trait: 'confusion', effect: 'confusion', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 80, mobOnly: true },
    13: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    15: { skillType: AGGRO_REDUCE, trait: 'derangement', target: 'enemy', ssBoost: 1, mobOnly: true },
    16: { skillType: BLOW, trait: 'dagger', target: 'enemy', ssBoost: 1, blowChance: 50, requires: { weaponsAllowed: 16, condition: 16 } },
    17: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'front_area', radius: 200, ssBoost: 1, requires: { weaponsAllowed: 1024, charges: 1, condition: 128, conditionValue: 1 } },
    18: { skillType: AGGRO_DAMAGE, trait: 'derangement', target: 'enemy', sourceTarget: 'aura', radius: 200, ssBoost: 0 },
    19: { skillType: DAMAGE, trait: 'bow', target: 'enemy', ssBoost: 1, overHit: true, requires: { weaponsAllowed: 32 } },
    24: { skillType: DAMAGE, trait: 'bow', target: 'enemy', sourceTarget: 'area', radius: 150, ssBoost: 1, overHit: true, requires: { weaponsAllowed: 32 } },
    22: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    25: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    27: { skillType: UNLOCK, trait: 'unlock', target: 'unlockable', ssBoost: 0, unlockDoorChanceByLevel: [30, 50, 75, 100, 100, 100, 100, 100, 100, 100, 100, 100, 100, 100] },
    28: { skillType: AGGRO_DAMAGE, trait: 'derangement', target: 'enemy', ssBoost: 0, castRangeByLevel: [400, 400, 400, 400, 400, 400, 400, 400, 400, 400, 400, 400, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 800, 800, 800, 800, 800, 800, 800, 800, 800, 800, 800, 800, 800, 800, 800, 800], effectRangeByLevel: [900, 900, 900, 900, 900, 900, 900, 900, 900, 900, 900, 900, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1100, 1300, 1300, 1300, 1300, 1300, 1300, 1300, 1300, 1300, 1300, 1300, 1300, 1300, 1300, 1300, 1300] },
    29: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, overHit: true, requires: { weaponsAllowed: 1024 } },
    30: { skillType: BLOW, trait: 'dagger', target: 'enemy', ssBoost: 1, blowChance: 70, lethal: false, requires: { weaponsAllowed: 16, condition: 8 } },
    60: { skillType: EFFECT, trait: 'fake_death', effect: 'fake_death', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 200, toggleMpConsume: 35, toggleIntervalMs: 5000, stats: { fakeDeath: true } },
    33: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    35: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'area', radius: 150, ssBoost: 1, requires: { weaponsAllowed: 1024, charges: 1, condition: 128, conditionValue: 1 } },
    36: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'aura', radius: 150, ssBoost: 1, overHit: true, requires: { weaponsAllowed: 64 } },
    42: { skillType: SWEEP, trait: 'spoil', target: 'corpse_mob', ssBoost: 0, castRange: 20, effectRange: 400 },
    56: { skillType: DAMAGE, trait: 'bow', target: 'enemy', ssBoost: 1, overHit: true, requires: { weaponsAllowed: 32 }, castRange: 700, effectRange: 1200 },
    67: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    92: { skillType: EFFECT, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', baseLandRate: 80, levelDepend: 2, requires: { weaponsAllowed: 1048576, itemKind: 'shield' }, castRange: 40, effectRange: 400 },
    100: { skillType: DAMAGE_EFFECT, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 50, levelDepend: 1, magicLevelByLevel: [18, 19, 20, 22, 23, 24, 26, 27, 28, 30, 31, 32, 34, 35, 36], maxLevel: 15, durationMs: 9000, castRange: 40, effectRange: 400, reuseTime: 13000, hitTime: 1080, coolTime: 720, overHit: true, requires: { weaponsAllowed: 16392 } },
    101: { skillType: DAMAGE_EFFECT, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 50, levelDepend: 1, magicLevelByLevel: [34, 35, 36, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74], maxLevel: 40, powerByLevel: [287, 306, 326, 369, 392, 417, 442, 469, 496, 525, 555, 586, 618, 651, 686, 722, 758, 796, 835, 875, 916, 959, 1002, 1046, 1091, 1136, 1183, 1230, 1278, 1327, 1376, 1425, 1475, 1525, 1576, 1626, 1677, 1727, 1777, 1827], mpConsumeByLevel: [69, 72, 74, 80, 82, 85, 85, 87, 90, 93, 95, 98, 101, 104, 107, 109, 110, 112, 115, 118, 121, 124, 126, 129, 132, 135, 135, 138, 140, 143, 145, 148, 150, 153, 155, 157, 160, 162, 164, 166], durationMs: 9000, castRange: 900, effectRange: 1400, reuseTime: 10000, hitTime: 3000, coolTime: 1000, overHit: true, requires: { weaponsAllowed: 32 } },
    102: { skillType: EFFECT, trait: 'slow', effect: 'entangle', effectType: 'debuff', target: 'enemy', baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [36, 40, 43, 46, 49, 52, 55, 58, 60, 62, 64, 66, 68, 70, 72, 74], maxLevel: 16, power: 80, mpConsumeByLevel: [17, 18, 19, 22, 23, 24, 25, 28, 28, 29, 30, 32, 33, 33, 34, 35], hitTime: 3000, reuseTime: 7000, durationMs: 120000, castRange: 600, effectRange: 1100, statsByLevel: { runSpdMul: [0.3, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5] } },
    103: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'corpse_mob', sourceTarget: 'area', radius: 400, baseLandRate: 35, levelDepend: 1, magicLevelByLevel: [46, 58, 62, 70], castRange: 400, effectRange: 900, dot: { count: 10, intervalMs: 3000, damageByLevel: [31, 38, 45, 52] } },
    104: { skillType: EFFECT, trait: 'detect_weakness', effect: 'detect_weakness', effectType: 'buff', target: 'self', effectTargetKind: 'plant', baseLandRate: 100, aggroPoints: 438, stats: { 'pAtk-plants': 1.5 } },
    105: { skillType: DAMAGE_EFFECT, trait: 'water', effect: 'freezing_strike', effectType: 'debuff', target: 'enemy', radius: 205, baseLandRate: 60, levelDepend: 1, magicLevelByLevel: [34, 36, 38, 40, 42, 43, 45, 46, 48, 49, 51, 52, 54, 55, 57, 58, 60, 62, 64, 66, 68, 70, 72, 74], maxLevel: 24, powerByLevel: [26, 28, 30, 31, 33, 34, 36, 37, 39, 40, 42, 43, 45, 46, 48, 49, 51, 53, 56, 58, 59, 61, 63, 65], mpConsumeByLevel: [15, 17, 18, 18, 19, 19, 20, 22, 23, 23, 24, 24, 25, 25, 27, 28, 28, 29, 30, 32, 33, 33, 34, 35], hitTime: 3000, reuseTime: 8000, durationMs: 120000, castRange: 600, effectRange: 1100, stats: { runSpdMul: 0.7 } },
    106: { skillType: AGGRO_REMOVE, trait: 'derangement', target: 'enemy', ssBoost: 0, baseLandRate: 70, castRange: 500, effectRange: 900 },
    107: { skillType: EFFECT, trait: 'root', effect: 'root', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, levelDepend: 2, undeadOnly: true },
    110: { skillType: EFFECT, trait: 'buff', effect: 'ultimate_defense', effectType: 'buff', target: 'self', baseLandRate: 100, durationMs: 30000, aggroPointsByLevel: [204, 438], statsByLevel: { pDefAdd: [1800, 3600], mDefAdd: [1350, 2700], immobile: [true, true] } },
    111: { skillType: EFFECT, trait: 'buff', effect: 'ultimate_evasion', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [268, 523], statsByLevel: { pEvasionRateAdd: [20, 25] } },
    112: { skillType: EFFECT, trait: 'buff', effect: 'deflect_arrow', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [10, 20, 30, 40], statsByLevel: { bowWpnVuln: [0.84, 0.81, 0.78, 0.75] } },
    113: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 2, requires: { weaponKinds: ['Weapon.Bow'] }, statsByLevel: { pAtkRangeAdd: [200, 400] } },
    115: { skillType: EFFECT, trait: 'debuff', effect: 'power_break', effectType: 'debuff', target: 'enemy', baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [32, 36, 40, 43, 46, 49, 52, 55, 58, 60, 62, 64, 66, 68, 70, 72, 74], maxLevel: 17, power: 80, mpConsumeByLevel: [8, 9, 18, 19, 22, 23, 24, 25, 28, 28, 29, 30, 32, 33, 33, 34, 35], hitTime: 1200, reuseTime: 8000, durationMsByLevel: [10000, 10000, 15000], castRange: 600, effectRange: 1100, statsByLevel: { pAtkMul: [0.8, 0.8, 0.77] } },
    116: { skillType: EFFECT, trait: 'debuff', effect: 'howl', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, levelDepend: 2, stats: { pAtkMul: 0.77 } },
    120: { skillType: DAMAGE_EFFECT, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', ssBoost: 1, overHit: true, baseLandRate: 50, levelDepend: 2, requires: { weaponsAllowed: 1024 } },
    122: { skillType: EFFECT, trait: 'debuff', effect: 'hex', effectType: 'debuff', target: 'enemy', baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [40, 43, 46, 49, 52, 55, 58, 60, 62, 64, 66, 68, 70, 72, 74], maxLevel: 15, power: 80, mpConsumeByLevel: [18, 19, 22, 23, 24, 25, 28, 28, 29, 30, 32, 33, 33, 34, 35], hitTime: 1200, reuseTime: 6000, durationMs: 15000, castRange: 600, effectRange: 1100, stats: { pDefMul: 0.77 } },
    127: { skillType: EFFECT, trait: 'slow', effect: 'hamstring', effectType: 'debuff', target: 'enemy', baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [43, 46, 49, 52, 55, 58, 60, 62, 64, 66, 68, 70, 72, 74], maxLevel: 14, power: 80, mpConsumeByLevel: [19, 22, 23, 24, 25, 28, 28, 29, 30, 32, 33, 33, 34, 35], mpInitialConsumeByLevel: [4, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 7], hitTime: 3000, reuseTime: 7000, durationMs: 120000, castRange: 600, effectRange: 1100, stats: { runSpdMul: 0.5 } },
    130: { skillType: EFFECT, trait: 'buff', effect: 'thrill_fight', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [438, 523], statsByLevel: { pAtkSpdMul: [1.05, 1.1] }, stats: { runSpdMul: 0.8 } },
    131: { skillType: EFFECT, trait: 'buff', effect: 'hawk_eye', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [379, 467, 549], statsByLevel: { pAccuracyCombatAdd: [6, 8, 10], pDefMul: [0.9, 0.9, 0.9] } },
    137: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 3, statsByLevel: { pCritRateMul: [1.2, 1.3, 1.4] } },
    134: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 1, stats: { rootVuln: 0.8, sleepVuln: 0.8, poisonVuln: 0.8 } },
    118: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 1, requires: { excludedArmorSetKinds: ['Armor.Fabric'] }, stats: { pAtkSpdMul: 0.8 } },
    148: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 8, conditionalStats: [{ condition: { seated: true }, statsByLevel: { regHpAdd: [1.9, 2.7, 2.9, 3.6, 4.5, 4.7, 5.6, 6.7], regMpAdd: [0.9, 1.1, 1.2, 1.5, 1.7, 1.8, 2.1, 2.5] } }] },
    163: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 1, requires: { excludedArmorSetKinds: ['Armor.Fabric'] }, stats: { castSpdMul: 0.5 } },
    168: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 3, statsByLevel: { pAtkSpdMul: [1.05, 1.07, 1.1] } },
    169: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 2, statsByLevel: { runSpdAdd: [7, 11] } },
    171: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 8, conditionalStats: [{ condition: { moving: true, walking: false }, statsByLevel: { regHpAdd: [2.5, 3, 3.5, 4, 4.5, 5, 5.5, 6], regMpAdd: [0.8, 0.9, 1, 1.1, 1.2, 1.3, 1.4, 1.5] } }] },
    173: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 2, statsByLevel: { fallAdd: [-60, -100] } },
    193: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 6, statsByLevel: { pCritDamageAdd: [32, 56, 93, 177, 295, 384] } },
    195: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 2, statsByLevel: { breathAdd: [180, 300] } },
    198: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 3, statsByLevel: { pEvasionRateAdd: [2, 3, 4] } },
    208: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 52, requires: { weaponKinds: ['Weapon.Bow'] }, statsByLevel: { pAtkAdd: [10.3, 11.4, 27.6, 32.8, 35.6, 38.6, 45.2, 48.9, 52.7, 61.1, 65.6, 70.4, 80.9, 86.5, 92.4, 105.1, 111.9, 178.8, 189.9, 201.4, 213.5, 226, 239.1, 252.7, 266.7, 281.3, 296.4, 311.9, 328, 344.5, 361.6, 379.1, 397, 415.4, 434.3, 453.5, 473.2, 493.1, 513.5, 534.2, 555.1, 576.3, 597.8, 619.4, 641.2, 663.1, 685, 707.1, 729.1, 751, 772.9, 794.6] } },
    209: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 45, requires: { weaponKinds: ['Weapon.Knife'] }, statsByLevel: { pAtkAdd: [3.6, 6, 7.4, 9, 10.8, 12.8, 15.1, 17.6, 20.3, 21.8, 23.4, 25, 26.6, 28.4, 30.2, 32.1, 34.1, 36.1, 38.2, 40.4, 42.7, 45, 47.4, 49.9, 52.4, 55, 57.7, 60.4, 63.2, 66.1, 69, 71.9, 74.9, 78, 81.1, 84.2, 87.3, 90.5, 93.7, 96.8, 100, 103.2, 106.4, 109.6, 112.8] } },
    210: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 45, requires: { weaponKinds: ['Weapon.DualFist'] }, statsByLevel: { pAtkAdd: [4.5, 7.3, 8.9, 10.7, 12.8, 15.1, 17.7, 20.5, 23.7, 25.4, 27.1, 29.0, 30.9, 32.9, 35.0, 37.1, 39.4, 41.7, 44.1, 46.6, 49.2, 51.9, 54.6, 57.5, 60.4, 63.3, 66.4, 69.5, 72.7, 76.0, 79.3, 82.7, 86.1, 89.6, 93.1, 96.6, 100.2, 103.8, 107.5, 111.1, 114.8, 118.4, 122.1, 125.7, 129.3] } },
    221: { skillType: EFFECT, trait: 'buff', effect: 'silent_move', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 7, toggleMpConsume: 7, toggleIntervalMs: 5000, stats: { silentMoving: true, runSpdMul: 0.6 } },
    222: { skillType: EFFECT, trait: 'buff', effect: 'fist_fury', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 8, toggleHpConsume: 13, toggleIntervalMs: 1000, requires: { weaponsAllowed: 1024 }, stats: { pAtkSpdMul: 1.25 } },
    225: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 3, conditionalStats: [{ condition: { moving: true, walking: false }, statsByLevel: { pEvasionRateAdd: [4, 5, 6] } }] },
    226: { skillType: EFFECT, trait: 'buff', effect: 'relax', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 2, toggleMpConsume: 2, toggleIntervalMs: 2000, stopAtFullHp: true, stats: { relaxing: true, regHpAdd: 5 } },
    232: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 52, requires: { armorKind: 'Armor.Chain' }, statsByLevel: { pDefAdd: [17.7, 19.1, 20.5, 23.5, 25, 26.7, 30, 31.8, 33.6, 37.4, 39.3, 41.3, 45.6, 47.7, 50, 54.6, 57.1, 59.5, 62.1, 64.6, 67.3, 70, 72.7, 75.5, 78.4, 81.3, 84.3, 87.3, 90.4, 93.5, 96.7, 99.9, 103.2, 106.5, 109.9, 113.3, 116.8, 120.3, 123.8, 127.4, 131, 134.7, 138.4, 142.1, 145.8, 149.6, 153.4, 157.2, 161, 164.9, 168.7, 172.6] } },
    233: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 47, requires: { armorSetKind: 'Armor.Leather', excludedArmorSetKinds: ['Armor.Chain', 'Armor.Fabric'] }, statsByLevel: { pDefAdd: [1.3, 2.2, 3.2, 4.2, 5.3, 6.8, 8.4, 10.1, 11.9, 13.7, 15.7, 16.7, 17.8, 18.8, 19.9, 21.1, 22.2, 23.4, 24.5, 25.8, 27, 28.2, 29.5, 30.8, 32.1, 33.5, 34.8, 36.2, 37.6, 39.1, 40.5, 42, 43.5, 44.9, 46.5, 48, 49.5, 51.1, 52.7, 54.2, 55.8, 57.4, 59.1, 60.7, 62.3, 63.9, 65.6], pEvasionRateAdd: [4, 4, 6, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7] } },
    // Expertise is an automatic C4 passive. Grade penalties are enforced by
    // the equipment runtime; it must never fall through as an active attack.
    239: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 5 },
    256: { skillType: EFFECT, trait: 'buff', effect: 'accuracy', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 1, toggleMpPerLevel: true, toggleMpConsume: 0.2, toggleIntervalMs: 3000, stats: { pAccuracyCombatAdd: 3 } },
    257: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 45, requires: { weaponKinds: ['Weapon.Sword', 'Weapon.Blunt', 'Weapon.GreatSword', 'Weapon.BigBlunt'] }, statsByLevel: { pAtkAdd: [4.5, 7.3, 8.9, 10.7, 12.8, 15.1, 17.7, 20.5, 23.7, 25.4, 27.1, 29.0, 30.9, 32.9, 35.0, 37.1, 39.4, 41.7, 44.1, 46.6, 49.2, 51.9, 54.6, 57.5, 60.4, 63.3, 66.4, 69.5, 72.7, 76.0, 79.3, 82.7, 86.1, 89.6, 93.1, 96.6, 100.2, 103.8, 107.5, 111.1, 114.8, 118.4, 122.1, 125.7, 129.3] } },
    21: { skillType: CLEANSE, trait: 'poison', target: 'self', cleanse: [{ category: 'poison', maxLevelByLevel: [3, 7, 9] }] },
    34: { skillType: CLEANSE, trait: 'bleed', target: 'self', cleanse: [{ category: 'bleed', maxLevelByLevel: [3, 7, 9] }] },
    45: { skillType: HEAL, trait: 'heal', target: 'self', ssBoost: 0 },
    58: { skillType: HEAL, trait: 'heal', target: 'self', ssBoost: 0 },
    69: { skillType: HEAL, trait: 'heal', target: 'friendly', ssBoost: 0, castRange: 600, effectRange: 1100, aggroPointsByLevel: [494, 508, 521, 535, 548, 562, 575, 588, 602, 615, 627, 640, 653, 665, 677, 689, 700, 711, 722, 733, 743, 753, 763, 772, 780] },
    70: { skillType: DRAIN, trait: 'dark', target: 'enemy', ssBoost: 1, absorbPart: 0.2, baseLandRate: 92, castRange: 600, effectRange: 1100 },
    61: { skillType: CLEANSE, trait: 'bleed', target: 'self', cleanse: [{ category: 'bleed', maxLevelByLevel: [3, 7, 9] }] },
    65: { skillType: EFFECT, trait: 'fear', effect: 'fear', effectType: 'debuff', target: 'enemy', baseLandRate: 20, castRange: 600, effectRange: 1100 },
    44: { skillType: CLEANSE, trait: 'bleed', target: 'self', cleanse: [{ category: 'bleed', maxLevelByLevel: [3, 7, 9] }] },
    46: { skillType: DRAIN, trait: 'magic', target: 'corpse_mob', ssBoost: 1, absorbAbsByLevel: [105, 113, 122, 131, 140, 150, 159, 169, 180, 190, 201, 211, 222, 232, 243] },
    48: { skillType: DAMAGE_EFFECT, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 150, ssBoost: 1, overHit: true, baseLandRate: 50, levelDepend: 1, requires: { weaponsAllowed: 64 } },
    49: { skillType: DAMAGE, trait: 'holy', target: 'enemy', ssBoost: 1, undeadOnly: true, castRange: 400, effectRange: 900 },
    50: { skillType: CHARGE, trait: 'charge', target: 'self', ssBoost: 0, maxChargesByLevel: [1, 2, 3, 4, 5, 6, 7], aggroPoints: 150, requires: { weaponsAllowed: 1024 } },
    51: { skillType: AGGRO_DAMAGE, trait: 'derangement', target: 'enemy', ssBoost: 0, castRange: 400, effectRange: 900 },
    54: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, requires: { weaponsAllowed: 1024, charges: 1, condition: 128, conditionValue: 1 }, castRange: 600, effectRange: 1100 },
    72: { skillType: EFFECT, trait: 'buff', effect: 'iron_will', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [408, 467, 523], statsByLevel: { mDefMul: [1.15, 1.23, 1.3] } },
    75: { skillType: EFFECT, trait: 'detect_weakness', effect: 'detect_weakness', effectType: 'buff', target: 'self', effectTargetKind: 'insect', baseLandRate: 100, aggroPoints: 303, stats: { 'pAtk-insects': 1.5 } },
    76: { skillType: EFFECT, trait: 'totem', effect: 'totem_spirit_bear', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPoints: 268, stats: { runSpdMul: 0.7, pAtkMul: 1.2 } },
    77: { skillType: EFFECT, trait: 'buff', effect: 'attack_aura', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [138, 268], statsByLevel: { pAtkMul: [1.08, 1.12] } },
    78: { skillType: EFFECT, trait: 'buff', effect: 'war_cry', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [204, 408], statsByLevel: { pAtkMul: [1.20, 1.25] } },
    80: { skillType: EFFECT, trait: 'detect_weakness', effect: 'detect_weakness', effectType: 'buff', target: 'self', effectTargetKind: 'monster', baseLandRate: 100, aggroPoints: 495, stats: { 'pAtk-monsters': 1.5 } },
    81: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, overHit: true, baseLandRate: 80, levelDepend: 2, requires: { weaponsAllowed: 1024 }, castRange: 40, effectRange: 400, selfEffect: { effect: 'stun', effectType: 'debuff', trait: 'shock', stackFamily: 'Stun', stackOrder: 1 } },
    82: { skillType: EFFECT, trait: 'buff', effect: 'majesty', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [204, 379, 549], statsByLevel: { pDefMul: [1.07, 1.11, 1.15], pEvasionRateAdd: [-2, -4, -6] } },
    83: { skillType: EFFECT, trait: 'totem', effect: 'totem_spirit_wolf', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPoints: 204, stats: { runSpdMul: 1.15 } },
    84: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 150, baseLandRate: 35, magicLevelByLevel: [55, 60, 72], levelDepend: 1, requires: { weaponsAllowed: 512 }, dot: { count: 10, intervalMs: 3000, damageByLevel: [38, 44, 48] } },
    86: { skillType: EFFECT, trait: 'buff', effect: 'reflect_damage', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [379, 438, 495], statsByLevel: { reflectDam: [10, 15, 20] } },
    87: { skillType: EFFECT, trait: 'detect_weakness', effect: 'detect_weakness', effectType: 'buff', target: 'self', effectTargetKind: 'animal', baseLandRate: 100, aggroPoints: 379, stats: { 'pAtk-animals': 1.5 } },
    88: { skillType: EFFECT, trait: 'detect_weakness', effect: 'detect_weakness', effectType: 'buff', target: 'self', effectTargetKind: 'dragon', baseLandRate: 100, aggroPoints: 549, stats: { 'pAtk-dragons': 1.5 } },
    91: { skillType: EFFECT, trait: 'buff', effect: 'defense_aura', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [111, 204], statsByLevel: { pDefMul: [1.08, 1.12] } },
    94: { skillType: EFFECT, trait: 'buff', effect: 'rage', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [235, 523], statsByLevel: { pAtkMul: [1.45, 1.55], pDefMul: [0.8, 0.8], pEvasionRateAdd: [-3, -3] } },
    95: { skillType: EFFECT, trait: 'slow', effect: 'cripple', effectType: 'debuff', target: 'enemy', baseLandRate: 80, levelDepend: 2, requires: { weaponsAllowed: 1024 }, castRange: 40, effectRange: 400, statsByLevel: { runSpdMul: [0.7, 0.7, 0.7, 0.7, 0.7, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5] } },
    96: { skillType: EFFECT, trait: 'bleed', effect: 'bleed', effectType: 'debuff', target: 'enemy', baseLandRate: 100, levelDepend: 2, requires: { weaponsAllowed: 16 }, castRange: 40, effectRange: 400, dot: { count: 4, intervalMs: 5000, damageByLevel: [13, 17, 22, 27, 31, 34] } },
    97: { skillType: EFFECT, trait: 'debuff', effect: 'sanctuary', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, levelDepend: 2, undeadOnly: true, stats: { pAtkMul: 0.77 } },
    98: { skillType: DAMAGE_EFFECT, trait: 'fear', effect: 'fear', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 150, ssBoost: 1, baseLandRate: 15 },
    99: { skillType: EFFECT, trait: 'buff', effect: 'rapid_shot', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPointsByLevel: [303, 549], requires: { weaponsAllowed: 32 }, statsByLevel: { pAtkSpdMul: [1.08, 1.12] } },
    109: { skillType: HEAL_PERCENT, trait: 'heal', target: 'self', ssBoost: 0, healPowerByLevel: [20], effect: 'spirit_of_ogre', effectType: 'buff', durationMs: 120000, aggroPoints: 438, stats: { pAtkMul: 1.07, pDefMul: 1.15, pAccuracyCombatAdd: 3, maxHpMul: 1.2, runSpdMul: 0.7, pEvasionRateAdd: -10 } },
    121: { skillType: HEAL_PERCENT, trait: 'heal', target: 'self', ssBoost: 0, healPowerByLevel: [9.1, 13, 16.6, 20, 23, 25.7], effect: 'battle_roar', effectType: 'buff', durationMs: 600000, stackFamily: 'MaxHPUp', stackOrderByLevel: [1.1, 1.15, 1.2, 1.25, 1.3, 1.35], statsByLevel: { maxHpMul: [1.1, 1.15, 1.2, 1.25, 1.3, 1.35] } },
    123: { skillType: EFFECT, trait: 'buff', effect: 'spirit_barrier', effectType: 'buff', target: 'self', baseLandRate: 100, statsByLevel: { mDefMul: [1.15, 1.23, 1.3] } },
    129: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'enemy', baseLandRate: 70, levelDepend: 1, magicLevelByLevel: [20, 49, 58, 66, 74], maxLevel: 5, powerByLevel: [3, 5, 6, 7, 8], mpConsumeByLevel: [10, 23, 28, 32, 35], hitTime: 3000, reuseTime: 9000, durationMs: 30000, castRange: 600, effectRange: 1100, dot: { count: 10, intervalMs: 3000, damageByLevel: [18, 31, 38, 44, 48] } },
    139: { skillType: EFFECT, trait: 'buff', effect: 'guts', effectType: 'buff', target: 'self', baseLandRate: 100, statsByLevel: { pDefMul: [2.0, 2.5, 3.0] }, condition: { actorHpPercentAtMost: 30 } },
    144: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 37, requires: { weaponKinds: ['Weapon.Dual'] }, statsByLevel: { pAtkAdd: [23.7, 25.4, 27.1, 29.0, 30.9, 32.9, 35.0, 37.1, 39.4, 41.7, 44.1, 46.6, 49.2, 51.9, 54.6, 57.5, 60.4, 63.3, 66.4, 69.5, 72.7, 76.0, 79.3, 82.7, 86.1, 89.6, 93.1, 96.6, 100.2, 103.8, 107.5, 111.1, 114.8, 118.4, 122.1, 125.7, 129.3] } },
    146: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 45, statsByLevel: { mDefAdd: [10, 12, 14, 16, 18, 20, 23, 25, 28, 30, 34, 36, 40, 42, 43, 46, 47, 49, 52, 54, 56, 59, 61, 63, 66, 68, 70, 72, 74, 76, 78, 80, 82, 84, 86, 88, 91, 93, 95, 97, 99, 102, 104, 106, 108] } },
    143: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 2 },
    147: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 51, statsByLevel: { mDefAdd: [19, 20, 22, 23, 24, 26, 27, 28, 30, 31, 32, 35, 36, 37, 40, 42, 43, 44, 46, 47, 49, 51, 52, 54, 56, 57, 59, 61, 63, 64, 66, 68, 70, 72, 74, 76, 78, 80, 82, 84, 86, 88, 91, 93, 95, 97, 99, 102, 104, 106, 108] } },
    153: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 4, requires: { shield: true }, statsByLevel: { rShldMul: [1.5, 1.7, 1.85, 2] } },
    164: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 3, statsByLevel: { mReuseMul: [0.80, 0.75, 0.70] } },
    176: { skillType: EFFECT, trait: 'buff', effect: 'frenzy', effectType: 'buff', target: 'self', baseLandRate: 100, statsByLevel: { pAtkMul: [2.0, 2.5, 3.0] }, condition: { actorHpPercentAtMost: 30 } },
    181: { skillType: HEAL_STATIC, trait: 'heal', target: 'self', ssBoost: 0, healPowerByLevel: [1685], condition: { actorHpPercentAtMost: 10 } },
    190: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, overHit: true, requires: { weaponsAllowed: 18444 }, castRange: 40, effectRange: 400 },
    191: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 6, statsByLevel: { regMpAdd: [1.1, 1.5, 1.9, 2.3, 2.7, 3.1] } },
    196: { skillType: EFFECT, trait: 'buff', effect: 'holy_blade', effectType: 'buff', target: 'self', operateType: 'toggle', mpInitialConsume: 8, stats: { pAtkUndeadMul: 1.3 } },
    197: { skillType: EFFECT, trait: 'buff', effect: 'holy_armor', effectType: 'buff', target: 'self', operateType: 'toggle', mpInitialConsumeByLevel: [7, 9], statsByLevel: { darkVuln: [0.93, 0.9] } },
    141: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 3, stats: { pAtkMul: 1.085 }, statsByLevel: { pAtkAdd: [2, 3, 4] } },
    142: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 5, conditionalStats: [
        { requires: { armorKinds: ['Armor.Leather', 'Armor.Chain'], excludedArmorKinds: ['Armor.Fabric'] }, statsByLevel: { pDefAdd: [9, 11, 12, 13, 14] } },
        { requires: { armorKind: 'Armor.Leather', excludedArmorKinds: ['Armor.Chain', 'Armor.Fabric'] }, statsByLevel: { pEvasionRateAdd: [0, 0, 0, 3, 3] } }
    ] },
    150: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 3, statsByLevel: { maxLoadMul: [2, 3, 4] } },
    172: { skillType: PASSIVE, trait: 'craft', target: 'self', maxLevel: 9 },
    194: { skillType: PASSIVE, trait: 'lucky', target: 'self', maxLevel: 1 },
    205: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 45, requires: { weaponKinds: ['Weapon.Blunt', 'Weapon.BigBlunt'] }, statsByLevel: { pAtkAdd: [4.5, 7.3, 8.9, 10.7, 12.8, 15.1, 17.7, 20.5, 23.7, 25.4, 27.1, 29, 30.9, 32.9, 35, 37.1, 39.4, 41.7, 44.1, 46.6, 49.2, 51.9, 54.6, 57.5, 60.4, 63.3, 66.4, 69.5, 72.7, 76, 79.3, 82.7, 86.1, 89.6, 93.1, 96.6, 100.2, 103.8, 107.5, 111.1, 114.8, 118.4, 122.1, 125.7, 129.3] } },
    211: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 10, statsByLevel: { maxHpAdd: [60, 100, 150, 200, 250, 300, 350, 400, 440, 480] } },
    212: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 8, statsByLevel: { regHpAdd: [1.1, 1.6, 1.7, 2.1, 2.6, 2.7, 3.4, 4.0] } },
    214: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 1, requires: { armorSetKind: 'Armor.Fabric', excludedArmorSetKinds: ['Armor.Leather', 'Armor.Chain'] }, stats: { regMp: 1.2 } },
    216: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 45, requires: { weaponKinds: ['Weapon.Pole'] }, statsByLevel: {
        pAtkAdd: [4.5, 7.3, 8.9, 10.7, 12.8, 15.1, 17.7, 20.5, 23.7, 25.4, 27.1, 29, 30.9, 32.9, 35, 37.1, 39.4, 41.7, 44.1, 46.6, 49.2, 51.9, 54.6, 57.5, 60.4, 63.3, 66.4, 69.5, 72.7, 76, 79.3, 82.7, 86.1, 89.6, 93.1, 96.6, 100.2, 103.8, 107.5, 111.1, 114.8, 118.4, 122.1, 125.7, 129.3],
        atkCountMaxAdd: [5, 5, 5, 5, 5, 5, 5, 5, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10]
    } },
    227: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 50, requires: { armorSetKind: 'Armor.Leather', excludedArmorSetKinds: ['Armor.Chain', 'Armor.Fabric'] }, statsByLevel: {
        pDefAdd: [4.2, 5.3, 6.5, 7.7, 9, 9.9, 10.8, 12.7, 13.7, 14.8, 16.9, 18, 19.1, 21.5, 22.7, 24, 25.3, 26.6, 27.9, 29.3, 30.7, 32.1, 33.6, 35, 36.5, 38.1, 39.6, 41.2, 42.8, 44.5, 46.1, 47.8, 49.5, 51.3, 53, 54.5, 56.6, 58.4, 60.2, 62.1, 64, 65.8, 67.7, 69.7, 71.6, 73.5, 75.5, 77.4, 79.4, 81.3],
        pEvasionRateAdd: [3, 3, 5, 5, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6]
    } },
    231: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 50, requires: { armorSetKind: 'Armor.Chain', excludedArmorSetKinds: ['Armor.Leather', 'Armor.Fabric'] }, statsByLevel: { pDefAdd: [1.9, 3.3, 4.8, 6.4, 8.1, 8.9, 9.8, 11.7, 12.7, 13.7, 15.8, 16.9, 18, 20.4, 21.6, 22.8, 24.1, 25.4, 26.7, 28, 29.4, 30.8, 32.2, 33.7, 35.2, 36.7, 38.2, 39.8, 41.4, 43, 44.6, 46.3, 48, 49.7, 51.4, 53.2, 55, 56.7, 58.6, 60.4, 62.2, 64.1, 66, 67.8, 69.7, 71.6, 73.6, 75.5, 77.4, 79.3] } },
    248: { skillType: PASSIVE, trait: 'craft', target: 'self', maxLevel: 5 },
    213: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 8, statsByLevel: { maxMpAdd: [30, 50, 70, 100, 140, 152, 180, 200] } },
    217: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 45, requires: { weaponKinds: ['Weapon.Sword', 'Weapon.GreatSword', 'Weapon.Blunt', 'Weapon.BigBlunt'] }, statsByLevel: { pAtkAdd: [1.5, 3.1, 4.1, 5.2, 6.5, 7.9, 9.4, 11.1, 13.0, 14.0, 15.1, 16.2, 17.3, 18.5, 19.8, 21.1, 22.4, 23.8, 25.3, 26.8, 28.3, 29.9, 31.6, 33.3, 35.0, 36.8, 38.6, 40.5, 42.4, 44.4, 46.4, 48.4, 50.4, 52.5, 54.6, 56.8, 58.9, 61.1, 63.3, 65.5, 67.6, 69.8, 72.0, 74.2, 76.4] } },
    228: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 3, statsByLevel: { castSpdMul: [1.05, 1.07, 1.10] } },
    229: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 7, statsByLevel: { regMpAdd: [1.1, 1.5, 1.9, 2.3, 2.7, 3.1, 3.4] } },
    234: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 41, requires: { armorKind: 'Armor.Fabric' }, statsByLevel: { pDefAdd: [1.7, 2.7, 4.3, 5.4, 7.2, 8.5, 10.6, 12.1, 14.5, 15.3, 16.2, 17.9, 18.8, 19.8, 21.7, 22.7, 23.7, 25.8, 26.8, 27.9, 30.1, 31.2, 32.4, 33.5, 34.7, 35.9, 37.1, 38.4, 39.6, 40.8, 42.1, 43.4, 44.7, 45.9, 47.3, 48.6, 49.9, 51.2, 52.5, 53.9, 55.2] } },
    235: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 41, requires: { armorSetKind: 'Armor.Fabric', excludedArmorSetKinds: ['Armor.Leather', 'Armor.Chain'] }, statsByLevel: { pDefAdd: [7.2, 8.6, 11.0, 12.7, 15.4, 17.4, 20.5, 22.7, 26.3, 27.6, 28.8, 31.5, 32.9, 34.2, 37.1, 38.6, 40.1, 43.2, 44.8, 46.4, 49.8, 51.5, 53.2, 54.9, 56.7, 58.5, 60.3, 62.1, 64.0, 65.9, 67.7, 69.7, 71.6, 73.5, 75.5, 77.4, 79.4, 81.4, 83.4, 85.4, 87.4] } },
    236: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 41, requires: { armorSetKind: 'Armor.Leather', excludedArmorSetKinds: ['Armor.Chain', 'Armor.Fabric'] }, stats: { castSpdMul: 1.91, pAtkSpdMul: 1.25, regMp: 1.2 }, statsByLevel: { pDefAdd: [5.4, 6.3, 7.8, 8.8, 10.9, 12.5, 15.0, 16.9, 19.8, 20.8, 21.8, 24.0, 25.1, 26.3, 28.6, 29.8, 31, 33.6, 34.9, 36.2, 38.9, 40.3, 41.7, 43.1, 44.6, 46, 47.5, 49, 50.5, 52.1, 53.6, 55.2, 56.7, 58.3, 59.9, 61.5, 63.1, 64.7, 66.4, 68.0, 69.6] } },
    249: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 42, stats: { pAtkMul: 1.45, mAtkMul: 1.17 }, statsByLevel: { pAtkAdd: [1.5, 2.8, 4.5, 5.7, 6.7, 8.3, 9.5, 11.6, 13.3, 16, 17, 18.1, 20.4, 21.6, 22.8, 25.5, 26.9, 28.3, 31.4, 33, 34.6, 38, 39.8, 41.7, 43.5, 45.4, 47.4, 49.4, 51.4, 53.5, 55.6, 57.7, 59.9, 62.0, 64.1, 66.8, 68.5, 70.7, 72.9, 75.1, 77.2, 79.4], mAtkAdd: [1.9, 3.5, 5.7, 7.2, 8.3, 10.3, 11.9, 14.6, 16.6, 20, 21.3, 22.6, 25.4, 26.9, 28.5, 31.8, 33.6, 35.4, 39.2, 41.2, 43.2, 47.5, 49.8, 52.1, 54.4, 56.8, 59.2, 61.7, 64.3, 66.8, 69.4, 72.1, 74.8, 77.4, 80.2, 82.9, 85.6, 88.4, 91.1, 93.8, 96.5, 99.3] } },
    250: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 42, stats: { pAtkMul: 1.45, mAtkMul: 1.17 }, statsByLevel: { pAtkAdd: [1.5, 2.8, 4.5, 5.7, 6.7, 8.3, 9.5, 11.6, 13.3, 16, 17, 18.1, 20.4, 21.6, 22.8, 25.5, 26.9, 28.3, 31.4, 33, 34.6, 38, 39.8, 41.7, 43.5, 45.4, 47.4, 49.4, 51.4, 53.5, 55.6, 57.7, 59.9, 62.0, 64.1, 66.8, 68.5, 70.7, 72.9, 75.1, 77.2, 79.4], mAtkAdd: [1.9, 3.5, 5.7, 7.2, 8.3, 10.3, 11.9, 14.6, 16.6, 20, 21.3, 22.6, 25.4, 26.9, 28.5, 31.8, 33.6, 35.4, 39.2, 41.2, 43.2, 47.5, 49.8, 52.1, 54.4, 56.8, 59.2, 61.7, 64.3, 66.8, 69.4, 72.1, 74.8, 77.4, 80.2, 82.9, 85.6, 88.4, 91.1, 93.8, 96.5, 99.3] } },
    251: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 45, requires: { armorSetKind: 'Armor.Fabric', excludedArmorSetKinds: ['Armor.Leather', 'Armor.Chain'] }, statsByLevel: { pDefAdd: [11.6, 13.4, 16.1, 18.4, 20.9, 23.8, 26.9, 29.1, 32.8, 35.4, 39.6, 42.6, 47.3, 49.0, 50.7, 54.2, 56.1, 57.9, 61.8, 63.7, 65.7, 69.9, 72.0, 74.2, 78.6, 80.9, 83.2, 85.5, 87.8, 90.2, 92.6, 95.1, 97.6, 100.1, 102.6, 105.1, 107.7, 110.3, 112.9, 115.5, 118.1, 120.8, 123.4, 126.1, 128.8] } },
    252: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 45, requires: { armorSetKind: 'Armor.Leather', excludedArmorSetKinds: ['Armor.Chain', 'Armor.Fabric'] }, stats: { castSpdMul: 1.9, pAtkSpdMul: 1.25, regMp: 1.2 }, statsByLevel: { pDefAdd: [12.6, 14.5, 17.5, 19.3, 21.2, 23.2, 25.5, 27.0, 30.1, 32.5, 36.3, 39.1, 43.5, 45.0, 46.6, 49.8, 51.5, 53.2, 56.7, 58.5, 60.4, 64.2, 66.1, 68.1, 72.2, 74.2, 76.3, 78.5, 80.6, 82.8, 85.1, 87.3, 89.6, 91.9, 94.2, 96.5, 98.9, 101.2, 103.6, 106.0, 108.5, 110.9, 113.3, 115.8, 118.2] } },
    253: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 43, requires: { armorSetKind: 'Armor.Chain', excludedArmorSetKinds: ['Armor.Leather', 'Armor.Fabric'] }, stats: { castSpdMul: 1.71, pAtkSpdMul: 1.25 }, statsByLevel: { pDefAdd: [11.6, 13.3, 15.2, 17.2, 19.5, 21.1, 23.7, 25.6, 28.7, 30.8, 34.3, 35.5, 36.7, 39.3, 40.6, 41.9, 44.7, 46.1, 47.6, 50.6, 52.1, 53.7, 56.9, 58.6, 60.2, 61.9, 63.6, 65.3, 67.1, 68.9, 70.7, 72.5, 74.3, 76.1, 78.0, 79.9, 81.7, 83.6, 85.5, 87.5, 89.4, 91.3, 93.3] } },
    244: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 3, statsByLevel: { pDefAdd: [6.7, 8.0, 9.2] } },
    258: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 33, requires: { armorSetKind: 'Armor.Leather', excludedArmorSetKinds: ['Armor.Chain', 'Armor.Fabric'] }, stats: { castSpdMul: 1.88, pAtkSpdMul: 1.25, regMp: 1.2 }, statsByLevel: { pDefAdd: [11.1, 11.8, 12.5, 14.0, 14.8, 15.6, 17.3, 18.1, 19.0, 20.8, 21.7, 22.6, 24.5, 25.5, 26.4, 27.4, 28.4, 29.5, 30.5, 31.6, 32.6, 33.7, 34.8, 35.9, 37.0, 38.1, 39.2, 40.3, 41.4, 42.6, 43.7, 44.8, 46.0] } },
    259: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 33, requires: { armorSetKind: 'Armor.Chain', excludedArmorSetKinds: ['Armor.Leather', 'Armor.Fabric'] }, stats: { castSpdMul: 1.68, pAtkSpdMul: 1.25 }, statsByLevel: { pDefAdd: [14.8, 15.6, 16.5, 18.3, 19.2, 20.2, 22.1, 23.1, 24.1, 26.2, 27.3, 28.4, 30.6, 31.8, 33.0, 34.1, 35.3, 36.5, 37.8, 39.0, 40.3, 41.5, 42.8, 44.1, 45.4, 46.7, 48.0, 49.4, 50.7, 52.0, 53.4, 54.7, 56.1] } },
    223: { skillType: DAMAGE_EFFECT, trait: 'bleed', effect: 'bleed', effectType: 'debuff', target: 'enemy', ssBoost: 1, overHit: true, baseLandRate: 50, levelDepend: 1, requires: { weaponsAllowed: 532 }, castRange: 40, effectRange: 400, dot: { count: 7, intervalMs: 3000, damageByLevel: [13, 13, 13, 13, 13, 13, 17, 17, 17, 17, 17, 17, 17, 17, 22, 22, 22, 22, 22, 22, 22, 22, 22, 22, 27, 27, 27, 27, 27, 27, 27, 27, 27, 33, 33, 33, 33, 33, 33, 33, 33, 38, 38, 38, 38, 38, 38, 38, 38] } },
    245: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'area', radius: 150, ssBoost: 1, overHit: true, requires: { weaponsAllowed: 64 }, castRange: 40, effectRange: 400 },
    246: { skillType: TAKE_CASTLE, trait: 'siege', target: 'holy', ssBoost: 0, castRange: 85, effectRange: 400, staticReuse: true, staticHitTime: true, mpInitialConsume: 50, condition: { clanLeader: true, siegeAttacker: true } },
    247: { skillType: SIEGE_FLAG, trait: 'siege', target: 'self', ssBoost: 0, itemConsumeId: 2131, itemConsumeCount: 300, npcId: 12024 },
    254: { skillType: SPOIL, trait: 'spoil', target: 'enemy', ssBoost: 0, levelDepend: 1, magicLevelByLevel: [10, 20, 28, 36, 43, 49, 55, 60, 64, 68, 72], castRange: 40, effectRange: 400 },
    255: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, overHit: true, requires: { weaponsAllowed: 18444 }, castRange: 40, effectRange: 400 },
    261: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, requires: { weaponsAllowed: 512, itemKind: 'Dual Sword', charges: 3, condition: 128, conditionValue: 3 }, castRange: 40, effectRange: 400 },
    230: { skillType: EFFECT, trait: 'buff', effect: 'sprint', effectType: 'buff', target: 'self', baseLandRate: 100, statsByLevel: { runSpdAdd: [20, 33] } },
    262: { skillType: HEAL, trait: 'heal', target: 'friendly', ssBoost: 0 },
    260: { skillType: DAMAGE_EFFECT, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 50, levelDepend: 1, magicLevelByLevel: [38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74], maxLevel: 37, durationMs: 9000, castRange: 40, effectRange: 400, reuseTime: 13000, hitTime: 1080, coolTime: 720, overHit: true, requires: { weaponsAllowed: 16392 } },
    263: { skillType: BLOW, maxLevel: 37, powerByLevel: [1107.0, 1176.0, 1249.0, 1325.0, 1405.0, 1488.0, 1574.0, 1664.0, 1757.0, 1853.0, 1953.0, 2057.0, 2164.0, 2274.0, 2388.0, 2505.0, 2625.0, 2748.0, 2875.0, 3004.0, 3136.0, 3271.0, 3408.0, 3548.0, 3690.0, 3834.0, 3980.0, 4127.0, 4275.0, 4425.0, 4575.0, 4726.0, 4878.0, 5029.0, 5180.0, 5330.0, 5479.0], mpConsumeByLevel: [36, 37, 38, 38, 40, 41, 42, 43, 44, 46, 47, 48, 50, 50, 51, 52, 53, 55, 56, 57, 58, 60, 61, 61, 62, 63, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75], magicLevelByLevel: [38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74], hitTime: 1080, coolTime: 720, reuseTime: 11000, castRange: 40, effectRange: 400, trait: 'dagger', target: 'enemy', ssBoost: 1, blowChance: 50, lethal: false, requires: { weaponsAllowed: 16, condition: 16 } },
    264: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_earth', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { pDefMul: 1.25 } },
    265: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_life', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { regHp: 1.2 } },
    266: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_water', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { pEvasionRateAdd: 3 } },
    267: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_warding', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { mDefMul: 1.3 } },
    268: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_wind', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { runSpdAdd: 20 } },
    269: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_hunter', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { pCritRateMul: 2 } },
    270: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_invocation', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { darkVuln: 0.8 } },
    271: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'buff', effect: 'dance_of_warrior', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { pAtkMul: 1.12 } },
    272: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'buff', effect: 'dance_of_inspiration', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { pAccuracyCombatAdd: 4 } },
    273: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'buff', effect: 'dance_of_mystic', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { mAtkMul: 1.2 } },
    274: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'buff', effect: 'dance_of_fire', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { pCritDamageMul: 1.5 } },
    275: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'buff', effect: 'dance_of_fury', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { pAtkSpdMul: 1.15 } },
    276: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'buff', effect: 'dance_of_concentration', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { castSpdMul: 1.3, cancelAdd: -40 } },
    277: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'buff', effect: 'dance_of_light', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { pAtkUndeadMul: 1.3 } },
    278: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    279: { skillType: DAMAGE_EFFECT, trait: 'paralyze', effect: 'paralyze', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 20, levelDepend: 1 },
    280: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 1, overHit: true, requires: { weaponsAllowed: 1024 } },
    281: { skillType: DAMAGE_EFFECT, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', ssBoost: 1, overHit: true, baseLandRate: 50, levelDepend: 1, requires: { weaponsAllowed: 1024 } },
    282: { skillType: EFFECT, trait: 'totem', effect: 'totem_spirit_puma', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { pDefMul: 0.8, pAtkSpdMul: 1.25, pEvasionRateAdd: 3 } },
    283: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    285: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 27, statsByLevel: { gainMp: [22, 24, 28, 29, 31, 32, 38, 39, 41, 42, 48, 49, 50, 52, 53, 59, 61, 62, 64, 66, 72, 73, 75, 76, 78, 79, 81] } },
    286: { skillType: AGGRO_DAMAGE, trait: 'derangement', target: 'enemy', sourceTarget: 'aura', radiusByLevel: [500, 700, 900], ssBoost: 0, magicLevelByLevel: [43, 55, 60] },
    287: { skillType: EFFECT, trait: 'buff', effect: 'lionheart', effectType: 'buff', target: 'self', baseLandRate: 100, statsByLevel: { stunVuln: [0.6, 0.4, 0.2], rootVuln: [0.6, 0.4, 0.2], sleepVuln: [0.6, 0.4, 0.2], paralyzeVuln: [0.6, 0.4, 0.2] } },
    289: { skillType: DRAIN, trait: 'dark', target: 'enemy', ssBoost: 1, absorbPart: 0.8, baseLandRate: 92, magicLevelByLevel: [40, 43, 46, 49, 52, 55, 58, 60, 62, 64, 66, 68, 70, 72, 74], castRange: 600, effectRange: 1100 },
    290: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 14, condition: { actorHpPercentAtMost: 30 }, statsByLevel: { pAtkAdd: [32.9, 39.4, 46.6, 54.6, 63.3, 72.7, 79.3, 86.1, 93.1, 100.2, 107.5, 114.8, 122.1, 129.3] } },
    291: { skillType: PASSIVE, trait: 'passive', target: 'self', condition: { actorHpPercentAtMost: 30 }, statsByLevel: { pDefAdd: [116.9, 129.0, 141.6, 150.4, 159.3, 168.4, 177.7, 187.0, 196.5, 206.2, 215.8] } },
    293: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 20, requires: { weaponKinds: ['Weapon.GreatSword', 'Weapon.BigBlunt'] }, statsByLevel: { pAtkAdd: [4.5, 7.3, 10.7, 15.1, 20.5, 27.1, 32.9, 39.4, 46.6, 54.6, 63.3, 72.7, 79.3, 86.6, 93.1, 100.2, 107.5, 114.8, 122.1, 129.3], pAccuracyCombatAdd: [3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3] } },
    292: { skillType: EFFECT, trait: 'totem', effect: 'totem_spirit_bison', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPoints: 624, conditionalStats: [{ condition: { actorHpPercentAtMost: 60 }, stats: { pAtkMul: 1.125, pCritRateAdd: 200 } }] },
    294: { skillType: PASSIVE, trait: 'passive', target: 'self', condition: { night: true }, stats: { pAccuracyCombatAdd: 3 } },
    295: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 1, stats: { fallMul: 0.6 } },
    297: { skillType: EFFECT, trait: 'buff', effect: 'duelist_spirit', effectType: 'buff', target: 'self', baseLandRate: 100, requires: { weaponsAllowed: 512, itemKind: 'Dual Sword' }, statsByLevel: { pAtkSpdMul: [1.08, 1.12] } },
    298: { skillType: EFFECT, trait: 'totem', effect: 'totem_spirit_rabbit', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPoints: 582, stats: { pAtkMul: 0.7, pEvasionRateAdd: 12, runSpdMul: 1.3 } },
    303: { skillType: EFFECT, trait: 'buff', effect: 'soul_of_sagittarius', effectType: 'buff', target: 'self', baseLandRate: 100, statsByLevel: { maxMpMul: [1.1, 1.15, 1.2, 1.25] } },
    304: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_vitality', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { maxHpMul: 1.3 } },
    305: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_vengeance', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { reflectDam: 20 } },
    306: { ...SONG_DANCE, skillType: EFFECT, trait: 'fire', effect: 'song_of_flame_guard', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { fireVuln: 0.7 } },
    307: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'water', effect: 'dance_of_aqua_guard', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { waterVuln: 0.7 } },
    308: { ...SONG_DANCE, skillType: EFFECT, trait: 'wind', effect: 'song_of_storm_guard', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { windVuln: 0.7 } },
    309: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'earth', effect: 'dance_of_earth_guard', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { earthVuln: 0.7 } },
    310: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'buff', effect: 'dance_of_vampire', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { absorbDam: 8 } },
    311: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'buff', effect: 'dance_of_protection', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, durationMs: 120000, stats: { fallMul: 0.7 } },
    288: { skillType: EFFECT, trait: 'buff', effect: 'guard_stance', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsumeByLevel: [8, 10, 12, 13], toggleMpPerLevel: true, toggleMpConsume: 1, toggleIntervalMs: 3000, statsByLevel: { pDefAdd: [121.8, 161.1, 212.1, 256.5], rShldMul: [1.5, 1.5, 1.5, 1.5] } },
    284: { skillType: DAMAGE, trait: 'wind', target: 'enemy', ssBoost: 1, requires: { weaponsAllowed: 1024, charges: 2, condition: 128, conditionValue: 2 } },
    299: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    301: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    302: { skillType: SPOIL, trait: 'spoil', target: 'enemy', sourceTarget: 'area', radius: 200, ssBoost: 0, levelDepend: 1, magicLevelByLevel: [28, 36, 43, 49, 55, 62, 66, 70, 74], castRange: 40, effectRange: 400 },
    296: { skillType: EFFECT, trait: 'buff', effect: 'chameleon_rest', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 9, toggleMpConsume: 6, toggleIntervalMs: 3000, stats: { relaxing: true, silentMoving: true } },
    312: { skillType: EFFECT, trait: 'buff', effect: 'vicious_stance', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsumeByLevel: [4, 5, 5, 6, 7, 7, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 13, 14, 14], toggleMpPerLevel: true, toggleMpConsume: 0.4, toggleIntervalMs: 3000, statsByLevel: { pCritDamageAdd: [35, 48, 64, 84, 109, 139, 166, 196, 229, 266, 306, 349, 379, 410, 443, 475, 509, 542, 576, 609] } },
    313: { skillType: EFFECT, trait: 'buff', effect: 'snipe', effectType: 'buff', target: 'self', baseLandRate: 100, durationMs: 120000, condition: { actorStanding: true }, stats: { pCritRateMul: 1.2, immobile: true }, statsByLevel: { pAtkAdd: [110, 119, 129, 138, 148, 158, 167, 177], pAccuracyCombatAdd: [1, 3, 3, 3, 3, 3, 3, 3] } },
    314: { skillType: FATAL, trait: 'bow', target: 'enemy', ssBoost: 1, magicLevelByLevel: [59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74], hitTime: 3000, coolTime: 1000, reuseTime: 20000, requires: { weaponsAllowed: 32 }, castRange: 900, effectRange: 1400 },
    315: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, overHit: true, requires: { weaponsAllowed: 18432 }, castRange: 40, effectRange: 400 },
    316: { skillType: PASSIVE, trait: 'passive', target: 'self', requires: { shield: true }, stats: { shieldDefAngle: 360 } },
    317: { skillType: EFFECT, trait: 'buff', effect: 'focus_attack', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 7, toggleMpConsume: 7, toggleIntervalMs: 2000, requires: { weaponsAllowed: 64 }, stats: { pAccuracyCombatAdd: 5, hitMainTarget: true } },
    318: { skillType: EFFECT, trait: 'buff', effect: 'aegis_stance', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 9, toggleMpConsume: 9, toggleIntervalMs: 2000, stats: { shieldDefAngle: 360, sDefMul: 0.6 } },
    322: { skillType: EFFECT, trait: 'buff', effect: 'shield_fortress', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsumeByLevel: [12, 13, 13, 13, 14, 14], toggleMpPerLevel: true, toggleMpConsume: 0.4, toggleIntervalMs: 3000, requires: { weaponsAllowed: 1048576, itemKind: 'shield', shield: true }, statsByLevel: { sDefAdd: [446, 468, 491, 514, 537, 560] } },
    328: { skillType: PASSIVE, trait: 'wisdom', target: 'self', stats: { rootVuln: 0.8, sleepVuln: 0.8, derangementVuln: 0.8 } },
    329: { skillType: PASSIVE, trait: 'health', target: 'self', stats: { bleedVuln: 0.8, poisonVuln: 0.8 } },
    330: { skillType: PASSIVE, trait: 'skill_mastery', target: 'self', stats: { skillMastery: 2 } },
    331: { skillType: PASSIVE, trait: 'skill_mastery', target: 'self', stats: { skillMastery: 2 } },
    334: { skillType: EFFECT, trait: 'skill_mastery', effect: 'focus_skill_mastery', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 36, toggleMpPerLevel: true, toggleMpConsume: 1, toggleIntervalMs: 3000, stats: { skillMasteryMul: 2 } },
    335: { skillType: EFFECT, trait: 'fortitude', effect: 'fortitude', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 35, toggleMpPerLevel: true, toggleMpConsume: 0.5, toggleIntervalMs: 3000, stats: { paralyzeVuln: 0.7, stunVuln: 0.7 } },
    336: { skillType: EFFECT, trait: 'arcane_wisdom', effect: 'arcane_wisdom', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 36, toggleHpConsume: 50, toggleIntervalMs: 3000, stats: { castSpdMul: 0.9, magicalMpConsumeMul: 0.7 } },
    337: { skillType: EFFECT, trait: 'arcane_power', effect: 'arcane_power', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 36, toggleHpConsume: 50, toggleIntervalMs: 3000, stats: { mAtkMul: 1.3, magicalMpConsumeMul: 1.1 } },
    338: { skillType: EFFECT, trait: 'arcane_agility', effect: 'arcane_agility', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 36, toggleHpConsume: 50, toggleIntervalMs: 3000, stats: { castSpdMul: 1.2, mReuseMul: 0.9, magicalMpConsumeMul: 1.1 } },
    339: { skillType: EFFECT, trait: 'parry_stance', effect: 'parry_stance', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 36, toggleMpPerLevel: true, toggleMpConsume: 0.5, toggleIntervalMs: 3000, stats: { pDefMul: 1.25, mDefMul: 1.25, pAtkSpdMul: 0.8, runSpdMul: 0.9, pAccuracyCombatAdd: -4 } },
    340: { skillType: EFFECT, trait: 'riposte_stance', effect: 'riposte_stance', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsume: 35, toggleMpPerLevel: true, toggleMpConsume: 0.5, toggleIntervalMs: 3000, stats: { reflectDam: 30, reflectSkillPhysic: 30, reflectSkillMagic: 30, pAtkSpdMul: 0.8, runSpdMul: 0.9, pAccuracyCombatAdd: -4 } },
    341: { skillType: HEAL_PERCENT, trait: 'heal', effect: 'touch_of_life', effectType: 'buff', target: 'friendly', ssBoost: 0, healPower: 50, durationMs: 120000, castRange: 40, effectRange: 400, reuseTime: 1200000, hitTime: 1800, hot: { count: 40, intervalMs: 3000, heal: 150 }, stats: { gainHpMul: 1.3, cancelVuln: 0.4, debuffVuln: 0.7 } },
    342: { skillType: CANCEL, trait: 'debuff', effect: 'touch_of_death', effectType: 'debuff', target: 'enemy', baseLandRate: 40, magicLevel: 78, levelDepend: 1, durationMs: 120000, castRange: 40, effectRange: 400, reuseTime: 1200000, hitTime: 1800, negateStats: ['BUFF', 'DEBUFF', 'PARALYZE', 'STUN', 'SLEEP', 'FEAR', 'CONFUSION', 'HEAL_PERCENT', 'POISON', 'BLEED', 'MUTE', 'WEAKNESS'], maxCancelled: 0, condition: { actorHpPercentAtMost: 75 }, stats: { maxCpMul: 0.1, debuffVuln: 1.3, gainHpMul: 0.7 } },
    343: { skillType: DAMAGE, trait: 'bow', target: 'enemy', ssBoost: 1, overHit: true, magicLevel: 76, lethal: { sourceFormula: true }, requires: { weaponsAllowed: 32 }, castRange: 900, effectRange: 1400 },
    344: { skillType: BLOW, trait: 'dagger', target: 'enemy', ssBoost: 1, magicLevel: 76, lethal: { sourceFormula: true }, requires: { weaponsAllowed: 16 } },
    355: { skillType: EFFECT, trait: 'buff', effect: 'dagger_focus', effectType: 'buff', target: 'self', baseLandRate: 100, requires: { weaponsAllowed: 16 }, stats: { pCritRateMul: 0.7, blowRateMul: 1.6 }, situationalStats: [{ position: 'front', requires: { weaponKinds: ['Weapon.Knife'] }, stats: { pCritDamageMul: 0.7 } }, { position: 'behind', requires: { weaponKinds: ['Weapon.Knife'] }, stats: { pCritDamageMul: 1.9 } }] },
    356: { skillType: EFFECT, trait: 'buff', effect: 'dagger_focus', effectType: 'buff', target: 'self', baseLandRate: 100, requires: { weaponsAllowed: 16 }, situationalStats: [{ position: 'front', requires: { weaponKinds: ['Weapon.Knife'] }, stats: { pCritRateMul: 0.7 } }, { position: 'front', stats: { blowRateMul: 0.7 } }, { position: 'side', requires: { weaponKinds: ['Weapon.Knife'] }, stats: { pCritRateMul: 1.3 } }, { position: 'side', stats: { blowRateMul: 1.3 } }, { position: 'behind', requires: { weaponKinds: ['Weapon.Knife'] }, stats: { pCritRateMul: 1.6 } }, { position: 'behind', stats: { blowRateMul: 1.6 } }] },
    357: { skillType: EFFECT, trait: 'buff', effect: 'dagger_focus', effectType: 'buff', target: 'self', baseLandRate: 100, requires: { weaponsAllowed: 16 }, situationalStats: [{ position: 'front', requires: { weaponKinds: ['Weapon.Knife'] }, stats: { pCritDamageMul: 0.7 } }, { position: 'side', requires: { weaponKinds: ['Weapon.Knife'] }, stats: { pCritDamageMul: 1.3 } }, { position: 'behind', requires: { weaponKinds: ['Weapon.Knife'] }, stats: { pCritDamageMul: 1.6 } }] },
    358: { skillType: AGGRO_REDUCE_CHAR, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', baseLandRate: 40, levelDepend: 1, magicLevel: 77, durationMs: 9000, requires: { weaponsAllowed: 16 }, turnBack: true },
    345: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, baseCritRate: 15, hpConsume: 50, mpConsume: 5, reuseTime: 1000, hitTime: 1000, castRange: 600, effectRange: 1000, chargeOnUse: 1, maxCharges: 7, requires: { weaponsAllowed: 512 } },
    346: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, baseCritRate: 15, hpConsume: 50, mpConsume: 5, reuseTime: 1000, hitTime: 1000, castRange: 600, effectRange: 1000, chargeOnUse: 1, maxCharges: 7, requires: { weaponsAllowed: 1024 } },
    359: { skillType: EFFECT, trait: 'detect_weakness', effect: 'detect_weakness', effectType: 'buff', target: 'self', baseLandRate: 100, mpConsume: 70, reuseTime: 10000, hitTime: 2000, durationMs: 600000, aggroPoints: 666, stats: { 'pAtk-insects': 1.5, 'pAtk-plants': 1.5, 'pAtk-animals': 1.5 } },
    360: { skillType: EFFECT, trait: 'detect_weakness', effect: 'detect_weakness', effectType: 'buff', target: 'self', baseLandRate: 100, mpConsume: 71, reuseTime: 10000, hitTime: 2000, durationMs: 600000, aggroPoints: 669, stats: { 'pAtk-monsters': 1.5, 'pAtk-dragons': 1.5, 'pAtk-giants': 1.5, 'pAtk-mcreatures': 1.5 } },
    361: { skillType: DAMAGE_EFFECT, trait: 'physical', effectTrait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', sourceTarget: 'area', radius: 150, ssBoost: 1, baseCritRate: 15, baseLandRate: 40, levelDepend: 1, magicLevel: 77, power: 1973, mpConsume: 65, hpConsume: 254, durationMs: 9000, reuseTime: 30000, hitTime: 4000, castRange: 500, effectRange: 1000, overHit: true, removeTarget: true, requires: { weaponsAllowed: 64 }, stats: { pDefMul: 0.7, mDefMul: 0.7 } },
    347: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'aura', radius: 150, ssBoost: 1, overHit: true, baseCritRate: 15, magicLevel: 78, power: 4040, mpConsume: 87, hpConsume: 340, reuseTime: 30000, hitTime: 1800, removeTarget: true, requires: { weaponsAllowed: 64 } },
    348: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, baseCritRate: 15, magicLevel: 76, power: 5, mpConsume: 70, reuseTime: 30000, hitTime: 1800, castRange: 40, effectRange: 400, spoilOnHit: true, requires: { weaponsAllowed: 16392 } },
    362: { skillType: DAMAGE_EFFECT, trait: 'physical', effectTrait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseCritRate: 15, baseLandRate: 40, levelDepend: 1, magicLevel: 77, power: 1973, mpConsume: 65, hpConsume: 254, durationMs: 9000, reuseTime: 15000, hitTime: 2000, castRange: 40, effectRange: 400, overHit: true, requires: { weaponsAllowed: 18444 }, stats: { pDefMul: 0.7, mDefMul: 0.7 } },
    349: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_renewal', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { mReuseMul: 0.7, pReuseMul: 0.7, magicalMpConsumeMul: 0.95, physicalMpConsumeMul: 0.95 } },
    363: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_meditation', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { regMp: 1.2, magicalMpConsumeMul: 0.9 } },
    364: { ...SONG_DANCE, skillType: EFFECT, trait: 'buff', effect: 'song_of_champion', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { pReuseMul: 0.7, physicalMpConsumeMul: 0.8 } },
    365: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'buff', effect: 'dance_of_siren', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { mCritRateMul: 3 } },
    366: { ...DUAL_SWORD_DANCE, skillType: EFFECT, trait: 'buff', effect: 'dance_of_shadow', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { runSpdMul: 0.5, silentMoving: true } },
    367: { skillType: EFFECT, trait: 'paralyze', effect: 'petrification', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 150, baseLandRate: 40, magicLevel: 77, levelDepend: 1, mpConsume: 105, hitTime: 2000, reuseTime: 120000, durationMs: 30000, stackFamily: 'turn_stone', stackOrder: 30, requires: { weaponsAllowed: 512 } },
    350: { skillType: EFFECT, trait: 'buff', effect: 'physical_mirror', effectType: 'buff', target: 'self', baseLandRate: 100, requires: { weaponsAllowed: 1048576, itemKind: 'shield', shield: true }, stats: { reflectSkillPhysic: 30, reflectSkillMagic: 10 } },
    351: { skillType: EFFECT, trait: 'buff', effect: 'magical_mirror', effectType: 'buff', target: 'self', baseLandRate: 100, requires: { weaponsAllowed: 1048576, itemKind: 'shield', shield: true }, stats: { reflectSkillMagic: 30, reflectSkillPhysic: 10 } },
    352: { skillType: EFFECT, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', baseLandRate: 80, magicLevel: 77, durationMs: 3000, castRange: 40, effectRange: 400, reuseTime: 10000, hitTime: 1000, removeTarget: true, requires: { weaponsAllowed: 1048576, itemKind: 'shield', shield: true }, stats: { stunned: true } },
    353: { skillType: EFFECT, trait: 'mute', effect: 'physical_mute', effectType: 'debuff', target: 'enemy', baseLandRate: 40, magicLevel: 77, durationMs: 120000, castRange: 40, effectRange: 400, reuseTime: 60000, hitTime: 2000, removeTarget: true, requires: { weaponsAllowed: 1048576, itemKind: 'shield', shield: true }, stats: { physicalMute: true } },
    368: { skillType: AGGRO_DAMAGE, trait: 'derangement', target: 'enemy', sourceTarget: 'aura', radius: 80, ssBoost: 0, hitTime: 1000, reuseTime: 1800000, requires: { weaponsAllowed: 1048576, itemKind: 'shield', shield: true }, selfEffect: { effect: 'vengeance', effectType: 'buff', trait: 'buff', durationMs: 30000, stats: { pDefAdd: 5400, mDefAdd: 4050, immobile: true } } },
    369: { skillType: DAMAGE, trait: 'bow', target: 'enemy', ssBoost: 1, overHit: true, power: 2020, mpConsume: 130, hitTime: 4000, reuseTime: 300000, castRange: 900, effectRange: 1400, requires: { weaponsAllowed: 32 }, selfEffect: { effect: 'evade_shot', effectType: 'buff', trait: 'buff', durationMs: 30000, stats: { pEvasionRateAdd: 6 } } },
    354: { skillType: DAMAGE_EFFECT, trait: 'slow', effect: 'hamstring_shot', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 40, magicLevel: 77, requires: { weaponsAllowed: 32 }, castRange: 900, effectRange: 1400, stats: { runSpdMul: 0.5 } },
    1336: { skillType: EFFECT, trait: 'mute', effect: 'curse_of_doom', effectType: 'debuff', target: 'enemy', baseLandRate: 80, magicLevel: 77, castRange: 600, effectRange: 1100, stats: { magicMute: true, physicalMute: true } },
    1337: { skillType: EFFECT, trait: 'debuff', effect: 'curse_of_abyss', effectType: 'debuff', target: 'enemy', baseLandRate: 80, magicLevel: 78, castRange: 600, effectRange: 1100, stats: { runSpdMul: 0.9, pEvasionRateAdd: -6, pDefMul: 0.7, mAtkMul: 0.7, castSpdMul: 0.8, mCritRateMul: 0.7 } },
    1338: { skillType: EFFECT, trait: 'debuff', effect: 'arcane_chaos', effectType: 'debuff', target: 'enemy', durationMs: 30000, baseLandRate: 40, magicLevel: 78, castRange: 600, effectRange: 1100, manaDot: { count: 6, intervalMs: 5000, damage: 24 }, stats: { cancelVuln: 1.3, magicalMpConsumeMul: 1.3, physicalMpConsumeMul: 1.1, debuffVuln: 1.3 } },
    1339: { skillType: DAMAGE_EFFECT, trait: 'fire', effect: 'fire_vortex', effectType: 'debuff', target: 'enemy', durationMs: 30000, ssBoost: 1, overHit: true, baseLandRate: 80, magicLevel: 77, castRange: 900, effectRange: 1400, manaDot: { count: 6, intervalMs: 5000, damage: 12 }, stats: { runSpdMul: 0.9, pAtkSpdMul: 0.7, castSpdMul: 0.9, fireVuln: 1.2 } },
    1340: { skillType: DAMAGE_EFFECT, trait: 'water', effect: 'ice_vortex', effectType: 'debuff', target: 'enemy', durationMs: 30000, ssBoost: 1, overHit: true, baseLandRate: 80, magicLevel: 77, castRange: 900, effectRange: 1400, manaDot: { count: 6, intervalMs: 5000, damage: 12 }, stats: { runSpdMul: 0.7, pAtkSpdMul: 0.9, castSpdMul: 0.9, waterVuln: 1.2 } },
    1341: { skillType: DAMAGE_EFFECT, trait: 'wind', effect: 'wind_vortex', effectType: 'debuff', target: 'enemy', durationMs: 30000, ssBoost: 1, overHit: true, baseLandRate: 80, magicLevel: 77, castRange: 900, effectRange: 1400, manaDot: { count: 6, intervalMs: 5000, damage: 12 }, stats: { runSpdMul: 0.9, pAtkSpdMul: 0.9, castSpdMul: 0.7, windVuln: 1.2 } },
    1342: { skillType: DAMAGE_EFFECT, trait: 'holy', effect: 'light_vortex', effectType: 'debuff', target: 'enemy', durationMs: 30000, ssBoost: 1, overHit: true, baseLandRate: 80, magicLevel: 76, castRange: 900, effectRange: 1400, manaDot: { count: 6, intervalMs: 5000, damage: 12 }, stats: { pAccuracyCombatAdd: -6, holyVuln: 1.3 } },
    1343: { skillType: DRAIN, trait: 'dark', effect: 'dark_vortex', effectType: 'debuff', target: 'enemy', durationMs: 30000, ssBoost: 1, overHit: true, baseLandRate: 80, magicLevel: 76, castRange: 900, effectRange: 1400, absorbPart: 0.7, manaDot: { count: 6, intervalMs: 5000, damage: 12 }, stats: { darkVuln: 1.3 } },
    1335: { skillType: BALANCE_LIFE, trait: 'heal', target: 'party', radius: 1000, ssBoost: 0 },
    1344: { skillType: BANE, trait: 'warrior_bane', target: 'enemy', sourceTarget: 'aura', radius: 300, baseLandRate: 40, magicLevel: 77, baneStackFamilies: ['SpeedUp', 'pAtkSpeedUp'] },
    1345: { skillType: BANE, trait: 'mage_bane', target: 'enemy', sourceTarget: 'aura', radius: 300, baseLandRate: 40, magicLevel: 78, baneStackFamilies: ['mAtk', 'mAtkSpeedUp'] },
    1346: { skillType: EFFECT, trait: 'buff', effect: 'warrior_servitor', effectType: 'buff', target: 'pet', baseLandRate: 100, stats: { pDefMul: 1.2, pAccuracyCombatAdd: 4, pAtkMul: 1.1, pAtkSpdMul: 1.2, maxHpMul: 1.2, regHpMul: 1.2, runSpdMul: 0.9, debuffVuln: 0.9 } },
    1347: { skillType: EFFECT, trait: 'buff', effect: 'wizard_servitor', effectType: 'buff', target: 'pet', baseLandRate: 100, stats: { regMpMul: 1.2, mDefMul: 1.2, mCritRateMul: 2, mAtkMul: 1.2, castSpdMul: 1.2, runSpdMul: 0.8, debuffVuln: 0.9 } },
    1348: { skillType: EFFECT, trait: 'buff', effect: 'assassin_servitor', effectType: 'buff', target: 'pet', baseLandRate: 100, stats: { pAccuracyCombatAdd: 4, pEvasionRateAdd: 4, pAtkSpdMul: 1.2, absorbDam: 5, debuffVuln: 0.9 }, situationalStats: [{ position: 'behind', stats: { pCritDamageMul: 1.2, pCritRateMul: 1.2 } }] },
    1349: { skillType: EFFECT, trait: 'buff', effect: 'final_servitor', effectType: 'buff', target: 'pet', baseLandRate: 100, stats: { pCritRateMul: 1.2, pCritDamageMul: 1.2, pAtkMul: 1.1, pAtkSpdMul: 1.2, maxHpMul: 1.2, runSpdMul: 0.8, pAccuracyCombatAdd: 4, pDefMul: 1.2, mDefMul: 1.2, mAtkMul: 1.2, castSpdMul: 1.2, debuffVuln: 0.8 } },
    1350: { skillType: BANE, trait: 'warrior_bane', target: 'enemy', baseLandRate: 80, magicLevel: 76, castRange: 600, effectRange: 1100, baneStackFamilies: ['SpeedUp', 'pAtkSpeedUp'] },
    1351: { skillType: BANE, trait: 'mage_bane', target: 'enemy', baseLandRate: 80, magicLevel: 77, castRange: 600, effectRange: 1100, baneStackFamilies: ['mAtk', 'mAtkSpeedUp'] },
    1363: { skillType: HEAL_PERCENT, trait: 'buff', effect: 'chant_of_victory', effectType: 'buff', target: 'party', radius: 1000, ssBoost: 0, stats: { pAtkMul: 1.1, pDefMul: 1.2, pAccuracyCombatAdd: 4, pAtkSpdMul: 1.2, pCritRateMul: 1.2, pCritDamageMul: 1.2, castSpdMul: 1.2, mAtkMul: 1.2, mDefMul: 1.2, runSpdMul: 0.8, maxHpMul: 1.2, debuffVuln: 0.8 } },
    1352: { skillType: EFFECT, trait: 'buff', effect: 'elemental_protection', effectType: 'buff', target: 'friendly', baseLandRate: 100, stats: { waterVuln: 0.8, fireVuln: 0.7, windVuln: 0.8, earthVuln: 0.8 } },
    1353: { skillType: EFFECT, trait: 'buff', effect: 'divine_protection', effectType: 'buff', target: 'friendly', baseLandRate: 100, stats: { darkVuln: 0.7 } },
    1354: { skillType: EFFECT, trait: 'buff', effect: 'arcane_protection', effectType: 'buff', target: 'friendly', baseLandRate: 100, stats: { cancelVuln: 0.7, debuffVuln: 0.8 } },
    1355: { skillType: EFFECT, trait: 'buff', effect: 'prophecy_of_water', effectType: 'buff', target: 'friendly', baseLandRate: 100, stats: { mAtkMul: 1.2, mDefMul: 1.2, castSpdMul: 1.2, mCritRateMul: 2, regMpMul: 1.2, runSpdMul: 0.8, debuffVuln: 0.9 } },
    1356: { skillType: EFFECT, trait: 'buff', effect: 'prophecy_of_fire', effectType: 'buff', target: 'friendly', baseLandRate: 100, stats: { pAtkMul: 1.1, pDefMul: 1.2, pAccuracyCombatAdd: 4, pAtkSpdMul: 1.2, runSpdMul: 0.9, maxHpMul: 1.2, regHpMul: 1.2, debuffVuln: 0.9 } },
    1357: { skillType: EFFECT, trait: 'buff', effect: 'prophecy_of_wind', effectType: 'buff', target: 'friendly', baseLandRate: 100, stats: { absorbDam: 5, pAccuracyCombatAdd: 4, pEvasionRateAdd: 4, pAtkSpdMul: 1.2, debuffVuln: 0.9 }, situationalStats: [{ position: 'behind', stats: { pCritDamageMul: 1.2, pCritRateMul: 1.2 } }] },
    1358: { skillType: EFFECT, trait: 'debuff', effect: 'block_shield', effectType: 'debuff', target: 'enemy', baseLandRate: 80, magicLevel: 77, castRange: 600, effectRange: 1100, stats: { pDefMul: 0.9 } },
    1359: { skillType: EFFECT, trait: 'debuff', effect: 'block_wind_walk', effectType: 'debuff', target: 'enemy', baseLandRate: 80, magicLevel: 77, castRange: 600, effectRange: 1100, stats: { runSpdMul: 0.9 } },
    1360: { skillType: EFFECT, trait: 'debuff', effect: 'mass_block_shield', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, magicLevel: 77, stats: { pDefMul: 0.9 } },
    1361: { skillType: EFFECT, trait: 'debuff', effect: 'mass_block_wind_walk', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, magicLevel: 78, stats: { runSpdMul: 0.9 } },
    1362: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_spirit', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, stats: { cancelVuln: 0.7, debuffVuln: 0.8 } },
    1364: { skillType: EFFECT, trait: 'buff', effect: 'eye_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, baseLandRate: 100, stats: { pCritDamageMul: 1.5 } },
    1365: { skillType: EFFECT, trait: 'buff', effect: 'soul_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, baseLandRate: 100, stats: { mAtkMul: 1.75 } },
    323: { skillType: CREATE_ITEM, trait: 'craft', target: 'self', ssBoost: 0, itemConsumeId: 1461, itemConsumeCount: 1, createItemId: 1344, createItemCount: 450 },
    324: { skillType: CREATE_ITEM, trait: 'craft', target: 'self', ssBoost: 0, itemConsumeId: 1462, itemConsumeCount: 1, createItemId: 1345, createItemCount: 650 },
    321: { skillType: BLOW, trait: 'dagger', target: 'enemy', ssBoost: 1, blowChance: 50, requires: { weaponsAllowed: 16, condition: 16 }, selfEffect: { durationMs: 15000, stackFamily: 'speed_up_special', stackOrder: 1, effect: 'blinding_blow_speed', effectType: 'buff', trait: 'buff', stats: { runSpdAdd: 40 } } },
    320: { skillType: COMBAT_POINT_DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'area', radius: 80, ssBoost: 0, requires: { weaponsAllowed: 64 }, cpDamagePercentByLevel: [7, 10, 12, 15, 17, 20, 22, 25, 27, 30] },
    319: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 2, requires: { armorKind: 'Armor.Light' }, statsByLevel: { runSpdAdd: [5, 10], pAccuracyCombatAdd: [2, 3] } },
    1010: { skillType: EFFECT, trait: 'buff', effect: 'soul_shield', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { pDefMul: [1.08, 1.12, 1.15] } },
    1040: { skillType: EFFECT, trait: 'buff', effect: 'shield', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { pDefMul: [1.08, 1.12, 1.15] } },
    1068: { skillType: EFFECT, trait: 'buff', effect: 'might', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { pAtkMul: [1.08, 1.12, 1.15] } },
    1011: { skillType: HEAL, trait: 'heal', target: 'friendly', ssBoost: 0 },
    1012: { skillType: CLEANSE, trait: 'poison', target: 'friendly', maxLevel: 3, cleanse: [{ category: 'poison', maxLevelByLevel: [3, 7, 9] }] },
    1013: { skillType: MANA_RECHARGE, trait: 'mana', target: 'friendly', ssBoost: 0 },
    1015: { skillType: HEAL, trait: 'heal', target: 'friendly', ssBoost: 0 },
    1016: { skillType: RESURRECT, trait: 'resurrect', target: 'corpse_player', ssBoost: 0, castRange: 400, effectRange: 900, mpInitialConsumeByLevel: [12, 18, 25, 31, 36, 39, 42, 46, 48], aggroPointsByLevel: [121, 196, 290, 374, 460, 502, 542, 595, 624] },
    1018: { skillType: CLEANSE, trait: 'purify', target: 'friendly', maxLevel: 3, cleanse: [
        { category: 'poison', maxLevelByLevel: [3, 7, 9] },
        { category: 'bleed', maxLevelByLevel: [3, 7, 9] },
        { category: 'paralyze', maxLevelByLevel: [3, 7, 9] },
        { category: 'petrification', maxLevelByLevel: [3, 7, 9] }
    ] },
    1020: { skillType: HEAL_CLEANSE, trait: 'heal', target: 'friendly', maxLevel: 27, ssBoost: 0, healPowerByLevel: [
        440, 454, 467, 494, 508, 521, 548, 562, 575, 588, 602, 615, 627, 640,
        653, 665, 677, 689, 700, 711, 722, 733, 743, 753, 763, 772, 780
    ], cleanse: [
        { category: 'poison', maxLevelByLevel: [3, 3, 3, 3, 3, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 9] },
        { category: 'bleed', maxLevelByLevel: [3, 3, 3, 3, 3, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 9] }
    ] },
    1027: { skillType: HEAL, trait: 'heal', target: 'party', radius: 1000, ssBoost: 0 },
    1028: { skillType: DAMAGE, trait: 'holy', target: 'enemy', ssBoost: 1, undeadOnly: true },
    1031: { skillType: DAMAGE, trait: 'holy', target: 'enemy', ssBoost: 1, undeadOnly: true },
    1003: { skillType: EFFECT, trait: 'buff', effect: 'power_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, baseLandRate: 100, statsByLevel: { pAtkMul: [1.08, 1.12, 1.15] } },
    1004: { skillType: EFFECT, trait: 'buff', effect: 'wisdom_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, baseLandRate: 100, statsByLevel: { castSpdMul: [1.15, 1.23, 1.3] } },
    1005: { skillType: EFFECT, trait: 'buff', effect: 'blessing_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, baseLandRate: 100, statsByLevel: { pDefMul: [1.08, 1.12, 1.15] } },
    1002: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_flame', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { castSpdMul: [1.15, 1.23, 1.3] } },
    1006: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_fire', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { mDefMul: [1.15, 1.23, 1.3] } },
    1007: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_battle', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { pAtkMul: [1.08, 1.12, 1.15] } },
    1008: { skillType: EFFECT, trait: 'buff', effect: 'glory_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, baseLandRate: 100, statsByLevel: { mDefMul: [1.15, 1.23, 1.3] } },
    1009: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_shielding', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { pDefMul: [1.08, 1.12, 1.15] } },
    1032: { skillType: EFFECT, trait: 'buff', effect: 'invigor', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { bleedResist: [30, 40, 50] } },
    1033: { skillType: EFFECT, trait: 'buff', effect: 'resist_poison', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { poisonResist: [30, 40, 50] } },
    1034: { skillType: AGGRO_REMOVE, trait: 'derangement', target: 'enemy', ssBoost: 1, undeadOnly: true, baseLandRateByLevel: [30, 40, 50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150] },
    1035: { skillType: EFFECT, trait: 'buff', effect: 'mental_shield', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: {
        rootResist: [50, 60, 70, 80],
        sleepResist: [50, 60, 70, 80],
        mentalResist: [50, 60, 70, 80]
    } },
    1036: { skillType: EFFECT, trait: 'buff', effect: 'magic_barrier', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { mDefMul: [1.23, 1.3] } },
    1042: { skillType: EFFECT, trait: 'paralyze', effect: 'paralyze', effectType: 'debuff', target: 'enemy', baseLandRate: 20, undeadOnly: true },
    1043: { skillType: EFFECT, trait: 'buff', effect: 'holy_weapon', effectType: 'buff', target: 'friendly', baseLandRate: 100, stats: { pAtkUndeadMul: 1.2 } },
    1044: { skillType: EFFECT, trait: 'buff', effect: 'regeneration', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { regHp: [1.1, 1.15, 1.2] } },
    1045: { skillType: EFFECT, trait: 'buff', effect: 'blessed_body', effectType: 'buff', target: 'friendly', stackFamily: 'MaxHPUp', stackOrderByLevel: [1.1, 1.15, 1.2, 1.25, 1.3, 1.35], maxLevel: 6, baseLandRate: 100, statsByLevel: { maxHpMul: [1.1, 1.15, 1.2, 1.25, 1.3, 1.35] } },
    1047: { skillType: EFFECT, trait: 'buff', effect: 'mana_regeneration', effectType: 'buff', target: 'self', baseLandRate: 100, statsByLevel: { regMpAdd: [1.72, 2.16, 2.74, 3.09] } },
    1048: { skillType: EFFECT, trait: 'buff', effect: 'blessed_soul', effectType: 'buff', target: 'friendly', maxLevel: 6, baseLandRate: 100, statsByLevel: { maxMpMul: [1.1, 1.15, 1.2, 1.25, 1.3, 1.35] } },
    1049: { skillType: AGGRO_REMOVE, trait: 'derangement', target: 'enemy', ssBoost: 1, undeadOnly: true, baseLandRate: 35 },
    1050: { skillType: RECALL, trait: 'recall', target: 'self', ssBoost: 0, mpInitialConsumeByLevel: [21, 31], hitTimeByLevel: [20000, 1500] },
    1056: { skillType: CANCEL, trait: 'cancel', target: 'enemy', ssBoost: 1, baseLandRate: 25, maxCancelled: 0 },
    1059: { skillType: EFFECT, trait: 'buff', effect: 'empower', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { mAtkMul: [1.55, 1.65, 1.75] } },
    1062: { skillType: EFFECT, trait: 'buff', effect: 'berserker_spirit', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: {
        mAtkMul: [1.1, 1.16],
        pAtkMul: [1.05, 1.08],
        pDefMul: [0.95, 0.92],
        mDefMul: [0.90, 0.84],
        castSpdMul: [1.05, 1.08],
        pAtkSpdMul: [1.05, 1.08],
        runSpdAdd: [5, 8]
    } },
    1064: { skillType: EFFECT, trait: 'derangement', effect: 'silence', effectType: 'debuff', target: 'enemy', baseLandRate: 80 },
    1069: { skillType: EFFECT, trait: 'sleep', effect: 'sleep', effectType: 'debuff', target: 'enemy', baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [23, 24, 25, 28, 29, 30, 33, 34, 35, 38, 39, 40, 42, 43, 44, 46, 47, 48, 50, 51, 52, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74], maxLevel: 42, power: 80, mpConsumeByLevel: [22, 22, 23, 25, 27, 27, 29, 30, 30, 34, 34, 35, 38, 38, 39, 42, 43, 44, 45, 47, 48, 49, 50, 52, 53, 54, 55, 55, 57, 58, 59, 60, 60, 62, 63, 64, 64, 65, 67, 67, 68, 69], hitTime: 2500, reuseTime: 6000, durationMs: 30000, castRange: 600, effectRange: 1100 },
    1071: { skillType: EFFECT, trait: 'water', effect: 'surrender_to_water', effectType: 'debuff', target: 'enemy', baseLandRate: 80, stats: { waterVuln: 1.3 } },
    1072: { skillType: EFFECT, trait: 'sleep', effect: 'sleep', effectType: 'debuff', target: 'enemy', sourceTarget: 'area', radius: 200, baseLandRate: 40, magicLevelByLevel: [44, 56, 62, 66, 70], castRange: 500, effectRange: 1000 },
    1073: { skillType: EFFECT, trait: 'buff', effect: 'kiss_of_eva', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { breath: [5, 7] } },
    1074: { skillType: EFFECT, trait: 'wind', effect: 'surrender_to_wind', effectType: 'debuff', target: 'enemy', baseLandRate: 80, stats: { windVuln: 1.3 } },
    1075: { skillType: AGGRO_REMOVE, trait: 'derangement', target: 'enemy', ssBoost: 1, baseLandRateByLevel: [30, 33, 37, 40, 43, 47, 50, 53, 57, 60, 63, 67, 70, 75, 80], castRange: 600, effectRange: 1100 },
    1077: { skillType: EFFECT, trait: 'buff', effect: 'focus', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { pCritRateMul: [1.2, 1.25, 1.3] } },
    1078: { skillType: EFFECT, trait: 'buff', effect: 'concentration', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { cancelAdd: [-18, -25, -36, -42, -48, -53] } },
    1083: { skillType: EFFECT, trait: 'fire', effect: 'surrender_to_fire', effectType: 'debuff', target: 'enemy', baseLandRate: 80, castRangeByLevel: [750, 750, 750, 900], effectRangeByLevel: [1250, 1250, 1250, 1400], statsByLevel: { fireVuln: [1.25, 1.25, 1.25, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3] } },
    1085: { skillType: EFFECT, trait: 'buff', effect: 'acumen', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { castSpdMul: [1.15, 1.23, 1.3] } },
    1086: { skillType: EFFECT, trait: 'buff', effect: 'haste', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { pAtkSpdMul: [1.15, 1.33] } },
    1087: { skillType: EFFECT, trait: 'buff', effect: 'agility', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { pEvasionRateAdd: [2, 3, 4] } },
    1090: { skillType: DRAIN, trait: 'dark', target: 'enemy', ssBoost: 1, absorbPart: 0.8, baseLandRate: 92 },
    1092: { skillType: EFFECT, trait: 'fear', effect: 'fear', effectType: 'debuff', target: 'enemy', baseLandRate: 40, levelDepend: 1, castRange: 600, effectRange: 1100 },
    1095: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'enemy', baseLandRate: 70, levelDepend: 1, magicLevelByLevel: [7, 14, 20, 40, 52], castRange: 600, effectRange: 1100, dot: { count: 10, intervalMs: 3000, damageByLevel: [8, 12, 18, 31, 38] } },
    1096: { skillType: EFFECT, trait: 'debuff', effect: 'seal_of_chaos', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, magicLevelByLevel: [30, 35, 40, 44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74], statsByLevel: { pAccuracyCombatAdd: [-12, -12, -13, -13, -13, -13, -13, -13, -13, -13, -13, -13, -13, -13, -13, -13] } },
    1097: { skillType: EFFECT, trait: 'sleep', effect: 'sleep', effectType: 'debuff', target: 'enemy', baseLandRate: 80 },
    1099: { skillType: EFFECT, trait: 'slow', effect: 'seal_of_slow', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, magicLevelByLevel: [35, 40, 44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74], statsByLevel: { runSpdMul: [0.7, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5] } },
    1100: { skillType: EFFECT, trait: 'fire', effect: 'chill_flame', effectType: 'debuff', target: 'enemy', baseLandRate: 70, dot: { count: 15, intervalMs: 1000, damageByLevel: [20, 30] } },
    1101: { skillType: EFFECT, trait: 'fire', effect: 'blaze_quake', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 35, magicLevelByLevel: [25, 35], dot: { count: 15, intervalMs: 1000, damageByLevel: [44, 60] } },
    1102: { skillType: EFFECT, trait: 'mana', effect: 'aura_sink', effectType: 'debuff', target: 'enemy', baseLandRate: 80, manaDot: { count: 10, intervalMs: 3000, damageByLevel: [4, 5, 7, 8, 10, 11] } },
    1104: { skillType: EFFECT, trait: 'debuff', effect: 'seal_of_winter', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, magicLevelByLevel: [40, 44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74], stackOrder: 3, stats: { pAtkSpdMul: 0.77 } },
    1105: { skillType: EFFECT, trait: 'confusion', effect: 'confusion', effectType: 'debuff', target: 'enemy', mobOnly: true },
    1107: { skillType: EFFECT, trait: 'fire', effect: 'frost_flame', effectType: 'debuff', target: 'enemy', baseLandRate: 70, dot: { count: 15, intervalMs: 1000, damageByLevel: [44, 60] } },
    1108: { skillType: EFFECT, trait: 'fire', effect: 'seal_of_flame', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 35, magicLevelByLevel: [48, 56, 68, 74], dot: { count: 15, intervalMs: 1000, damageByLevel: [77, 94, 108, 118] } },
    1111: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1126: { skillType: MANA_RECHARGE, trait: 'mana', target: 'pet', ssBoost: 0 },
    1127: { skillType: HEAL, trait: 'heal', target: 'pet', ssBoost: 0 },
    1128: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1129: { skillType: SUMMON, trait: 'summon', target: 'corpse_mob', ssBoost: 0 },
    1139: { skillType: EFFECT, trait: 'buff', effect: 'servitor_magic_shield', effectType: 'buff', target: 'pet', baseLandRate: 100, statsByLevel: { mDefMul: [1.23, 1.3] } },
    1140: { skillType: EFFECT, trait: 'buff', effect: 'servitor_physical_shield', effectType: 'buff', target: 'pet', baseLandRate: 100, statsByLevel: { pDefMul: [1.08, 1.12, 1.15] } },
    1141: { skillType: EFFECT, trait: 'buff', effect: 'servitor_haste', effectType: 'buff', target: 'pet', baseLandRate: 100, statsByLevel: { pAtkSpdMul: [1.15, 1.33] } },
    1144: { skillType: EFFECT, trait: 'buff', effect: 'servitor_wind_walk', effectType: 'buff', target: 'pet', baseLandRate: 100, statsByLevel: { runSpdAdd: [20, 33] } },
    1145: { skillType: EFFECT, trait: 'buff', effect: 'bright_servitor', effectType: 'buff', target: 'pet', baseLandRate: 100, statsByLevel: { mAtkMul: [1.55, 1.65, 1.75] } },
    1146: { skillType: EFFECT, trait: 'buff', effect: 'mighty_servitor', effectType: 'buff', target: 'pet', baseLandRate: 100, statsByLevel: { pAtkMul: [1.08, 1.12, 1.15] } },
    1147: { skillType: DRAIN, trait: 'dark', target: 'enemy', ssBoost: 1, absorbPart: 0.4, baseLandRate: 92 },
    1148: { skillType: DAMAGE, trait: 'dark', target: 'enemy', ssBoost: 1, baseLandRate: 92 },
    1151: { skillType: DRAIN, trait: 'dark', target: 'corpse_mob', ssBoost: 1, absorbAbsByLevel: [260, 299, 347, 384, 426, 467, 509, 541, 570, 592, 625, 647, 673, 701, 729, 758] },
    1154: { skillType: SUMMON, trait: 'summon', target: 'corpse_mob', ssBoost: 0 },
    1155: { skillType: DAMAGE, trait: 'magic', target: 'corpse_mob', sourceTarget: 'area', radius: 200, ssBoost: 1, baseLandRate: 92, castRange: 400, effectRange: 900 },
    1156: { skillType: AGGRO_REDUCE_CHAR, trait: 'derangement', target: 'enemy', ssBoost: 0, baseLandRate: 50, castRange: 400, effectRange: 900 },
    4025: { skillType: MANA_RECHARGE, trait: 'mana', target: 'friendly', ssBoost: 0 },
    4026: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 0 },
    4027: { skillType: HEAL, trait: 'heal', target: 'friendly', ssBoost: 0 },
    4260: { skillType: DRAIN, trait: 'dark', target: 'enemy', ssBoost: 1, absorbPart: 0.2, baseLandRate: 92, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRangeByLevel: [600, 750, 750, 900, 900, 900, 900, 900, 900, 900, 900, 900], effectRange: 1400 },
    4261: { skillType: DAMAGE, trait: 'magic', target: 'enemy', ssBoost: 1, baseLandRate: 92 },
    1157: { skillType: MANA_HEAL, trait: 'mana', target: 'self', ssBoost: 0, manaPowerByLevel: [22, 35, 47, 53, 61] },
    1159: { skillType: DEATH_LINK, trait: 'dark', target: 'enemy', ssBoost: 1, baseLandRate: 92 },
    1160: { skillType: EFFECT, trait: 'slow', effect: 'slow', effectType: 'debuff', target: 'enemy', baseLandRate: 80, statsByLevel: { runSpdMul: [0.7, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5] } },
    1163: { skillType: EFFECT, trait: 'confusion', effect: 'confusion', effectType: 'debuff', target: 'enemy', baseLandRate: 80, mobOnly: true, confusionMobOnly: true },
    1164: { skillType: EFFECT, trait: 'debuff', effect: 'curse_weakness', effectType: 'debuff', target: 'enemy', baseLandRate: 80, statsByLevel: { pAtkMul: [0.83, 0.8, 0.8, 0.8, 0.8, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77] } },
    // Playable poison chances follow Mobius C4 activateRate, separately from legacy power.
    1167: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'enemy', sourceTarget: 'area', radius: 200, baseLandRate: 35, magicLevelByLevel: [25, 35, 48, 56, 64, 74], levelDepend: 1, castRange: 500, effectRange: 1000, dot: { count: 10, intervalMs: 3000, damageByLevel: [18, 24, 31, 38, 44, 48] } },
    1168: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'enemy', baseLandRate: 70, levelDepend: 1, magicLevelByLevel: [7, 20, 30, 44, 52, 62, 72], dot: { count: 10, intervalMs: 3000, damageByLevel: [8, 18, 24, 31, 38, 44, 48] } },
    1169: { skillType: EFFECT, trait: 'fear', effect: 'fear', effectType: 'debuff', target: 'enemy', baseLandRate: 20 },
    1170: { skillType: EFFECT, trait: 'paralyze', effect: 'paralyze', effectType: 'debuff', target: 'enemy', baseLandRate: 20 },
    1171: { skillType: DAMAGE, trait: 'fire', target: 'enemy', sourceTarget: 'aura', radius: 200, ssBoost: 1, baseLandRate: 92, magicLevelByLevel: [38, 40, 42, 44, 46, 48, 50, 52, 54, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74] },
    1172: { skillType: DAMAGE, trait: 'fire', ssBoost: 1, baseLandRate: 92 },
    1174: { skillType: DAMAGE, trait: 'water', target: 'enemy', sourceTarget: 'front_area', radius: 200, ssBoost: 1, baseLandRate: 92, magicLevelByLevel: [50, 52, 54, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74], castRange: 40, effectRange: 400 },
    1175: { skillType: DAMAGE, trait: 'water', target: 'enemy', ssBoost: 1, baseLandRate: 92 },
    1176: { skillType: DAMAGE, trait: 'wind', target: 'enemy', sourceTarget: 'area', radius: 200, ssBoost: 1, baseLandRate: 92, magicLevelByLevel: [46, 48, 50, 52, 54, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74], castRange: 500, effectRange: 1000 },
    1178: { skillType: DAMAGE, trait: 'wind', target: 'enemy', ssBoost: 1, baseLandRate: 92 },
    1177: { skillType: DAMAGE, trait: 'wind', ssBoost: 1, baseLandRate: 92 },
    1181: { skillType: DAMAGE, trait: 'fire', target: 'enemy', sourceTarget: 'area', radius: 200, ssBoost: 1, baseLandRate: 92, magicLevelByLevel: [20, 25, 30], castRange: 500, effectRange: 1000 },
    1182: { skillType: EFFECT, trait: 'buff', effect: 'resist_aqua', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { waterVuln: [0.85, 0.77, 0.7] } },
    1183: { skillType: EFFECT, trait: 'water', effect: 'freezing_shackle', effectType: 'debuff', target: 'enemy', baseLandRate: 70, dot: { count: 15, intervalMs: 1000, damageByLevel: [77, 94, 108, 118] } },
    1184: { skillType: DAMAGE_EFFECT, trait: 'water', effect: 'ice_bolt', effectType: 'debuff', target: 'enemy', baseLandRate: 60, stats: { runSpdMul: 0.7 } },
    1189: { skillType: EFFECT, trait: 'buff', effect: 'resist_wind', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { windVuln: [0.85, 0.77, 0.7] } },
    1191: { skillType: EFFECT, trait: 'buff', effect: 'resist_fire', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { fireVuln: [0.85, 0.77, 0.7] } },
    1201: { skillType: EFFECT, trait: 'root', effect: 'root', effectType: 'debuff', target: 'enemy', maxLevel: 33, baseLandRate: 80 },
    1204: { skillType: EFFECT, trait: 'buff', effect: 'windWalk', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { runSpdAdd: [20, 33] } },
    1206: { skillType: EFFECT, trait: 'debuff', effect: 'wind_shackle', effectType: 'debuff', target: 'enemy', durationMsByLevel: [5000, 10000, 10000, 10000, 10000, 15000], maxLevel: 19, baseLandRate: 80, stackOrderByLevel: [1, 2, 2, 2, 2, 3], statsByLevel: { pAtkSpdMul: [0.83, 0.80, 0.80, 0.80, 0.80, 0.77] } },
    1208: { skillType: EFFECT, trait: 'root', effect: 'root', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, magicLevelByLevel: [25, 30, 35, 40, 44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74] },
    1209: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 35, magicLevelByLevel: [20, 30, 40, 52, 62, 70], levelDepend: 1, dot: { count: 10, intervalMs: 3000, damageByLevel: [18, 24, 31, 38, 44, 48] } },
    1210: { skillType: EFFECT, trait: 'debuff', effect: 'seal_of_gloom', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, magicLevelByLevel: [44, 52, 64, 72], manaDot: { count: 15, intervalMs: 1000, damageByLevel: [7, 8, 10, 12] } },
    1213: { skillType: EFFECT, trait: 'confusion', effect: 'confusion', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, magicLevelByLevel: [44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74], mobOnly: true },
    1216: { skillType: HEAL, trait: 'heal', target: 'self', ssBoost: 0 },
    1217: { skillType: HEAL, trait: 'heal', target: 'friendly', ssBoost: 0 },
    1218: { skillType: HEAL, trait: 'heal', target: 'friendly', ssBoost: 0 },
    1219: { skillType: HEAL, trait: 'heal', target: 'party', radius: 1000, ssBoost: 0 },
    1220: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 1, baseLandRate: 92 },
    1222: { skillType: EFFECT, trait: 'debuff', effect: 'curse_chaos', effectType: 'debuff', target: 'enemy', baseLandRate: 80, statsByLevel: { pAccuracyCombatAdd: [-12, -13, -13, -13, -13, -13, -13, -13, -13, -13, -13, -13, -13, -13, -13] } },
    1223: { skillType: EFFECT, trait: 'earth', effect: 'surrender_to_earth', effectType: 'debuff', target: 'enemy', baseLandRate: 80, castRangeByLevel: [750, 900], effectRangeByLevel: [1250, 1400], statsByLevel: { earthVuln: [1.25, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3] } },
    1224: { skillType: EFFECT, trait: 'poison', effect: 'surrender_to_poison', effectType: 'debuff', target: 'enemy', baseLandRate: 80, castRangeByLevel: [750, 750, 750, 900], effectRangeByLevel: [1250, 1250, 1250, 1400], statsByLevel: { poisonVuln: [1.25, 1.25, 1.25, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3] } },
    1225: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1226: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1227: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1228: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1230: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 1, baseLandRate: 92, castRange: 900, effectRange: 1400 },
    1231: { skillType: DAMAGE, trait: 'magic', target: 'enemy', ssBoost: 1, baseLandRate: 92, castRange: 150, effectRange: 650, selfEffect: { effect: 'aura_flare', effectType: 'debuff', trait: 'debuff', stats: { pvpMagicalDmg: 0.5 } } },
    1232: { skillType: EFFECT, trait: 'buff', effect: 'blazing_skin', effectType: 'buff', target: 'friendly', baseLandRate: 100, castRange: 400, effectRange: 900, aggroPointsByLevel: [379, 457, 532], statsByLevel: { reflectDam: [10, 15, 20] } },
    1233: { skillType: EFFECT, trait: 'earth', effect: 'decay', effectType: 'debuff', target: 'enemy', baseLandRate: 70, levelDepend: 1, castRange: 600, effectRange: 1100, dot: { count: 15, intervalMs: 1000, damageByLevel: [77, 94, 111, 128] } },
    1234: { skillType: DRAIN, trait: 'dark', target: 'enemy', ssBoost: 1, absorbPart: 0.4, baseLandRate: 92 },
    1235: { skillType: DAMAGE, trait: 'water', target: 'enemy', ssBoost: 1, baseLandRate: 92, castRange: 900, effectRange: 1400 },
    1236: { skillType: DAMAGE_EFFECT, trait: 'water', effect: 'frost_bolt', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 60, levelDepend: 1, castRange: 900, effectRange: 1400, stats: { runSpdMul: 0.7 } },
    1237: { skillType: DAMAGE_EFFECT, trait: 'water', effectTrait: 'bleed', effect: 'ice_dagger', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 50, levelDepend: 2, castRange: 900, effectRange: 1400, dot: { count: 4, intervalMs: 5000, damageByLevel: [22, 22, 22, 22, 27, 27, 27, 27, 27, 27, 27, 27, 27, 27, 27, 27, 27] } },
    1238: { skillType: EFFECT, trait: 'buff', effect: 'freezing_skin', effectType: 'buff', target: 'friendly', baseLandRate: 100, castRange: 400, effectRange: 900, aggroPointsByLevel: [379, 457, 532], statsByLevel: { reflectDam: [10, 15, 20] } },
    1239: { skillType: DAMAGE, trait: 'wind', target: 'enemy', ssBoost: 1, baseLandRate: 92, castRange: 900, effectRange: 1400 },
    1244: { skillType: EFFECT, trait: 'fire', effect: 'freezing_flame', effectType: 'debuff', target: 'enemy', baseLandRate: 70, levelDepend: 1, castRange: 900, effectRange: 1400, dot: { count: 15, intervalMs: 1000, damageByLevel: [77, 94, 108, 118] } },
    1245: { skillType: DRAIN, trait: 'magic', target: 'enemy', ssBoost: 1, absorbPart: 0.8, baseLandRate: 92 },
    1254: { skillType: RESURRECT, trait: 'resurrect', target: 'corpse_ally', sourceTarget: 'area', radius: 900, ssBoost: 0, mpInitialConsumeByLevel: [49, 54, 66, 72, 76, 89], aggroPointsByLevel: [290, 331, 417, 460, 481, 578] },
    1255: { skillType: RECALL, trait: 'recall', target: 'party', radius: 1000, ssBoost: 0, hitTimeByLevel: [20000, 3500], mpInitialConsumeByLevel: [52, 61] },
    1276: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1277: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1278: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1279: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1280: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1281: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1328: { skillType: SUMMON, trait: 'summon', target: 'party', ssBoost: 0 },
    1329: { skillType: SUMMON, trait: 'summon', target: 'party', ssBoost: 0 },
    1330: { skillType: SUMMON, trait: 'summon', target: 'party', ssBoost: 0 },
    1331: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1332: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1333: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1334: { skillType: SUMMON, trait: 'summon', target: 'corpse_mob', ssBoost: 0 },
    1366: { skillType: EFFECT, trait: 'debuff', effect: 'seal_of_despair', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, magicLevel: 78, stats: {
        pAtkMul: 0.9,
        runSpdMul: 0.8,
        mDefMul: 0.7,
        pAtkSpdMul: 0.7,
        pCritRateMul: 0.7,
        pCritDamageMul: 0.7,
        pAccuracyCombatAdd: -6
    } },
    1367: { skillType: EFFECT, trait: 'debuff', effect: 'seal_of_disease', effectType: 'debuff', target: 'enemy', sourceTarget: 'area', radius: 200, baseLandRate: 40, magicLevel: 76, castRange: 600, effectRange: 1100, stats: { regHp: 0.5, cancelVuln: 1.3 } },
    4081: { skillType: NOT_DONE, trait: 'not_done', target: 'enemy', ssBoost: 0, hitTime: 4000, castRange: 600, effectRange: 1100 },
    4091: { skillType: HEAL_PERCENT, trait: 'heal', target: 'self', ssBoost: 0, healPowerByLevel: [14] },
    4115: { skillType: HEAL, trait: 'heal', target: 'friendly', ssBoost: 0 },
    2001: { skillType: HOT, trait: 'buff', effect: 'red_potion', effectType: 'buff', target: 'self', baseLandRate: 100, hot: { count: 3, intervalMs: 5000, heal: 2 } },
    2002: { skillType: HOT, trait: 'buff', effect: 'healing_drug', effectType: 'buff', target: 'self', baseLandRate: 100, hot: { count: 4, intervalMs: 5000, heal: 1.5 } },
    2003: { skillType: MANA_HOT, trait: 'buff', effect: 'mana_drug', effectType: 'buff', target: 'self', baseLandRate: 100, manaHot: { count: 4, intervalMs: 5000, heal: 1.5 } },
    2004: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2005: { skillType: MANA_HEAL, trait: 'mana', target: 'self', ssBoost: 0, manaPowerByLevel: [400] },
    2006: { skillType: ENCHANT_WEAPON, trait: 'enchant', target: 'item', ssBoost: 0 },
    2007: { skillType: ENCHANT_ARMOR, trait: 'enchant', target: 'item', ssBoost: 0 },
    2008: { skillType: NOT_DONE, trait: 'not_done', target: 'item', ssBoost: 0 },
    2009: { skillType: NOT_DONE, trait: 'not_done', target: 'item', ssBoost: 0 },
    2010: { skillType: NOT_DONE, trait: 'not_done', target: 'self', ssBoost: 0, isPotion: true },
    2011: { skillType: EFFECT, trait: 'buff', effect: 'quick_step_potion', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { runSpdAdd: 20 } },
    2012: { skillType: EFFECT, trait: 'buff', effect: 'potion_of_alacrity', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { pAtkSpdMul: 1.15 } },
    2013: { skillType: RECALL, trait: 'recall', target: 'self', ssBoost: 0, hitTime: 20000, staticHitTime: true },
    2014: { skillType: RESURRECT, trait: 'resurrect', target: 'corpse_player', ssBoost: 0, hitTime: 15000, staticHitTime: true, castRange: 400, effectRange: 600, itemConsumeId: 737, itemConsumeCount: 1 },
    2015: { skillType: ENCHANT_WEAPON, trait: 'enchant', target: 'item', ssBoost: 0 },
    2016: { skillType: ENCHANT_ARMOR, trait: 'enchant', target: 'item', ssBoost: 0 },
    2017: { skillType: ENCHANT_WEAPON, trait: 'enchant', target: 'item', ssBoost: 0 },
    2018: { skillType: ENCHANT_ARMOR, trait: 'enchant', target: 'item', ssBoost: 0 },
    2019: { skillType: ENCHANT_WEAPON, trait: 'enchant', target: 'item', ssBoost: 0 },
    2020: { skillType: ENCHANT_ARMOR, trait: 'enchant', target: 'item', ssBoost: 0 },
    2021: { skillType: ENCHANT_WEAPON, trait: 'enchant', target: 'item', ssBoost: 0 },
    2022: { skillType: ENCHANT_ARMOR, trait: 'enchant', target: 'item', ssBoost: 0 },
    2023: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0 },
    2024: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0 },
    2025: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0 },
    2026: { skillType: NOT_DONE, trait: 'not_done', target: 'item', ssBoost: 0 },
    2027: { skillType: NOT_DONE, trait: 'not_done', target: 'item', ssBoost: 0 },
    2028: { skillType: NOT_DONE, trait: 'not_done', target: 'item', ssBoost: 0 },
    2029: { skillType: NOT_DONE, trait: 'not_done', target: 'item', ssBoost: 0 },
    2030: { skillType: NOT_DONE, trait: 'not_done', target: 'item', ssBoost: 0 },
    2031: { skillType: HOT, trait: 'buff', effect: 'lesser_healing_potion', effectType: 'buff', target: 'self', baseLandRate: 100, hot: { count: 7, intervalMs: 2000, heal: 16 } },
    2032: { skillType: HOT, trait: 'buff', effect: 'healing_potion', effectType: 'buff', target: 'self', baseLandRate: 100, hot: { count: 7, intervalMs: 2000, heal: 48 } },
    2033: { skillType: EFFECT, trait: 'buff', effect: 'haste_potion', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { runSpdAdd: 33 } },
    2034: { skillType: EFFECT, trait: 'buff', effect: 'greater_haste_potion', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { runSpdAdd: 33 } },
    2035: { skillType: EFFECT, trait: 'buff', effect: 'greater_swift_attack_potion', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { pAtkSpdMul: 1.33 } },
    2036: { skillType: RECALL, trait: 'recall', target: 'self', ssBoost: 0, hitTime: 200, staticHitTime: true },
    2037: { skillType: HOT, trait: 'buff', effect: 'greater_healing_potion', effectType: 'buff', target: 'self', baseLandRate: 100, hot: { count: 7, intervalMs: 2000, heal: 100 } },
    2038: { skillType: HEAL_STATIC, trait: 'heal', target: 'self', ssBoost: 0, healPowerByLevel: [435] },
    2039: { skillType: SOULSHOT, trait: 'shot', target: 'self', ssBoost: 0 },
    2040: { skillType: RECALL, trait: 'recall', target: 'self', ssBoost: 0, hitTime: 20000, staticHitTime: true, teleportWhereType: 'ClanHall' },
    2041: { skillType: RECALL, trait: 'recall', target: 'self', ssBoost: 0, hitTime: 20000, staticHitTime: true, teleportWhereType: 'Castle' },
    2042: { skillType: CLEANSE, trait: 'poison', target: 'self', cleanse: [{ category: 'poison', maxLevel: 3 }] },
    2043: { skillType: CLEANSE, trait: 'poison', target: 'self', cleanse: [{ category: 'poison', maxLevel: 7 }] },
    2044: { skillType: CLEANSE, trait: 'bleed', target: 'self', cleanse: [{ category: 'bleed', maxLevel: 3 }] },
    2045: { skillType: CLEANSE, trait: 'bleed', target: 'self', cleanse: [{ category: 'bleed', maxLevel: 7 }] },
    2046: { skillType: SUMMON_PET, trait: 'summon_pet', target: 'self', ssBoost: 0, hitTime: 5000, staticHitTime: true },
    2047: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0 },
    2048: { skillType: FEED_PET, trait: 'feed_pet', target: 'self', ssBoost: 0, feed: 150 },
    2049: { skillType: RESURRECT, trait: 'resurrect', target: 'corpse_player', ssBoost: 0, hitTime: 15000, staticHitTime: true, castRange: 400, effectRange: 600, itemConsumeId: 3936, itemConsumeCount: 1 },
    2050: { skillType: EFFECT, trait: 'buff', effect: 'scroll_of_guidance', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { pAccuracyCombatAdd: 4 } },
    2051: { skillType: EFFECT, trait: 'buff', effect: 'scroll_of_death_whisper', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { pCritDamageMul: 1.5 } },
    2052: { skillType: EFFECT, trait: 'buff', effect: 'scroll_of_focus', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { pCritRateMul: 1.3 } },
    2053: { skillType: EFFECT, trait: 'buff', effect: 'scroll_of_greater_acumen', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { castSpdMul: 1.3 } },
    2054: { skillType: EFFECT, trait: 'buff', effect: 'scroll_of_haste', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { pAtkSpdMul: 1.33 } },
    2055: { skillType: EFFECT, trait: 'buff', effect: 'scroll_of_agility', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { pEvasionRateAdd: 4 } },
    2056: { skillType: EFFECT, trait: 'buff', effect: 'scroll_of_mystic_empower', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { mAtkMul: 1.75 } },
    2057: { skillType: EFFECT, trait: 'buff', effect: 'scroll_of_might', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { pAtkMul: 1.15 } },
    2058: { skillType: EFFECT, trait: 'buff', effect: 'scroll_of_wind_walk', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { runSpdAdd: 33 } },
    2059: { skillType: EFFECT, trait: 'buff', effect: 'scroll_of_shield', effectType: 'buff', target: 'self', baseLandRate: 100, stats: { pDefMul: 1.15 } },
    2060: { skillType: CLEANSE, trait: 'poison', target: 'self', cleanse: [{ skillId: 4082 }] },
    2061: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0, blessedSpiritshot: true },
    2062: { skillType: RESURRECT, trait: 'resurrect', target: 'corpse_player', ssBoost: 0, hitTime: 15000, staticHitTime: true, castRange: 400, effectRange: 600, itemConsumeId: 3959, itemConsumeCount: 1 },
    2063: { skillType: FEED_PET, trait: 'feed_pet', target: 'self', ssBoost: 0, feed: 150 },
    2064: { skillType: EFFECT, trait: 'buff', effect: 'scroll_of_mana_regeneration', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, hitTime: 4000, staticHitTime: true, stats: { regMpAdd: 1.82 } },
    2065: { skillType: UNLOCK, trait: 'unlock', target: 'unlockable', ssBoost: 0, hitTime: 500, staticHitTime: true, castRange: 40, effectRange: 400 },
    2066: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2067: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2068: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2069: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2070: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2071: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2072: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2073: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2074: { skillType: EFFECT, trait: 'confusion', effect: 'potion_of_critical_escape', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 100, mobOnly: true, castRange: 600, effectRange: 800, stats: { pAtkSpdMul: 0.7 } },
    2075: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0, castRange: 600, effectRange: 800 },
    2076: { skillType: EFFECT, trait: 'buff', effect: 'bless_of_eva', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, stats: { breath: 5 } },
    2077: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2078: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2079: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2080: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2081: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2082: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2083: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2084: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2085: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2086: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2087: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2088: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2089: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2090: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2091: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2092: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2093: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2094: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2095: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    2096: { skillType: DRAIN_SOUL, trait: 'soul_crystal', target: 'enemy', ssBoost: 0, hitTime: 1200, staticHitTime: true, castRange: 300, effectRange: 500 },
    2097: { skillType: SOW, trait: 'manor', target: 'enemy', ssBoost: 0, hitTime: 1800, staticHitTime: true, castRange: 150, effectRange: 350 },
    2098: { skillType: HARVEST, trait: 'manor', target: 'corpse_mob', ssBoost: 0, hitTime: 500, staticHitTime: true, castRange: 20, effectRange: 100 },
    2099: { skillType: RECALL, trait: 'recall', target: 'self', ssBoost: 0, hitTime: 300000, staticHitTime: true },
    2101: { skillType: FEED_PET, trait: 'feed_pet', target: 'self', ssBoost: 0, feed: 200 },
    2102: { skillType: FEED_PET, trait: 'feed_pet', target: 'self', ssBoost: 0, feed: 450 },
    2103: { skillType: EFFECT, trait: 'big_head', effect: 'big_head', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100 },
    2122: { skillType: COSMETIC_FACE_LIFT, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 0, isPotion: true },
    2123: { skillType: COSMETIC_FACE_LIFT, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 1, isPotion: true },
    2124: { skillType: COSMETIC_FACE_LIFT, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 2, isPotion: true },
    2125: { skillType: COSMETIC_HAIR_COLOR, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 0, isPotion: true },
    2126: { skillType: COSMETIC_HAIR_COLOR, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 1, isPotion: true },
    2127: { skillType: COSMETIC_HAIR_COLOR, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 2, isPotion: true },
    2128: { skillType: COSMETIC_HAIR_COLOR, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 3, isPotion: true },
    2129: { skillType: COSMETIC_HAIR_STYLE, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 0, isPotion: true },
    2130: { skillType: COSMETIC_HAIR_STYLE, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 1, isPotion: true },
    2131: { skillType: COSMETIC_HAIR_STYLE, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 2, isPotion: true },
    2132: { skillType: COSMETIC_HAIR_STYLE, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 3, isPotion: true },
    2133: { skillType: COSMETIC_HAIR_STYLE, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 4, isPotion: true },
    2134: { skillType: COSMETIC_HAIR_STYLE, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 5, isPotion: true },
    2135: { skillType: COSMETIC_HAIR_STYLE, trait: 'cosmetic', target: 'self', ssBoost: 0, hitTime: 500, staticHitTime: true, cosmeticValue: 6, isPotion: true },
    2136: { skillType: HEAL_PERCENT, trait: 'heal', target: 'self', ssBoost: 0, healPowerByLevel: [3], manaHealPercent: 1, isPotion: true, magicLevel: 1 },
    2137: { skillType: NOT_DONE, trait: 'summon_item', target: 'none', ssBoost: 0, staticHitTime: true, operateType: 'active' },
    2138: { skillType: NOT_DONE, trait: 'summon_item', target: 'none', ssBoost: 0, staticHitTime: true, operateType: 'active' },
    2140: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2141: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2142: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2143: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2144: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2145: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2146: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2147: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2148: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2149: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2150: { skillType: SOULSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 1, multiplier: 2.0 },
    2151: { skillType: SOULSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 2, multiplier: 2.0 },
    2152: { skillType: SOULSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 3, multiplier: 2.0 },
    2153: { skillType: SOULSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 4, multiplier: 2.0 },
    2154: { skillType: SOULSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 5, multiplier: 2.0 },
    2155: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 1, multiplier: 1.5 },
    2156: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 2, multiplier: 1.5 },
    2157: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 3, multiplier: 1.5 },
    2158: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 4, multiplier: 1.5 },
    2159: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 5, multiplier: 1.5 },
    2160: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 1, multiplier: 2.0, blessedSpiritshot: true },
    2161: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 2, multiplier: 2.0, blessedSpiritshot: true },
    2162: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 3, multiplier: 2.0, blessedSpiritshot: true },
    2163: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 4, multiplier: 2.0, blessedSpiritshot: true },
    2164: { skillType: SPIRITSHOT, trait: 'shot', target: 'self', ssBoost: 0, element: 5, multiplier: 2.0, blessedSpiritshot: true },
    2165: { skillType: CHARGE, trait: 'charge', target: 'self', ssBoost: 0, maxCharges: 2 },
    2166: { skillType: COMBAT_POINT_HEAL, trait: 'cp', target: 'self', ssBoost: 0, isPotion: true },
    2167: { skillType: GIVE_SP, trait: 'sp', target: 'self', ssBoost: 0, hitTime: 200, staticHitTime: true, magicLevel: 1 },
    2168: { skillType: EFFECT, trait: 'lucky_charm', effect: 'charm_of_luck', effectType: 'buff', target: 'self', ssBoost: 0, hitTime: 2000, staticHitTime: true, magicLevel: 1, baseLandRate: 100 },
    2169: { skillType: EFFECT, trait: 'buff', effect: 'magic_haste_potion', effectType: 'buff', target: 'self', baseLandRate: 100, statsByLevel: { castSpdMul: [1.23, 1.3] } },
    2170: { skillType: CLEANSE, trait: 'sleep', target: 'friendly', ssBoost: 0, castRange: 400, effectRange: 600, cleanse: [{ category: 'sleep', maxLevel: 9 }], negateStats: ['SLEEP'], negatePower: 9 },
    2177: { skillType: RECALL, trait: 'recall', target: 'self', ssBoost: 0, hitTime: 200, staticHitTime: true, teleportWhereType: 'ClanHall' },
    2178: { skillType: RECALL, trait: 'recall', target: 'self', ssBoost: 0, hitTime: 200, staticHitTime: true, teleportWhereType: 'Castle' },
    2179: { skillType: RESURRECT, trait: 'resurrect', target: 'corpse_pet', ssBoost: 0, hitTime: 15000, staticHitTime: true, castRange: 400, effectRange: 600, itemConsumeId: 6387, itemConsumeCount: 1 },
    2180: { skillType: FEED_PET, trait: 'feed_pet', target: 'self', ssBoost: 0, feed: 450 },
    2181: { skillType: NOT_DONE, trait: 'fishshot', target: 'none', ssBoost: 0, operateType: 'active' },
    2182: { skillType: NOT_DONE, trait: 'fishshot', target: 'none', ssBoost: 0, operateType: 'active' },
    2183: { skillType: NOT_DONE, trait: 'fishshot', target: 'none', ssBoost: 0, operateType: 'active' },
    2184: { skillType: NOT_DONE, trait: 'fishshot', target: 'none', ssBoost: 0, operateType: 'active' },
    2185: { skillType: NOT_DONE, trait: 'fishshot', target: 'none', ssBoost: 0, operateType: 'active' },
    2186: { skillType: NOT_DONE, trait: 'fishshot', target: 'none', ssBoost: 0, operateType: 'active' },
    2187: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2188: { skillType: BEAST_FEED, trait: 'beast_feed', target: 'enemy', ssBoost: 0, hitTime: 1000, staticHitTime: true, castRange: 40, effectRange: 400, itemConsumeId: 6643, itemConsumeCount: 1, operateType: 'active' },
    2189: { skillType: BEAST_FEED, trait: 'beast_feed', target: 'enemy', ssBoost: 0, hitTime: 1000, staticHitTime: true, castRange: 40, effectRange: 400, itemConsumeId: 6644, itemConsumeCount: 1, operateType: 'active' },
    2213: { skillType: RECALL, trait: 'recall', target: 'self', ssBoost: 0, hitTime: 20000, staticHitTime: true },
    2214: { skillType: RECALL, trait: 'recall', target: 'self', ssBoost: 0, hitTime: 20000, staticHitTime: true },
    2229: { skillType: UNLOCK, trait: 'deluxe_key_unlock', target: 'unlockable', ssBoost: 0, hitTime: 500, staticHitTime: true, castRange: 40, effectRange: 400, itemConsumeIdByLevel: [6665, 6666, 6667, 6668, 6669, 6670, 6671, 6672], itemConsumeCount: 1 },
    2230: { skillType: DUMMY, trait: 'dummy', target: 'self', ssBoost: 0, isPotion: true },
    2231: { skillType: EFFECT, trait: 'buff', effect: 'protection_of_valakas', effectType: 'buff', target: 'self', ssBoost: 0, hitTime: 1000, staticHitTime: true, baseLandRate: 100, stats: { valakasVuln: 0.89 } },
    2232: { skillType: EFFECT, trait: 'buff', effect: 'slay_valakas', effectType: 'buff', target: 'self', ssBoost: 0, hitTime: 1000, staticHitTime: true, baseLandRate: 100, stats: { valakasPhysDmg: 1.11 } },
    2233: { skillType: CLEANSE, trait: 'valakas_flames', target: 'self', ssBoost: 0, hitTime: 1000, staticHitTime: true, magicLevel: 75, cleanse: [{ skillId: 4683 }, { skillId: 4684 }], negateId: [4683, 4684] },
    3005: { skillType: EFFECT, trait: 'bleed', effect: 'bleed', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 50, levelDepend: 1, dot: { count: 7, intervalMs: 3000, damage: 66 } },
    4035: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'enemy', durationMs: 30000, ssBoost: 0, baseLandRateByLevel: [2, 3, 4, 5, 6, 7, 8, 8, 9, 9, 10, 10], levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 600, effectRange: 1100, dot: { count: 10, intervalMs: 3000, damageByLevel: [12, 18, 24, 31, 38, 44, 48, 48, 50, 50, 51, 51] } },
    4036: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'enemy', durationMs: 30000, sourceTarget: 'area', radius: 200, ssBoost: 0, baseLandRateByLevel: [2, 3, 4, 5, 6, 7, 8, 8, 9, 9, 10, 10], levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 500, effectRange: 1000, dot: { count: 10, intervalMs: 3000, damageByLevel: [12, 18, 24, 31, 38, 44, 48, 48, 50, 50, 51, 51] } },
    4045: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { rootVuln: 0.1, sleepVuln: 0.1, stunVuln: 0.1, confusionVuln: 0, paralyzeVuln: 0.1, derangementVuln: 0 } },
    4047: { skillType: EFFECT, trait: 'root', effect: 'root', effectType: 'debuff', target: 'enemy', isMagic: true, ssBoost: 0, baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], maxLevel: 12, power: 80, mpConsumeByLevel: [13, 20, 27, 35, 45, 55, 65, 69, 73, 75, 77, 78], hitTime: 2500, reuseTime: 8000, durationMs: 30000, castRange: 600, effectRange: 1100 },
    4049: { skillType: DRAIN, trait: 'dark', target: 'enemy', ssBoost: 0, absorbPart: 0.2, levelDepend: 1, magicLevelByLevel: [40, 46, 52, 58, 62, 66, 70, 74] },
    4071: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { bowWpnVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4084: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { pDefMul: [1.05, 1.11, 1.17, 1.25, 1.33, 1.43, 1.67, 2, 3.33, 10] } },
    4085: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { pCritDamageMul: 1.25 } },
    4086: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { pCritRateMul: 1.5 } },
    4116: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { mDefMul: [1.05, 1.11, 1.17, 1.25, 1.33, 1.43, 1.67, 2, 3.33, 10] } },
    4141: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4142: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4155: { skillType: DAMAGE, trait: 'wind', target: 'enemy', ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 600, effectRange: 1100 },
    4157: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 600, effectRange: 1100 },
    4158: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 600, effectRange: 1100 },
    4160: { skillType: DAMAGE, trait: 'magic', target: 'enemy', ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 150, effectRange: 650 },
    4172: { skillType: EFFECT, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, ssBoost: 0, baseLandRate: 50, levelDepend: 1, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99] },
    4173: { skillType: EFFECT, trait: 'buff', effect: 'boss_might', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, aggroPoints: 100, stats: { pAtkMul: 1.5 } },
    4174: { skillType: EFFECT, trait: 'buff', effect: 'boss_shield', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, aggroPoints: 100, stats: { pDefMul: 1.5 } },
    4175: { skillType: EFFECT, trait: 'buff', effect: 'boss_haste', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, aggroPoints: 100, stats: { pAtkSpdMul: 1.5 } },
    4186: { skillType: EFFECT, trait: 'root', effect: 'root', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, isMagic: false, ssBoost: 0, baseLandRate: 70, levelDepend: 1, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], maxLevel: 12, power: 70, mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], hitTime: 3300, durationMs: 30000 },
    4197: { skillType: EFFECT, trait: 'root', effect: 'root', effectType: 'debuff', target: 'enemy', isMagic: false, ssBoost: 0, baseLandRate: 70, levelDepend: 1, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], maxLevel: 12, power: 70, mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], hitTime: 3300, durationMs: 30000, castRange: 700, effectRange: 1200 },
    4202: { skillType: EFFECT, trait: 'root', effect: 'root', effectType: 'debuff', target: 'enemy', isMagic: false, ssBoost: 0, baseLandRate: 70, levelDepend: 1, magicLevelByLevel: [14, 24, 34, 44, 54, 64, 74, 79, 84, 89, 94, 99], maxLevel: 12, power: 70, mpConsumeByLevel: [17, 29, 39, 53, 67, 83, 97, 103, 108, 112, 115, 116], hitTime: 2500, durationMs: 30000, castRange: 750, effectRange: 1250 },
    4232: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'area', radius: 20, ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 40, effectRange: 200 },
    4244: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'area', radius: 150, ssBoost: 1, overHit: true, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 40, effectRange: 200 },
    4254: { skillType: DAMAGE, trait: 'magic', target: 'enemy', ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 1000, effectRange: 1500 },
    4257: { skillType: DAMAGE, trait: 'water', target: 'enemy', sourceTarget: 'area', radius: 200, ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 500, effectRange: 1000 },
    4273: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { daggerWpnVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4274: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { bluntWpnVuln: [1.1, 1.15, 1.2, 1.3, 1.5] } },
    4275: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { holyVuln: [1.1, 1.15, 1.2, 1.3, 1.5] } },
    4276: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { bowWpnVuln: [1.1, 1.15, 1.2, 1.3, 1.5] } },
    4277: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { poisonVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4278: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4279: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { fireVuln: [1.1, 1.15, 1.2, 1.3, 1.5] } },
    4009: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { fireVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4010: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { waterVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4011: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { windVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4093: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { pEvasionRateAdd: 4 } },
    4095: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { reflectDam: 20 } },
    4121: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { confusionVuln: 0, derangementVuln: 0 } },
    4122: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { windVuln: 1.5, earthVuln: 0.05, stunVuln: 0.2, debuffVuln: 0 } },
    4225: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { stunVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4332: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { rootVuln: 0, sleepVuln: 0, confusionVuln: 0, derangementVuln: 0 } },
    4229: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, levelDepend: 1, castRange: 700, effectRange: 1200 },
    4228: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, levelDepend: 1, castRange: 700, effectRange: 1200 },
    4280: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { waterVuln: [1.1, 1.15, 1.2, 1.3, 1.5] } },
    4284: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { bleedVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4281: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { windVuln: [1.1, 1.15, 1.2, 1.3, 1.5] } },
    4282: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { earthVuln: [1.1, 1.15, 1.2, 1.3, 1.5] } },
    4285: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { sleepVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4287: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { rootVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4290: { skillType: PASSIVE, trait: 'race_undead', target: 'self' },
    4291: { skillType: PASSIVE, trait: 'race_construct', target: 'self' },
    4292: { skillType: PASSIVE, trait: 'race_beast', target: 'self' },
    4293: { skillType: PASSIVE, trait: 'race_animal', target: 'self' },
    4294: { skillType: PASSIVE, trait: 'race_plant', target: 'self' },
    4295: { skillType: PASSIVE, trait: 'race_humanoid', target: 'self' },
    4296: { skillType: PASSIVE, trait: 'race_spirit', target: 'self' },
    4297: { skillType: PASSIVE, trait: 'race_divine', target: 'self' },
    4298: { skillType: PASSIVE, trait: 'race_demonic', target: 'self' },
    4299: { skillType: PASSIVE, trait: 'race_dragon', target: 'self' },
    4300: { skillType: PASSIVE, trait: 'race_giant', target: 'self' },
    4301: { skillType: PASSIVE, trait: 'race_insect', target: 'self' },
    4302: { skillType: PASSIVE, trait: 'race_fairy', target: 'self' },
    4303: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { maxHpMul: 2 } },
    4304: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { maxHpMul: 3 } },
    4305: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { maxHpMul: 4 } },
    4306: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { maxHpMul: 5 } },
    4307: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { maxHpMul: 6 } },
    4310: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { maxHpMul: 9 } },
    4317: { skillType: EFFECT, trait: 'buff', effect: 'increase_rage_might', effectType: 'buff', target: 'self', baseLandRate: 100, statsByLevel: { pAtkMul: [1.15, 1.2, 1.25, 1.3, 1.35] } },
    4320: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRateByLevel: [4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 16], levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 1500, effectRange: 2000, dot: { count: 10, intervalMs: 3000, damageByLevel: [12, 18, 24, 31, 38, 44, 48, 48, 50, 50, 51, 51] } },
    4333: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { darkVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4336: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { darkVuln: [1.1, 1.15, 1.2, 1.3, 1.5] } },
    4335: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4337: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { holyVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4311: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { maxHpMul: 0.5 } },
    4389: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { confusionVuln: [0.85, 0.7, 0.5, 0.3, 0.1, 0] } },
    4381: { skillType: DUMMY, trait: 'broadcast', target: 'self', ssBoost: 0 },
    4233: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { absorbDam: 15 } },
    4340: { skillType: EFFECT, trait: 'buff', effect: 'ultimate_buff_2', effectType: 'buff', target: 'self', baseLandRate: 100, magicLevel: 60, levelDepend: 1, aggroPoints: 100, stats: { pAtkMul: 5 } },
    4341: { skillType: EFFECT, trait: 'buff', effect: 'ultimate_buff_3', effectType: 'buff', target: 'self', baseLandRate: 100, magicLevel: 60, levelDepend: 1, aggroPoints: 100, stats: { pDefMul: 5 } },
    4560: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 1, castRange: 150, effectRange: 650 },
    4565: { skillType: DAMAGE, trait: 'fire', target: 'enemy', sourceTarget: 'area', radius: 205, ssBoost: 1, castRange: 500, effectRange: 1000 },
    4567: { skillType: DAMAGE, trait: 'fire', target: 'enemy', sourceTarget: 'area', radius: 205, ssBoost: 1, castRange: 500, effectRange: 1000 },
    4577: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4603: { skillType: DAMAGE_EFFECT, trait: 'magic', effect: 'decrease_p_atk', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 80, castRange: 600, effectRange: 1100, statsByLevel: { pAtkMul: [0.83, 0.8, 0.8, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77, 0.77] } },
    4665: { skillType: DRAIN, trait: 'magic', target: 'enemy', ssBoost: 1, absorbPart: 1, castRange: 600, effectRange: 1100 },
    4579: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4561: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 1, castRange: 150, effectRange: 650 },
    4562: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4563: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4566: { skillType: DAMAGE, trait: 'fire', target: 'enemy', sourceTarget: 'area', radius: 205, ssBoost: 1, castRange: 500, effectRange: 1000 },
    4569: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4571: { skillType: DAMAGE, trait: 'fire', target: 'enemy', sourceTarget: 'aura', radius: 400, ssBoost: 1 },
    4573: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4572: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4575: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4576: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4578: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4580: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4551: { skillType: EFFECT, trait: 'poison', effect: 'hot_springs_rheumatism', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 100, magicLevel: 75, castRange: 600, effectRange: 1100, mpInitialConsume: 14, aggroPoints: -100, statsByLevel: { pDefMul: [1, 0.96, 0.96, 0.96, 0.92, 0.92, 0.92, 0.88, 0.88, 0.85], pCritRateAdd: [3, 5, 8, 10, 5, 0, 0, 0, 0, 0] } },
    4552: { skillType: EFFECT, trait: 'poison', effect: 'hot_springs_cholera', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 100, magicLevel: 75, castRange: 600, effectRange: 1100, mpInitialConsume: 14, aggroPoints: -100, statsByLevel: { pEvasionRateAdd: [0, -3, -3, -3, -5, -5, -5, -8, -8, -10], pAccuracyCombatAdd: [3, 6, 8, 10, 6, 0, 0, 0, 0, 0] } },
    4553: { skillType: EFFECT, trait: 'poison', effect: 'hot_springs_flu', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 100, magicLevel: 75, castRange: 600, effectRange: 1100, mpInitialConsume: 14, aggroPoints: -100, statsByLevel: { pAtkSpdMul: [1.04, 1.08, 1.12, 1.16, 1.08, 1, 1, 1, 1, 1], pAtkMul: [1, 0.96, 0.96, 0.96, 0.92, 0.92, 0.92, 0.88, 0.88, 0.85] } },
    4554: { skillType: EFFECT, trait: 'poison', effect: 'hot_springs_malaria', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 100, magicLevel: 75, castRange: 600, effectRange: 1100, mpInitialConsume: 14, aggroPoints: -100, statsByLevel: { castSpdMul: [1.04, 1.08, 1.12, 1.16, 1.08, 1, 1, 1, 1, 1], magicalMpConsumeMul: [1, 0.96, 0.96, 0.96, 0.92, 0.92, 0.92, 0.88, 0.88, 0.84] } },
    4555: { skillType: PASSIVE, trait: 'passive', target: 'self', stats: { poisonVuln: 0.8, bleedVuln: 0.8, rootVuln: 0.8, stunVuln: 0.8, paralyzeVuln: 0.8 } },
    4581: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4582: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4585: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4590: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4592: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4593: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4596: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4597: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4584: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4586: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4589: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4591: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4594: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4595: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4599: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0, castRange: 40, effectRange: 200 },
    4609: { skillType: EFFECT, trait: 'buff', effect: 'npc_clan_vampiric_rage', effectType: 'buff', target: 'clan', baseLandRate: 100, aggroPoints: 100, statsByLevel: { absorbDam: [6, 7, 8, 9] } },
    4613: { skillType: HEAL, trait: 'heal', target: 'clan', ssBoost: 0, aggroPoints: 100 },
    4657: { skillType: DRAIN, trait: 'root', effect: 'root', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 80, castRange: 600, effectRange: 1100, absorbPart: 0.2 },
    4601: { skillType: EFFECT, trait: 'buff', effect: 'npc_clan_acumen_focus', effectType: 'buff', target: 'clan', baseLandRate: 100, aggroPoints: 100, statsByLevel: { pCritRateMul: [1.2, 1.25, 1.3], castSpdMul: [1.15, 1.23, 1.3] } },
    4605: { skillType: DAMAGE_EFFECT, trait: 'physical', effectTrait: 'fire', effect: 'fire_weakness', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 80, castRange: 40, effectRange: 200, statsByLevel: { fireVuln: [1.2, 1.25, 1.25, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3, 1.3] } },
    4607: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 1, castRange: 600, effectRange: 1100 },
    4630: { skillType: DAMAGE, trait: 'magic', target: 'enemy', ssBoost: 1, castRange: 400, effectRange: 900 },
    4631: { skillType: EFFECT, trait: 'buff', effect: 'npc_acumen_shield_wild_magic', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPoints: 100, statsByLevel: { pDefMul: [1.8, 1.12, 1.15], castSpdMul: [1.15, 1.23, 1.3], mCritRateMul: [3, 4, 4] } },
    4632: { skillType: EFFECT, trait: 'buff', effect: 'npc_acumen_empower_wild_magic', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPoints: 100, statsByLevel: { mAtkMul: [1.55, 1.65, 1.75], castSpdMul: [1.15, 1.23, 1.3], mCritRateMul: [3, 4, 4] } },
    4633: { skillType: EFFECT, trait: 'buff', effect: 'npc_acumen_empower_berserk', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPoints: 100, statsByLevel: { pAtkMul: [1.05, 1.05, 1.08], pAtkSpdMul: [1.05, 1.05, 1.08], mAtkMul: [1.71, 1.82, 2.03], castSpdMul: [1.21, 1.29, 1.4], runSpdAdd: [5, 5, 8], pDefMul: [0.95, 0.95, 0.92], mDefMul: [0.9, 0.9, 0.84] } },
    4634: { skillType: EFFECT, trait: 'buff', effect: 'npc_acumen_empower_damage_shield', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPoints: 100, statsByLevel: { mAtkMul: [1.55, 1.65, 1.75], castSpdMul: [1.15, 1.23, 1.3], reflectDam: [10, 15, 20] } },
    4635: { skillType: EFFECT, trait: 'buff', effect: 'npc_acumen_berserk_wild_magic', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPoints: 100, statsByLevel: { pAtkMul: [1.05, 1.05, 1.08], pAtkSpdMul: [1.05, 1.05, 1.08], mAtkMul: [1.1, 1.1, 1.16], castSpdMul: [1.21, 1.29, 1.4], runSpdAdd: [5, 5, 8], pDefMul: [0.95, 0.95, 0.92], mDefMul: [0.9, 0.9, 0.84], mCritRateMul: [3, 4, 4] } },
    4636: { skillType: EFFECT, trait: 'buff', effect: 'npc_acumen_berserk_damage_shield', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPoints: 100, statsByLevel: { pAtkMul: [1.05, 1.05, 1.08], pAtkSpdMul: [1.05, 1.05, 1.08], mAtkMul: [1.1, 1.1, 1.16], castSpdMul: [1.21, 1.29, 1.4], runSpdAdd: [5, 5, 8], pDefMul: [0.95, 0.95, 0.92], mDefMul: [0.9, 0.9, 0.84], reflectDam: [10, 15, 20] } },
    4637: { skillType: EFFECT, trait: 'buff', effect: 'npc_acumen_wild_magic_damage_shield', effectType: 'buff', target: 'self', baseLandRate: 100, aggroPoints: 100, statsByLevel: { castSpdMul: [1.15, 1.23, 1.3], mCritRateMul: [3, 4, 4], reflectDam: [10, 15, 20] } },
    4638: { skillType: EFFECT, trait: 'buff', effect: 'npc_clan_acumen_empower_wild_magic', effectType: 'buff', target: 'clan', baseLandRate: 100, aggroPoints: 100, statsByLevel: { mAtkMul: [1.55, 1.65, 1.75], castSpdMul: [1.15, 1.23, 1.3], mCritRateMul: [3, 4, 4] } },
    4639: { skillType: EFFECT, trait: 'buff', effect: 'npc_clan_acumen_empower_berserk', effectType: 'buff', target: 'clan', baseLandRate: 100, aggroPoints: 100, statsByLevel: { pAtkMul: [1.05, 1.05, 1.08], pAtkSpdMul: [1.05, 1.05, 1.08], mAtkMul: [1.71, 1.82, 2.03], castSpdMul: [1.21, 1.29, 1.4], runSpdAdd: [5, 5, 8], pDefMul: [0.95, 0.95, 0.92], mDefMul: [0.9, 0.9, 0.84] } },
    4640: { skillType: EFFECT, trait: 'sleep', effect: 'sleep', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 80, castRange: 500, effectRange: 1000 },
    4641: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, castRange: 40, effectRange: 200 },
    4642: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { castSpdMul: [1.05, 1.07, 1.1] } },
    4643: { skillType: DAMAGE_EFFECT, trait: 'physical', effectTrait: 'slow', effect: 'decrease_speed', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 40, statsByLevel: { runSpdMul: [0.85, 0.7, 0.7, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5] }, castRange: 40, effectRange: 200 },
    4622: { skillType: DRAIN, trait: 'dark', target: 'enemy', ssBoost: 1, absorbPart: 0.8, castRange: 500, effectRange: 1000 },
    4649: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 80, ssBoost: 0, baseLandRate: 100, dot: { count: 10, intervalMs: 3000, damageByLevel: [12, 18, 24, 31, 38, 44, 48, 48, 50, 50, 51, 51] } },
    4650: { skillType: NOT_DONE, trait: 'not_done', target: 'self', ssBoost: 0 },
    4651: { skillType: NOT_DONE, trait: 'not_done', target: 'self', ssBoost: 0 },
    4652: { skillType: NOT_DONE, trait: 'not_done', target: 'self', ssBoost: 0 },
    4654: { skillType: DEATH_LINK, trait: 'dark', target: 'enemy', ssBoost: 1, castRange: 900, effectRange: 1400 },
    4658: { skillType: DRAIN, trait: 'dark', effectTrait: 'root', effect: 'root', effectType: 'debuff', target: 'enemy', ssBoost: 1, absorbPart: 0.2, baseLandRate: 80, castRange: 600, effectRange: 1100 },
    4663: { skillType: AGGRO_DAMAGE, trait: 'derangement', target: 'enemy', ssBoost: 0, castRange: 900, effectRange: 1400, radius: 1400 },
    4664: { skillType: DRAIN, trait: 'dark', target: 'enemy', ssBoost: 1, absorbPart: 1, castRange: 600, effectRange: 1100 },
    4671: { skillType: NOT_DONE, trait: 'not_done', target: 'none', ssBoost: 0 },
    4672: { skillType: NOT_DONE, trait: 'not_done', target: 'self', ssBoost: 0 },
    4789: { skillType: PASSIVE, trait: 'passive', target: 'self', statsByLevel: { pEvasionRateAdd: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10], mDefMul: [1.03, 1.06, 1.09, 1.12, 1.15, 1.18, 1.21, 1.24, 1.27, 1.3] } },
    4050: { skillType: DRAIN, trait: 'dark', target: 'enemy', ssBoost: 0, absorbPart: 0.4, levelDepend: 1, magicLevelByLevel: [43, 49, 55, 60, 64, 68, 72] },
    4051: { skillType: HEAL, trait: 'heal', target: 'friendly', ssBoost: 0, levelDepend: 1, magicLevelByLevel: [43, 49, 55, 60, 64, 68, 72] },
    4052: { skillType: EFFECT, trait: 'poison', effect: 'poison', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 70, levelDepend: 1, magicLevelByLevel: [49, 55, 60, 64, 68, 72], dot: { count: 10, intervalMs: 3000, damageByLevel: [31, 38, 44, 44, 44, 48] } },
    4053: { skillType: EFFECT, trait: 'debuff', effect: 'decrease_p_atk', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [40, 46, 52, 58, 62, 66, 70, 74], stats: { pAtkMul: 0.77 } },
    4054: { skillType: EFFECT, trait: 'debuff', effect: 'decrease_p_def', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [40, 46, 52, 58, 62, 66, 70, 74], stats: { pDefMul: 0.77 } },
    4055: { skillType: EFFECT, trait: 'debuff', effect: 'decrease_atk_spd', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [40, 46, 52, 58, 62, 66, 70, 74], stats: { pAtkSpdMul: 0.77 } },
    4164: { skillType: EFFECT, trait: 'paralyze', effect: 'paralyze', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 15, levelDepend: 1, magicLevelByLevel: [40, 44, 48, 52, 56, 60, 64, 68, 72] },
    4165: { skillType: EFFECT, trait: 'water', effect: 'icy_air', effectType: 'debuff', target: 'enemy', ssBoost: 0, levelDepend: 1, magicLevelByLevel: [40, 44, 48, 52, 56, 62, 66, 70, 74], dot: { count: 15, intervalMs: 1000, damageByLevel: [77, 77, 77, 94, 94, 108, 108, 118, 118] } },
    4166: { skillType: EFFECT, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 80, levelDepend: 1, magicLevelByLevel: [40, 44, 48, 52, 56, 60, 64, 68, 72] },
    4063: { durationMs: 120000, hitTime: 3500, skillType: DAMAGE_EFFECT, trait: 'physical', effectTrait: 'paralyze', effect: 'paralyze', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 90, levelDepend: 1, magicLevel: 50, castRange: 50, effectRange: 200 },
    4064: { durationMs: 120000, hitTime: 4000, skillType: EFFECT, trait: 'paralyze', effect: 'paralyze', effectType: 'debuff', target: 'enemy', sourceTarget: 'area', radius: 200, ssBoost: 0, baseLandRate: 30, magicLevel: 50, castRange: 800, effectRange: 1300 },
    4070: { skillType: EFFECT, trait: 'debuff', effect: 'decrease_atk_spd', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 10, levelDepend: 1, stats: { pAtkSpdMul: 0.77 } },
    4072: { skillType: DAMAGE_EFFECT, trait: 'physical', effectTrait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 150, ssBoost: 1, overHit: true, baseLandRate: 30, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95] },
    4073: { skillType: DAMAGE_EFFECT, trait: 'physical', effectTrait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', ssBoost: 1, overHit: true, baseLandRate: 50, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 40, effectRange: 200 },
    4074: { skillType: EFFECT, trait: 'buff', effect: 'npc_haste', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, castRange: 400, effectRange: 900, aggroPoints: 100, statsByLevel: { pAtkSpdMul: [1.15, 1.33] } },
    4075: { skillType: EFFECT, trait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 40, effectRange: 200 },
    4076: { skillType: EFFECT, trait: 'slow', effect: 'reduction_in_movement_speed', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [20, 40, 70], castRange: 600, effectRange: 1100, statsByLevel: { runSpdMul: [0.85, 0.7, 0.5] } },
    4077: { skillType: DAMAGE, trait: 'magic', target: 'enemy', ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 150, effectRange: 650 },
    4078: { skillType: DAMAGE, trait: 'fire', target: 'enemy', sourceTarget: 'area', radius: 200, ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 500, effectRange: 900 },
    4079: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, overHit: true, levelDepend: 1, magicLevel: 49, castRange: 600, effectRange: 1100 },
    4080: { skillType: HEAL, trait: 'heal', target: 'friendly', ssBoost: 0, levelDepend: 1, magicLevel: 60, castRange: 600, effectRange: 1100, aggroPoints: 100 },
    4082: { skillType: EFFECT, trait: 'poison', effect: 'poison_of_death', effectType: 'debuff', target: 'self', ssBoost: 0, baseLandRate: 100, castRange: 600, effectRange: 1100, dispellable: false, dot: { count: 3600, intervalMs: 1000, damage: 50 } },
    4083: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, overHit: true, castRange: 600, effectRange: 1100 },
    4087: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 600, effectRange: 1100 },
    4088: { skillType: EFFECT, trait: 'bleed', effect: 'bleed', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRateByLevel: [2, 3, 4, 5, 6, 7, 8, 8, 9, 9, 10, 10], levelDepend: 2, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 40, effectRange: 200, dot: { count: 10, intervalMs: 3000, damageByLevel: [2, 3, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15] } },
    4089: { skillType: EFFECT, trait: 'buff', effect: 'npc_bear_stun', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, stats: { runSpdMul: 0.85, pAtkMul: 1.15 } },
    4090: { skillType: EFFECT, trait: 'buff', effect: 'npc_wolf_stun', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, stats: { runSpdMul: 1.4 } },
    4092: { skillType: EFFECT, trait: 'buff', effect: 'npc_puma_stun', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, stats: { pDefMul: 0.8, pAtkSpdMul: 1.3, pEvasionRateAdd: 4 } },
    4094: { skillType: CANCEL, trait: 'cancel', target: 'enemy', ssBoost: 0, baseLandRate: 20, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 600, effectRange: 1100, maxCancelled: 0, negateStats: ['STUN', 'SLEEP', 'MUTE', 'FEAR', 'CONFUSION', 'POISON', 'BLEED', 'BUFF', 'DEBUFF'], negatePower: 9 },
    4096: { skillType: EFFECT, trait: 'buff', effect: 'npc_hawkeye', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, aggroPoints: 100, statsByLevel: { pAccuracyCombatAdd: [6, 8, 10], pDefMul: [0.9, 0.9, 0.9] } },
    4097: { skillType: HOT, trait: 'buff', effect: 'npc_chant_of_life', effectType: 'buff', target: 'self', baseLandRate: 100, hot: { count: 5, intervalMs: 3000, healByLevel: [7, 12, 18, 27, 37, 46, 55, 23, 32, 42, 51, 58] } },
    4098: { skillType: EFFECT, trait: 'derangement', effect: 'silence', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 600, effectRange: 1100 },
    4099: { skillType: EFFECT, trait: 'buff', effect: 'npc_berserk', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, castRange: 400, effectRange: 900, aggroPoints: 100, statsByLevel: { pAtkMul: [1.05, 1.08], mAtkMul: [1.1, 1.16], pDefMul: [0.95, 0.92], mDefMul: [0.90, 0.84], pAtkSpdMul: [1.05, 1.08], castSpdMul: [1.05, 1.08], runSpdAdd: [5, 8] } },
    4137: { skillType: DAMAGE, trait: 'water', target: 'enemy', sourceTarget: 'area', radius: 200, ssBoost: 1, castRange: 500, effectRange: 1000 },
    4138: { skillType: DAMAGE, trait: 'magic', target: 'corpse_mob', sourceTarget: 'area', radius: 200, ssBoost: 1, castRange: 900, effectRange: 1400, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95] },
    4139: { skillType: DAMAGE, trait: 'fire', target: 'enemy', sourceTarget: 'aura', radius: 150, ssBoost: 1 },
    4163: { skillType: EFFECT, trait: 'buff', effect: 'npc_self_damage_shield', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, stats: { reflectDam: 20 } },
    4230: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, castRange: 2500, effectRange: 3000 },
    4259: { skillType: EFFECT, trait: 'poison', effect: 'toxic_smoke', effectType: 'debuff', target: 'enemy', sourceTarget: 'area', radius: 200, ssBoost: 1, baseLandRate: 80, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRangeByLevel: [500, 600, 600, 750, 750, 750, 750, 750, 750, 750, 750, 750], effectRange: 1000, dot: { count: 10, intervalMs: 3000, damageByLevel: [12, 18, 24, 31, 38, 44, 48, 48, 50, 50, 51, 51] } },
    4378: { skillType: EFFECT, trait: 'buff', effect: 'self_damage_shield', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, stats: { reflectDam: 20 } },
    4710: { skillType: DAMAGE_EFFECT, trait: 'physical', effectTrait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', isMagic: false, ssBoost: 1, baseLandRate: 15, levelDepend: 1, overHit: true, durationMs: 9000 },
    4712: { skillType: DAMAGE, trait: 'magic', target: 'enemy', isMagic: true, ssBoost: 1 },
    4711: { skillType: EFFECT, trait: 'buff', effect: 'wild_defense', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, stats: { immobile: true, pDefMul: 5, mDefMul: 5, pAtkSpdMul: 0.3, runSpdMul: 0.1 } },
    4721: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, castRange: 40, effectRange: 200 },
    4723: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, castRange: 40, effectRange: 200 },
    4732: { skillType: BLOW, trait: 'dagger', target: 'enemy', ssBoost: 1, blowChance: 50, castRange: 40, effectRange: 200 },
    4733: { skillType: BLOW, trait: 'dagger', target: 'enemy', ssBoost: 1, blowChance: 50, castRange: 40, effectRange: 200 },
    4738: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, castRange: 40, effectRange: 200 },
    4100: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 600, effectRange: 1100 },
    4101: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'aura', radius: 150, ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95] },
    4102: { skillType: EFFECT, trait: 'fire', effect: 'npc_fire_weakness', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 100, levelDepend: 1, magicLevelByLevel: [20, 70], castRange: 600, effectRange: 1100, statsByLevel: { fireVuln: [1.15, 1.20] } },
    4161: { skillType: GET_PLAYER, trait: 'magic', target: 'enemy', ssBoost: 0, castRange: 600, effectRange: 1100 },
    4103: { skillType: EFFECT, trait: 'buff', effect: 'npc_ultimate_evasion', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, aggroPoints: 100, statsByLevel: { pEvasionRateAdd: [20, 25] } },
    4104: { skillType: EFFECT, trait: 'fire', effect: 'flame', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRateByLevel: [2, 3, 4, 5, 6, 7, 8, 8, 9, 9, 10, 10], levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 600, effectRange: 1100, dot: { count: 30, intervalMs: 3000, damageByLevel: [14, 21, 30, 40, 51, 61, 68, 68, 75, 75, 81, 81] } },
    4105: { skillType: DAMAGE, trait: 'magic', target: 'enemy', ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 600, effectRange: 1100 },
    4106: { skillType: DAMAGE_EFFECT, trait: 'physical', effectTrait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 1100, ssBoost: 1, baseLandRate: 80, levelDepend: 1, magicLevel: 70, coolTime: 2000 },
    4107: { skillType: DAMAGE_EFFECT, trait: 'physical', effectTrait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 1100, ssBoost: 1, baseLandRate: 80, levelDepend: 1, magicLevel: 70, coolTime: 3000 },
    4108: { skillType: EFFECT, trait: 'fear', effect: 'fear', effectType: 'debuff', target: 'enemy', sourceTarget: 'area', radius: 400, ssBoost: 0, baseLandRate: 40, levelDepend: 1, magicLevel: 70, castRange: 600, effectRange: 1100, coolTime: 2700 },
    4109: { skillType: EFFECT, trait: 'debuff', effect: 'curse_of_antharas', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 850, ssBoost: 0, baseLandRate: 90, levelDepend: 1, magicLevel: 70, coolTime: 1200, stats: { pAccuracyCombatAdd: -19, pEvasionRateAdd: -19, mAtkMul: 0.85, pCritRateMul: -0.9, mDefMul: 0.6, pAtkSpdMul: 0.75, runSpdMul: 0.5, pAtkMul: 0.85, pDefMul: 0.6, castSpdMul: 0.75 } },
    4110: { skillType: DAMAGE, trait: 'fire', target: 'enemy', ssBoost: 1, levelDepend: 1, magicLevel: 70, castRange: 500, effectRange: 1000, coolTime: 2700 },
    4111: { skillType: EFFECT, trait: 'paralyze', effect: 'petrification', effectType: 'debuff', target: 'enemy', sourceTarget: 'area', radius: 700, ssBoost: 0, baseLandRate: 10, levelDepend: 1, magicLevel: 70, castRange: 1000, effectRange: 1500, coolTime: 1800, stackFamily: 'turn_stone', stackOrder: 30 },
    4112: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'area', radius: 100, ssBoost: 1, overHit: true, levelDepend: 1, magicLevel: 70, castRange: 50, effectRange: 400, coolTime: 800 },
    4113: { skillType: DAMAGE, trait: 'physical', target: 'enemy', sourceTarget: 'area', radius: 100, ssBoost: 1, overHit: true, levelDepend: 1, magicLevel: 70, castRange: 50, effectRange: 400, coolTime: 800 },
    4114: { skillType: DAMAGE, trait: 'fire', target: 'enemy', sourceTarget: 'area', radius: 200, ssBoost: 1, magicLevel: 65, castRange: 1100, effectRange: 1600, mpInitialConsume: 18 },
    4117: { skillType: EFFECT, trait: 'paralyze', effect: 'paralyze', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 50, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 400, effectRange: 900 },
    4118: { skillType: EFFECT, trait: 'paralyze', effect: 'paralyze', effectType: 'debuff', target: 'enemy', sourceTarget: 'area', radius: 200, ssBoost: 0, baseLandRate: 25, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70], castRange: 300, effectRange: 800 },
    4119: { skillType: EFFECT, trait: 'debuff', effect: 'accuracy_down', effectType: 'debuff', target: 'enemy', ssBoost: 0, baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [20, 40, 70], castRange: 600, effectRange: 1100, statsByLevel: { pAccuracyCombatAdd: [-11, -12, -13] } },
    4120: { skillType: DAMAGE_EFFECT, trait: 'physical', effectTrait: 'shock', effect: 'stun', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 50, overHit: true, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 700, effectRange: 1200 },
    4123: { skillType: AGGRO_DAMAGE, trait: 'derangement', target: 'enemy', ssBoost: 0, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 400, effectRange: 900 },
    4124: { skillType: DAMAGE, trait: 'physical', target: 'enemy', ssBoost: 1, levelDepend: 1, magicLevelByLevel: [10, 20, 30, 40, 50, 60, 70, 75, 80, 85, 90, 95], castRange: 700, effectRange: 1200 },
    4125: { skillType: NOT_DONE, trait: 'not_used_c4', target: 'self', ssBoost: 0, notUsedInC4: true },
    4338: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    7029: { skillType: EFFECT, trait: 'buff', effect: 'super_haste', effectType: 'buff', target: 'self', ssBoost: 0, baseLandRate: 100, operateType: 'toggle', statsByLevel: { runSpdMul: [1.5, 2, 3, 4], pReuseDiv: [1, 2, 4, 30], mReuseDiv: [1, 2, 4, 30], castSpdMul: [1.5, 1.8, 3, 4], pAtkSpdMul: [1.2, 1.5, 2, 3] } },
    7030: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    7031: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    7032: { skillType: SUMMON, trait: 'summon', target: 'self', ssBoost: 0 },
    1229: { skillType: HOT, trait: 'buff', effect: 'chant_of_life', effectType: 'buff', target: 'party', radius: 1000, maxLevel: 18, baseLandRate: 100, stackOrderByLevel: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18], hot: { count: 15, intervalMs: 1000, healByLevel: [12, 15, 18, 23, 27, 31, 35, 39, 43, 45, 46, 58, 50, 52, 53, 55, 56, 58] } },
    1240: { skillType: EFFECT, trait: 'buff', effect: 'guidance', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { pAccuracyCombatAdd: [2, 3, 4] } },
    1242: { skillType: EFFECT, trait: 'buff', effect: 'death_whisper', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { pCritDamageMul: [1.25, 1.3, 1.35] } },
    1243: { skillType: EFFECT, trait: 'buff', effect: 'bless_shield', effectType: 'buff', target: 'friendly', maxLevel: 6, baseLandRate: 100, statsByLevel: { rShldMul: [1.05, 1.1, 1.15, 1.2, 1.25, 1.3] } },
    1246: { skillType: EFFECT, trait: 'derangement', effect: 'silence', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 40, magicLevelByLevel: [48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74] },
    1247: { skillType: EFFECT, trait: 'debuff', effect: 'seal_of_scourge', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, maxLevel: 14, baseLandRate: 80, magicLevelByLevel: [40, 44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74], stats: { regHp: 0 } },
    1248: { skillType: EFFECT, trait: 'debuff', effect: 'seal_of_suspension', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 60, magicLevelByLevel: [48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74], stats: { mReuseMul: 3, pReuseMul: 3 } },
    1249: { skillType: EFFECT, trait: 'buff', effect: 'vision_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, baseLandRate: 100, statsByLevel: { pAccuracyCombatAdd: [2, 3, 4] } },
    1250: { skillType: EFFECT, trait: 'buff', effect: 'protection_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, baseLandRate: 100, statsByLevel: { rShldMul: [1.3, 1.4, 1.5] } },
    1251: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_fury', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { pAtkSpdMul: [1.15, 1.33] } },
    1252: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_evasion', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { pEvasionRateAdd: [2, 3, 4] } },
    1253: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_rage', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { pCritDamageMul: [1.3, 1.4, 1.5] } },
    1256: { skillType: HOT, trait: 'buff', effect: 'heart_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, maxLevel: 13, ssBoost: 0, stackOrderByLevel: [6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18], hot: { count: 15, intervalMs: 1000, healByLevel: [31, 35, 39, 43, 45, 46, 48, 50, 52, 53, 55, 56, 58] } },
    1257: { skillType: EFFECT, trait: 'buff', effect: 'decrease_weight', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { maxLoad: [3000, 6000, 9000] } },
    1258: { skillType: HEAL_PERCENT, trait: 'heal', target: 'friendly', ssBoost: 0, healPowerByLevel: [15, 20, 25, 30] },
    1259: { skillType: EFFECT, trait: 'buff', effect: 'resist_shock', effectType: 'buff', target: 'friendly', maxLevel: 4, baseLandRate: 100, statsByLevel: { stunResist: [15, 20, 30, 40] } },
    1260: { skillType: EFFECT, trait: 'buff', effect: 'tact_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, baseLandRate: 100, statsByLevel: { pEvasionRateAdd: [2, 3, 4] } },
    1261: { skillType: EFFECT, trait: 'buff', effect: 'rage_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, baseLandRate: 100, statsByLevel: {
        mAtkMul: [1.1, 1.16],
        pAtkMul: [1.05, 1.08],
        pDefMul: [0.95, 0.92],
        mDefMul: [0.90, 0.84],
        castSpdMul: [1.05, 1.08],
        pAtkSpdMul: [1.05, 1.08],
        runSpdAdd: [5, 8]
    } },
    1262: { skillType: EFFECT, trait: 'buff', effect: 'transfer_pain', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsumeByLevel: [7, 9, 11, 11, 13], toggleMpPerLevel: true, toggleMpConsume: 0.2, toggleIntervalMs: 3000, statsByLevel: { transDam: [10, 20, 30, 40, 50] } },
    1283: { skillType: EFFECT, trait: 'buff', effect: 'soul_guard', effectType: 'buff', target: 'self', baseLandRate: 100, operateType: 'toggle', mpInitialConsumeByLevel: [8, 9, 10, 11, 11, 11, 12, 12, 13, 13, 13, 14, 14], toggleMpConsumeByLevel: [5, 6, 6, 7, 8, 8, 8, 8, 9, 9, 9, 10, 10], toggleIntervalMs: 1000, statsByLevel: { pDefAdd: [293.3, 333.2, 375.9, 421.4, 445.5, 469.7, 494.9, 520.1, 546, 571.9, 598.5, 625.8, 653.1] } },
    1263: { skillType: EFFECT, trait: 'debuff', effect: 'curse_gloom', effectType: 'debuff', target: 'enemy', baseLandRate: 80, levelDepend: 2, magicLevelByLevel: [44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74], durationMs: 15000, castRange: 900, effectRange: 1400, stats: { mDefMul: 0.77 } },
    1272: { skillType: EFFECT, trait: 'fear', effect: 'fear', effectType: 'debuff', target: 'enemy', sourceTarget: 'aura', radius: 200, baseLandRate: 80, levelDepend: 1, magicLevelByLevel: [44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74] },
    1264: { skillType: DAMAGE, trait: 'holy', target: 'enemy', ssBoost: 1, overHit: true, baseLandRate: 92, magicLevelByLevel: [25, 30, 35], castRange: 750, effectRange: 1250 },
    1265: { skillType: DAMAGE, trait: 'holy', target: 'enemy', ssBoost: 1, overHit: true, baseLandRate: 92, magicLevelByLevel: [40, 44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74], castRange: 900, effectRange: 1400 },
    1266: { skillType: DAMAGE, trait: 'dark', target: 'enemy', ssBoost: 1, overHit: true, baseLandRate: 92, magicLevelByLevel: [25, 30, 35], castRange: 750, effectRange: 1250 },
    1267: { skillType: DAMAGE, trait: 'dark', target: 'enemy', ssBoost: 1, overHit: true, baseLandRate: 92, magicLevelByLevel: [40, 44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74], castRange: 900, effectRange: 1400 },
    1268: { skillType: EFFECT, trait: 'buff', effect: 'vampiric_rage', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { absorbDam: [6, 7, 8, 9] } },
    1269: { skillType: EFFECT, trait: 'debuff', effect: 'curse_disease', effectType: 'debuff', target: 'enemy', baseLandRate: 80, stats: { regHp: 0.5 } },
    1271: { skillType: HEAL_PERCENT, trait: 'heal', target: 'party', radius: 1000, ssBoost: 0, healPowerByLevel: [100], condition: { actorHpPercentAtMost: 25 } },
    1273: { skillType: AGGRO_REMOVE, trait: 'derangement', target: 'enemy', sourceTarget: 'aura', radius: 200, ssBoost: 0, baseLandRate: 100, magicLevelByLevel: [44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74] },
    1274: { skillType: DAMAGE, trait: 'magic', target: 'enemy', ssBoost: 1, baseLandRate: 92, magicLevelByLevel: [20, 25, 30, 35], castRange: 400, effectRange: 900 },
    1275: { skillType: DAMAGE, trait: 'magic', target: 'enemy', ssBoost: 1, baseLandRate: 92, magicLevelByLevel: [40, 44, 48, 52, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74], castRange: 400, effectRange: 900 },
    1282: { skillType: EFFECT, trait: 'buff', effect: 'speed_of_paagrio', effectType: 'buff', target: 'ally', radius: 400, baseLandRate: 100, statsByLevel: { runSpdAdd: [20, 33] } },
    1285: { skillType: SEED, trait: 'fire', effect: 'seed_of_fire', effectType: 'debuff', target: 'enemy', ssBoost: 0, seedDurationMs: 5000, castRange: 600, effectRange: 1100, aggroPoints: 100 },
    1286: { skillType: SEED, trait: 'water', effect: 'seed_of_water', effectType: 'debuff', target: 'enemy', ssBoost: 0, seedDurationMs: 5000, castRange: 600, effectRange: 1100, aggroPoints: 100 },
    1287: { skillType: SEED, trait: 'wind', effect: 'seed_of_wind', effectType: 'debuff', target: 'enemy', ssBoost: 0, seedDurationMs: 5000, castRange: 600, effectRange: 1100, aggroPoints: 100 },
    1284: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_revenge', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { reflectDam: [10, 15, 20] } },
    1288: { skillType: DAMAGE, trait: 'magic', target: 'enemy', ssBoost: 1, baseLandRate: 92, magicLevel: 68, castRange: 900, effectRange: 1400, condition: { elementalSeeds: { various: 2 } } },
    1305: { skillType: COMBAT_POINT_HEAL, trait: 'heal', target: 'ally', radius: 400, ssBoost: 0, healPowerByLevel: [616, 636, 654, 671, 687] },
    1299: { skillType: EFFECT, trait: 'buff', effect: 'servitor_ultimate_defense', effectType: 'buff', target: 'pet', baseLandRate: 100, statsByLevel: { pDefAdd: [1800, 3600], mDefAdd: [1350, 2700] } },
    1300: { skillType: CLEANSE, trait: 'cleanse', target: 'pet', ssBoost: 0, castRange: 600, effectRange: 1100, cleanse: [{ category: 'poison', maxLevelByLevel: [3, 7, 9] }, { category: 'bleed', maxLevelByLevel: [3, 7, 9] }], negateStats: ['POISON', 'BLEED'], negatePower: 3 },
    1301: { skillType: CLEANSE, trait: 'cleanse', target: 'pet', ssBoost: 0, castRange: 600, effectRange: 1100, cleanse: [{ category: 'root', maxLevel: 3 }, { category: 'paralyze', maxLevel: 3 }, { category: 'debuff', maxLevel: 3 }], negateStats: ['ROOT', 'PARALYZE', 'DEBUFF'], negatePower: 3 },
    1303: { skillType: EFFECT, trait: 'buff', effect: 'wild_magic', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { mCritRateMul: [3, 4] } },
    1304: { skillType: EFFECT, trait: 'buff', effect: 'advanced_block', effectType: 'buff', target: 'friendly', baseLandRate: 100, statsByLevel: { sDefMul: [1.6, 1.8, 2] } },
    1307: { skillType: EFFECT, trait: 'buff', effect: 'prayer', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { gainHpMul: [1.08, 1.1, 1.12] } },
    1308: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_predator', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { pCritRateMul: [1.2, 1.25, 1.3] } },
    1311: { skillType: HEAL_PERCENT, trait: 'heal', effect: 'body_of_avatar', effectType: 'buff', target: 'party', radius: 1000, ssBoost: 0, healPowerByLevel: [15, 20, 25, 30, 35, 40], statsByLevel: { maxHpMul: [1.1, 1.15, 1.2, 1.25, 1.3, 1.35] } },
    1320: { skillType: PASSIVE, trait: 'craft', target: 'self', ssBoost: 0 },
    1321: { skillType: DUMMY, trait: 'craft', target: 'self', ssBoost: 0 },
    1322: { skillType: DUMMY, trait: 'craft', target: 'self', ssBoost: 0 },
    1309: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_eagle', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { pAccuracyCombatAdd: [2, 3, 4] } },
    1310: { skillType: EFFECT, trait: 'buff', effect: 'chant_of_vampire', effectType: 'buff', target: 'party', radius: 1000, baseLandRate: 100, statsByLevel: { absorbDam: [6, 7, 8, 9] } },
    1306: { skillType: COMBAT_POINT_HEAL, trait: 'heal', target: 'friendly', ssBoost: 0, healPowerByLevel: [745, 767, 789, 811, 834, 858], castRange: 600, effectRange: 1100 },
    1289: { skillType: DAMAGE_EFFECT, trait: 'fire', effect: 'inferno', effectType: 'debuff', target: 'enemy', durationMs: 15000, ssBoost: 1, baseLandRate: 92, magicLevel: 70, castRange: 900, effectRange: 1400, condition: { elementalSeeds: { fire: 2 } }, dot: { count: 15, intervalMs: 1000, damage: 118 } },
    1290: { skillType: DAMAGE_EFFECT, trait: 'water', effect: 'blizzard', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 92, magicLevel: 70, castRange: 900, effectRange: 1400, durationMs: 120000, condition: { elementalSeeds: { water: 2 } }, stats: { runSpdMul: 0.5 } },
    1298: { skillType: EFFECT, trait: 'slow', effect: 'mass_slow', effectType: 'debuff', target: 'enemy', sourceTarget: 'area', radius: 200, baseLandRate: 40, levelDepend: 1, magicLevelByLevel: [61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74], castRange: 500, effectRange: 1000, stats: { runSpdMul: 0.5 } },
    1297: { skillType: PASSIVE, trait: 'passive', target: 'self', maxLevel: 6, conditionalStats: [
        { condition: { moving: true, walking: true }, statsByLevel: { regMpAdd: [3.2, 4.0, 4.3, 5.1, 5.8, 6.2] } },
        { condition: { moving: false, seated: false }, statsByLevel: { regMpAdd: [2.6, 3.2, 3.5, 4.1, 4.7, 4.9] } }
    ] },
    1291: { skillType: DAMAGE_EFFECT, trait: 'wind', effect: 'demon_wind', effectType: 'debuff', target: 'enemy', ssBoost: 1, baseLandRate: 92, magicLevel: 70, castRange: 900, effectRange: 1400, durationMs: 120000, condition: { elementalSeeds: { wind: 2 } }, stats: { regHp: 0.5 } },
    1292: { skillType: DAMAGE, trait: 'magic', target: 'enemy', ssBoost: 1, baseLandRate: 92, magicLevel: 72, castRange: 900, effectRange: 1400, condition: { elementalSeeds: { water: 1, wind: 1 } } },
    1293: { skillType: DAMAGE, trait: 'water', target: 'enemy', ssBoost: 1, baseLandRate: 92, magicLevel: 72, castRange: 900, effectRange: 1400, condition: { elementalSeeds: { fire: 1, wind: 1 } } },
    1294: { skillType: DAMAGE, trait: 'wind', target: 'enemy', ssBoost: 1, baseLandRate: 92, magicLevel: 72, castRange: 900, effectRange: 1400, condition: { elementalSeeds: { fire: 1, water: 1 } } },
    1295: { skillType: DAMAGE, trait: 'water', target: 'enemy', sourceTarget: 'area', radius: 200, ssBoost: 1, baseLandRate: 92, magicLevelByLevel: [58, 60, 62, 64, 66, 68, 70, 72, 74], castRange: 500, effectRange: 1000 },
    1296: { skillType: DAMAGE, trait: 'fire', target: 'enemy', sourceTarget: 'area', radius: 100, ssBoost: 1, baseLandRate: 92, magicLevelByLevel: [58, 60, 62, 64, 66, 68, 70, 72, 74], castRange: 500, effectRange: 1000 }
};

const SELF_NAME_PATTERNS = [
    /^dash$/i,
    /^self heal$/i,
    /^ultimate /i,
    /^totem spirit /i,
    /^war cry$/i,
    /^rage$/i,
    /^rapid shot$/i,
    /^deflect arrow$/i,
    / aura$/i,
    /^detect /i
];

function resolve(skill = {}) {
    const name = String(skill.name || '');
    const id = Number(skill.selfId);
    const rule = petSkillRules[id] ? { ...petSkillRules[id], ...RULES[id] } : RULES[id] || {};
    const inferred = infer(skill, name);
    // A sourced pure-damage rule can explicitly clear a name-inferred buff.
    const effect = Object.prototype.hasOwnProperty.call(rule, 'effect') ? rule.effect : inferred.effect;
    const sourcedStackFamily = STACK_FAMILY_BY_SKILL_ID[Number(skill.selfId)]
        || CONTROL_STACK_FAMILY_BY_EFFECT[effect]
        || null;
    const target = rule.target || inferred.target;

    const semantic = {
        skillType: rule.skillType || inferred.skillType,
        target,
        sourceTarget: rule.sourceTarget || inferred.sourceTarget || null,
        // L2Skill's C4 default is 80. Party skills with a wider native area
        // carry their source-backed radius explicitly in RULES above.
        radius: resolveByLevel(rule.radiusByLevel, skill.level) ?? rule.radius ?? inferred.radius ?? (target === 'party' ? 80 : 0),
        effect,
        effectType: Object.prototype.hasOwnProperty.call(rule, 'effectType') ? rule.effectType : inferred.effectType,
        effectTargetKind: rule.effectTargetKind || inferred.effectTargetKind || null,
        selfEffect: rule.selfEffect || inferred.selfEffect || null,
        trait: rule.trait || inferred.trait,
        isMagic: rule.isMagic,
        effectTrait: rule.effectTrait || inferred.effectTrait || null,
        ssBoost: rule.ssBoost ?? inferred.ssBoost,
        baseLandRate: resolveByLevel(rule.baseLandRateByLevel, skill.level) ?? rule.baseLandRate ?? inferred.baseLandRate,
        baseCritRate: resolveByLevel(rule.baseCritRateByLevel, skill.level) ?? rule.baseCritRate ?? null,
        levelDepend: rule.levelDepend ?? inferred.levelDepend ?? 0,
        magicLevel: resolveByLevel(rule.magicLevelByLevel, skill.level) ?? rule.magicLevel ?? null,
        blowChance: rule.blowChance ?? inferred.blowChance,
        healPower: resolveByLevel(rule.healPowerByLevel, skill.level) ?? rule.healPower ?? null,
        manaPower: resolveByLevel(rule.manaPowerByLevel, skill.level) ?? rule.manaPower ?? null,
        manaHealPercent: rule.manaHealPercent ?? null,
        cpDamagePercent: resolveByLevel(rule.cpDamagePercentByLevel, skill.level),
        absorbPart: resolveByLevel(rule.absorbPartByLevel, skill.level) ?? rule.absorbPart ?? inferred.absorbPart ?? 0,
        absorbAbs: resolveByLevel(rule.absorbAbsByLevel, skill.level) ?? rule.absorbAbs ?? inferred.absorbAbs ?? 0,
        dot: rule.dot || inferred.dot || null,
        manaDot: rule.manaDot || inferred.manaDot || null,
        manaHot: rule.manaHot || inferred.manaHot || null,
        hot: resolveHot(rule, inferred, skill.level),
        cleanse: resolveCleanse(rule, inferred, skill.level),
        lethal: Object.prototype.hasOwnProperty.call(rule, 'lethal') ? rule.lethal : (inferred.lethal || null),
        condition: rule.condition || inferred.condition || null,
        requires: rule.requires || inferred.requires || null,
        maxCharges: resolveByLevel(rule.maxChargesByLevel, skill.level) ?? rule.maxCharges ?? null,
        chargeOnUse: rule.chargeOnUse ?? null,
        aggroPoints: resolveByLevel(rule.aggroPointsByLevel, skill.level) ?? rule.aggroPoints ?? inferred.aggroPoints ?? 0,
        overHit: rule.overHit || inferred.overHit || false,
        unlockDoorChance: resolveByLevel(rule.unlockDoorChanceByLevel, skill.level) ?? rule.unlockDoorChance ?? null,
        castRange: resolveByLevel(rule.castRangeByLevel, skill.level) ?? rule.castRange ?? null,
        effectRange: resolveByLevel(rule.effectRangeByLevel, skill.level) ?? rule.effectRange ?? null,
        staticReuse: rule.staticReuse || false,
        staticHitTime: rule.staticHitTime || false,
        hitTime: resolveByLevel(rule.hitTimeByLevel, skill.level) ?? rule.hitTime ?? null,
        coolTime: resolveByLevel(rule.coolTimeByLevel, skill.level) ?? rule.coolTime
            ?? (Array.isArray(NEXT_ACTION_ATTACK_COOL_TIME[skill.selfId])
                ? resolveByLevel(NEXT_ACTION_ATTACK_COOL_TIME[skill.selfId], skill.level)
                : NEXT_ACTION_ATTACK_COOL_TIME[skill.selfId]) ?? null,
        reuseTime: resolveByLevel(rule.reuseTimeByLevel, skill.level) ?? rule.reuseTime ?? null,
        durationMs: resolveByLevel(rule.durationMsByLevel, skill.level) ?? rule.durationMs ?? null,
        power: resolveByLevel(rule.powerByLevel, skill.level) ?? rule.power ?? null,
        mpConsume: resolveByLevel(rule.mpConsumeByLevel, skill.level) ?? rule.mpConsume ?? null,
        hpConsume: resolveByLevel(rule.hpConsumeByLevel, skill.level) ?? rule.hpConsume ?? null,
        mpInitialConsume: resolveByLevel(rule.mpInitialConsumeByLevel, skill.level) ?? rule.mpInitialConsume ?? null,
        toggleMpConsume: resolveByLevel(rule.toggleMpConsumeByLevel, skill.level) ?? rule.toggleMpConsume ?? null,
        toggleHpConsume: resolveByLevel(rule.toggleHpConsumeByLevel, skill.level) ?? rule.toggleHpConsume ?? null,
        toggleIntervalMs: rule.toggleIntervalMs ?? null,
        toggleMpPerLevel: rule.toggleMpPerLevel === true,
        stopAtFullHp: rule.stopAtFullHp === true,
        itemConsumeId: resolveByLevel(rule.itemConsumeIdByLevel, skill.level) ?? rule.itemConsumeId ?? null,
        itemConsumeCount: rule.itemConsumeCount ?? null,
        createItemId: rule.createItemId ?? null,
        createItemCount: rule.createItemCount ?? null,
        seedDurationMs: rule.seedDurationMs ?? null,
        npcId: rule.npcId ?? null,
        teleportWhereType: rule.teleportWhereType ?? null,
        blessedSpiritshot: rule.blessedSpiritshot || false,
        element: rule.element ?? null,
        multiplier: rule.multiplier ?? null,
        isPotion: rule.isPotion || false,
        feed: rule.feed ?? null,
        cosmeticValue: rule.cosmeticValue ?? null,
        operateType: rule.operateType ?? null,
        negateStats: rule.negateStats || null,
        negateId: rule.negateId || null,
        negatePower: rule.negatePower ?? null,
        notUsedInC4: rule.notUsedInC4 || false,
        dispellable: rule.dispellable,
        nextActionAttack: Object.prototype.hasOwnProperty.call(NEXT_ACTION_ATTACK_COOL_TIME, Number(skill.selfId)),
        isDance: rule.isDance === true,
        nextDanceCost: rule.nextDanceCost ?? 0,
        turnBack: rule.turnBack === true,
        removeTarget: rule.removeTarget === true,
        spoilOnHit: rule.spoilOnHit === true,
        maxLevel: rule.maxLevel ?? null,
        mobOnly: rule.mobOnly || inferred.mobOnly || false,
        confusionMobOnly: rule.confusionMobOnly || false,
        undeadOnly: rule.undeadOnly || inferred.undeadOnly || false,
        maxCancelled: rule.maxCancelled ?? inferred.maxCancelled,
        stackFamily: rule.stackFamily || sourcedStackFamily,
        stackOrder: resolveByLevel(rule.stackOrderByLevel, skill.level)
            ?? rule.stackOrder
            ?? (Array.isArray(STACK_ORDER_BY_SKILL_ID[id])
                ? resolveByLevel(STACK_ORDER_BY_SKILL_ID[id], skill.level)
                : STACK_ORDER_BY_SKILL_ID[id])
            ?? (CONTROL_STACK_FAMILY_BY_EFFECT[effect] ? 1 : null)
            ?? null,
        baneStackFamilies: rule.baneStackFamilies || null
    };
    semantic.stats = resolveStats(rule, inferred, skill.level);
    semantic.stackOrder = semantic.stackOrder ?? stackOrderFromStats(semantic.stackFamily, semantic.stats, skill.level);
    semantic.conditionalStats = resolveConditionalStats(rule, skill.level);
    semantic.situationalStats = resolveSituationalStats(rule, skill.level);
    return semantic;
}

// resolve() reads only these skill fields and the static rule tables, so one
// result serves every skill with the same values. Profile builds rebuild a
// bot's whole skill list per decision; they share these results read-only.
const RESOLVED_LIMIT = 20000;
const resolved = new Map();
// The same memo found without building its text key, which cost the worker
// ~2 % of its time: selfId -> level -> entries { name, power, buff, spell,
// distance, semantic }, each holding the key map's value for its key. Equal
// values give the same key text, so a hit returns what the key map would.
// Emptied with the key map, and alone at RESOLVED_LIMIT entries (a carrier
// whose fields differ by type only, 5 and '5', adds an entry per type).
const resolvedByField = new Map();
let resolvedFields = 0;

// The heals a spiritshot strengthens (x1.3, blessed x1.5), in hot and cold combat.
const SHOT_BOOSTED_HEALS = new Set([HEAL, HEAL_HOT, HEAL_CLEANSE]);
function shotBoostsHeal(skillType) {
    return SHOT_BOOSTED_HEALS.has(skillType);
}

// Area, frontal-area and aura skills strike every enemy around their centre.
// C4 skill data has no target limit for them.
const AREA_SOURCE_TARGETS = new Set(['area', 'front_area', 'aura']);
function hitsArea(semantic = {}) {
    return AREA_SOURCE_TARGETS.has(semantic.sourceTarget);
}

// Lisvus callSkill notifies the target before the success roll. Hate removal
// must stay quiet, and a dagger blow provokes only through its landed damage.
// A corpse-centred area cast attacks its living victims; the corpse itself
// is excluded by the execution layer's living-target check.
function provokesNpc(semantic) {
    if (semantic.target !== 'enemy' && (semantic.target !== 'corpse_mob' || !hitsArea(semantic))) return false;
    switch (semantic.skillType) {
        case AGGRO_REMOVE:
        case AGGRO_REDUCE:
        case AGGRO_REDUCE_CHAR:
        case BLOW:
            return false;
        default:
            return true;
    }
}

function resolveCached(skill = {}) {
    const { selfId, level, name, power, buff, distance } = skill, spell = skill.spell === true;
    const entries = resolvedByField.get(selfId)?.get(level);
    if (entries) {
        for (const entry of entries) {
            if (entry.name === name && entry.power === power && entry.buff === buff && entry.spell === spell
                && entry.distance === distance) return entry.semantic;
        }
    }
    const semantic = resolveKeyed(skill, `${selfId}|${level}|${name}|${power}|${buff}|${spell}|${distance}`);
    if (resolvedFields >= RESOLVED_LIMIT) {
        resolvedByField.clear();
        resolvedFields = 0;
        require('../Bot/Economy/EconomyDiagnostics').count('skill_rules', 'field_index', 'clear');
    }
    let levels = resolvedByField.get(selfId);
    if (!levels) resolvedByField.set(selfId, levels = new Map());
    let list = levels.get(level);
    if (!list) levels.set(level, list = []);
    list.push({ name, power, buff, spell, distance, semantic });
    resolvedFields += 1;
    return semantic;
}

function resolveKeyed(skill, key) {
    let semantic = resolved.get(key);
    if (!semantic) {
        if (resolved.size >= RESOLVED_LIMIT) {
            resolved.clear();
            resolvedByField.clear();
            resolvedFields = 0;
            // SkillModels share these objects; a clear ends the sharing
            // for models built later, so the live check counts clears.
            require('../Bot/Economy/EconomyDiagnostics').count('skill_rules', 'cache', 'clear');
        }
        // Through the export, so a replaced resolve() (tests) applies here too.
        resolved.set(key, semantic = module.exports.resolve(skill));
    }
    return semantic;
}

function stackOrderFromStats(stackFamily, stats = {}, level = 1) {
    switch (stackFamily) {
        case 'possession': return 1;
        case 'SpeedUp': return Number(stats.runSpdAdd) || Number(level) || 1;
        case 'pAtk': return Number(stats.pAtkMul) || Number(level) || 1;
        case 'pDef': return Number(stats.pDefMul) || Number(level) || 1;
        case 'pAtkSpeedUp': return Number(stats.pAtkSpdMul) || Number(level) || 1;
        case 'mAtkSpeedUp': return Number(stats.castSpdMul) || Number(level) || 1;
        case 'mAtk': return Number(stats.mAtkMul) || Number(level) || 1;
        case 'MagicDefUp': return Number(stats.mDefMul) || Number(level) || 1;
        case 'MaxHPUp': return Number(stats.maxHpMul) || Number(level) || 1;
        case 'DmgShield': return Number(stats.reflectDam) || Number(level) || 1;
        default: return null;
    }
}

function resolveCleanse(rule, inferred, level) {
    return (rule.cleanse || inferred.cleanse || []).map((entry) => {
        const maxLevel = entry.maxLevelByLevel
            ? entry.maxLevelByLevel[Math.max(0, Math.min(entry.maxLevelByLevel.length - 1, (Number(level) || 1) - 1))]
            : entry.maxLevel;
        return { ...entry, maxLevel };
    });
}

function resolveByLevel(values, level) {
    if (!values) return null;
    const index = Math.max(0, Math.min(values.length - 1, (Number(level) || 1) - 1));
    return values[index];
}

function resolveHot(rule, inferred, level) {
    const hot = rule.hot || inferred.hot || null;
    if (!hot) return null;
    const heal = resolveByLevel(hot.healByLevel, level);
    return { ...hot, heal: heal ?? hot.heal };
}

function resolveStats(rule, inferred, level) {
    const stats = { ...(inferred.stats || {}), ...(rule.stats || {}) };
    Object.entries(rule.statsByLevel || {}).forEach(([stat, values]) => {
        const index = Math.max(0, Math.min(values.length - 1, (Number(level) || 1) - 1));
        stats[stat] = values[index];
    });
    return stats;
}

function resolveConditionalStats(rule, level) {
    return (rule.conditionalStats || []).map((entry) => ({
        condition: entry.condition || {},
        requires: entry.requires || null,
        stats: resolveStats(entry, {}, level)
    }));
}

function resolveSituationalStats(rule, level) {
    return (rule.situationalStats || []).map((entry) => ({
        position: entry.position,
        requires: entry.requires || null,
        stats: resolveStats(entry, {}, level)
    }));
}

function infer(skill, name) {
    const lower = name.toLowerCase();
    const power = Number(skill.power) || 0;
    const buffMs = Number(skill.buff) || 0;
    const spell = skill.spell === true;
    const selfTarget = Number(skill.distance) < 0 || SELF_NAME_PATTERNS.some((pattern) => pattern.test(name));

    if (lower.includes('heal')) {
        return { skillType: HEAL, target: selfTarget ? 'self' : 'friendly', trait: 'heal', ssBoost: 0 };
    }

    if (lower.includes('blow') || lower.includes('backstab')) {
        return {
            skillType: BLOW,
            target: 'enemy',
            trait: 'dagger',
            ssBoost: 1,
            blowChance: lower.includes('mortal') ? 50 : 70,
            lethal: lower.includes('deadly') || lower.includes('backstab') ? { halfKillChance: 5 } : null
        };
    }

    if (buffMs > 0) {
        const debuff = inferDebuff(name);
        if (debuff) {
            return {
                skillType: power > 1 ? DAMAGE_EFFECT : EFFECT,
                target: 'enemy',
                effect: debuff.effect,
                effectType: 'debuff',
                trait: debuff.trait,
                baseLandRate: debuff.baseLandRate,
                ssBoost: spell ? 1 : 0
            };
        }

        return {
            skillType: EFFECT,
            target: 'self',
            effect: normalizeKey(name),
            effectType: 'buff',
            trait: 'buff',
            baseLandRate: 100,
            ssBoost: 0
        };
    }

    return {
        skillType: DAMAGE,
        target: selfTarget ? 'self' : 'enemy',
        trait: spell ? 'magic' : 'physical',
        baseLandRate: spell ? 92 : 100,
        ssBoost: 1
    };
}

function inferDebuff(name) {
    const lower = name.toLowerCase();
    if (lower.includes('sleep')) return { effect: 'sleep', trait: 'sleep', baseLandRate: 70 };
    if (lower.includes('stun')) return { effect: 'stun', trait: 'shock', baseLandRate: 50 };
    if (lower.includes('poison')) return { effect: 'poison', trait: 'poison', baseLandRate: 70 };
    if (lower.includes('bleed')) return { effect: 'bleed', trait: 'bleed', baseLandRate: 70 };
    if (lower.includes('root')) return { effect: 'root', trait: 'root', baseLandRate: 70 };
    if (lower.includes('hex') || lower.includes('power break')) return { effect: normalizeKey(name), trait: 'debuff', baseLandRate: 80 };
    if (lower.includes('entangle') || lower.includes('cripple') || lower.includes('slow')) return { effect: 'slow', trait: 'slow', baseLandRate: 70 };
    return null;
}

function normalizeKey(name) {
    return String(name || '')
        .trim()
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, '_')
        .replace(/^_+|_+$/g, '');
}

function sourcedMaxLevel(skillId) {
    return Math.max(0, Number(RULES[Number(skillId)]?.maxLevel) || 0);
}

function materializeSourcedLevel(skillId, entry, level) {
    const rule = RULES[Number(skillId)] || {};
    const power = resolveByLevel(rule.powerByLevel, level) ?? rule.power ?? null;
    const mp = resolveByLevel(rule.mpConsumeByLevel, level) ?? rule.mpConsume ?? null;
    const hp = resolveByLevel(rule.hpConsumeByLevel, level) ?? rule.hpConsume ?? null;
    return {
        ...entry,
        level,
        ...(power !== null ? { power } : {}),
        ...(mp !== null ? { mp } : {}),
        ...(hp !== null ? { hp } : {})
    };
}

function expandSourcedLevels(skills = []) {
    return skills.map((skill) => {
        const maxLevel = sourcedMaxLevel(skill.selfId);
        if (maxLevel <= 0 || !Array.isArray(skill.levels) || skill.levels.length === 0) return skill;

        const levels = [...skill.levels].sort((a, b) => Number(a.level) - Number(b.level));
        const defined = new Set(levels.map((entry) => Number(entry.level)));
        let previous = levels[0];
        for (let level = 1; level <= maxLevel; level++) {
            const exact = levels.find((entry) => Number(entry.level) === level);
            if (exact) {
                previous = exact;
                continue;
            }
            if (!defined.has(level) && previous) {
                const expanded = materializeSourcedLevel(skill.selfId, previous, level);
                levels.push(expanded);
                defined.add(level);
                previous = expanded;
            }
        }
        levels.sort((a, b) => Number(a.level) - Number(b.level));
        return { ...skill, levels };
    });
}

module.exports = {
    DAMAGE,
    DAMAGE_EFFECT,
    DEATH_LINK,
    FATAL,
    DRAIN,
    HEAL,
    HEAL_PERCENT,
    BALANCE_LIFE,
    HEAL_HOT,
    HEAL_STATIC,
    HOT,
    EFFECT,
    PASSIVE,
    BLOW,
    CLEANSE,
    HEAL_CLEANSE,
    MANA_RECHARGE,
    MANA_HEAL,
    MANA_HOT,
    COMBAT_POINT_HEAL,
    COMBAT_POINT_DAMAGE,
    CREATE_ITEM,
    GIVE_SP,
    RESURRECT,
    RECALL,
    SOULSHOT,
    SPIRITSHOT,
    SUMMON,
    GET_PLAYER,
    SUMMON_PET,
    FEED_PET,
    BEAST_FEED,
    ENCHANT_WEAPON,
    ENCHANT_ARMOR,
    COSMETIC_FACE_LIFT,
    COSMETIC_HAIR_COLOR,
    COSMETIC_HAIR_STYLE,
    DUMMY,
    NOT_DONE,
    AGGRO_DAMAGE,
    AGGRO_REMOVE,
    AGGRO_REDUCE,
    AGGRO_REDUCE_CHAR,
    CANCEL,
    BANE,
    CHARGE,
    UNLOCK,
    SWEEP,
    SPOIL,
    SEED,
    DRAIN_SOUL,
    SOW,
    HARVEST,
    TAKE_CASTLE,
    SIEGE_FLAG,
    resolve,
    resolveCached,
    hitsArea,
    provokesNpc,
    shotBoostsHeal,
    normalizeKey,
    sourcedMaxLevel,
    expandSourcedLevels
};
