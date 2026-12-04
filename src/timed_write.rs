//! A write to stdout or stderr that the run's deadline can stop (#1457).
//!
//! A plain `write_all` to a pipe nobody drains blocks in the kernel with no
//! way out, so `--max-time` could not end a program stuck on a slow
//! consumer. Here a write to a pipe or a stream socket is never bigger than
//! the room the descriptor has, and while there is none it waits in `poll(2)`
//! (polling every few milliseconds) and asks `look` (the deadline and the
//! host's interrupt flag) between waits.
//!
//! The file's `O_NONBLOCK` flag is never set: it belongs to the open file
//! description, which the parent shell and sibling processes share, and
//! flipping it under them makes their writes fail with `EAGAIN`. Instead:
//!
//! - An anonymous pipe is written no more than it has room for. On Linux
//!   with `pwritev2(RWF_NOWAIT)`, non-blocking for that call only (or, on a
//!   kernel without it for pipes, `PIPE_BUF` bytes after `poll` reports a
//!   free page slot); on macOS the free space `fstat` reports (`st_blksize - st_size`), which
//!   also lets a full pipe grow from 16 to 64 KiB as a plain write would. That
//!   figure overstates a buffer under 16 KiB (out of pipe memory a pipe holds
//!   512 bytes and reports 16 KiB), so past what the pipe is known to hold the
//!   write first asks whether the kernel can grow a pipe (#1694).
//! - A stream socket is written with `send(MSG_DONTWAIT)` on Linux, and on
//!   macOS (which ignores that flag on a blocking socket) like a pipe, 512
//!   bytes after `poll` reports it writable (it then has 2048 free).
//! - Anything else is written as before, blocking: a regular file, a
//!   terminal, `/dev/null`, a datagram or seqpacket socket (splitting a write
//!   would change its message boundaries), and on macOS a named FIFO
//!   (socket-backed there: `fstat` does not describe its buffer and `poll`
//!   calls it writable with one byte free).
//!
//! The guarantee is for one writer: another process writing into the same
//! pipe between the room check and the `write` can fill it, and that write
//! then blocks as it always did. See `notes/1457-stdout-write-deadline.md`.
//!
//! **Stdout's line buffer.** std's stdout is a `LineWriter` of 1024 bytes,
//! and where it flushes decides how stdout and stderr interleave and in which
//! operator a write error surfaces. The timed path cannot write through it
//! (its flush would block), so it keeps its own buffer, [`LINE`], with
//! std's rules exactly ([`line_write`]), owned by one interpreter at a time,
//! and sent ([`send_line`]) wherever the CLI flushes its stdout, so the two
//! never reorder.

use crate::PsError;
use std::sync::Mutex;
#[cfg(target_os = "linux")]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How a descriptor is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FdKind {
    /// A plain blocking write.
    Blocking,
    /// An anonymous pipe (any FIFO on Linux): no more than it has room for.
    Fifo,
    /// A stream socket: `send(MSG_DONTWAIT)` on Linux, else as a pipe in
    /// small pieces.
    Socket,
}

/// What `fd` is, for the timed path.
pub(crate) fn classify(fd: libc::c_int) -> FdKind {
    // SAFETY: `fstat` fills the zeroed struct or fails; nothing else is read.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut st) } != 0 {
        return FdKind::Blocking;
    }
    match st.st_mode & libc::S_IFMT {
        // A macOS named FIFO lives on a file system (`st_dev` set, even once
        // unlinked); an anonymous pipe has `st_dev` 0.
        libc::S_IFIFO if cfg!(target_os = "macos") && st.st_dev != 0 => FdKind::Blocking,
        libc::S_IFIFO => {
            // Another run: what was seen of the pipe there may not hold.
            forget_pipe(fd);
            FdKind::Fifo
        }
        libc::S_IFSOCK if socket_type(fd) == Some(libc::SOCK_STREAM) => FdKind::Socket,
        _ => FdKind::Blocking,
    }
}

fn socket_type(fd: libc::c_int) -> Option<libc::c_int> {
    let mut ty: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: `ty` and `len` describe one writable `c_int`.
    let r = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_TYPE,
            (&mut ty as *mut libc::c_int).cast(),
            &mut len,
        )
    };
    (r == 0).then_some(ty)
}

/// Why a timed write stopped, and how much of it was written first.
#[derive(Debug)]
pub(crate) struct Stopped {
    pub(crate) written: usize,
    pub(crate) why: WriteStop,
}

#[derive(Debug)]
pub(crate) enum WriteStop {
    /// The write failed (`EPIPE` for a reader that went away).
    Io(std::io::Error),
    /// `look` said stop: the deadline passed or the host interrupted.
    Limit(PsError),
}

/// The polling interval while a write waits for room: `look` is asked about
/// this often, so a stop is noticed about this late (plus scheduling).
const POLL_MS: libc::c_int = 10;

/// Bytes written between looks while the reader keeps up, so a reader that
/// takes a few bytes at a time cannot keep the write from ever being asked.
const LOOK_EVERY: usize = 64 << 10;

/// Whether `send(MSG_DONTWAIT)` is non-blocking on a socket. Linux honours
/// the flag; macOS's `sosend` ignores it for a blocking socket (a test
/// caught `send` asleep in the kernel), so there a socket is written like a
/// pipe: `poll`, then a write no bigger than [`SOCKET_CHUNK`].
const SOCKET_DONTWAIT: bool = cfg!(any(target_os = "linux", target_os = "android"));

/// The most one write sends to a stream socket `poll` called writable, where
/// `MSG_DONTWAIT` is not honoured: below the 2048-byte send low-water mark
/// a writable macOS socket has free.
const SOCKET_CHUNK: usize = 512;

