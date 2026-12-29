"""Puts the names of functions behind the offsets of KeeMesh.exe in the output of where.exe.

    nm --defined-only --numeric-sort --demangle KeeMesh.exe > names
    where.exe 20 KeeMesh.exe | python symbols.py names
"""

import bisect
import re
import sys

BASE = 0x140000000
addresses, names = [], []
with open(sys.argv[1], encoding="utf-8", errors="replace") as listing:
    for line in listing:
        address, kind, name = line.rstrip("\n").split(" ", 2)
        if kind in "tT":
            addresses.append(int(address, 16) - BASE)
            names.append(name)
for line in sys.stdin:
    line = line.rstrip()
    found = re.match(r"  KeeMesh\.exe\+0x([0-9a-f]+)", line)
    if found:
        offset = int(found[1], 16)
        at = bisect.bisect_right(addresses, offset) - 1
        if at >= 0:
            line = f"{found[0]} {names[at]}+0x{offset - addresses[at]:x}"
    print(line)
