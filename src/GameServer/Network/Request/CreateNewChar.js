const StarterItemCatalog = invoke('GameServer/Knowledge/StarterItemCatalog');
const ClassProgression = invoke('GameServer/ClassProgression');
const ServerResponse = invoke('GameServer/Network/Response');
const Shared         = invoke('GameServer/Network/Shared');
const DataCache      = invoke('GameServer/DataCache');
const ReceivePacket  = invoke('Packet/Receive');
const Database       = invoke('Database');
const ShotStock      = invoke('GameServer/Inventory/ShotStock');

const MAX_CHARACTER_NAME_LENGTH = 16;
const MAX_CHARACTERS_PER_ACCOUNT = 7;
const VALID_CHARACTER_NAME = /^[A-Za-z0-9]{1,16}$/;
const STARTER_CLASS_RACE = Object.freeze({
    0: 0,  // Human Fighter
    10: 0, // Human Mystic
    18: 1, // Elven Fighter
    25: 1, // Elven Mystic
    31: 2, // Dark Elven Fighter
    38: 2, // Dark Elven Mystic
    44: 3, // Orc Fighter
    49: 3, // Orc Mystic
    53: 4  // Dwarven Fighter
});

function validateCreateRequest(data) {
    const name = typeof data.name === 'string' ? data.name : '';
    if (name.length > MAX_CHARACTER_NAME_LENGTH) return 0x03; // 16_ENG_CHARS
    if (!VALID_CHARACTER_NAME.test(name)) return 0x04;        // INCORRECT_NAME

    if (!Number.isInteger(data.sex) || (data.sex !== 0 && data.sex !== 1)) return 0x00;
    const maxHair = data.sex === 0 ? 4 : 6;
    if (!Number.isInteger(data.hair) || data.hair < 0 || data.hair > maxHair) return 0x00;
    if (!Number.isInteger(data.hairColor) || data.hairColor < 0 || data.hairColor > 3) return 0x00;
    if (!Number.isInteger(data.face) || data.face < 0 || data.face > 2) return 0x00;

    if (!Number.isInteger(data.classId) || !Object.prototype.hasOwnProperty.call(STARTER_CLASS_RACE, data.classId)) return 0x00;
    if (!Number.isInteger(data.race) || data.race !== STARTER_CLASS_RACE[data.classId]) return 0x00;
    return null;
}

function createNewChar(session, buffer) {
    const packet = new ReceivePacket(buffer);

    packet
        .readS()  // Name
        .readD()  // Race
        .readD()  // Sex
        .readD()  // Class ID
        .readD()  // Int (constant 0?)
        .readD()  // Str (constant 0?)
        .readD()  // Con (constant 0?)
        .readD()  // Men (constant 0?)
        .readD()  // Dex (constant 0?)
        .readD()  // Wit (constant 0?)
        .readD()  // Hair
        .readD()  // Hair Color
        .readD(); // Face

    return consume(session, {
             name: packet.data[ 0],
             race: packet.data[ 1],
              sex: packet.data[ 2],
          classId: packet.data[ 3],
             hair: packet.data[10],
        hairColor: packet.data[11],
             face: packet.data[12],
    });
}