/// Write all of `bytes` to `fd`, asking `look` first, whenever the write
/// would wait, after an interrupted system call and every [`LOOK_EVERY`]
/// bytes. A stop leaves the bytes already written written ([`Stopped`] says
/// how many); the rest are not.
pub(crate) fn write_all(
    fd: libc::c_int,
    mut kind: FdKind,
    bytes: &[u8],
    look: &mut dyn FnMut() -> Result<(), PsError>,
) -> Result<(), Stopped> {
    let mut done = 0usize;
    let stop = |done: usize, why: WriteStop| Stopped { written: done, why };
    if bytes.is_empty() {
        return Ok(());
    }
    look().map_err(|e| stop(0, WriteStop::Limit(e)))?;
    let mut since_look = 0usize;
    while done < bytes.len() {
        let rest = &bytes[done..];
        #[cfg(target_os = "linux")]
        if kind == FdKind::Fifo && !NOWAIT_UNSUPPORTED.load(Ordering::Relaxed) {
            let iov = libc::iovec {
                iov_base: rest.as_ptr().cast_mut().cast::<libc::c_void>(),
                iov_len: rest.len(),
            };
            // SAFETY: one `iovec` describing the live `rest` slice; `-1` is
            // the current position, the only offset a pipe takes.
            let r = unsafe { libc::pwritev2(fd, &iov, 1, -1, libc::RWF_NOWAIT) };
            if r > 0 {
                let r = r as usize;
                done += r;
                since_look += r;
                if since_look >= LOOK_EVERY {
                    look().map_err(|e| stop(done, WriteStop::Limit(e)))?;
                    since_look = 0;
                }
                continue;
            }
            if r == 0 {
                return Err(stop(
                    done,
                    WriteStop::Io(std::io::ErrorKind::WriteZero.into()),
                ));
            }
            let err = std::io::Error::last_os_error();
            match err.raw_os_error() {
                // No room for this write (a write of up to `PIPE_BUF` bytes
                // goes in whole or not at all): wait for the reader.
                Some(e) if e == libc::EAGAIN || e == libc::EINTR => {
                    if e == libc::EAGAIN {
                        let _ = wait_writable(fd);
                    }
                    look().map_err(|e| stop(done, WriteStop::Limit(e)))?;
                    since_look = 0;
                }
                // A kernel without `RWF_NOWAIT` for pipes: `poll` from now on.
                Some(e) if e == libc::EOPNOTSUPP || e == libc::EINVAL || e == libc::ENOSYS => {
                    NOWAIT_UNSUPPORTED.store(true, Ordering::Relaxed);
                }
                _ => return Err(stop(done, WriteStop::Io(err))),
            }
            continue;
        }
        let n = match kind {
            FdKind::Fifo => match fifo_room(fd, rest.len()) {
                Room::Take(n) => n,
                // No room anyone can vouch for, and `poll` would say writable
                // (it reads the figure `fstat` does): wait in the kernel until
                // the pipe has drained to `lowat` by that figure. A reader
                // that went away is told at once, by the write.
                Room::Drain(lowat) => match wait_drained(fd, lowat) {
                    Ready::Hangup => rest.len().min(libc::PIPE_BUF),
                    Ready::Yes | Ready::NotYet | Ready::Unknown => {
                        look().map_err(|e| stop(done, WriteStop::Limit(e)))?;
                        since_look = 0;
                        continue;
                    }
                },
                Room::Unknown | Room::Full => match wait_writable(fd) {
                    // Linux: a writable pipe has a free page slot.
                    Ready::Yes if fifo_room(fd, 0) == Room::Unknown => {
                        rest.len().min(libc::PIPE_BUF)
                    }
                    // A reader that went away (or an error): the write that
                    // follows reports it, as a plain write would.
                    Ready::Hangup => rest.len().min(libc::PIPE_BUF),
                    // macOS: read the room again; asked here too, so `poll`
                    // and `fstat` disagreeing cannot spin past the deadline.
                    Ready::Yes | Ready::NotYet => {
                        look().map_err(|e| stop(done, WriteStop::Limit(e)))?;
                        since_look = 0;
                        continue;
                    }
                    // Not a descriptor `poll` understands: write as before.
                    Ready::Unknown => {
                        kind = FdKind::Blocking;
                        rest.len()
                    }
                },
            },
            FdKind::Socket if !SOCKET_DONTWAIT => match wait_writable(fd) {
                Ready::Yes | Ready::Hangup => rest.len().min(SOCKET_CHUNK),
                Ready::NotYet => {
                    look().map_err(|e| stop(done, WriteStop::Limit(e)))?;
                    since_look = 0;
                    continue;
                }
                Ready::Unknown => {
                    kind = FdKind::Blocking;
                    rest.len()
                }
            },
            _ => rest.len(),
        };
        let ptr = rest.as_ptr().cast::<libc::c_void>();
        // SAFETY: `ptr` and `n` describe the live `rest` slice (n <= len).
        let r = unsafe {
            if kind == FdKind::Socket && SOCKET_DONTWAIT {
                libc::send(fd, ptr, n, SEND_FLAGS)
            } else {
                libc::write(fd, ptr, n)
            }
        };
        if r > 0 {
            let r = r as usize;
            done += r;
            since_look += r;
            if since_look >= LOOK_EVERY {
                look().map_err(|e| stop(done, WriteStop::Limit(e)))?;
                since_look = 0;
            }
            continue;
        }
        if r == 0 {
            // As std's `write_all`: no progress on a non-empty buffer is an
            // error, not a reason to try again.
            return Err(stop(
                done,
                WriteStop::Io(std::io::ErrorKind::WriteZero.into()),
            ));
        }
        let err = std::io::Error::last_os_error();
        match err.raw_os_error() {
            Some(libc::EINTR) => {
                look().map_err(|e| stop(done, WriteStop::Limit(e)))?;
                since_look = 0;
            }
            // A full socket, or a pipe someone else made non-blocking.
            Some(e) if e == libc::EAGAIN || e == libc::EWOULDBLOCK => {
                if wait_writable(fd) == Ready::Unknown {
                    kind = FdKind::Blocking;
                }
                look().map_err(|e| stop(done, WriteStop::Limit(e)))?;
                since_look = 0;
            }
            _ => return Err(stop(done, WriteStop::Io(err))),
        }
    }
    Ok(())
}

/// Linux pipes take `pwritev2(RWF_NOWAIT)`: non-blocking for that one call,
/// with exactly a plain write's room. `poll` alone undercounts it: it calls a
/// pipe full once its 16 page slots are in use, while a small write still
/// fits in the last page (an undrained pipe held 4 KiB less than without a
/// limit). Set once a kernel refuses the flag; `poll` then.
#[cfg(target_os = "linux")]
static NOWAIT_UNSUPPORTED: AtomicBool = AtomicBool::new(false);

/// `send` without blocking, for this one call, and without `SIGPIPE`, so a
/// peer that went away is `EPIPE` as a plain `write` is under the Rust
/// runtime (which ignores `SIGPIPE`). Used only where [`SOCKET_DONTWAIT`].
#[cfg(any(target_os = "linux", target_os = "android"))]
const SEND_FLAGS: libc::c_int = libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const SEND_FLAGS: libc::c_int = 0;

/// How much a pipe takes without blocking, where the system says.
// Only macOS says; elsewhere every pipe is `Unknown`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(PartialEq, Eq, Debug)]
enum Room {
    /// Write this many bytes (never more than asked): they go in at once.
    Take(usize),
    /// No room the system can vouch for, and `poll` would not say when (it
    /// reads the same figure `fstat` does): wait until `st_blksize -
    /// st_size` is at least this much ([`wait_drained`]), then look again.
    Drain(i64),
    /// Full at its largest: wait in `poll` for the reader.
    Full,
    /// The system does not say: trust `poll`.
    Unknown,
}

/// What a macOS pipe's `st_blksize` never goes below: XNU reports
/// `MAX(PIPE_SIZE, buffer size)` (`MAX_PIPESIZE` in `sys_pipe.c`) to `fstat`,
/// `poll` and `kqueue` alike, whatever the buffer really is (#1694).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MACOS_PIPE_SIZE: i64 = 16 << 10;

/// The largest a macOS pipe grows to (`BIG_PIPE_SIZE` in XNU's
/// `sys_pipe.c`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MACOS_BIG_PIPE: i64 = 64 << 10;

/// The least a written macOS pipe holds: `PIPE_BUF`, the smallest of XNU's
/// `pipesize_blocks`, which the kernel hands out even when the system is out
/// of pipe memory (it then cannot grow the pipe, and a write that does not
/// fit sleeps).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MACOS_LEAST_PIPE: i64 = 512;

