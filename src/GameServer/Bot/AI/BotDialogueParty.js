const { speech: botText, intentText } = require('./BotSpeechLanguage');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiDialoguePartyIsCandidateRequest', 'botAiDialoguePartyIsRequest',
    'botAiDialoguePartyIsArrivalRequest', 'botAiDialoguePartyShouldCheck', 'botAiDialoguePartyWantsLevel'
])();
const INTENT_SCHEMA = { type: 'string', enum: ['none', 'membership'],
    description: 'membership when discussing whether you and the speaker can form/join a party; none for other topics.' };
const PROMPT = 'When discussing whether you and the speaker can group, set partyIntent=membership, including indirect questions and mixed requests. Use none when only discussing other candidates or clan invitations. Party availability is checked by the server; never promise acceptance of a later invite.';

function reply(availability, subject = null, text = '') {
    const level = Number(subject?.actor?.fetchLevel?.() ?? subject?.level);
    const prefix = addon.botAiDialoguePartyWantsLevel(String(text)) && Number.isFinite(level) && level > 0 ? botText("I'm level {0}. ", level) : '';
    if (availability?.available) return prefix + botText("I'm open to grouping right now. Send an invite so we can check the party.");
    if (availability?.reason === 'bot_dead') return prefix + botText("I died and need to recover before we can group. Ask me again once I am back.");
    return prefix + botText("I cannot join right now: {0}.", availability?.reasonText || availability?.reason || botText("I need to check a few things first"));
}

module.exports = {
    INTENT_SCHEMA, PROMPT, reply,
    isCandidateRequest: (text) => addon.botAiDialoguePartyIsCandidateRequest(intentText(text)),
    isRequest: (text) => addon.botAiDialoguePartyIsRequest(intentText(text)),
    isArrivalRequest: (text) => addon.botAiDialoguePartyIsArrivalRequest(intentText(text)),
    shouldCheck: (text, decision = {}) => addon.botAiDialoguePartyShouldCheck(
        intentText(text), decision?.partyIntent == null ? undefined : String(decision.partyIntent),
        decision?.reply == null ? undefined : intentText(decision.reply)
    ),
    apply: (decision, availability, subject = null, text = '') => ({
        ...decision, action: 'say', reply: reply(availability, subject, text),
        reason: `party_policy:${availability?.reason || 'unavailable'}`, confidence: 1
    })
};
