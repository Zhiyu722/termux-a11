//! dpkg compatibility wrapper for the renamed Termux application.
#[path = "../../runtime_environment.rs"]
mod runtime_environment;
mod compatibility;
#[path = "../../network.rs"]
mod network;
mod proot;
use std::os::unix::process::CommandExt;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::{SystemTime, UNIX_EPOCH};

const OLD_ROOT: &str = "/data/data/com.termux";
const DEFAULT_NEW_ROOT: &str = "/data/data/com.zhiyu.termux";
const MAINTAINER_SCRIPTS: [&str; 4] = ["preinst", "postinst", "prerm", "postrm"];

fn main() {
    let code = match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("zhiyu-dpkg: {error}");
            2
        }
    };
    std::process::exit(code);
}

struct TransactionDirectory(PathBuf);

impl Drop for TransactionDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run() -> io::Result<i32> {
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--zhiyu-print-environment")) {
        let entries = env::vars_os().filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?))).collect();
        print!("{}", runtime_environment::shell_exports(&runtime_environment::normalize(entries)));
        return Ok(0);
    }
    let prefix = env::var_os("TERMUX_PREFIX")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/data/data/com.zhiyu.termux/files/usr"));
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--zhiyu-network-snapshot")) {
        let addresses: Vec<String> = env::args().skip(2).collect();
        network::save_android_dns(&prefix, &addresses)?;
        return Ok(0);
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--zhiyu-network-report")) {
        println!("PREFIX={}", prefix.display());
        for name in ["etc/zhiyu/resolv.conf", "etc/zhiyu/network/resolv.conf"] {
            let path = prefix.join(name);
            match network::read_config(&path) {
                Ok(text) => println!("{}:\n{}", path.display(), text),
                Err(error) => println!("{}: {}", path.display(), error),
            }
        }
        for (directory, nested) in [("var/lib/proot-distro/containers", true), ("var/lib/proot-distro/installed-rootfs", false)] {
            if let Ok(containers) = fs::read_dir(prefix.join(directory)) {
                for entry in containers.take(32).flatten() {
                    let root = if nested { entry.path().join("rootfs") } else { entry.path() };
                    if !root.is_dir() { continue; }
                    let resolver = network::guest_resolver(&root);
                    println!("container {:?}: {}", entry.file_name(), match resolver {
                        Ok(text) => format!("bridge eligible={}\n{}", network::needs_bridge(text.as_deref()), text.unwrap_or_else(|| "[resolver missing]".into())),
                        Err(error) => error.to_string(),
                    });
                }
            }
        }
        for name in ["etc/tls/cert.pem", "lib/libz.so.1", "lib/libandroid-support.so", "share/terminfo/x/xterm-256color"] {
            println!("{}: {}", name, if prefix.join(name).is_file() { "present" } else { "missing" });
        }
        return Ok(0);
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--zhiyu-audit-prefix")) {
        // Limit the inventory to package runtime directories: never walk home, tmp or distro rootfses.
        let mut count = 0;
        let own = fs::read(prefix.join("libexec/zhiyu-dpkg")).ok();
        for name in ["bin", "lib", "libexec", "etc", "share"] {
            let directory = prefix.join(name);
            if !directory.is_dir() { continue; }
            for (path, kind) in compatibility::audit(&directory)? {
                // The wrapper necessarily contains the pattern searched by this scanner.
                // Exclude only byte-identical copies, not arbitrary binaries with familiar names.
                if let Some(ref own) = own {
                    let file = directory.join(&path);
                    if fs::metadata(&file)?.len() == own.len() as u64 && fs::read(&file)? == *own { continue; }
                }
                println!("{kind}\t{name}/{path}");
                count += 1;
            }
        }
        eprintln!("{count} file(s) contain the upstream prefix. A match is a rebuild candidate, not proof of a runtime failure.");
        return Ok(if count == 0 { 0 } else { 1 });
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--zhiyu-run")) {
        let mut args = env::args_os().skip(2);
        let executable = args.next().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "--zhiyu-run requires a command"))?;
        let mut command = Command::new(executable);
        command.args(args);
        set_library_environment(&mut command, &prefix);
        return Err(command.exec());
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--zhiyu-repair-runtime")) {
        repair_installed_proot(&prefix)?;
        return Ok(0);
    }
    let entry = env::args_os().next().and_then(|p| Path::new(&p).file_name().map(OsString::from));
    if let Some(name) = entry.as_deref().and_then(|n| n.to_str()) {
        if name == "proot" {
            // proot-distro deliberately creates a clean child environment. Restore host
            // loader/tmp paths at this final exec boundary, independently of login profiles.
            let backend = prefix.join("bin/.zhiyu-proot-native");
            let mut command = Command::new(&backend);
            command.arg0(env::args_os().next().unwrap_or_else(|| "proot".into()));
            let args: Vec<OsString> = env::args_os().skip(1).collect();
            let helper = prefix.join("libexec/zhiyu-guest-enter");
            const HOST_OVERRIDES: [&str; 12] = ["PATH", "LD_LIBRARY_PATH", "LD_PRELOAD", "PROOT_TMP_DIR", "PROOT_LOADER", "PROOT_LOADER_32", "SSL_CERT_FILE", "SSL_CERT_DIR", "CURL_CA_BUNDLE", "OPENSSL_CONF", "TERMINFO", "TERMINFO_DIRS"];
            let separate_root = proot::has_guest_root(&args);
            let original: Vec<_> = HOST_OVERRIDES.iter().filter_map(|key|
                env::var_os(key).and_then(|value| if separate_root {
                    proot::guest_override(key, value, &prefix)
                } else { Some(value) })
                    .map(|value| (OsString::from(key), value))).collect();
            let guest_args = proot::arguments(&args, &helper, &original);
            if let Some(mut args) = guest_args {
                if separate_root {
                    let index = proot::guest_start(&args).unwrap() + 1;
                    args.splice(index..index, [OsString::from("--host-prefix"), prefix.as_os_str().to_owned()]);
                }
                if !proot::resolver_is_bound(&args) {
                    if let (Some(root), Some(source)) = (proot::guest_root(&args), network::resolver_source(&prefix)) {
                        // Reading the image is conservative: permission errors, loops,
                        // custom DNS and explicit binds never trigger an override.
                        if network::guest_resolver(Path::new(root)).ok()
                            .is_some_and(|text| network::needs_bridge(text.as_deref())) {
                            let index = proot::guest_start(&args).unwrap();
                            args.insert(index, format!("--bind={}:{}", source.display(), "/etc/resolv.conf").into());
                        }
                    }
                }
                if !helper.is_file() {
                    return Err(io::Error::new(io::ErrorKind::NotFound,
                        "static guest entry missing; reopen the updated app to restore its runtime"));
                }
                command.args(args);
            } else { command.args(args); }
            // PRoot is a host process. Only its loader/tmp overrides belong here;
            // adding the full app environment would leak TMPDIR/TERMUX_* into guests.
            let mut host = env::vars_os().filter_map(|(key, value)|
                Some((key.into_string().ok()?, value.into_string().ok()?)))
                .collect::<std::collections::BTreeMap<_, _>>();
            host.insert("PREFIX".into(), prefix.to_string_lossy().into_owned());
            let host = runtime_environment::normalize(host);
            for key in ["PROOT_TMP_DIR", "PROOT_LOADER", "PROOT_LOADER_32"] {
                if let Some(value) = host.get(key) { command.env(key, value); }
            }
            command.env("LD_LIBRARY_PATH", prefix.join("lib"));
            command.env_remove("LD_PRELOAD");
            return Err(command.exec());
        }
        if is_apt_entry(name) {
            restore_private_runtime(&prefix)?;
            let backend = prefix.join("libexec/zhiyu-private-runtime/bin").join(name);
            let mut command = Command::new(backend);
            command.args(env::args_os().skip(1));
            // Enforce the translation entry even if an old user apt.conf
            // still points directly at the native backend.
            command.arg("-o").arg(format!("Dir::Bin::dpkg={}",
                prefix.join("libexec/zhiyu-dpkg").display()));
            set_library_environment(&mut command, &prefix);
            return Ok(command.status()?.code().unwrap_or(1));
        }
    }
    let new_root = env::var("TERMUX_PRIVATE_ROOT").unwrap_or_else(|_| {
        prefix
            .parent()
            .and_then(Path::parent)
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|| DEFAULT_NEW_ROOT.to_owned())
    });
    let dpkg = env::var_os("ZHIYU_DPKG_REAL")
        .map(PathBuf::from)
        .unwrap_or_else(|| prefix.join("libexec/zhiyu-private-tools/dpkg"));
    let dpkg_deb = env::var_os("ZHIYU_DPKG_DEB")
        .map(PathBuf::from)
        .unwrap_or_else(|| prefix.join("libexec/zhiyu-private-tools/dpkg-deb"));

    let input_args: Vec<OsString> = env::args_os().skip(1).collect();
    if input_args.is_empty() {
        let status = invoke_dpkg(&dpkg, &[], &prefix)?;
        return Ok(status.code().unwrap_or(1));
    }

    let transaction = TransactionDirectory(unique_temp_root()?);
    let temp_root = &transaction.0;
    let mut rewritten_args = Vec::with_capacity(input_args.len());
    let mut package_index = 0usize;
    let recursive = input_args.iter().any(|arg| arg == "--recursive" || arg == "-R");
    let mut option_value = false;
    let mut options_ended = false;

    for (index, arg) in input_args.iter().enumerate() {
        if option_value {
            rewritten_args.push(arg.clone());
            option_value = false;
            continue;
        }
        if !options_ended && arg == "--" {
            options_ended = true;
            rewritten_args.push(arg.clone());
            continue;
        }
        if !options_ended && arg.to_string_lossy().starts_with('-') {
            option_value = option_takes_value(arg);
        } else if recursive && Path::new(arg).is_dir() {
            // APT batches installations as --unpack --recursive DIRECTORY.
            // Those arguments have no .deb suffix: the native dpkg must never
            // receive the original directory containing untranslated archives.
            // Keep a directory argument to preserve ordering and avoid ARG_MAX.
            let output = temp_root.join(format!("recursive-{index}"));
            rewrite_recursive_directory(&dpkg_deb, Path::new(arg), &output,
                temp_root, &new_root, &prefix, &mut package_index, &mut Vec::new())?;
            rewritten_args.push(output.into_os_string());
            continue;
        }

        let package_path = match package_argument(arg) {
            Some(path) => path,
            None => {
                rewritten_args.push(arg.clone());
                continue;
            }
        };
        let package = PathBuf::from(&package_path);
        if !package.is_file() || !package_contains_old_root(&dpkg_deb, &package, &prefix)? {
            rewritten_args.push(arg.clone());
            continue;
        }
        fs::create_dir_all(&temp_root)?;
        let output = temp_root.join(format!("rewritten-{}.deb", package_index));
        package_index += 1;
        rewrite_package(&dpkg_deb, &package, &output, &temp_root, &new_root, &prefix)?;
        rewritten_args.push(replace_package_argument(arg, &output));
    }

    let status = invoke_dpkg(&dpkg, &rewritten_args, &prefix)?;
    // Upgrading the official dpkg package replaces bin/dpkg and its helpers
    // with ELF files compiled for com.termux. Restore our source-built tools
    // even when the package transaction failed, before the next apt invocation.
    restore_private_tools(&prefix)?;
    restore_private_runtime(&prefix)?;
    Ok(status.code().unwrap_or(1))
}