/// The room in a macOS pipe for a write of `want` bytes, from `fstat`'s
/// `st_blksize` (`size`) and `st_size` (`held`), the most this pipe was seen
/// to hold (`seen`), and `can_grow`, asked only when needed: whether the
/// kernel can grow a pipe right now ([`pipes_can_grow`]).
///
/// `size` overstates a buffer smaller than 16 KiB (see [`MACOS_PIPE_SIZE`]):
/// out of pipe memory a pipe holds 512 bytes and reports 16 KiB, and a write
/// of the "free" 15 KiB then sleeps past any deadline (#1694). So the room
/// counted on is what the buffer is known to hold (512 bytes, what it holds
/// now or was seen to hold, or `size` itself above 16 KiB), and more only
/// when the kernel can grow the pipe to fit, as it does for a plain write.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_room(
    size: i64,
    held: i64,
    seen: i64,
    want: usize,
    can_grow: &mut dyn FnMut() -> bool,
) -> Room {
    if size <= 0 || held < 0 {
        return Room::Unknown;
    }
    let free = size - held;
    let known = if size > MACOS_PIPE_SIZE {
        size
    } else {
        MACOS_LEAST_PIPE.max(seen).max(held)
    };
    let sure = (known - held).max(0);
    let upto = |n: i64| Room::Take(want.min(usize::try_from(n).unwrap_or(0)));
    if i64::try_from(want).is_ok_and(|w| w <= sure) {
        return Room::Take(want);
    }
    if known >= size {
        // `size` is the buffer's own.
        return if free > 0 {
            upto(free)
        } else if size < MACOS_BIG_PIPE {
            // Full below its largest: a small write grows it, as a plain
            // write would, if the kernel has the memory. If not, `poll` is
            // right about this pipe (it has no room at all): wait there.
            if can_grow() {
                upto(MACOS_LEAST_PIPE)
            } else {
                Room::Full
            }
        } else {
            Room::Full
        };
    }
    // The buffer may be as small as `known`: write past it only if the
    // kernel can grow the pipe to fit.
    if can_grow() {
        upto(free)
    } else if sure > 0 {
        upto(sure)
    } else {
        // Wake once `MACOS_LEAST_PIPE` bytes of the known buffer are free
        // (for a 512-byte pipe: once it is empty, which is also when XNU
        // wakes a waiting writer).
        Room::Drain(size - known + MACOS_LEAST_PIPE)
    }
}

/// The most each recent macOS pipe was seen to hold, by descriptor and
/// `st_ino` (unique to a live pipe): a pipe that held more than 512 bytes has
/// a buffer at least that big (XNU does not shrink one). Forgotten when the
/// descriptor is looked at again ([`forget_pipe`], once per run). A fixed
/// table: stdout and stderr, and room to spare.
#[cfg(target_os = "macos")]
static SEEN: Mutex<[(libc::c_int, u64, i64); 4]> = Mutex::new([(-1, 0, 0); 4]);

/// Note that the pipe `fd` (`st_ino` `ino`) holds `held` bytes, and return
/// the most it was seen to hold.
#[cfg(target_os = "macos")]
fn seen_held(fd: libc::c_int, ino: u64, held: i64) -> i64 {
    let mut seen = SEEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(slot) = seen.iter_mut().find(|s| s.0 == fd && s.1 == ino) {
        slot.2 = slot.2.max(held);
        return slot.2;
    }
    if held > MACOS_LEAST_PIPE {
        // A slot of this descriptor (an older pipe), else a free one, else
        // the first.
        let i = seen
            .iter()
            .position(|s| s.0 == fd)
            .or_else(|| seen.iter().position(|s| s.0 < 0))
            .unwrap_or(0);
        seen[i] = (fd, ino, held);
    }
    held
}

/// Forget what was seen of the pipe on `fd` (it may be another pipe now).
pub(crate) fn forget_pipe(fd: libc::c_int) {
    #[cfg(target_os = "macos")]
    {
        let mut seen = SEEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for slot in seen.iter_mut().filter(|s| s.0 == fd) {
            *slot = (-1, 0, 0);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = fd;
}

/// What the probe pipe is offered: more than the 512 bytes a pipe gets when
/// the system is out of pipe memory.
#[cfg(target_os = "macos")]
const PROBE: usize = 1024;

/// Whether the kernel can grow a pipe now: a fresh pipe of our own (so
/// `O_NONBLOCK` touches no one else's file) takes all of a [`PROBE`]-byte
/// write only if the system has pipe memory to give; out of it, the pipe gets
/// 512 bytes and the write stops there. About 2 µs. A probe that fails (no
/// descriptor left) says no.
#[cfg(target_os = "macos")]
fn pipes_can_grow() -> bool {
    use std::os::fd::AsRawFd as _;
    #[cfg(test)]
    if let Some(forced) = tests::GROW.with(std::cell::Cell::get) {
        return forced;
    }
    let now = Instant::now();
    let mut said_no = SAID_NO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if said_no.is_some_and(|at| now.duration_since(at) < NO_HOLDS_FOR) {
        return false;
    }
    let grows = std::io::pipe().is_ok_and(|(_reader, writer)| {
        let fd = writer.as_raw_fd();
        let offer = [0u8; PROBE];
        // SAFETY: flag change on a descriptor this closure alone owns, then
        // a write of a live stack buffer.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            flags >= 0
                && libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) == 0
                && libc::write(fd, offer.as_ptr().cast(), PROBE) == PROBE as isize
        }
    });
    *said_no = (!grows).then_some(now);
    grows
}

/// When [`pipes_can_grow`] last said no. A no is trusted for
/// [`NO_HOLDS_FOR`] (it only keeps writes small); a yes is never kept, since
/// a write trusted on a stale yes could sleep past the deadline.
#[cfg(target_os = "macos")]
static SAID_NO: Mutex<Option<Instant>> = Mutex::new(None);

/// How long a no from [`pipes_can_grow`] is trusted: the polling interval.
#[cfg(target_os = "macos")]
const NO_HOLDS_FOR: Duration = Duration::from_millis(POLL_MS as u64);

/// A macOS pipe's room for a write of `want` bytes: `fstat` on either end
/// gives the buffer's size as `st_blksize` (but see [`macos_room`]) and the
/// bytes in it as `st_size`.
#[cfg(target_os = "macos")]
fn fifo_room(fd: libc::c_int, want: usize) -> Room {
    // SAFETY: `fstat` fills the zeroed struct or fails; nothing else is read.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut st) } != 0 {
        return Room::Unknown;
    }
    let (size, held) = (i64::from(st.st_blksize), st.st_size);
    let seen = seen_held(fd, st.st_ino, held);
    macos_room(size, held, seen, want, &mut pipes_can_grow)
}

/// Elsewhere `poll` is the measure (Linux: a writable pipe has a free page
/// slot, so a write of `PIPE_BUF` returns at once).
#[cfg(not(target_os = "macos"))]
fn fifo_room(_fd: libc::c_int, _want: usize) -> Room {
    Room::Unknown
}

