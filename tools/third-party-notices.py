#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.md and the folder licenses/ from the dependencies of the workspace.

    tools/third-party-notices.py            write both
    tools/third-party-notices.py --check    change nothing; fail if they are out of date

The list holds every crate that becomes part of the program (normal and build dependencies of
the crates of the workspace, on the platforms in TARGETS), with name, version, licence, source and the
place where the workspace uses it. The licence texts are copied from the packages themselves,
so that they ship with the program. Crates that only the tests use are listed separately.

A few packages are published without their licence text. For these the text is kept by hand
under tools/licence-extra/<name of the package or of its repository>/, taken from that
repository, and the script copies it like the others. A package without any text is reported
and fails the run.

Needs only Python 3 and cargo. The packages must have been fetched before (cargo fetch).
"""

import hashlib
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
NOTICES = ROOT / "THIRD-PARTY-NOTICES.md"
LICENSES = ROOT / "licenses"
EXTRA = ROOT / "tools" / "licence-extra"
# Where a package leaves the choice between licences that do not all fit, the one that KeeMesh
# uses: Slint is part of a desktop and mobile application and is named in its "About" dialog.
CHOSEN = {
    "GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0":
        "LicenseRef-Slint-Royalty-free-2.0",
}
# File names of a package that carry a licence text or a notice that has to be passed on.
TEXT_PREFIXES = ("license", "licence", "copying", "notice", "unlicense", "copyright")

# The platforms KeeMesh is built for. What only another platform needs is never shipped.
TARGETS = (
    "x86_64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "aarch64-linux-android",
    "x86_64-linux-android",
)

INTRO = """# Third-party components

KeeMesh contains the components listed below. Each keeps its own licence;
the full texts are in the folder `licenses/` and ship with the program.