fn unique_temp_root() -> io::Result<PathBuf> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let root = env::var_os("TMPDIR").map(PathBuf::from).unwrap_or_else(env::temp_dir);
    let path = root.join(format!("zhiyu-dpkg-{}-{}", std::process::id(), stamp));
    fs::create_dir(&path)?;
    Ok(path)
}

fn option_takes_value(arg: &OsString) -> bool {
    matches!(arg.to_str(), Some("--pre-invoke" | "--post-invoke" | "--path-exclude"
        | "--path-include" | "--verify-format" | "--status-logger" | "--status-fd"
        | "--log" | "--root" | "--abort-after" | "--admindir" | "--instdir"
        | "--ignore-depends" | "--debug" | "-D"))
}

#[allow(clippy::too_many_arguments)]
fn rewrite_recursive_directory(
    dpkg_deb: &Path, input: &Path, output: &Path, temp_root: &Path,
    new_root: &str, prefix: &Path, package_index: &mut usize,
    ancestors: &mut Vec<PathBuf>,
) -> io::Result<()> {
    let canonical = fs::canonicalize(input)?;
    if ancestors.contains(&canonical) || ancestors.len() >= 128 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput,
            format!("recursive package directory contains a loop or is too deep: {}", input.display())));
    }
    ancestors.push(canonical);
    fs::create_dir(output)?;
    let mut entries = fs::read_dir(input)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let destination = output.join(entry.file_name());
        let metadata = fs::metadata(&path)?;
        if metadata.is_dir() {
            rewrite_recursive_directory(dpkg_deb, &path, &destination,
                temp_root, new_root, prefix, package_index, ancestors)?;
        } else if metadata.is_file() && path.extension().map(|ext| ext == "deb").unwrap_or(false) {
            let archive = if package_contains_old_root(dpkg_deb, &path, prefix)? {
                let rewritten = temp_root.join(format!("rewritten-{}.deb", *package_index));
                *package_index += 1;
                rewrite_package(dpkg_deb, &path, &rewritten, temp_root, new_root, prefix)?;
                rewritten
            } else {
                fs::canonicalize(&path)?
            };
            symlink(fs::canonicalize(archive)?, destination)?;
        }
    }
    ancestors.pop();
    Ok(())
}

