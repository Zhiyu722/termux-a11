# com.zhiyu.termux ARM64 build

The Android application ID is `com.zhiyu.termux`; Java/JNI namespaces stay
`com.termux` so upstream components and native bindings remain compatible.
The app data and command prefix are `/data/data/com.zhiyu.termux/files` and
`/data/data/com.zhiyu.termux/files/usr`.

The official bootstrap is incompatible with this prefix. The Zhiyu ARM64 build
workflow rebuilds bootstrap packages from pinned termux-packages sources.
It then verifies SHA256SUMS and builds/tests the APK with Java 17.

To reproduce on an x86-64 Linux host with Docker and Android SDK/NDK:

1. Clone termux/termux-packages at a70dd8506013f319d698439465770b68515e325e
   into termux-packages next to app/.
2. Run scripts/build-zhiyu-bootstrap.sh.
3. Set TERMUX_CUSTOM_BOOTSTRAP_DIR to the absolute custom-bootstrap directory.
4. Run ./gradlew :terminal-emulator:testDebugUnitTest :app:assembleDebug.

Packages installed afterwards must also be built for this custom prefix;
ordinary com.termux binary repositories are incompatible. The original Termux
and its plugins use a separate application ID and data directory. Existing data
is not automatically migrated.

The service only deletes temporary files and resets shell counters on explicit
Exit, preserving files used by live tasks during service recreation. Android or
OEM SIGKILL cannot be prevented or reversed by START_STICKY or a wake lock;
this change does not claim to restore killed shell processes.
