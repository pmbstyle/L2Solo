const assert = require('assert');
const path = require('path');
const { Worker } = require('worker_threads');

require('../src/Global');

const BotTargetScorer = invoke('GameServer/Bot/AI/BotTargetScorer');

const appropriate = BotTargetScorer.score({
    attackable: true,
    dead: false,
    botLevel: 20,
    npcLevel: 21,
    distance: 500,
    verticalGap: 20,
    currentSpotId: '20_20',
    npcSpotId: '20_20'
});
const dangerous = BotTargetScorer.score({
    attackable: true,
    dead: false,
    botLevel: 20,
    npcLevel: 27,
    distance: 100,
    verticalGap: 20,
    currentSpotId: '20_20',
    npcSpotId: '20_21'
});
assert(appropriate.score > dangerous.score, 'level-appropriate same-spot mob should outrank a closer dangerous mob');

const unreachableVertical = BotTargetScorer.score({
    attackable: true,
    dead: false,
    botLevel: 20,
    npcLevel: 20,
    distance: 200,
    verticalGap: 1500
});
assert.strictEqual(unreachableVertical.eligible, false, 'large vertical gap should reject a target');
assert.strictEqual(unreachableVertical.reason, 'vertical_gap');

const freeMob = BotTargetScorer.score({
    attackable: true,
    dead: false,
    botLevel: 20,
    npcLevel: 20,
    distance: 350
});
const claimedSocialMob = BotTargetScorer.score({
    attackable: true,
    dead: false,
    botLevel: 20,
    npcLevel: 20,
    distance: 150,
    claimed: true,
    socialAllies: 3
});
assert(freeMob.score > claimedSocialMob.score, 'free isolated mob should outrank a closer claimed social mob');
assert(claimedSocialMob.reasons.includes('claimed'));
assert(claimedSocialMob.reasons.includes('social_allies:3'));

const openPath = BotTargetScorer.score({
    attackable: true,
    dead: false,
    botLevel: 20,
    npcLevel: 20,
    distance: 400,
    directPath: true
});
const blockedPath = BotTargetScorer.score({
    attackable: true,
    dead: false,
    botLevel: 20,
    npcLevel: 20,
    distance: 300,
    directPath: false
});
assert(openPath.score > blockedPath.score, 'clear direct path should outrank a slightly closer blocked target');
assert(blockedPath.reasons.includes('blocked_direct_path'));

const cooled = BotTargetScorer.score({
    attackable: true,
    dead: false,
    retryCooldown: true,
    botLevel: 20,
    npcLevel: 20
});
assert.strictEqual(cooled.eligible, false, 'retry cooldown should exclude a recently abandoned target');

const raidEntity = BotTargetScorer.score({
    attackable: true,
    dead: false,
    raidEntity: true,
    botLevel: 20,
    npcLevel: 20,
    distance: 10
});
assert.strictEqual(raidEntity.eligible, false, 'raid entities must never enter ordinary bot target ranking');
assert.strictEqual(raidEntity.reason, 'raid_entity_protected');

const overmatchedSolo = BotTargetScorer.score({
    attackable: true,
    dead: false,
    solo: true,
    botLevel: 55,
    npcLevel: 55,
    botPAtk: 79,
    botMAtk: 41,
    botPDef: 247,
    botMaxHp: 853,
    npcPAtk: 250,
    npcPDef: 145,
    npcMDef: 120,
    npcMaxHp: 1279
});
assert.strictEqual(overmatchedSolo.eligible, false,
    'a solo bot must reject a same-level target that decisively outmatches its combat stats');
assert.strictEqual(overmatchedSolo.reason, 'overmatched_stats');

const sameMatchupInParty = BotTargetScorer.score({
    attackable: true,
    dead: false,
    solo: false,
    botLevel: 55,
    npcLevel: 55,
    botPAtk: 79,
    botMAtk: 41,
    botPDef: 247,
    botMaxHp: 853,
    npcPAtk: 250,
    npcPDef: 145,
    npcMDef: 120,
    npcMaxHp: 1279
});
assert.strictEqual(sameMatchupInParty.eligible, true,
    'the solo matchup gate must not reject a coordinated party target');

