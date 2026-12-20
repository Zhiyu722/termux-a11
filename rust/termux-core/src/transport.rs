//! Single PTY pump. Only the reader thread waits for kernel I/O. The UI
//! enqueues a complete input operation or gets a rejection without a partial paste.
use std::collections::{HashMap, VecDeque};
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, LazyLock, Mutex};
use std::sync::atomic::{AtomicI64, Ordering};

pub const MAX_INPUT: usize = 16 * 1024 * 1024;
static NEXT: AtomicI64 = AtomicI64::new(1);
static SESSIONS: LazyLock<Mutex<HashMap<i64, Arc<Session>>>> = LazyLock::new(Default::default);

pub struct Session {
    master: OwnedFd,
    wake: OwnedFd,
    input: Mutex<Input>,
}

#[derive(Default)]
struct Input {
    bytes: VecDeque<u8>,
    // Stop accepting input as soon as the shell exits. Drain buffered output,
    // but put a limit on descendants that keep the slave open and producing data.
    remaining: Option<usize>,
}

pub fn wake_fd() -> io::Result<OwnedFd> {
    let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
    if fd < 0 { return Err(io::Error::last_os_error()); }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

pub fn register(master: OwnedFd, wake: OwnedFd) -> i64 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let session = Session { master, wake, input: Mutex::default() };
    SESSIONS.lock().unwrap().insert(id, Arc::new(session));
    id
}

pub fn session(id: i64) -> Option<Arc<Session>> {
    SESSIONS.lock().ok()?.get(&id).cloned()
}

pub fn close(id: i64) {
    let old = SESSIONS.lock().unwrap().remove(&id);
    if let Some(s) = old { s.finish(); }
}

impl Session {
    pub fn foreground_group(&self) -> Option<i32> {
        let group = unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) };
        (group > 0).then_some(group)
    }

    pub fn resize(&self, rows: i32, cols: i32, w: i32, h: i32) {
        unsafe { crate::pty::zhiyu_set_pty_window_size(self.master.as_raw_fd(), rows, cols, w, h); }
    }

    fn notify(&self) {
        let value = 1_u64;
        loop {
            let n = unsafe { libc::write(self.wake.as_raw_fd(), (&value as *const u64).cast(), 8) };
            // EAGAIN means that a wakeup is already pending.
            if n >= 0 || io::Error::last_os_error().kind() != ErrorKind::Interrupted { break; }
        }
    }

    pub fn finish(&self) {
        let mut input = self.input.lock().unwrap();
        if input.remaining.is_none() {
            input.remaining = Some(64 * 1024);
            input.bytes.clear();
            self.notify();
        }
    }

    pub fn enqueue(&self, data: &[u8]) -> bool {
        let mut input = self.input.lock().unwrap();
        if input.remaining.is_some() || data.len() > MAX_INPUT - input.bytes.len() { return false; }
        let empty = input.bytes.is_empty();
        if input.bytes.try_reserve(data.len()).is_err() { return false; }
        input.bytes.extend(data);
        if empty { self.notify(); }
        true
    }

    fn flush_chunk(&self) -> io::Result<()> {
        let mut input = self.input.lock().unwrap();
        let bytes = input.bytes.as_slices().0;
        if bytes.is_empty() { return Ok(()); }
        let n = unsafe { libc::write(self.master.as_raw_fd(), bytes.as_ptr().cast(), bytes.len().min(4096)) };
        if n < 0 {
            let err = io::Error::last_os_error();
            if !matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) { return Err(err); }
        } else {
            input.bytes.drain(..n as usize);
            if input.bytes.is_empty() && input.bytes.capacity() > 65536 { input.bytes = VecDeque::new(); }
        }
        Ok(())
    }

    pub fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        let fd = self.master.as_raw_fd();
        let wake = self.wake.as_raw_fd();
        loop {
            let (pending, remaining) = {
                let input = self.input.lock().unwrap();
                (!input.bytes.is_empty(), input.remaining)
            };
            let size = remaining.unwrap_or(buf.len()).min(buf.len());
            if size == 0 { return Ok(0); }
            let mut polls = [
                libc::pollfd { fd, events: libc::POLLIN | if pending { libc::POLLOUT } else { 0 }, revents: 0 },
                libc::pollfd { fd: wake, events: libc::POLLIN, revents: 0 },
            ];
            let timeout = if remaining.is_some() { 0 } else { -1 };
            let n = unsafe { libc::poll(polls.as_mut_ptr(), 2, timeout) };
            if n == 0 { return Ok(0); }
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == ErrorKind::Interrupted { continue; }
                return Err(err);
            }
            if polls[1].revents != 0 {
                let mut count = 0_u64;
                unsafe { libc::read(wake, (&mut count as *mut u64).cast(), 8); }
            }
            let ready = polls[0].revents;
            let hung = ready & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0;
            if !hung && ready & libc::POLLOUT != 0 { self.flush_chunk()?; }
            // A hangup can accompany the final readable bytes.
            if ready & libc::POLLIN == 0 {
                if hung { return Ok(0); }
                continue;
            }
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), size) };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == ErrorKind::Interrupted || (!hung && err.kind() == ErrorKind::WouldBlock) { continue; }
                if hung || err.raw_os_error() == Some(libc::EIO) { return Ok(0); }
                return Err(err);
            }
            if let Some(left) = &mut self.input.lock().unwrap().remaining {
                *left = left.saturating_sub(n as usize);
            }
            return Ok(n as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    fn pair() -> (i64, UnixStream) {
        let (master, peer) = UnixStream::pair().unwrap();
        master.set_nonblocking(true).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        (register(master.into(), wake_fd().unwrap()), peer)
    }

    #[test]
    fn blocked_peer_wakes_and_receives_large_paste_in_order() {
        let (id, mut peer) = pair();
        let s = session(id).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let pump = std::thread::spawn(move || {
            let mut buf = [0; 8];
            let n = s.read(&mut buf).unwrap();
            tx.send(buf[..n].to_vec()).unwrap();
        });
        let paste: Vec<_> = (0..=255u8).cycle().take(512 * 1024).collect();
        assert!(session(id).unwrap().enqueue(&paste));
        assert!(session(id).unwrap().enqueue(b"tail"));
        let mut received = vec![0; paste.len() + 4];
        peer.read_exact(&mut received).unwrap();
        assert_eq!(&received[..paste.len()], paste.as_slice());
        assert_eq!(&received[paste.len()..], b"tail");
        peer.write_all(b"ok").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), b"ok");
        close(id);
        pump.join().unwrap();
    }

    #[test]
    fn finish_wakes_reader_with_live_descendant() {
        let (id, _peer) = pair();
        let s = session(id).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let pump = std::thread::spawn(move || {
            tx.send(s.read(&mut [0; 4]).unwrap()).unwrap();
        });
        session(id).unwrap().finish();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), 0);
        close(id);
        pump.join().unwrap();
    }
}