/// Wait up to [`POLL_MS`] for the macOS pipe `fd` to have `lowat` bytes
/// free by the kernel's own count (`st_blksize - st_size`): `kqueue`'s
/// `EVFILT_WRITE` with `NOTE_LOWAT` reports exactly that figure and wakes
/// when the reader drains it, where `poll` wakes at 512 free by the same
/// overstated figure. If `kqueue` fails, a plain sleep of the interval.
#[cfg(target_os = "macos")]
fn wait_drained(fd: libc::c_int, lowat: i64) -> Ready {
    use std::os::fd::FromRawFd as _;
    let nap = || {
        std::thread::sleep(Duration::from_millis(POLL_MS as u64));
        Ready::NotYet
    };
    // SAFETY: `kqueue` returns a new descriptor or -1.
    let kq = unsafe { libc::kqueue() };
    if kq < 0 {
        return nap();
    }
    // SAFETY: `kq` is a fresh descriptor this function alone owns; the
    // `OwnedFd` closes it.
    let kq = unsafe { std::os::fd::OwnedFd::from_raw_fd(kq) };
    let change = libc::kevent {
        ident: fd as libc::uintptr_t,
        filter: libc::EVFILT_WRITE,
        flags: libc::EV_ADD | libc::EV_ONESHOT,
        fflags: libc::NOTE_LOWAT,
        data: lowat as libc::intptr_t,
        udata: std::ptr::null_mut(),
    };
    // SAFETY: an all-zero `kevent` is a valid value for the kernel to fill.
    let mut got: libc::kevent = unsafe { std::mem::zeroed() };
    let wait = libc::timespec {
        tv_sec: 0,
        tv_nsec: libc::c_long::from(POLL_MS) * 1_000_000,
    };
    use std::os::fd::AsRawFd as _;
    // SAFETY: one change and room for one event, both live; a valid timeout.
    let r = unsafe { libc::kevent(kq.as_raw_fd(), &change, 1, &mut got, 1, &wait) };
    match r {
        0 => Ready::NotYet,
        1.. if got.flags & libc::EV_ERROR != 0 => nap(),
        1.. if got.flags & libc::EV_EOF != 0 => Ready::Hangup,
        1.. => Ready::Yes,
        _ if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) => Ready::NotYet,
        _ => nap(),
    }
}

/// Only macOS pipes ask for [`Room::Drain`].
#[cfg(not(target_os = "macos"))]
fn wait_drained(_fd: libc::c_int, _lowat: i64) -> Ready {
    std::thread::sleep(Duration::from_millis(POLL_MS as u64));
    Ready::NotYet
}

#[derive(PartialEq, Eq)]
enum Ready {
    Yes,
    /// Hung up or failed: a write would return at once with the error.
    Hangup,
    NotYet,
    Unknown,
}

/// Wait up to `ms` for `fd` to take a write.
fn poll_out(fd: libc::c_int, ms: libc::c_int) -> Ready {
    let mut p = libc::pollfd {
        fd,
        events: libc::POLLOUT,
        revents: 0,
    };
    // SAFETY: one valid `pollfd`, count 1.
    let r = unsafe { libc::poll(&mut p, 1, ms) };
    if r < 0 {
        return match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::EINTR) | Some(libc::EAGAIN) => Ready::NotYet,
            _ => Ready::Unknown,
        };
    }
    if r == 0 {
        Ready::NotYet
    } else if p.revents & libc::POLLNVAL != 0 {
        Ready::Unknown
    } else if p.revents & (libc::POLLERR | libc::POLLHUP) != 0 {
        Ready::Hangup
    } else {
        Ready::Yes
    }
}

fn wait_writable(fd: libc::c_int) -> Ready {
    poll_out(fd, POLL_MS)
}

// ---------------------------------------------------------------------
// Stdout's line buffer
// ---------------------------------------------------------------------

/// The capacity of std's stdout buffer (`LineWriter::new`: 1024 bytes).
/// The flush points below follow from it, pinned against the plain path by
/// `tests/stdout_deadline.rs` (1023, 1024, 1025 bytes; 1023 + 1; 1023 + 1 +
/// 1; 1000 + 100).
const CAPACITY: usize = 1024;

/// Program stdout written on the timed path and not yet sent: std's
/// `LineWriter` buffer, kept here because the timed path cannot write
/// through std's (its flush would block). Never more than [`CAPACITY`].
///
/// One interpreter owns it at a time (`owner`, an `Interp`'s `host_id`; 0
/// for none): the first to write while it is empty claims it, and it is
/// free again once empty. Another interpreter's writes meanwhile go straight
/// to the descriptor ([`LineWrite::NotOwner`]), and its `Drop` never touches
/// it, so one interpreter cannot send another's partial line early, drop it,
/// or wait on it.
///
/// `send_by` is set when a timed run ended with bytes here that are sent
/// later (a run that failed: they leave after its error report, as without
/// a limit): the deadline the later send ([`send_line`]) is held to.
struct Line {
    buf: Vec<u8>,
    owner: u64,
    send_by: Option<Instant>,
    /// The run that recorded `send_by` had finished (see [`end_of_run`]).
    finished: bool,
}

static LINE: Mutex<Line> = Mutex::new(Line {
    buf: Vec::new(),
    owner: 0,
    send_by: None,
    finished: false,
});

/// The least time a send at or after the end of a run gets, even when the
/// run's own deadline has passed: a run stopped by its time limit still
/// sends its last partial line to a reader that is taking it (as the base
/// and an unlimited run do), and gives up this soon after on one that is
/// not. Two polling intervals plus scheduling slack: enough for a drained
/// pipe or socket to take std's 1024-byte buffer, short against any limit.
pub(crate) const END_GRACE: Duration = Duration::from_millis(50);

/// The owner of [`LINE`], 0 for none: what a reader that must not wait
/// on the lock (`Drop`, the plain path) looks at first. Written only with
/// the lock held.
static OWNER: AtomicU64 = AtomicU64::new(0);

/// Whether interpreter `id` holds bytes in the line buffer.
pub(crate) fn owned_by(id: u64) -> bool {
    OWNER.load(Ordering::Relaxed) == id
}

