const assert = require('node:assert/strict');
require('./helpers/databaseIsolation');
require('../src/Global');

const Data = invoke('GameServer/DataCache');
const Database = invoke('Database');
const Actor = invoke('GameServer/Actor/Actor');
const Npc = invoke('GameServer/Npc/Npc');
const Attack = invoke('GameServer/Actor/Attack');
const Armor = invoke('GameServer/Items/C4ArmorSets');
const Stats = invoke('GameServer/Effects/EffectStats');
const Formulas = invoke('GameServer/Formulas');
const calculate = invoke('GameServer/Actor/Generics/CalculateStats');
const useItem = invoke('GameServer/Network/Request/UseItem');
const unequipItem = invoke('GameServer/Network/Request/UnequipItem');
const requestSkills = invoke('GameServer/Network/Request/SkillsList');
const ReceivePacket = invoke('Packet/Receive');
const SkillEffects = invoke('GameServer/Skills/C4SkillEffects');
const Rules = invoke('GameServer/Skills/C4SkillRules');
const Profile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const { coldMobFight, coldMobAction, applyAllyHeal } = invoke('GameServer/Bot/Population/BackgroundResolver').combat;

Data.init();
Database.updateItemEquipState = async () => {};
const now = 1791477000000;
let nextActorId = 2100000;
const required = set => [set.chest, set.legs, set.head, set.gloves, set.feet].filter(Boolean);
const bySkill = id => Armor.ARMOR_SETS.find(set => set.skillId === id);

function itemRequest(value) {
    const packet = Buffer.alloc(5);
    packet.writeInt32LE(value, 1);
    return packet;
}

function fixture(gear, classId = 0) {
    const id = ++nextActorId;
    const session = {
        packets: [],
        dataSendToMe(packet) { this.packets.push(packet); },
        dataSendToOthers() {},
        dataSendToMeAndOthers(packet) { this.packets.push(packet); }
    };
    const items = gear.map((selfId, index) => ({ id: id + index, selfId, amount: 1, equipped: 0 }));
    const actor = session.actor = new Actor(session, {
        id, name: 'ArmorSetFixture', username: 'armor-fixture', level: 76, hp: 100, mp: 50, classId,
        locX: 83000, locY: 148000, locZ: -3400, head: 0, sex: 0, hair: 0, face: 0, hairColor: 0,
        title: '', pvp: 0, pk: 0, karma: 0, isGM: 0, isActive: 1,
        ...utils.crushOb(Data.classTemplates.find(row => row.classId === classId)),
        items, paperdoll: utils.tupleAlloc(16, {})
    });
    actor.automation.replenishVitals = () => {};
    calculate(session, actor);
    return {
        actor, session,
        equip(selfId) { useItem(session, itemRequest(items.find(item => item.selfId === selfId).id)); },
        unequip(selfId) {
            const item = actor.backpack.fetchItems().find(item => item.fetchSelfId() === selfId);
            unequipItem(session, itemRequest(2 ** item.fetchSlot()));
        },
        skillRows() {
            const packet = session.packets.findLast(p => p[0] === 0x58);
            if (!packet) return [];
            return Array.from({ length: packet.readInt32LE(1) }, (_, i) =>
                [5, 9, 13].map(offset => packet.readInt32LE(12 * i + offset)));
        },
        coldProfile() {
            const inventory = Object.fromEntries(actor.backpack.fetchItems().map(item => {
                const equipped = item.fetchEquipped();
                const slot = item.fetchSlot();
                const selfId = item.fetchSelfId();
                return [selfId, { selfId, equipped, slot, amount: 1,
                    equippedCount: Number(equipped), equippedSlots: equipped ? [slot] : [] }];
            }));
            return Profile.profileFor({ characterId: id, level: 76, inventory, stats: { classId } }, now, { store: false });
        }
    };
}

