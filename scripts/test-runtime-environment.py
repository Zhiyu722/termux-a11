#!/usr/bin/env python3
"""Exercise real Rust env export, clean-environment dispatch and PRoot migration.

Runs only inside temporary directories, never the installed Termux prefix.
The native probe models a launcher that deliberately clears HOME/PREFIX, as
proot-distro does; actual Android ptrace/container behavior is device-tested.
"""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

wrapper = Path(os.environ.get('ZHIYU_TEST_WRAPPER', 'rust/zhiyu-dpkg/target/debug/zhiyu-dpkg')).resolve()
with tempfile.TemporaryDirectory(prefix='zhiyu-runtime-') as temporary:
    root = Path(temporary)
    prefix = root / 'com.zhiyu.termux/files/usr'
    (prefix / 'libexec').mkdir(parents=True)
    (prefix / 'bin').mkdir()
    (prefix / 'tmp').mkdir()
    shutil.copyfile(wrapper, prefix / 'libexec/zhiyu-guest-enter')
    shutil.copyfile(wrapper, prefix / 'libexec/zhiyu-dpkg')
    (prefix / 'libexec/zhiyu-dpkg').chmod(0o755)
    source = root / 'probe.c'
    source.write_text(r'''
#include <stdio.h>
#include <stdlib.h>
int main(int argc, char **argv) {
    const char *keys[] = {"PROOT_TMP_DIR", "PROOT_LOADER", "PROOT_LOADER_32", "HOME", "PREFIX", "LD_LIBRARY_PATH", NULL};
    for (int i = 0; keys[i]; i++) printf("%s=%s\n", keys[i], getenv(keys[i]) ?: "<unset>");
    for (int i = 0; i < argc; i++) printf("ARG%d=%s\n", i, argv[i]);
    return 37;
}
''')
    subprocess.run(['cc', '-Wall', '-Werror', str(source), '-o', str(prefix / 'bin/proot')], check=True)
    original = (prefix / 'bin/proot').read_bytes()
    env = dict(os.environ, TERMUX_PREFIX=str(prefix))
    def repair():
        subprocess.run([str(wrapper), '--zhiyu-repair-runtime'], env=env, check=True)
    repair()
    assert (prefix / 'bin/.zhiyu-proot-native').read_bytes() == original
    repair()  # Idempotent across app updates; never back up the wrapper as the backend.
    assert (prefix / 'bin/.zhiyu-proot-native').read_bytes() == original
    (prefix / 'bin/.zhiyu-proot-wrapper-v1').unlink()  # Recover an interrupted migration.
    repair()
    assert (prefix / 'bin/.zhiyu-proot-native').read_bytes() == original
    clean = {'TERMUX_PREFIX': str(prefix)}
    result = subprocess.run([str(prefix / 'bin/proot'), 'argument with spaces'], env=clean, text=True, capture_output=True)
    assert result.returncode == 37, result.stderr
    output = result.stdout
    for key, suffix in [('PROOT_TMP_DIR', '/tmp'), ('PROOT_LOADER', '/libexec/proot/loader'), ('PROOT_LOADER_32', '/libexec/proot/loader32')]:
        assert f'{key}={prefix}{suffix}\n' in output, output
    assert 'HOME=<unset>\n' in output and 'PREFIX=<unset>\n' in output, output
    assert '=argument with spaces\n' in output, output
    assert '/.zhiyu-proot-enter' in output, output
    exported = subprocess.check_output([str(wrapper), '--zhiyu-print-environment'], env=dict(env, PREFIX=str(prefix))).decode()
    assert f"export TERMUX__PREFIX='{prefix}'" in exported
    # Shell quoting is validated by actually sourcing the output, including metacharacters.
    export_env = dict(env, PREFIX=str(prefix), PROOT_TMP_DIR=str(root / "tmp' $() `value`"))
    exported = subprocess.check_output([str(wrapper), '--zhiyu-print-environment'], env=export_env, text=True)
    restored = subprocess.check_output(['/bin/sh', '-c', exported + '\nprintf "%s" "$PROOT_TMP_DIR"'], text=True)
    assert restored == export_env['PROOT_TMP_DIR']
    print('Rust runtime environment and clean PRoot dispatch PASS')
