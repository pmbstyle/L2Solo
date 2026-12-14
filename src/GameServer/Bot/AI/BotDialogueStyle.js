const config = require('../Population/PopulationConfig');
const addon = require('../../../NativeAddon').createRequiredLoader(['botAiDialogueStyle'])();

module.exports = () => addon.botAiDialogueStyle(config.speechLanguage == null ? undefined : String(config.speechLanguage));
