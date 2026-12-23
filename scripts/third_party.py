#!/usr/bin/env python3
"""產生隨 App 附上的第三方授權清單 THIRD_PARTY_LICENSES.txt（M5-05）。

    python3 scripts/third_party.py          # 重新產生
    python3 scripts/third_party.py --check  # 檔案和現在的相依不符就失敗（CI 用）

來源：
- Rust crate：用 `cargo tree` 找出 plume（GUI 與 CLI）與 plumed 會連結進去的 crate
  （一般相依，不含 dev、build 相依），只看 macOS（arm64 與 x86_64）。授權全文取自 crate 附的
  授權檔；crate 沒附的（有些只在 Cargo.toml 寫了 license）用 SPDX 標準文字，著作權人寫 Cargo.toml
  的 authors。
- 不是 Rust 的元件（libghostty-vt 與它連結進來的 C/C++/Zig 程式碼）：見下面的 OTHERS，全文放在
  third_party/licenses/。升級 libghostty-vt（scripts/bootstrap.sh 的 VT_VERSION）或 Zig 時要一起看：
  `ar -t .tools/ghostty-vt/lib/libghostty-vt.a` 列出連結了哪些東西。

可以選的授權（例如 "MIT OR Apache-2.0"）依 PREFERENCE 的順序選一個。
系統字體（Menlo、Hiragino Mincho、Georgia 等）不隨 App 散布，不列。
"""

import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "THIRD_PARTY_LICENSES.txt")
VENDORED = os.path.join(ROOT, "third_party", "licenses")
SHIPPED = ("plume-app", "plume-daemon")
TARGETS = ("aarch64-apple-darwin", "x86_64-apple-darwin")

# 選授權的順序：越前面越優先。
PREFERENCE = [
    "MIT",
    "Apache-2.0",
    "BSD-3-Clause",
    "BSD-2-Clause",
    "ISC",
    "Zlib",
    "0BSD",
    "Unicode-3.0",
    "BSL-1.0",
    "CC0-1.0",
    "Unlicense",
    "MPL-2.0",
]

# 每種授權：專屬的檔名（小寫、開頭比對）與內文的特徵（通用的 LICENSE 檔靠這個認）。
FILES = {
    "MIT": (["license-mit", "license.mit", "mit-license", "licence-mit"], ["Permission is hereby granted, free of charge"]),
    "Apache-2.0": (["license-apache", "license.apache", "licence-apache"], ["Apache License", "Version 2.0"]),
    "BSD-3-Clause": (["license-bsd"], ["Redistribution and use", "Neither the name"]),
    "BSD-2-Clause": (["license-bsd"], ["Redistribution and use"]),
    "ISC": (["license-isc"], ["Permission to use, copy, modify, and/or distribute"]),
    "Zlib": (["license-zlib"], ["This software is provided 'as-is'"]),
    "0BSD": (["license-0bsd"], ["Permission to use, copy, modify, and/or distribute"]),
    "Unicode-3.0": (["license-unicode", "unicode"], ["UNICODE LICENSE"]),
    "BSL-1.0": (["license-boost", "license-bsl"], ["Boost Software License"]),
    "CC0-1.0": (["license-cc0"], ["CC0"]),
    "Unlicense": (["unlicense"], ["This is free and unencumbered software"]),
    "MPL-2.0": (["license-mpl"], ["Mozilla Public License"]),
}
GENERIC = re.compile(r"^(licen[cs]e|copying)(\.(md|txt))?$", re.I)
NOTICE = re.compile(r"^notice(\.(md|txt))?$", re.I)

