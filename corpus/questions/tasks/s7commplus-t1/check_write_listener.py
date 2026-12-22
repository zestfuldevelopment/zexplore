"""Check: the server emulator reports each accepted client write to its write listeners."""

from s7commplus.client import S7CommPlusClient
from s7commplus.error import S7Error
from s7commplus.protocol import DataType, Ids
from s7commplus.server import S7CommPlusServer

AREA = Ids.DB_ACCESS_AREA_BASE + 1


def main():
    server = S7CommPlusServer()
    symbols = {(2,): ("Int", 0, 0), (3,): ("Bool", 4, 3)}
    db1 = server.register_symbolic_db(1, bytearray(16), 0x90000001, b"", symbols)
    server.register_raw_db(2, bytearray(8), read_only=True)

    calls = []

    def failing(db_number, byte_offset, data):
        calls.append(("failing", db_number, byte_offset, bytes(data)))
        raise RuntimeError("listener failure")

    def recording(db_number, byte_offset, data):
        # The data is already stored when a listener runs.
        stored = db1.read(byte_offset, len(data)) if db_number == 1 else b""
        calls.append(("recording", db_number, byte_offset, bytes(data)))
        calls.append(("stored", stored))

    server.add_write_listener(failing)
    server.add_write_listener(recording)
    server.start(host="127.0.0.1", port=0)
    client = S7CommPlusClient()
    try:
        client.connect("127.0.0.1", port=server.port)

        def expect(write, offset, data, stored=None):
            calls.clear()
            write()
            assert calls[:2] == [("failing", 1, offset, data), ("recording", 1, offset, data)], calls
            assert len(calls) == 3, calls
            assert calls[2] == ("stored", data if stored is None else stored), calls

        def refused(write):
            calls.clear()
            try:
                write()
            except S7Error:
                pass
            else:
                raise AssertionError("the write should have been refused")
            assert calls == [], calls

        expect(lambda: client.db_write(1, 6, b"\x01\x02"), 6, b"\x01\x02")
        expect(lambda: client.write_symbolic(AREA, [2], b"\x00\x05", datatype=DataType.INT), 0, b"\x00\x05")
        # A Bool: the value byte the client sent, at the byte offset of the symbol.
        expect(lambda: client.write_symbolic(AREA, [3], b"\x01", datatype=DataType.BOOL), 4, b"\x01", stored=b"\x08")
        assert db1.read(4, 1) == b"\x08"

        refused(lambda: client.db_write(2, 0, b"\x01"))  # read-only block
        refused(lambda: client.db_write(9, 0, b"\x01"))  # no such block
        refused(lambda: client.db_write(1, 15, b"\x01\x02"))  # outside the block
        refused(lambda: client.write_symbolic(AREA, [2], b"\x01", datatype=DataType.USINT))  # wrong size
        refused(lambda: client.write_symbolic(AREA, [9], b"\x00\x01", datatype=DataType.INT))  # no such symbol

        # One request with an accepted and a refused item reports only the accepted one.
        calls.clear()
        try:
            client.db_write_multi([(2, 0, b"\x01", DataType.BLOB), (1, 8, b"\x07", DataType.BLOB)])
        except S7Error:
            pass
        assert [c for c in calls if c[0] == "recording"] == [("recording", 1, 8, b"\x07")], calls

        # Writes made in the server process are not client writes.
        calls.clear()
        db1.write(0, b"\x09")
        assert calls == [], calls

        assert client.db_read(1, 8, 1) == b"\x07"  # the session survived the failing listener
    finally:
        client.disconnect()
        server.stop()
    print("ok")


main()
