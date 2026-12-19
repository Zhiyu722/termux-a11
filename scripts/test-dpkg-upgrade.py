#!/usr/bin/env python3
"""Exercise the Rust wrapper against real dpkg archives in an isolated database."""
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile

wrapper = Path('rust/zhiyu-dpkg/target/debug/zhiyu-dpkg').resolve()
dpkg = shutil.which('dpkg')
dpkg_deb = shutil.which('dpkg-deb')
assert dpkg and dpkg_deb
with tempfile.TemporaryDirectory(prefix='zhiyu-upgrade-') as temporary:
    root = Path(temporary)
    private = root / 'com.zhiyu.termux'
    prefix = private / 'files/usr'
    tools = prefix / 'libexec/zhiyu-private-tools'
    tools.mkdir(parents=True)
    helpers = prefix / 'libexec/zhiyu-dpkg-helpers'
    helpers.mkdir()
    for name in ('dpkg-deb', 'dpkg-split'):
        (helpers / name).symlink_to(shutil.which(name))
    (prefix / 'bin').mkdir()
    shutil.copyfile(wrapper, prefix / 'libexec/zhiyu-dpkg')
    admin = prefix / 'var/lib/dpkg'
    (admin / 'updates').mkdir(parents=True)
    (admin / 'status').touch()
    native = tools / 'dpkg'
    native.write_text('#!/bin/sh\nexec ' + shlex.quote(dpkg) +
        ' --force-not-root --force-bad-path --log=' + shlex.quote(str(root / 'dpkg.log')) +
        ' --admindir=' + shlex.quote(str(admin)) + ' "$@"\n')
    native.chmod(0o700)
    environment = dict(os.environ, TERMUX_PREFIX=str(prefix),
        TERMUX_PRIVATE_ROOT=str(private), ZHIYU_DPKG_DEB=dpkg_deb, TMPDIR=str(root))
    for version in ('1', '2'):
        stage = root / ('stage-' + version)
        control = stage / 'DEBIAN'
        control.mkdir(parents=True)
        (control / 'control').write_text('Package: zhiyu-path-regression\nVersion: ' + version +
            '\nArchitecture: all\nMaintainer: Test <test@example.invalid>\nDescription: prefix regression\n')
        payload = stage / 'data/data/com.termux/files/usr/bin'
        payload.mkdir(parents=True)
        # Simulate an upstream dpkg upgrade replacing the user-facing tool.
        for name in ('dpkg', 'dpkg-deb', 'dpkg-split'):
            (payload / name).write_text('broken official tool ' + version)
        (payload / 'config').write_text('/data/data/com.termux/files/usr/etc/dpkg\n')
        (payload / 'config-link').symlink_to('/data/data/com.termux/files/usr/bin/config')
        archive = root / ('input-' + version + '.deb')
        subprocess.run([dpkg_deb, '--build', str(stage), str(archive)], check=True)
        subprocess.run([str(wrapper), '--install=' + str(archive)], env=environment, check=True)
        assert (prefix / 'bin/dpkg').read_bytes() == wrapper.read_bytes()
        assert (prefix / 'bin/config').read_text() == str(prefix / 'etc/dpkg') + '\n'
        assert os.readlink(prefix / 'bin/config-link') == str(prefix / 'bin/config')
    subprocess.run([str(wrapper), '--configure', '-a'], env=environment, check=True)
    subprocess.run([str(prefix / 'bin/dpkg'), '--configure', '-a'], env=environment, check=True)
    assert not list(root.glob('zhiyu-dpkg-*')), 'wrapper leaked transaction directories'
    print('PASS: fresh install, repeated upgrade, native tool restoration, paths and configure')
