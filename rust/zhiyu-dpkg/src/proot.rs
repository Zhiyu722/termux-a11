//! Preserve PRoot options while placing a static environment boundary before the guest.
use std::{ffi::OsString, os::unix::ffi::{OsStrExt, OsStringExt}, path::Path};

pub const GUEST_ENTRY: &str = "/.zhiyu-proot-enter";

fn host_path(value: &std::ffi::OsStr, prefix: &Path) -> bool {
    let path = Path::new(value);
    if path.starts_with(prefix) || path.starts_with("/data/data/com.termux/files/usr")
        || path.starts_with("/data/user/0/com.termux/files/usr") { return true; }
    let Some(package) = prefix.parent().and_then(Path::parent).and_then(Path::file_name) else { return false; };
    [Path::new("/data/data"), Path::new("/data/user/0")].iter()
        .any(|base| path.starts_with(base.join(package).join("files/usr")))
}

/// Discard host library, trust and terminal database paths, retaining guest
/// overrides and exact empty values. Applies to direct PRoot calls as well as pd.
pub fn guest_override(key: &str, value: OsString, prefix: &Path) -> Option<OsString> {
    if matches!(key, "SSL_CERT_FILE" | "CURL_CA_BUNDLE" | "OPENSSL_CONF" | "TERMINFO") {
        return if host_path(&value, prefix) {
            None
        } else { Some(value) };
    }
    if !matches!(key, "LD_LIBRARY_PATH" | "LD_PRELOAD" | "TERMINFO_DIRS" | "SSL_CERT_DIR" | "PATH") || value.is_empty() { return Some(value); }
    let mut changed = false;
    let parts: Vec<_> = value.as_os_str().as_bytes().split(|byte|
        *byte == b':' || (key == "LD_PRELOAD" && byte.is_ascii_whitespace()))
        .filter(|part| { let remove = host_path(std::ffi::OsStr::from_bytes(part), prefix); changed |= remove; !remove }).collect();
    if !changed { return Some(value); }
    if parts.is_empty() {
        return if key == "PATH" { Some("/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".into()) } else { None };
    }
    Some(OsString::from_vec(parts.join(&b':')))
}

pub fn guest_start(args: &[OsString]) -> Option<usize> {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].to_str()?;
        if !arg.starts_with('-') { return Some(i); }
        match arg {
            "--help" | "--usage" | "-h" | "--version" | "--about" | "-V" | "--shm-helper" => return None,
            "-r" | "-b" | "-m" | "-q" | "-w" | "-v" | "-k" | "-i" | "-R" | "-S" => {
                args.get(i + 1)?;
                i += 2;
            }
            "--kill-on-exit" | "--link2symlink" | "-l" | "--sysvipc" | "--ashmem-memfd" |
            "-H" | "-p" | "-L" | "-0" | "--root-id" => i += 1,
            _ if ["--rootfs=", "--bind=", "--mount=", "--qemu=", "--pwd=", "--cwd=", "--verbose=", "--kernel-release=", "--change-id="].iter().any(|p| arg.starts_with(p)) => i += 1,
            // Let native PRoot diagnose unknown options; do not reinterpret their arguments.
            _ => return None,
        }
    }
    // PRoot defaults to /bin/sh when options do not name an executable.
    if args.is_empty() { None } else { Some(i) }
}

/// A rootless fakeroot invocation still runs Android host executables.
/// Follow the last root option and skip values of unrelated options.
pub fn guest_root(args: &[OsString]) -> Option<&std::ffi::OsStr> {
    let end = guest_start(args)?;
    let mut root = None;
    let mut i = 0;
    while i < end {
        match args[i].to_str().unwrap_or("") {
            "-r" | "-R" | "-S" => { root = args.get(i + 1).map(|s| s.as_os_str()); i += 2; }
            "-b" | "-m" | "-q" | "-w" | "-v" | "-k" | "-i" => i += 2,
            arg => {
                if let Some(value) = arg.strip_prefix("--rootfs=") { root = Some(std::ffi::OsStr::new(value)); }
                i += 1;
            }
        }
    }
    root.filter(|path| Path::new(path) != Path::new("/"))
}

pub fn has_guest_root(args: &[OsString]) -> bool { guest_root(args).is_some() }

