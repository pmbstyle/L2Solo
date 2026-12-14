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

function midQuestEntry(id) {
  const reason = QuestNative.disabledReason(id);
  return {
    id,
    nativeKind: "midQuest",
    status: reason ? "disabled" : "active",
    ...(reason ? { reason } : {}),
  };
}

function secondProfEntry(id) {
  const reason = QuestNative.disabledReason(id);
  return {
    id,
    nativeKind: "secondProf",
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
  midQuestEntry(419),
  secondProfEntry(420),
  secondProfEntry(421),
  ...[
    [501, "Q501_ProofOfClanAlliance"],
    [503, "Q503_PursuitOfClanAmbition"],
  ].map(moduleEntry),
  ...[267, 275, 276, 340, 363, 364, 327, 330, 333, 334, 378, 385, 422, 634, 635].map(midQuestEntry),
  moduleEntry([1001, "Q1001_ThirdProfessionTrial"]),
  ...[
    211, 212, 213, 214, 224, 228, 229, 230, 217, 222, 220, 223,
    215, 233, 232, 226, 227, 218, 219, 216, 221, 225, 231,
  ].map(secondProfEntry),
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
  if (entry.nativeKind === "midQuest") {
    return require("./MidQuest").create(entry.id);
  }
  if (entry.nativeKind === "secondProf") {
    return require("./SecondProfQuest").create(entry.id);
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
