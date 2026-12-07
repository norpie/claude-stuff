"""Apply same-length patches to Claude Code's Bun executable.

usage: apply.py BINARY PATCHES_JSON

PATCHES_JSON is a list of {"name", "old", "new", "count"}. Every count is checked before anything is
written. Bun runs a module's precompiled bytecode without checking it against the module's source, so
each module whose source a patch touches has its bytecode pointer zeroed, which makes Bun parse the
patched source instead.
"""

import json
import struct
import sys

TRAILER = b"\n---- Bun! ----\n"
# Bun's Offsets, just before the trailer: byte_count u64, modules (u32 offset, u32 length),
# entry_point_id u32, compile_exec_argv (u32, u32), flags u32.
OFFSETS = struct.Struct("<QII")
OFFSETS_SIZE = 32
# Bun's CompiledModuleGraphFile: name, contents, sourcemap, bytecode, module_info and
# bytecode_origin_path as (u32 offset, u32 length), then four u8.
RECORD_SIZE = 52
CONTENTS = 8
BYTECODE = 24


def fail(message):
    sys.exit(f"claude-code-patched: {message}")


def find_all(data, needle):
    found = []
    at = data.find(needle)
    while at != -1:
        found.append(at)
        at = data.find(needle, at + 1)
    return found


def modules(data):
    trailer = data.rfind(TRAILER)
    if trailer == -1:
        fail("no Bun trailer in the binary")
    offsets = trailer - OFFSETS_SIZE
    byte_count, table, table_len = OFFSETS.unpack_from(data, offsets)
    base = offsets - byte_count
    if table_len % RECORD_SIZE != 0 or base < 0:
        fail(f"unexpected Bun module table: base {base}, table length {table_len}")
    for record in range(base + table, base + table + table_len, RECORD_SIZE):
        start, length = struct.unpack_from("<II", data, record + CONTENTS)
        yield record, base + start, base + start + length


def main():
    path, patches_path = sys.argv[1], sys.argv[2]
    with open(patches_path) as f:
        patches = json.load(f)
    with open(path, "rb") as f:
        data = bytearray(f.read())

    hits = []
    for patch in patches:
        old, new = patch["old"].encode(), patch["new"].encode()
        if len(old) != len(new):
            fail(f"patch {patch['name']!r}: old is {len(old)} bytes, new is {len(new)}")
        at = find_all(data, old)
        if len(at) != patch["count"]:
            fail(f"patch {patch['name']!r}: expected {patch['count']} occurrences, found {len(at)}")
        hits += [(a, new, patch["name"]) for a in at]

    for at, new, name in hits:
        data[at : at + len(new)] = new
        print(f"{name}: patched at {at}")

    for record, start, end in modules(data):
        if any(start <= at < end for at, _, _ in hits):
            struct.pack_into("<II", data, record + BYTECODE, 0, 0)
            print(f"dropped the bytecode of the module at {start}")

    with open(path, "wb") as f:
        f.write(data)


main()
