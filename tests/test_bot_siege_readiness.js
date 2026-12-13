'use strict';

const assert = require('node:assert/strict');
require('./helpers/databaseIsolation');
require('../src/Global');

const Data = invoke('GameServer/DataCache');
Data.init({ validate: false });

const { CASTLES, GLUDIO } = require('../src/GameServer/Siege/Rules');
const { profileFor } = require('../src/GameServer/Siege/BotSiegeProfiles');
const { planRoster, memberStrength } = require('../src/GameServer/Siege/BotSiegeReadiness');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const { skillsFor } = invoke('GameServer/Bot/Population/ColdCombatProfile');

const DION = CASTLES.find(castle => castle.town === 'dion_town');
const camp = profileFor(GLUDIO.id).camp;
const CLASSES = [5, 57, 57, 30, 17, 21, 34, 46, 33, 43, 9, 9, 12, 12, 40, 40, 17, 9,
    33, 16, 2, 46, 5, 2, 34, 17, 46];
const B_KIT = [79, 2376, 2379, 2415, 5714, 5730];
const C_KIT_WITH_C_HELM = [135, 356, 2414, 2462, 2438];

function inventoryFor(itemIds) {
    return Object.fromEntries(itemIds.map(selfId => {
        const item = Data.items.find(row => row.selfId === selfId);
        assert(item, `siege catalog item ${selfId} exists`);
        return [selfId, { selfId, amount: 1, equipped: true, slot: item.etc.slot }];
    }));
}

function makeMember(characterId, classId, itemIds, level = 65) {
    return {
        characterId,
        classId,
        level,
        accountName: `headless_${characterId % 100}`,
        inventory: inventoryFor(itemIds),
        loc: camp,
        stats: { classId, coldCombat: { skills: skillsFor({ classId, level }) } }
    };
}

// Positive baseline: calibrated Gludio 12 B + 15 C kit (with C helmet) scores exact 1.0 / 0.55.
const leaderId = 2000100;
const cFullBodyCHelm = makeMember(leaderId, 5, C_KIT_WITH_C_HELM);
const bFullKit = makeMember(leaderId, 5, B_KIT);
assert(Math.abs(memberStrength(bFullKit) - 1) < 1e-9, 'full B-grade Lv 65 tank scores 1.0');
assert(Math.abs(memberStrength(cFullBodyCHelm) - 0.55) < 1e-9, 'full C-grade Lv 65 tank with C helmet scores 0.55');

// Optional helmet parity: bots cannot acquire C-grade helmets (PersonalGearProgression.isCGradeHelmet),
// so D/NG/absent helmets must not drag complete C-grade or mixed B/C kits below C_GEAR (0.55).
const cFullBodyDHelm = makeMember(leaderId, 5, [135, 356, 45, 2462, 2438]);
const cFullBodyNgHelm = makeMember(leaderId, 5, [135, 356, 42, 2462, 2438]);
const cFullBodyNoHelm = makeMember(leaderId, 5, [135, 356, 2462, 2438]);
const cTwoPieceDHelm = makeMember(leaderId, 5, [135, 354, 381, 2462, 2438, 45]);
const cTwoPieceNgHelm = makeMember(leaderId, 5, [135, 354, 381, 2462, 2438, 42]);
const bChestCRestNgHelm = makeMember(leaderId, 5, [135, 2376, 381, 2462, 2438, 42]);

assert.equal(memberStrength(cFullBodyDHelm), memberStrength(cFullBodyCHelm),
    'D-grade helmet does not penalize complete C-grade full-body siege strength');
assert.equal(memberStrength(cFullBodyNgHelm), memberStrength(cFullBodyCHelm),
    'NG helmet does not penalize complete C-grade full-body siege strength');
assert.equal(memberStrength(cFullBodyNoHelm), memberStrength(cFullBodyCHelm),
    'full-body C-grade armor without helmet retains full 4-slot coverage');
assert.equal(memberStrength(cTwoPieceDHelm), memberStrength(cFullBodyCHelm),
    'complete 2-piece C-grade kit with D helmet reaches C_GEAR (0.55)');
assert.equal(memberStrength(cTwoPieceNgHelm), memberStrength(cFullBodyCHelm),
    'complete 2-piece C-grade kit with NG helmet reaches C_GEAR (0.55)');
assert.equal(memberStrength(bChestCRestNgHelm), memberStrength(cFullBodyCHelm),
    'mixed B-chest + C-legs/gloves/boots + NG helmet tank reaches C_GEAR (0.55)');

const liveHelmetClan = CLASSES.map((classId, index) => {
    const id = index ? 2000100 + index : leaderId;
    if (index === 0) return makeMember(id, classId, [135, 2376, 381, 2462, 2438, 42]);
    if (index < 12) return makeMember(id, classId, [79, 2376, 2379, 45, 5714, 5730]);
    return makeMember(id, classId, [135, 356, index % 2 ? 45 : 42, 2462, 2438]);
});
assert(planRoster(GLUDIO, liveHelmetClan, leaderId),
    'Gludio enrollment succeeds when Aggression tanks and C/B fighters wear D/NG helmets');
assert.equal(planRoster(DION, liveHelmetClan, leaderId), null,
    'positive calibration check: 27-member mixed Gludio clan still stays below Dion enrollment margin');

// Negative controls on the exact same tank/clan fixture.
const dArmorWithBHelm = makeMember(leaderId, 5, [135, 58, 59, 61, 553, 2415]);
const incompleteCArmor = makeMember(leaderId, 5, [135, 354, 381, 45]);
const hatOnly = makeMember(leaderId, 5, [135, 2415]);
assert(memberStrength(dArmorWithBHelm) < 0.55,
    'negative control: D-grade body armor with a B-grade helmet still fails C_GEAR');
assert(memberStrength(incompleteCArmor) < 0.55,
    'negative control: chest + legs + D helmet without gloves/boots still fails C_GEAR');
assert.equal(memberStrength(hatOnly), 0,
    'negative control: helmet alone grants zero siege armor strength');

const dArmorTankClan = liveHelmetClan.map(member => (
    Roles.isTank(member) ? makeMember(member.characterId, member.classId, [135, 58, 59, 61, 553, 2415]) : member
));
assert.equal(planRoster(GLUDIO, dArmorTankClan, leaderId), null,
    'negative control: replacing all Aggression tanks with D-grade body armor + B helmet fails Gludio tank gate');

const bKitLv55 = makeMember(leaderId, 5, B_KIT, 55);
const bKitOvergradeAHelmLv55 = makeMember(leaderId, 5, [79, 2376, 2379, 512, 5714, 5730], 55);
assert(memberStrength(bKitOvergradeAHelmLv55) < memberStrength(bKitLv55) * 0.5,
    'negative control: wearing an over-grade A helmet at Lv 55 still incurs grade expertise penalty');

console.log('Bot siege readiness optional helmet parity and negative controls passed');
