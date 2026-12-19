#!/usr/bin/env python3
"""Check every file in the supplied build JARs for dev-build references."""

import re
import sys
import zipfile
from pathlib import Path

FORBIDDEN = re.compile(rb"dev-offline")


def check(path: Path) -> bool:
    hits = set()
    try:
        with zipfile.ZipFile(path) as archive:
            for entry in archive.infolist():
                if not entry.is_dir():
                    hits.update(FORBIDDEN.findall(archive.read(entry)))
    except (OSError, RuntimeError, NotImplementedError, zipfile.BadZipFile) as exc:
        print(f"{path}: cannot scan JAR: {exc}", file=sys.stderr)
        return False

    if hits:
        names = b" ".join(sorted(hits)).decode("ascii")
        print(f"{path.name} names the dev build: {names}", file=sys.stderr)
    return not hits


def main() -> int:
    if len(sys.argv) < 2:
        print("usage: check-pad-jars.py JAR [JAR ...]", file=sys.stderr)
        return 2
    return 0 if all(check(Path(arg)) for arg in sys.argv[1:]) else 1


if __name__ == "__main__":
    sys.exit(main())
