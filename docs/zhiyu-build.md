# com.zhiyu.termux ARM64 build

The Android application ID is `com.zhiyu.termux`; Java/JNI namespaces stay
`com.termux` so upstream components and native bindings remain compatible.
The app data and command prefix are `/data/data/com.zhiyu.termux/files` and
`/data/data/com.zhiyu.termux/files/usr`.

The official bootstrap is incompatible with this prefix. The local ARM64 build
rebuilds bootstrap packages from pinned termux-packages sources.
It then verifies SHA256SUMS and builds/tests the APK with Java 17.

To reproduce locally with Java 17, Android SDK/NDK and Linux build dependencies:

1. Clone termux/termux-packages at 4f7f86a4159a3f1b90ab839f8cd9be8c301138a5
   into termux-packages next to app/.
2. On ARM64 Ubuntu, install native LLVM/Clang 21 and run
   `python3 scripts/prepare-arm64-ndk.py "$NDK"`. Set NDK to the extracted NDK 29
   directory, then run scripts/build-zhiyu-bootstrap.sh locally.
3. Set TERMUX_CUSTOM_BOOTSTRAP_DIR to the absolute custom-bootstrap directory.
4. Run ./gradlew :terminal-emulator:testDebugUnitTest :app:assembleDebug.

On this ARM64 PRoot host, run builds with `PATH=/usr/bin:/bin` and
`JAVA_HOME=/usr/lib/jvm/java-17-openjdk-arm64`. The local Android resource
compiler wrapper is supplied with
`-Pandroid.aapt2FromMavenOverride=/opt/android-sdk/native-tools/aapt2`.
The wrapper invokes the host Termux aapt2 and sets its library path only for
that process. A fresh ARM64 Linux host must provide a compatible native aapt2.

The bootstrap preparation uses native CMake, Ninja and an elf-cleaner built
from pinned sources. GNU downloads use a mirror while retaining upstream
SHA256 checks. The Android SELinux source mirror is checked against commit
`1cbcdf624c248c66cd6153311d3e681ba1f9ff2a` before caching an unpatched archive.
Builds preserve the current host's `/data/data` directories; only the custom
package prefix is used for installation staging.

Packages installed afterwards must also be built for this custom prefix;
ordinary com.termux binary repositories are incompatible. New installations
leave sources.list commented out instead of installing incompatible binaries;
configure a repository built for this prefix before installing additional packages. The original Termux
and its plugins use a separate application ID and data directory. Existing data
is not automatically migrated.

The service only deletes temporary files and resets shell counters on explicit
Exit, preserving files used by live tasks during service recreation. Android or
OEM SIGKILL cannot be prevented or reversed by START_STICKY or a wake lock;
this change does not claim to restore killed shell processes.

Surviving sessions/tasks transfer completion callbacks to a recreated service.
Automatic wake locks only count running terminal processes; a finished transcript
kept on screen no longer holds the CPU/Wi-Fi awake. Both visible and background
terminal clients notify the service when their process exits.

The native wait loop retries EINTR and checks waitpid failure before reading its
status. A host regression test covers a normal exit, a real SIGKILL, interrupted
waiting, and an invalid child PID. It exercises the actual JNI C implementation.
