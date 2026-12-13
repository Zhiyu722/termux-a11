# Rust migration

The Android app uses termux-core for PTY creation, terminal sizing, UTF-8 terminal flags, descriptor ownership and process exit handling. Rust also owns the VT, CSI, OSC and DCS parser, screen modes, terminal cursor and scroll regions, main and alternate screen state, Unicode output dispatch, SGR and palette changes, clipboard and title events, SIXEL parsing, inline image framing, keyboard input, mouse input and termcap responses.

Screen rows, scrollback, reflow, selection, rectangle updates and bitmap cell references are held in bounded Rust-owned screens. Java receives UTF-16 row snapshots for the existing Android renderer and handles platform drawing, image decoding, the input method and UI callbacks. The UTF-8 decoder accepts up to 4096 bytes per call. Process arguments, paths and environment values are converted from Java UTF-16 to standard UTF-8 before execution.

Cargo builds libtermux.so for Linux tests and Android ARM64, including its JNI entry points. GitHub Actions runs the Rust process and terminal tests, cross-compiles the native library for Android, runs the emulator unit tests, checks the packaged JNI symbols and builds the ARM64 APK. Cargo and Gradle intermediates are cached in Actions. Device validation is still needed for Android rendering, keyboard input and end-to-end session behavior.

Build order on a configured Linux CI runner: run cargo build --locked and cargo test --locked with the manifest at rust/termux-core/Cargo.toml, install the aarch64-linux-android Rust target, run scripts/build-rust-core.sh and run the terminal-emulator unit tests with :app:assembleDebug.

Retained process behavior includes PATH executable lookup, explicit environment, working directory, controlling terminal, UTF-8, disabled software flow control, cell dimensions and negative terminating-signal exit codes. Linux tests and successful Android linkage do not replace device validation.

After the complete Rust rewrite and final verification, delete the temporary Rust migration test workflow runs as requested by the owner. Keep their logs until then. Do not delete releases, source commits, workflows or build caches as part of that cleanup. The migration test runs start at 49063693906 (first Rust core integration); select migration runs explicitly, not all repository workflow history.
