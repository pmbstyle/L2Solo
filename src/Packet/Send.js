class SendPacket {
    constructor(opcode) {
        this.buffer = Buffer.from([opcode]);
    }

    append(data) {
        this.buffer = Buffer.concat([this.buffer, data]);
    }

    // Standard data types

    write(value, size) {
        const data = Buffer.alloc(size);
        const numericValue = typeof value === 'bigint' ? Number(value) : value;

        switch (size) {
            case 1: data.writeUInt8   (numericValue); break;
            case 2: data.writeInt16LE (numericValue); break;
            case 4: data.writeInt32LE (numericValue > 0x7fffffff ? numericValue - 0x100000000 : numericValue); break;
            case 8: data.writeDoubleLE(numericValue); break;
        }

        this.append(data);
        return this;
    }

    writeC(value) {
        return this.write(value, 1);
    }

    writeH(value) {
        return this.write(value, 2);
    }

    writeD(value) {
        return this.write(value, 4);
    }

    writeF(value) {
        return this.write(value, 8);
    }

    // Special cases

    writeB(array) {
        this.append(Buffer.from(array));
        return this;
    }

    writeS(text) {
        this.append(Buffer.from(text, 'ucs2'));
        this.append(Buffer.alloc(2));
        return this;
    }

    // Buffer

    fetchBuffer(checksum = true) {
        const pad = (Math.ceil(this.buffer.length / 4) * 4) - this.buffer.length;
        if (pad > 0) this.buffer = Buffer.concat([this.buffer, Buffer.alloc(pad)]);

        if (checksum) {
            this.append(Buffer.alloc(4 + (this.buffer.byteLength + 4) % 8));
        }
        return this.buffer;
    }
}

module.exports = SendPacket;