fn package_argument(arg: &OsString) -> Option<OsString> {
    let text = arg.to_string_lossy();
    if let Some((option, value)) = text.split_once('=') {
        if matches!(option, "--install" | "--unpack") && value.ends_with(".deb") {
            return Some(OsString::from(value));
        }
        return None;
    }
    text.ends_with(".deb").then(|| arg.clone())
}

fn replace_package_argument(original: &OsString, replacement: &Path) -> OsString {
    let text = original.to_string_lossy();
    if let Some((option, _)) = text.split_once('=') {
        return OsString::from(format!("{}={}", option, replacement.display()));
    }
    replacement.as_os_str().to_owned()
}

fn package_contains_old_root(dpkg_deb: &Path, package: &Path, prefix: &Path) -> io::Result<bool> {
    let output = command(
        dpkg_deb,
        &[OsString::from("-c"), package.as_os_str().to_owned()],
        prefix,
    )?;
    if !output.status.success() {
        return Err(io::Error::new(io::ErrorKind::Other,
            format!("cannot inspect {}: {}", package.display(),
                String::from_utf8_lossy(&output.stderr))));
    }
    let listing = String::from_utf8_lossy(&output.stdout);
    Ok(listing.contains("/data/data/com.termux/")
        || listing.contains("data/data/com.termux/")
        || listing.split_whitespace().any(|word|
            word.trim_start_matches("./") == "data/data/com.termux"))
}