This file is written by `tools/third-party-notices.py`. Do not edit it by
hand: change the dependencies and run the script again.
"""


def metadata():
    """Returns the dependency graph of the workspace as cargo reports it."""
    platforms = [argument for target in TARGETS for argument in ("--filter-platform", target)]
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--offline", *platforms],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    return json.loads(out)


def really_shipped():
    """The packages of the program as pairs of name and version.

    The dependency graph of `cargo metadata` also contains what is only there because the tests
    switch on further features of a package. `cargo tree` leaves that out. It is asked once for
    each platform: asked for all of them together, it would combine the features that one
    platform switches on with the dependencies that only another one has, which no build does.
    """
    shipped = set()
    for target in TARGETS:
        out = subprocess.run(
            ["cargo", "tree", "--workspace", "--locked", "--offline", "--edges", "normal,build",
             "--prefix", "none", "--no-dedupe", "--format", "{p}", "--target", target],
            cwd=ROOT, check=True, capture_output=True, text=True,
        ).stdout
        lines = (line.split() for line in out.splitlines() if line.strip())
        shipped |= {(words[0], words[1].removeprefix("v")) for words in lines}
    return shipped


def reachable(start, edges):
    """All package ids reachable from `start` over `edges` (id -> list of ids)."""
    seen, todo = set(), list(start)
    while todo:
        current = todo.pop()
        if current in seen:
            continue
        seen.add(current)
        todo.extend(edges.get(current, ()))
    return seen


def licence_files(package):
    """The licence and notice files of a package, sorted by name.

    They come from the top folder of the package; if it has none, from its folder LICENSES, where
    each file has the name of its licence; if it has none either, from the folder kept by hand.
    """
    package_folder = pathlib.Path(package["manifest_path"]).parent
    repository = (package.get("repository") or "").rstrip("/").removesuffix(".git")
    expression = package.get("license") or ""
    used = CHOSEN.get(expression, expression).replace("(", " ").replace(")", " ").split()
    places = [
        (package_folder, lambda f: f.name.lower().startswith(TEXT_PREFIXES)),
        (package_folder / "LICENSES", lambda f: f.stem in used),
        (EXTRA / package["name"], lambda f: True),
    ]
    if repository:
        places.append((EXTRA / repository.rsplit("/", 1)[-1], lambda f: True))
    for folder, is_text in places:
        if not folder.is_dir():
            continue
        found = sorted(
            (f for f in folder.iterdir() if f.is_file() and is_text(f)),
            key=lambda f: f.name.lower(),
        )
        if found:
            return found
    return []


def collect():
    """Builds the content of the notices file and of the licence folder.

    Returns (text of the notices file, {relative path: bytes}, list of problems).
    """
    meta = metadata()
    packages = {p["id"]: p for p in meta["packages"]}
    members = set(meta["workspace_members"])
    shipped_edges, all_edges = {}, {}
    for node in meta["resolve"]["nodes"]:
        ship, every = [], []
        for dep in node["deps"]:
            every.append(dep["pkg"])
            if any(kind["kind"] in (None, "build") for kind in dep["dep_kinds"]):
                ship.append(dep["pkg"])
        shipped_edges[node["id"]], all_edges[node["id"]] = ship, every

    in_program = really_shipped()
    shipped = {
        pid for pid in reachable(members, shipped_edges) - members
        if (packages[pid]["name"], packages[pid]["version"]) in in_program
    }
    tests_only = reachable(members, all_edges) - members - shipped

    def used_by(pid):
        """Says which crates of the workspace use the package, and whether directly."""
        direct = sorted(packages[m]["name"] for m in members if pid in shipped_edges.get(m, ()))
        if direct:
            return "directly by " + ", ".join(f"`{name}`" for name in direct)
        through = sorted(
            packages[m]["name"] for m in members if pid in reachable([m], shipped_edges)
        )
        return "indirectly by " + ", ".join(f"`{name}`" for name in through)

    files, problems, stored = {}, [], {}
    rows = []
    for pid in sorted(shipped, key=lambda i: (packages[i]["name"], packages[i]["version"])):
        package = packages[pid]
        name, version = package["name"], package["version"]
        licence = package.get("license") or "see the licence text"
        if not package.get("license"):
            problems.append(f"{name} {version}: no licence expression in the package")
        if licence in CHOSEN:
            licence = f"{CHOSEN[licence]} (chosen from: {licence})"
        source = package.get("repository") or f"https://crates.io/crates/{name}/{version}"
        texts = []
        for file in licence_files(package):
            data = file.read_bytes()
            digest = hashlib.sha256(b"\n".join(line.rstrip() for line in data.splitlines())).digest()
            path = stored.get(digest)
            if path is None:
                path = f"licenses/{name}-{version}/{file.name}"
                stored[digest] = path
                files[path] = data
            texts.append(f"`{path}`")
        if not texts:
            problems.append(f"{name} {version}: the package carries no licence text")
            texts.append("**missing**")
        rows.append(
            f"| {name} | {version} | {licence} | {source} | {used_by(pid)} | {'<br>'.join(texts)} |"
        )

    text = [INTRO, "## Part of the program", ""]
    if rows:
        text += [
            "| Name | Version | Licence | Source | Used | Licence text |",
            "|---|---|---|---|---|---|",
            *rows,
        ]
    else:
        text.append("None so far.")
    text += ["", "## Used by the tests only, not part of the program", ""]
    if tests_only:
        text += ["| Name | Version | Licence | Source |", "|---|---|---|---|"]
        for pid in sorted(tests_only, key=lambda i: (packages[i]["name"], packages[i]["version"])):
            package = packages[pid]
            name, version = package["name"], package["version"]
            source = package.get("repository") or f"https://crates.io/crates/{name}/{version}"
            text.append(f"| {name} | {version} | {package.get('license') or 'unknown'} | {source} |")
            if not package.get("license"):
                problems.append(f"{name} {version} (tests only): no licence expression")
    else:
        text.append("None so far.")
    return "\n".join(text) + "\n", files, problems


def current_files():
    """The licence folder as it is on disk: {relative path: bytes}."""
    if not LICENSES.is_dir():
        return {}
    return {
        str(f.relative_to(ROOT)).replace("\\", "/"): f.read_bytes()
        for f in LICENSES.rglob("*") if f.is_file()
    }


def main():
    check = sys.argv[1:] == ["--check"]
    if sys.argv[1:] and not check:
        sys.exit(__doc__)
    text, files, problems = collect()
    for problem in problems:
        print("problem:", problem, file=sys.stderr)

    if check:
        stale = not NOTICES.is_file() or NOTICES.read_text(encoding="utf-8") != text
        stale = stale or current_files() != files
        if stale:
            sys.exit("THIRD-PARTY-NOTICES.md or licenses/ is out of date: run the script again")
        sys.exit(1 if problems else 0)

    for path in current_files():
        if path not in files:
            (ROOT / path).unlink()
    for path, data in files.items():
        target = ROOT / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
    if LICENSES.is_dir():
        for folder in sorted((f for f in LICENSES.rglob("*") if f.is_dir()), reverse=True):
            if not any(folder.iterdir()):
                folder.rmdir()
    NOTICES.write_text(text, encoding="utf-8")
    print(f"{len(files)} licence texts, notices written")
    sys.exit(1 if problems else 0)


if __name__ == "__main__":
    main()
