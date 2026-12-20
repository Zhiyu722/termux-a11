#!/usr/bin/env python3
"""Exercise the Rust wrapper against real dpkg archives in an isolated database."""
import os
import hashlib
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile

wrapper = Path(os.environ.get('ZHIYU_TEST_WRAPPER',
    'rust/zhiyu-dpkg/target/debug/zhiyu-dpkg')).resolve()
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
        shutil.copyfile(shutil.which(name), tools / name)
        (tools / name).chmod(0o700)
        (helpers / name).symlink_to(tools / name)
    (prefix / 'bin').mkdir()
    shutil.copyfile(wrapper, prefix / 'libexec/zhiyu-dpkg')
    admin = prefix / 'var/lib/dpkg'
    (admin / 'updates').mkdir(parents=True)
    (admin / 'status').touch()
    native = tools / 'dpkg'
    native.write_text('#!/bin/sh\nexec ' + ' '.join(map(shlex.quote, [shutil.which('python3'), str(Path('scripts/guard-test-dpkg.py').resolve()), dpkg, dpkg_deb])) +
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
        shutil.copyfile(shutil.which('true'), payload / 'proot')
        (payload / 'proot').chmod(0o755)
        (payload / 'config').write_text('/data/data/com.termux/files/usr/etc/dpkg\n')
        (payload / 'config-link').symlink_to('/data/data/com.termux/files/usr/bin/config')
        # Exercise tools while dpkg is still running, before the wrapper's
        # final restoration can hide a broken self-upgrade.
        (control / 'postinst').write_text('#!/bin/sh\nset -eu\ncmp ' +
            shlex.quote(str(prefix / 'bin/dpkg')) + ' ' +
            shlex.quote(str(prefix / 'libexec/zhiyu-dpkg')) + '\n' +
            shlex.quote(str(prefix / 'bin/dpkg-deb')) + ' --version >/dev/null\n')
        (control / 'postinst').chmod(0o755)
        (control / 'md5sums').write_text('0' * 32 + '  data/data/com.termux/files/usr/bin/config\n')
        archive = root / ('input-' + version + '.deb')
        subprocess.run([dpkg_deb, '--build', str(stage), str(archive)], check=True)
        extra_stage = root / ('extra-' + version)
        extra_control = extra_stage / 'DEBIAN'
        extra_control.mkdir(parents=True)
        (extra_control / 'control').write_text('Package: zhiyu-after-dpkg\nVersion: ' + version +
            '\nArchitecture: all\nMaintainer: Test <test@example.invalid>\nDescription: second archive\n')
        extra_payload = extra_stage / 'data/data/com.termux/files/usr/bin/after-dpkg'
        extra_payload.parent.mkdir(parents=True)
        extra_payload.write_text('second archive ' + version)
        extra_archive = root / ('extra-' + version + '.deb')
        subprocess.run([dpkg_deb, '--build', str(extra_stage), str(extra_archive)], check=True)
        subprocess.run([str(wrapper), '--install=' + str(archive), str(extra_archive)],
            env=environment, check=True)
        assert (prefix / 'bin/proot').read_bytes() == wrapper.read_bytes()
        assert (prefix / 'bin/.zhiyu-proot-native').read_bytes() == Path(shutil.which('true')).read_bytes()
        manifest = (admin / 'info/zhiyu-path-regression.list').read_text()
        assert str(prefix / 'bin/.zhiyu-proot-native') in manifest
        assert str(prefix / 'bin/.zhiyu-proot-wrapper-v1') in manifest
        assert (prefix / 'bin/after-dpkg').read_text() == 'second archive ' + version
        assert (prefix / 'bin/dpkg').read_bytes() == wrapper.read_bytes()
        assert (prefix / 'bin/config').read_text() == str(prefix / 'etc/dpkg') + '\n'
        assert os.readlink(prefix / 'bin/config-link') == str(prefix / 'bin/config')
        checksums = (admin / 'info/zhiyu-path-regression.md5sums').read_text()
        digest = hashlib.md5((prefix / 'bin/config').read_bytes()).hexdigest()
        assert digest + '  ' + str(prefix / 'bin/config').lstrip('/') in checksums
    subprocess.run([str(wrapper), '--configure', '-a'], env=environment, check=True)
    subprocess.run([str(prefix / 'bin/dpkg'), '--configure', '-a'], env=environment, check=True)
    # Reproduce APT's numbered symlinks, including nested directories and names
    # containing spaces. Both recursive spellings must pass translated inputs.
    recursive = root / 'apt-dpkg-install-regression'
    (recursive / 'nested directory').mkdir(parents=True)
    (recursive / '000-first.deb').symlink_to(archive)
    (recursive / 'nested directory/001 second.deb').symlink_to(extra_archive)
    (recursive / 'ignore.txt').write_text('not a package')
    for option in ('--recursive', '-R'):
        subprocess.run([str(wrapper), '--admindir', str(admin), '--unpack', option,
            str(recursive)], env=environment, check=True)
        subprocess.run([str(wrapper), '--configure', '-a'], env=environment, check=True)
        assert (prefix / 'bin/config').read_text() == str(prefix / 'etc/dpkg') + '\n'
        assert (prefix / 'bin/after-dpkg').read_text() == 'second archive 2'
    broken = root / 'broken.deb'
    broken.write_bytes(b'not a Debian archive')
    assert subprocess.run([str(wrapper), '--install', str(broken)], env=environment).returncode != 0
    recursive_broken = root / 'recursive-broken'
    recursive_broken.mkdir()
    (recursive_broken / '000-invalid.deb').write_bytes(b'not a Debian archive')
    assert subprocess.run([str(wrapper), '--unpack', '-R', str(recursive_broken)],
        env=environment).returncode != 0
    assert not list(root.glob('zhiyu-dpkg-*')), 'wrapper leaked transaction directories'
    print('PASS: fresh install, repeated upgrade, native tool restoration, paths and configure')
