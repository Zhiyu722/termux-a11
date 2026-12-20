//! One runtime environment policy for JNI sessions, background commands and dpkg children.
//! Pure transformation: never changes the app process environment or touches user files.
use std::collections::BTreeMap;

pub const MANAGED: &[&str] = &[
    "PREFIX", "HOME", "TMPDIR", "LD_LIBRARY_PATH", "TERMUX__PREFIX", "TERMUX__HOME",
    "TERMUX_APP__PACKAGE_NAME", "TERMUX_APP__DATA_DIR", "TERMUX_APP__FILES_DIR",
    "TERMUX_APP__CACHE_DIR", "PROOT_TMP_DIR", "PROOT_LOADER", "PROOT_LOADER_32",
    "SSL_CERT_FILE", "SSL_CERT_DIR", "CURL_CA_BUNDLE", "OPENSSL_CONF",
    "TERMINFO", "TERMINFO_DIRS",
];
const OLD: &str = "/data/data/com.termux";

fn relocate(value: &str, data: &str) -> String {
    if value == OLD || value.starts_with(&format!("{OLD}/")) {
        format!("{data}{}", &value[OLD.len()..])
    } else { value.to_owned() }
}


pub fn normalize(mut env: BTreeMap<String, String>) -> BTreeMap<String, String> {
    let Some(prefix) = env.get("PREFIX").cloned() else { return env; };
    // Do not inject Android paths into guest distros or failsafe system shells.
    // Isolated integration tests use the same app directory suffix under /tmp.
    let Some(data) = prefix.strip_suffix("/files/usr") else { return env; };
    if !(data.starts_with("/data/data/") || data.starts_with("/data/user/") || data.ends_with("/com.zhiyu.termux")) { return env; }
    let data = data.to_owned();
    let package = data.rsplit('/').next().unwrap_or_default().to_owned();
    for key in ["HOME", "TMPDIR", "PROOT_TMP_DIR", "PROOT_LOADER", "PROOT_LOADER_32", "TERMUX_APP__CACHE_DIR"] {
        if let Some(value) = env.get_mut(key) {
            *value = relocate(value, &data);
        }
    }
    let home = env.entry("HOME".into()).or_insert_with(|| format!("{data}/files/home")).clone();
    let tmp = env.entry("TMPDIR".into()).or_insert_with(|| format!("{prefix}/tmp")).clone();
    for (key, value) in [
        ("TERMUX__PREFIX", prefix.clone()), ("TERMUX__HOME", home),
        ("TERMUX_APP__PACKAGE_NAME", package), ("TERMUX_APP__DATA_DIR", data.clone()),
        ("TERMUX_APP__FILES_DIR", format!("{data}/files")),
    ] { env.insert(key.into(), value); }
    // Preserve Android's actual cache directory (credential-encrypted paths may differ).
    env.entry("TERMUX_APP__CACHE_DIR".into()).or_insert_with(|| format!("{data}/cache"));
    env.entry("PROOT_TMP_DIR".into()).or_insert(tmp);
    env.entry("PROOT_LOADER".into()).or_insert_with(|| format!("{prefix}/libexec/proot/loader"));
    env.entry("PROOT_LOADER_32".into()).or_insert_with(|| format!("{prefix}/libexec/proot/loader32"));
    // Official OpenSSL builds retain their compiled-in official app paths.
    // Explicit paths work for migrated Python/urllib and native TLS consumers.
    // Preserve custom trust configuration; only relocate the old app prefix.
    for (key, suffix) in [("SSL_CERT_FILE", "etc/tls/cert.pem"),
        ("SSL_CERT_DIR", "etc/tls/certs"), ("CURL_CA_BUNDLE", "etc/tls/cert.pem"),
        ("OPENSSL_CONF", "etc/tls/openssl.cnf")] {
        env.entry(key.into()).and_modify(|value| {
            *value = if key == "SSL_CERT_DIR" {
                value.split(':').map(|part| relocate(part, &data)).collect::<Vec<_>>().join(":")
            } else { relocate(value, &data) };
        }).or_insert_with(|| format!("{prefix}/{suffix}"));
    }
    // ncurses also retains its compiled-in official app prefix. Normalize each
    // search-list entry separately, preserving custom directories and empty
    // entries (which request ncurses' built-in fallback directories).
    for key in ["TERMINFO", "TERMINFO_DIRS"] {
        env.entry(key.into()).and_modify(|value| {
            *value = value.split(':').map(|part| {
                if part == OLD || part.starts_with(&format!("{OLD}/")) {
                    format!("{data}{}", &part[OLD.len()..])
                } else { part.to_owned() }
            }).collect::<Vec<_>>().join(":");
        }).or_insert_with(|| format!("{prefix}/share/terminfo"));
    }
    let lib = format!("{prefix}/lib");
    let mut paths = vec![lib.clone()];
    if let Some(old) = env.get("LD_LIBRARY_PATH") {
        for part in old.split(':').filter(|part| !part.is_empty()) {
            let part = relocate(part, &data);
            if !paths.contains(&part) { paths.push(part); }
        }
    }
    env.insert("LD_LIBRARY_PATH".into(), paths.join(":"));
    env
}

