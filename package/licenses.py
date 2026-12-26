#!/usr/bin/env python3
"""Writes the licences of everything that is built into the programs to standard output."""
import json, pathlib, subprocess

metadata = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked"], check=True, capture_output=True).stdout)
users = {}  # the text of a licence, and who uses it
for font in ("inter", "geist-mono"):
    users[pathlib.Path(f"fonts/{font}-LICENSE.txt").read_text().strip()] = [f"the font {font}"]
bare = []
for p in sorted(metadata["packages"], key=lambda p: p["name"]):
    if p["source"] is None:
        continue
    folder = pathlib.Path(p["manifest_path"]).parent
    name = f"{p['name']} {p['version']}"
    files = [f for f in sorted(folder.rglob("*")) if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "OFL"))]
    for f in files:
        users.setdefault(f.read_text(errors="replace").strip(), []).append(name)
    if not files:
        bare.append(f"{name}: {p['license']}, {', '.join(p['authors']) or p['repository']}")
print("Cleansweep is built from the work of many people. These are the terms they share it under.\n")
for text, names in users.items():
    print("=" * 80 + f"\n{', '.join(dict.fromkeys(names))}\n\n{text}\n")
print("=" * 80 + "\nThese name their licence, but bring no text of it:\n\n" + "\n".join(bare))
