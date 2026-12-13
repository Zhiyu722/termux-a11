# Rust migration

The Android app uses `termux-core` for PTY creation, terminal sizing, UTF-8
terminal flags, descriptor ownership and process exit handling. Unicode width tables, UTF-16 column lookup, interval copying, incremental UTF-8 decoding and cell writes also
run in Rust. Java retains the renderer-facing arrays; Rust borrows them only
for the duration of each write. The C file in
`terminal-emulator/src/main/jni` marshals Java arguments and calls its C ABI.
The JNI library links the Rust static library; there is no duplicate C PTY
implementation or runtime fallback.

The Android UI, input method integration and terminal escape-sequence emulator
remain Java during this first migration stage. Migrating these modules is
ongoing; this is not a complete rewrite of Termux.

GitHub Actions tests the process core on Linux (including a real PTY shell),
cross-compiles it for Android ARM64, then runs existing emulator tests and
builds the APK. JNI parity tests compare all Unicode codepoints and randomized
row writes, overlapping copies and UTF-8 streams against the original Java implementations kept only in test sources. Rust dependencies and intermediate builds are cached.

Build order on a configured Linux CI runner:

```sh
cargo test --manifest-path rust/termux-core/Cargo.toml -- --test-threads=1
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
