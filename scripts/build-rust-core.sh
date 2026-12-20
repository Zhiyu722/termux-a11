#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
ndk_version=$(sed -n 's/^ndkVersion=//p' gradle.properties)
sdk_root="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-}}"
: "${sdk_root:?Android SDK must be configured}"
ndk="$sdk_root/ndk/$ndk_version"
if [ ! -d "$ndk" ]; then
    sdkmanager "ndk;$ndk_version"
fi
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android21-clang"
export CC_aarch64_linux_android="$CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
cargo build --locked --manifest-path rust/termux-core/Cargo.toml --release --target aarch64-linux-android
install -Dm755 rust/termux-core/target/aarch64-linux-android/release/libtermux.so rust/android/arm64-v8a/libtermux.so

# The package manager wrapper is maintained in Rust as well. Build it for the
# same ABI and stage it as an APK asset; TermuxInstaller copies it into
# $PREFIX/libexec before the first package operation.
cargo build --locked --manifest-path rust/zhiyu-dpkg/Cargo.toml --release --target aarch64-linux-android
install -Dm755 rust/zhiyu-dpkg/target/aarch64-linux-android/release/zhiyu-dpkg app/src/main/assets/zhiyu-dpkg

# This executes inside a Linux guest before its first dynamic executable. It
# must be static: a dynamically linked sanitizer could itself load host libs.
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C relocation-model=static -C link-arg=-z -C link-arg=max-page-size=16384"
cargo build --locked --manifest-path rust/zhiyu-guest-enter/Cargo.toml --release --target aarch64-unknown-linux-musl
install -Dm755 rust/zhiyu-guest-enter/target/aarch64-unknown-linux-musl/release/zhiyu-guest-enter app/src/main/assets/zhiyu-guest-enter
