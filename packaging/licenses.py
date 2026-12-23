#!/usr/bin/env python3
"""Collects the license texts of everything that ends up in the program.

Usage: licenses.py <output file> <target> [<target> ...]
"""

import html
import json
import re
import subprocess
import sys
from pathlib import Path

LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense|ofl|ufl)", re.I)
# Source files may carry such names as well.
TEXT_SUFFIXES = {"", ".md", ".txt", ".mit", ".apache", ".bsd", ".zlib"}
# Folders of a package that hold license texts besides its root.
SUBFOLDERS = ("fonts", "license", "licenses", "LICENSES")
RULE = "=" * 78


def run(*command):
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def linked_packages(target):
    """Returns the packages that are linked into the program for a target."""
    metadata = json.loads(
        run("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target)
    )
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    own = set(metadata["workspace_members"])
    seen, waiting = set(), list(own)
    while waiting:
        package = waiting.pop()
        if package in seen:
            continue
        seen.add(package)
        for dependency in nodes[package]["deps"]:
            # Neither tests nor build scripts are part of the program.
            if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
                waiting.append(dependency["pkg"])
    return [packages[package] for package in seen - own]


def license_texts(package):
    root = Path(package["manifest_path"]).parent
    folders = [root] + [root / name for name in SUBFOLDERS]
    files = {
        path.resolve()
        for folder in folders
        if folder.is_dir()
        for path in folder.iterdir()
        if path.is_file()
        and LICENSE_FILE.match(path.name)
        and path.suffix.lower() in TEXT_SUFFIXES | {".license"}
    }
    declared = package.get("license_file")
    if declared:
        files.add((root / declared).resolve())
    texts = (path.read_text(encoding="utf-8", errors="replace") for path in sorted(files))
    return [text.strip() for text in texts if text.strip()]


def rust_texts():
    """The standard library is part of every Rust program."""
    folder = Path(run("rustc", "--print", "sysroot").strip()) / "share/doc/rust"
    page = (folder / "COPYRIGHT-library.html").read_text(encoding="utf-8")
    page = re.sub(r"(?s)<(style|script|head)\b.*?</\1>", "", page)
    text = html.unescape(re.sub(r"<[^>]+>", "", page))
    standard = [
        (folder / "licenses" / name).read_text(encoding="utf-8").strip()
        for name in ("MIT.txt", "Apache-2.0.txt")
    ]
    return re.sub(r"\n\s*\n+", "\n\n", text).strip(), standard


def main():
    output, targets = Path(sys.argv[1]), sys.argv[2:]
    packages = {}
    for target in targets:
        for package in linked_packages(target):
            packages[(package["name"], package["version"])] = package

    users_by_text, without_text = {}, []
    for (name, version), package in sorted(packages.items()):
        title = f"{name} {version} ({package['license'] or 'see text'}) {package['repository'] or ''}".strip()
        texts = license_texts(package)
        if not texts:
            if not re.search(r"MIT|Apache-2\.0", package["license"] or ""):
                sys.exit(f"The license text of {title} is missing")
            authors = ", ".join(re.sub(r"\s*<[^>]*>", "", author) for author in package["authors"])
            without_text.append(f"{title}\n  {authors or 'For the authors see the address'}")
        for text in texts:
            users_by_text.setdefault(text, []).append(title)
    rust, standard = rust_texts()
    for text in [rust] + standard:
        users_by_text.setdefault(text, []).append("Rust standard library https://www.rust-lang.org")

    parts = [
        "YaUMM\n\n" + Path("LICENSE").read_text(encoding="utf-8").strip(),
        "Libraries\n\nYaUMM contains the following libraries. Their source code is available at the "
        "addresses given here and at https://crates.io.",
    ]
    parts += ["\n".join(users) + "\n\n" + text for text, users in users_by_text.items()]
    if without_text:
        parts.append(
            "These libraries state their license, but do not ship a text of their own:\n\n"
            + "\n".join(without_text)
            + "\n\nDepending on what they state, one of these texts applies:\n\n"
            + "\n\n".join(standard)
        )
    output.write_text(f"\n\n{RULE}\n\n".join(parts) + "\n", encoding="utf-8")
    print(f"{len(packages)} libraries, {len(users_by_text)} texts, {len(without_text)} without a text of their own")


main()
