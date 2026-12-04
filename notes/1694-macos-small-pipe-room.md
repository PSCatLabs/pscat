## A macOS pipe that holds 512 bytes no longer outlasts `--max-time` (issue #1694, 2026-12-03)

**Bug.** `timed_write` took a macOS pipe's room from `fstat`
(`st_blksize - st_size`). XNU reports `st_blksize` as `MAX(PIPE_SIZE,
buffer size)` (`MAX_PIPESIZE` in `sys_pipe.c`), never below 16 KiB. When the
system is out of pipe memory, the kernel gives a pipe the smallest buffer it
has (`PIPE_BUF`, 512 bytes, the first of `pipesize_blocks`) and cannot grow
it. In fact every pipe starts at 512 bytes (`pipepair_alloc` calls
`choose_pipespace(0, 0)`), and a write that does not fit grows it only
while `amountpipekva < maxpipekva` (16 MiB, `PIPE_KVAMAX`; the sysctls that
would show either are compiled out of release kernels). Checked against
`bsd/kern/sys_pipe.c` in apple-oss-distributions/xnu. Such a pipe reports 16 KiB with 512 held, so the timed write sent the
"free" 15,872 bytes in one blocking `write`, which slept in the kernel past
any deadline. `poll` and `kqueue` read the same overstated figure, and `poll`
calls the full pipe writable. Reproduced on the dispatcher's Mac in that
state: `pscat --max-time 1 -e '100000 string ='` with stdout an unread pipe
was still running after 8 s at the base, holding 512 bytes. It now stops at
1.0 s with `limitexceeded (time)`.

**Fix (`src/timed_write.rs`, macOS only; `macos_room`).** Before writing past
what the pipe is known to hold, the write asks the kernel whether it can grow a pipe:

- **Known to hold.** The pipe holds at least 512 bytes (every written pipe
  has that much), plus what it holds now and the most it was seen to hold
  (`SEEN`, keyed by descriptor and `st_ino` and forgotten when the descriptor
  is classified again at the next run). Above 16 KiB, `st_blksize` is the
  buffer's own size. A write that fits in this known room goes ahead with no
  probe: most short writes while the reader keeps the pipe nearly empty.
- **Past it**, `pipes_can_grow` probes. It makes a fresh pipe of its own,
  sets `O_NONBLOCK` on it (its own file description, which nobody else
  shares) and writes 1024 bytes. The probe takes all 1024 only if the system
  has pipe memory, and then a plain write would grow stdout's pipe too, so
  the write takes `fstat`'s room as before. Out of pipe memory the probe pipe
  takes 512 and the answer is no, as it is when the probe cannot get a
  descriptor. (The kernel's own test is the same one: a write that does
  not fit grows the pipe if `amountpipekva < maxpipekva`.) A no is trusted for 10 ms, since it only keeps writes small. A
  yes is never cached, because a stale yes is exactly the hang. The probe
  takes about 2 µs.
- **No growth.** The write sends what is known to fit, or, with none,
  waits in `kqueue` (`EVFILT_WRITE` with `NOTE_LOWAT`) until the pipe has
  drained. `kqueue`'s figure is `st_blksize - st_size`, which is exact as a
  count of bytes held, so the low-water mark says "512 bytes of the known
  buffer free": for a 512-byte pipe, empty, which is also when XNU wakes a
  waiting writer. The wait is 10 ms at most, then the deadline is asked.
  Using `poll` here would spin, since it calls the full pipe writable. The
  first version slept with backoff instead of using `kqueue`; on a loaded
  machine (load average 44) the sleeps stretched and a drained 16 MB run took
  3-11 s.
- A full 16 KiB pipe (`Room::Grows` before) asks the probe too: on no, it
  waits in `poll`, which is right about a pipe with no room at all. No test
  covers this branch under pressure.

**Throughput.** On a normal pipe, every `write` larger than what the pipe is
known to have free (`max(512, seen) - held`) costs one probe: a pipe, two
`fcntl`, a write, two closes, about 2 µs. To a reader that keeps up, that is
every chunk of up to 16 KiB, for as long as the pipe is not seen to hold
16 KiB. While an undrained pipe fills, it is also every write until the pipe
has been seen full. Real normal pipes could not be timed: this machine was
out of pipe memory for the whole session. The probe's own overhead was timed
instead, with a throwaway build whose probe runs but always answers yes, so
it writes what the base writes. Child CPU (user + sys), debug builds, stdout
into `wc -c`, 5 interleaved runs each: `16777216 string =` base 0.21-0.25 s,
probing 0.21-0.28 s; `1 1 200000 { = } for` base 0.64-0.74 s, probing
0.66-0.75 s. No difference shows above the noise. Under memory
pressure, with a reader that drains (`16777216 string =` into `wc -c`,
debug build, load average about 42, 5 interleaved runs): base 0.76-0.87 s,
now 1.11-1.68 s. The base sent 15 KiB blocking writes that the kernel copied
512 bytes at a time. Now each 512 bytes costs an `fstat`, a write and a
`kqueue` wait. That is the price of a stop that works, and it applies only
while the system is out of pipe memory.

**Tests.**

- `timed_write::tests::the_macos_room_rule` is a decision table run on every
  platform. It covers known room with no probe, the probe saying yes and no,
  a full 512-byte pipe, a pipe proven by being seen or by what it holds now,
  a full 16 KiB pipe, a 64 KiB pipe, and bad `fstat` values. It also checks
  that the probe is asked only when needed.
- `a_pipe_that_cannot_grow_stops_at_the_look` (macOS) forces the probe to
  say no on a real pipe, which simulates the condition on CI's normal pipes.
  With the reader stopped, exactly 512 bytes are written, then the look
  stops the write. `a_pipe_that_cannot_grow_still_gets_everything` drains
  the same pipe and checks that every byte arrives through the `kqueue`
  waits. `the_probe_agrees_with_a_fresh_pipe` checks the probe against
  #1646's capacity measure.
- `tests/stdout_deadline.rs`:
  `a_big_write_to_an_undrained_pipe_of_any_size_stops_at_max_time` is not
  gated on pipe size, so on a Mac out of pipe memory it is the end-to-end
  regression test (it ran in that state here). On a normal pipe it pins
  the same stop.

**Limits.** Under memory pressure the deferred send of a finished run's
last line (#1457) is no longer exact on macOS. A pipe that holds 512 bytes
or more, with a buffer that is really bigger, now waits instead of writing,
so a run whose reader reads only after the exit can drop that line with
`limitexceeded (time)` where a plain exit flush would fit it. This is still a one-writer rule. Also, the system can run out of
pipe memory between a yes from the probe and the write, and that write then
sleeps as before (`notes/1457-stdout-write-deadline.md`, "Limits of the
guarantee"). The rule that a pipe once seen holding N bytes keeps a buffer
of at least N holds because XNU never shrinks a buffer: `choose_pipespace`
returns at least the current size, and both `pipespace` (when empty) and
`expand_pipespace` reallocate only to that size. The pipe tests that need a 64 KiB pipe still
skip in this state (#1646).
