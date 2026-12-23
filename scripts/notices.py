#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.txt: the licenses of every library that ends up in the app.

    python3 scripts/notices.py           # after changing dependencies (run `npm ci` in ui/ first)
    python3 scripts/notices.py --check   # fails if the file is out of date
"""
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD-PARTY-NOTICES.txt"
TARGETS = ["aarch64-apple-darwin", "x86_64-apple-darwin", "aarch64-pc-windows-msvc", "x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]
NAMES = ("license", "licence", "copying", "copyright", "notice", "unlicense")

MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""
BSD3 = """Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE."""


def rust_libraries():
    """Everything compiled into the app, for any system. Tools used only while building are left out."""
    found = {}
    for target in TARGETS:
        out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target], cwd=ROOT, check=True, capture_output=True, text=True, encoding="utf-8").stdout
        meta = json.loads(out)
        packages = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        todo, seen = list(meta["workspace_members"]), set()
        while todo:
            i = todo.pop()
            if i in seen:
                continue
            seen.add(i)
            for d in nodes[i]["deps"]:
                macro = any(t["kind"] == ["proc-macro"] for t in packages[d["pkg"]]["targets"])
                if not macro and any(k["kind"] is None for k in d["dep_kinds"]):
                    todo.append(d["pkg"])
        found.update({i: packages[i] for i in seen if packages[i]["source"]})
    for p in found.values():
        yield p["name"], p["version"], p["license"] or "see below", p["repository"] or f"https://crates.io/crates/{p['name']}", p["authors"], pathlib.Path(p["manifest_path"]).parent


def web_libraries():
    lock = json.loads((ROOT / "ui/package-lock.json").read_text(encoding="utf-8"))["packages"]
    for path, info in lock.items():
        if path and not info.get("dev"):
            name = path.split("node_modules/")[-1]
            yield name, info["version"], info["license"], f"https://www.npmjs.com/package/{name}", [], ROOT / "ui" / path


def texts(license, authors, folder, mpl):
    files = sorted(f for f in folder.iterdir() if f.is_file() and f.name.lower().startswith(NAMES))
    # Where there is a choice, MIT is used.
    mit = [f for f in files if "mit" in f.name.lower()]
    if mit and " AND " not in license:
        files = mit + [f for f in files if f.name.lower().startswith(("notice", "copyright"))]
    if files:
        return [f.read_text(encoding="utf-8", errors="replace") for f in files]
    by = "Copyright (c) " + (", ".join(authors) or "the authors")
    if "MIT" in license:
        return [f"MIT License\n\n{by}\n\n{MIT}"]
    if license == "BSD-3-Clause":
        return [f"BSD 3-Clause License\n\n{by}\n\n{BSD3}"]
    if license == "MPL-2.0":
        return [mpl]
    raise SystemExit(f"No license text for {folder.name} ({license})")


def notices():
    libraries = sorted({(n, v, l, u, tuple(a), f) for n, v, l, u, a, f in [*rust_libraries(), *web_libraries()]}, key=lambda x: (x[0].lower(), x[1]))
    mpl = next(t for n, v, l, u, a, f in libraries if l == "MPL-2.0" for x in f.iterdir() if x.name.lower().startswith("license") for t in [x.read_text(encoding="utf-8")] if "Mozilla Public License" in t)
    libraries.append(("Rust standard library", "", "MIT OR Apache-2.0", "https://github.com/rust-lang/rust", ("The Rust Project Contributors",), None))
    groups = {}
    for name, version, license, url, authors, folder in libraries:
        parts = texts(license, authors, folder, mpl) if folder else [f"MIT License\n\nCopyright (c) {authors[0]}\n\n{MIT}"]
        for text in parts:
            text = "\n".join(line.rstrip() for line in text.replace("\r\n", "\n").replace("\f", "").strip().split("\n"))
            groups.setdefault(" ".join(text.split()), (text, []))[1].append(f"{name} {version} ({license})".replace("  ", " ") + f"\n    {url}")
    out = ["Sheetlog includes these libraries. Thank you to everyone who made them.",
           "Each license below applies to the libraries listed above it. The source code of each is at its address."]
    for text, names in groups.values():
        out.append("=" * 80 + "\n" + "\n".join(names) + "\n" + "-" * 80 + "\n\n" + text)
    return "\n\n".join(out) + "\n", len(libraries)


if __name__ == "__main__":
    text, count = notices()
    if "--check" in sys.argv:
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != text:
            raise SystemExit("THIRD-PARTY-NOTICES.txt is out of date. Run: python3 scripts/notices.py")
        print(f"Up to date: {count} libraries")
    else:
        OUT.write_text(text, encoding="utf-8", newline="\n")
        print(f"Wrote {count} libraries, {len(text) // 1024} KB")
