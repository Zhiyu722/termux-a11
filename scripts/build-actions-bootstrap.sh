#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../termux-packages"
python3 - <<'PATCH'
from pathlib import Path
p=Path('scripts/properties.sh')
s=p.read_text().replace('TERMUX_APP__PACKAGE_NAME="com.termux"', 'TERMUX_APP__PACKAGE_NAME="com.zhiyu.termux"')
p.write_text(s)
p=Path('scripts/build-bootstraps.sh')
s=p.read_text().replace('add_termux_bootstrap_second_stage_files "$package_arch"', 'add_termux_bootstrap_second_stage_files "$TERMUX_ARCH"')
p.write_text(s)
PATCH
./scripts/run-docker.sh ./scripts/build-bootstraps.sh --architectures aarch64 --add libcurl,bzip2,xz-utils
mkdir -p ../custom-bootstrap
cp bootstrap-aarch64.zip ../custom-bootstrap/
printf '%s\n' com.zhiyu.termux > ../custom-bootstrap/package-name.txt
(cd ../custom-bootstrap; sha256sum bootstrap-aarch64.zip > SHA256SUMS)
