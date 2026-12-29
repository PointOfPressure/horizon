#!/usr/bin/env python3
"""web/build-single.py's name shortening: the panic stack's names lose hashes and long tails,
and every other byte of the module stays."""
import importlib.util
import pathlib
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
spec = importlib.util.spec_from_file_location("build_single", ROOT / "web" / "build-single.py")
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)


def leb(value):
    out = bytearray()
    while True:
        byte, value = value & 0x7F, value >> 7
        out.append(byte | (0x80 if value else 0))
        if not value:
            return bytes(out)


def section(kind, body):
    return bytes([kind]) + leb(len(body)) + body


def module(function_name):
    names = leb(1) + leb(0) + leb(len(function_name)) + function_name
    custom = leb(4) + b"name" + bytes([1]) + leb(len(names)) + names
    return b"\0asm\1\0\0\0" + section(1, b"\x01\x60\0\0") + section(0, custom) + section(0, leb(5) + b"other[0123456789abcdef]")


class Names(unittest.TestCase):
    def test_hashes_and_tails_go_and_the_rest_stays(self):
        long = b"core[0123456789abcdef]::run::<" + b"T" * 400 + b">"
        short = (b"core::run::<" + b"T" * 400)[:200]
        self.assertEqual(build.shorten_names(module(long)), module(short))


if __name__ == "__main__":
    unittest.main()
