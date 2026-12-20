"""Fail the build if the packaged terminal JNI library is incomplete."""
import re
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

source = Path('terminal-emulator/src/main/java/com/termux/terminal/JNI.java').read_text()
methods = re.findall(r'\bnative\s+[\w\[\]]+\s+(\w+)\s*\(', source)
if not methods or len(methods) != len(set(methods)):
    raise SystemExit('Check the JNI method list for empty or overloaded declarations')
expected = {'Java_com_termux_terminal_JNI_' + method for method in methods}
runtime_source = Path('terminal-emulator/src/main/java/com/termux/terminal/RuntimeEnvironment.java').read_text()
expected.update('Java_com_termux_terminal_RuntimeEnvironment_' + method
                for method in re.findall(r'\bnative\s+[\w\[\]]+\s+(\w+)\s*\(', runtime_source))
if not sys.argv[1:]:
    raise SystemExit('Expected at least one APK')
for apk in sys.argv[1:]:
    with zipfile.ZipFile(apk) as package, tempfile.TemporaryDirectory() as tmp:
        runtime = 'assets/zhiyu-private-runtime/'
        entries = package.read(runtime + 'manifest').decode().splitlines()
        required = {'bin/apt', 'bin/apt-get', 'lib/libapt-pkg.so',
                    'lib/libapt-private.so', 'lib/apt/methods/https'}
        if not required.issubset(entries):
            raise SystemExit('APK is missing protected APT runtime files')
        for entry in entries:
            data = package.read(runtime + entry)
            if b'/data/data/com.termux' in data:
                raise SystemExit(f'APK APT runtime still uses the original prefix: {entry}')
        if not package.read('assets/zhiyu-dpkg').startswith(b'\x7fELF'):
            raise SystemExit('APK must include the Rust package-manager entry')
        guest = Path(tmp) / 'zhiyu-guest-enter'
        guest.write_bytes(package.read('assets/zhiyu-guest-enter'))
        guest_header = subprocess.check_output(['readelf', '-h', guest], text=True)
        guest_programs = subprocess.check_output(['readelf', '-lW', guest], text=True)
        guest_dynamic = subprocess.check_output(['readelf', '-dW', guest], text=True)
        if 'AArch64' not in guest_header or 'INTERP' in guest_programs or '(NEEDED)' in guest_dynamic:
            raise SystemExit('Guest environment entry must be a static ARM64 Linux executable')
        lib = Path(tmp) / 'libtermux.so'
        lib.write_bytes(package.read('lib/arm64-v8a/libtermux.so'))
        hdr = subprocess.check_output(['readelf', '-h', lib], text=True)
        if 'AArch64' not in hdr:
            raise SystemExit(f'{lib.name} has the wrong architecture')
        dynamic = subprocess.check_output(['readelf', '--dyn-syms', '--wide', lib], text=True)
        symbols = {line.split()[-1] for line in dynamic.splitlines()
                   if ' GLOBAL ' in line and ' UND ' not in line}
        missing = sorted(expected - symbols)
        if missing:
            raise SystemExit(f'{apk} missing {missing}')
        print(f'Checked {len(expected)} JNI methods in {apk} (ARM64)')
