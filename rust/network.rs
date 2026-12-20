//! Android resolver snapshots and conservative PRoot DNS selection.
//! Never rewrites a guest file or substitutes a public resolver for the network's DNS.
use std::{fs, io::{self, Read, Write}, net::IpAddr, os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};

const SNAPSHOT: &str = "etc/zhiyu/network/resolv.conf";
const CUSTOM: &str = "etc/zhiyu/resolv.conf";
static SERIAL: AtomicU64 = AtomicU64::new(0);

fn server(value: &str) -> bool {
    // Link-local IPv6 needs its interface scope, e.g. fe80::1%wlan0.
    let (address, scope) = value.split_once('%').map_or((value, None), |(a,s)| (a, Some(s)));
    if scope.is_some_and(|s| s.is_empty() || !s.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))) { return false; }
    match address.parse::<IpAddr>() {
        Ok(ip) => !ip.is_unspecified() && !ip.is_multicast()
            && (scope.is_none() || ip.is_ipv6()),
        Err(_) => false,
    }
}

fn nameservers(text: &str) -> Vec<&str> {
    text.lines().filter_map(|line| {
        let mut parts = line.split(['#', ';']).next().unwrap_or("").split_whitespace();
        if parts.next()? != "nameserver" { return None; }
        let address = parts.next()?;
        if parts.next().is_some() { return None; }
        Some(address)
    }).collect()
}

/// Empty/missing/stub resolver files or pd's exact Google default need a bridge.
/// Other explicit DNS policies (including extra options) stay under user control.
pub fn needs_bridge(text: Option<&str>) -> bool {
    let Some(text) = text else { return true; };
    let servers = nameservers(text);
    if servers.is_empty() { return text.trim().is_empty(); }
    if servers == ["127.0.0.53"] || servers == ["127.0.0.54"] { return true; }
    let directives: Vec<_> = text.lines().map(|line| line.split(['#',';']).next().unwrap_or("").trim())
        .filter(|line| !line.is_empty()).collect();
    servers == ["8.8.8.8", "8.8.4.4"] && directives.len() == 2
}

pub fn read_config(path: &Path) -> io::Result<String> {
    // A rootfs may contain a FIFO or device in place of a resolver file. Never
    // open one while assembling the launch arguments.
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "resolver is not a regular file"));
    }
    let mut text = String::new();
    fs::File::open(path)?.take(65537).read_to_string(&mut text)?;
    if text.len() > 65536 { return Err(io::Error::new(io::ErrorKind::InvalidData, "resolver configuration too large")); }
    Ok(text)
}

