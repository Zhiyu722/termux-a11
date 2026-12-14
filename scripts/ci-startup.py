"""Compare two Termux revisions on one Android 11 emulator in GitHub Actions."""
import hashlib
import os
from pathlib import Path
import re
import shlex
import statistics
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
import zipfile

PKG = 'com.zhiyu.termux'
ACTIVITY = PKG + '/com.termux.app.TermuxActivity'
BUILDS = ('baseline', 'candidate')


def instrument(root):
    # Replace the ABI in disposable checkouts only, with identical instrumentation.
    for module in ('app', 'termux-shared', 'terminal-emulator'):
        gradle = root / module / 'build.gradle'
        source = gradle.read_text()
        if 'arm64-v8a' not in source:
            raise RuntimeError(f'Unexpected ABI configuration in {gradle}')
        gradle.write_text(source.replace('arm64-v8a', 'x86_64'))

    # Never download, unpack or execute a production bootstrap in this job.
    fixture = Path(os.environ['TERMUX_CUSTOM_BOOTSTRAP_DIR'])
    fixture.mkdir(exist_ok=True)
    archive = fixture / 'bootstrap-aarch64.zip'
    with zipfile.ZipFile(archive, 'w') as z:
        z.writestr('ci-only', 'unused startup fixture')
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    (fixture / 'SHA256SUMS').write_text(f'{digest}  {archive.name}\n')
    (fixture / 'package-name.txt').write_text(PKG + '\n')
    (root / 'app/src/main/cpp/bootstrap-x86_64.zip').write_bytes(archive.read_bytes())

    # am start -W can report a black first frame. Also require a real PTY response
    # to have reached the renderer. Only log the first matching frame per process.
    view = root / 'terminal-view/src/main/java/com/termux/view/TerminalView.java'
    source = view.read_text()
    draw = '    @Override\n    protected void onDraw(Canvas canvas) {'
    render = 'mRenderer.render(mEmulator, canvas, mTopRow, sel[0], sel[1], sel[2], sel[3]);'
    if source.count(draw) != 1 or source.count(render) != 1:
        raise RuntimeError('Could not locate the terminal rendering probe points')
    source = source.replace(draw, '    private boolean startupFrameDrawn, startupTextLogged;\n' + draw)
    view.write_text(source.replace(render, render + '''
            if (startupFrameDrawn && !startupTextLogged && getText().toString().contains("ZH_INPUT_OK")) {
                startupTextLogged = true;
                android.util.Log.i("StartupProbe", "round-trip-ok");
            }
            if (!startupFrameDrawn) {
                String visible = getText().toString().trim();
                if (visible.contains("ZH_OK")) {
                    startupFrameDrawn = true;
                    startupTextLogged = false;
                    long took = android.os.SystemClock.elapsedRealtime() - android.os.Process.getStartElapsedRealtime();
                    android.util.Log.i("StartupProbe", "shell-draw=" + took);
                } else if (!startupTextLogged && !visible.isEmpty()) {
                    startupTextLogged = true;
                    android.util.Log.w("StartupProbe", "Unexpected first PTY output: " + visible.substring(0, Math.min(256, visible.length())));
                }
            }'''))


def adb(*args, **kwargs):
    result = subprocess.run(['adb', '-s', 'emulator-5554', *args], text=True,
                            stdout=subprocess.PIPE, timeout=45, **kwargs)
    if result.returncode:
        raise RuntimeError(f'adb {args} failed\n{result.stdout}')
    return result.stdout.strip()


def shell(*args, **kwargs):
    return adb('shell', shlex.join(args), **kwargs)