fn rewrite_package(
    dpkg_deb: &Path,
    package: &Path,
    output: &Path,
    temp_root: &Path,
    new_root: &str,
    prefix: &Path,
) -> io::Result<()> {
    let package_name = output
        .file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "package".to_owned());
    let package_root = temp_root.join(format!("package-{package_name}"));
    let data = package_root.join("data");
    let control = package_root.join("control");
    fs::create_dir_all(&data)?;
    fs::create_dir_all(&control)?;

    run_checked(
        dpkg_deb,
        &[OsString::from("-x"), package.as_os_str().to_owned(), data.as_os_str().to_owned()],
        prefix,
    )?;
    run_checked(
        dpkg_deb,
        &[OsString::from("-e"), package.as_os_str().to_owned(), control.as_os_str().to_owned()],
        prefix,
    )?;

    let old_relative = OLD_ROOT.trim_start_matches('/');
    let new_relative = new_root.trim_start_matches('/');
    let old_dir = data.join(old_relative);
    let new_dir = data.join(new_relative);
    if old_dir.exists() {
        move_or_merge(&old_dir, &new_dir)?;
    }

    rewrite_tree(&data, new_root)?;
    rewrite_tree(&control, new_root)?;
    protect_package_tools(&data, prefix)?;
    protect_package_runtime(&data, prefix)?;
    wrap_package_proot(&data, prefix)?;
    // Rewritten paths and protected tools invalidate the upstream checksums.
    // Let dpkg compute checksums from the actual unpacked payload instead.
    let checksums = control.join("md5sums");
    if checksums.is_file() {
        fs::remove_file(checksums)?;
    }
    for script in MAINTAINER_SCRIPTS {
        let path = control.join(script);
        if path.is_file() {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
    }

    let debian = data.join("DEBIAN");
    if debian.exists() {
        fs::remove_dir_all(&debian)?;
    }
    fs::rename(&control, &debian)?;
    let first_args = [
        OsString::from("-b"),
        OsString::from("--root-owner-group"),
        data.as_os_str().to_owned(),
        output.as_os_str().to_owned(),
    ];
    let mut build_command = Command::new(dpkg_deb);
    build_command.args(&first_args);
    set_library_environment(&mut build_command, prefix);
    let built = build_command.status();
    match built {
        Ok(status) if status.success() => validate_rewritten_package(dpkg_deb, output, prefix),
        Ok(_) => {
            run_checked(dpkg_deb,
                &[OsString::from("-b"), data.as_os_str().to_owned(), output.as_os_str().to_owned()],
                prefix)?;
            validate_rewritten_package(dpkg_deb, output, prefix)
        },
        Err(error) => Err(error),
    }
}

