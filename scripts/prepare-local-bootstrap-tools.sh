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
p=Path('packages/libandroid-selinux/build.sh')
s=p.read_text().replace('https://android.googlesource.com/platform/external/selinux', 'https://mirrors.tuna.tsinghua.edu.cn/git/AOSP/platform/external/selinux')
a=s.index('termux_step_post_get_source() {')
b=s.index('\ntermux_step_make()', a)
s=s[:a]+r'''termux_step_post_get_source() {
    local source_commit=1cbcdf624c248c66cd6153311d3e681ba1f9ff2a
    local source_cache="$TERMUX_SCRIPTDIR/.local-host-tools/sources/selinux-$source_commit.tar.gz"
    mkdir -p "$(dirname "$source_cache")"
    if [ ! -f "$source_cache" ]; then
        local checkout
        checkout=$(mktemp -d)
        git clone --depth=1 --branch "$TERMUX_PKG_GIT_BRANCH" "$TERMUX_PKG_SRCURL" "$checkout/repo"
        test "$(git -C "$checkout/repo" rev-parse HEAD)" = "$source_commit"
        git -C "$checkout/repo" archive --format=tar HEAD | gzip -n > "$source_cache.tmp"
        mv "$source_cache.tmp" "$source_cache"
        rm -rf "$checkout"
    fi
    tar -xf "$source_cache" -C "$TERMUX_PKG_SRCDIR"
    cp -f "$TERMUX_PKG_BUILDER_DIR/Makefile-android" "$TERMUX_PKG_SRCDIR/libselinux"
    cp -f "$TERMUX_PKG_BUILDER_DIR/termux_build.h" "$TERMUX_PKG_SRCDIR/libselinux/include"
}
'''+s[b:]
p.write_text(s)
# Use an accessible mirror; the package's pinned SHA256 remains mandatory.
for p in Path('packages').glob('*/build.sh'):
 s=p.read_text()
 for old in ('https://mirrors.kernel.org/gnu/', 'https://ftp.gnu.org/gnu/', 'https://ftpmirror.gnu.org/'):
  s=s.replace(old, 'https://mirrors.tuna.tsinghua.edu.cn/gnu/')
 p.write_text(s)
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
