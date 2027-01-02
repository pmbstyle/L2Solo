'use strict';

// Presentation only: the server still reads every INI key normally.
const hiddenFields = {
    BotPopulation: new Set([
        'generatedColdSeedDelayMs',
        'enabled', 'developerDiagnostics', 'coldWorkerHeapSnapshot', 'decisionTrace',
        'backgroundResolverEnabled', 'backgroundPartyEnabled', 'partyMaxSize', 'opportunisticRaidsEnabled', 'opportunisticRaidAliveFraction',
        'opportunisticRaidIntervalMs', 'opportunisticRaidMemberCooldownMs',
        'opportunisticRaidMaxParties', 'opportunisticRaidMaxFightSeconds', 'opportunisticRaidShotReserve', 'opportunisticRaidExpeditionMs',
        'phasePolicyEnabled', 'backgroundGovernorEnabled', 'backgroundJobTickMs', 'backgroundGovernorWindowMs',
        'backgroundGovernorIdleBudgetMs', 'backgroundGovernorPlayerBudgetMs', 'backgroundGovernorIdleDbQueueMax',
        'backgroundGovernorPlayerDbQueueMax', 'backgroundGovernorLagAbortMs', 'partyHistoryRetentionMs', 'partyHistoryCleanupBatchSize', 'classMix',
        'activationRadius', 'cooldownRadius', 'cooldownGraceMs', 'maxActivationsPerScan', 'activationFloorDirectZ',
        'activationFloorGeoChecksPerScan', 'activationFloorCacheMs', 'activationFloorCacheLimit'
    ]),
    General: new Set(['protocol']),
    GameServer: new Set(['maxOnline', 'pvp', 'id']),
    AuthServer: new Set(['protocol', 'blowfishKey']),
    Enchant: new Set(['crystalWeaponChance', 'crystalMageWeaponChance', 'crystalArmorChance', 'crystalAccessoryChance']),
    ClanSimulation: new Set(['llmGoalManagementEnabled', 'llmTitleManagementEnabled', 'localCrestGenerationEnabled', 'maxBotMemberShare', 'bloodMarkItemId', 'bloodMarkSourceNpcId', 'strategyRetryMs', 'actionBatchSize', 'actionLeaseMs', 'actionRetryMs']),
    ClanWars: new Set(['reviewMs', 'intelTtlMs'])
};

