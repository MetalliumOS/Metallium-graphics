#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Pulls named functions (with the template/static lines before them) out of Mesa's Turnip sources into one include file, in the order given.
Nothing of Mesa is kept in this repository: the file is made at build time from a Mesa source tree.

    extract.py <mesa tree> <out.inc> <spec file>   (one item a line: file, regex, end; tab separated, end optional)

The regex must match exactly one line (the one with the name; put `^` and `\\b` in it). `end` is what ends the item when it is not a function (`};` for a table); the default is a line that is just `}`."""
import sys, re

tree, out = sys.argv[1], sys.argv[2]
chunks = []
cache = {}
for spec in [l for l in open(sys.argv[3]).read().split("\n") if l.strip() and not l.startswith("#")]:
    parts = spec.split("\t")
    fname, name = parts[0], parts[1]
    end = parts[2] if len(parts) > 2 else "}"
    path = f"{tree}/src/freedreno/vulkan/{fname}"
    lines = cache.setdefault(path, open(path).read().split("\n"))
    pat = re.compile(name)
    hits = [i for i, l in enumerate(lines) if pat.match(l)]
    if len(hits) != 1:
        sys.exit(f"{spec}: {len(hits)} matches (wanted exactly 1)")
    start = hits[0]
    while start > 0 and lines[start - 1].strip() not in ("", "}", "};") and not lines[start - 1].startswith(("#", "/*", " *", "//")):
        start -= 1
    stop = start
    while lines[stop] != end:
        stop += 1
    chunks.append(f"// ---- {fname}: {name}\n" + "\n".join(lines[start:stop + 1]) + "\n")
open(out, "w").write("\n".join(chunks))
