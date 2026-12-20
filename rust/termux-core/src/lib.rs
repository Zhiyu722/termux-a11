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
    let signal = status & 0x7f;
    if signal == 0 {
        Some((status >> 8) & 0xff)
    } else if signal == 0x7f {
        None
    } else {
        Some(-signal)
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
        assert_eq!(decode_wait_status((19 << 8) | 0x7f), None);
        assert_eq!(decode_wait_status(0xffff), None);
    }
}