const badCandidate = {
    evaluation: BotTargetScorer.score({
        attackable: true,
        dead: false,
        botLevel: 20,
        npcLevel: 27,
        distance: 2400,
        currentSpotId: '20_20',
        npcSpotId: '20_21',
        claimed: true,
        socialAllies: 4,
        directPath: false
    })
};
assert(badCandidate.evaluation.score < 0, 'fixture should represent a harmful target choice');
assert.deepStrictEqual(BotTargetScorer.rank([badCandidate]), [], 'negative-utility targets should not be selected');

const holyHealer = {
    attackable: true, botLevel: 70, npcLevel: 60, minLevelGap: -15, solo: true, botRole: 'healer',
    botPAtk: 208, botMAtk: 426, botPDef: 448, botMaxHp: 1464,
    npcPAtk: 400, npcPDef: 500, npcMDef: 300, npcMaxHp: 2500,
    targetMatchup: { eligible: true, efficiency: 1, penalty: 0, survivalRatio: 2 }
};
assert(BotTargetScorer.powerRatio(holyHealer) < BotTargetScorer.MIN_SOLO_POWER_RATIO);
assert.equal(BotTargetScorer.score(holyHealer).eligible, true,
    'a complete holy-spell survival estimate must outrank the physical-only shortcut');
assert.equal(BotTargetScorer.score({ ...holyHealer, npcLevel: 52 }).reason, 'level_too_low');
assert.equal(BotTargetScorer.score({ ...holyHealer, npcLevel: 52, allowTrivialTargets: true }).eligible, true,
    'a deferred earning hunt may recover on proven-safe deeper-blue undead');
assert.equal(BotTargetScorer.score({ ...holyHealer, npcLevel: 52, allowTrivialTargets: true,
    targetMatchup: { ...holyHealer.targetMatchup, survivalRatio: null }
}).reason, 'level_too_low', 'recovery cannot relax the level band without a complete survival estimate');
assert.equal(BotTargetScorer.score({ ...holyHealer,
    targetMatchup: { ...holyHealer.targetMatchup, eligible: false, reason: 'insufficient_survival_margin', survivalRatio: 0.5 }
}).eligible, false, 'unsafe fights remain rejected');
assert.equal(BotTargetScorer.score({ ...holyHealer,
    targetMatchup: { ...holyHealer.targetMatchup, survivalRatio: null }
}).reason, 'overmatched_stats', 'partial projections must retain the coarse safety gate');