/// An explicit guest /etc or resolver bind belongs to the caller.
pub fn resolver_is_bound(args: &[OsString]) -> bool {
    let Some(end) = guest_start(args) else { return true; };
    let mut i = 0;
    while i < end {
        let value = args[i].to_str().unwrap_or("");
        let binding = if value == "-b" || value == "-m" {
            i += 1;
            args.get(i).and_then(|v| v.to_str())
        } else { value.strip_prefix("--bind=").or_else(|| value.strip_prefix("--mount=")) };
        if let Some(binding) = binding {
            let target = binding.split_once(':').map_or(binding, |(_, target)| target)
                .trim_end_matches('!').trim_end_matches('/');
            let mut normalized = std::path::PathBuf::new();
            for part in Path::new(target).components() {
                match part {
                    std::path::Component::ParentDir => { normalized.pop(); }
                    std::path::Component::CurDir => (),
                    other => normalized.push(other.as_os_str()),
                }
            }
            if target.is_empty() || normalized == Path::new("/etc") || normalized == Path::new("/etc/resolv.conf") { return true; }
        }
        // Skip the value of every other option as well: an option-looking cwd
        // must never be mistaken for a user resolver binding.
        if matches!(value, "-r" | "-R" | "-S" | "-q" | "-w" | "-v" | "-k" | "-i") { i += 1; }
        i += 1;
    }
    false
}

