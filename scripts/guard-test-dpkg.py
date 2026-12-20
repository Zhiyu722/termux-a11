#!/usr/bin/env python3
"""Refuse untranslated Termux archives before regression tests invoke real dpkg."""
from pathlib import Path
import os
import subprocess
import sys

real_dpkg, dpkg_deb, *arguments = sys.argv[1:]
for argument in arguments:
    if argument.startswith('-'):
        continue
    path = Path(argument)
    archives = sorted(path.rglob('*.deb')) if path.is_dir() else [path]
    for archive in archives:
        if not archive.is_file() or archive.suffix != '.deb':
            continue
        listing = subprocess.check_output([dpkg_deb, '-c', str(archive)])
        if b'data/data/com.termux' in listing:
            sys.exit('TEST GUARD: untranslated official archive reached native dpkg: ' + str(archive))
os.execv(real_dpkg, [real_dpkg, *arguments])
