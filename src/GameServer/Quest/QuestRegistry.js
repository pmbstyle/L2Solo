const QuestNative = require("../../QuestNative");

function scriptedEntry(id) {
  const reason = QuestNative.disabledReason(id);
  return {
    id,
    nativeKind: "scripted",
    status: reason ? "disabled" : "active",
    ...(reason ? { reason } : {}),
  };
}

function moduleEntry([id, name]) {
  const reason = QuestNative.disabledReason(id);
  return {
    id,
    modulePath: `./quests/${name}`,
    status: reason ? "disabled" : "active",
    ...(reason ? { reason } : {}),
  };
}

const scriptedIds = QuestNative.scriptedIds().sort((a, b) => a - b);

const entries = [
  ...scriptedIds.filter((id) => id < 350).map(scriptedEntry),
  moduleEntry([350, "Q350_EnhanceYourWeapon"]),
  ...scriptedIds.filter((id) => id > 350).map(scriptedEntry),
  ...[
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
  ].map(moduleEntry),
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
  if (entry.nativeKind === "scripted") {
    return require("./ScriptedQuest").create(entry.id);
  }
  if (entry.nativeKind === "forestWatch") {
    return require("./ForestWatchQuests").create(entry.id);
  }
  if (entry.nativeKind === "recipeContract") {
    return require("./RecipeFieldContract").create(entry.id);
  }
  return require(entry.modulePath);
}

function byId(id) {
  const entry = entries.find((item) => item.id === id);
  if (!entry) throw new Error(`Unknown quest id ${id}`);
  return createQuestForEntry(entry);
}

function activeQuests() {
  return entries
    .filter((entry) => entry.status === "active")
    .map(createQuestForEntry);
}

module.exports = { entries, activeQuests, createQuestForEntry, byId, equipmentTools };