// Real packet handlers, catalog slots, and actor stats for every set. Check
// each piece separately with the matching shield already worn, where present.
for (const set of Armor.ARMOR_SETS) {
    const parts = required(set);
    const fighter = fixture(set.shield ? [...parts, set.shield, 629] : parts);
    const baseSkill = [1, 1, set.skillId];
    const fullSkills = set.shield ? [baseSkill, [1, 1, set.shieldSkillId]] : [baseSkill];
    if (set.shield) fighter.equip(set.shield);
    for (const part of parts.slice(0, -1)) {
        fighter.equip(part);
        assert.deepEqual(Armor.skillIds(fighter.actor), [], set.name);
    }
    fighter.equip(parts.at(-1));
    assert.deepEqual(fighter.skillRows(), fullSkills, set.name);
    if (set.shield) {
        fighter.equip(629);
        assert.deepEqual(fighter.skillRows(), [baseSkill], set.name);
        fighter.equip(set.shield);
        assert.deepEqual(fighter.skillRows(), fullSkills, set.name);
        fighter.unequip(set.shield);
        assert.deepEqual(fighter.skillRows(), [baseSkill], set.name);
        fighter.equip(set.shield);
    }
    for (const part of parts) {
        fighter.unequip(part);
        assert.deepEqual(fighter.skillRows(), [], set.name);
        fighter.equip(part);
        assert.deepEqual(fighter.skillRows(), fullSkills, set.name);
    }
    requestSkills(fighter.session);
    assert.deepEqual(fighter.skillRows(), fullSkills, set.name);
    assert.equal(fighter.actor.skillset.fetchSkills().length, 0, 'worn passives stay out of learned skills');
}

const plated = fixture(required(bySkill(3511)));
required(bySkill(3511)).forEach(id => plated.equip(id));
const info = new ReceivePacket(plated.session.packets.findLast(packet => packet[0] === 0x04));
for (let i = 0; i < 5; i++) info.readD();
info.readS();
for (let i = 0; i < 5; i++) info.readD();
assert.deepEqual(info.readD().readD().readD().data.slice(-3), [44, 30, 42], 'UserInfo sends effective STR, DEX and CON');

const majestic = fixture([...required(bySkill(3539)), 7575, 1]);
const assertBowBonus = expected => {
    assert.equal(Stats.multiplier(majestic.actor, 'pAtkMul'), expected);
    assert.equal(Profile.statMultiplier(majestic.coldProfile(), 'pAtkMul', now), expected);
};
majestic.equip(7575);
const bowBase = majestic.actor.fetchCollectivePAtk();
assertBowBonus(1);
required(bySkill(3539)).forEach(id => majestic.equip(id));
assertBowBonus(1.08);
assert.equal(majestic.actor.fetchCollectivePAtk(), Math.round(bowBase * 1.08));
assert.equal(majestic.coldProfile().pAtk, Math.round(bowBase * 1.08));
majestic.equip(1);
assertBowBonus(1);
majestic.equip(7575);
assertBowBonus(1.08);
majestic.unequip(bySkill(3539).gloves);
assertBowBonus(1);

const dark = fixture(required(bySkill(3530)));
required(bySkill(3530)).forEach(id => dark.equip(id));
for (const [type, expected] of [[Rules.HEAL, 104], [Rules.HEAL_STATIC, 100]]) {
    dark.actor.setHp(100);
    const heal = {
        fetchSelfId: () => 1027, fetchSpell: () => true, fetchPower: () => 100,
        fetchSemantic: () => ({ skillType: type, healPower: 100, target: 'self' })
    };
    assert.equal(SkillEffects.execute(dark.session, dark.actor, dark.actor, heal).heal, expected);
}
const patient = { state: { characterId: dark.actor.fetchId() }, profile: dark.coldProfile(), vitals: { hp: 100, maxHp: 1000 } };
applyAllyHeal(patient, [patient], { skill: { selfId: 1027, level: 1, power: 100 }, target: patient }, null, now);
assert.equal(patient.vitals.hp, 204, 'cold target receives the same heal bonus');