# 不是 Rust 的元件：(名稱, 版本, 授權, 網址, 用在哪, [third_party/licenses 裡的檔案])
OTHERS = [
    ("Ghostty (libghostty-vt)", "1.0.2", "MIT", "https://github.com/ghostty-org/ghostty",
     "終端模擬核心", ["ghostty.txt"]),
    ("simdutf", "9.0.0", "MIT OR Apache-2.0（採 MIT）", "https://github.com/simdutf/simdutf",
     "libghostty-vt 連結", ["simdutf.txt"]),
    ("Highway", "66486a1", "Apache-2.0 OR BSD-3-Clause（採 BSD-3-Clause）", "https://github.com/google/highway",
     "libghostty-vt 連結", ["highway.txt"]),
    ("Wuffs", "0.4", "Apache-2.0 OR MIT（採 MIT）", "https://github.com/google/wuffs",
     "libghostty-vt 連結", ["wuffs.txt"]),
    ("uucode", "0.2.0", "MIT；含 Unicode 資料（Unicode-3.0）與 Bjoern Hoehrmann 的 UTF-8 解碼器（MIT）",
     "https://github.com/jacobsandlund/uucode", "libghostty-vt 連結",
     ["uucode.txt", "uucode-hoehrmann.txt", "unicode.txt"]),
    ("Zig（compiler_rt 與標準函式庫）", "0.17.1", "MIT", "https://ziglang.org",
     "編譯 libghostty-vt 時連結進去", ["zig.txt"]),
    ("Rust 標準函式庫", "", "MIT OR Apache-2.0（採 MIT）", "https://www.rust-lang.org",
     "每個執行檔", None),
]


def text_of(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        lines = f.read().replace("\r\n", "\n").replace("\r", "\n").split("\n")
    return "\n".join(l.rstrip() for l in lines).strip("\n") + "\n"


def mit(holder):
    body = text_of(os.path.join(VENDORED, "MIT.txt"))
    return body.replace("<year> <copyright holders>", holder)


def metadata():
    cmd = ["cargo", "metadata", "--format-version", "1", "--locked"]
    for t in TARGETS:
        cmd += ["--filter-platform", t]
    out = subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, text=True).stdout
    return json.loads(out)


def built_crates():
    """真的編進執行檔的 crate：(名稱, 版本)。

    `cargo metadata` 會把 dev-dependencies 打開的功能（例如 gpui 的 test-support）也算進一般相依；
    `cargo tree` 不帶 dev 時，功能照 `cargo build` 的方式算。
    """
    out = set()
    for t in TARGETS:
        cmd = ["cargo", "tree", "--locked", "-e", "normal", "--target", t]
        cmd += ["--prefix", "none", "--no-dedupe", "-f", "{p}"]
        for name in SHIPPED:
            cmd += ["-p", name]
        text = subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, text=True).stdout
        for line in filter(None, text.splitlines()):
            name, version = line.split()[:2]
            out.add((name, version.removeprefix("v")))
    return out


def shipped_crates(m):
    ws = set(m["workspace_members"])
    built = built_crates()
    found = [p for p in m["packages"] if (p["name"], p["version"]) in built]
    missing = built - {(p["name"], p["version"]) for p in found}
    assert not missing, f"cargo metadata 裡沒有 {sorted(missing)}"
    return sorted((p for p in found if p["id"] not in ws), key=lambda p: (p["name"], p["version"]))


def split_top(expr, op):
    """在最外層依 op（" AND " / " OR "）切開。"""
    parts, depth, cur, i = [], 0, "", 0
    while i < len(expr):
        c = expr[i]
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
        if depth == 0 and expr.startswith(op, i):
            parts.append(cur)
            cur, i = "", i + len(op)
            continue
        cur += c
        i += 1
    parts.append(cur)
    return [p.strip() for p in parts]


def strip_parens(s):
    while s.startswith("(") and s.endswith(")"):
        s = s[1:-1].strip()
    return s


def choose(expr):
    """回傳要遵守的授權清單（AND 的每一項各選一個）。"""
    expr = re.sub(r"\s*/\s*", " OR ", expr.strip())
    chosen = []
    for term in split_top(expr, " AND "):
        options = [strip_parens(o) for o in split_top(strip_parens(term), " OR ")]
        options = [o for part in options for o in split_top(part, " OR ")]
        ranked = sorted(options, key=lambda o: PREFERENCE.index(o) if o in PREFERENCE else len(PREFERENCE))
        if ranked[0] not in PREFERENCE:
            raise SystemExit(f"不認得的授權 {ranked[0]!r}（{expr}）：加進 PREFERENCE 與 FILES")
        chosen.append(ranked[0])
    return chosen


def license_dirs(p):
    """crate 的目錄；git 相依再往上找到 checkout 的根（授權檔常放在倉庫根目錄）。"""
    d = os.path.dirname(p["manifest_path"])
    dirs = [d]
    if (p.get("source") or "").startswith("git+"):
        while True:
            parent = os.path.dirname(d)
            if parent == d or os.path.basename(os.path.dirname(parent)) == "checkouts":
                break
            d = parent
            dirs.append(d)
    return dirs


