#!/usr/bin/env python3
"""Real PRoot + Linux Bash regression: host libraries must not reach the guest.

A deliberately incompatible libtinfo.so.6 reproduces the user's libc.so error.
All files and package installation targets are isolated under TemporaryDirectory.
"""
import os
import runpy
from pathlib import Path
import shutil
import subprocess
import tempfile

wrapper = Path('rust/zhiyu-dpkg/target/debug/zhiyu-dpkg').resolve()
helper = Path('rust/zhiyu-guest-enter/target/x86_64-unknown-linux-musl/release/zhiyu-guest-enter').resolve()
real_proot = os.environ.get('ZHIYU_TEST_PROOT_PATH') or shutil.which('proot')
assert real_proot, 'Install the CI proot regression tool'
headers = subprocess.check_output(['readelf', '-lW', str(helper)], text=True)
print(subprocess.check_output(['readelf', '-h', str(helper)], text=True))
print(headers)
self_test = subprocess.run([str(helper), '--', '/bin/bash', '--noprofile', '--norc', '-c', 'exit 37'], env={'PATH': '/bin:/usr/bin'})
assert self_test.returncode == 37, ('static entry failed outside PRoot', self_test.returncode)
assert 'INTERP' not in headers, 'Guest entry must have no dynamic interpreter'
with tempfile.TemporaryDirectory(prefix='zhiyu-real-proot-') as temporary:
    base = Path(temporary)
    prefix = base / 'com.zhiyu.termux/files/usr'
    for directory in ['bin', 'lib', 'libexec', 'tmp']:
        (prefix / directory).mkdir(parents=True)
    shutil.copy2(wrapper, prefix / 'libexec/zhiyu-dpkg')
    shutil.copy2(helper, prefix / 'libexec/zhiyu-guest-enter')
    # Host PRoot bundles its own loader; Android builds require the external
    # loader overrides. Adapt ONLY these two paths, retaining the poisoned LD.
    adapter = base / 'host-proot.c'
    adapter.write_text('#include <stdlib.h>\n#include <unistd.h>\nint main(int n, char **v) { (void)n; unsetenv("PROOT_LOADER"); unsetenv("PROOT_LOADER_32"); execv(' + repr(real_proot).replace("'", '"') + ', v); return 126; }\n')
    subprocess.run(['cc', '-Wall', '-Werror', str(adapter), '-o', str(prefix / 'bin/proot')], check=True)
    rootfs = base / 'guest'
    (rootfs / 'root').mkdir(parents=True)
    (rootfs / 'tmp').mkdir()
    def copy_file(path):
        source = Path(path)
        target = rootfs / source.relative_to('/')
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
    for executable in ['/bin/bash', '/usr/bin/env', '/usr/bin/clear', '/usr/bin/nano', '/usr/bin/curl', '/usr/bin/python3', '/usr/bin/ls']:
        copy_file(executable)
        output = subprocess.check_output(['ldd', executable], text=True)
        for token in output.split():
            if token.startswith('/'):
                copy_file(token)
    terminfo_source = base / 'guest-terminal.src'
    terminfo_source.write_text('zhiyu-guest-regression|isolated guest terminal,\n am, cols#80, lines#24, clear=\\E[H\\E[2J,\n')
    (rootfs / 'usr/share/terminfo').mkdir(parents=True, exist_ok=True)
    subprocess.run(['tic', '-x', '-o', str(rootfs / 'usr/share/terminfo'), str(terminfo_source)], check=True)
    (rootfs / 'script').write_text('#!/bin/bash\nprintf "script:%s\\n" "$1"\n')
    (rootfs / 'script').chmod(0o755)
    stub = base / 'stub.c'
    stub.write_text('int zhiyu_bionic(void) { return 0; }\n')
    subprocess.run(['cc', '-shared', '-fPIC', '-nostdlib', '-Wl,-soname,libc.so', str(stub), '-o', str(base / 'libstub.so')], check=True)
    poison = base / 'poison.c'
    poison.write_text('extern int zhiyu_bionic(void); int poison(void) { return zhiyu_bionic(); }\n')
    subprocess.run(['cc', '-shared', '-fPIC', '-nostdlib', str(poison), '-L' + str(base), '-lstub', '-Wl,-soname,libtinfo.so.6', '-o', str(prefix / 'lib/libtinfo.so.6')], check=True)
    # No libc.so is copied into the search path, exactly like a Bionic dependency
    # reaching a glibc guest. Keep the isolated guest root free of Android libs.
    guest_env = {'PATH': '/bin:/usr/bin', 'HOME': '/root', 'TERMUX_PREFIX': str(prefix), 'PROOT_TMP_DIR': str(prefix / 'tmp')}
    # pd binds the Android prefix into the guest. Without this binding the host
    # library path is unreachable and the poisoning regression cannot reproduce.
    proot_args = ['--rootfs=.', '--cwd=/root', '--bind=' + str(prefix)]
    copy_file_helper = rootfs / 'bin/static-helper'
    shutil.copy2(helper, copy_file_helper)
    for entry, binding in [('/bin/static-helper', []), ('/.static-helper', ['--bind=' + str(helper) + ':/.static-helper'])]:
        probe = subprocess.run([real_proot, *proot_args, *binding, entry, '--', '/bin/bash', '--noprofile', '--norc', '-c', 'exit 37'], cwd=rootfs, env=guest_env, text=True, capture_output=True)
        print('Native static loader probe:', entry, probe.returncode, probe.stdout, probe.stderr, flush=True)
        assert probe.returncode == 37, ('native static loader failed', entry, probe.returncode, probe.stderr)
    baseline = subprocess.run([real_proot, *proot_args, '/bin/bash', '--noprofile', '--norc', '-c', 'exit 0'],
        cwd=rootfs, env=dict(guest_env, LD_LIBRARY_PATH=str(prefix / 'lib'), SSL_CERT_FILE=str(prefix / 'etc/tls/cert.pem')), text=True, capture_output=True)
    assert baseline.returncode != 0 and 'libc.so' in baseline.stderr, (baseline.returncode, baseline.stderr)
    print('Reproduced original error:', baseline.stderr.strip())
    subprocess.run([str(wrapper), '--zhiyu-repair-runtime'], env=guest_env, check=True)
    def run(command, environment=None):
        return subprocess.run([str(prefix / 'bin/proot'), *proot_args, *command], cwd=rootfs,
            env=environment or guest_env, text=True, capture_output=True, timeout=30)
    for _ in range(3):
        result = run(['/bin/bash', '--noprofile', '--norc', '-c',
            'printf "guest:%s|%s|%s\\n" "${LD_LIBRARY_PATH-unset}" "${LD_PRELOAD-unset}" "$HOME"; exit 37'])
        if result.returncode != 37:
            diagnostic = subprocess.run([str(prefix / 'bin/proot'), '-v', '9', *proot_args, '/bin/bash', '--noprofile', '--norc', '-c', 'exit 37'], cwd=rootfs, env=guest_env, text=True, capture_output=True)
            print('PRoot diagnostic:', diagnostic.returncode, diagnostic.stdout, diagnostic.stderr[-24000:], flush=True)
        assert result.returncode == 37 and result.stdout == 'guest:unset|unset|/root\n', (result.returncode, result.stdout, result.stderr)
    result = run(['/bin/bash', '--noprofile', '--norc', '-c',
        'printf "%s|%s|%s" "${TMPDIR-unset}" "${TERMUX__PREFIX-unset}" "${TERMUX_APP__DATA_DIR-unset}"'])
    assert result.returncode == 0 and result.stdout == 'unset|unset|unset', (result.stdout, result.stderr)
    result = run(['/bin/bash', '--noprofile', '--norc', '-c',
        'printf "<%s>" "${LD_LIBRARY_PATH-unset}"'], dict(guest_env, LD_LIBRARY_PATH='', LD_PRELOAD=''))
    assert result.returncode == 0 and result.stdout == '<>', (result.stdout, result.stderr)
    # A direct PRoot invocation inherits the normal host shell's LD paths. These
    # must be stripped too; preserving only pd's clean environment is insufficient.
    for path in [str(prefix / 'lib'), str(prefix / 'lib') + ':/guest/custom path']:
        result = run(['/bin/bash', '--noprofile', '--norc', '-c', 'printf "%s" "${LD_LIBRARY_PATH-unset}"'],
            dict(guest_env, LD_LIBRARY_PATH=path, LD_PRELOAD=str(prefix / 'lib/libtermux-exec.so')))
        expected = '/guest/custom path' if ':' in path else 'unset'
        assert result.returncode == 0 and result.stdout == expected, (result.stdout, result.stderr)
    # Host trust/configuration paths must not change Linux guest TLS behavior.
    tls_environment = dict(guest_env,
        SSL_CERT_FILE=str(prefix / 'etc/tls/cert.pem'),
        SSL_CERT_DIR=str(prefix / 'etc/tls/certs'),
        CURL_CA_BUNDLE=str(prefix / 'etc/tls/cert.pem'),
        OPENSSL_CONF='/data/data/com.termux/files/usr/etc/tls/openssl.cnf')
    tls_command = ['/bin/bash', '--noprofile', '--norc', '-c',
        'printf "%s|%s|%s|%s" "${SSL_CERT_FILE-unset}" "${SSL_CERT_DIR-unset}" "${CURL_CA_BUNDLE-unset}" "${OPENSSL_CONF-unset}"']
    result = run(tls_command, tls_environment)
    assert result.returncode == 0 and result.stdout == 'unset|unset|unset|unset', (result.stdout, result.stderr)
    result = run(tls_command, dict(tls_environment, SSL_CERT_FILE='/guest/ca.pem', SSL_CERT_DIR=''))
    assert result.returncode == 0 and result.stdout == '/guest/ca.pem||unset|unset', (result.stdout, result.stderr)
    result = run(tls_command, dict(tls_environment,
        SSL_CERT_DIR='/guest/certs:' + str(prefix / 'etc/tls/certs') + ':/data/data/com.termux/files/usr/etc/tls/certs'))
    assert result.returncode == 0 and result.stdout == 'unset|/guest/certs|unset|unset', (result.stdout, result.stderr)
    terminal_environment = dict(guest_env, TERM='zhiyu-guest-regression',
        TERMINFO=str(prefix / 'share/terminfo'),
        TERMINFO_DIRS='/data/data/com.termux/files/usr/share/terminfo:' + str(prefix / 'share/terminfo'))
    terminal_command = ['/bin/bash', '--noprofile', '--norc', '-c',
        'printf "%s|%s\\n" "${TERMINFO-unset}" "${TERMINFO_DIRS-unset}"; /usr/bin/clear']
    result = run(terminal_command, terminal_environment)
    assert result.returncode == 0 and result.stdout == 'unset|unset\n\x1b[H\x1b[2J', (result.stdout, result.stderr)
    result = run(terminal_command, dict(terminal_environment,
        TERMINFO='/usr/share/terminfo', TERMINFO_DIRS=str(prefix / 'share/terminfo') + ':/usr/share/terminfo:'))
    assert result.returncode == 0 and result.stdout == '/usr/share/terminfo|/usr/share/terminfo:\n\x1b[H\x1b[2J', (result.stdout, result.stderr)
    result = run(terminal_command, dict(terminal_environment, TERMINFO='', TERMINFO_DIRS=''))
    assert result.returncode == 0 and result.stdout == '|\n\x1b[H\x1b[2J', (result.stdout, result.stderr)
    result = run(['/script', 'space and $literal'])
    assert result.returncode == 0 and result.stdout == 'script:space and $literal\n', (result.stdout, result.stderr)
    result = run(['bash', '--noprofile', '--norc', '-c', 'printf "%s" "$LD_LIBRARY_PATH"'], dict(guest_env, LD_LIBRARY_PATH='/guest/custom path'))
    assert result.returncode == 0 and result.stdout == '/guest/custom path', (result.stdout, result.stderr)
    result = run(['/bin/bash', '--noprofile', '--norc', '-c', 'kill -TERM $$'])
    assert result.returncode in (-15, 143), (result.returncode, result.stderr)
    result = run(['/missing-command'])
    assert result.returncode == 127, (result.returncode, result.stderr)
    # pd exposes the Android prefix as a bind and used to append its bin to PATH.
    # A missing Linux command must never silently run a host Android executable.
    host_only = prefix / 'bin/zhiyu-host-only-editor'
    host_only.write_text('#!/bin/bash\nprintf "ANDROID_TOOL_EXECUTED\\n"\n')
    host_only.chmod(0o755)
    mixed_path = '/usr/bin:/bin:' + str(prefix / 'bin')
    path_env = dict(guest_env, PATH=mixed_path)
    result = run(['/bin/bash', '--noprofile', '--norc', '-c',
        'printf "%s\\n" "$PATH"; zhiyu-host-only-editor'], path_env)
    assert result.returncode == 127 and result.stdout == '/usr/bin:/bin\n' and 'ANDROID_TOOL_EXECUTED' not in result.stdout, (result.returncode, result.stdout, result.stderr)
    # Direct executable lookup must use the cleaned PATH before the first exec.
    result = run(['zhiyu-host-only-editor'], path_env)
    assert result.returncode == 127, (result.returncode, result.stdout, result.stderr)
    # A guest-native tool still wins, and an all-host PATH gets Linux defaults.
    guest_editor = rootfs / 'usr/bin/zhiyu-host-only-editor'
    guest_editor.write_text('#!/bin/bash\nprintf "LINUX_TOOL_EXECUTED\\n"\n')
    guest_editor.chmod(0o755)
    for path in [mixed_path, str(prefix / 'bin')]:
        result = run(['zhiyu-host-only-editor'], dict(guest_env, PATH=path))
        assert result.returncode == 0 and result.stdout == 'LINUX_TOOL_EXECUTED\n', (result.returncode, result.stdout, result.stderr)
    # Custom Linux command directories and exact empty PATH remain user choices.
    result = run(['/bin/bash', '--noprofile', '--norc', '-c', 'printf "%s" "$PATH"'],
        dict(guest_env, PATH='/opt/custom/bin::/usr/bin:' + str(prefix / 'bin')))
    assert result.returncode == 0 and result.stdout == '/opt/custom/bin::/usr/bin', (result.stdout, result.stderr)
    # Real editor/network/interpreter/coreutils executables must come from Linux,
    # even with poisoned Android libraries and identically named host commands.
    for tool in ['nano', 'curl', 'python3', 'ls']:
        host_tool = prefix / ('bin/' + tool)
        host_tool.write_text('#!/bin/bash\nprintf "ANDROID_TOOL_EXECUTED\\n"\nexit 99\n')
        host_tool.chmod(0o755)
        result = run(['/bin/bash', '--noprofile', '--norc', '-c',
            'command -v ' + tool + '; ' + tool + ' --version'],
            dict(path_env, LD_LIBRARY_PATH=str(prefix / 'lib')))
        assert result.returncode == 0 and result.stdout.startswith('/usr/bin/' + tool + '\n') and 'ANDROID_TOOL_EXECUTED' not in result.stdout, (tool, result.returncode, result.stdout, result.stderr)
    # Reproduce pd's second injection: the login profile appends Android PATH
    # after the static entry has already cleaned the inherited environment.
    profile_dir = rootfs / 'etc/profile.d'
    profile_dir.mkdir(parents=True, exist_ok=True)
    snippet = profile_dir / 'termux-profile.sh'
    (rootfs / 'etc/profile').write_text('. /etc/profile.d/termux-profile.sh\n')
    generated = ('case ":${PATH}:" in\n  *":' + str(prefix / 'bin') + ':"*) ;;\n'
        + '  *) export PATH="${PATH}:' + str(prefix / 'bin') + '" ;;\nesac\nexport PRESERVED_GUEST_VALUE=yes\n')
    for _ in range(3):
        snippet.write_text(generated)
        result = run(['/bin/bash', '-l', '-c',
            'printf "%s|%s\\n" "$PATH" "$PRESERVED_GUEST_VALUE"; nano --version'], path_env)
        assert result.returncode == 0 and result.stdout.startswith('/usr/bin:/bin|yes\n') and 'ANDROID_TOOL_EXECUTED' not in result.stdout, (result.returncode, result.stdout, result.stderr)
        assert snippet.read_text() == 'export PRESERVED_GUEST_VALUE=yes\n', snippet.read_text()
    # A symlink/hardlink at the generated filename must never modify its target.
    snippet.unlink()
    protected = prefix / 'protected-profile'
    protected.write_text(generated)
    snippet.symlink_to(protected)
    result = run(['/bin/bash', '--noprofile', '--norc', '-c', 'exit 0'], path_env)
    assert result.returncode == 0 and protected.read_text() == generated, (result.stderr, protected.read_text())
    snippet.unlink()
    os.link(protected, snippet)
    result = run(['/bin/bash', '--noprofile', '--norc', '-c', 'exit 0'], path_env)
    assert result.returncode == 0 and protected.read_text() == generated, (result.stderr, protected.read_text())
    snippet.unlink()
    os.mkfifo(snippet)
    result = run(['/bin/bash', '--noprofile', '--norc', '-c', 'exit 0'], path_env)
    assert result.returncode == 0, (result.returncode, result.stderr)
    snippet.unlink()
    print('PASS: real PRoot repeated login profiles cannot reintroduce generated Android PATH; linked targets preserved')
    print('PASS: real PRoot prevents Android command fallback, supports native guest tools and host-only PATH repair')
    runpy.run_path('scripts/proot-network-fixture.py', init_globals=locals().copy())
    # Freeze the complete tracer/session group here. Native Bash tests fg as well.
    # PRoot's legacy ptrace group-stop handling auto-resumes individual guest jobs;
    # retain the failing upstream probe with ZHIYU_TEST_PROOT_JOB_CONTROL=1.
    lifecycle = runpy.run_path('scripts/test-session-lifecycle.py')
    lifecycle['run_lifecycle'](str(prefix / 'bin/proot'),
        [*proot_args, '--bind=/dev', '--bind=/proc', '--kill-on-exit', '/bin/bash', '--noprofile', '--norc', '-i'],
        dict(guest_env, PS1='guest> '), str(rootfs), 'wrapper + native PRoot + static guest entry + Bash',
        job_control=os.environ.get('ZHIYU_TEST_PROOT_JOB_CONTROL') == '1')
    # Fakeroot without a separate root runs host executables and must retain
    # their private library path, even though Linux containers must discard it.
    for options in [['-0'], ['--rootfs=/', '-0']]:
        result = subprocess.run([str(prefix / 'bin/proot'), *options, '/usr/bin/env'],
            cwd=rootfs, env=dict(guest_env, LD_LIBRARY_PATH=str(prefix / 'lib'), SSL_CERT_FILE=str(prefix / 'etc/tls/cert.pem'), TERMINFO=str(prefix / 'share/terminfo'), TERMINFO_DIRS=str(prefix / 'share/terminfo')),
            text=True, capture_output=True)
        assert result.returncode == 0 and ('LD_LIBRARY_PATH=' + str(prefix / 'lib')) in result.stdout.splitlines(), (result.returncode, result.stdout, result.stderr)
        assert ('PATH=' + guest_env['PATH']) in result.stdout.splitlines(), result.stdout
        assert ('SSL_CERT_FILE=' + str(prefix / 'etc/tls/cert.pem')) in result.stdout.splitlines(), result.stdout
        for key in ['TERMINFO', 'TERMINFO_DIRS']:
            assert (key + '=' + str(prefix / 'share/terminfo')) in result.stdout.splitlines(), result.stdout
    # Restoration after another app update must preserve the original native PRoot.
    native = (prefix / 'bin/.zhiyu-proot-native').read_bytes()
    subprocess.run([str(wrapper), '--zhiyu-repair-runtime'], env=guest_env, check=True)
    assert (prefix / 'bin/.zhiyu-proot-native').read_bytes() == native
    (prefix / 'libexec/zhiyu-guest-enter').unlink()
    result = run(['/bin/bash'])
    assert result.returncode == 2 and 'static guest entry missing' in result.stderr, result.stderr
    print('PASS: real PRoot Linux Bash, clean first exec, repeat login, script interpreter, PATH, explicit guest LD, exit status, signal, rootless fakeroot and update')
