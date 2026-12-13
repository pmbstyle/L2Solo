const assert = require('assert');

require('../src/Global');

const World = invoke('GameServer/World/World');
const SocialAggro = invoke('GameServer/Npc/SocialAggro');
const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
const SkillEffects = invoke('GameServer/Skills/C4SkillEffects');
const Skill = invoke('GameServer/Model/Skill');
const EffectTicker = invoke('GameServer/Effects/EffectTicker');

function state({ dead = false, combat = false } = {}) {
    return {
        fetchDead: () => dead,
        fetchCombats: () => combat
    };
}

function npc(id, options = {}) {
    const model = {
        id,
        clanName: options.clanName ?? 'Goblin',
        helpRadius: options.helpRadius ?? 300,
        attackable: options.attackable ?? true,
        dead: options.dead ?? false,
        locX: options.locX ?? 0,
        locY: options.locY ?? 0,
        locZ: options.locZ ?? 0,
        state: state({ dead: options.stateDead, combat: options.combat }),
        assists: []
    };

    return {
        state: model.state,
        fetchId: () => model.id,
        fetchClanName: () => model.clanName,
        fetchClanHelpRadius: () => model.helpRadius,
        fetchAttackable: () => model.attackable,
        isDead: () => model.dead,
        fetchLocX: () => model.locX,
        fetchLocY: () => model.locY,
        fetchLocZ: () => model.locZ,
        fetchDestId: () => model.destId,
        enterCombatState(session, attacker) {
            model.destId = attacker.fetchId();
            model.assists.push({ session, attackerId: attacker.fetchId() });
        },
        assists: model.assists
    };
}

function attacker() {
    return {
        state: state(),
        fetchId: () => 2000001,
        fetchLocX: () => 10,
        fetchLocY: () => 0,
        fetchLocZ: () => 0
    };
}

const originalFetchNpcsInRadius = World.fetchNpcsInRadius;
const originalHasLineOfSight = GeodataEngine.hasLineOfSight;

