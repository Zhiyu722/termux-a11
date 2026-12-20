//! POSIX terminal ownership and child process lifecycle.
//! No Rust allocation, unwinding or locks are used after fork.
use libc::{c_char, c_int};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};

fn size(rows: c_int, columns: c_int, width: c_int, height: c_int) -> libc::winsize {
    libc::winsize {
        ws_row: rows as u16,
        ws_col: columns as u16,
        ws_xpixel: columns.wrapping_mul(width) as u16,
        ws_ypixel: rows.wrapping_mul(height) as u16,
    }
}

/// All pointers are borrowed for this call. On success the caller owns the FD.
/// argv/envp must be null-terminated arrays of valid C strings.
#[no_mangle]
pub unsafe extern "C" fn zhiyu_create_subprocess(
    command: *const c_char, cwd: *const c_char,
    argv: *const *const c_char, envp: *const *const c_char,
    pid_out: *mut c_int, rows: c_int, columns: c_int,
    width: c_int, height: c_int,
) -> c_int {
    spawn(command, cwd, argv, envp, pid_out, rows, columns, width, height, 0)
}

pub unsafe fn spawn(
    command: *const c_char, cwd: *const c_char,
    argv: *const *const c_char, envp: *const *const c_char,
    pid_out: *mut c_int, rows: c_int, columns: c_int,
    width: c_int, height: c_int, flags: c_int,
) -> c_int {
    if command.is_null() || cwd.is_null() || argv.is_null() || pid_out.is_null() {
        return -1;
    }
    *pid_out = 0;
    let fd = libc::open(b"/dev/ptmx\0".as_ptr().cast(), libc::O_RDWR | libc::O_CLOEXEC | flags);
    if fd < 0 { return -1; }
    let master = OwnedFd::from_raw_fd(fd);
    let mut name = [0 as c_char; 128];
    if libc::grantpt(fd) != 0 || libc::unlockpt(fd) != 0 ||
        libc::ptsname_r(fd, name.as_mut_ptr(), name.len()) != 0 {
        return -1;
    }
    let mut attributes = std::mem::zeroed();
    if libc::tcgetattr(fd, &mut attributes) != 0 { return -1; }
    attributes.c_iflag = (attributes.c_iflag | libc::IUTF8) & !(libc::IXON | libc::IXOFF);
    if libc::tcsetattr(fd, libc::TCSANOW, &attributes) != 0 { return -1; }
    let dimensions = size(rows, columns, width, height);
    if libc::ioctl(fd, libc::TIOCSWINSZ, &dimensions) != 0 { return -1; }
    let child = libc::fork();
    if child < 0 { return -1; }
    if child > 0 {
        *pid_out = child;
        return master.into_raw_fd();
    }
    // Only libc operations from here until exec or _exit.
    let mut signals = std::mem::zeroed();
    libc::sigfillset(&mut signals);
    libc::sigprocmask(libc::SIG_UNBLOCK, &signals, std::ptr::null_mut());
    libc::close(master.as_raw_fd());
    if libc::setsid() < 0 { libc::_exit(126); }
    let slave = libc::open(name.as_ptr(), libc::O_RDWR);
    if slave < 0 { libc::_exit(126); }
    for target in 0..=2 {
        if libc::dup2(slave, target) < 0 { libc::_exit(126); }
    }
    let directory = libc::opendir(b"/proc/self/fd\0".as_ptr().cast());
    if !directory.is_null() {
        let directory_fd = libc::dirfd(directory);
        loop {
            let entry = libc::readdir(directory);
            if entry.is_null() { break; }
            let open_fd = libc::atoi((*entry).d_name.as_ptr());
            if open_fd > 2 && open_fd != directory_fd { libc::close(open_fd); }
        }
        libc::closedir(directory);
    } else if slave > 2 {
        libc::close(slave);
    }
    if libc::chdir(cwd) != 0 {
        libc::perror(b"Termux: chdir\0".as_ptr().cast());
    }
    libc::clearenv();
    if !envp.is_null() {
        let mut variable = envp;
        while !(*variable).is_null() {
            libc::putenv((*variable).cast_mut());
            variable = variable.add(1);
        }
    }
    libc::execvp(command, argv);
    libc::perror(b"Termux: exec\0".as_ptr().cast());
    libc::_exit(127);
}

#[no_mangle]
pub unsafe extern "C" fn zhiyu_set_pty_window_size(fd: c_int, rows: c_int, columns: c_int, width: c_int, height: c_int) {
    libc::ioctl(fd, libc::TIOCSWINSZ, &size(rows, columns, width, height));
}

#[no_mangle]
pub unsafe extern "C" fn zhiyu_set_pty_utf8(fd: c_int) {
    let mut attributes = std::mem::zeroed();
    if libc::tcgetattr(fd, &mut attributes) == 0 {
        attributes.c_iflag |= libc::IUTF8;
        libc::tcsetattr(fd, libc::TCSANOW, &attributes);
    }
}

#[no_mangle]
pub unsafe extern "C" fn zhiyu_wait_for(pid: c_int) -> c_int {
    if pid <= 0 { return 127; }
    loop {
        let mut status = 0;
        let result = libc::waitpid(pid, &mut status, libc::WUNTRACED | libc::WCONTINUED);
        if result < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) { continue; }
            return 127;
        }
        if let Some(code) = crate::decode_wait_status(status) { return code; }
    }
}

#[no_mangle]
pub unsafe extern "C" fn zhiyu_close(fd: c_int) { libc::close(fd); }

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn terminal_exec_resize_and_exit() {
        unsafe {
            let command = CString::new("/bin/sh").unwrap();
            let cwd = CString::new("/tmp").unwrap();
            let option = CString::new("-c").unwrap();
            let script = CString::new(r#"printf '%s' "$ZH_TEST"; exit 42"#).unwrap();
            let env = CString::new("ZH_TEST=rust-pty-ok").unwrap();
            let argv = [command.as_ptr(), option.as_ptr(), script.as_ptr(), std::ptr::null()];
            let envp = [env.as_ptr(), std::ptr::null()];
            let mut pid = 0;
            let fd = zhiyu_create_subprocess(command.as_ptr(), cwd.as_ptr(), argv.as_ptr(), envp.as_ptr(), &mut pid, 24, 80, 8, 16);
            assert!(fd >= 0);
            zhiyu_set_pty_window_size(fd, 40, 100, 9, 18);
            let mut dimensions: libc::winsize = std::mem::zeroed();
            assert_eq!(libc::ioctl(fd, libc::TIOCGWINSZ, &mut dimensions), 0);
            assert_eq!((dimensions.ws_row, dimensions.ws_col, dimensions.ws_xpixel, dimensions.ws_ypixel), (40, 100, 900, 720));
            let mut buffer = [0u8; 256];
            let count = libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len());
            assert!(count > 0);
            assert_eq!(&buffer[..count as usize], b"rust-pty-ok");
            assert_eq!(zhiyu_wait_for(pid), 42);
            zhiyu_close(fd);
        }
    }

    #[test]
    fn killed_child_and_invalid_pid() {
        unsafe {
            let child = libc::fork();
            assert!(child >= 0);
            if child == 0 { loop { libc::pause(); } }
            libc::kill(child, libc::SIGKILL);
            assert_eq!(zhiyu_wait_for(child), -9);
            assert_eq!(zhiyu_wait_for(child), 127);
            assert_eq!(zhiyu_wait_for(0), 127);
        }
    }
}
