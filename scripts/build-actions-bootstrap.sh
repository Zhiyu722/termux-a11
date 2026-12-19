#!/usr/bin/env bash
set -euo pipefail
source_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$source_root/../termux-packages"
python3 - <<'PATCH'
from pathlib import Path
p=Path('scripts/properties.sh')
s=p.read_text().replace('TERMUX_APP__PACKAGE_NAME="com.termux"', 'TERMUX_APP__PACKAGE_NAME="com.zhiyu.termux"')
p.write_text(s)
p=Path('scripts/build-bootstraps.sh')
s=p.read_text().replace('add_termux_bootstrap_second_stage_files "$package_arch"', 'add_termux_bootstrap_second_stage_files "$TERMUX_ARCH"')
# The restricted builder profile only permits writes under output/.
old='mv -f "${BOOTSTRAP_TMPDIR}/bootstrap-${1}.zip" "$TERMUX_PACKAGES_DIRECTORY/"'
new='mv -f "${BOOTSTRAP_TMPDIR}/bootstrap-${1}.zip" "$TERMUX_BUILT_DEBS_DIRECTORY/" || return $?'
if s.count(old) != 1:
    raise SystemExit('Expected bootstrap archive output command was not found')
p.write_text(s.replace(old, new))
p=Path('packages/nano/build.sh')
s=p.read_text()
old='https://nano-editor.org/dist/latest/nano-$TERMUX_PKG_VERSION.tar.xz'
new='https://ftp.gnu.org/gnu/nano/nano-$TERMUX_PKG_VERSION.tar.xz'
if old not in s:
    raise SystemExit('Expected nano 9.3 source URL was not found')
p.write_text(s.replace(old, new))
p=Path('packages/termux-am/build.sh')
s=p.read_text()
needle='termux_step_post_get_source() {\n'
addition=('\t# Use a mirror for Maven Central to avoid transient HTTP 429 responses.\n'
          '\tsed -i \'/mavenCentral()/i\\        maven { url "https://maven-central.storage-download.googleapis.com/maven2/" }\' "$TERMUX_PKG_SRCDIR/build.gradle"\n')
if needle not in s:
    raise SystemExit('Expected termux-am post-source hook was not found')
p.write_text(s.replace(needle, needle + addition, 1))
p=Path('packages/libiconv/build.sh')
s=p.read_text()
old='https://mirrors.kernel.org/gnu/libiconv/libiconv-$TERMUX_PKG_VERSION.tar.gz'
new='https://ftp.gnu.org/gnu/libiconv/libiconv-$TERMUX_PKG_VERSION.tar.gz'
if old not in s:
    raise SystemExit('Expected libiconv source URL was not found')
p.write_text(s.replace(old, new, 1))
p=Path('packages/bash/build.sh')
s=p.read_text()
old='https://mirrors.kernel.org/gnu/bash/bash-${TERMUX_PKG_VERSION%.*}.tar.gz'
new='https://ftp.gnu.org/gnu/bash/bash-${TERMUX_PKG_VERSION%.*}.tar.gz'
if old not in s:
    raise SystemExit('Expected bash source URL was not found')
p.write_text(s.replace(old, new, 1))
p=Path('scripts/build-bootstraps.sh')
s=p.read_text()
needle='\tfor deb in *.deb; do\n'
addition=('\t\t# These optional package-indexing tools pull in the full clang toolchain.\n'
          '\t\tif [[ "$deb" == dpkg-perl_* || "$deb" == dpkg-scanpackages_* ]]; then\n'
          '\t\t\techo "[*] Skipping optional package $deb from the app bootstrap..."\n'
          '\t\t\tcontinue\n'
          '\t\tfi\n')
if s.count(needle) != 1:
    raise SystemExit('Expected a single bootstrap deb extraction loop')
p.write_text(s.replace(needle, needle + addition, 1))
# Route GNU archives through the China mirror while keeping upstream pinned hashes.
import re
rewritten_urls = 0
for package_script in Path('packages').glob('*/build.sh'):
    package_text = package_script.read_text()
    package_text, count = re.subn(
        r'https?://(?:mirrors\.kernel\.org|ftp\.gnu\.org|ftpmirror\.gnu\.org)/gnu/',
        'https://mirrors.tuna.tsinghua.edu.cn/gnu/',
        package_text,
    )
    if count:
        package_script.write_text(package_text)
        rewritten_urls += count
if rewritten_urls == 0:
    raise SystemExit('No GNU source URLs were rewritten; pinned package source layout changed')
print(f'Redirected {rewritten_urls} GNU source URL(s) to the Tsinghua mirror')
PATCH
python3 "$source_root/scripts/prepare-termux-packages-for-zhiyu.py"
./scripts/run-docker.sh ./scripts/build-bootstraps.sh --architectures aarch64
mkdir -p ../custom-bootstrap
cp output/bootstrap-aarch64.zip ../custom-bootstrap/
printf '%s\n' com.zhiyu.termux > ../custom-bootstrap/package-name.txt
(cd ../custom-bootstrap; sha256sum bootstrap-aarch64.zip > SHA256SUMS)