try {
    GeodataEngine.hasLineOfSight = () => true;
    const attacked = npc(1001, { clanName: 'Goblin', helpRadius: 300 });
    const helper = npc(1002, { clanName: 'Goblin', locX: 250 });
    const otherClan = npc(1003, { clanName: 'Demonic', locX: 150 });
    const farHelper = npc(1004, { clanName: 'Goblin', locX: 301 });
    const busyHelper = npc(1005, { clanName: 'Goblin', locX: 100, combat: true });

    World.fetchNpcsInRadius = (x, y, radius) => {
        assert.strictEqual(x, attacked.fetchLocX(), 'social aggro lookup should start from the attacked NPC');
        assert.strictEqual(y, attacked.fetchLocY(), 'social aggro lookup should start from the attacked NPC');
        assert.strictEqual(radius, attacked.fetchClanHelpRadius(), 'social aggro lookup should use attacked NPC help radius');
        return [attacked, helper, otherClan, farHelper, busyHelper];
    };

    const helpers = SocialAggro.notifyClan({ name: 'player session' }, attacked, attacker());
    assert.deepStrictEqual(helpers.map((candidate) => candidate.fetchId()), [helper.fetchId()]);
    assert.strictEqual(helper.assists.length, 1, 'same-clan idle helper inside radius should assist');
    assert.strictEqual(helper.assists[0].attackerId, 2000001, 'helper should attack the same attacker');
    assert.strictEqual(otherClan.assists.length, 0, 'different clan should not assist');
    assert.strictEqual(farHelper.assists.length, 0, 'same clan outside help radius should not assist');
    assert.strictEqual(busyHelper.assists.length, 0, 'helper already in combat should not be retargeted');
    assert.strictEqual(
        SocialAggro.canAssist(helper, attacked, null, 'Goblin', 300),
        false,
        'a missing attacker must not crash or activate social aggro'
    );

    const upperFloorHelper = npc(1008, { clanName: 'Goblin', locX: 100, locZ: -9047 });
    const lowerFloorAttacked = npc(1009, { clanName: 'Goblin', locZ: -12089 });
    const lowerFloorAttacker = attacker();
    lowerFloorAttacker.fetchLocZ = () => -12089;
    assert.strictEqual(
        SocialAggro.canAssist(upperFloorHelper, lowerFloorAttacked, lowerFloorAttacker, 'Goblin', 300),
        false,
        'a clan helper must not assist an attacker from another dungeon floor'
    );
    const edgeFloorHelper = npc(1011, { clanName: 'Goblin', locX: 100, locZ: 600 });
    assert.strictEqual(
        SocialAggro.canAssist(edgeFloorHelper, attacked, attacker(), 'Goblin', 300),
        true,
        'the exact sourced social-assist Z boundary must remain eligible'
    );

    const hiddenHelper = npc(1010, { clanName: 'Goblin', locX: 100 });
    GeodataEngine.hasLineOfSight = () => false;
    assert.strictEqual(
        SocialAggro.canAssist(hiddenHelper, attacked, attacker(), 'Goblin', 300),
        false,
        'a clan helper must not receive an assist call through geodata'
    );
    GeodataEngine.hasLineOfSight = () => true;

    const blankClan = npc(1006, { clanName: '', helpRadius: 300 });
    const blankHelper = npc(1007, { clanName: '', locX: 100 });
    World.fetchNpcsInRadius = () => [blankClan, blankHelper];
    assert.deepStrictEqual(SocialAggro.notifyClan({}, blankClan, attacker()), [], 'blank clan should not make all nameless mobs social');
    assert.strictEqual(blankHelper.assists.length, 0, 'blank-clan helper should stay passive');

    for (const id of [122, 115]) {
        for (const resisted of [false, true]) {
            const victim = npc(1020);
            const ally = npc(1021, { locX: 100 });
            const outsider = npc(1022, { clanName: 'Demonic', locX: 100 });
            const caster = attacker();
            const skill = new Skill({ selfId: id, level: 1, spell: true });
            World.fetchNpcsInRadius = () => [victim, ally, outsider];
            try {
                const result = SkillEffects.execute({ actor: caster }, caster, victim, skill,
                    { rng: () => resisted ? 1 : 0, magicSkill: true });
                assert.strictEqual(result.effectResisted, resisted);
                assert.strictEqual(ally.fetchDestId(), caster.fetchId(), 'a landed or resisted debuff must call nearby clan help');
                assert.strictEqual(outsider.fetchDestId(), undefined, 'a hostile cast must retain clan assistance eligibility');
            } finally {
                EffectTicker.clearAll(victim);
            }
        }
    }
    // Loaded datapack regression checks for C4 hostile, clan/helpRadius, collision, and corpseTime integrity.
    const DataCache = invoke('GameServer/DataCache');
    const BotHuntingTargetPolicy = invoke('GameServer/Bot/AI/BotHuntingTargetPolicy');
    DataCache.init();
    const npcById = new Map(DataCache.npcs.map((entry) => [entry.selfId, entry]));

    for (const coreId of [12056, 12057, 12059]) {
        assert.strictEqual(npcById.get(coreId)?.template?.hostile, true, `Core-room NPC ${coreId} must be aggressive`);
        assert.strictEqual(npcById.get(coreId)?.clan?.clanName, 'curma_core_clan', `Core-room NPC ${coreId} must share Core clan`);
    }
    assert.strictEqual(npcById.get(12060)?.clan?.clanName, 'curma_core_clan', 'Premo (12060) must share Core clan');
    assert.strictEqual(npcById.get(12057)?.clan?.helpRadius, 1200, 'Validus (12057) helpRadius must be 1200');
    assert.strictEqual(npcById.get(12060)?.clan?.helpRadius, 1200, 'Premo (12060) helpRadius must be 1200');
    assert.strictEqual(npcById.get(12170)?.clan?.clanName, 'orfen_clan', 'Raikel (12170) must share Orfen clan');
    assert.strictEqual(npcById.get(12170)?.clan?.helpRadius, 2500, 'Raikel (12170) helpRadius must be 2500');
    assert.strictEqual(npcById.get(12172)?.clan?.clanName, 'orfen_clan', 'Riba (12172) must share Orfen clan');
    assert.strictEqual(npcById.get(12172)?.clan?.helpRadius, 2700, 'Riba (12172) helpRadius must be 2700');
    for (const partId of [12048, 12049, 12050, 12051]) {
        assert.deepStrictEqual(npcById.get(partId)?.clan, { clanName: 'partisan_clan', helpRadius: 300 },
            `Partisan NPC ${partId} must belong to partisan_clan with helpRadius 300`);
    }
    assert.strictEqual(npcById.get(12080)?.clan?.helpRadius, 300, 'Bloody Queen (12080) helpRadius must be 300');
    assert.strictEqual(npcById.get(1084)?.clan?.clanName, 'bloody_clan', 'Bloody Lady (1084) must belong to bloody_clan');
    assert.strictEqual(npcById.get(247)?.clan?.clanName, 'cave_servant_clan', 'Legacy Cave Servant must use snake_case _clan');
    assert.strictEqual(npcById.get(263)?.clan?.clanName, 'ol_mahum_clan', 'Legacy Ol Mahum must use snake_case _clan');
    assert.strictEqual(npcById.get(493)?.clan?.clanName, '', 'Tiger Hornet (493) has no clan in C4');
    // Negative control: siege guard clan names must still satisfy BotHuntingTargetPolicy.isSiegeGuard.
    assert.strictEqual(BotHuntingTargetPolicy.isSiegeGuard(npcById.get(12009)), true,
        'Siege guard clan names must remain recognizable by BotHuntingTargetPolicy');

    // Remaining active Citizen elementals normalized; Siege Golem (12251) has no lizardman clan.
    for (const id of [126, 129, 195, 196, 12087, 12090, 12091, 12092]) {
        assert.strictEqual(npcById.get(id)?.clan?.clanName, 'all_elemental_clan', `Elemental ${id} must use all_elemental_clan`);
    }
    for (const id of [123, 128, 12084, 12089]) {
        assert.strictEqual(npcById.get(id)?.clan?.clanName, 'all_elemental2_clan', `Elemental ${id} must use all_elemental2_clan`);
    }
    assert.strictEqual(npcById.get(12251)?.clan?.clanName, '', 'Siege Golem (12251) must not inherit Lizardman clan');
    for (const [id, row] of npcById) {
        const clanName = row?.clan?.clanName || '';
        if (!clanName || /\bsiege\b/i.test(clanName)) continue;
        assert.match(clanName, /^[a-z0-9_]+$/, `Active NPC ${id} clanName (${clanName}) must be normalized snake_case`);
    }

    // Cross-file SocialAggro check: legacy Validus (npcs.json) assists Core (c4_grand_bosses.json).
    const coreMock = npc(12052, { clanName: npcById.get(12052).clan.clanName, helpRadius: npcById.get(12052).clan.helpRadius });
    const validusMock = npc(12057, { clanName: npcById.get(12057).clan.clanName, helpRadius: npcById.get(12057).clan.helpRadius, locX: 500 });
    assert.strictEqual(SocialAggro.canAssist(validusMock, coreMock, attacker(), coreMock.fetchClanName(), coreMock.fetchClanHelpRadius()), true,
        'normalized legacy Core-room mob must assist Core via SocialAggro');

    // Silhouette collision height and representative legacy equipment/collision sync.
    assert.strictEqual(npcById.get(5107)?.collision?.size, 23, 'Silhouette Tilfo (5107) collision.size must be 23');
    for (let id = 12456; id <= 12464; id++) {
        assert.strictEqual(npcById.get(id)?.collision?.size, 23, `Silhouette summon ${id} collision.size must be 23`);
    }
    assert.strictEqual(npcById.get(486)?.equipment?.weapon, 2507, 'Soldier Of Kuroboros (486) weapon synced to C4');
    assert.strictEqual(npcById.get(7039)?.equipment?.shield, 102, 'Gilbert (7039) shield synced to C4');
    assert.strictEqual(npcById.get(128)?.collision?.radius, 23, 'Blight Treant (128) collision.radius synced to C4');
    assert.strictEqual(npcById.get(128)?.collision?.size, 90, 'Blight Treant (128) collision.size synced to C4');

    // Grand Boss & minion corpseTime checks.
    assert.strictEqual(npcById.get(12001)?.vitals?.corpseTime, 300000, 'Queen Ant corpseTime must be 300000 ms');
    assert.strictEqual(npcById.get(12169)?.vitals?.corpseTime, 300000, 'Orfen corpseTime must be 300000 ms');
    assert.strictEqual(npcById.get(12052)?.vitals?.corpseTime, 10000, 'Core corpseTime must be 10000 ms');
    for (const minionId of [12002, 12003, 12004, 12005, 12054, 12055, 12058, 12171, 12173]) {
        assert.strictEqual(npcById.get(minionId)?.vitals?.corpseTime, 7000, `Grand Boss minion ${minionId} corpseTime must be 7000 ms`);
    }
    assert.strictEqual(npcById.get(1550)?.vitals?.corpseTime, 30000, 'Corrupted Guard (1550) corpseTime must be 30000 ms');

    console.log('NPC social aggro checks passed');
} finally {
    World.fetchNpcsInRadius = originalFetchNpcsInRadius;
    GeodataEngine.hasLineOfSight = originalHasLineOfSight;
}
