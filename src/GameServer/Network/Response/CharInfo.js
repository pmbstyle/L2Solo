const SendPacket = invoke('Packet/Send');
const Pledge = invoke('GameServer/Network/Response/PledgeHelpers');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const weaponEnchantEffect = invoke('GameServer/Network/Response/WeaponEnchantEffect');
const movementInfo = require('./CharacterMovementInfo');

function boatObjectId(actor) {
    const boat = actor?.fetchBoat?.() || actor?.boat;
    return Number(actor?.fetchBoatId?.() ?? boat?.fetchId?.() ?? boat?.id ?? 0) || 0;
}

function charInfo(actor) {
    const packet = new SendPacket(0x03);
    const boatId = boatObjectId(actor);
    const flying = actor.isFlying?.();
    const swimming = actor.stateWater === true && !boatId && !flying;
    const weaponDisplayId = actor.backpack.fetchPaperdollSelfId(7) || actor.backpack.fetchPaperdollSelfId(14) || 0;
    const pvpFlag = actor.fetchPvpFlag();
    const karma = actor.fetchKarma();
    const movement = movementInfo(actor);
    const runSpeed = movement.run;
    const walkSpeed = movement.walk;
    const privateStoreType = actor.fetchPrivateStoreType();
    const standingState = actor.state.fetchSeated() ? 0x00 : 0x01;
    const runningState = actor.state.fetchWalkin?.() ? 0x00 : 0x01;
    // The C4 client renders this flag as a persistent red combat aura around
    // the nameplate. Combat is already represented by AutoAttackStart/Stop,
    // so do not expose this cosmetic state in CharInfo for players or bots.
    const combatState = 0x00;
    const deadState = actor.state.fetchDead?.() ? 0x01 : 0x00;
    const title = actor.fetchTitle();

    packet
        .writeD(actor.fetchLocX())
        .writeD(actor.fetchLocY())
        .writeD(actor.fetchLocZ())
        // C4 reserves this field for the boat object id, not the character
        // heading. A non-zero heading made every ordinary character appear
        // attached to a non-existent vehicle on the client.
        .writeD(boatId)
        .writeD(actor.fetchId())
        .writeS(actor.fetchName())
        .writeD(actor.fetchRace())
        .writeD(actor.fetchSex())
        .writeD(actor.fetchClassId())
        .writeD(0x00)  // Hair all
        .writeD(actor.backpack.fetchPaperdollSelfId( 6)) // Head
        .writeD(weaponDisplayId) // Weapon
        .writeD(actor.backpack.fetchPaperdollSelfId( 8)) // Shield
        .writeD(actor.backpack.fetchPaperdollSelfId( 9)) // Hands
        .writeD(actor.backpack.fetchPaperdollSelfId(10)) // Chest
        .writeD(actor.backpack.fetchPaperdollSelfId(11)) // Pants
        .writeD(actor.backpack.fetchPaperdollSelfId(12)) // Feet
        .writeD(0x00)  // Back
        .writeD(weaponDisplayId) // Two-hand weapon display
        .writeD(actor.backpack.fetchPaperdollSelfId(16) || 0) // Hair
        .writeD(pvpFlag)  // Purple = 0x01
        .writeD(karma)
        .writeD(actor.fetchCollectiveCastSpd())
        .writeD(actor.fetchCollectiveAtkSpd())
        .writeD(pvpFlag)  // Purple = 0x01
        .writeD(karma)
        .writeD(runSpeed)
        .writeD(walkSpeed)
        .writeD(movement.swimRun)
        .writeD(movement.swimWalk)
        .writeD(runSpeed)   // Floating run speed
        .writeD(walkSpeed)  // Floating walk speed
        .writeD(runSpeed)   // Flying run speed
        .writeD(walkSpeed)  // Flying walk speed
        .writeF(movement.multiplier)
        .writeF(actor.fetchAtkSpdMultiplier())
        .writeF(actor.fetchRadius())
        .writeF(actor.fetchSize())
        .writeD(actor.fetchHair())
        .writeD(actor.fetchHairColor())
        .writeD(actor.fetchFace())
        .writeS(title)
        .writeD(Pledge.clanId(actor))  // Clan Id
        .writeD(Pledge.crestId(actor))  // Clan Crest Id
        .writeD(Pledge.allyId(actor))  // Ally Id
        .writeD(Pledge.allyCrestId(actor))  // Ally Crest Id
        .writeD(0x00)  // ?
        .writeC(standingState)  // Sitting = 0, Standing = 1
        .writeC(runningState)  // Running = 1
        .writeC(combatState)  // Combat = 1
        .writeC(deadState)  // Dead = 1
        .writeC(0x00)  // Invisible = 1
        .writeC(flying ? 2 : actor.fetchMounted?.() || actor.mounted ? 1 : 0) // Mount
        .writeC(privateStoreType)  // Private store type
        .writeH((actor.cubics instanceof Map ? actor.cubics.size : 0));  // Cubic count

    for (const cubicId of actor.cubics instanceof Map ? actor.cubics.keys() : []) {
        packet.writeH(cubicId);
    }

    packet
        .writeC(0x00)  // Party matching
        .writeD(EffectStore.abnormalMask(actor))  // Abnormal effect
        .writeC(swimming ? 1 : 0)  // C4 Pawn.Environment selects WaterSpeed at 1.
        .writeH(actor.fetchEvalScore?.() || 0)  // Client derives blue name intensity
        .writeD(1000000 + (actor.fetchMountNpcId?.() || actor.mountNpcId || 0))  // Mount NPC ID
        .writeD(actor.fetchClassId())
        .writeD(0x00)  // Special effects
        .writeC(actor.fetchMounted?.() || actor.mounted ? 0 : weaponEnchantEffect(actor))  // Enchant effect
        .writeC(0x00)  // Team circle color
        .writeD(Pledge.largeCrestId(actor))  // Clan large crest ID
        .writeC(0x00)  // Noble
        .writeC(0x00)  // Hero
        .writeC(0x00)  // Fishing
        .writeD(0x00)  // Fishing X
        .writeD(0x00)  // Fishing Y
        .writeD(0x00)  // Fishing Z
        .writeD(0xffffff); // Name color

    const buffer = packet.fetchBuffer();
    buffer.__characterActor = actor;
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true && process.env.L2NODE_PACKET_TRACE !== '0') buffer.__packetTrace = `char=${actor.fetchId()}:${actor.fetchName()}:store=${actor.fetchPrivateStoreType()}:stand=${standingState}:run=${runningState}:baseRun=${runSpeed}:baseWalk=${walkSpeed}:moveMult=${movement.multiplier}:collectiveRun=${actor.fetchCollectiveRunSpd?.()}:combat=${combatState}:dead=${deadState}:titleLen=${title.length}`;
    return buffer;
}

module.exports = charInfo;
module.exports.movementInfo = movementInfo;
