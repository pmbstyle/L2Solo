'use strict';

const loadNative = require('../../NativeAddon').createRequiredLoader(['clanCandidateCapIsHealingSkill', 'clanCandidateCapIsMainBuffSkill',
    'clanCandidateCapLearnedCraftLevel', 'clanCandidateCapHasSpoilSkills', 'clanCandidateCapEvalSpoil',
    'clanCandidateCapBuildClassFamilies', 'clanCandidateCapSelectClassIds']);
const Roles = invoke('GameServer/Bot/AI/BotRoles'), Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Rules = invoke('GameServer/Skills/C4SkillRules'), Buffs = invoke('GameServer/Bot/AI/PartyBuffLoadout');
const Craft = invoke('GameServer/Bot/Economy/CraftEligibility'), Gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const Data = invoke('GameServer/DataCache'), Tree = invoke('GameServer/Bot/Population/ColdSkillTree');

const optStr = v => (v === undefined || v === null ? undefined : String(v));
const skillInputs = skills => skills.map(s => ({ selfId: Number(s.selfId), level: Number(s.level) }));
const learnedSkills = (member = {}) => Combat.skillsFor(member, Number(Roles.classIdOf(member) || 0), Number(member.level || 1));

function healingSkill(skill) {
    const rule = Rules.resolveCached(skill);
    return loadNative().clanCandidateCapIsHealingSkill(Boolean(skill.passive), optStr(rule.skillType), optStr(rule.target), optStr(rule.sourceTarget));
}
function mainBuffSkill(skill, beneficiaries = []) {
    const semantic = Rules.resolveCached(skill);
    if (!loadNative().clanCandidateCapIsMainBuffSkill(Boolean(skill.passive), optStr(semantic.effectType), optStr(semantic.target), optStr(semantic.sourceTarget))) return false;
    const facade = { fetchSemantic: () => semantic };
    return beneficiaries.length === 0 || beneficiaries.some(member => Buffs.useful(member, facade, { raid: true }));
}
function contextualCapability(member = {}, requirement = {}, context = {}) {
    const kind = typeof requirement === 'string' ? requirement : requirement.kind;
    const role = invoke('GameServer/Clan/ClanRaidPolicy').raidRole(member);
    if (kind === 'tank' || kind === 'damage') return role === kind;
    if (kind === 'healer') return role === 'healer' && learnedSkills(member).some(healingSkill);
    if (kind === 'healingBuffer') return role === 'buffer' && Roles.isHealingBuffer(member) && learnedSkills(member).some(healingSkill);
    if (kind === 'mainBuffer') return role === 'buffer' && learnedSkills(member).some(skill => mainBuffSkill(skill, context.beneficiaries || []));
    if (kind === 'craft') {
        const input = context.learned ? { ...member, craftLevel: loadNative().clanCandidateCapLearnedCraftLevel(skillInputs(learnedSkills(member))) } : member;
        return !!context.recipe && Craft.canCraft(input, context.recipe);
    }
    if (kind === 'spoil') {
        const native = loadNative(), hasSkills = native.clanCandidateCapHasSpoilSkills(skillInputs(learnedSkills(member))), itemId = Number(context.itemId);
        return hasSkills && native.clanCandidateCapEvalSpoil(hasSkills, itemId, itemId > 0 ? Number(Gear.itemDropYield(context.reward, context.itemId, 'spoil').chance) : 0);
    }
    return false;
}
let familyTree = null, familyClasses = null, families = null;
function classIdsForRequirements(requirements = []) {
    const native = loadNative();
    if (familyTree !== Data.skillTree || familyClasses !== Data.classTemplates || !families) {
        familyTree = Data.skillTree; familyClasses = Data.classTemplates;
        const Raid = invoke('GameServer/Clan/ClanRaidPolicy');
        const ids = [...new Set([...(Data.classTemplates || []), ...(Data.skillTree || [])].map(row => Number(row.classId)))];
        families = native.clanCandidateCapBuildClassFamilies(ids.map(classId => ({
            classId, role: String(Raid.raidRole({ classId, level: 80 }) ?? ''), isHealingBuffer: Boolean(Roles.isHealingBuffer({ classId, level: 80 })),
            craftTreeLevel: Number(Tree.treeSkillLevel(classId, 80, 172)) || 0, spoilTreeLevel: Number(Tree.treeSkillLevel(classId, 80, 254)) || 0,
            sweepTreeLevel: Number(Tree.treeSkillLevel(classId, 80, 42)) || 0
        })));
    }
    return native.clanCandidateCapSelectClassIds(families, requirements.map(req => String((typeof req === 'string' ? req : req?.kind) ?? '')));
}

module.exports = { learnedSkills, healingSkill, mainBuffSkill, contextualCapability, classIdsForRequirements };
