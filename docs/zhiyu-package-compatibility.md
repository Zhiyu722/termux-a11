# Renamed-prefix package compatibility

The app runs under `com.zhiyu.termux`. The official Termux repository is built
for `com.termux`. Changing a repository identity variable or mirror does not
recompile its binaries. A complete guarantee for every package requires a
repository and dependency set built from source for the new prefix.

## Shared runtime policy

`rust/runtime_environment.rs` is the single environment implementation used by
Android's session/background-command environment bridge, package-manager child
processes, and the login-profile exporter. It provides the legacy HOME/PREFIX
and modern TERMUX__HOME/TERMUX__PREFIX aliases, actual app identity/directories,
a private library search path, host PRoot temporary/loader overrides, and explicit
OpenSSL/Python/curl trust paths. SSL_CERT_FILE and CURL_CA_BUNDLE default to the
bootstrap's etc/tls/cert.pem; SSL_CERT_DIR and OPENSSL_CONF use the same private
TLS directory. Existing custom trust settings (including empty values) remain
unchanged, while settings under the old official app prefix are relocated.
Certificate and hostname verification remain enabled. The bootstrap checker
requires parseable CA trust anchors and OpenSSL configuration on fresh installs.
An offline HTTPS regression exercises the actual Rust exports with Python urllib:
private and custom trust succeed; an untrusted CA and wrong hostname are rejected.
This repairs default trust-path lookup, not network interception, incorrect device
time, or arbitrary third-party applications with their own trust implementations.
Android supplies its actual cache directory to avoid assuming `/data/data` is
always the spelling used by the framework. Existing PID/version metadata is
retained. Failsafe shells skip this policy.

No TERMUX__ROOTFS value is invented: the inspected proot-distro constants use
TERMUX__PREFIX and TERMUX__HOME. This app does not have a virtual Android rootfs.

PRoot needs an executable entry as well as session variables: proot-distro
constructs a clean process environment and drops host overrides. During archive
translation the original ELF is saved beside `bin/proot` as
`bin/.zhiyu-proot-native`, and `bin/proot` becomes the Rust entry. Its final exec
sets PROOT_TMP_DIR, PROOT_LOADER and PROOT_LOADER_32 without replacing the guest
HOME/PREFIX or spawning an extra long-lived process. Both files and the migration
marker are part of the rewritten archive, so dpkg tracks their lifecycle.
App upgrades also migrate an already installed PRoot; later package upgrades
repeat the same transformation. A marker allows app upgrades to update the entry
without backing up a wrapper as the native program. Interrupted migrations recover
when the saved original or completed entry can be verified byte for byte.

A generic clean-environment launcher is available for diagnostics:

```sh
"$PREFIX/libexec/zhiyu-dpkg" --zhiyu-run command arguments
```

It restores the host runtime environment and execs the command. It does not
translate arbitrary filesystem syscalls or repair every compiled configuration
path. It must not be placed around guest ELF interpreters or every installed
binary: moving Python/Perl or changing `$ORIGIN` can create new failures.

## Audit and source rebuild boundary

```sh
"$PREFIX/libexec/zhiyu-dpkg" --zhiyu-audit-prefix
```

The read-only Rust scan covers bin/lib/libexec/etc/share, streams large files,
checks symlink targets without following directory links, and prints remaining
upstream `/data/data/com.termux/files` references. It excludes byte-identical
copies of the scanner itself. It deliberately avoids home, tmp, downloaded
archives and containers under var/lib. Exit 1 means findings; exit 2 means the
scan failed and must not be treated as clean. A string match is a rebuild
candidate rather than proof that a runtime code path uses it.

The bootstrap and protected APT/dpkg runtimes are already built from source for
the private prefix and checked for old-prefix bytes before inclusion in the APK.
`scripts/prepare-termux-packages-for-zhiyu.py` changes source/patch literals before
compilation. The archive wrapper relocates archive paths, symlinks and small UTF-8
scripts; it intentionally does not resize strings in ELF files. Library-path
injection covers library lookup, not compiled configuration files, raw syscalls,
application-specific data paths or Python bytecode. Such packages and their
matching dependencies need a source build and a coherent custom repository.
Do not set a repository package name to Zhiyu while still serving official
packages, disable signature validation, or create `/data/data/com.termux` links
outside this app's sandbox.

## Host and Linux guest environment boundary

