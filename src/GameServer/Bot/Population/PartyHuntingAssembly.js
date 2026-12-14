'use strict';

const SpotService = invoke('GameServer/Bot/AI/SpotService');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopHuntAsmNearby', 'botPopHuntAsmWait', 'botPopHuntAsmGathered',
    'botPopHuntAsmMeetingPending', 'botPopHuntAsmReady'
])();

const REASON = 'party_assembly_timeout';

function packMembers(members, spot = null, checkSpot = false) {
    return members.map((m) => ({
        characterId: Number(m?.characterId),
        phase: String(m?.phase || ''),
        activity: String(m?.activity || ''),
        hasTravel: Boolean(m?.stats?.travel),
        travelArrivalAt: Number(m?.stats?.travel?.arrivalAt),
        tradeMeeting: Boolean(m?.stats?.tradeMeeting),
        hasLoc: Boolean(m?.loc),
        locX: Number(m?.loc?.locX),
        locY: Number(m?.loc?.locY),
        locZ: Number(m?.loc?.locZ),
        inSpot: checkSpot && Boolean(m?.loc && SpotService.containsLocation(spot, m.loc))
    }));
}

const nearby = (members) => (members.length ? addon.botPopHuntAsmNearby(packMembers(members)) : false);
function wait(members, spot, timestamp) {
    const res = addon.botPopHuntAsmWait(packMembers(members, spot, true), Number(timestamp));
    return { at: res.at ?? null, absent: res.absent };
}
const gathered = (members, spot) => (members.length ? addon.botPopHuntAsmGathered(packMembers(members, spot, true)) : false);
const meetingPending = (members) => (members.length ? addon.botPopHuntAsmMeetingPending(packMembers(members)) : false);

const isGridSpotId = (id) => /^(-?\d+)_(-?\d+)(?::.+)?$/.test(id);

function ready(party, members, spot) {
    const Roster = require('../../Clan/ClanRaidRoster');
    if (Roster.markerFor(party) && !Roster.held(party, spot)
        && !Roster.exact((members || []).map((m) => Number(m.characterId)), Roster.markerFor(party).memberIds)) return false;
    const spotId = String(spot?.id || ''), raidBoss = spot?.raidBoss === true;
    if (!isGridSpotId(spotId) && !raidBoss) return true;
    if (!members?.length || party?.spotId !== spot?.id) return false;
    return addon.botPopHuntAsmReady(spotId, raidBoss, true, packMembers(members, spot, true));
}

module.exports = { ready, nearby, gathered, meetingPending, wait, REASON };