/// Atomically update one private file. Existing bind mounts see network changes.
pub fn save_android_dns(prefix: &Path, addresses: &[String]) -> io::Result<()> {
    // Do not create a partial prefix before first-run bootstrap extraction.
    if !prefix.join("bin").is_dir() { return Ok(()); }
    let target = prefix.join(SNAPSHOT);
    let mut servers = Vec::new();
    for value in addresses {
        if server(value) && !servers.contains(value) { servers.push(value.clone()); }
        if servers.len() == 3 { break; }
    }
    // A transient onLost event must not unlink a file already bound by a guest.
    // The Android bridge calls this only with the current active network's DNS.
    if servers.is_empty() { return Ok(()); }
    let content = format!("# Managed Android network DNS; use {CUSTOM} for an explicit override.\n{}",
        servers.iter().map(|s| format!("nameserver {s}\n")).collect::<String>());
    if read_config(&target).ok().as_deref() == Some(&content) { return Ok(()); }
    let directory = target.parent().unwrap();
    fs::create_dir_all(directory)?;
    let temporary = directory.join(format!(".resolv-{}-{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
    let result = (|| {
        let mut output = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
        output.write_all(content.as_bytes())?;
        fs::rename(&temporary, &target)
    })();
    let _ = fs::remove_file(temporary);
    result
}

/// Select a host bind source; explicit custom configuration outranks the snapshot.
pub fn resolver_source(prefix: &Path) -> Option<PathBuf> {
    let custom = prefix.join(CUSTOM);
    if custom.exists() {
        return read_config(&custom).ok().filter(|text| nameservers(text).iter().any(|s|
            server(s)))
            .map(|_| custom);
    }
    let snapshot = prefix.join(SNAPSHOT);
    read_config(&snapshot).ok().filter(|text| nameservers(text).iter().any(|s| server(s)))
        .map(|_| snapshot)
}

/// Resolve image symlinks with guest semantics, without following an absolute
/// image link into the Android host. Refuse loops and oversized configs.
pub fn guest_resolver(root: &Path) -> io::Result<Option<String>> {
    use std::path::Component;
    let mut pending = PathBuf::from("etc/resolv.conf");
    for _ in 0..40 {
        let mut resolved = PathBuf::new();
        let mut restart = None;
        let components: Vec<_> = pending.components().collect();
        for (index, part) in components.iter().enumerate() {
            match part {
                Component::RootDir | Component::CurDir => continue,
                Component::ParentDir => { resolved.pop(); continue; }
                Component::Normal(name) => resolved.push(name),
                _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid guest resolver path")),
            }
            match fs::symlink_metadata(root.join(&resolved)) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    let link = fs::read_link(root.join(&resolved))?;
                    resolved.pop();
                    if link.is_absolute() { resolved.clear(); }
                    resolved.push(link.strip_prefix("/").unwrap_or(&link));
                    for remaining in &components[index + 1..] { resolved.push(remaining.as_os_str()); }
                    restart = Some(std::mem::take(&mut resolved));
                    break;
                }
                Ok(_) => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        if let Some(next) = restart { pending = next; continue; }
        return read_config(&root.join(resolved)).map(Some);
    }
    Err(io::Error::new(io::ErrorKind::InvalidData, "guest resolver symlink loop"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp() -> PathBuf {
        let path = std::env::temp_dir().join(format!("zhiyu-dns-test-{}-{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(path.join("bin")).unwrap(); path
    }
    #[test]
    fn bridge_only_known_defaults_missing_or_local_stub() {
        assert!(needs_bridge(None));
        assert!(needs_bridge(Some("")));
        assert!(needs_bridge(Some("# pd defaults\nnameserver 8.8.8.8\nnameserver 8.8.4.4\n")));
        assert!(needs_bridge(Some("nameserver 127.0.0.53\noptions edns0\n")));
        for text in ["nameserver 223.5.5.5\n", "nameserver 8.8.8.8\n", "nameserver 8.8.8.8\nnameserver 8.8.4.4\nsearch private.example\n", "nameserver 127.0.0.1\n", "invalid administrator config"] {
            assert!(!needs_bridge(Some(text)), "{text}");
        }
    }
    #[test]
    fn validate_and_atomically_refresh_network_snapshot() {
        let root = temp();
        save_android_dns(&root, &["224.0.0.1".into(), "0.0.0.0".into(), "223.5.5.5\nnameserver 1.1.1.1".into()]).unwrap();
        assert!(resolver_source(&root).is_none());
        save_android_dns(&root, &["223.5.5.5".into(), "223.5.5.5".into(), "fe80::1%wlan0".into()]).unwrap();
        let path = resolver_source(&root).unwrap();
        assert_eq!(nameservers(&read_config(&path).unwrap()), ["223.5.5.5", "fe80::1%wlan0"]);
        save_android_dns(&root, &["127.0.0.1".into()]).unwrap();
        assert_eq!(nameservers(&read_config(&path).unwrap()), ["127.0.0.1"]);
        save_android_dns(&root, &["119.29.29.29".into()]).unwrap();
        assert_eq!(nameservers(&read_config(&path).unwrap()), ["119.29.29.29"]);
        fs::write(root.join(CUSTOM), "nameserver 192.168.1.1\nsearch lan\n").unwrap();
        assert_eq!(resolver_source(&root).unwrap(), root.join(CUSTOM));
        fs::write(root.join(CUSTOM), "invalid administrator config").unwrap();
        assert!(resolver_source(&root).is_none(), "Invalid explicit settings must not silently fall back");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn guest_absolute_symlinks_stay_inside_root() {
        use std::os::unix::fs::symlink;
        let root = temp();
        fs::create_dir(root.join("etc")).unwrap();
        fs::create_dir_all(root.join("run/systemd/resolve")).unwrap();
        symlink("/run/systemd/resolve/stub-resolv.conf", root.join("etc/resolv.conf")).unwrap();
        assert!(guest_resolver(&root).unwrap().is_none());
        fs::write(root.join("run/systemd/resolve/stub-resolv.conf"), "nameserver 127.0.0.53\n").unwrap();
        assert!(needs_bridge(guest_resolver(&root).unwrap().as_deref()));
        fs::remove_file(root.join("etc/resolv.conf")).unwrap();
        symlink("../etc/resolv.conf", root.join("etc/resolv.conf")).unwrap();
        assert!(guest_resolver(&root).is_err());
        fs::remove_file(root.join("etc/resolv.conf")).unwrap();
        fs::write(root.join("etc/resolv.conf"), vec![b'x'; 65537]).unwrap();
        assert!(guest_resolver(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