PRoot itself is an Android process and needs the private prefix library path.
Its first Linux guest executable must not inherit the overrides added only to
start that Android process. The Rust wrapper binds a statically linked musl Rust
entry at `/.zhiyu-proot-enter`. This entry restores the caller's guest
LD_LIBRARY_PATH, LD_PRELOAD and PRoot loader/temp variables (including unset and
empty values), then directly execs the original command. It has no ELF dynamic
interpreter and runs before Bash, env or their shared libraries are loaded.
Host TLS trust/configuration paths are likewise removed before entering a
separate guest root, so Ubuntu uses its own trust store; explicit guest paths and
empty values are preserved. The real PRoot regression covers both cases.
Rootless `proot -0` and an explicit `--rootfs=/` preserve the original host
library settings, because their commands still run in the host filesystem.

Only PRoot's host overrides are added by the wrapper; it does not populate a
clean distro environment with the app's TMPDIR or TERMUX metadata.

The wrapper filters entries inside the host prefix and the old official prefix
from LD_LIBRARY_PATH and LD_PRELOAD, including direct launches from a host shell.
It preserves other explicitly supplied guest library settings. It does not
repair unrelated incorrect library paths deliberately supplied by the caller,
or guarantee execution of every foreign-architecture image through QEMU.
A missing static entry stops launch with an actionable error instead of silently
passing the host library environment into the guest.

## Regression coverage

CI tests the shared environment policy and shell quoting, clean PRoot dispatch
without HOME/PREFIX, repeat/interrupted migration, actual dpkg archive installs
and upgrades including PRoot entry/backend ownership, APT's seven-package
recursive transactions and self-upgrades, and all packaged JNI exports.
A real Linux PRoot test, built from the pinned Termux PRoot source release, creates an isolated rootfs with Bash and glibc and
reproduces the original missing libc.so error using a deliberately incompatible
host libtinfo. The same test then requires successful Bash and shebang script
execution through the Rust boundary, exact argument and exit-code preservation,
PATH lookup, original empty/custom library variables, no injected app metadata,
repeated login and migration, and a clear failure for a missing entry asset.
The APK checker verifies the ARM64 entry has no INTERP or NEEDED records.
These host regressions do not replace Android ptrace and target-device distro
login validation; verify actual container login after installing the APK.

## Terminal database paths

The shared Rust runtime policy exports TERMINFO and TERMINFO_DIRS pointing to
`$PREFIX/share/terminfo`, avoiding ncurses' compiled-in official app prefix.
It preserves custom paths, empty values and TERM, and relocates old official
paths entry by entry in search lists. This covers sessions, background commands
and the existing login profile without modifying user shell configuration.
The static PRoot boundary removes host database paths before a separate guest
starts, preserves guest paths and empty values, and retains host settings for
rootless PRoot. CI reproduces missing terminfo with a unique compiled terminal
entry and runs real clear commands both outside and inside a Linux guest.

### PRoot DNS and network diagnosis

PRoot-Distro 5.11.0 writes Google DNS (8.8.8.8 and 8.8.4.4) at container
installation. That resolver file is independent of Android's active network.
The Android API bridge now observes the active network's LinkProperties (including
network switches). Rust validates, deduplicates and atomically saves at most three
addresses to `$PREFIX/etc/zhiyu/network/resolv.conf`. No public DNS is substituted
when Android cannot provide a usable address. Android 5 has no active-network API
and retains its existing behavior.

At the final PRoot invocation, Rust binds this file onto `/etc/resolv.conf` only
for a separate root whose resolver is missing, empty, a systemd 127.0.0.53/.54
stub, or exactly the two upstream Google defaults without extra directives.
Image symlinks are resolved with guest semantics. The image is never modified.
Custom guest resolvers, explicit /etc or resolver binds, unreadable/oversized files
and rootless host commands are preserved. `$PREFIX/etc/zhiyu/resolv.conf` allows an
explicit bridge resolver override; invalid explicit files do not silently fall
back to the Android snapshot. Custom guests with their own DNS are not opted in.

`$PREFIX/libexec/zhiyu-dpkg --zhiyu-network-report` prints the app resolver snapshot
and the presence of core TLS, library and terminal files without credentials.
It does not claim that a domain is reachable. DNS resolution, TCP connectivity,
TLS verification, and access restrictions are separate failure stages. In
particular, inheriting Android DNS does not supply a VPN/proxy or bypass a network's
access restrictions. Host Bionic library paths must not be exported into Ubuntu
as a workaround for a missing Ubuntu command.

Regression coverage includes a real PRoot + glibc getent lookup against a local
UDP DNS fixture, missing/stub resolver paths, preservation of custom DNS and
explicit binds, snapshot refresh, and a Unicode-path Java-to-Rust JNI handoff.
Tests never depend on an external DNS service or access to chatgpt.com.

