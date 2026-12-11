#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../termux-packages"
export PATH=/usr/bin:/bin
host_tools="$PWD/.local-host-tools"
mkdir -p "$host_tools/elf-cleaner"
if [ ! -x "$host_tools/elf-cleaner/build/termux-elf-cleaner" ]; then
    curl -fL --retry 2 --connect-timeout 20 --max-time 180 \
      https://api.github.com/repos/termux/termux-elf-cleaner/tarball/v3.0.1 \
      -o "$host_tools/elf-cleaner.tar.gz"
    echo "83f14728a67d1a635290b5be6dccb60b37a5620e4bd5ef49192e6281fc03b444  $host_tools/elf-cleaner.tar.gz" | sha256sum -c -
    tar -xf "$host_tools/elf-cleaner.tar.gz" --strip-components=1 -C "$host_tools/elf-cleaner"
    cmake -S "$host_tools/elf-cleaner" -B "$host_tools/elf-cleaner/build"
    cmake --build "$host_tools/elf-cleaner/build" -j2
fi
python3 - "$host_tools/elf-cleaner/build/termux-elf-cleaner" <<'PY'
from pathlib import Path
import sys
r=Path('scripts/build/setup')
(r/'termux_setup_cmake.sh').write_text('termux_setup_cmake() { export CMAKE_INSTALL_ALWAYS=1; }\n')
(r/'termux_setup_ninja.sh').write_text('termux_setup_ninja() { :; }\n')
p=Path('scripts/build/termux_step_start_build.sh');s=p.read_text()
a=s.index('\t\t\ttermux_download \\\n',s.index('local TERMUX_ELF_CLEANER_VERSION')) if '\t\t\ttermux_download \\\n' in s[s.index('local TERMUX_ELF_CLEANER_VERSION'):] else -1
if a>=0:
 b=s.index('\n\t\t\tchmod u+x',a)
 s=s[:a]+'\t\t\tcp "'+sys.argv[1]+'" "$TERMUX_ELF_CLEANER"'+s[b:]
else:
 import re
 s=re.sub(r'\t\t\tcp [^\n]+ "\$TERMUX_ELF_CLEANER"', '\t\t\tcp "'+sys.argv[1]+'" "$TERMUX_ELF_CLEANER"', s)
p.write_text(s)
PY