fn validate_rewritten_package(dpkg_deb: &Path, package: &Path, prefix: &Path) -> io::Result<()> {
    if package_contains_old_root(dpkg_deb, package, prefix)? {
        return Err(io::Error::new(io::ErrorKind::InvalidData,
            "rewritten archive still contains the official app directory; refusing to unpack"));
    }
    Ok(())
}

fn is_apt_entry(name: &str) -> bool {
    matches!(name, "apt" | "apt-get" | "apt-cache" | "apt-config" | "apt-mark" | "apt-ftparchive")
}

fn runtime_entries(prefix: &Path) -> io::Result<Vec<PathBuf>> {
    let manifest = prefix.join("libexec/zhiyu-private-runtime/manifest");
    let contents = match fs::read_to_string(manifest) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    contents.lines().map(|line| {
        let path = Path::new(line);
        if path.as_os_str().is_empty() || path.components().any(|c|
            !matches!(c, std::path::Component::Normal(_))) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid private runtime path"));
        }
        Ok(path.to_path_buf())
    }).collect()
}

fn runtime_source(prefix: &Path, relative: &Path) -> PathBuf {
    if relative.parent() == Some(Path::new("bin")) &&
        relative.file_name().and_then(|s| s.to_str()).map(is_apt_entry).unwrap_or(false) {
        prefix.join("libexec/zhiyu-dpkg")
    } else {
        prefix.join("libexec/zhiyu-private-runtime").join(relative)
    }
}