The same audit also corrected path relocation to require a real app-prefix
boundary (so com.termux-other and unrelated directory names are preserved).
SSL_CERT_DIR is handled as an OpenSSL colon-separated directory list both when
migrating old prefixes and when removing Android-only directories at the guest
boundary. A real HTTPS test verifies trust supplied only through such a migrated
hashed certificate directory; certificate and hostname verification remain on.

### Linux guest command lookup

The static Rust guest entry restores a filtered PATH before the first guest exec.
The bound Android prefix (current app and official com.termux) is removed from
command lookup, so a missing Ubuntu command reports command-not-found instead of
silently executing a Bionic binary with glibc guest loader settings. A PATH made
entirely of host prefix entries falls back to standard Linux command directories.
Custom guest directories and explicit empty entries are preserved. Rootless PRoot
still retains its host PATH and library environment. Existing interactive shells
must exit and log in again after updating; the known proot-distro generated PATH append is removed inside the guest before
login startup, preserving all other generated exports. Symlink and hardlink targets
are not edited. User shell startup files that explicitly
re-add Android commands remain outside this launch-time policy. Install missing
guest tools using the guest package manager, for example apt install nano.

Regression coverage includes a missing command available only in the bound host,
direct first-exec lookup, a native guest counterpart, host-only PATH, custom guest
directories, and real Linux nano/curl/python3/ls with poisoned host libraries.


## Paused processes and terminal protocol ownership

The Rust PTY waiter requests stopped/continued notifications, retries EINTR, and reports completion only for WIFEXITED or WIFSIGNALED. Stop/continue never reaches ptyFinish or Java session cleanup. A genuine shell exit 147 remains exit 147: its cause must be investigated in the shell/launcher, rather than hidden as a stop notification. The PRoot wrapper and static guest entry use exec, preserving the PID rather than adding a shell wait or set -e layer. PRoot's --kill-on-exit remains enabled; only real PRoot termination should trigger it.

Input protocol ownership follows the kernel PTY foreground process group in Rust. Returning to an existing shell restores that shell's mouse, cursor/keypad, focus, SGR mouse and bracketed-paste modes; fg restores a stopped job's saved modes. Activity resume and reattachment to the same foreground group preserve the live program's state, parser, alternate screen and scrollback, and reapply the actual PTY dimensions. Output and protocol-dependent input synchronize foreground ownership. Missing PTY state leaves protocols unchanged. Saved job states are bounded to 32 groups. Programs that do not change process groups must restore their own terminal protocols; arbitrary custom shell scripts with set -e and wait require separate inspection.

Regression coverage uses real interactive Bash PTYs and the wrapper/native PRoot/static guest entry chain, freezing and resuming the process group three times, checking waiter liveness, queued input, PID/PTY identity, terminal size and a real exit 147. Native Bash additionally checks stopped foreground jobs with fg. It supplements existing signal termination/EINTR tests. These Linux tests do not establish behavior for every Android vendor freezer implementation.

An OEM freezing the entire app process group stops computation while frozen. Keeping the session alive across stop/continue does not provide freeze exemption or continued background computation. Such execution requires a vendor per-app exemption or an independently verified external service; tmux is not the application fix.

Audit references: proot-distro v5.11.0 session_runtime.py executes the foreground PRoot with execvpe; the detached daemonization waitpid is outside the normal interactive login path. Its session_signals.py explicitly excludes STOP/CONT/TSTP/TTIN/TTOU from teardown signals. The pinned native PRoot 313522956f1b189a231ae26e06b345c323eb8f44 tracee/event.c distinguishes WIFEXITED, WIFSIGNALED and WIFSTOPPED; it retries interrupted waitpid, and 128+WTERMSIG is assigned only in the signaled branch. No unconditional WEXITSTATUS or shell set -e/wait layer was found in these foreground paths. OEM-specific real exit 147 still needs the actual launch/session log if it recurs; this patch does not invent a stopped event from that numeric exit code.

Known separate PRoot limitation: the pinned upstream native PRoot automatically resumes an individually stopped guest child under its legacy ptrace stop handling. The real interactive probe reproduced `fg: job has terminated` after the child resumed and completed; the outer Bash/PRoot session stayed alive. Binding /dev and /proc did not change that result. This patch does not fix native PRoot guest job-control semantics. Keep the exact failing probe available by running `sudo env ZHIYU_TEST_PROOT_PATH="$PWD/proot-ci/src/proot" ZHIYU_TEST_PROOT_JOB_CONTROL=1 python3 scripts/test-proot-guest.py`. The default full-chain regression tests stopping/resuming the complete PRoot session process group, which is the app-freeze path; native interactive Bash job control is tested separately and remains a required passing check.
