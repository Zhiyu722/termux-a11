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
if not sys.argv[1:]:
    raise SystemExit('Expected at least one APK')
for apk in sys.argv[1:]:
    with zipfile.ZipFile(apk) as package, tempfile.TemporaryDirectory() as tmp:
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
