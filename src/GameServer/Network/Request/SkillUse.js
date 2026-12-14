const C4ProtocolNative = require('../../../C4ProtocolNative');
const RECIPE_BOOK_SKILLS = new Map([[1321, true], [1322, false]]);

function skillUse(session, buffer) {
    const [selfId, ctrl, shift] = C4ProtocolNative.decodeFields(buffer, 'ddc').ints;

    consume(session, {
        selfId,
        ctrl,
        shift
    });
}

function consume(session, data) {
    // In C4 the client activates recipe books from their skill icons; it does
    // not send RequestRecipeBookOpen from this UI path.
    const recipeBookKind = RECIPE_BOOK_SKILLS.get(Number(data.selfId));
    if (recipeBookKind !== undefined) {
        invoke('GameServer/Network/Request/RecipeBookOpen').open(session, recipeBookKind);
        return;
    }

    if (session.actor.skillset.fetchSkill(data.selfId)?.fetchPassive() ?? false) {
        return;
    }

    session.actor.skillRequest(data);
}

module.exports = skillUse;
