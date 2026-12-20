#!/usr/bin/env python3
"""Exercise the Rust JNI wait implementation with real interactive PTYs.

No Android app data is used. The controller remains outside the frozen group.
Import run_lifecycle from the real PRoot fixture to exercise the full exec chain.
"""
import ctypes
import errno
import fcntl
import os
from pathlib import Path
import select
import signal
import struct
import threading
import time

library = ctypes.CDLL(str(Path('rust/termux-core/target/debug/libtermux.so').resolve()))
spawn = library.zhiyu_create_subprocess
spawn.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.POINTER(ctypes.c_char_p),
                  ctypes.POINTER(ctypes.c_char_p), ctypes.POINTER(ctypes.c_int),
                  ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int]
spawn.restype = ctypes.c_int
wait = library.zhiyu_wait_for
wait.argtypes = [ctypes.c_int]
wait.restype = ctypes.c_int
resize = library.zhiyu_set_pty_window_size
resize.argtypes = [ctypes.c_int] * 5


def run_lifecycle(program, arguments, environment, cwd, label, *, job_control=True):
    def array(items):
        return (ctypes.c_char_p * (len(items) + 1))(*[os.fsencode(x) for x in items], None)
    pid = ctypes.c_int()
    fd = spawn(os.fsencode(program), os.fsencode(cwd), array([program, *arguments]),
               array([k + '=' + v for k, v in environment.items()]), ctypes.byref(pid), 24, 80, 8, 16)
    assert fd >= 0, label
    fcntl.fcntl(fd, fcntl.F_SETFL, os.O_NONBLOCK)
    exited = threading.Event()
    result = []
    def reaper():
        result.append(wait(pid.value))
        exited.set()
    thread = threading.Thread(target=reaper, daemon=True)
    thread.start()
    output = bytearray()
    def read_until(marker):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if marker in output.splitlines():
                output.clear()
                return
            if select.select([fd], [], [], 0.2)[0]:
                try:
                    data = os.read(fd, 65536)
                except OSError as e:
                    if e.errno in (errno.EAGAIN, errno.EINTR): continue
                    raise AssertionError((label, marker, bytes(output), result)) from e
                if not data: break
                output.extend(data)
            if exited.is_set(): break
        raise AssertionError((label, 'missing output', marker, bytes(output), result))
    def send(text):
        os.write(fd, text.encode())
    try:
        send("printf '\\nREADY\\n'\n")
        read_until(b'READY')
        original_group = os.tcgetpgrp(fd)
        for index in range(3):
            # Android OEM freeze is uncatchable SIGSTOP, not a normal exit.
            os.killpg(pid.value, signal.SIGSTOP)
            deadline = time.monotonic() + 3
            while time.monotonic() < deadline:
                status = Path(f'/proc/{pid.value}/status').read_text()
                if '\nState:\tT' in status: break
                time.sleep(0.01)
            else: raise AssertionError((label, 'group failed to stop', status))
            assert not exited.wait(0.15), (label, 'stop falsely reported as exit', result)
            resize(fd, 35 + index, 100 + index, 9, 18)
            send(f"printf '\\nAFTER_{index}\\n'\n")
            assert not exited.is_set()
            os.killpg(pid.value, signal.SIGCONT)
            read_until(f'AFTER_{index}'.encode())
            assert os.tcgetpgrp(fd) == original_group
            rows, cols, _, _ = struct.unpack('HHHH', fcntl.ioctl(fd, 0x5413, b'\0' * 8))
            assert (rows, cols) == (35 + index, 100 + index)
        if job_control:
            # Stop a foreground job: interactive Bash must stay alive and allow fg.
            send("/bin/bash -c 'kill -STOP $$; printf \"\\nJOB_RESUMED\\n\"'\n")
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                if select.select([fd], [], [], 0.2)[0]: output.extend(os.read(fd, 65536))
                if b'Stopped' in output: break
            else: raise AssertionError((label, 'job did not stop', bytes(output)))
            assert not exited.is_set(), (label, 'outer shell exited on stopped job', result)
            output.clear()
            send('jobs -l; fg\n')
            read_until(b'JOB_RESUMED')
        # 147 can also be a REAL exit code. It must not become an eternal wait.
        send('exit 147\n')
        assert exited.wait(8), (label, 'actual exit not reported')
        assert result == [147], (label, result)
        jobs = ', stopped job/fg' if job_control else ''
        print(f'PASS: {label}: SIGSTOP/SIGCONT x3, same PID/PTY, queued input, resize{jobs}, actual exit 147', flush=True)
    finally:
        if not exited.is_set():
            try: os.killpg(pid.value, signal.SIGCONT)
            except ProcessLookupError: pass
            try: os.killpg(pid.value, signal.SIGKILL)
            except ProcessLookupError: pass
        thread.join(timeout=5)
        os.close(fd)


if __name__ == '__main__':
    run_lifecycle('/bin/bash', ['--noprofile', '--norc', '-i'],
                  {'PATH': '/usr/bin:/bin', 'HOME': '/tmp', 'TERM': 'xterm-256color', 'PS1': 'test> '},
                  '/tmp', 'native interactive Bash')
