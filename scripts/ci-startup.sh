#!/usr/bin/env bash
# Runs in dedicated, disposable checkout directories. Never publish these test APKs.
set -euo pipefail
[[ "$GITHUB_ACTIONS" == true && "$GITHUB_JOB" == startup ]]
cd "$GITHUB_WORKSPACE"
image='system-images;android-30;google_apis;x86_64'
ndk_version=$(sed -n 's/^ndkVersion=//p' candidate/gradle.properties)
export PATH="$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"
export ANDROID_SERIAL=emulator-5554
export ANDROID_AVD_HOME="$RUNNER_TEMP/startup-avd"

case "$1" in
    prepare)
        if [[ ! -w /dev/kvm ]]; then
            sudo chown "$USER" /dev/kvm
        fi
        sdkmanager --install "ndk;$ndk_version" emulator platform-tools "$image"
        mkdir -p "$ANDROID_AVD_HOME"
        avdmanager create avd --force --name startup --package "$image" \
            --path "$ANDROID_AVD_HOME/startup.avd" --device pixel_2 <<<no
        # The SDK tools and emulator may use different default AVD registry directories.
        test -s "$ANDROID_AVD_HOME/startup.avd/config.ini"
        printf 'avd.ini.encoding=UTF-8\npath=%s/startup.avd\ntarget=android-30\n' \
            "$ANDROID_AVD_HOME" > "$ANDROID_AVD_HOME/startup.ini"
        emulator -list-avds | grep -x startup
        rustup toolchain install 1.85.1 --profile minimal --target x86_64-linux-android
        ;;
    baseline|candidate)
        export TERMUX_CUSTOM_BOOTSTRAP_DIR="$RUNNER_TEMP/startup-fixture"
        export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$ANDROID_HOME/ndk/$ndk_version/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android24-clang"
        export CARGO_TARGET_DIR="$RUNNER_TEMP/startup-target-$1"
        python3 candidate/scripts/ci-startup.py instrument "$1"
        cd "$1"
        cargo +1.85.1 build --locked --manifest-path rust/termux-core/Cargo.toml --release --target x86_64-linux-android
        install -Dm755 "$CARGO_TARGET_DIR/x86_64-linux-android/release/libtermux.so" rust/android/x86_64/libtermux.so
        ./gradlew :app:assembleDebug --max-workers=2 --stacktrace
        cp app/build/outputs/apk/debug/*.apk "$RUNNER_TEMP/$1.apk"
        ;;
    measure)
        emulator -avd startup -port 5554 -no-window -no-audio -no-snapshot -no-boot-anim \
            -accel on -gpu swiftshader -cores 2 -memory 2048 > "$RUNNER_TEMP/emulator.log" 2>&1 &
        emulator_pid=$!
        trap 'kill "$emulator_pid" 2>/dev/null || true' EXIT
        if ! python3 -u candidate/scripts/ci-startup.py measure; then
            tail -80 "$RUNNER_TEMP/emulator.log"
            # Filter before taking the tail; unrelated system messages can
            # otherwise hide the first PTY error by the time the probe times out.
            timeout 10 adb logcat -d -b main -b system -b crash |
                grep -Ei 'StartupProbe|termux|AndroidRuntime|Fatal signal|UnsatisfiedLinkError' | tail -120 || true
            timeout 10 adb shell dumpsys window windows | grep -E 'mCurrentFocus|mFocusedApp' || true
            timeout 10 adb shell uiautomator dump /data/local/tmp/startup-failure.xml &&
                timeout 10 adb shell cat /data/local/tmp/startup-failure.xml | head -c 3000 || true
            exit 1
        fi
        ;;
    *) exit 2 ;;
esac
