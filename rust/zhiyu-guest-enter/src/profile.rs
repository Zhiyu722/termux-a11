//! Remove only proot-distro's generated Android PATH append, inside the guest.
use std::{fs::{self, OpenOptions}, io::{self, Read, Seek, SeekFrom, Write}, os::unix::{fs::{MetadataExt, OpenOptionsExt}, ffi::OsStrExt}, path::Path};

pub fn clean(prefix: &Path) -> io::Result<()> {
    for directory in ["/etc", "/etc/profile.d"] {
        match fs::symlink_metadata(directory) {
            Ok(meta) if meta.file_type().is_dir() => (),
            _ => return Ok(()),
        }
    }
    for name in ["termux-profile.sh", "termux-prefix.sh"] {
        let path = Path::new("/etc/profile.d").join(name);
        // Linux O_NOFOLLOW | O_NONBLOCK: reject links and never block on a FIFO.
        let mut file = match OpenOptions::new().read(true).custom_flags(0x20800).open(&path) {
            Ok(file) => file,
            Err(error) if matches!(error.raw_os_error(), Some(2 | 40)) => continue,
            Err(error) => return Err(error),
        };
        let meta = file.metadata()?;
        if !meta.is_file() || meta.nlink() != 1 || meta.len() > 65536 { continue; }
        let mut content = Vec::new();
        Read::by_ref(&mut file).take(65537).read_to_end(&mut content)?;
        if content.len() > 65536 { continue; }
        let Some(cleaned) = without_append(&content, prefix) else { continue; };
        let mut file = OpenOptions::new().write(true).custom_flags(0x20800).open(&path)?;
        let current = file.metadata()?;
        if current.dev() != meta.dev() || current.ino() != meta.ino() || current.nlink() != 1 {
            return Err(io::Error::new(io::ErrorKind::Other, "generated guest profile changed during cleanup"));
        }
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&cleaned)?;
        file.set_len(cleaned.len() as u64)?;
    }
    Ok(())
}

fn without_append(content: &[u8], prefix: &Path) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(content).ok()?;
    let mut result = text.to_owned();
    for base in [prefix.as_os_str().as_bytes(), b"/data/data/com.termux/files/usr".as_slice()] {
        let base = std::str::from_utf8(base).ok()?;
        let block = format!("case \":${{PATH}}:\" in\n  *\":{base}/bin:\"*) ;;\n  *) export PATH=\"${{PATH}}:{base}/bin\" ;;\nesac\n");
        result = result.replace(&block, "");
    }
    (result.as_bytes() != content).then(|| result.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_generated_path_block_is_removed() {
        let prefix = Path::new("/data/data/com.zhiyu.termux/files/usr");
        let text = "case \":${PATH}:\" in\n  *\":/data/data/com.zhiyu.termux/files/usr/bin:\"*) ;;\n  *) export PATH=\"${PATH}:/data/data/com.zhiyu.termux/files/usr/bin\" ;;\nesac\nexport SAFE='value'\n";
        assert_eq!(without_append(text.as_bytes(), prefix), Some(b"export SAFE='value'\n".to_vec()));
        assert_eq!(without_append(b"export PATH=/opt/custom/bin\n", prefix), None);
    }
}
