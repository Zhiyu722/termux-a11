#!/usr/bin/env python3
"""Run real APT -> Rust -> real dpkg using an isolated database and local debs."""
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile

wrapper = Path('rust/zhiyu-dpkg/target/debug/zhiyu-dpkg').resolve()
with tempfile.TemporaryDirectory(prefix='zhiyu-apt-upgrade-') as temporary:
    root = Path(temporary)
    private = root / 'com.zhiyu.termux'
    prefix = private / 'files/usr'
    runtime = prefix / 'libexec/zhiyu-private-runtime'
    tools = prefix / 'libexec/zhiyu-private-tools'
    helpers = prefix / 'libexec/zhiyu-dpkg-helpers'
    for path in (runtime / 'bin', runtime / 'lib', tools, helpers, prefix / 'bin', prefix / 'lib'):
        path.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(wrapper, prefix / 'libexec/zhiyu-dpkg')
    (prefix / 'libexec/zhiyu-dpkg').chmod(0o700)
    shutil.copyfile(wrapper, prefix / 'bin/apt-get')
    (prefix / 'bin/apt-get').chmod(0o700)
    shutil.copyfile(shutil.which('apt-get'), runtime / 'bin/apt-get')
    (runtime / 'bin/apt-get').chmod(0o700)
    (runtime / 'lib/libapt-pkg.so').write_text('protected private APT library')
    (runtime / 'manifest').write_text('bin/apt-get\nlib/libapt-pkg.so\n')
    for name in ('dpkg-deb', 'dpkg-split'):
        shutil.copyfile(shutil.which(name), tools / name)
        (tools / name).chmod(0o700)
        (helpers / name).symlink_to(tools / name)
    admin = prefix / 'var/lib/dpkg'
    (admin / 'updates').mkdir(parents=True)
    (admin / 'status').touch()
    native = tools / 'dpkg'
    native.write_text('#!/bin/sh\nexec ' + shlex.quote(shutil.which('dpkg')) +
        ' --force-not-root --force-bad-path --log=' + shlex.quote(str(root / 'dpkg.log')) +
        ' --admindir=' + shlex.quote(str(admin)) + ' "$@"\n')
    native.chmod(0o700)
    etc = root / 'etc'
    (etc / 'apt.conf.d').mkdir(parents=True)
    (etc / 'sources.list.d').mkdir()
    (etc / 'preferences.d').mkdir()
    (etc / 'sources.list').touch()
    for relative in ('state/lists/partial', 'cache/archives/partial', 'log'):
        (root / relative).mkdir(parents=True)
    config = root / 'apt.conf'
    config.write_text(f'''Dir::Etc "{etc}";
Dir::State "{root}/state";
Dir::State::status "{admin}/status";
Dir::Cache "{root}/cache";
Dir::Log "{root}/log";
Dir::Bin::dpkg "/this/legacy/setting/must/be/overridden";
APT::Sandbox::User "root";
APT::Get::List-Cleanup "false";
''')
    env = dict(os.environ, TERMUX_PREFIX=str(prefix), TERMUX_PRIVATE_ROOT=str(private),
        TMPDIR=str(root), APT_CONFIG=str(config))
    # Corrupt live tools to reproduce an older app upgraded from official APT.
    (prefix / 'lib/libapt-pkg.so').write_text('broken official library')
    for version in ('1', '2'):
        stage = root / ('stage-' + version)
        control = stage / 'DEBIAN'
        control.mkdir(parents=True)
        (control / 'control').write_text(f'''Package: zhiyu-apt-regression
Version: {version}
Architecture: all
Maintainer: Test <test@example.invalid>
Description: APT entry and self upgrade regression
''')
        payload = stage / 'data/data/com.termux/files/usr'
        (payload / 'bin').mkdir(parents=True)
        (payload / 'lib').mkdir()
        (payload / 'bin/apt-get').write_text('broken official apt')
        (payload / 'lib/libapt-pkg.so').write_text('broken official library')
        (payload / 'bin/zhiyu-test-data').write_text('/data/data/com.termux/files/usr\n')
        (control / 'postinst').write_text('#!/bin/sh\nset -eu\n' +
            shlex.quote(str(prefix / 'bin/apt-get')) + ' --version >/dev/null\n' +
            'cmp ' + shlex.quote(str(prefix / 'lib/libapt-pkg.so')) + ' ' +
            shlex.quote(str(runtime / 'lib/libapt-pkg.so')) + '\n')
        (control / 'postinst').chmod(0o755)
        archive = root / ('regression-' + version + '.deb')
        subprocess.run(['dpkg-deb', '--build', str(stage), str(archive)], check=True)
        subprocess.run([str(prefix / 'bin/apt-get'), '-y', 'install', str(archive)],
            env=env, check=True)
        assert (prefix / 'bin/apt-get').read_bytes() == wrapper.read_bytes()
        assert (prefix / 'lib/libapt-pkg.so').read_text() == 'protected private APT library'
        assert (prefix / 'bin/zhiyu-test-data').read_text() == str(prefix) + '\n'
    assert not list(root.glob('zhiyu-dpkg-*'))
    print('PASS: real APT fresh install and upgrade, legacy config override, protected APT during postinst')
