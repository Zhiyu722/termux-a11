#!/usr/bin/env bash
set -euo pipefail
script_dir="$(cd "$(dirname "$0")" && pwd)"
"$script_dir/prepare-local-bootstrap-tools.sh"
cd "$script_dir/../termux-packages"
python3 - <<'PY'
from pathlib import Path
p = Path('scripts/properties.sh')
s = p.read_text().replace('TERMUX_APP__PACKAGE_NAME="com.termux"', 'TERMUX_APP__PACKAGE_NAME="com.zhiyu.termux"')
p.write_text(s)
# Upstream's bootstrap script references an unset variable at this point.
p = Path('scripts/build-bootstraps.sh')
s = p.read_text().replace('add_termux_bootstrap_second_stage_files "$package_arch"', 'add_termux_bootstrap_second_stage_files "$TERMUX_ARCH"')
p.write_text(s)
# PRoot exposes Android files while running Linux-host tools.
p = Path('build-package.sh')
s = p.read_text().replace('if [[ "$(uname -o)" == "Android" || -e "/system/bin/app_process" ]]; then', 'if false; then # Local Linux-host build inside PRoot')
p.write_text(s)
p = Path('scripts/build-bootstraps.sh')
s = p.read_text().replace('TERMUX_PACKAGES_DIRECTORY="/home/builder/termux-packages"', 'TERMUX_PACKAGES_DIRECTORY="$TERMUX_SCRIPTDIR"')
s = s.replace('\t\ttermux_step_handle_buildarch', '\t\t: # One architecture only; do not move host /data/data')
needle = '\tfor deb in *.deb; do\n'
addition = ('\t\t# Exclude optional indexing tools that require the full clang toolchain.\n'
            '\t\tif [[ "$deb" == dpkg-perl_* || "$deb" == dpkg-scanpackages_* ]]; then\n'
            '\t\t\tcontinue\n'
            '\t\tfi\n')
if s.count(needle) != 1:
    raise SystemExit('Expected a single bootstrap deb extraction loop')
if addition not in s:
    s = s.replace(needle, needle + addition, 1)
p.write_text(s)
p = Path('scripts/build/termux_step_handle_buildarch.sh')
p.write_text('termux_step_handle_buildarch() { :; }\n')
p = Path('packages/libiconv/build.sh')
s = p.read_text()
old = 'https://mirrors.kernel.org/gnu/libiconv/libiconv-$TERMUX_PKG_VERSION.tar.gz'
new = 'https://ftp.gnu.org/gnu/libiconv/libiconv-$TERMUX_PKG_VERSION.tar.gz'
if old not in s:
    raise SystemExit('Expected libiconv source URL was not found')
p.write_text(s.replace(old, new, 1))
p = Path('packages/bash/build.sh')
s = p.read_text()
old = 'https://mirrors.kernel.org/gnu/bash/bash-${TERMUX_PKG_VERSION%.*}.tar.gz'
new = 'https://ftp.gnu.org/gnu/bash/bash-${TERMUX_PKG_VERSION%.*}.tar.gz'
if old not in s:
    raise SystemExit('Expected bash source URL was not found')
p.write_text(s.replace(old, new, 1))
PY
python3 "$script_dir/prepare-termux-packages-for-zhiyu.py"
# Build directly on this host; Docker and CI are not used.
: "${NDK:?Set NDK to the local Android NDK directory}"
export ANDROID_HOME="${ANDROID_HOME:-/opt/android-sdk}"
export PATH=/usr/bin:/bin
export TERMUX_PKG_MAKE_PROCESSES="${TERMUX_PKG_MAKE_PROCESSES:-2}"
export TERMUX_ON_DEVICE_BUILD=false
export TERMUX_JAVA_HOME="${TERMUX_JAVA_HOME:-/usr/lib/jvm/java-17-openjdk-arm64}"
export TERMUX_HOST_LLVM_MAJOR_VERSION=21
export TMPDIR="${TMPDIR:-/tmp}"
./scripts/build-bootstraps.sh --architectures aarch64 --add curl,bzip2,xz-utils
mkdir -p ../custom-bootstrap
cp bootstrap-aarch64.zip ../custom-bootstrap/
printf '%s\n' com.zhiyu.termux > ../custom-bootstrap/package-name.txt
(cd ../custom-bootstrap; sha256sum bootstrap-aarch64.zip > SHA256SUMS)