const chain = fixture(required(bySkill(3509)));
required(bySkill(3509)).forEach(id => chain.equip(id));
const dagger = { backpack: { fetchTotalWeaponKind: () => 'Weapon.Knife' } };
assert.equal(Attack.hitModifier(dagger, chain.actor), 0.9476);
assert.equal(Attack.hitModifier(dagger, chain.actor, { skill: true, trait: 'dagger' }), 0.9476);

for (const [id, cancelAdd] of [[3535, -18], [3556, -50]]) {
    const caster = fixture(required(bySkill(id)), 10);
    required(bySkill(id)).forEach(part => caster.equip(part));
    const actor = caster.actor;
    actor.state.setCasts(true);
    actor.attack.activeCast = { skill: { fetchSpell: () => true } };
    actor.attack.abortCast = () => true;
    const baseChance = Formulas.calcCastBreakChance({ damage: 700, men: actor.fetchMen(), cancelAdd });
    const setChance = Formulas.calcCastBreakChance({ damage: 700, men: actor.fetchMen() - 2, cancelAdd });
    assert.ok(setChance > baseChance);
    assert.equal(actor.attack.tryBreakCast(actor, 700, () => (baseChance + setChance) / 200), true);
}

const nightmare = bySkill(3536);
const defender = fixture([...required(nightmare), nightmare.shield]);
required(nightmare).concat(nightmare.shield).forEach(id => defender.equip(id));
const attacker = fixture([7575]);
const reset = f => { f.actor.setHp(500); f.actor.setCp(0); };
for (const [mode, taken, returned] of [['melee', 95, 5], ['skill', 100, 0], ['bow', 100, 0]]) {
    reset(attacker);
    reset(defender);
    if (mode === 'bow') attacker.equip(7575);
    attacker.actor.attack.hit(attacker.session, attacker.actor, defender.actor, 100, mode === 'skill' ? { skill: {} } : {});
    assert.deepEqual([500 - defender.actor.fetchHp(), 500 - attacker.actor.fetchHp()], [taken, returned], mode);
}
const npc = new Npc(990077, { ...utils.crushOb(Data.npcs.find(row => row.selfId === 1)), locX: 83000, locY: 148000, locZ: -3400 });
npc.setHp(500);
npc.automation.replenishVitals = () => {};
reset(defender);
npc.hit(defender.session, defender.actor, 100);
assert.deepEqual([500 - defender.actor.fetchHp(), 500 - npc.fetchHp()], [95, 5], 'live PvE reflection');
npc.destructor(defender.session);

