const Persona = invoke('GameServer/Bot/AI/BotPersona');
const Speech = invoke('GameServer/Bot/AI/BotSpeechTemplates');
const SpeechLanguage = require('./BotSpeechLanguage');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiDialogueVoiceCreate', 'botAiDialogueVoiceStyleWeight', 'botAiDialogueVoiceTopicWeight',
    'botAiDialogueVoiceInitiation', 'botAiDialogueVoiceCloseChance', 'botAiDialogueVoiceWillingToReply'
])();

const engine = addon.botAiDialogueVoiceCreate();
const profile = (source = {}) => Persona.of(source);
const trait = (source, key) => {
    const v = profile(source)?.traits?.[key];
    return Number.isFinite(v) ? Math.max(0, Math.min(1, v)) : 0.5;
};
const traitsOf = (source) => {
    const t = profile(source)?.traits || {};
    return {
        sociability: Number(t.sociability ?? 0.5), empathy: Number(t.empathy ?? 0.5),
        assertiveness: Number(t.assertiveness ?? 0.5), caution: Number(t.caution ?? 0.5),
        ambition: Number(t.ambition ?? 0.5), resilience: Number(t.resilience ?? 0.5),
        commitment: Number(t.commitment ?? 0.5)
    };
};
const driveOf = (source) => { const d = profile(source)?.primaryDrive; return d == null ? undefined : String(d); };
function pick(values, weight) {
    let roll = Math.random() * values.reduce((sum, v) => sum + weight(v), 0);
    return values.find((v) => (roll -= weight(v)) < 0) || values[values.length - 1];
}
function line(key, source, values = {}, excluded = []) {
    const templates = (Speech.voices[key] || []).map(([style, rawTemplate]) => ({
        style, rawTemplate, localizedTemplate: SpeechLanguage.template(rawTemplate)
    }));
    const vals = Object.entries(values || {}).filter(([, v]) => v !== undefined && v !== null && v !== '').map(([k, v]) => ({ key: k, value: String(v) }));
    return engine.selectLine(String(key), templates, traitsOf(source), driveOf(source), vals, (excluded || []).map(String), Math.random());
}
module.exports = {
    profile, trait, pick, line,
    styleWeight: (s, style) => addon.botAiDialogueVoiceStyleWeight(traitsOf(s), driveOf(s), String(style)),
    topicWeight: (s, topic) => addon.botAiDialogueVoiceTopicWeight(traitsOf(s), driveOf(s), String(topic)),
    initiation: (s) => addon.botAiDialogueVoiceInitiation(traitsOf(s)),
    closeChance: (s) => addon.botAiDialogueVoiceCloseChance(traitsOf(s)),
    willingToReply: (s, scene) => addon.botAiDialogueVoiceWillingToReply(
        Number(s?.actor?.fetchId?.() || s?.characterId || 0), String(scene.openerId), String(scene.startedAt),
        String(scene.channel), String(scene.topic), traitsOf(s)
    ),
    snapshot: () => ({ histories: engine.snapshotCount() }),
    reset: () => engine.reset()
};