def find_text(p, lic):
    names, marks = FILES[lic]
    for d in license_dirs(p):
        files = sorted(f for f in os.listdir(d) if os.path.isfile(os.path.join(d, f)))
        for f in files:
            if any(f.lower().startswith(n) for n in names):
                return text_of(os.path.join(d, f)), False
        for f in files:
            if GENERIC.match(f):
                t = text_of(os.path.join(d, f))
                if all(mk.lower() in t.lower() for mk in marks):
                    return t, False
    if lic == "MIT":
        holder = ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in p.get("authors") or [])
        return mit(holder or f"the {p['name']} authors"), True
    raise SystemExit(f"{p['name']} {p['version']}：找不到 {lic} 的授權全文；在 third_party/licenses 補一份並在這裡處理")


def notices(p):
    out = []
    for d in license_dirs(p)[:1]:
        for f in sorted(os.listdir(d)):
            if NOTICE.match(f):
                out.append(text_of(os.path.join(d, f)))
    return out


def generate():
    crates = shipped_crates(metadata())
    lines = []
    w = lines.append
    w("Plume — 第三方授權 / Third-party licenses")
    w("=" * 42)
    w("")
    w("Plume 包含以下開放原始碼元件。先列出每個元件的版本與授權，後面是授權全文；")
    w("同一份全文用在好幾個元件時只列一次。這個檔案由 scripts/third_party.py 產生。")
    w("")
    w("Plume includes the open-source components listed below, followed by the full")
    w("license texts. Identical texts are listed once. Generated by scripts/third_party.py.")
    w("")

    texts = {}  # 全文 -> [元件]

    def add(text, who):
        texts.setdefault(text, []).append(who)

    w("元件 / Components")
    w("-" * 17)
    w("")
    for name, version, lic, url, use, files in OTHERS:
        label = f"{name} {version}".strip()
        w(f"{label} — {lic} — {url}（{use}）")
        if files:
            add("\n".join(text_of(os.path.join(VENDORED, f)) for f in files), label)
        else:
            add(mit("The Rust Project Contributors"), label)
    w("")
    fallback = []
    for p in crates:
        lic = p.get("license")
        if not lic:
            raise SystemExit(f"{p['name']} {p['version']} 沒有寫授權：查清楚後在這裡處理")
        chosen = choose(lic)
        label = f"{p['name']} {p['version']}"
        note = "" if " OR " not in re.sub(r"\s*/\s*", " OR ", lic) else f"（採 {' AND '.join(chosen)}）"
        url = p.get("repository") or p.get("homepage") or ""
        w(f"{label} — {lic}{note}" + (f" — {url}" if url else ""))
        for c in chosen:
            t, generic = find_text(p, c)
            if generic:
                fallback.append(label)
            add(t, label)
            if c == "Apache-2.0":
                for n in notices(p):
                    add(n, f"{label}（NOTICE）")
    w("")
    if fallback:
        w("以下元件的套件沒有附授權檔，用的是 SPDX 標準文字，著作權人取自它的 Cargo.toml：")
        w("These packages ship without a license file; the SPDX text is used with the authors from Cargo.toml:")
        w(", ".join(fallback))
        w("")

    w("授權全文 / License texts")
    w("-" * 24)
    for text, who in sorted(texts.items(), key=lambda kv: kv[1][0].lower()):
        w("")
        w("=" * 72)
        w("用於 / Used by: " + ", ".join(who))
        w("=" * 72)
        w("")
        lines.append(text.rstrip("\n"))
    return "\n".join(lines) + "\n", len(crates), len(texts)


def main():
    out, n, t = generate()
    if "--check" in sys.argv[1:]:
        try:
            old = text_of(OUT)
        except FileNotFoundError:
            old = ""
        if old != out:
            sys.stderr.write("THIRD_PARTY_LICENSES.txt 跟現在的相依不符：執行 python3 scripts/third_party.py 重新產生\n")
            return 1
        print(f"THIRD_PARTY_LICENSES.txt 是最新的（{n} 個 crate、{t} 份全文）")
        return 0
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write(out)
    print(f"寫了 {os.path.relpath(OUT, ROOT)}：{n} 個 crate、{t} 份全文、{len(out.encode()) // 1024} KB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
