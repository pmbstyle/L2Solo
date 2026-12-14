const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiDialogueChatTextNormalize', 'botAiDialogueChatTextSplitForTell'
])();

const DEFAULT_LINE_LIMIT = 120;
const DEFAULT_MAX_LINES = 3;
const optNum = (v) => (v === null || v === undefined ? undefined : Number(v));

module.exports = {
    DEFAULT_LINE_LIMIT,
    DEFAULT_MAX_LINES,
    normalize: (text) => addon.botAiDialogueChatTextNormalize(text ? String(text) : ''),
    splitForTell: (text, options = {}) => addon.botAiDialogueChatTextSplitForTell(
        text ? String(text) : '', optNum(options?.limit), optNum(options?.maxLines)
    )
};
