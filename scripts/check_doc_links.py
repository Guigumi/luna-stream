#!/usr/bin/env python3
"""Falha se houver link markdown inline quebrado fora de docs/archive/ (links absolutos e âncoras são ignorados)."""
import os
import re
import subprocess
import sys

ROOT = subprocess.run(
    ["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True
).stdout.strip()
LINK = re.compile(r"\[[^\]]*\]\(([^)\s]+)(?:\s+[^)]*)?\)")


def tracked_md():
    out = subprocess.run(
        ["git", "ls-files", "*.md"], cwd=ROOT, capture_output=True, text=True, check=True
    ).stdout
    return [line for line in out.splitlines() if not line.startswith("docs/archive/")]


def main():
    files = tracked_md()
    broken = []
    for md in files:
        path = os.path.join(ROOT, md)
        with open(path, encoding="utf-8", errors="ignore") as fh:
            text = fh.read()
        for target in LINK.findall(text):
            if re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*:", target) or target.startswith("/"):
                continue
            target = target.split("#", 1)[0]
            if not target:
                continue
            dest = os.path.normpath(os.path.join(os.path.dirname(path), target))
            if not os.path.exists(dest):
                broken.append(f"{md}: {target}")
    if broken:
        print("Links quebrados fora de docs/archive/:")
        for line in broken:
            print(f"  {line}")
        sys.exit(1)
    print(f"OK: {len(files)} arquivos .md verificados, nenhum link quebrado fora de docs/archive/")


if __name__ == "__main__":
    main()
