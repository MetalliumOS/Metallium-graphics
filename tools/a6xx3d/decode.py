#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Turns r3dgen's output into a readable listing: packets, register names (from Mesa's generated a6xx.xml.h) and the 64-bit sentinel addresses.
    decode.py <r3dgen output> <registers/adreno folder with a6xx.xml.h and adreno_pm4.xml.h>"""
import re, sys
txt = open(sys.argv[1]).read()
d = sys.argv[2]
regs = {}
for m in re.finditer(r"#define REG_([A-Z0-9_]+)\s+(0x[0-9a-fA-F]+)\s*$", open(f"{d}/a6xx.xml.h").read(), re.M):
    n, v = m.group(1), int(m.group(2), 16)
    if "(" in n: continue
    regs.setdefault(v, n)
ops = {}
src = open(f"{d}/adreno_pm4.xml.h").read()
block = src[src.index("enum adreno_pm4_type3_packets"):]
block = block[:block.index("};")]
for m in re.finditer(r"\b(CP_[A-Z0-9_]+)\s*=\s*(0x[0-9a-fA-F]+|\d+)", block):
    ops.setdefault(int(m.group(2), 0), m.group(1))
ops.update({50: "CP_LOAD_STATE6_GEOM", 52: "CP_LOAD_STATE6_FRAG", 54: "CP_LOAD_STATE6"})
words = [int(l.split()[1], 16) for l in txt.split("WORDS\n")[1].split("\n") if re.match(r"^\d+ 0x", l)]
sent = {0x1111: "vs binary", 0x2222: "fs binary", 0x3333: "bin preamble", 0x4444: "dst", 0x5555: "global (seqno)", 0x6666: "nop data", 0x7777: "global (bcolor)"}
out = []
i = 0
while i < len(words):
    w = words[i]
    if w >> 28 == 4:
        cnt, reg = w & 0x7F, (w >> 8) & 0x3FFFF
        out.append(f"{i:4}: PKT4 {regs.get(reg, '?')} (0x{reg:04x}) x{cnt}")
        for k in range(cnt):
            out.append(f"{i+1+k:4}:     0x{words[i+1+k]:08x}")
        i += 1 + cnt
    elif w >> 28 == 7:
        cnt, op = w & 0x3FFF, (w >> 16) & 0x7F
        out.append(f"{i:4}: PKT7 {ops.get(op, '?')} ({op}) x{cnt}")
        for k in range(cnt):
            out.append(f"{i+1+k:4}:     0x{words[i+1+k]:08x}")
        i += 1 + cnt
    else:
        out.append(f"{i:4}: ???? 0x{w:08x}"); i += 1
print("\n".join(out))
hi = {}
for k, w in enumerate(words):
    if (w >> 16) in sent and k > 0:
        hi.setdefault(w >> 16, []).append(k)
print("\nSENTINELS (word index of the high half):", {sent[k]: v for k, v in hi.items()})