def await_result(fn, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if value := fn():
            return value
        time.sleep(0.25)
    raise RuntimeError(f'Exceeded {seconds} seconds waiting for {fn.__name__}')


def booted():
    return shell('getprop', 'sys.boot_completed') == '1'


def install(label):
    apk = Path(os.environ['RUNNER_TEMP']) / (label + '.apk')
    # Same package and data path for both builds. Allow swapping an older debug APK.
    if 'Success' not in adb('install', '-r', '-d', '-g', str(apk)):
        raise RuntimeError(f'Failed installing {label}')
    shell('am', 'force-stop', PKG)
    shell('run-as', PKG, 'mkdir', '-p', 'files/home', 'files/usr/bin', 'files/usr/tmp',
          'files/usr/etc/termux', 'shared_prefs')
    shell('run-as', PKG, 'touch', 'files/usr/etc/.zhiyu-prefix-repair-v1')
    # Termux gives non-failsafe sessions only $PREFIX/bin on PATH. Android's
    # printf can be an external applet, so use the mksh builtin echo instead.
    shell('run-as', PKG, '/system/bin/sh', '-c', 'cat > files/usr/bin/login',
          input='#!/system/bin/sh\necho ZH_OK\n[ "$1" = --check ] && exit 0\nexec /system/bin/sh -i\n')
    shell('run-as', PKG, 'chmod', '700', 'files/usr/bin/login')
    shell('run-as', PKG, '/system/bin/sh', '-c', 'cat > files/usr/bin/zhcheck',
          input='#!/system/bin/sh\necho ZH_INPUT_OK\n')
    shell('run-as', PKG, 'chmod', '700', 'files/usr/bin/zhcheck')
    check = shell('run-as', PKG, '/system/bin/sh', '-c',
                  'PATH="$PWD/files/usr/bin" /system/bin/sh files/usr/bin/login --check')
    if check != 'ZH_OK':
        raise RuntimeError(f'{label} login fixture did not print the marker: {check!r}')
    shell('run-as', PKG, '/system/bin/sh', '-c', f'cat > shared_prefs/{PKG}_preferences.xml',
          input='''<map>
              <boolean name="ignore_battery_optimizations_requested" value="true" />
              <boolean name="soft_keyboard_enabled" value="false" />
              <boolean name="show_extra_keys" value="true" />
          </map>''')


def shell_draw():
    logs = adb('logcat', '-d', '-s', 'StartupProbe:I')
    return re.search(r'shell-draw=(\d+)', logs)


def check_controls(label):
    def hierarchy():
        shell('uiautomator', 'dump', '/data/local/tmp/startup.xml')
        return ET.fromstring(shell('cat', '/data/local/tmp/startup.xml'))

    tree = hierarchy()
    keys = {node.get('text'): node.get('bounds') for node in tree.iter('node')}
    if not {'ESC', 'CTRL', '☰', '⎘', '⌨'} <= keys.keys():
        raise RuntimeError(f'{label} missing toolbar keys: {sorted(keys)}')
    # The response cannot be matched by echoing the typed command itself.
    shell('input', 'text', 'zhcheck')
    shell('input', 'keyevent', 'KEYCODE_ENTER')
    def round_trip():
        return 'round-trip-ok' in adb('logcat', '-d', '-s', 'StartupProbe:I')
    await_result(round_trip)
    print(f'{label} PTY input and rendered response verified')
    x1, y1, x2, y2 = map(int, re.findall(r'\d+', keys['☰']))
    shell('input', 'tap', str((x1 + x2) // 2), str((y1 + y2) // 2))
    ids = {node.get('resource-id', '').split('/')[-1] for node in hierarchy().iter('node')}
    missing = {'settings_button', 'terminal_sessions_list', 'toggle_keyboard_button', 'new_session_button'} - ids
    if missing:
        raise RuntimeError(f'{label} missing drawer controls: {sorted(missing)}')
    shell('input', 'keyevent', 'KEYCODE_BACK')
    print(f'{label} toolbar and drawer verified')


def launch(label, warmup=False):
    install(label)
    # DocumentsUI may acquire TermuxDocumentsProvider just after an APK swap,
    # starting the process again between force-stop and the launcher intent.
    # Retry without reinstalling; never include a warm process in either sample.
    for attempt in range(1, 5):
        shell('am', 'force-stop', PKG)
        time.sleep(0.5 * attempt)
        if shell('sh', '-c', f'pidof {PKG} || true'):
            print(f'{label} process restarted before launch, retrying ({attempt}/4)')
            continue
        adb('logcat', '-c')
        result = shell('am', 'start', '-W', '-a', 'android.intent.action.MAIN',
                       '-c', 'android.intent.category.LAUNCHER', '-n', ACTIVITY)
        total = re.search(r'TotalTime:\s*(\d+)', result)
        if 'Status: ok' not in result or not total:
            raise RuntimeError(f'Failed launching {label}\n{result}')
        if 'LaunchState: COLD' in result:
            break
        if not re.search(r'LaunchState: (WARM|HOT)\b', result):
            raise RuntimeError(f'Unknown launch state for {label}\n{result}')
        print(f'Excluded non-cold launch of {label} ({attempt}/4)\n{result}')
    else:
        raise RuntimeError(f'Could not obtain a cold launch of {label} in four attempts')
    try:
        marker = await_result(shell_draw)
    except RuntimeError:
        print(f'{label} cold launch without a rendered PTY marker\n{result}')
        raise
    if warmup:
        check_controls(label)
    if not any(ACTIVITY in line and 'mCurrentFocus=' in line
               for line in shell('dumpsys', 'window', 'windows').splitlines()):
        # Android builds differ in where the focus window is printed.
        focused = shell('dumpsys', 'activity', 'activities')
        if not any(ACTIVITY in line and 'ResumedActivity' in line for line in focused.splitlines()):
            raise RuntimeError(f'{label} did not keep its activity in the foreground')
    return int(total[1]), int(marker[1])


def measure():
    adb('wait-for-device')
    await_result(booted, 180)
    shell('input', 'keyevent', 'KEYCODE_WAKEUP')
    shell('wm', 'dismiss-keyguard')
    for key in ('window_animation_scale', 'transition_animation_scale', 'animator_duration_scale'):
        shell('settings', 'put', 'global', key, '0')
    rows = []
    samples = {label: [] for label in BUILDS}
    for label in BUILDS:
        print(f'{label} warmup (excluded)', launch(label, warmup=True))
    # Alternate which build goes first in each pair, replacing the APK every
    # time. Both builds share the exact same package name, device and app data.
    for pair in range(6):
        for label in (BUILDS if pair % 2 == 0 else BUILDS[::-1]):
            first, ready = launch(label)
            samples[label].append((first, ready))
            row = f'| {pair+1} | {label} | {first} | {ready} |'
            rows.append(row)
            print(row)
    for label in BUILDS:
        first, ready = map(statistics.median, zip(*samples[label]))
        rows.append(f'| Median | {label} | {first} | {ready} |')
    report = '\n'.join([
        '### Android 11 x86_64 debug APK cold launches', '',
        'The emulator uses a minimal system shell. These measurements exclude first install and ARM64 Bash startup.', '',
        '| Pair | Build | Android TotalTime (ms) | Process start to rendered PTY output (ms) |',
        '|---|---|---:|---:|', *rows, ''])
    print(report)
    with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as summary:
        summary.write(report)


if __name__ == '__main__':
    if os.getenv('GITHUB_ACTIONS') != 'true' or os.getenv('ANDROID_SERIAL') != 'emulator-5554':
        raise RuntimeError('Requires the dedicated CI emulator')
    if sys.argv[1] == 'instrument' and sys.argv[2] in BUILDS:
        instrument(Path(sys.argv[2]))
    elif sys.argv[1] == 'measure':
        measure()
    else:
        raise SystemExit('Expected instrument <baseline|candidate> or measure')
