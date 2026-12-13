# Rust migration

The Android app uses `termux-core` for PTY creation, terminal sizing, UTF-8
terminal flags, descriptor ownership and process exit handling. It also handles
Unicode width, UTF-16 column lookup, interval copying, UTF-8 decoding, cell
writes, numeric CSI arguments, SGR colors and effects, key and termcap
translation, mouse input, clipboard framing and keyboard input encoding.
The UTF-8 decoder accepts up to 4096 bytes per call. Rust holds the active screen and scrollback in a bounded deque, including
line wrapping, resizing, selections, rectangle updates and bitmap references.
The renderer reuses a viewport of UTF-16 row snapshots. Each screen has a checked
ID and can be dropped independently when its Java owner is released.
Cargo builds libtermux.so directly
for Linux tests and Android ARM64, including the JNI entry points. Process
arguments, paths and environment values are converted from Java UTF-16 to
standard UTF-8 before execution.

The Android UI, input method integration and terminal escape-sequence emulator
remain Java during this first migration stage. Migrating these modules is
ongoing; this is not a complete rewrite of Termux.

GitHub Actions tests the process core on Linux (including a real PTY shell),
cross-compiles it for Android ARM64, then runs existing emulator tests and
builds the APK. JNI parity tests compare all Unicode codepoints and randomized
row writes, overlapping copies, UTF-8 streams and split SGR sequences against
the original Java implementations kept only in test sources. CI checks the
APK for the ARM64 library and every JNI entry point before uploading. Rust
dependencies and intermediate builds are cached.

Build order on a configured Linux CI runner:

```sh
cargo build --locked --manifest-path rust/termux-core/Cargo.toml
cargo test --locked --manifest-path rust/termux-core/Cargo.toml -- --test-threads=1
rustup target add aarch64-linux-android
bash scripts/build-rust-core.sh
./gradlew :terminal-emulator:testDebugUnitTest :app:assembleDebug
```

Retained behavior includes PATH executable lookup, explicit environment,
working directory, controlling terminal, UTF-8, disabled software flow control,
cell dimensions and negative terminating-signal exit codes. Test results on
Linux and successful Android linkage do not replace device validation.

After the complete Rust rewrite and final verification, delete the temporary
Rust migration test workflow runs as requested by the owner. Keep their logs
until then for debugging. Do not delete releases, source commits, workflows or
build caches as part of that cleanup. The migration test runs start at
49063693906 (first Rust core integration); select migration runs explicitly,
not all repository workflow history.
