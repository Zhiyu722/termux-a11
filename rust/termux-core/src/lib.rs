//! Terminal engine and Android JNI entry points.
mod csi;
mod jni;
mod keys;
#[path = "../../runtime_environment.rs"]
mod runtime_environment;
#[path = "../../network.rs"]
mod network;
mod pty;
mod transport;
mod width;
mod row;
mod screen;
mod terminal;
mod utf8;

/// Interpret a Linux waitpid status using the existing Termux convention:
/// normal exit codes are positive, terminating signals are negative.
/// Stopped and continued children have not exited yet.
pub fn decode_wait_status(status: i32) -> Option<i32> {
    if libc::WIFEXITED(status) {
        Some(libc::WEXITSTATUS(status))
    } else if libc::WIFSIGNALED(status) {
        Some(-libc::WTERMSIG(status))
    } else {
        // WIFSTOPPED and WIFCONTINUED are lifecycle events, never completion.
        None
    }
}

/// C ABI boundary for subsequent JNI integration.
/// A sentinel distinguishes a still-running child from a successful exit.
#[no_mangle]
pub extern "C" fn zhiyu_decode_wait_status(status: i32) -> i32 {
    decode_wait_status(status).unwrap_or(i32::MIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_exit_codes() {
        for code in 0..=255 {
            assert_eq!(decode_wait_status(code << 8), Some(code));
        }
    }

    #[test]
    fn signal_exit_including_core_dump() {
        assert_eq!(decode_wait_status(9), Some(-9));
        assert_eq!(decode_wait_status(11 | 0x80), Some(-11));
    }

    #[test]
    fn stopped_or_continued_is_not_an_exit() {
        for signal in [libc::SIGSTOP, libc::SIGTSTP, libc::SIGTTIN, libc::SIGTTOU] {
            assert_eq!(decode_wait_status((signal << 8) | 0x7f), None);
        }
        // A shell may really exit with 128 + SIGSTOP. Do not disguise that exit.
        assert_eq!(decode_wait_status(147 << 8), Some(147));
        assert_eq!(decode_wait_status(0xffff), None);
    }
}
