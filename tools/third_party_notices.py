#!/usr/bin/env python3
"""Writes the licence texts of everything compiled into the viewer.

    python tools/third_party_notices.py --target <Rust target> --output <folder>

Lists the crates of Cargo.lock that the target links, without those that only
build and those of the project itself, and the licence and notice files each one
ships. A crate from a git repository (Rune's) also gets the repository's files
and those of its fonts. The icons' licence and the Rust standard library's own
file are added. Stops when a crate has no licence text, or a licence that is not
in ALLOWED.
"""

import argparse
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ALLOWED = {"0BSD", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "MIT", "OFL-1.1", "Unicode-3.0", "Unlicense",
           "Zlib"}
# The project's own crates, under the viewer's licence. What they use is listed.
OWN = {"hydra-viewport-ipc-rune"}
LICENSE_NAME = re.compile(r"(licen[sc]e|copying|copyright|notice|third.party|unlicense)", re.IGNORECASE)
RULE = "=" * 80
# The icons are paths in src/ui/icons.rs.
ICONS = "Tabler Icons 3.61.0"
ICONS_LICENSE = ROOT / "assets/tabler-icons/LICENSE"


def output_of(*command):
    return subprocess.run(command, check=True, capture_output=True, text=True, encoding="utf-8", cwd=ROOT).stdout


def linked_crates(target):
    """The packages in the target's normal dependency graph, without the viewer and OWN."""
    data = json.loads(output_of("cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target))
    packages = {p["id"]: p for p in data["packages"]}
    nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    root = data["resolve"]["root"]
    seen, pending = {root}, [root]
    while pending:
        for dependency in nodes[pending.pop()]["deps"]:
            if dependency["pkg"] not in seen and any(k["kind"] is None for k in dependency["dep_kinds"]):
                seen.add(dependency["pkg"])
                pending.append(dependency["pkg"])
    others = (packages[i] for i in seen if i != root and packages[i]["name"] not in OWN)
    return sorted(others, key=lambda p: (p["name"], p["version"]))


def permitted(expression):
    """Whether an SPDX expression can be met with ALLOWED licences only."""
    # Old crates write OR as a slash.
    tokens = re.findall(r"[()]|[^\s()]+", expression.replace("/", " OR "))

    def terms(operator, term):
        met = [term()]
        while tokens[:1] == [operator]:
            tokens.pop(0)
            met.append(term())
        return met

    def either():
        return any(terms("OR", lambda: all(terms("AND", single))))

    def single():
        token = tokens.pop(0) if tokens else ""
        if token != "(":
            return token in ALLOWED
        met = either()
        closed = bool(tokens) and tokens.pop(0) == ")"
        return closed and met

    return either() and not tokens


def license_files(folder):
    return sorted((p for p in folder.iterdir() if p.is_file() and LICENSE_NAME.match(p.name)), key=lambda p: p.name)


def repository_root(folder):
    return next((p for p in folder.parents if (p / "Cargo.lock").is_file()), None)


def read(path):
    return path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--target", required=True, help="for example x86_64-pc-windows-msvc")
    parser.add_argument("--output", type=Path, required=True, help="folder for the files")
    args = parser.parse_args()
    crates, texts, errors = [], {}, []

    def add(name, path):
        texts.setdefault(read(path), []).append(f"{name}: {path.name}")

    for crate in linked_crates(args.target):
        name, expression = f"{crate['name']} {crate['version']}", crate["license"] or ""
        registry = (crate["source"] or "").startswith("registry+")
        address = crate["repository"] or ("" if registry else re.sub(r"^git\+|[?#].*", "", crate["source"] or ""))
        crates.append(f"{name} ({expression}) {address}".rstrip())
        if not permitted(expression):
            errors.append(f"{name}: licence '{expression}' is not in ALLOWED")
        folder = Path(crate["manifest_path"]).parent
        files = license_files(folder)
        if not registry:
            repository = repository_root(folder)
            files += license_files(repository) if repository else []
            # Bundled fonts carry their licences beside them.
            files += sorted((folder / "assets").glob("*LICENSE*"))
        if not files:
            errors.append(f"{name}: no licence file")
        for path in files:
            add(name, path)
    rust = Path(output_of("rustc", "--print", "sysroot").strip()) / "share/doc/rust"
    crates.append(output_of("rustc", "--version").strip().split(" (")[0] + ", the standard library (MIT OR Apache-2.0)")
    standard = [p for p in (rust / "COPYRIGHT-library.html", rust / "COPYRIGHT") if p.is_file()][:1]
    if not standard:
        errors.append(f"the Rust standard library: no licence file in {rust.name}")
    crates.append(f"{ICONS} (MIT) https://github.com/tabler/tabler-icons")
    add(ICONS, ICONS_LICENSE)
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    parts = ["Third-party software compiled into PrismRT Viewer", "\n".join(f"- {c}" for c in crates)]
    for text, users in texts.items():
        parts += [RULE + "\n" + "\n".join(dict.fromkeys(users)) + "\n" + RULE, text]
    args.output.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(standard[0], args.output / f"Rust-{standard[0].name}")
    (args.output / "third-party-notices.txt").write_text("\n\n".join(parts) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(crates)} components, {len(texts)} licence texts")
    return 0


if __name__ == "__main__":
    sys.exit(main())
