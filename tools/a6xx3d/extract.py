#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Pulls named functions (with the template/static lines before them) out of Mesa's Turnip sources into one include file, in the order given.
Nothing of Mesa is kept in this repository: the file is made at build time from a Mesa source tree.

    extract.py <mesa tree> <out.inc> <spec file>   (one item a line: file, regex, end, options; tab separated; `end` may be empty; options `drop=<regex>` removes the matching lines, `sub=<old>=><new>` replaces text, `as=<name>` renames)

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
    body = lines[start:stop + 1]
    for opt in parts[3:]:
        if opt.startswith("drop="):   # lines of the function that do not apply (each is listed in the generator's README)
            drop = re.compile(opt[5:])
            body = [l for l in body if not drop.search(l)]
        elif opt.startswith("sub="):   # sub=<old>=><new>: a text replacement in the function
            old_t, new_t = opt[4:].split("=>")
            body = [l.replace(old_t, new_t) for l in body]
        elif opt.startswith("as="):   # the function under another name (to have two versions of it)
            old = re.sub(r"[\^\\b]", "", name).strip()
            body = [re.sub(r"\b" + re.escape(old) + r"\b", opt[3:], l, count=1) if i < 6 and l.startswith(old) else l for i, l in enumerate(body)]
    chunks.append(f"// ---- {fname}: {name}\n" + "\n".join(body) + "\n")
open(out, "w").write("\n".join(chunks))