// Reflected damage system message (ConsoleText.caption.actorHit = 35):
// playable reflecting defender receives actorHit for reflected damage (PvE and PvP),
// while an NPC defender reflecting onto a player must not send actorHit to the attacker.
{
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const ConsoleText = invoke('GameServer/ConsoleText');
    const GenericsNpc = invoke(path.npc);
    const GenericsActor = invoke(path.actor);
    const origNpcReceivedHit = GenericsNpc.receivedHit;
    const origActorReceivedHit = GenericsActor.receivedHit;
    try {
        GenericsNpc.receivedHit = (_s, _defender, attackerNpc, dmg) => {
            attackerNpc.hp = Math.max(0, attackerNpc.hp - dmg);
        };
        GenericsActor.receivedHit = (_s, targetPlayer, dmg) => {
            targetPlayer.hp = Math.max(0, targetPlayer.hp - dmg);
        };

        const attackHelper = new Attack();
        const actorHitMessages = (pkts) => pkts.filter((p) => p[0] === 0x64 && p.readInt32LE(1) === ConsoleText.caption.actorHit);

        const runPveCase = (withReflect) => {
            const defenderPackets = [];
            const reflectDefender = {
                effects: {},
                fetchId: () => 2000035,
                fetchMaxHp: () => 4000,
                fetchHp: () => 4000,
                isDead: () => false
            };
            const defenderSession = {
                actor: reflectDefender,
                accountId: 'headless_1',
                dataSendToMe: (pkt) => defenderPackets.push(pkt),
                dataSendToMeAndOthers: () => {}
            };
            reflectDefender.session = defenderSession;
            if (withReflect) {
                EffectStore.apply(reflectDefender, { key: 'reflect_damage', id: 86, type: 'buff', stats: { reflectDam: 20 }, durationMs: 60000 });
            }
            const attackerNpc = {
                hp: 1000,
                fetchId: () => 1000035,
                fetchKind: () => 'Monster',
                fetchDispSelfId: () => 1000093,
                isDead: () => false
            };

            const { reflected } = attackHelper.meleeDamage(attackerNpc, reflectDefender, 100, false);
            attackHelper.applyReflectedDamage(defenderSession, attackerNpc, reflectDefender, reflected);
            return { reflected, npcHp: attackerNpc.hp, hitMsgs: actorHitMessages(defenderPackets) };
        };

        // Positive control: without Reflect Damage, 0 reflected damage and 0 actorHit messages.
        const noReflect = runPveCase(false);
        assert.strictEqual(noReflect.reflected, 0, 'positive control: no reflectDam reflects 0');
        assert.strictEqual(noReflect.npcHp, 1000, 'positive control: attacker NPC takes 0 damage');
        assert.strictEqual(noReflect.hitMsgs.length, 0, 'positive control: no actorHit system message sent');

        // PvE reflect: attacker NPC loses 20 HP AND reflecting player receives SystemMessage actorHit (35) for 20 damage.
        const withReflect = runPveCase(true);
        assert.strictEqual(withReflect.reflected, 20, 'baseline: 20% of 100 reflected');
        assert.strictEqual(withReflect.npcHp, 980, 'baseline: attacker NPC HP reduced by 20');
        assert.strictEqual(
            withReflect.hitMsgs.length,
            1,
            'Attack.applyReflectedDamage must transmit ConsoleText.caption.actorHit (35) to the reflecting player'
        );
        assert.strictEqual(withReflect.hitMsgs[0].readInt32LE(13), 20, 'reflected actorHit message reports exact reflected damage');

        // PvP reflect: attacker player passes attackerSession, defender player receives actorHit on defenderSession only.
        const attackerPackets = [];
        const pvpDefenderPackets = [];
        const pvpAttacker = { hp: 1000, effects: {}, fetchId: () => 2000036, isDead: () => false };
        const pvpDefender = { hp: 4000, effects: {}, fetchId: () => 2000037, fetchMaxHp: () => 4000, fetchHp: () => 4000, isDead: () => false };
        const pvpAttackerSession = { actor: pvpAttacker, accountId: 'headless_1', dataSendToMe: (p) => attackerPackets.push(p), dataSendToMeAndOthers: () => {} };
        const pvpDefenderSession = { actor: pvpDefender, accountId: 'headless_2', dataSendToMe: (p) => pvpDefenderPackets.push(p), dataSendToMeAndOthers: () => {} };
        pvpAttacker.session = pvpAttackerSession;
        pvpDefender.session = pvpDefenderSession;
        attackHelper.applyReflectedDamage(pvpAttackerSession, pvpAttacker, pvpDefender, 15);
        assert.strictEqual(pvpAttacker.hp, 985, 'PvP reflected damage reduces attacking player HP');
        assert.strictEqual(actorHitMessages(pvpDefenderPackets).length, 1, 'PvP reflecting defender receives actorHit message');
        assert.strictEqual(actorHitMessages(pvpDefenderPackets)[0].readInt32LE(13), 15);
        assert.strictEqual(actorHitMessages(attackerPackets).length, 0, 'PvP attacker must not receive defender reflected actorHit message');

        // Negative control: NPC defender reflecting damage onto a player must NOT send actorHit to the attacker's session.
        attackerPackets.length = 0;
        const npcDefender = {
            effects: {},
            fetchId: () => 1000038,
            fetchKind: () => 'Monster',
            fetchMaxHp: () => 4000,
            fetchHp: () => 4000,
            isDead: () => false
        };
        attackHelper.applyReflectedDamage(pvpAttackerSession, pvpAttacker, npcDefender, 12);
        assert.strictEqual(pvpAttacker.hp, 973, 'NPC reflected damage still reduces attacking player HP');
        assert.strictEqual(
            actorHitMessages(attackerPackets).length,
            0,
            'negative control: NPC defender reflecting damage must not transmit actorHit to the attacker session'
        );

        // Minimal defender session without dataSendToMe must not throw during reflected damage feedback.
        const minimalDefender = {
            effects: {},
            fetchId: () => 2000039,
            fetchMaxHp: () => 4000,
            fetchHp: () => 4000,
            isDead: () => false
        };
        minimalDefender.session = { actor: minimalDefender };
        assert.doesNotThrow(
            () => attackHelper.applyReflectedDamage(pvpAttackerSession, pvpAttacker, minimalDefender, 10),
            'applyReflectedDamage must guard missing defenderSession.dataSendToMe'
        );
        assert.strictEqual(pvpAttacker.hp, 963, 'reflected HP loss still applies when defender session lacks dataSendToMe');
    } finally {
        GenericsNpc.receivedHit = origNpcReceivedHit;
        GenericsActor.receivedHit = origActorReceivedHit;
    }
}

