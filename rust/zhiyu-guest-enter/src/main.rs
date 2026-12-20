//! Static Linux entry: remove the host linker's overrides before the FIRST guest exec.
//! Must be linked with musl/crt-static: a dynamically linked cleaner can fail before main.
use std::{env, ffi::{OsStr, OsString}, io, os::unix::process::CommandExt, process::Command};

mod profile;

const HOST_OVERRIDES: &[&str] = &["PATH", "LD_LIBRARY_PATH", "LD_PRELOAD", "PROOT_TMP_DIR", "PROOT_LOADER", "PROOT_LOADER_32", "SSL_CERT_FILE", "SSL_CERT_DIR", "CURL_CA_BUNDLE", "OPENSSL_CONF", "TERMINFO", "TERMINFO_DIRS"];
fn command(args: impl IntoIterator<Item = OsString>) -> io::Result<Command> {
    let mut args = args.into_iter();
    let mut restored = Vec::new();
    let mut host_prefix = None;
    loop {
        match args.next().as_deref() {
            Some(value) if value == OsStr::new("--host-prefix") => {
                host_prefix = Some(args.next().ok_or_else(invalid)?);
            }
            Some(value) if value == OsStr::new("--restore") => {
                let key = args.next().ok_or_else(invalid)?;
                if !HOST_OVERRIDES.iter().any(|name| key == OsStr::new(name)) { return Err(invalid()); }
                restored.push((key, args.next().ok_or_else(invalid)?));
            }
            Some(value) if value == OsStr::new("--") => break,
            _ => return Err(invalid()),
        }
    }
    let executable = args.next().ok_or_else(invalid)?;
    if let Some(prefix) = host_prefix { profile::clean(std::path::Path::new(&prefix))?; }
    let mut command = Command::new(executable);
    command.args(args);
    for key in HOST_OVERRIDES { command.env_remove(key); }
    command.envs(restored);
    Ok(command)
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "expected [--restore NAME VALUE]... -- PROGRAM [ARGS...]")
}
fn main() {
    let error = match command(env::args_os().skip(1)) {
        Ok(mut command) => command.exec(),
        Err(error) => error,
    };
    eprintln!("zhiyu-guest-enter: {error}");
    std::process::exit(if error.kind() == io::ErrorKind::NotFound { 127 } else { 126 });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(values: &[&str]) -> Vec<OsString> { values.iter().map(OsString::from).collect() }
    #[test]
    fn clean_first_guest_exec_and_keep_arguments() {
        let cmd = command(args(&["--", "/bin/bash", "-c", "printf '%s' 'with spaces'"])).unwrap();
        assert_eq!(cmd.get_program(), "/bin/bash");
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), args(&["-c", "printf '%s' 'with spaces'"]));
        assert!(cmd.get_envs().any(|(k,v)| k == "LD_LIBRARY_PATH" && v.is_none()));
        assert!(cmd.get_envs().any(|(k,v)| k == "LD_PRELOAD" && v.is_none()));
        assert!(cmd.get_envs().any(|(k,v)| k == "SSL_CERT_FILE" && v.is_none()));
        assert!(cmd.get_envs().any(|(k,v)| k == "TERMINFO" && v.is_none()));
        assert!(cmd.get_envs().any(|(k,v)| k == "TERMINFO_DIRS" && v.is_none()));
    }
    #[test]
    fn preserve_explicit_guest_overrides_even_empty_or_option_like() {
        let cmd = command(args(&["--restore", "LD_LIBRARY_PATH", "--guest path", "--restore", "LD_PRELOAD", "", "--", "guest-program"])).unwrap();
        assert!(cmd.get_envs().any(|(k,v)| k == "LD_LIBRARY_PATH" && v == Some(OsStr::new("--guest path"))));
        assert!(cmd.get_envs().any(|(k,v)| k == "LD_PRELOAD" && v == Some(OsStr::new(""))));
    }
    #[test]
    fn preserve_explicit_guest_trust_configuration() {
        let cmd = command(args(&["--restore", "SSL_CERT_FILE", "/guest/ca.pem", "--restore", "SSL_CERT_DIR", "", "--", "guest-program"])).unwrap();
        assert!(cmd.get_envs().any(|(k,v)| k == "SSL_CERT_FILE" && v == Some(OsStr::new("/guest/ca.pem"))));
        assert!(cmd.get_envs().any(|(k,v)| k == "SSL_CERT_DIR" && v == Some(OsStr::new(""))));
    }
    #[test]
    fn preserve_explicit_guest_terminal_database_configuration() {
        let cmd = command(args(&["--restore", "TERMINFO", "/guest/db", "--restore", "TERMINFO_DIRS", "", "--", "guest-program"])).unwrap();
        assert!(cmd.get_envs().any(|(k,v)| k == "TERMINFO" && v == Some(OsStr::new("/guest/db"))));
        assert!(cmd.get_envs().any(|(k,v)| k == "TERMINFO_DIRS" && v == Some(OsStr::new(""))));
    }
    #[test]
    fn guest_path_is_set_before_program_lookup() {
        let cmd = command(args(&["--restore", "PATH", "/usr/bin:/bin", "--", "nano", "--version"])).unwrap();
        assert_eq!(cmd.get_program(), "nano");
        assert!(cmd.get_envs().any(|(key, value)| key == "PATH" && value == Some(OsStr::new("/usr/bin:/bin"))));
    }
    #[test]
    fn reject_incomplete_launches() {
        for a in [&[][..], &["--"][..], &["--restore"][..], &["--restore", "UNAPPROVED_VARIABLE", "/wrong"][..], &["unexpected"][..]] {
            assert!(command(args(a)).is_err());
        }
    }
}