pub fn arguments(args: &[OsString], helper: &Path, original: &[(OsString, OsString)]) -> Option<Vec<OsString>> {
    let start = guest_start(args)?;
    let mut out = args[..start].to_vec();
    let mut binding = OsString::from("--bind=");
    binding.push(helper);
    binding.push(":");
    binding.push(GUEST_ENTRY);
    out.push(binding);
    out.push(GUEST_ENTRY.into());
    for (key, value) in original { out.extend(["--restore".into(), key.clone(), value.clone()]); }
    out.push("--".into());
    if start == args.len() { out.push("/bin/sh".into()); }
    else { out.extend_from_slice(&args[start..]); }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn a(values: &[&str]) -> Vec<OsString> { values.iter().map(OsString::from).collect() }
    #[test]
    fn guest_path_never_falls_back_to_android_tools() {
        let prefix = Path::new("/data/data/com.zhiyu.termux/files/usr");
        assert_eq!(guest_override("PATH", "/usr/bin:/data/data/com.zhiyu.termux/files/usr/bin:/bin:/data/data/com.termux/files/usr/bin".into(), prefix), Some("/usr/bin:/bin".into()));
        assert_eq!(guest_override("PATH", "/data/data/com.zhiyu.termux/files/usr/bin".into(), prefix), Some("/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".into()));
        assert_eq!(guest_override("PATH", "/opt/custom/bin::/data/data/com.termux-other/bin".into(), prefix), Some("/opt/custom/bin::/data/data/com.termux-other/bin".into()));
        assert_eq!(guest_override("PATH", "".into(), prefix), Some("".into()));
        assert_eq!(guest_override("PATH", "/data/user/0/com.zhiyu.termux/files/usr/bin:/usr/bin:/data/user/0/com.termux/files/usr/bin".into(), prefix), Some("/usr/bin".into()));
        assert!(guest_override("LD_LIBRARY_PATH", "/data/user/0/com.zhiyu.termux/files/usr/lib".into(), prefix).is_none());
    }
    #[test]
    fn retain_host_environment_without_a_container_root() {
        for args in [a(&["-0", "/bin/env"]), a(&["--rootfs=/", "/bin/env"]),
            a(&["-r", "/guest", "-r", "/", "/bin/env"]),
            a(&["-b", "--rootfs=/guest", "/bin/env"])] {
            assert!(!has_guest_root(&args), "{args:?}");
        }
        for args in [a(&["--rootfs=.", "/bin/bash"]), a(&["-r", "/guest", "/bin/bash"]),
            a(&["-R", "/guest", "/bin/bash"]), a(&["-S", "/guest", "/bin/bash"])] {
            assert!(has_guest_root(&args), "{args:?}");
        }
    }
    #[test]
    fn remove_host_libraries_in_direct_launches_but_keep_guest_values() {
        let prefix = Path::new("/data/data/com.zhiyu.termux/files/usr");
        assert!(guest_override("LD_LIBRARY_PATH", prefix.join("lib").into_os_string(), prefix).is_none());
        assert_eq!(guest_override("LD_LIBRARY_PATH", "/guest/lib:/data/data/com.termux/files/usr/lib:/data/data/com.zhiyu.termux/files/usr/lib".into(), prefix), Some("/guest/lib".into()));
        assert_eq!(guest_override("LD_PRELOAD", "/data/data/com.zhiyu.termux/files/usr/lib/libtermux-exec.so /guest/lib/extra.so".into(), prefix), Some("/guest/lib/extra.so".into()));
        assert_eq!(guest_override("LD_LIBRARY_PATH", "".into(), prefix), Some("".into()));
        assert_eq!(guest_override("LD_LIBRARY_PATH", "/guest/lib::".into(), prefix), Some("/guest/lib::".into()));
        assert!(guest_override("SSL_CERT_FILE", prefix.join("etc/tls/cert.pem").into_os_string(), prefix).is_none());
        assert_eq!(guest_override("SSL_CERT_FILE", "/guest/ca.pem".into(), prefix), Some("/guest/ca.pem".into()));
        assert_eq!(guest_override("SSL_CERT_DIR", "".into(), prefix), Some("".into()));
        assert_eq!(guest_override("PROOT_TMP_DIR", "/custom/tmp".into(), prefix), Some("/custom/tmp".into()));
    }
    #[test]
    fn separate_host_and_guest_trust_directory_lists() {
        let prefix = Path::new("/data/data/com.zhiyu.termux/files/usr");
        assert_eq!(guest_override("SSL_CERT_DIR", "/guest/certs:/data/data/com.zhiyu.termux/files/usr/etc/tls/certs::/data/data/com.termux/files/usr/etc/tls/certs".into(), prefix), Some("/guest/certs:".into()));
        assert!(guest_override("SSL_CERT_DIR", "/data/data/com.termux/files/usr/etc/tls/certs".into(), prefix).is_none());
        assert_eq!(guest_override("SSL_CERT_DIR", "".into(), prefix), Some("".into()));
    }
    #[test]
    fn separate_host_and_guest_terminal_databases() {
        let prefix = Path::new("/data/data/com.zhiyu.termux/files/usr");
        assert!(guest_override("TERMINFO", prefix.join("share/terminfo").into_os_string(), prefix).is_none());
        assert!(guest_override("TERMINFO", "/data/data/com.termux/files/usr/share/terminfo".into(), prefix).is_none());
        assert_eq!(guest_override("TERMINFO", "/guest/db".into(), prefix), Some("/guest/db".into()));
        assert!(guest_override("TERMINFO_DIRS", prefix.join("share/terminfo").into_os_string(), prefix).is_none());
        assert_eq!(guest_override("TERMINFO_DIRS", "/guest/db:/data/data/com.termux/files/usr/share/terminfo::/data/data/com.zhiyu.termux/files/usr/share/terminfo".into(), prefix), Some("/guest/db:".into()));
        assert_eq!(guest_override("TERMINFO_DIRS", "".into(), prefix), Some("".into()));
        assert_eq!(guest_override("TERMINFO", "".into(), prefix), Some("".into()));
    }
    #[test]
    fn preserve_user_resolver_bindings_and_last_root() {
        for args in [a(&["-r", "/guest", "-b", "/custom:/etc/resolv.conf", "/bin/sh"]),
            a(&["--rootfs=/guest", "--bind=/custom:/etc/", "/bin/sh"]),
            a(&["-r", "/guest", "--mount=/etc/resolv.conf", "/bin/sh"]),
            a(&["-r", "/guest", "--bind=/custom:/etc/../etc/./resolv.conf!", "/bin/sh"]) ] {
            assert!(resolver_is_bound(&args));
        }
        assert!(!resolver_is_bound(&a(&["-r", "/guest", "-w", "--bind=/custom:/etc", "/bin/sh"])));
        assert!(has_guest_root(&a(&["-r", "/", "--rootfs=.", "/bin/sh"])));
        assert!(!has_guest_root(&a(&["--rootfs=/guest", "-r", "/", "/bin/sh"])));
    }
    #[test]
    fn handle_pd_options_and_separated_option_values() {
        let args = a(&["--kill-on-exit", "--link2symlink", "--sysvipc", "--kernel-release=Linux with spaces", "-L", "--change-id=0:0", "--rootfs=.", "--cwd=/root", "--bind=/dev", "-b", "/host path:/guest path", "/bin/bash", "-l"]);
        assert_eq!(guest_start(&args), Some(11));
        let out = arguments(&args, Path::new("/host helper"), &[]).unwrap();
        assert_eq!(&out[..11], &args[..11]);
        assert_eq!(&out[11..], &a(&["--bind=/host helper:/.zhiyu-proot-enter", GUEST_ENTRY, "--", "/bin/bash", "-l"]));
    }
    #[test]
    fn preserve_guest_arguments_and_explicit_environment() {
        let out = arguments(&a(&["-r", "/root", "/bin/bash", "-c", "exit 37"]), Path::new("/helper"), &[("LD_LIBRARY_PATH".into(), "/guest/lib".into()), ("LD_PRELOAD".into(), "/guest/lib/custom.so".into())]).unwrap();
        assert_eq!(&out[4..], &a(&["--restore", "LD_LIBRARY_PATH", "/guest/lib", "--restore", "LD_PRELOAD", "/guest/lib/custom.so", "--", "/bin/bash", "-c", "exit 37"]));
    }
    #[test]
    fn preserve_help_internal_helpers_and_native_errors() {
        for args in [&[][..], &["--help"][..], &["--shm-helper"][..], &["--new-option", "/its-value"][..], &["-r"][..]] {
            assert!(arguments(&a(args), Path::new("/helper"), &[]).is_none());
        }
        let out = arguments(&a(&["-r", "/root"]), Path::new("/helper"), &[]).unwrap();
        assert_eq!(out.last().unwrap(), "/bin/sh");
    }
}
