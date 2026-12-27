"""Writes the licences of everything that is built into our programs into one file.
usage: python setup/licences.py out.txt
Fails when a part has a licence that does not go with ours."""
import json, pathlib, re, subprocess, sys

OURS = {"window", "catcher", "admin"}
# Any one of these is enough. Parts with several licences say "A OR B".
FINE = {"MIT", "MIT-0", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "0BSD", "CC0-1.0", "Unlicense", "Unicode-3.0", "BSL-1.0", "MPL-2.0", "NCSA", "bzip2-1.0.6"}
NAMES = re.compile(r"^(licen[sc]e|copying|notice|copyright)", re.I)


def is_fine(text):
    text = text.replace("/", " OR ").replace("Apache-2.0 WITH LLVM-exception", "Apache-2.0")
    words = re.findall(r"[()]|[^\s()]+", text)
    known = " ".join(w if w in "()" else {"OR": "or", "AND": "and"}.get(w, str(w in FINE)) for w in words)
    return bool(words) and eval(known, {"__builtins__": {}})


told = subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc"], check=True, capture_output=True)
all_of_it = json.loads(told.stdout)
packages = {p["id"]: p for p in all_of_it["packages"]}
needs = {n["id"]: [d["pkg"] for d in n["deps"] if any(k["kind"] is None for k in d["dep_kinds"])] for n in all_of_it["resolve"]["nodes"]}
open_ones = [i for i, p in packages.items() if p["source"] is None and p["name"] in OURS]
seen = set(open_ones)
while open_ones:
    for one in needs[open_ones.pop()]:
        if one not in seen:
            seen.add(one)
            open_ones.append(one)

texts, bad, empty = {}, [], []
for p in sorted((packages[i] for i in seen), key=lambda p: (p["name"], p["version"])):
    folder = pathlib.Path(p["manifest_path"]).parent
    if p["source"] is None and "vendor" not in folder.parts:
        continue
    name = f"{p['name']} {p['version']}"
    if not is_fine(p["license"] or ""):
        bad.append(f"{name}: {p['license'] or p['license_file']}")
    files = [f for f in sorted(folder.iterdir()) if f.is_file() and NAMES.match(f.name)]
    if not files:
        empty.append(name)
        by = ", ".join(p["authors"]) or p["repository"] or "its authors"
        texts.setdefault(f"Licence: {p['license']}. By {by}. It comes without a text of its own.", []).append(name)
    for f in files:
        text = "\n".join(line.rstrip() for line in f.read_text("utf-8", "replace").strip().splitlines())
        texts.setdefault(text, []).append(name)
winget = pathlib.Path("crates/winget/describes/LICENSE").read_text("utf-8").strip()
texts.setdefault(winget, []).append("Microsoft.Management.Deployment.winmd")

line = "=" * 78
parts = [f"{line}\n{', '.join(sorted(set(names)))}\n{line}\n\n{text}\n" for text, names in sorted(texts.items(), key=lambda t: t[1][0].lower())]
pathlib.Path(sys.argv[1]).write_text("OCD is made with the following parts, and thanks everybody who wrote them.\n\n" + "\n".join(parts), "utf-8")
print(f"{len(seen)} parts, {len(texts)} texts, {len(empty)} without a text: {', '.join(empty)}")
if bad:
    sys.exit("These need a look:\n" + "\n".join(bad))
