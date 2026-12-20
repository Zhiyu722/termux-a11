#!/usr/bin/env python3
"""Reproduce missing terminfo, then exercise real clear with Rust shell exports.

The unique terminal entry prevents the CI host's system database from masking
an incorrect private-prefix lookup. All files stay in a temporary directory.
"""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

wrapper = Path(os.environ.get('ZHIYU_TEST_WRAPPER', 'rust/zhiyu-dpkg/target/debug/zhiyu-dpkg')).resolve()
clear = shutil.which('clear')
assert clear and shutil.which('tic'), 'Install ncurses-bin for the real terminal database regression'
with tempfile.TemporaryDirectory(prefix='zhiyu-terminfo-') as temporary:
    root = Path(temporary)
    prefix = root / 'com.zhiyu.termux/files/usr'
    database = prefix / 'share/terminfo'
    database.mkdir(parents=True)
    source = root / 'terminal.src'
    source.write_text('zhiyu-prefix-regression|isolated Zhiyu test terminal,\n am, cols#80, lines#24, clear=\\E[H\\E[2J,\n')
    subprocess.run(['tic', '-x', '-o', str(database), str(source)], check=True)
    clean = {k: v for k, v in os.environ.items() if k not in ('TERMINFO', 'TERMINFO_DIRS')}
    clean.update(PREFIX=str(prefix), TERMUX_PREFIX=str(prefix), TERM='zhiyu-prefix-regression', HOME=str(root / 'home'))
    stale = dict(clean, TERMINFO='/data/data/com.termux/files/usr/share/terminfo',
                 TERMINFO_DIRS='/data/data/com.termux/files/usr/share/terminfo')
    baseline = subprocess.run([clear], env=stale, capture_output=True)
    assert baseline.returncode != 0, 'Missing-database baseline did not reproduce'
    custom = root / 'custom database'
    shutil.copytree(database, custom)
    cases = [clean, stale, dict(clean, TERMINFO=str(custom), TERMINFO_DIRS=str(custom)),
             dict(clean, TERMINFO=str(root / 'missing'),
                  TERMINFO_DIRS=str(root / 'missing') + ':/data/data/com.termux/files/usr/share/terminfo')]
    for environment in cases:
        exports = subprocess.check_output([str(wrapper), '--zhiyu-print-environment'], env=environment, text=True)
        result = subprocess.run(['/bin/sh', '-c', exports + '\nexec "$@"', 'terminfo-test', clear],
                                env=environment, capture_output=True)
        assert result.returncode == 0, result.stderr
        assert result.stdout == b'\x1b[H\x1b[2J', repr(result.stdout)
    print('PASS: real clear resolves private terminfo, stale prefix, custom database and mixed search list')
