const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const SkillRankIndex = require('../Skills/SkillRankIndex');
const SkillModel = invoke('GameServer/Model/Skill');
const DataCache  = invoke('GameServer/DataCache');
const Database   = invoke('Database');
const CommonCraftSkills = invoke('GameServer/Crafting/CommonCraftSkills');
let siegeSkills;
const siege = () => (siegeSkills ||= require('../Siege/Skills'));

function definedLevel(skill, requestedLevel) {
    const levels = skill?.levels || [];
    return SkillRankIndex.findOrLastEligible(levels, requestedLevel) || null;
}

class Skillset {
    #actor;

    constructor(actor = null) {
        this.#actor = actor;
        this.resetSkills();
    }

    resetSkills() {
        this.skills = [];
    }

    fetchSkills() {
        const siegeSkills = siege().available(this.#actor);
        return siegeSkills.length ? [...this.skills, ...siegeSkills.filter(skill =>
            !this.skills.some(owned => owned.fetchSelfId() === skill.fetchSelfId()))] : this.skills;
    }

    fetchSkill(selfId) {
        const owned = this.skills.find((ob) => ob.fetchSelfId() === selfId);
        return owned || siege().find(this.#actor, selfId);
    }

    // Arena opponents are runtime-only actors. Populate their skillbook from
    // a caller-provided snapshot instead of querying/reconciling a synthetic
    // character id in SQLite.
    populateSnapshot(ownedSkills = []) {
        this.resetSkills();
        const skillLevel = (skill, requestedLevel) => SkillRankIndex.findOrLastEligible(skill?.levels ?? [], requestedLevel);

        (ownedSkills || []).forEach((ownedSkill) => {
            const row = ownedSkill?.model || ownedSkill;
            const definition = ItemTemplateIndex.findRequired(DataCache.skills ?? [], row?.selfId);
            if (!definition) return;
            const level = skillLevel(definition, row.level);
            if (!level) return;
            this.skills.push(new SkillModel({
                ...utils.crushOb(definition),
                ...level,
                selfId: definition.selfId,
                name: row.name || definition.template?.name,
                passive: row.passive ?? definition.template?.passive ?? false
            }));
        });
        return this.skills;
    }

    populate(characterId, callback = () => {}) {
        // Start anew
        this.resetSkills();

        const skillLevelLookup = (skill, level, success) => {
            const item = definedLevel(skill, level);
            item ? success(item) : utils.infoWarn('GameServer', 'unknown Skill Id %d with Level %d', skill.selfId, level);
        };

        return Database.fetchSkills(characterId).then((ownedSkills) => {
            ownedSkills.forEach((ownedSkill) => {
                DataCache.fetchSkillFromSelfId(ownedSkill.selfId, (skill) => {
                    skillLevelLookup(skill, ownedSkill.level, (level) => {
                        delete skill.levels; this.skills.push(new SkillModel({
                            ...utils.crushOb(skill), ...level
                        }));
                    });
                });
            });

            callback();
            return this.skills;
        });
    }

    populateForActor(actor, callback = () => {}) {
        const characterId = actor.fetchId();
        return this.reconcileAutomaticSkills(characterId, actor.fetchLevel?.())
            .catch((error) => {
                utils.infoWarn('Datapack', 'failed to reconcile automatic skills for %d: %s', characterId, error.message || error);
            })
            .then(() => this.populate(characterId, callback));
    }

    reconcileAutomaticSkills(characterId, characterLevel) {
        return Database.fetchSkills(characterId).then((ownedSkills) => {
            const desiredSkills = CommonCraftSkills.automaticSkills(characterLevel);
            return Promise.all(desiredSkills.map(({ selfId, level }) => {
                const stored = ownedSkills.find((skill) => Number(skill.selfId) === selfId);
                if (Number(stored?.level) >= level) return undefined;

                const definition = ItemTemplateIndex.findStrictRequired(DataCache.skills, selfId);
                const resolved = definedLevel(definition, level);
                if (!definition || !resolved) {
                    utils.infoWarn('Datapack', 'automatic Skill SelfId %d Level %d is undefined', selfId, level);
                    return undefined;
                }

                return Database.setSkill({
                    selfId,
                    name: definition.template?.name || definition.name,
                    passive: definition.template?.passive ?? false,
                    level: resolved.level
                }, characterId);
            }));
        });
    }

    awardSkills(id, classId, level, options = {}) {
        return new Promise((success, reject) => {
            if (!options || typeof options !== 'object' || Array.isArray(options)) throw new TypeError('invalid_skill_before_write');
            const descriptor = Object.getOwnPropertyDescriptor(options, 'beforeWrite');
            let skillOptions;
            if (descriptor) {
                if (!Object.prototype.hasOwnProperty.call(descriptor, 'value') || typeof descriptor.value !== 'function') {
                    throw new TypeError('invalid_skill_before_write');
                }
                skillOptions = Object.freeze({ beforeWrite: descriptor.value });
            } else if ('beforeWrite' in options) throw new TypeError('invalid_skill_before_write');
            const botTraining = Object.getOwnPropertyDescriptor(options, 'botTraining')?.value === true;
            const trainedDescriptor = Object.getOwnPropertyDescriptor(options, 'onTrained');
            const onTrained = typeof trainedDescriptor?.value === 'function' ? trainedDescriptor.value : null;
            const trainingResult = { spentSp: 0, consumedBooks: [], learnedCount: 0 };
            const createOrUpdateSkill = (skill) => {
                const skillDetails = ItemTemplateIndex.findStrictRequired(DataCache.skills, skill.selfId);
                if (!skillDetails) {
                    // A tree entry without a definition used to leave this promise pending forever.
                    // That is especially harmful during class transfer: the class is persisted before
                    // the client refresh packets are sent.
                    utils.infoWarn('Datapack', 'SkillTree ClassId %d references unknown Skill SelfId %d', classId, skill.selfId);
                    return Promise.resolve();
                }

                const requested = skill.levels.filter((ob) => ob.pLevel <= level).pop();
                const resolved = definedLevel(skillDetails, requested?.level);
                if (!resolved) {
                    utils.infoWarn('GameServer', 'unknown Skill Id %d with Level %d', skill.selfId, requested?.level);
                    return Promise.resolve();
                }

                return Database.fetchSkill(id, skill.selfId).then((ownedSkill) => {
                    const storedLevel = ownedSkill[0]?.level;
                    // Ancestor reconciliation never downgrades a trained rank.
                    if (Number(storedLevel) >= Number(resolved.level)) return;
                    if (botTraining) {
                        const ranks = skill.levels.filter((row) => Number(row.pLevel) <= Number(level)
                            && Number(row.level) > Number(storedLevel || 0)).sort((a, b) => a.level - b.level);
                        return (async () => {
                            for (const rank of ranks.filter((row) => SkillRankIndex.has(skillDetails.levels, row.level))) {
                                const result = await Database.learnBotSkill(id, skill.selfId, rank.level, skillOptions || {});
                                if (!result.learned) break;
                                trainingResult.spentSp += Number(result.spentSp || 0);
                                trainingResult.consumedBooks.push(...result.consumedBooks || []);
                                trainingResult.learnedCount++;
                                onTrained?.(result);
                            }
                        })();
                    }
                    if (storedLevel) return Database.updateSkillLevel(id, skill.selfId, resolved.level, skillOptions);
                    return Database.setSkill({
                        ...utils.crushOb(skill),
                        passive: skillDetails.template?.passive ?? false,
                        level: resolved.level
                    }, id, skillOptions);
                });
            };

            DataCache.fetchSkillTreeFromClassId(classId, (skillTree) => {
                try {
                    const skills = skillTree.skills;
                    const levelX = skills?.filter((ob) => ob.levels.find((ob) => ob.pLevel <= level)) ?? [];
                    // Serial writes and the final real read all reject outward.
                    levelX.reduce((previous, skill) => previous.then(() => createOrUpdateSkill(skill)), Promise.resolve())
                        .then(() => this.populate(id)).then(() => success(trainingResult), reject);
                } catch (error) { reject(error); }
            });
        });
    }
}

module.exports = Skillset;