fn protect_package_runtime(data: &Path, prefix: &Path) -> io::Result<()> {
    let payload = data.join(prefix.strip_prefix("/").map_err(|e|
        io::Error::new(io::ErrorKind::InvalidInput, e))?);
    for relative in runtime_entries(prefix)? {
        let destination = payload.join(&relative);
        if fs::symlink_metadata(&destination).is_ok() {
            fs::remove_file(&destination)?;
            fs::copy(runtime_source(prefix, &relative), &destination)?;
            fs::set_permissions(destination, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

fn restore_private_runtime(prefix: &Path) -> io::Result<()> {
    for relative in runtime_entries(prefix)? {
        let destination = prefix.join(&relative);
        let source = runtime_source(prefix, &relative);
        // Avoid replacing tools already executing and unnecessary writes on
        // ordinary apt queries. Rename only when content actually changed.
        if fs::symlink_metadata(&destination).map(|m| m.is_file()).unwrap_or(false)
            && fs::read(&destination)? == fs::read(&source)? {
            continue;
        }
        if let Some(parent) = destination.parent() { fs::create_dir_all(parent)?; }
        let temporary = destination.with_extension(format!("zhiyu-{}", std::process::id()));
        fs::copy(source, &temporary)?;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o700))?;
        fs::rename(temporary, destination)?;
    }
    Ok(())

}

fn protect_package_tools(data: &Path, prefix: &Path) -> io::Result<()> {
    let tools = prefix.join("libexec/zhiyu-private-tools");
    if !tools.is_dir() {
        return Ok(());
    }
    let payload_bin = data.join(prefix.strip_prefix("/").map_err(|error|
        io::Error::new(io::ErrorKind::InvalidInput, error))?).join("bin");
    for entry in fs::read_dir(tools)? {
        let entry = entry?;
        let destination = payload_bin.join(entry.file_name());
        if !entry.file_type()?.is_file() || !destination.exists() {
            continue;
        }
        let source = if entry.file_name() == "dpkg" {
            prefix.join("libexec/zhiyu-dpkg")
        } else {
            entry.path()
        };
        // Remove a payload symlink before copying, so its target is never
        // followed into the live prefix or another file in the archive.
        fs::remove_file(&destination)?;
        fs::copy(source, &destination)?;
        fs::set_permissions(destination, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn move_or_merge(from: &Path, to: &Path) -> io::Result<()> {
    if !to.exists() {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        return fs::rename(from, to);
    }
    if from.is_dir() && to.is_dir() {
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            move_or_merge(&entry.path(), &to.join(entry.file_name()))?;
        }
        fs::remove_dir(from)
    } else {
        if to.is_dir() {
            fs::remove_dir_all(to)?;
        } else {
            fs::remove_file(to)?;
        }
        fs::rename(from, to)
    }
}

fn rewrite_tree(root: &Path, new_root: &str) -> io::Result<()> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries.collect::<Result<Vec<_>, _>>()?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            rewrite_symlink(&path, new_root)?;
        } else if metadata.is_dir() {
            rewrite_tree(&path, new_root)?;
        } else if metadata.is_file() {
            rewrite_file(&path, new_root)?;
        }
    }
    Ok(())
}

/// Keep the ELF beside its original path so $ORIGIN has the same meaning.
/// Store both paths in the rewritten archive so dpkg tracks/removes them together.
fn wrap_package_proot(data: &Path, prefix: &Path) -> io::Result<()> {
    let payload = data.join(prefix.strip_prefix("/").map_err(|e|
        io::Error::new(io::ErrorKind::InvalidInput, e))?);
    let proot = payload.join("bin/proot");
    if !proot.is_file() || fs::symlink_metadata(&proot)?.file_type().is_symlink() { return Ok(()); }
    let mut magic = [0; 4];
    if File::open(&proot)?.read_exact(&mut magic).is_err() || magic != *b"\x7fELF" { return Ok(()); }
    let native = payload.join("bin/.zhiyu-proot-native");
    if native.exists() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "package collides with private proot backend"));
    }
    fs::rename(&proot, &native)?;
    fs::copy(prefix.join("libexec/zhiyu-dpkg"), &proot)?;
    fs::set_permissions(proot, fs::Permissions::from_mode(0o755))?;
    fs::write(payload.join("bin/.zhiyu-proot-wrapper-v1"), b"1\n")?;
    Ok(())
}

fn repair_installed_proot(prefix: &Path) -> io::Result<()> {
    let proot = prefix.join("bin/proot");
    if !proot.is_file() || fs::symlink_metadata(&proot)?.file_type().is_symlink() { return Ok(()); }
    let native = prefix.join("bin/.zhiyu-proot-native");
    let marker = prefix.join("bin/.zhiyu-proot-wrapper-v1");
    let wrapper = prefix.join("libexec/zhiyu-dpkg");
    if marker.is_file() {
        if !native.is_file() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "PRoot backend missing; reinstall the proot package"));
        }
    } else {
        let mut magic = [0; 4];
        if File::open(&proot)?.read_exact(&mut magic).is_err() || magic != *b"\x7fELF" { return Ok(()); }
        // Stage a copy first so interruption never leaves the original entry missing.
        if native.exists() {
            // Recover either interruption point: backend saved before entry replacement,
            // or entry replaced before the completion marker was written.
            let entry = fs::read(&proot)?;
            if entry != fs::read(&native)? && entry != fs::read(&wrapper)? {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, "private PRoot backend conflicts with the installed entry"));
            }
        } else {
            atomic_copy(&proot, &native, 0o755)?;
        }
    }
    atomic_copy(&wrapper, &proot, 0o755)?;
    fs::write(marker, b"1\n")?;
    Ok(())
}

fn atomic_copy(source: &Path, destination: &Path, mode: u32) -> io::Result<()> {
    let temporary = destination.with_extension("zhiyu-runtime-new");
    fs::copy(source, &temporary)?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(mode))?;
    fs::rename(temporary, destination)
}

fn rewrite_symlink(path: &Path, new_root: &str) -> io::Result<()> {
    let target = fs::read_link(path)?;
    let Some(target_text) = target.to_str() else {
        return Ok(());
    };
    if !target_text.contains(OLD_ROOT) {
        return Ok(());
    }
    let rewritten = target_text.replace(OLD_ROOT, new_root);
    fs::remove_file(path)?;
    symlink(rewritten, path)
}

