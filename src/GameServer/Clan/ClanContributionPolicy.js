const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanContribScaledAdena', 'clanContribGiveFactor', 'clanContribAskedShare',
    'clanContribDuesRate', 'clanContribMemberRate', 'clanContribInvestFraction'
]);
const ProgressionRates = invoke('GameServer/ProgressionRates');
const Config = invoke('GameServer/Clan/ClanSimulationConfig');
const PurchaseFunding = invoke('GameServer/Bot/Economy/PurchaseFunding');

const num = (v, fallback = 0) => { const p = Number(v); return Number.isFinite(p) ? p : fallback; };
const optNum = (v) => (v === undefined || v === null ? undefined : Number(v));
const packTraits = (t) => t ? { empathy: optNum(t.empathy), commitment: optNum(t.commitment), sociability: optNum(t.sociability), ambition: optNum(t.ambition) } : undefined;

function walletAdena(state = {}) {
    return Math.max(0, num(state.adena), num(state.inventory?.['57']?.amount), num(state.inventory?.[57]?.amount));
}

function personalReserve(state = {}, config = Config) {
    return Math.ceil(PurchaseFunding.operatingReserve(state) * Math.max(0, num(config.personalAdenaReserveMultiplier, 1)));
}

function scaledAdenaRequirement(level = 0, rates = ProgressionRates.profile(), config = Config) {
    return loadNative().clanContribScaledAdena(
        Number(level), Number(config.levelOneAdenaBase), Number(config.levelTwoAdenaBase),
        num(rates?.adena, 1), num(config.adenaRateExponent, 0)
    );
}

const giveFactor = (traits = {}) => loadNative().clanContribGiveFactor(packTraits(traits));
const askedShare = (traits = {}) => loadNative().clanContribAskedShare(packTraits(traits));
const duesRate = (memberTraits = []) => loadNative().clanContribDuesRate(memberTraits.map(packTraits));

function ownGearPurchase(state = null) {
    const plan = state?.stats?.equipmentPlan;
    if (plan?.strategy !== 'market' || !(num(plan.market?.price) > 0)) return null;
    const escrow = state?.characterId
        ? invoke('GameServer/Bot/Economy/BotAfkMarketService').buyOrderEscrow(state.characterId) : 0;
    const available = plan.weaponBridge ? PurchaseFunding.budget(state, escrow)
        : PurchaseFunding.spendable(state, escrow, { itemId: plan.target?.selfId });
    return num(plan.market.price) <= available ? 'funded' : 'short';
}

function memberRate(clanRate, traits = {}, state = null, config = Config) {
    return loadNative().clanContribMemberRate(
        Number(clanRate), packTraits(traits), ownGearPurchase(state) === 'funded', num(config.contributionMaxFraction, 0.35)
    );
}

function investFraction(traits = {}, state = null, config = Config) {
    return loadNative().clanContribInvestFraction(
        packTraits(traits), ownGearPurchase(state) === 'funded', num(config.contributionMaxFraction, 0.35)
    );
}

module.exports = { walletAdena, personalReserve, scaledAdenaRequirement, giveFactor, askedShare, duesRate, memberRate, ownGearPurchase, investFraction };
