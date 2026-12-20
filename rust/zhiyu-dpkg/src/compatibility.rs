//! Read-only inventory of package files that archive path rewriting cannot relocate.
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const OLD: &[u8] = b"/data/data/com.termux/files";

fn has_old_path(path: &Path) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0u8; 65536 + OLD.len()];
    let mut carry = 0;
    loop {
        let read = file.read(&mut buffer[carry..])?;
        if read == 0 { return Ok(false); }
        let size = carry + read;
        if buffer[..size].windows(OLD.len()).any(|bytes| bytes == OLD) { return Ok(true); }
        carry = size.min(OLD.len() - 1);
        buffer.copy_within(size - carry..size, 0);
    }
}

pub fn audit(root: &Path) -> io::Result<Vec<(String, &'static str)>> {
    let mut findings = Vec::new();
    visit(root, root, &mut findings)?;
    findings.sort();
    Ok(findings)
}

fn visit(root: &Path, path: &Path, findings: &mut Vec<(String, &'static str)>) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        // Do not inspect guest rootfses, downloaded archives or user data through links.
        if meta.file_type().is_symlink() {
            if fs::read_link(&path)?.to_string_lossy().contains("/data/data/com.termux/files") {
                findings.push((path.strip_prefix(root).unwrap().display().to_string(), "symlink"));
            }
        } else if meta.is_dir() {
            visit(root, &path, findings)?;
        } else if meta.is_file() && meta.permissions().mode() & 0o444 != 0 && has_old_path(&path)? {
            let mut magic = [0u8; 4];
            let elf = File::open(&path)?.read_exact(&mut magic).is_ok() && magic == *b"\x7fELF";
            findings.push((path.strip_prefix(root).unwrap().display().to_string(), if elf { "ELF" } else { "data/text" }));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scan_cross_chunk_boundaries_and_do_not_follow_symlinks() {
        let root = std::env::temp_dir().join(format!("zhiyu-audit-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let mut bytes = vec![b'x'; 65530];
        bytes[..4].copy_from_slice(b"\x7fELF");
        bytes.extend_from_slice(OLD);
        fs::write(root.join("binary"), bytes).unwrap();
        fs::write(root.join("text"), OLD).unwrap();
        fs::write(root.join("clean"), "private prefix").unwrap();
        std::os::unix::fs::symlink(&root, root.join("cycle")).unwrap();
        let findings = audit(&root).unwrap();
        assert_eq!(findings, vec![("binary".into(), "ELF"), ("text".into(), "data/text")]);
        fs::remove_dir_all(root).unwrap();
    }
}
