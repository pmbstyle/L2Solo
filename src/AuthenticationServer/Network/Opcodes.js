const ClientRequest = invoke('AuthenticationServer/Network/Request');

// Establishes an `Opcode` table to handle client packets
const Opcodes = {
    table: (() => {
        const table = utils.tupleAlloc(0x100, (_, packet) => {
            utils.infoWarn('AuthServer', 'unknown Opcode 0x%s', utils.toHex(packet[0]));
        });

        table[0x00] = ClientRequest.authLogin;
        table[0x02] = ClientRequest.gameLogin;
        table[0x05] = ClientRequest.serverList;
        table[0x07] = ClientRequest.authGG;

        return table;
    })()
};

module.exports = Opcodes;