function consume(session, data) {
    // C4 creates characters only from the character hall, one mutation at a time.
    if (!session?.accountId || session.actor || session.characterLeaving || session.characterMutating || session.socket?.destroyed) return;
    const validationError = validateCreateRequest(data);
    if (validationError !== null) {
        session.dataSendToMe(ServerResponse.charCreateFail(validationError));
        return;
    }
    const selection = session.characterSelection = (session.characterSelection || 0) + 1;
    session.characterMutating = true;
    const stillInLobby = () => session.characterSelection === selection
        && !session.socket?.destroyed && !session.actor && !session.characterLeaving;

    let pending;
    try {
        pending = Database.fetchCharacterName(data.name).then((rows) => {
            if (!stillInLobby()) return;
            if (rows[0]) {
                return session.dataSendToMe(
                    ServerResponse.charCreateFail(0x02)
                );
            }

            return Database.fetchCharacters(session.accountId).then((existingCharacters) => {
                if (!stillInLobby()) return;
                if (!Array.isArray(existingCharacters)) {
                    return session.dataSendToMe(
                        ServerResponse.charCreateFail(0x00)
                    );
                }
                if (existingCharacters.length >= MAX_CHARACTERS_PER_ACCOUNT) {
                    return session.dataSendToMe(
                        ServerResponse.charCreateFail(0x01)
                    );
                }

                return Shared.fetchClassInformation(data.classId).then((classInfo) => {
                    if (!stillInLobby()) return;
                    const templateRace = classInfo?.template?.race;
                    if (templateRace !== undefined && Number(templateRace) !== data.race) {
                        return session.dataSendToMe(
                            ServerResponse.charCreateFail(0x00)
                        );
                    }
                    const spawns = fetchSpawnPoints(data.classId);
                    if (!Array.isArray(spawns) || spawns.length === 0) {
                        return session.dataSendToMe(
                            ServerResponse.charCreateFail(0x00)
                        );
                    }
                    const coords = spawns[utils.randomNumber(utils.size(spawns))];

                    data = {
                        ...data, ...classInfo.vitals, ...coords
                    };

                    return Database.createCharacter(session.accountId, data).then((packet) => {
                        // Success is reported once the starter kit is written; a
                        // failed write reaches the catch below instead.
                        const charId = Number(packet.insertId);
                        return Promise.all([
                            awardBaseSkills   (charId, data.classId),
                            awardBaseGear     (charId, data.classId),
                            awardBaseShots    (charId, data.classId),
                            awardBaseShortcuts(charId, data.classId)
                        ]);
                    }).then(() => {
                        if (!stillInLobby()) return;
                        session.dataSendToMe(
                            ServerResponse.charCreateSuccess()
                        );

                        return Shared.fetchCharacters(session.accountId).then((characters) => {
                            if (!stillInLobby()) return;
                            Shared.enterCharacterHall(session, characters);
                        });
                    });
                });
            });
        }).catch((error) => {
            // A rejected promise nobody handles takes the whole server down. The
            // client only ever sees a failed creation.
            utils.infoWarn('Character', 'failed to create %s: %s', data.name, error?.message ?? error);

            if (stillInLobby()) {
                session.dataSendToMe(
                    ServerResponse.charCreateFail(0x00)
                );
            }
        });
    } catch (error) {
        session.characterMutating = false;
        throw error;
    }
    return Promise.resolve(pending).finally(() => {
        session.characterMutating = false;
    });
}

function fetchSpawnPoints(classId) {
    return ClassProgression.firstClassRow(DataCache.newbieSpawns, classId, 'strict')?.spawns;
}

function awardBaseSkills(id, classId) {
    const writes = [];
    DataCache.fetchSkillTreeFromClassId(classId, (skillTree) => {
        const skills = skillTree.skills;
        const level1 = skills?.filter((ob) => ob.levels.find((ob) => ob.pLevel === 1)) ?? [];

        level1.forEach((skill) => {
            skill.levels = skill.levels.filter((ob) => ob.pLevel === 1);
            DataCache.fetchSkillFromSelfId(skill.selfId, (skillDetails) => {
                skill = { ...utils.crushOb(skill), passive: skillDetails.template?.passive ?? false };
                writes.push(Database.setSkill(skill, id));
            });
        });
    });
    return Promise.all(writes);
}

function awardBaseGear(id, classId) {
    return Promise.all(StarterItemCatalog.starterRows(DataCache.newbieItems, classId, DataCache.items)
        .map((row) => Database.setItem(id, row)));
}

function awardBaseShots(id, classId) {
    return ShotStock.ensureCharacterStock(id, { classId, targetAmount: ShotStock.DEFAULT_TARGET_AMOUNT })
        .catch((err) => utils.infoWarn('Character', 'failed to award starter shots: %s', err.message));
}

function awardBaseShortcuts(id, classId) {
    const shortcuts = ClassProgression.firstClassRow(DataCache.newbieShortcuts, classId, 'strict')?.shortcuts ?? [];
    return Promise.all(shortcuts.map((shortcut) => Database.setShortcut(id, shortcut)));
}

module.exports = createNewChar;
