//! Preserve PRoot options while placing a static environment boundary before the guest.
use std::{ffi::OsString, path::Path};

pub const GUEST_ENTRY: &str = "/.zhiyu-proot-enter";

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