(async () => {
    const workerRes = await new Promise((resolve, reject) => {
        const w = new Worker(`
            const assert = require('assert');
            const path = require('path');
            const { parentPort, workerData } = require('worker_threads');
            const root = workerData.root;
            const addon = require(path.join(root, 'src/NativeAddon')).createRequiredLoader([])();
            const BotTargetScorer = require(path.join(root, 'src/GameServer/Bot/AI/BotTargetScorer'));
            const BotPvpRisk = require(path.join(root, 'src/GameServer/Bot/AI/BotPvpRisk'));
            const CompNav = require(path.join(root, 'src/GameServer/Bot/AI/CompanionNavigationRecovery'));
            const PolicyOverlay = require(path.join(root, 'src/GameServer/Bot/AI/HotBotPolicyOverlay'));
            const ConstParty = require(path.join(root, 'src/GameServer/Bot/Population/ConstPartyActivity'));
            const CraftParty = require(path.join(root, 'src/GameServer/Bot/Population/CraftMaterialParty'));
            const InvSummary = require(path.join(root, 'src/GameServer/Bot/Population/InventorySummary'));
            const SurvivalFloor = require(path.join(root, 'src/GameServer/Bot/Population/SurvivalFloor'));

            // Positive and negative controls across all 12 l2-bot-party-core submodules in a clean worker thread.
            assert.equal(addon.botRaidSupplyNonNegativeCost(100), 100);
            assert.equal(addon.botRaidSupplyNonNegativeCost(-5), 0);
            assert.equal(addon.botPartyAgreeFeeText(1250000), '1.3kk');
            assert.equal(addon.botPartyAgreeFeeText(500), '500');
            assert.equal(typeof ConstParty.shift, 'function');
            assert.equal(addon.botSurvivalFloorLoadLimit(1000), 499);
            assert.equal(addon.botSurvivalFloorLoadLimit(0), 0);
            assert.equal(SurvivalFloor.loadLimit(1000), 499);
            assert.equal(addon.botHealingPotionPurchaseId(10), 1060);
            assert.equal(addon.botHealingPotionPurchaseId(40), 1061);
            assert.equal(BotTargetScorer.score({ attackable: true, botLevel: 20, npcLevel: 20 }).eligible, true);
            assert.equal(BotTargetScorer.score({ attackable: false, botLevel: 20, npcLevel: 20 }).eligible, false);
            assert.equal(addon.botPartyBuffFamily('chant_of_battle', undefined), 'might');
            assert.equal(addon.botPartyBuffFamily('custom_buff', undefined), 'custom_buff');
            assert.equal(typeof BotPvpRisk.evaluate, 'function');
            assert.equal(addon.botPartyRevivalDistance3D(0, 0, 0, 300, 400, 0), 500);
            assert.equal(addon.botPartyAwareWithinCombatHeight(0, 100), true);
            assert.equal(addon.botPartyAwareWithinCombatHeight(0, 2000), false);
            assert.equal(addon.botCompanionNavSameTarget(10, 20, 0, 10, 20, 0, 32), true);
            assert.equal(addon.botCompanionNavSameTarget(10, 20, 0, 999, 20, 0, 32), false);
            assert.equal(typeof CompNav.sameTarget, 'function');
            assert.equal(addon.botAmbientClean('  a   b  ', 10), 'a b');
            assert.equal(addon.botAmbientClean('   ', 10), '');
            assert.equal(addon.botPolicyOverlayExpiresInSec(10000, 4000), 6);
            assert.equal(addon.botPolicyOverlayExpiresInSec(4000, 10000), 0);
            assert.equal(typeof PolicyOverlay.normalizeStance, 'function');
            const lod = new addon.BotHotLodTelemetry();
            lod.recordSubsystem('zeta', 1, 1);
            lod.recordSubsystem('alpha', 2, 1);
            assert.deepEqual(lod.snapshot(1000).subsystems.map((s) => s.name), ['zeta', 'alpha']);
            assert.equal(CraftParty.isObjective({ materialParty: true }), true);
            assert.equal(CraftParty.isObjective({ materialParty: true, clanGoalKey: 'g1' }), false);
            assert.equal(CraftParty.supplyPause({ partyId: null }, { status: 'active' }, {}, () => ({})), null);
            assert.equal(typeof InvSummary.completeInstances, 'function');

            const forbidden = Object.keys(require.cache).filter((f) => /[\\\\/]src[\\\\/](Database\\.js$|Global\\.js$|GameServer[\\\\/](World[\\\\/]World\\.js$|Bot[\\\\/]BotManager\\.js$|Network[\\\\/]))/.test(f));
            assert.deepEqual(forbidden, [], 'worker-safe bot-party modules must load zero forbidden modules');
            parentPort.postMessage({ ok: true });
        `, { eval: true, workerData: { root: path.resolve(__dirname, '..') } });
        w.on('message', resolve);
        w.on('error', reject);
        w.on('exit', (code) => { if (code !== 0) reject(new Error(`BotParty worker exited ${code}`)); });
    });
    assert.strictEqual(workerRes.ok, true);
    console.log('Bot target scorer checks passed');
})().catch((err) => {
    console.error(err);
    process.exit(1);
});
