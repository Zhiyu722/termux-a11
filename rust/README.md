# Rust migration

The Android app uses termux-core for PTY creation, terminal sizing, UTF-8 terminal flags, descriptor ownership and process exit handling. Rust also owns the VT, CSI, OSC and DCS parser, screen modes, terminal cursor and scroll regions, main and alternate screen state, Unicode output dispatch, SGR and palette changes, clipboard and title events, SIXEL parsing, inline image framing, keyboard input, mouse input and termcap responses.

Screen rows, scrollback, reflow, selection, rectangle updates and bitmap cell references are held in bounded Rust-owned screens. Java receives UTF-16 row snapshots with batched character widths for the existing Android renderer and handles platform drawing, image decoding, the input method and UI callbacks. The UTF-8 decoder accepts up to 4096 bytes per call. Process arguments, paths and environment values are converted from Java UTF-16 to standard UTF-8 before execution.

Cargo builds libtermux.so for Linux tests and Android ARM64, including its JNI entry points. GitHub Actions runs the Rust process and terminal tests, cross-compiles the native library for Android, runs the emulator unit tests, checks the packaged JNI symbols and builds the ARM64 APK. Cargo and Gradle intermediates are cached in Actions. Device validation is still needed for Android rendering, keyboard input and end-to-end session behavior.

Build order on a configured Linux CI runner: run cargo build --locked and cargo test --locked with the manifest at rust/termux-core/Cargo.toml, install the aarch64-linux-android Rust target, run scripts/build-rust-core.sh and run the terminal-emulator unit tests with :app:assembleDebug.

Retained process behavior includes PATH executable lookup, explicit environment, working directory, controlling terminal, UTF-8, disabled software flow control, cell dimensions and negative terminating-signal exit codes. Linux tests and successful Android linkage do not replace device validation.

Each session has one Rust PTY pump and a separate child waiter. The pump uses poll and eventfd to handle queued keyboard input and shell output together. Java holds a session ID, so a closed session cannot address a newly opened PTY through a reused system descriptor. Pending input is limited to 16 MiB per session. Oversized writes are rejected as a unit. After the shell exits the reader drains up to 64 KiB of ready output and stops without waiting for a descendant to close the slave.

The optional startup job compares six pairs of cold launches on an Android 11 x86_64 emulator. It checks the time to the first frame and to the first rendered shell response separately. Its temporary shell fixture excludes bootstrap extraction and ARM64 Bash initialization, and it also verifies the toolbar, drawer and a typed command during warmup.
