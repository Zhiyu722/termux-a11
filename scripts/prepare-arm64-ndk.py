#!/usr/bin/env python3
"""Adapt an extracted Linux NDK to native Debian/Ubuntu ARM64 LLVM tools."""
import os, shutil, sys
from pathlib import Path
root = Path(sys.argv[1]).resolve()
bin_dir = root / 'toolchains/llvm/prebuilt/linux-x86_64/bin'
for p in bin_dir.iterdir():
    if p.is_symlink() or not p.is_file():
        continue
    with p.open('rb') as f:
        header = f.read(20)
    if header[:4] != b'\x7fELF' or int.from_bytes(header[18:20], 'little') != 62:
        continue
    name = p.name
    candidate = 'clang-21' if name == 'clang-21' else name
    native = shutil.which(candidate, path='/usr/bin:/bin')
    if not native:
        print('No native replacement:', name)
        continue
    p.unlink()
    if name == 'clang-21':
        p.write_text('#!/bin/sh\nbin_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)\nexec /usr/bin/clang-21 --sysroot="$bin_dir/../sysroot" -resource-dir="$bin_dir/../lib/clang/21" --rtlib=compiler-rt --unwindlib=libunwind -fuse-ld=/usr/bin/ld.lld-21 "$@"\n')
        p.chmod(0o755)
    else:
        p.symlink_to(native)
    print(name, '->', native)
make = root / 'prebuilt/linux-x86_64/bin/make'
if make.exists():
    make.unlink()
    make.symlink_to('/usr/bin/make')