const siegeLabels = {
    enabled: 'Enable castle sieges',
    botSieges: 'Autonomous bot sieges',
    intervalDays: 'Repeat interval (hours)',
    registrationLeadMinutes: 'Registration cutoff (hours)',
    durationMinutes: 'Siege duration (minutes)'
};
const sevenLabels = {
    enabled: 'Enable Seven Signs',
    botParticipation: 'Bot participation',
    changeHour: 'Monday reset hour',
    phaseMinutes: 'Accelerated phase (minutes)',
    restrictDungeons: 'Restrict dungeon access',
    castleRules: 'Castle participation rules',
    dawnFee: 'Dawn entry fee (Adena)',
    maxContribution: 'Contribution limit',
    festivalMinPlayers: 'Festival party size',
    mammonMinutes: 'Mammon travel interval (minutes)'
};
const christmasLabels = { christmasDecorations: 'Christmas decorations', christmasEvent: 'Christmas event' };
const sectionOrder = ['General', 'Progression', 'Enchant', 'BotPopulation', 'ClanSimulation', 'ClanWars', 'Sieges', 'SevenSigns', 'SeasonalEvents', 'AI', 'GameServer', 'AuthServer', 'WorldObserver', 'Database'];
const groups = {
    General: [
        ['Progression', ['maxLevel', 'progressionPreset']],
        ['Experience & skills', ['expRate', 'spRate', 'questExpRate', 'questSpRate']],
        ['Economy & drops', ['adenaRate', 'dropChanceRate', 'epicDropChanceRate', 'spoilRate', 'questRewardRate', 'questAdenaRate']],
        ['Character rules & display', ['newbieRewardPolicy', 'pkDeathDropChance', 'showMonsterLevel', 'autoLearnSkills', 'autoClassMaster']]
    ],
    Enchant: [
        ['Weapons', ['weaponChance', 'blessedWeaponChance', 'mageWeaponChance', 'blessedMageWeaponChance', 'maxWeapon']],
        ['Armour', ['armorChance', 'blessedArmorChance', 'maxArmor']],
        ['Jewellery', ['accessoryChance', 'blessedAccessoryChance', 'maxAccessory']],
        ['Safe enchant levels', ['safeMax', 'safeMaxFull']]
    ],
    BotPopulation: [
        ['Population & seeding', ['maxPlayingPopulation', 'starterBotsPerRace', 'generatedColdBatchSize']],
        ['Behavior & travel', ['pvpAggression', 'knowledgeErrorsEnabled']],
        ['Social scenes', ['speechLanguage', 'ambientScenesEnabled', 'ambientSceneCooldownMs', 'ambientPairCooldownMs', 'ambientSceneTtlMs']],
        ['Logging', ['devLogPlayerChat']]
    ],
    ClanSimulation: [
        ['Clans & recruitment', ['enabled', 'maxBotClans', 'founderMinLevel', 'founderTopShare', 'founderQuorum', 'founderMinPartyHistory', 'existingClanSuitabilityThreshold']],
        ['Treasury & contributions', ['levelOneAdenaBase', 'levelTwoAdenaBase', 'adenaRateExponent', 'personalAdenaReserveMultiplier', 'contributionMaxFraction']],
        ['Warehouse & market', ['warehouseDepositBatchSize', 'bloodMarkMaxPrice']],
        ['Strategy & goals', ['strategicManagementEnabled', 'catastrophicFailureThreshold', 'strategyMinHoldMs', 'strategyStallMs', 'goalReviewMs']],
        ['Equipment planning', ['equipmentReviewMs', 'equipmentPartyStallMs', 'equipmentHardStallMs', 'equipmentMaxExpectedKills']],
        ['Clan operations', ['operationMinMembers', 'operationMaxMembers', 'operationMaxTargetLevelGap']],
        ['Processing budgets', ['resolveIntervalMs', 'resolveBatchSize', 'resolveBudgetMs', 'actionPlayerBudgetMs', 'founderResolveBudgetMs', 'founderPlayerBudgetMs']]
    ],
    ClanWars: [
        ['Diplomacy', ['enabled', 'hostilityThreshold', 'minHarmEpisodes', 'quietWithdrawMs', 'redeclareCooldownMs']],
        ['Parties & campaigns', ['minMembers', 'maxMembers', 'maxActiveOperations', 'operationMs', 'operationCooldownMs']],
        ['Loss response', ['lossWindowMs', 'counterattackCooldownMs']]
    ],
    Sieges: [
        ['Participation', ['enabled', 'botSieges']],
        ['Schedule', ['intervalDays', 'registrationLeadMinutes', 'durationMinutes']]
    ],
    SevenSigns: [['Seven Signs', Object.keys(sevenLabels)]],
    SeasonalEvents: [['Christmas', Object.keys(christmasLabels)]],
    AI: [
        ['Provider connection', ['enabled', 'apiUrl', 'apiKey']],
        ['Models', ['model', 'partyRouterModel']],
        ['Clan AI features', ['llmGoalManagementEnabled', 'llmTitleManagementEnabled', 'localCrestGenerationEnabled']],
        ['Model responses', ['temperature', 'reasoningEffort', 'completionLimitParam', 'strictSchema']],
        ['Request limits', ['maxConcurrentRequests']]
    ],
    GameServer: [
        ['Network', ['hostname', 'port', 'advertisedHostname']],
        ['Player storage', ['playerWarehouseSlots']],
        ['Active effects', ['buffLimit', 'debuffReservedSlots']]
    ],
    AuthServer: [
        ['Network', ['hostname', 'port']],
        ['Accounts', ['autoCreate']]
    ],
    WorldObserver: [['Connection', ['enabled', 'hostname', 'port']]],
    Database: [['World data', ['path']]],
    Progression: [['Level cap', ['contentCap']]]
};

// [Perf] is the developer's measurement tool (scripts/perf.js), not a player setting.
const hiddenSections = new Set(['Perf']);

function fieldVisible(section, key) {
    if (hiddenSections.has(section)) return false;
    if (section === 'Sieges') return Object.hasOwn(siegeLabels, key);
    if (section === 'SevenSigns') return Object.hasOwn(sevenLabels, key);
    return section === 'Database' ? key === 'path' : !hiddenFields[section]?.has(key);
}
function fieldLayout(section, key) {
    let order = 0;
    for (const [group, keys] of groups[section] || []) {
        const index = keys.indexOf(key);
        if (index >= 0) return { group, order: order + index,
            label: { SevenSigns: sevenLabels, Sieges: siegeLabels, SeasonalEvents: christmasLabels }[section]?.[key] };
        order += keys.length;
    }
    return { group: 'Other options', order: 10000 };
}

module.exports = { sectionOrder, fieldVisible, fieldLayout };