const coldDefender = defender.coldProfile();
const mob = { maxHp: 1000, pAtk: 1000, atkSpd: 300, accur: coldDefender.evasion + 50, weaponKind: 'Weapon.Sword' };
const options = { time: 0, at: now, rng: () => 0.5 };
const result = coldMobAction(mob, coldMobFight(mob), { profile: coldDefender }, options);
const bare = { ...coldDefender, effects: coldDefender.effects.filter(effect => effect.id !== 3551) };
const open = coldMobAction(mob, coldMobFight(mob), { profile: bare }, options);
assert.ok(result.reflected > 0);
assert.equal(result.reflected, Math.floor(open.damage * 0.05));
assert.equal(result.damage + result.reflected, open.damage);
const arrow = { ...mob, weaponKind: 'Weapon.Bow' };
assert.equal(coldMobAction(arrow, coldMobFight(arrow), { profile: coldDefender }, options).reflected, 0);

const swimmer = fixture(required(bySkill(3525)));
required(bySkill(3525)).forEach(id => swimmer.equip(id));
swimmer.session.accountId = 'bot_armor_fixture';
swimmer.actor.setIsOnline(true);
swimmer.actor.setLocXYZ({ locX: -60000, locY: 70000, locZ: -4000 });
const gauge = () => swimmer.session.packets.findLast(packet => packet[0] === 0x6d).readInt32LE(5);
assert.equal(gauge(), 60200, 'server-driven movement starts the Doom timer on an active bot');
swimmer.actor.setLocXYZ({ locX: -60000, locY: 70000, locZ: -3800 });
assert.equal(gauge(), 0, 'server-driven movement clears the gauge at the surface');
assert.equal(swimmer.actor.waterTimer, undefined);

// UnequipItem (0x11) state, buffer, queue, and slot-mask guards (TON14/L2Solo#98).
const InventoryMutationQueue = require('../src/GameServer/Inventory/InventoryMutationQueue');
const unequipFixture = fixture([629]);
unequipFixture.equip(629);
const shieldItem = unequipFixture.actor.backpack.fetchItems().find(item => item.fetchSelfId() === 629);
assert.equal(shieldItem.fetchEquipped(), true, 'fixture starts with shield equipped');
const shieldMask = 2 ** shieldItem.fetchSlot();