pub fn shell_exports(env: &BTreeMap<String, String>) -> String {
    MANAGED.iter().filter_map(|key| env.get(*key).map(|value|
        format!("export {key}='{}'\n", value.replace('\'', "'\\''")))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app() -> BTreeMap<String, String> {
        [("PREFIX", "/data/data/com.zhiyu.termux/files/usr"),
         ("HOME", "/data/data/com.zhiyu.termux/files/home")]
            .into_iter().map(|(k,v)| (k.into(),v.into())).collect()
    }
    #[test]
    fn all_launch_routes_receive_aliases_and_proot_overrides() {
        let env = normalize(app());
        assert_eq!(env["TERMUX__PREFIX"], env["PREFIX"]);
        assert_eq!(env["TERMUX__HOME"], env["HOME"]);
        assert_eq!(env["PROOT_TMP_DIR"], format!("{}/tmp", env["PREFIX"]));
        assert_eq!(env["PROOT_LOADER"], format!("{}/libexec/proot/loader", env["PREFIX"]));
        assert_eq!(env["PROOT_LOADER_32"], format!("{}/libexec/proot/loader32", env["PREFIX"]));
        assert_eq!(env["TERMUX_APP__PACKAGE_NAME"], "com.zhiyu.termux");
        assert_eq!(normalize(env.clone()), env);
    }
    #[test]
    fn preserve_custom_directories_and_relocate_stale_defaults() {
        let mut env = app();
        env.insert("TMPDIR".into(), "/data/data/com.termux/files/usr/tmp".into());
        env.insert("PROOT_LOADER".into(), "/custom/loader".into());
        env.insert("PROOT_TMP_DIR".into(), "/custom/tmp".into());
        env.insert("TERMUX_APP__CACHE_DIR".into(), "/data/user/0/com.zhiyu.termux/cache".into());
        env.insert("LD_LIBRARY_PATH".into(), "/data/data/com.termux/files/usr/lib:/system/lib64::/system/lib64".into());
        let env = normalize(env);
        assert_eq!(env["TMPDIR"], format!("{}/tmp", env["PREFIX"]));
        assert_eq!(env["PROOT_LOADER"], "/custom/loader");
        assert_eq!(env["PROOT_TMP_DIR"], "/custom/tmp");
        assert_eq!(env["TERMUX_APP__CACHE_DIR"], "/data/user/0/com.zhiyu.termux/cache");
        assert_eq!(env["LD_LIBRARY_PATH"], format!("{}/lib:/system/lib64", env["PREFIX"]));
    }
    #[test]
    fn trust_paths_follow_private_prefix_without_overriding_custom_trust() {
        let defaults = normalize(app());
        assert_eq!(defaults["SSL_CERT_FILE"], format!("{}/etc/tls/cert.pem", defaults["PREFIX"]));
        assert_eq!(defaults["CURL_CA_BUNDLE"], defaults["SSL_CERT_FILE"]);
        let mut env = app();
        env.insert("SSL_CERT_FILE".into(), "/custom/ca.pem".into());
        env.insert("SSL_CERT_DIR".into(), "".into());
        env.insert("OPENSSL_CONF".into(), "/data/data/com.termux/files/usr/etc/tls/openssl.cnf".into());
        let env = normalize(env);
        assert_eq!(env["SSL_CERT_FILE"], "/custom/ca.pem");
        assert_eq!(env["SSL_CERT_DIR"], "");
        assert_eq!(env["OPENSSL_CONF"], format!("{}/etc/tls/openssl.cnf", env["PREFIX"]));
        assert_eq!(normalize(env.clone()), env);
    }
    #[test]
    fn terminal_database_paths_follow_prefix_and_preserve_user_search_lists() {
        let defaults = normalize(app());
        for key in ["TERMINFO", "TERMINFO_DIRS"] {
            assert_eq!(defaults[key], format!("{}/share/terminfo", defaults["PREFIX"]));
        }
        let mut env = app();
        env.insert("TERMINFO".into(), "/custom/terminfo".into());
        env.insert("TERMINFO_DIRS".into(), "/custom/db:/data/data/com.termux/files/usr/share/terminfo::/data/data/com.termux-other/db:".into());
        env.insert("TERM".into(), "screen-256color".into());
        let env = normalize(env);
        assert_eq!(env["TERMINFO"], "/custom/terminfo");
        assert_eq!(env["TERMINFO_DIRS"], format!("/custom/db:{}/share/terminfo::/data/data/com.termux-other/db:", env["PREFIX"]));
        assert_eq!(env["TERM"], "screen-256color");
        assert_eq!(normalize(env.clone()), env);
        let mut empty = app();
        empty.insert("TERMINFO".into(), "".into());
        empty.insert("TERMINFO_DIRS".into(), "".into());
        let empty = normalize(empty);
        assert_eq!(empty["TERMINFO"], "");
        assert_eq!(empty["TERMINFO_DIRS"], "");
        let mut stale = app();
        stale.insert("TERMINFO".into(), "/data/data/com.termux/files/usr/share/terminfo".into());
        assert_eq!(normalize(stale)["TERMINFO"], defaults["TERMINFO"]);
    }
    #[test]
    fn relocate_only_real_prefix_boundaries_in_library_and_trust_lists() {
        let mut env = app();
        env.insert("LD_LIBRARY_PATH".into(), "/data/data/com.termux-other/lib:/custom/data/data/com.termux/files/usr/lib".into());
        env.insert("HOME".into(), "/custom/data/data/com.termux/files/home".into());
        env.insert("TERMUX_APP__CACHE_DIR".into(), "/data/data/com.termux/cache".into());
        env.insert("SSL_CERT_DIR".into(), "/custom/certs:/data/data/com.termux/files/usr/etc/tls/certs::/data/data/com.termux-other/certs".into());
        let env = normalize(env);
        assert_eq!(env["HOME"], "/custom/data/data/com.termux/files/home");
        assert_eq!(env["LD_LIBRARY_PATH"], format!("{}/lib:/data/data/com.termux-other/lib:/custom/data/data/com.termux/files/usr/lib", env["PREFIX"]));
        assert_eq!(env["SSL_CERT_DIR"], format!("/custom/certs:{}/etc/tls/certs::/data/data/com.termux-other/certs", env["PREFIX"]));
        assert_eq!(env["TERMUX_APP__CACHE_DIR"], "/data/data/com.zhiyu.termux/cache");
    }
    #[test]
    fn no_android_paths_in_guest_or_failsafe_environment() {
        for prefix in [None, Some("/usr"), Some("/tmp/test/usr")] {
            let mut env = BTreeMap::new();
            if let Some(prefix) = prefix { env.insert("PREFIX".into(), prefix.into()); }
            assert_eq!(normalize(env.clone()), env);
        }
    }
    #[test]
    fn shell_exports_quote_values_and_never_export_arbitrary_keys() {
        let mut env = app();
        env.insert("PROOT_TMP_DIR".into(), "/tmp/it's $safe`value`".into());
        env.insert("UNRELATED_SECRET".into(), "must not print".into());
        let output = shell_exports(&normalize(env));
        assert!(output.contains("export PROOT_TMP_DIR='/tmp/it'\\''s $safe`value`'"));
        assert!(!output.contains("UNRELATED_SECRET"));
    }
}
