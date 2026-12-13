const HennaService = invoke('GameServer/Henna/HennaService');

function hennaList(session) {
    if (!session?.actor || session.characterLeaving) return;
    HennaService.sendHennaList(session);
}

module.exports = hennaList;
