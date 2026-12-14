const QuestNative = require("../../QuestNative");

const entries = [
  ...[
    [1, "Q001_LettersOfLove"],
    [2, "Q002_WhatWomenWant"],
    [3, "Q003_WillTheSealBeBroken"],
    [4, "Q004_LongLiveThePaagrioLord"],
    [5, "Q005_MinersFavor"],
    [6, "Q006_StepIntoTheFuture"],
    [7, "Q007_ATripBegins"],
    [8, "Q008_AnAdventureBegins"],
    [9, "Q009_IntoTheCityOfHumans"],
    [10, "Q010_IntoTheWorld"],
    [11, "Q011_SecretMeetingWithKetraOrcs"],
    [12, "Q012_SecretMeetingWithVarkaSilenos"],
    [13, "Q013_ParcelDelivery"],
    [14, "Q014_WhereaboutsOfTheArchaeologist"],
    [15, "Q015_SweetWhispers"],
    [16, "Q016_TheComingDarkness"],
    [17, "Q017_LightAndDarkness"],
    [18, "Q018_MeetingWithTheGoldenRam"],
    [19, "Q019_GoToThePastureland"],
    [31, "Q031_SecretBuriedInTheSwamp"],
    [32, "Q032_AnObviousLie"],
    [33, "Q033_MakeAPairOfDressShoes"],
    [34, "Q034_InSearchOfCloth"],
    [35, "Q035_FindGlitteringJewelry"],
    [36, "Q036_MakeASewingKit"],
    [37, "Q037_MakeFormalWear"],
    [38, "Q038_DragonFangs"],
    [39, "Q039_RedEyedInvaders"],
    [42, "Q042_HelpTheUncle"],
    [43, "Q043_HelpTheSister"],
    [44, "Q044_HelpTheSon"],
    [45, "Q045_ToTalkingIsland"],
    [46, "Q046_OnceMoreInTheArmsOfTheMotherTree"],
    [47, "Q047_IntoTheDarkForest"],
    [48, "Q048_ToTheImmortalPlateau"],
    [49, "Q049_TheRoadHome"],
    [101, "Q101_SwordOfSolidarity"],
    [102, "Q102_FungusFever"],
    [103, "Q103_SpiritOfCraftsman"],
    [104, "Q104_SpiritOfMirrors"],
    [105, "Q105_SkirmishWithTheOrcs"],
    [106, "Q106_ForgottenTruth"],
    [107, "Q107_MercilessPunishment"],
    [108, "Q108_JumbleTumbleDiamondFuss"],
    [151, "Q151_CureForFeverDisease"],
    [152, "Q152_ShardsOfGolem"],
    [153, "Q153_DeliverGoods"],
    [154, "Q154_SacrificeToTheSea"],
    [155, "Q155_FindSirWindawood"],
    [156, "Q156_MillenniumLove"],
    [157, "Q157_RecoverSmuggledGoods"],
    [158, "Q158_SeedOfEvil"],
    [159, "Q159_ProtectTheWaterSource"],
    [160, "Q160_NerupasRequest"],
    [161, "Q161_FruitOfTheMotherTree"],
    [162, "Q162_CurseOfTheUndergroundFortress"],
    [163, "Q163_LegacyOfThePoet"],
    [164, "Q164_BloodFiend"],
    [165, "Q165_ShilensHunt"],
    [166, "Q166_MassOfDarkness"],
    [167, "Q167_DwarvenKinship"],
    [168, "Q168_DeliverSupplies"],
    [169, "Q169_OffspringOfNightmares"],
    [170, "Q170_DangerousSeduction"],
    [350, "Q350_EnhanceYourWeapon"],
    [401, "Q401_PathToWarrior"],
    [402, "Q402_PathToKnight"],
    [403, "Q403_PathToRogue"],
    [404, "Q404_PathToWizard"],
    [405, "Q405_PathToCleric"],
    [406, "Q406_PathToElvenKnight"],
    [407, "Q407_PathToElvenScout"],
    [408, "Q408_PathToElvenWizard"],
    [409, "Q409_PathToElvenOracle"],
    [410, "Q410_PathToPalusKnight"],
    [411, "Q411_PathToAssassin"],
    [412, "Q412_PathToDarkWizard"],
    [413, "Q413_PathToShillienOracle"],
    [414, "Q414_PathToOrcRaider"],
    [415, "Q415_PathToOrcMonk"],
    [416, "Q416_PathToOrcShaman"],
    [417, "Q417_PathToScavenger"],
    [418, "Q418_PathToArtisan"],
    [419, "Q419_GetAPet"],
    [420, "Q420_LittleWing"],
    [421, "Q421_LittleWingsBigAdventure"],
    [501, "Q501_ProofOfClanAlliance"],
    [503, "Q503_PursuitOfClanAmbition"],
    [267, "Q267_WrathOfVerdure"],
    [275, "Q275_DarkWingedSpies"],
    [276, "Q276_TotemOfTheHestui"],
    [340, "Q340_SubjugationOfLizardmen"],
    [363, "Q363_SorrowfulSoundOfFlute"],
    [364, "Q364_JovialAccordion"],
    [327, "Q327_ReclaimTheLand"],
    [330, "Q330_AdeptOfTaste"],
    [333, "Q333_BlackLionHunt"],
    [334, "Q334_TheWishingPotion"],
    [378, "Q378_GrandFeast"],
    [385, "Q385_YokeOfThePast"],
    [422, "Q422_RepentYourSins"],
    [634, "Q634_InSearchOfFragmentsOfDimension"],
    [635, "Q635_IntoTheDimensionalRift"],
    [1001, "Q1001_ThirdProfessionTrial"],
    [211, "Q211_TrialOfChallenger"],
    [212, "Q212_TrialOfDuty"],
    [213, "Q213_TrialOfSeeker"],
    [214, "Q214_TrialOfScholar"],
    [224, "Q224_TestOfSagittarius"],
    [228, "Q228_TestOfMagus"],
    [229, "Q229_TestOfWitchcraft"],
    [230, "Q230_TestOfSummoner"],
    [217, "Q217_TestimonyOfTrust"],
    [222, "Q222_TestOfDuelist"],
    [220, "Q220_TestimonyOfGlory"],
    [223, "Q223_TestOfChampion"],
    [215, "Q215_TrialOfPilgrim"],
    [233, "Q233_TestOfWarspirit"],
    [232, "Q232_TestOfLord"],
    [226, "Q226_TestOfHealer"],
    [227, "Q227_TestOfReformer"],
    [218, "Q218_TestimonyOfLife"],
    [219, "Q219_TestimonyOfFate"],
    [216, "Q216_TrialOfGuildsman"],
    [221, "Q221_TestimonyOfProsperity"],
    [225, "Q225_TestOfSearcher"],
    [231, "Q231_TestOfMaestro"],
  ].map(([id, name]) => {
    const reason = QuestNative.disabledReason(id);
    return {
      id,
      modulePath: `./quests/${name}`,
      status: reason ? "disabled" : "active",
      ...(reason ? { reason } : {}),
    };
  }),
  ...QuestNative.exportBeginnerDefs().map((d) => ({
    id: d.id,
    nativeKind: "beginner",
    status: "active",
  })),
  ...[1002, 1003, 1004, 1005, 1006].map((id) => ({
    id,
    nativeKind: "forestWatch",
    status: "active",
  })),
  ...require("../Items/RecipeFieldContracts").contracts.map(({ id }) => ({
    id,
    nativeKind: "recipeContract",
    status: "active",
  })),
  ...QuestNative.exportLowLevelDefs().map((d) => ({
    id: d.id,
    definitionId: d.id,
    status: "active",
  })),
  { modulePath: "./quests/FormalWear", status: "helper" },
  { modulePath: "./quests/PetTicketQuest", status: "helper" },
  { modulePath: "./quests/TravelerRoute", status: "helper" },
];

// Temporary equipment supplied and later taken by these native quests. Keep
// this passive metadata apart from handlers: the bot worker never loads quest
// execution or the world database just to decide whether an item is tradable.
function equipmentTools() {
  const activeIds = entries
    .filter((entry) => entry.status === "active" && Number.isInteger(entry.id))
    .map((entry) => entry.id);
  return QuestNative.equipmentTools(activeIds);
}

function createQuestForEntry(entry) {
  if (entry.definitionId || entry.nativeKind === "beginner") {
    return require("./DeclarativeQuest").createBuiltin(entry.id);
  }
  if (entry.nativeKind === "forestWatch") {
    return require("./ForestWatchQuests").create(entry.id);
  }
  if (entry.nativeKind === "recipeContract") {
    return require("./RecipeFieldContract").create(entry.id);
  }
  return require(entry.modulePath);
}

function activeQuests() {
  return entries
    .filter((entry) => entry.status === "active")
    .map(createQuestForEntry);
}

module.exports = { entries, activeQuests, createQuestForEntry, equipmentTools };
