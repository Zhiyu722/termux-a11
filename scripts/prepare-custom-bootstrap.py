#!/usr/bin/env python3
"""Repair legacy script prefixes and apply the Zhiyu welcome text."""
import hashlib
from pathlib import Path
import zipfile

root = Path(__file__).resolve().parent
archive = root.parent / 'custom-bootstrap/bootstrap-aarch64.zip'
temporary = archive.with_suffix('.tmp')
replacements = (
    (b'/data/data/com.termux', b'/data/data/com.zhiyu.termux'),
    (b'com.termux.app.reload_style', b'com.zhiyu.termux.app.reload_style'),
    (b'com.termux.service_wake_lock', b'com.zhiyu.termux.service_wake_lock'),
    (b'com.termux.service_wake_unlock', b'com.zhiyu.termux.service_wake_unlock'),
    (b'com.termux/com.termux.app.TermuxOpenReceiver',
     b'com.zhiyu.termux/com.termux.app.TermuxOpenReceiver'),
    (b'com.termux/com.termux.app.TermuxService',
     b'com.zhiyu.termux/com.termux.app.TermuxService'),
    (b'"com.termux"', b'"com.zhiyu.termux"'),
    (b'(com.termux;', b'(com.zhiyu.termux;'),
)
old_data_dir = b'/data/data/com.termux'
new_data_dir = b'/data/data/com.zhiyu.termux'
stale_runtime_literals = (
    b'"com.termux.app.reload_style"',
    b'"com.termux.service_wake_lock"',
    b'"com.termux.service_wake_unlock"',
    b'"com.termux/com.termux.app.TermuxOpenReceiver"',
    b'"com.termux/com.termux.app.TermuxService"',
    b'"com.termux"',
    b'(com.termux;',
)
patched = []
try:
    with zipfile.ZipFile(archive) as source, zipfile.ZipFile(temporary, 'w') as target:
        for entry in source.infolist():
            data = source.read(entry)
            # Never rewrite ELF files or other binary payloads.
            if b'\0' not in data:
                try:
                    data.decode('utf-8')
                except UnicodeDecodeError:
                    pass
                else:
                    original = data
                    for old, new in replacements:
                        data = data.replace(old, new)
                    if data != original:
                        patched.append(entry.filename)
            if entry.filename == 'etc/motd':
                data = (root.parent / 'app/src/main/assets/zhiyu-motd.txt').read_bytes()
            if entry.filename == 'etc/motd.sh':
                data = b'#!/data/data/com.zhiyu.termux/files/usr/bin/sh\ncat /data/data/com.zhiyu.termux/files/usr/etc/motd\n'
            target.writestr(entry, data)
    with zipfile.ZipFile(temporary) as check:
        stale_paths = [entry.filename for entry in check.infolist()
                       if old_data_dir in check.read(entry)]
        assert not stale_paths, f'bootstrap still references the original app data directory: {stale_paths}'
        stale_runtime = [entry.filename for entry in check.infolist()
                         if any(literal in check.read(entry) for literal in stale_runtime_literals)]
        assert not stale_runtime, f'bootstrap still references the original application ID: {stale_runtime}'
        login = check.read('bin/login')
        assert new_data_dir + b'/files/usr/bin/bash' in login, 'login must select the private Bash'
        assert b'Coolapk@Zhiyu722' in check.read('etc/motd')
    temporary.replace(archive)
finally:
    temporary.unlink(missing_ok=True)
(archive.parent / 'SHA256SUMS').write_text(
    hashlib.sha256(archive.read_bytes()).hexdigest() + '  ' + archive.name + '\n'
)
print('Updated bootstrap scripts:', ', '.join(patched) or '(already updated)')

# Stage source-built private-prefix tools separately from package-owned bin/.
# Official dpkg upgrades must never replace the executable used by apt.
tools = ('dpkg', 'dpkg-deb', 'dpkg-query', 'dpkg-divert', 'dpkg-trigger',
         'dpkg-split', 'update-alternatives', 'start-stop-daemon')
assets = root.parent / 'app/src/main/assets/zhiyu-private-tools'
assets.mkdir(exist_ok=True)
with zipfile.ZipFile(archive) as source:
    for name in tools:
        data = source.read('bin/' + name)
        if not data.startswith(b'\x7fELF') or old_data_dir in data:
            raise SystemExit(f'{name} is not a private-prefix ELF build')
        (assets / name).write_bytes(data)

# APT itself must remain a private-prefix build too. An upstream apt upgrade
# can otherwise restore compiled-in config paths and bypass zhiyu-dpkg.
runtime_assets = root.parent / 'app/src/main/assets/zhiyu-private-runtime'
runtime_assets.mkdir(exist_ok=True)
with zipfile.ZipFile(archive) as source:
    names = set(source.namelist())
    paths = {n for n in names if not n.endswith('/') and (
        n.startswith('bin/apt') or n.startswith('lib/apt/') or
        n in ('lib/libapt-pkg.so', 'lib/libapt-private.so'))}
    aliases = {}
    for line in source.read('SYMLINKS.txt').decode().splitlines():
        target, path = line.split('←', 1)
        path = path.removeprefix('./')
        if path.startswith('lib/apt/'):
            aliases[path] = str(Path(path).parent / target)
            paths.add(path)
    for path in sorted(paths):
        data = source.read(aliases.get(path, path))
        if old_data_dir in data:
            raise SystemExit(f'{path} is not a private-prefix APT build')
        destination = runtime_assets / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(data)
    (runtime_assets / 'manifest').write_text(''.join(p + '\n' for p in sorted(paths)))
print(f'Staged {len(paths)} protected APT runtime files')