/// Take `mutex` without waiting past `look`: try, and between tries ask
/// `look` (a thread stuck in a write may hold it).
fn lock_within<'a, T>(
    mutex: &'a Mutex<T>,
    look: &mut dyn FnMut() -> Result<(), PsError>,
) -> Result<std::sync::MutexGuard<'a, T>, PsError> {
    loop {
        match mutex.try_lock() {
            Ok(guard) => return Ok(guard),
            // A panic mid-write poisons it; what it holds is still the output.
            Err(std::sync::TryLockError::Poisoned(p)) => return Ok(p.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => {
                look()?;
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }
}

fn lock_line() -> std::sync::MutexGuard<'static, Line> {
    LINE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Keep [`OWNER`] in step after `line` changed: the buffer is free once
/// empty.
fn settle(line: &mut Line) {
    if line.buf.is_empty() {
        line.owner = 0;
        line.send_by = None;
        line.finished = false;
    }
    OWNER.store(line.owner, Ordering::Relaxed);
}

/// Serialises the timed stderr writes of several threads, as std's stderr
/// lock does for its own, but taken within the deadline.
static STDERR: Mutex<()> = Mutex::new(());

/// A timed write to stderr (unbuffered, as std's is).
pub(crate) fn stderr_write(
    kind: FdKind,
    bytes: &[u8],
    look: &mut dyn FnMut() -> Result<(), PsError>,
) -> Result<(), WriteStop> {
    let _guard = lock_within(&STDERR, look).map_err(WriteStop::Limit)?;
    write_all(2, kind, bytes, look).map_err(|s| s.why)
}

/// What [`line_write`] did.
pub(crate) enum LineWrite {
    /// Written as std's `LineWriter` would have.
    Done,
    /// Another interpreter owns the buffer: the caller writes its bytes
    /// itself, straight through.
    NotOwner,
}

/// Write `bytes` to stdout (fd 1, of `kind`) for interpreter `id` as std's
/// `LineWriter` would, then flush when `flush` is set: the same bytes leave
/// at the same call, and an error is this call's.
pub(crate) fn line_write(
    id: u64,
    kind: FdKind,
    bytes: &[u8],
    flush: bool,
    look: &mut dyn FnMut() -> Result<(), PsError>,
) -> Result<LineWrite, WriteStop> {
    let mut line = lock_within(&LINE, look).map_err(WriteStop::Limit)?;
    if line.owner != 0 && line.owner != id {
        return Ok(LineWrite::NotOwner);
    }
    line.owner = id;
    // A run is writing: its own deadline governs the buffer again.
    line.send_by = None;
    line.finished = false;
    let mut out = LineOut {
        buf: &mut line.buf,
        kind,
        look,
    };
    let mut r = out.write_all(bytes);
    if r.is_ok() && flush {
        r = out.flush_buf();
    }
    settle(&mut line);
    r.map(|()| LineWrite::Done)
}

/// A write of `bytes` straight to stdout, for an interpreter that does not
/// own the line buffer.
pub(crate) fn direct_write(
    kind: FdKind,
    bytes: &[u8],
    look: &mut dyn FnMut() -> Result<(), PsError>,
) -> Result<(), WriteStop> {
    write_all(1, kind, bytes, look).map_err(|s| s.why)
}

struct LineOut<'a, 'b> {
    buf: &'a mut Vec<u8>,
    kind: FdKind,
    look: &'b mut dyn FnMut() -> Result<(), PsError>,
}

impl LineOut<'_, '_> {
    /// Straight to the descriptor (std's `inner.write_all`): a stop loses
    /// the bytes not written, as there.
    fn direct(&mut self, bytes: &[u8]) -> Result<(), WriteStop> {
        write_all(1, self.kind, bytes, self.look).map_err(|s| s.why)
    }

    /// `BufWriter::flush_buf`: what was written leaves the buffer, the rest
    /// stays for a later flush.
    fn flush_buf(&mut self) -> Result<(), WriteStop> {
        if self.buf.is_empty() {
            return Ok(());
        }
        match write_all(1, self.kind, self.buf, self.look) {
            Ok(()) => {
                self.buf.clear();
                Ok(())
            }
            Err(s) => {
                self.buf.drain(..s.written);
                Err(s.why)
            }
        }
    }

    /// `BufWriter::write_all`.
    fn buffered_write_all(&mut self, bytes: &[u8]) -> Result<(), WriteStop> {
        let spare = CAPACITY.saturating_sub(self.buf.len());
        if bytes.len() < spare {
            self.buf.extend_from_slice(bytes);
            return Ok(());
        }
        if bytes.len() > spare {
            self.flush_buf()?;
        }
        if bytes.len() >= CAPACITY {
            self.direct(bytes)
        } else {
            self.buf.extend_from_slice(bytes);
            Ok(())
        }
    }

    /// `LineWriterShim::write_all`.
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), WriteStop> {
        match bytes.iter().rposition(|&b| b == b'\n') {
            None => {
                if self.buf.last() == Some(&b'\n') {
                    self.flush_buf()?;
                }
                self.buffered_write_all(bytes)
            }
            Some(i) => {
                let (lines, tail) = bytes.split_at(i + 1);
                if self.buf.is_empty() {
                    self.direct(lines)?;
                } else {
                    self.buffered_write_all(lines)?;
                    self.flush_buf()?;
                }
                self.buffered_write_all(tail)
            }
        }
    }
}

/// Send what the line buffer holds now: what std's flush does where the CLI
/// flushes its stdout (its own output, the REPL prompt, the end of `main`),
/// and where the owner is dropped. A write that fails keeps the bytes not
/// written in the buffer, as std's `flush_buf` does, so the next flush fails
/// again, and returns the error: a reader that went away still shows at the
/// CLI's last flush (Codex round 2, R1).
///
/// With no deadline recorded it waits as long as std's flush would. With
/// one (a timed run left bytes here, [`end_of_run`]) it waits until that
/// deadline, but at least [`END_GRACE`] from now, then drops what is left
/// and returns `Ok` (a caller such as the CLI's `stdout_text` must not fail
/// on it): a failed run already reported its error, and a finished run's
/// drop is noted for [`stdout_dropped_at_limit`].
///
/// `only` limits it to one owner (`Drop`, the plain path); `None` sends
/// whatever is there (the CLI, which runs one interpreter).
pub(crate) fn send_line(only: Option<u64>) -> std::io::Result<()> {
    if only.is_some_and(|id| !owned_by(id)) {
        return Ok(());
    }
    let mut line = lock_line();
    if only.is_some_and(|id| line.owner != id) || line.buf.is_empty() {
        return Ok(());
    }
    let kind = classify(1);
    let by = line.send_by.map(|t| t.max(Instant::now() + END_GRACE));
    let mut look = || match by {
        Some(t) if Instant::now() >= t => Err(PsError::TimeExceeded),
        _ => Ok(()),
    };
    let r = match write_all(1, kind, &line.buf, &mut look) {
        Ok(()) => {
            line.buf.clear();
            Ok(())
        }
        // Past the recorded deadline: what is left is dropped, and noted
        // when a finished run left it (the CLI reports the limit at exit).
        Err(Stopped {
            why: WriteStop::Limit(_),
            ..
        }) => {
            if line.finished {
                DROPPED_AT_LIMIT.store(true, Ordering::Relaxed);
            }
            line.buf.clear();
            Ok(())
        }
        Err(Stopped {
            written,
            why: WriteStop::Io(e),
        }) => {
            line.buf.drain(..written);
            Err(e)
        }
    };
    settle(&mut line);
    r
}

/// Give up `id`'s ownership of the line buffer (its `Drop`, after a send
/// that failed): the bytes stay, for the CLI's last flush to report, and the
/// next interpreter to write claims them with the buffer.
pub(crate) fn release(id: u64) {
    if !owned_by(id) {
        return;
    }
    let mut line = lock_line();
    if line.owner == id {
        line.owner = 0;
        OWNER.store(0, Ordering::Relaxed);
    }
}

/// At the end of a run under a time limit (or when its interpreter is
/// dropped), with bytes of `id`'s in the line buffer: record the deadline
/// the send of them is held to. Nothing is written here and no room is
/// predicted: they leave where std's buffer would be flushed (the CLI's
/// flush points, the owner's next plain write or its `Drop`), through the
/// timed writer, and past the deadline [`send_line`] drops them.
/// `deadline` is the run's own, but at least [`END_GRACE`] from now (and
/// the send gets at least that much from its own start).
///
/// `finished`: the run finished, so a drop is the run's only sign of the
/// limit, and [`stdout_dropped_at_limit`] says so for the CLI to report. A
/// run that failed has reported its own error already.
///
/// `keep`: leave a deadline already recorded (a `Drop` after the run ended).
pub(crate) fn end_of_run(id: u64, finished: bool, deadline: Instant, keep: bool) {
    if !owned_by(id) {
        return;
    }
    let deadline = deadline.max(Instant::now() + END_GRACE);
    let mut look = || {
        if Instant::now() >= deadline {
            Err(PsError::TimeExceeded)
        } else {
            Ok(())
        }
    };
    let Ok(mut line) = lock_within(&LINE, &mut look) else {
        return;
    };
    if line.owner != id || line.buf.is_empty() || (keep && line.send_by.is_some()) {
        return;
    }
    line.send_by = Some(deadline);
    line.finished = finished;
}

/// Set once [`send_line`] dropped bytes a finished timed run left, because
/// the deadline passed before stdout took them.
static DROPPED_AT_LIMIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a finished timed run's stdout was dropped at its time limit: the
/// run itself succeeded, so the CLI reports the limit at its exit.
pub(crate) fn stdout_dropped_at_limit() -> bool {
    DROPPED_AT_LIMIT.load(Ordering::Relaxed)
}

/// Write what the line buffer holds for a process about to exit from another
/// thread (the CLI's parent-gone watch), then drop it. No lock is waited on
/// (the main thread may be stuck in a write holding it), and the write waits
/// for room at most once, one polling interval: what stdout takes by then is
/// sent, the rest dropped.
pub(crate) fn drain_now() {
    let mut line = match LINE.try_lock() {
        Ok(line) => line,
        Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    let mut first = true;
    let kind = classify(1);
    // Only a pipe or a socket ever filled it; a descriptor now of another
    // kind (moved since) is not written, as a plain write there may block.
    if kind == FdKind::Blocking {
        line.buf.clear();
        settle(&mut line);
        return;
    }
    let _ = write_all(1, kind, &line.buf, &mut || {
        if std::mem::take(&mut first) {
            Ok(())
        } else {
            Err(PsError::Interrupted)
        }
    });
    line.buf.clear();
    settle(&mut line);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::sync::mpsc;
    use std::time::Duration;

    // The pipe tests below fill a pipe and expect it to hold what a pipe
    // normally does (#1646). A Mac short of pipe memory hands out pipes of 512
    // bytes that cannot grow (while `fstat` still says 16 KiB), where these
    // tests fail or never end. So each one measures a fresh pipe first and
    // skips (or fails, with `PSCAT_REQUIRE_PIPE_TESTS` set, as CI does), and
    // any test that can block runs under `guarded`. Mirrors
    // `tests/common/mod.rs`, which a unit test cannot reach.

    /// What a normal pipe holds: 64 KiB (16 pages on Linux, what a macOS pipe
    /// grows to).
    const NORMAL_PIPE: usize = 64 << 10;

    /// How long a test that can block may take: far longer than any of them
    /// needs, short enough that a hung gate fails in under a minute.
    const WATCHDOG: Duration = Duration::from_secs(30);

    /// What a fresh pipe takes before it refuses a byte, filled non-blocking
    /// in pages and then single bytes (so a macOS pipe grows to its largest).
    fn pipe_capacity() -> usize {
        let (_reader, writer) = std::io::pipe().expect("pipe");
        let fd = writer.as_raw_fd();
        set_nonblocking(fd);
        let mut n = 0;
        for piece in [4096usize, 1] {
            let chunk = vec![b'#'; piece];
            // SAFETY: a write of a live buffer.
            while let r @ 1.. = unsafe { libc::write(fd, chunk.as_ptr().cast(), piece) } {
                n += r as usize;
            }
        }
        n
    }

    /// What a test does about a pipe's capacity, as a pure decision:
    /// `Ok(true)` run, `Ok(false)` skip, `Err` required but too small.
    fn pipe_decision(capacity: usize, needed: usize, require: bool) -> Result<bool, String> {
        if capacity >= needed {
            Ok(true)
        } else if require {
            Err(format!(
                "PSCAT_REQUIRE_PIPE_TESTS is set but a fresh pipe holds {capacity} bytes \
                 and this test needs {needed}; it would have been skipped"
            ))
        } else {
            Ok(false)
        }
    }

    /// True when a fresh pipe holds at least `needed` bytes. Otherwise skips
    /// with a line on stderr (straight to it: libtest hides `eprintln!` of a
    /// passing test), or panics when `PSCAT_REQUIRE_PIPE_TESTS` is set.
    fn pipes_hold(needed: usize) -> bool {
        use std::io::Write as _;
        let require =
            std::env::var_os("PSCAT_REQUIRE_PIPE_TESTS").is_some_and(|v| !v.is_empty() && v != "0");
        let capacity = pipe_capacity();
        let thread = std::thread::current();
        let test = thread.name().unwrap_or("(unnamed test)");
        match pipe_decision(capacity, needed, require) {
            Ok(true) => true,
            Ok(false) => {
                let _ = writeln!(
                    std::io::stderr(),
                    "SKIPPED (a pipe holds {capacity} bytes here, the test needs {needed}): {test}"
                );
                false
            }
            Err(why) => panic!("{test}: {why}"),
        }
    }

    /// Run `work` on a thread of its own and wait [`WATCHDOG`] for it, so a
    /// write the kernel never finishes fails the test and cannot hang the
    /// gate. On a timeout `unblock` runs (the tests close the pipe's read end,
    /// which wakes a blocked writer with `EPIPE`) and the test fails. A panic
    /// in `work` is the test's panic.
    fn guarded<T: Send + 'static>(
        what: &str,
        unblock: impl FnOnce(),
        work: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        guarded_for(WATCHDOG, what, unblock, work)
    }

    fn guarded_for<T: Send + 'static>(
        limit: Duration,
        what: &str,
        unblock: impl FnOnce(),
        work: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        let (done, wait) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _ = done.send(work());
        });
        match wait.recv_timeout(limit) {
            Ok(v) => {
                worker.join().expect("the worker thread");
                v
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => match worker.join() {
                Err(panic) => std::panic::resume_unwind(panic),
                Ok(()) => unreachable!("the worker ended without a result"),
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {
                unblock();
                let freed = wait.recv_timeout(Duration::from_secs(5)).is_ok();
                panic!(
                    "{what}: still blocked after {limit:?} ({}); a pipe short of kernel \
                     memory cannot take the write (#1646)",
                    if freed {
                        "ended once its pipe was closed"
                    } else {
                        "its thread is left behind"
                    }
                );
            }
        }
    }

    /// A full pipe stops the write at the first look that says so, with the
    /// pipe's worth written and nothing past it.
    #[test]
    fn a_full_pipe_stops_at_the_look() {
        if !pipes_hold(NORMAL_PIPE) {
            return;
        }
        const SIZE: usize = 4 << 20;
        let (reader, writer) = std::io::pipe().expect("pipe");
        let mut reader = Some(reader);
        let r = guarded(
            "a full pipe",
            || drop(reader.take()),
            move || {
                let data = vec![7u8; SIZE];
                let mut looks = 0;
                // The writer drops with the closure, before the reader reads.
                write_all(writer.as_raw_fd(), FdKind::Fifo, &data, &mut || {
                    looks += 1;
                    if looks >= 3 {
                        Err(PsError::TimeExceeded)
                    } else {
                        Ok(())
                    }
                })
            },
        );
        let Err(Stopped {
            written,
            why: WriteStop::Limit(PsError::TimeExceeded),
        }) = r
        else {
            panic!("{r:?}");
        };
        let mut held = Vec::new();
        reader
            .expect("the reader")
            .read_to_end(&mut held)
            .expect("read");
        assert_eq!(held.len(), written);
        assert!(!held.is_empty() && held.len() < SIZE);
        assert!(held.iter().all(|&b| b == 7));
    }

    /// A deadline already past stops the write before its first byte.
    #[test]
    fn a_past_deadline_writes_nothing() {
        let (mut reader, writer) = std::io::pipe().expect("pipe");
        let r = write_all(writer.as_raw_fd(), FdKind::Fifo, b"abc", &mut || {
            Err(PsError::TimeExceeded)
        });
        assert!(matches!(r, Err(Stopped { written: 0, .. })));
        drop(writer);
        let mut held = Vec::new();
        reader.read_to_end(&mut held).expect("read");
        assert!(held.is_empty());
    }

    /// A drained pipe gets every byte, in order.
    #[test]
    fn a_drained_pipe_gets_everything() {
        let (mut reader, writer) = std::io::pipe().expect("pipe");
        let data: Vec<u8> = (0..(1u32 << 20)).map(|i| (i % 251) as u8).collect();
        let expect = data.clone();
        let t = std::thread::spawn(move || {
            let mut all = Vec::new();
            reader.read_to_end(&mut all).expect("read");
            all
        });
        // Closing the pipe is not an option here: the reader thread has it.
        let r = guarded(
            "a drained pipe",
            || {},
            move || write_all(writer.as_raw_fd(), FdKind::Fifo, &data, &mut || Ok(())),
        );
        assert!(r.is_ok());
        assert_eq!(t.join().expect("reader"), expect);
    }

    /// A closed reader is `EPIPE`, as for a plain write.
    #[test]
    fn a_closed_pipe_is_epipe() {
        let (reader, writer) = std::io::pipe().expect("pipe");
        drop(reader);
        let r = write_all(writer.as_raw_fd(), FdKind::Fifo, b"x", &mut || Ok(()));
        match r {
            Err(Stopped {
                why: WriteStop::Io(e),
                ..
            }) => assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe),
            other => panic!("{other:?}"),
        }
    }

    fn set_nonblocking(fd: libc::c_int) {
        // SAFETY: flag change on a descriptor this test owns alone.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }

    /// Fill `fd` (made non-blocking) until it refuses a byte, then make it
    /// blocking again, as a child's stdout would be.
    fn fill_blocking(fd: libc::c_int) {
        set_nonblocking(fd);
        let chunk = vec![b'#'; 4096];
        for n in [4096usize, 1] {
            // SAFETY: a write of a live buffer.
            while unsafe { libc::write(fd, chunk.as_ptr().cast(), n) } > 0 {}
        }
        // SAFETY: flag change on a descriptor this test owns alone.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK);
        }
    }

    /// A look that allows the first ask and stops every later one: a write
    /// that had to wait for room stops at once.
    fn first_look_only() -> impl FnMut() -> Result<(), PsError> {
        let mut first = true;
        move || {
            if std::mem::take(&mut first) {
                Ok(())
            } else {
                Err(PsError::TimeExceeded)
            }
        }
    }

    /// A full stream socket whose reader never reads stops the write at the
    /// look (the end of a run on macOS hung here, #1465 confirmation round).
    #[test]
    fn a_full_socket_stops_at_the_look() {
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        let r = guarded(
            "a full socket",
            // Closing our end wakes a writer blocked on the socket.
            || drop(ours),
            move || {
                let fd = theirs.as_raw_fd();
                fill_blocking(fd);
                write_all(fd, FdKind::Socket, b"A", &mut first_look_only())
            },
        );
        assert!(
            matches!(
                r,
                Err(Stopped {
                    written: 0,
                    why: WriteStop::Limit(PsError::TimeExceeded)
                })
            ),
            "{r:?}"
        );
    }

    /// A pipe with room left in its last page takes a small write without
    /// waiting: no false stop at the end of a run. (On Linux `poll` calls
    /// this state full: 15 full pages and part of a 16th.)
    #[test]
    fn a_nearly_full_pipe_takes_a_small_write_at_once() {
        // 15 pages and 3000 bytes of the 16th: needs a pipe of 16 pages.
        if !pipes_hold(NORMAL_PIPE) {
            return;
        }
        let (reader, writer) = std::io::pipe().expect("pipe");
        let mut reader = Some(reader);
        let r = guarded(
            "a nearly full pipe",
            || drop(reader.take()),
            move || {
                let fd = writer.as_raw_fd();
                set_nonblocking(fd);
                let page = vec![b'#'; 4096];
                for _ in 0..15 {
                    // SAFETY: a write of a live buffer.
                    let n = unsafe { libc::write(fd, page.as_ptr().cast(), 4096) };
                    assert_eq!(n, 4096, "the pipe took less than a page: it shrank");
                }
                // SAFETY: as above.
                let n = unsafe { libc::write(fd, page.as_ptr().cast(), 3000) };
                assert_eq!(n, 3000, "the pipe took less than 3000 bytes: it shrank");
                let r = write_all(fd, FdKind::Fifo, &page[..1024], &mut first_look_only());
                drop(writer);
                r
            },
        );
        assert!(r.is_ok(), "{r:?}");
    }

    /// The watchdog fails a test whose work never ends, and says so: a write
    /// to a full pipe nobody reads, ended by closing the pipe's read end.
    #[test]
    fn the_watchdog_fails_a_write_that_never_ends() {
        let (reader, writer) = std::io::pipe().expect("pipe");
        let mut reader = Some(reader);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            guarded_for(
                Duration::from_millis(300),
                "a blocked write",
                || drop(reader.take()),
                move || {
                    let fd = writer.as_raw_fd();
                    fill_blocking(fd);
                    // A plain blocking write: nothing stops it but the close.
                    let one = *b"x";
                    // SAFETY: a write of a live buffer.
                    unsafe { libc::write(fd, one.as_ptr().cast(), 1) }
                },
            )
        }));
        let panic = failed.expect_err("the watchdog must fail the test");
        let said = panic.downcast_ref::<String>().cloned().unwrap_or_default();
        assert!(
            said.contains("a blocked write: still blocked") && said.contains("ended once"),
            "{said}"
        );
    }

    /// A panic in the guarded work is the test's panic, not a timeout.
    #[test]
    #[should_panic(expected = "boom")]
    fn the_watchdog_passes_a_panic_through() {
        guarded("a panicking test", || {}, || -> u8 { panic!("boom") });
    }

    #[test]
    fn the_pipe_rule_skips_runs_or_fails() {
        assert_eq!(pipe_decision(65536, NORMAL_PIPE, true), Ok(true));
        assert_eq!(pipe_decision(65536, NORMAL_PIPE, false), Ok(true));
        assert_eq!(pipe_decision(512, NORMAL_PIPE, false), Ok(false));
        let why = pipe_decision(512, NORMAL_PIPE, true).expect_err("required");
        assert!(
            why.contains("PSCAT_REQUIRE_PIPE_TESTS") && why.contains("512"),
            "{why}"
        );
    }

    // `pipes_can_grow`'s answer for this thread, when a test forces it (set
    // inside the guarded closure: the work runs on a thread of its own).
    #[cfg(target_os = "macos")]
    thread_local! {
        pub(super) static GROW: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }

    /// The macOS room rule (#1694), as a table: what a pipe is known to
    /// hold is written without asking; past it only if the kernel can grow
    /// the pipe; else what is known, or a wait for the reader.
    #[test]
    fn the_macos_room_rule() {
        const S: i64 = MACOS_PIPE_SIZE;
        const BIG: i64 = MACOS_BIG_PIPE;
        // (size, held, seen, want, can grow (None: must not be asked), room)
        let rows: [(i64, i64, i64, usize, Option<bool>, Room); 19] = [
            // Within the 512 bytes every written pipe has: no probe.
            (S, 0, 0, 100, None, Room::Take(100)),
            (S, 0, 0, 512, None, Room::Take(512)),
            (S, 0, 0, 0, None, Room::Take(0)),
            // More than that on an unproven pipe: the probe decides.
            (S, 0, 0, 4096, Some(true), Room::Take(4096)),
            (S, 0, 0, 1 << 20, Some(true), Room::Take(16384)),
            (S, 0, 0, 4096, Some(false), Room::Take(512)),
            (S, 100, 0, 4096, Some(false), Room::Take(412)),
            // A 512-byte pipe that is full, as fstat cannot tell it from a
            // 16 KiB one holding 512: wait until it is empty.
            (S, 512, 512, 4096, Some(false), Room::Drain(S)),
            (S, 512, 512, 4096, Some(true), Room::Take(4096)),
            // Seen to hold more: that much is known.
            (S, 3000, 4000, 2000, Some(false), Room::Take(1000)),
            (
                S,
                4000,
                4000,
                2000,
                Some(false),
                Room::Drain(S - 4000 + 512),
            ),
            (S, 1000, S, 1 << 20, None, Room::Take(15384)),
            // Held now proves the buffer as much as seen does.
            (S, 3000, 0, 100, Some(false), Room::Drain(S - 3000 + 512)),
            // Full at 16 KiB: grow it with a small write, or wait in poll.
            (S, S, S, 4096, Some(true), Room::Take(512)),
            (S, S, S, 4096, Some(false), Room::Full),
            // Above 16 KiB the figure is the buffer's own.
            (BIG, 1000, 0, 1 << 20, None, Room::Take(64536)),
            (BIG, BIG, 0, 1, None, Room::Full),
            // Nothing to go on.
            (0, 0, 0, 1, None, Room::Unknown),
            (S, -1, 0, 1, None, Room::Unknown),
        ];
        for (size, held, seen, want, grows, room) in rows {
            let mut asked = false;
            let got = macos_room(size, held, seen, want, &mut || {
                asked = true;
                grows.unwrap_or_else(|| panic!("asked the probe: {size} {held} {seen} {want}"))
            });
            assert_eq!(got, room, "{size} {held} {seen} {want} {grows:?}");
            assert_eq!(asked, grows.is_some(), "{size} {held} {seen} {want}");
        }
    }

    /// A pipe the kernel cannot grow (simulated: CI's pipes are normal), whose
    /// reader stops: the write stops at the look with only the 512 bytes any
    /// written pipe holds sent, where it used to send fstat's 16 KiB of
    /// "room" and sleep in the kernel past the deadline (#1694).
    #[cfg(target_os = "macos")]
    #[test]
    fn a_pipe_that_cannot_grow_stops_at_the_look() {
        let (reader, writer) = std::io::pipe().expect("pipe");
        let mut reader = Some(reader);
        let r = guarded(
            "a pipe that cannot grow",
            || drop(reader.take()),
            move || {
                GROW.with(|g| g.set(Some(false)));
                // A pipe of an earlier test may have had this descriptor and
                // `st_ino`: start unproven.
                forget_pipe(writer.as_raw_fd());
                let data = vec![7u8; 1 << 20];
                let mut looks = 0;
                write_all(writer.as_raw_fd(), FdKind::Fifo, &data, &mut || {
                    looks += 1;
                    if looks >= 4 {
                        Err(PsError::TimeExceeded)
                    } else {
                        Ok(())
                    }
                })
            },
        );
        let Err(Stopped {
            written,
            why: WriteStop::Limit(PsError::TimeExceeded),
        }) = r
        else {
            panic!("{r:?}");
        };
        assert_eq!(written, 512);
        let mut held = Vec::new();
        reader
            .expect("the reader")
            .read_to_end(&mut held)
            .expect("read");
        assert_eq!(held.len(), 512);
    }

    /// The same pipe with a reader that drains it gets every byte, in order:
    /// the wait for it to empty wakes when it does.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_pipe_that_cannot_grow_still_gets_everything() {
        let (mut reader, writer) = std::io::pipe().expect("pipe");
        let data: Vec<u8> = (0..(1u32 << 20)).map(|i| (i % 251) as u8).collect();
        let expect = data.clone();
        let t = std::thread::spawn(move || {
            let mut all = Vec::new();
            reader.read_to_end(&mut all).expect("read");
            all
        });
        let r = guarded(
            "a drained pipe that cannot grow",
            || {},
            move || {
                GROW.with(|g| g.set(Some(false)));
                // A pipe of an earlier test may have had this descriptor and
                // `st_ino`: start unproven.
                forget_pipe(writer.as_raw_fd());
                write_all(writer.as_raw_fd(), FdKind::Fifo, &data, &mut || Ok(()))
            },
        );
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(t.join().expect("reader"), expect);
    }

    /// A reader that goes away while the write waits for a pipe that cannot
    /// grow to drain: the write fails with `EPIPE`, as a plain one would, not
    /// at the deadline.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_pipe_that_cannot_grow_whose_reader_closes_is_epipe() {
        let (reader, writer) = std::io::pipe().expect("pipe");
        let closer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(reader);
        });
        let r = guarded(
            "a pipe that cannot grow, reader closing",
            || {},
            move || {
                GROW.with(|g| g.set(Some(false)));
                forget_pipe(writer.as_raw_fd());
                let data = vec![7u8; 1 << 20];
                write_all(writer.as_raw_fd(), FdKind::Fifo, &data, &mut || Ok(()))
            },
        );
        closer.join().expect("closer");
        match r {
            Err(Stopped {
                written: 512,
                why: WriteStop::Io(e),
            }) => assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe),
            other => panic!("{other:?}"),
        }
    }

    /// The probe agrees with what a fresh pipe holds: more than 512 bytes
    /// when the kernel can grow pipes, 512 when it is out of pipe memory.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_probe_agrees_with_a_fresh_pipe() {
        // A Mac at the edge of its pipe memory can change state between the
        // measures: judge only when a fresh pipe held as much before as after.
        let before = pipe_capacity();
        let grows = pipes_can_grow();
        let after = pipe_capacity();
        if (before > 512) == (after > 512) {
            assert_eq!(grows, before > 512, "a fresh pipe holds {before}");
        }
    }

    #[test]
    fn kinds() {
        let (reader, _writer) = std::io::pipe().expect("pipe");
        assert_eq!(classify(reader.as_raw_fd()), FdKind::Fifo);
        let (a, _b) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        assert_eq!(classify(a.as_raw_fd()), FdKind::Socket);
        let (d, _e) = std::os::unix::net::UnixDatagram::pair().expect("datagram pair");
        assert_eq!(classify(d.as_raw_fd()), FdKind::Blocking);
        assert_eq!(classify(-1), FdKind::Blocking);
    }
}
