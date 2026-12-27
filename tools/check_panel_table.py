#!/usr/bin/env python3
"""Checks the panel's init table against the one Espressif publishes under Apache-2.0.

    python3 tools/check_panel_table.py [path/to/disp_init_data.h]

`firmware/src/board/panel.rs` says that its manufacturer register writes are, entry for
entry, the table in Espressif's esp-bsp (`bsp/esp_vocat/priv_include/disp_init_data.h` at the
commit below). This compares the two and fails if that is not so. Without an argument it
fetches Espressif's file from GitHub. Needs nothing but Python.
"""
import pathlib
import re
import sys
import urllib.request

COMMIT = "5cd3119c7031aba26f6297eca58ad142993908b3"
URL = f"https://raw.githubusercontent.com/espressif/esp-bsp/{COMMIT}/bsp/esp_vocat/priv_include/disp_init_data.h"
root = pathlib.Path(__file__).resolve().parent.parent


def numbers(text):
    return tuple(int(n, 16) for n in re.findall(r"0x[0-9A-Fa-f]+", text))


def ours():
    source = (root / "firmware/src/board/panel.rs").read_text()
    body = re.search(r"pub const INIT_COMMANDS[^=]*=\s*&\[(.*?)\n\];", source, re.S).group(1)
    body = re.sub(r"//.*", "", body)
    entry = re.compile(r"\(\s*(0x[0-9A-Fa-f]+)\s*,\s*&\[([^\]]*)\]\s*,\s*(\d+)\s*,?\s*\)", re.S)
    return [(int(m[1], 16), numbers(m[2]), int(m[3])) for m in entry.finditer(body)]


def theirs(text):
    text = re.sub(r"/\*.*?\*/", "", re.sub(r"//.*", "", text), flags=re.S)
    entry = re.compile(r"\{\s*(0x[0-9A-Fa-f]+)\s*,\s*\(uint8_t\s*\[\]\)\s*\{([^}]*)\}\s*,\s*(\d+)\s*,\s*(\d+)\s*\}", re.S)
    return [(int(m[1], 16), numbers(m[2])[: int(m[3])], int(m[4])) for m in entry.finditer(text)]


if len(sys.argv) > 1:
    published = pathlib.Path(sys.argv[1]).read_text()
else:
    with urllib.request.urlopen(URL, timeout=30) as response:
        published = response.read().decode()

table, reference = ours(), theirs(published)
# Ours: MADCTL and COLMOD, then the manufacturer block, then inversion on, sleep out, display on.
# Theirs: the manufacturer block, then inversion on, sleep out and a wait.
front, block, back = table[:2], table[2:-3], table[-3:]
problems = []
if [entry[0] for entry in front] != [0x36, 0x3A]:
    problems.append(f"the table does not begin with MADCTL and COLMOD: {front}")
if [entry[0] for entry in back] != [0x21, 0x11, 0x29]:
    problems.append(f"the table does not end with 21h, 11h, 29h: {back}")
if block != reference[: len(block)]:
    first = next((i for i, pair in enumerate(zip(block, reference)) if pair[0] != pair[1]), min(len(block), len(reference)))
    problems.append(f"the manufacturer block differs from Espressif's at entry {first}")
if [entry[0] for entry in reference[len(block):]] != [0x21, 0x11, 0x00]:
    problems.append("Espressif's table has more manufacturer writes than ours")
if problems:
    sys.exit("\n".join(problems))
print(f"{len(block)} manufacturer register writes (register, values and wait), identical to esp-bsp at {COMMIT[:7]}; {len(table)} entries in all")