fn rewrite_file(path: &Path, new_root: &str) -> io::Result<()> {
    // Package payloads contain large ELF files. Do not read those into memory
    // just to discover that they are binary; path-bearing text files and
    // maintainer scripts are small enough for an in-memory replacement.
    if fs::metadata(path)?.len() > 4 * 1024 * 1024 {
        return Ok(());
    }
    let mut bytes = Vec::new();
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Ok(()),
        Err(error) => return Err(error),
    };
    file.read_to_end(&mut bytes)?;
    if bytes.contains(&0) {
        return Ok(());
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(());
    };
    if !text.contains(OLD_ROOT) {
        return Ok(());
    }
    let rewritten = text.replace(OLD_ROOT, new_root);
    let mode = fs::metadata(path)?.permissions().mode();
    let temporary = path.with_extension("zhiyu-tmp");
    {
        let mut output = File::create(&temporary)?;
        output.write_all(rewritten.as_bytes())?;
        output.sync_all()?;
    }
    fs::set_permissions(&temporary, fs::Permissions::from_mode(mode))?;
    fs::rename(temporary, path)
}

fn command(program: &Path, args: &[OsString], prefix: &Path) -> io::Result<std::process::Output> {
    let mut command = Command::new(program);
    command.args(args);
    set_library_environment(&mut command, prefix);
    command.output()
}

fn run_checked(program: &Path, args: &[OsString], prefix: &Path) -> io::Result<()> {
    let mut command = Command::new(program);
    command.args(args);
    set_library_environment(&mut command, prefix);
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Other,
            format!("{} exited with {}", program.display(), status),
        ))
    }
}

fn set_library_environment(command: &mut Command, prefix: &Path) {
    let mut entries: std::collections::BTreeMap<String, String> = env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?))).collect();
    entries.insert("PREFIX".into(), prefix.to_string_lossy().into_owned());
    let normalized = runtime_environment::normalize(entries);
    command.envs(&normalized);
    // Integration tests use non-Android prefixes, which intentionally skip the Android policy.
    if !normalized.contains_key("TERMUX__PREFIX") {
        let old = env::var("LD_LIBRARY_PATH").unwrap_or_default();
        command.env("LD_LIBRARY_PATH", format!("{}/lib:{old}", prefix.display()));
    }
}

fn restore_private_tools(prefix: &Path) -> io::Result<()> {
    let directory = prefix.join("libexec/zhiyu-private-tools");
    if !directory.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let destination = prefix.join("bin").join(entry.file_name());
        let temporary = destination.with_extension(format!("zhiyu-{}", std::process::id()));
        // Manual `dpkg -i` must use the same archive translation as apt.
        let source = if entry.file_name() == "dpkg" {
            prefix.join("libexec/zhiyu-dpkg")
        } else {
            entry.path()
        };
        fs::copy(source, &temporary)?;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o700))?;
        fs::rename(temporary, destination)?;
    }
    Ok(())
}