// Short buffer & invalid slot masks (0, multi-bit 3, -1).
for (const badBuf of [Buffer.alloc(3), itemRequest(0), itemRequest(3), itemRequest(-1)]) {
    unequipFixture.session.packets.length = 0;
    unequipItem(unequipFixture.session, badBuf);
    assert.equal(shieldItem.fetchEquipped(), true, 'invalid UnequipItem buffer/mask must not unequip');
    assert(unequipFixture.session.packets.some(p => p[0] === 0x25), 'invalid UnequipItem must emit ActionFailed');
}

// Empty slot mask must not broadcast CharInfo/UserInfo.
const emptySlotMask = 2 ** 1;
unequipFixture.session.packets.length = 0;
unequipItem(unequipFixture.session, itemRequest(emptySlotMask));
assert.equal(unequipFixture.session.packets.some(p => p[0] === 0x03 || p[0] === 0x04), false,
    'empty slot UnequipItem must not broadcast UserInfo/CharInfo');
assert(unequipFixture.session.packets.some(p => p[0] === 0x25), 'empty slot UnequipItem emits ActionFailed');

// Blocked player states: dead, trade, botTrade, activeTrade, private store, activeEnchantItem, characterLeaving.
const blockedStates = [
    () => { unequipFixture.actor.state.setDead(true); return () => unequipFixture.actor.state.setDead(false); },
    () => { unequipFixture.session.activeTrade = {}; return () => { unequipFixture.session.activeTrade = null; }; },
    () => { unequipFixture.session.trade = {}; return () => { unequipFixture.session.trade = null; }; },
    () => { unequipFixture.session.botTrade = {}; return () => { unequipFixture.session.botTrade = null; }; },
    () => { unequipFixture.actor.model.privateStoreType = 1; return () => { unequipFixture.actor.model.privateStoreType = 0; }; },
    () => { unequipFixture.session.activeEnchantItem = { itemId: 1 }; return () => { unequipFixture.session.activeEnchantItem = null; }; },
    () => { unequipFixture.session.characterLeaving = true; return () => { unequipFixture.session.characterLeaving = false; }; }
];
for (const enter of blockedStates) {
    const restore = enter();
    unequipFixture.session.packets.length = 0;
    unequipItem(unequipFixture.session, itemRequest(shieldMask));
    restore();
    assert.equal(shieldItem.fetchEquipped(), true, 'blocked state must prevent UnequipItem');
}

// Pending InventoryMutationQueue turn blocks UnequipItem.
let releaseQueue;
const queued = InventoryMutationQueue.run(InventoryMutationQueue.target(unequipFixture.actor), () => new Promise((resolve) => {
    releaseQueue = resolve;
}));
unequipFixture.session.packets.length = 0;
unequipItem(unequipFixture.session, itemRequest(shieldMask));
assert.equal(shieldItem.fetchEquipped(), true, 'pending InventoryMutationQueue must block UnequipItem');
assert(unequipFixture.session.packets.some(p => p[0] === 0x25));
releaseQueue();
queued.then(() => {
    // Positive control on the same fixture once unblocked.
    unequipFixture.session.packets.length = 0;
    unequipItem(unequipFixture.session, itemRequest(shieldMask));
    assert.equal(shieldItem.fetchEquipped(), false, 'positive control: valid unblocked UnequipItem must unequip');
    assert(unequipFixture.session.packets.some(p => p[0] === 0x04), 'positive control: valid UnequipItem sends UserInfo');
    assert(unequipFixture.session.packets.some(p => p[0] === 0x1b), 'positive control: valid UnequipItem sends ItemsList');
    console.log('Armor sets: C4 equipment packets, player and bot combat, and client passives passed');
}).catch((err) => {
    console.error(err);
    process.exitCode = 1;
});
