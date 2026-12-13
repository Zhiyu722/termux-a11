#!/usr/bin/env python3
"""Repair legacy script prefixes and apply the Zhiyu welcome text."""
import hashlib
from pathlib import Path
import zipfile

root = Path(__file__).resolve().parent
archive = root.parent / 'custom-bootstrap/bootstrap-aarch64.zip'
temporary = archive.with_suffix('.tmp')
old = b'/data/data/com.termux/files'
new = b'/data/data/com.zhiyu.termux/files'
patched = []
try:
    with zipfile.ZipFile(archive) as source, zipfile.ZipFile(temporary, 'w') as target:
        for entry in source.infolist():
            data = source.read(entry)
            # Never rewrite ELF files or other binary payloads.
            if old in data and b'\0' not in data:
                data.decode('utf-8')
                data = data.replace(old, new)
                patched.append(entry.filename)
            if entry.filename == 'etc/motd':
                data = (root.parent / 'app/src/main/assets/zhiyu-motd.txt').read_bytes()
            if entry.filename == 'etc/motd.sh':
                data = b'#!/data/data/com.zhiyu.termux/files/usr/bin/sh\ncat /data/data/com.zhiyu.termux/files/usr/etc/motd\n'
            target.writestr(entry, data)
    with zipfile.ZipFile(temporary) as check:
        login = check.read('bin/login')
        assert old not in login, 'login still references the original prefix'
        assert new + b'/usr/bin/bash' in login, 'login must select the private Bash'
        assert b'Coolapk@Zhiyu722' in check.read('etc/motd')
    temporary.replace(archive)
finally:
    temporary.unlink(missing_ok=True)
(archive.parent / 'SHA256SUMS').write_text(
    hashlib.sha256(archive.read_bytes()).hexdigest() + '  ' + archive.name + '\n'
)
print('Updated bootstrap scripts:', ', '.join(patched) or '(already updated)')