fn invoke_dpkg(program: &Path, args: &[OsString], prefix: &Path) -> io::Result<ExitStatus> {
    let mut command = Command::new(program);
    // Config is read before options are parsed: --root cannot override
    // CONFIGDIR in an upstream ELF. Always run the private-prefix build.
    // Archive members already contain data/data/com.zhiyu.termux, so keep
    // the installation root at / to avoid duplicating that prefix.
    for arg in args {
        // dpkg action flags do not accept an attached value, unlike options
        // such as --admindir. Normalize our supported archive shorthand.
        let text = arg.to_string_lossy();
        if let Some((option, value)) = text.split_once('=') {
            if matches!(option, "--install" | "--unpack") {
                command.arg(option).arg(value);
                continue;
            }
        }
        command.arg(arg);
    }
    // dpkg execs dpkg-deb and dpkg-split through PATH between archive
    // extractions. Keep them private even halfway through its own upgrade.
    let mut search = prefix.join("libexec/zhiyu-dpkg-helpers").into_os_string();
    search.push(":");
    search.push(env::var_os("PATH").unwrap_or_else(|| prefix.join("bin").into_os_string()));
    command.env("PATH", search);
    set_library_environment(&mut command, prefix);
    command.status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recursive_staging_preserves_nested_archives_and_symlink_names() {
        let root = unique_temp_root().unwrap();
        let input = root.join("apt-dpkg-install-input");
        fs::create_dir_all(input.join("nested")).unwrap();
        let original = root.join("source.deb");
        fs::write(&original, b"archive").unwrap();
        symlink(&original, input.join("000-first.deb")).unwrap();
        symlink(&original, input.join("nested/001 second.deb")).unwrap();
        fs::write(input.join("ignored.txt"), b"ignore").unwrap();
        let inspector = root.join("inspector");
        fs::write(&inspector, b"#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&inspector, fs::Permissions::from_mode(0o700)).unwrap();
        let output = root.join("staged");
        rewrite_recursive_directory(&inspector, &input, &output, &root,
            DEFAULT_NEW_ROOT, &root, &mut 0, &mut Vec::new()).unwrap();
        assert_eq!(fs::read_link(output.join("000-first.deb")).unwrap(), original);
        assert_eq!(fs::read(output.join("nested/001 second.deb")).unwrap(), b"archive");
        assert!(!output.join("ignored.txt").exists());
        symlink(&input, input.join("loop")).unwrap();
        assert!(rewrite_recursive_directory(&inspector, &input, &root.join("loop-stage"),
            &root, DEFAULT_NEW_ROOT, &root, &mut 0, &mut Vec::new()).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recursive_scanner_preserves_separate_option_values() {
        for name in ["--admindir", "--root", "--instdir", "--log", "--status-fd"] {
            assert!(option_takes_value(&OsString::from(name)));
        }
        assert!(!option_takes_value(&OsString::from("--unpack")));
        assert!(!option_takes_value(&OsString::from("--admindir=/tmp/admin")));
    }

    #[test]
    fn detects_an_old_root_directory_without_a_trailing_slash() {
        let root = unique_temp_root().unwrap();
        let tool = root.join("listing");
        fs::write(&tool, b"#!/bin/sh\nprintf '%s\\n' 'drwx------ root/root 0 ./data/data/com.termux'\n").unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(package_contains_old_root(&tool, Path::new("input.deb"), &root).unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn install_option_retains_option_when_archive_is_rewritten() {
        for option in ["--install", "--unpack"] {
            let arg = OsString::from(format!("{option}=/tmp/input.deb"));
            assert_eq!(package_argument(&arg), Some(OsString::from("/tmp/input.deb")));
            assert_eq!(replace_package_argument(&arg, Path::new("/tmp/output.deb")),
                OsString::from(format!("{option}=/tmp/output.deb")));
        }
        assert_eq!(package_argument(&OsString::from("--log=/tmp/log.deb")), None);
    }

    #[test]
    fn invocation_splits_attached_archive_action() {
        let root = unique_temp_root().unwrap();
        let tool = root.join("fake-dpkg");
        fs::write(&tool, b"#!/bin/sh\n[ \"$#\" = 2 ] && [ \"$1\" = --install ] && [ \"$2\" = '/tmp/package with spaces.deb' ]\n").unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(invoke_dpkg(&tool,
            &[OsString::from("--install=/tmp/package with spaces.deb")],
            &root).unwrap().success());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_upgrade_restores_executable_private_tools() {
        let root = unique_temp_root().unwrap();
        let prefix = root.join("usr");
        let tools = prefix.join("libexec/zhiyu-private-tools");
        fs::create_dir_all(&tools).unwrap();
        fs::create_dir_all(prefix.join("bin")).unwrap();
        fs::write(tools.join("dpkg"), b"#!/bin/sh\nexit 0\n").unwrap();
        fs::write(prefix.join("libexec/zhiyu-dpkg"), b"protected Rust wrapper").unwrap();
        fs::write(prefix.join("bin/dpkg"), b"broken official ELF").unwrap();
        restore_private_tools(&prefix).unwrap();
        assert_eq!(fs::read(prefix.join("bin/dpkg")).unwrap(), b"protected Rust wrapper");
        assert_eq!(fs::metadata(prefix.join("bin/dpkg")).unwrap().permissions().mode() & 0o777, 0o700);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invocation_does_not_double_prefix_rewritten_archives() {
        let root = unique_temp_root().unwrap();
        let tool = root.join("fake-dpkg");
        fs::write(&tool, b"#!/bin/sh\n[ \"$#\" = 1 ] && [ \"$1\" = --configure ]\n").unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(invoke_dpkg(&tool, &[OsString::from("--configure")], &root).unwrap().success());
        fs::remove_dir_all(root).unwrap();
    }
}
