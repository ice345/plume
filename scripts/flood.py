#!/usr/bin/env python3
"""終端壓力輸出（M0-10）：彩色文字、CJK、真彩、游標移動，持續 N 秒後結束。

用法：scripts/flood.py [秒數=10] [每秒上限 MB，0 = 不限]
"""
import os
import sys
import time

secs = float(sys.argv[1]) if len(sys.argv) > 1 else 10.0
cap = float(sys.argv[2]) if len(sys.argv) > 2 else 0.0

words = ["plume", "終端", "代理", "worktree", "交接", "feat/auth", "pnpm test", "通過", "失敗", "等你", "リズ", "青い鳥"]
lines = []
for i in range(512):
    parts = []
    for j in range(10):
        w = words[(i * 7 + j * 3) % len(words)]
        k = (i + j) % 6
        if k == 0:
            parts.append(f"\x1b[3{(i + j) % 8}m{w}\x1b[0m")
        elif k == 1:
            parts.append(f"\x1b[38;2;{(i * 13) % 256};{(j * 29) % 256};{(i * j) % 256}m{w}\x1b[0m")
        elif k == 2:
            parts.append(f"\x1b[1m{w}\x1b[22m")
        elif k == 3:
            parts.append(f"\x1b[48;5;{(i + j) % 256}m{w}\x1b[49m")
        else:
            parts.append(w)
    lines.append(f"{i:04d} " + " ".join(parts) + "\r\n")
block = "".join(lines).encode()

out = os.fdopen(sys.stdout.fileno(), "wb", buffering=0)
start = time.monotonic()
sent = 0
while True:
    now = time.monotonic() - start
    if now >= secs:
        break
    if cap > 0 and sent / 1e6 > cap * now:
        time.sleep(0.002)
        continue
    out.write(block)
    sent += len(block)
out.write(f"\x1b[0m\r\nflood: {sent / 1e6:.1f} MB in {secs:.0f}s\r\n".encode())
