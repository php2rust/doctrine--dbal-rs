#!/usr/bin/env python3
"""The gb18030 vectors of the MySQL C library, written to
tests/data/mysql_charset_c_api.json (scripts/record.sh
dbal-mysql-charset-c-api).

Under gb18030 mysqlnd's escape does not hold on the server
(tests/data/mysql_charset.json, quote.gb18030.server), so the drivers
escape as mysql_real_escape_string() of the MySQL C library does
(src/driver/mysql_charset.rs). This recorder asks that library, through
Python's mysqlclient package (MySQLdb), which must be built on
libmysqlclient and not on MariaDB Connector/C: "client" in the output is
the library's version.

It takes the strings from tests/data/mysql_charset.json (the cases, and
the bytes of "three" and "four"), so record that file first:

  cases      [hex of a string, hex of the quoted string]
  backslash  SHA-256 of the quoted form of every string of one byte ("1"),
             of two bytes ("2"), of three bytes of "three" ("3") and of
             four bytes of "four" ("4"), in order. Each result goes into
             the hash as its length (32 bits, little endian) and its bytes.
  server     what the server makes of SELECT HEX(<quoted>) for every string
             of one byte and every string of two bytes that starts with a
             byte from 0x80: "same", "changed" or "broken" (a syntax
             error).

The server is DBAL_TEST_MYSQL_URL (mysql://user:password@host:port/db).
"""
from __future__ import annotations

import hashlib
import itertools
import json
import os
from pathlib import Path
import struct
import sys
from urllib.parse import unquote, urlsplit

import MySQLdb

ROOT = Path(__file__).resolve().parents[2]
SYNTAX_ERROR = 1064


def strings(three: list[int], four: list[int]):
    """Every string of each length, with the key of its digest."""
    for length, alphabet in ((1, range(256)), (2, range(256)), (3, three), (4, four)):
        for string in itertools.product(alphabet, repeat=length):
            yield str(length), bytes(string)


def text(value: bytes | str) -> str:
    """A value of a result, which MySQLdb gives as bytes or as text."""
    return value.decode("ascii") if isinstance(value, bytes) else value


def main() -> int:
    url = urlsplit(os.environ.get("DBAL_TEST_MYSQL_URL", ""))
    if not url.hostname:
        print("DBAL_TEST_MYSQL_URL is not set", file=sys.stderr)
        return 1
    mysqlnd = json.loads((ROOT / "tests/data/mysql_charset.json").read_text(encoding="utf-8"))
    connection = MySQLdb.connect(
        host=url.hostname, port=url.port or 3306, user=unquote(url.username or ""),
        passwd=unquote(url.password or ""), db=url.path.lstrip("/"), charset="gb18030")

    def quote(string: bytes) -> bytes:
        return b"'" + connection.escape_string(string) + b"'"

    hashes: dict[str, hashlib._Hash] = {}
    for key, string in strings(mysqlnd["three"], mysqlnd["four"]):
        quoted = quote(string)
        hashes.setdefault(key, hashlib.sha256()).update(struct.pack("<I", len(quoted)) + quoted)

    server = {"same": 0, "changed": 0, "broken": 0}
    for _, string in strings([], []):
        if len(string) == 2 and string[0] < 0x80:
            continue
        try:
            connection.query(b"SELECT HEX(" + quote(string) + b")")
            read = text(connection.store_result().fetch_row()[0][0])
            server["same" if read.lower() == string.hex() else "changed"] += 1
        except MySQLdb.Error as error:
            if error.args[0] != SYNTAX_ERROR:
                raise
            server["broken"] += 1

    connection.query("SELECT VERSION()")
    json.dump({
        "client": MySQLdb.get_client_info(),
        "server": text(connection.store_result().fetch_row()[0][0]),
        "gb18030": {
            "cases": [
                [case[0], quote(bytes.fromhex(case[0])).hex()]
                for case in mysqlnd["quote"]["gb18030"]["cases"]
            ],
            "backslash": {key: digest.hexdigest() for key, digest in hashes.items()},
            "server": server,
        },
    }, sys.stdout, indent=4)
    sys.stdout.write("\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
