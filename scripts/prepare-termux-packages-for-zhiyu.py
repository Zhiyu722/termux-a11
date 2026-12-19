#!/usr/bin/env python3
"""Rewrite Termux package source paths for the renamed Zhiyu app build.

The package build system normally derives these paths from the official
application id. A forked app must also update literal paths in package build
scripts and patches before compiling, otherwise newly built packages can
still install files below /data/data/com.termux.
"""

from pathlib import Path


OLD_PATH = b"/data/data/com.termux"
NEW_PATH = b"/data/data/com.zhiyu.termux"
ROOTS = (Path("packages"), Path("scripts"))


def rewrite_tree() -> tuple[int, int]:
    changed_files = 0
    changed_occurrences = 0
    for root in ROOTS:
        if not root.is_dir():
            raise SystemExit(f"missing termux-packages directory: {root}")
        for path in root.rglob("*"):
            if not path.is_file() or path.is_symlink():
                continue
            data = path.read_bytes()
            try:
                data.decode("utf-8")
            except UnicodeDecodeError:
                continue
            occurrences = data.count(OLD_PATH)
            if not occurrences:
                continue
            path.write_bytes(data.replace(OLD_PATH, NEW_PATH))
            changed_files += 1
            changed_occurrences += occurrences
    return changed_files, changed_occurrences


def main() -> None:
    changed_files, changed_occurrences = rewrite_tree()
    stale = []
    for root in ROOTS:
        for path in root.rglob("*"):
            if not path.is_file() or path.is_symlink():
                continue
            data = path.read_bytes()
            if OLD_PATH in data:
                stale.append(str(path))
    if stale:
        raise SystemExit("stale private paths remain in: " + ", ".join(stale[:20]))
    print(
        f"Rewrote {changed_occurrences} private path(s) in "
        f"{changed_files} termux-packages source file(s)"
    )


if __name__ == "__main__":
    main()
