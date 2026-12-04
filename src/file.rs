//! File objects and decode filters.
//!
//! A `PsFile` is a byte source with a *shared position*: the scanner,
//! `currentfile`, `read`/`readstring`/`readhexstring`, and filters all
//! pull from the same cursor. That sharing is the whole point — it is
//! what makes `currentfile eexec` (embedded Type 1 fonts), inline image
//! data, and `currentfile ... readhexstring` prologs work: the program
//! reads data from the middle of its own source, and the interpreter
//! resumes scanning exactly where the data ended.
//!
//! Filters are files layered on files. Decoding is on demand, one pull at a
//! time, and a filter whose data ends in its own marker (ASCIIHex, ASCII85,
//! RunLength, Flate, LZW) fills a buffer when its output runs dry, so it
//! reads on to the marker as gs's do (#1576, `READ_AHEAD`). eexec has no
//! marker: it consumes only as many source bytes as its consumer needed,
//! which is what `currentfile closefile` depends on (the plaintext zeros
//! after the encrypted region must remain unread until the outer scanner
//! gets there).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use crate::encode::EncodeFilter;
use crate::error::PsError;
use crate::limits::DecodeBudget;

pub type FileHandle = Rc<RefCell<PsFile>>;

pub struct PsFile {
    kind: Kind,
    closed: bool,
    /// Bytes handed to consumers — the `token` operator's remainder
    /// arithmetic and diagnostics.
    consumed: usize,
    /// 1-indexed line of the next byte to be read. Source-line
    /// attribution for error reports (issue #17). Counts CR, LF, and
    /// CRLF as one line ending each (PostScript accepts all three) —
    /// `last_was_cr` is what keeps a CRLF pair from counting twice.
    line: usize,
    last_was_cr: bool,
    /// This file's data comes from a procedure (#1697): it is a procedure
    /// source itself or a filter over one that does. A read that has no data
    /// ready can raise [`PsError::NeedInput`] so the interpreter runs the
    /// procedure; see [`ProcFeed`].
    starves: bool,
    /// What a `ReusableStreamDecode` stream does that another in-memory file
    /// does not (#1739).
    reuse: Reuse,
}

/// The file a `ReusableStreamDecode` filter makes (PLRM 3.13.3, #1739): the
/// whole decoded source in memory, read from the start as often as the
/// program rewinds it. It is [`Kind::Bytes`] with the differences gs's
/// stream has: a position past the end is an `ioerror` (a file's is a
/// `rangecheck` here), and `resetfile` rewinds it.
enum Reuse {
    No,
    Stream,
    /// The stream `AsyncRead true` makes over a plain file: the file is not
    /// read, so it keeps its place, and it is closed with the stream when
    /// `CloseSource` is true. `resetfile` does nothing to it, as in gs.
    View {
        close_source: Option<FileHandle>,
    },
}

enum Kind {
    Bytes {
        data: Vec<u8>,
        pos: usize,
    },
    Filter {
        source: FileHandle,
        dec: Decoder,
        out: VecDeque<u8>,
        eod: bool,
        /// The interpreter's limits, which every pull charges (#1187);
        /// `None` for a filter made outside an interpreter.
        budget: Option<Rc<DecodeBudget>>,
        /// An error a read-ahead pull met after the filter had decoded some
        /// bytes (#1576): raised when those bytes are used up, so the bytes
        /// before the damage are still handed out first.
        deferred: Option<PsError>,
    },
    /// A procedure standing in for a file as a decode filter's data source
    /// (#1697). Never seen by a program: only the filter over it reads it.
    Proc {
        feed: Rc<ProcFeed>,
        slot: FeedSlot,
    },
    /// A file opened for writing (issue #740). Reading one is an
    /// `ioerror`. `None` once closed (a disk file's handle is dropped).
    Output(Option<Sink>),
    /// An encode filter (#1685): a write file whose bytes are encoded and
    /// passed to its target. Reading one is an `ioerror`, as for an output
    /// file. The driver that moves the bytes is in `src/ops/file.rs`.
    Encode {
        filter: Box<EncodeFilter>,
        target: EncodeTarget,
        /// The interpreter's limits, which every run of the encoder charges.
        budget: Option<Rc<DecodeBudget>>,
    },
}

/// The data a procedure source has been given and not used yet (#1697).
///
/// A decode filter's source can be a procedure (PLRM 3.13.1): it is called
/// each time the filter runs out of data, and an empty string is the end.
/// The filter's read path cannot run PostScript, so a read that finds no
/// data ready records the request in the interpreter's [`FeedSlot`] and
/// raises [`PsError::NeedInput`]; the interpreter runs the procedure, hands
/// its string to [`ProcFeed::deliver`] and runs the operator again. Every
/// reader leaves its state restartable for that (`notes/1697-...`).
pub(crate) struct ProcFeed {
    /// The procedure, an executable array.
    pub(crate) proc_: crate::object::Object,
    state: RefCell<FeedState>,
}

#[derive(Default)]
struct FeedState {
    /// What the procedure has returned, from `pos` on unused.
    data: Vec<u8>,
    pos: usize,
    /// The procedure returned an empty string: the end of the data, for good
    /// (gs does not call it again).
    finished: bool,
}

/// Where a starved procedure source asks the interpreter to run it.
pub(crate) type FeedSlot = Rc<RefCell<Option<Rc<ProcFeed>>>>;

impl ProcFeed {
    pub(crate) fn new(proc_: crate::object::Object) -> Rc<Self> {
        Rc::new(ProcFeed {
            proc_,
            state: RefCell::new(FeedState::default()),
        })
    }

    /// The procedure returned `chunk`: an empty one ends the data. The caller
    /// has asked the memory cap for it.
    pub(crate) fn deliver(&self, chunk: &[u8]) {
        let mut st = self.state.borrow_mut();
        if chunk.is_empty() {
            st.finished = true;
            return;
        }
        let pos = st.pos;
        // Compact: the bytes before `pos` have been taken.
        st.data.drain(..pos);
        st.pos = 0;
        // alloc-checked: the interpreter's `charge_copy` of `chunk` before this call.
        st.data.extend_from_slice(chunk);
    }
}

/// Where an encode filter's output goes.
pub(crate) enum EncodeTarget {
    /// An output file or another encode filter.
    File(FileHandle),
    /// A string, filled from its start; `pos` is the next byte to write.
    /// Output past its end is an `ioerror`, as in gs.
    String {
        s: crate::object::PsString,
        pos: usize,
    },
}

/// Where an output file's bytes go. The write operators dispatch on it:
/// `%stdout` goes through the interpreter (`Interp::write_stdout`), so a
/// captured stdout (the browser build, tests) sees file writes in order
/// with `print`.
pub enum Sink {
    Stdout,
    Stderr,
    /// A disk file, buffered ([`DiskSink`]); the interpreter flushes every
    /// open one at `showpage`, `quit`, `flush` and before a read, and the
    /// CLI flushes them all on every exit path (issue #762).
    Disk(DiskSink),
}

/// Bytes a [`DiskSink`] holds before it writes them out.
const DISK_BUFFER: usize = 64 * 1024;

/// A buffered disk file (issue #762). Not `BufWriter`, because
/// `resetfile` must be able to throw the pending bytes away, and
/// `fileposition` must know the real position, buffer included.
///
/// A failed write leaves a sticky error, as C's `ferror` does: the next
/// write or flush (and so `closefile`) reports `ioerror`, so a deferred
/// failure is not lost when the flush came from `showpage` or `quit`,
/// which cannot raise it. `resetfile` clears it. Dropping a sink flushes
/// it, so a file the program never closed (or dropped unreferenced) still
/// reaches the disk.
pub struct DiskSink {
    file: std::fs::File,
    buf: Vec<u8>,
    failed: bool,
    /// The opening interpreter's note: set when this sink is dropped with
    /// bytes it could not write, for `Interp::flush_outputs` to report.
    lost: Rc<Cell<bool>>,
    /// How full gs's buffer for this file would be (#1685), for the room an
    /// encode filter writing here is given: see [`Self::gs_room`].
    gs_fill: usize,
}

impl DiskSink {
    pub fn new(file: std::fs::File, lost: Rc<Cell<bool>>) -> Self {
        DiskSink {
            file,
            buf: Vec::new(),
            failed: false,
            lost,
            gs_fill: 0,
        }
    }

    /// The room left in gs's 2048-byte buffer for this file, as an encode
    /// filter writing here sees it (a model; this sink buffers on its own).
    pub(crate) fn gs_room(&self) -> usize {
        crate::encode::GS_FILE_BUFFER - self.gs_fill
    }

    /// gs's buffer for this file was emptied (`flushfile`, a seek, a reset,
    /// or an encoder that found it full).
    pub(crate) fn gs_flushed(&mut self) {
        self.gs_fill = 0;
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<(), PsError> {
        use std::io::Write;
        if self.failed {
            return Err(PsError::Io);
        }
        self.gs_fill =
            crate::encode::gs_buffer_fill(self.gs_fill, bytes.len(), crate::encode::GS_FILE_BUFFER);
        if self.buf.len() + bytes.len() <= DISK_BUFFER {
            self.buf.extend_from_slice(bytes);
            return Ok(());
        }
        self.flush()?;
        if bytes.len() >= DISK_BUFFER {
            return self.file.write_all(bytes).map_err(|_| {
                self.failed = true;
                PsError::Io
            });
        }
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    /// Write out what is buffered. The buffer is emptied even on failure.
    pub fn flush(&mut self) -> Result<(), PsError> {
        use std::io::Write;
        if self.failed {
            self.buf.clear();
            return Err(PsError::Io);
        }
        if self.buf.is_empty() {
            return Ok(());
        }
        let wrote = self.file.write_all(&self.buf);
        self.buf.clear();
        wrote.map_err(|_| {
            self.failed = true;
            PsError::Io
        })
    }

    /// `resetfile`: drop the pending bytes and the sticky error.
    pub fn reset(&mut self) {
        self.buf.clear();
        self.failed = false;
        self.gs_fill = 0;
    }

    /// The position the next write lands at (after a flush).
    fn position(&mut self) -> Result<u64, PsError> {
        use std::io::Seek;
        self.flush()?;
        self.file.stream_position().map_err(|_| PsError::Io)
    }

    /// Seek to `pos`, which must lie within the file: `0..=length`, so a
    /// seek never leaves a hole (a sparse file would cost no counted
    /// bytes). A file opened for append still writes at its end.
    fn seek(&mut self, pos: u64) -> Result<(), PsError> {
        use std::io::{Seek, SeekFrom};
        self.flush()?;
        self.gs_fill = 0;
        let len = self.file.metadata().map_err(|_| PsError::Io)?.len();
        if pos > len {
            return Err(PsError::Rangecheck);
        }
        self.file
            .seek(SeekFrom::Start(pos))
            .map(|_| ())
            .map_err(|_| PsError::Io)
    }
}

impl Drop for DiskSink {
    fn drop(&mut self) {
        // Nobody can be told now, so remember it: the interpreter that
        // opened the file reports it at its final `flush_outputs`.
        if self.flush().is_err() {
            self.lost.set(true);
        }
    }
}

impl PsFile {
    /// Take the file this one is layered on (a filter's source, an encode
    /// filter's target), leaving a closed placeholder, for [`Drop`].
    fn take_layer(&mut self) -> Option<FileHandle> {
        if let Reuse::View { close_source } = &mut self.reuse
            && let Some(source) = close_source.take()
        {
            return Some(source);
        }
        match &mut self.kind {
            Kind::Filter { source, .. } => Some(std::mem::replace(source, PsFile::closed_file())),
            Kind::Encode {
                target: target @ EncodeTarget::File(_),
                ..
            } => match std::mem::replace(
                target,
                EncodeTarget::String {
                    s: crate::object::PsString::from_bytes(Vec::new()),
                    pos: 0,
                },
            ) {
                EncodeTarget::File(g) => Some(g),
                EncodeTarget::String { .. } => None,
            },
            _ => None,
        }
    }
}

/// A chain of filters is dropped a layer at a time, not by recursion, so a
/// chain hundreds of thousands deep does not overflow the stack (#1685).
impl Drop for PsFile {
    fn drop(&mut self) {
        let mut next = self.take_layer();
        while let Some(rc) = next {
            next = match Rc::try_unwrap(rc) {
                Ok(cell) => cell.into_inner().take_layer(),
                // Still held elsewhere: whoever drops it last does the rest.
                Err(_) => None,
            };
        }
    }
}

impl PsFile {
    pub fn from_bytes(data: Vec<u8>) -> FileHandle {
        Rc::new(RefCell::new(PsFile {
            kind: Kind::Bytes { data, pos: 0 },
            closed: false,
            consumed: 0,
            line: 1,
            last_was_cr: false,
            starves: false,
            reuse: Reuse::No,
        }))
    }

    /// The stream a `ReusableStreamDecode` filter makes of `data` (#1739).
    /// `view` is for the one `AsyncRead true` makes over a plain file, which
    /// closes `Some(file)` when it is closed itself.
    pub(crate) fn reusable_stream(data: Vec<u8>, view: Option<Option<FileHandle>>) -> FileHandle {
        let f = Self::from_bytes(data);
        f.borrow_mut().reuse = match view {
            None => Reuse::Stream,
            Some(close_source) => Reuse::View { close_source },
        };
        f
    }

    /// Whether this is a `ReusableStreamDecode` stream (#1739).
    pub(crate) fn is_reusable(&self) -> bool {
        !matches!(self.reuse, Reuse::No)
    }

    /// The bytes an open in-memory file has not read yet: `None` for a
    /// filter, an output file or a closed file.
    pub(crate) fn unread(&self) -> Option<&[u8]> {
        match &self.kind {
            Kind::Bytes { data, pos } if !self.closed => data.get(*pos..),
            _ => None,
        }
    }

    /// Everything this file has left, taken: a filter's decoded bytes that
    /// [`Self::bytes_ahead`] has buffered (its end reached, or the error it
    /// stopped at: the bytes before a damage are not a stream), an in-memory
    /// file's unread rest. `ioerror` for an output file. The caller has asked
    /// the memory cap for a copy of the rest of an in-memory file.
    pub(crate) fn take_rest(&mut self) -> Result<Vec<u8>, PsError> {
        if self.closed {
            return Ok(Vec::new());
        }
        let taken = match &mut self.kind {
            Kind::Bytes { data, pos } => {
                // alloc-checked: the caller's `charge_copy` of the rest.
                let rest = data[(*pos).min(data.len())..].to_vec();
                *pos = data.len();
                rest
            }
            Kind::Filter { out, deferred, .. } => {
                if let Some(e) = deferred.take() {
                    return Err(e);
                }
                let mut bytes = Vec::from(std::mem::take(out));
                if bytes.capacity() > bytes.len() + bytes.len() / 4 {
                    bytes.shrink_to_fit();
                }
                bytes
            }
            Kind::Proc { .. } | Kind::Output(_) | Kind::Encode { .. } => return Err(PsError::Io),
        };
        self.count_read(&taken);
        Ok(taken)
    }

    /// A file for writing to `sink`.
    pub fn output(sink: Sink) -> FileHandle {
        Rc::new(RefCell::new(PsFile {
            kind: Kind::Output(Some(sink)),
            closed: false,
            consumed: 0,
            line: 1,
            last_was_cr: false,
            starves: false,
            reuse: Reuse::No,
        }))
    }

    /// An open output file's sink; `None` for an input file or a closed one.
    pub fn sink_mut(&mut self) -> Option<&mut Sink> {
        match &mut self.kind {
            Kind::Output(sink) if !self.closed => sink.as_mut(),
            _ => None,
        }
    }

    /// Whether this is a file for writing (open or closed): an output file
    /// or an encode filter.
    pub fn is_output(&self) -> bool {
        matches!(self.kind, Kind::Output(_) | Kind::Encode { .. })
    }

    /// An encode filter over `target` (#1685), charging what it encodes to
    /// `budget`.
    pub(crate) fn encoder(
        filter: EncodeFilter,
        target: EncodeTarget,
        budget: Option<Rc<DecodeBudget>>,
    ) -> FileHandle {
        Rc::new(RefCell::new(PsFile {
            kind: Kind::Encode {
                filter: Box::new(filter),
                target,
                budget,
            },
            closed: false,
            consumed: 0,
            line: 1,
            last_was_cr: false,
            starves: false,
            reuse: Reuse::No,
        }))
    }

    /// Whether this is an encode filter (open or closed).
    pub(crate) fn is_encoder(&self) -> bool {
        matches!(self.kind, Kind::Encode { .. })
    }

    /// An open encode filter's parts: its state, its target and its limits.
    /// `ioerror` for a closed one, or anything else.
    pub(crate) fn encode_parts(
        &mut self,
    ) -> Result<(&mut EncodeFilter, &mut EncodeTarget, Option<&DecodeBudget>), PsError> {
        match &mut self.kind {
            Kind::Encode {
                filter,
                target,
                budget,
            } if !self.closed => Ok((filter, target, budget.as_deref())),
            _ => Err(PsError::Io),
        }
    }

    /// The PLRM's "invalid file object" — what `currentfile` returns
    /// when no file is being executed.
    pub fn closed_file() -> FileHandle {
        let f = Self::from_bytes(Vec::new());
        f.borrow_mut().closed = true;
        f
    }

    pub fn filtered(source: FileHandle, dec: Decoder) -> FileHandle {
        Self::make_filter(source, dec, None)
    }

    /// A filter that charges what it decodes to an interpreter's limits
    /// (#1187): what the `filter` and `eexec` operators make.
    pub(crate) fn filtered_limited(
        source: FileHandle,
        dec: Decoder,
        budget: Rc<DecodeBudget>,
    ) -> FileHandle {
        Self::make_filter(source, dec, Some(budget))
    }

    fn make_filter(
        source: FileHandle,
        dec: Decoder,
        budget: Option<Rc<DecodeBudget>>,
    ) -> FileHandle {
        let starves = source.borrow().starves;
        Rc::new(RefCell::new(PsFile {
            kind: Kind::Filter {
                source,
                dec,
                out: VecDeque::new(),
                eod: false,
                budget,
                deferred: None,
            },
            closed: false,
            consumed: 0,
            line: 1,
            last_was_cr: false,
            starves,
            reuse: Reuse::No,
        }))
    }

    /// A procedure as a decode filter's data source (#1697).
    pub(crate) fn proc_source(feed: Rc<ProcFeed>, slot: FeedSlot) -> FileHandle {
        Rc::new(RefCell::new(PsFile {
            kind: Kind::Proc { feed, slot },
            closed: false,
            consumed: 0,
            line: 1,
            last_was_cr: false,
            starves: true,
            reuse: Reuse::No,
        }))
    }

    /// Whether a read can raise [`PsError::NeedInput`]: this file's data
    /// comes from a procedure (#1697).
    pub(crate) fn starves(&self) -> bool {
        self.starves
    }

    /// How many decoded bytes a filter holds that nobody has taken yet (0 for
    /// any other file): what a read made ready by [`Self::bytes_ahead`]
    /// already has in its buffer.
    pub(crate) fn buffered(&self) -> usize {
        match &self.kind {
            Kind::Filter { out, .. } => out.len(),
            _ => 0,
        }
    }

    /// The read position's counters, to take before reading bytes that may
    /// have to be given back ([`Self::put_back`]).
    pub(crate) fn mark(&self) -> ReadMark {
        ReadMark {
            consumed: self.consumed,
            line: self.line,
            last_was_cr: self.last_was_cr,
        }
    }

    /// Give back `bytes`, the ones just read from this filter since `mark`,
    /// so the next read sees them again: a reader that met
    /// [`PsError::NeedInput`] part way (a token, a line) starts over once the
    /// procedure has run. They come off the front of the filter's own
    /// output, so they cost no more heap than they did.
    pub(crate) fn put_back(&mut self, bytes: &[u8], mark: ReadMark) {
        if let Kind::Filter { out, .. } = &mut self.kind {
            for &b in bytes.iter().rev() {
                // alloc-checked: these bytes left `out` a moment ago.
                out.push_front(b);
            }
            self.consumed = mark.consumed;
            self.line = mark.line;
            self.last_was_cr = mark.last_was_cr;
        }
    }

    pub fn read_byte(&mut self) -> Result<Option<u8>, PsError> {
        if self.closed {
            return Ok(None);
        }
        let b = match &mut self.kind {
            Kind::Bytes { data, pos } => {
                let b = data.get(*pos).copied();
                if b.is_some() {
                    *pos += 1;
                }
                b
            }
            Kind::Filter {
                source,
                dec,
                out,
                eod,
                budget,
                deferred,
            } => {
                Self::ensure_output(source, dec, out, eod, deferred, budget.as_deref())?;
                out.pop_front()
            }
            Kind::Proc { feed, slot } => proc_next(feed, slot, true)?,
            Kind::Output(_) | Kind::Encode { .. } => return Err(PsError::Io),
        };
        if let Some(byte) = b {
            self.consumed += 1;
            match byte {
                b'\r' => {
                    self.line += 1;
                    self.last_was_cr = true;
                }
                b'\n' => {
                    // A lone LF ends a line; the LF half of a CRLF pair
                    // doesn't (the CR just before it already counted).
                    if !self.last_was_cr {
                        self.line += 1;
                    }
                    self.last_was_cr = false;
                }
                _ => self.last_was_cr = false,
            }
        }
        Ok(b)
    }

    /// `MemoryExceeded` if taking `bytes` more heap would pass the cap, when
    /// this is a filter an interpreter made (it holds the limits); anything
    /// else has none to ask (#1209).
    pub(crate) fn check_alloc(&self, bytes: usize) -> Result<(), PsError> {
        match &self.kind {
            Kind::Filter {
                budget: Some(budget),
                ..
            } => budget.check_alloc(bytes),
            _ => Ok(()),
        }
    }

    /// Append up to `max` bytes to `buf` and return how many were added
    /// (fewer only at end of data). `ioerror` for a closed file or an output
    /// file. The position, byte count and line count move exactly as that
    /// many [`Self::read_byte`] calls would move them (issue #773). A filter
    /// copies whole runs of its decoded output at a time (issue #896); an
    /// error from the decoder leaves the bytes read before it in `buf`,
    /// counted, as a `read_byte` loop would.
    pub fn read_into(&mut self, buf: &mut Vec<u8>, max: usize) -> Result<usize, PsError> {
        if self.closed {
            return Err(PsError::Io);
        }
        let start = buf.len();
        let mut result = Ok(());
        match &mut self.kind {
            Kind::Bytes { data, pos } => {
                let take = max.min(data.len() - *pos);
                buf.extend_from_slice(&data[*pos..*pos + take]);
                *pos += take;
            }
            Kind::Filter {
                source,
                dec,
                out,
                eod,
                budget,
                deferred,
            } => {
                while buf.len() - start < max {
                    if let Err(e) =
                        Self::ensure_output(source, dec, out, eod, deferred, budget.as_deref())
                    {
                        result = Err(e);
                        break;
                    }
                    if out.is_empty() {
                        break;
                    }
                    let take = out.len().min(max - (buf.len() - start));
                    // A filter can fill a buffer far bigger than its
                    // source (an image's samples from a few KB of Flate):
                    // ask the memory cap before the buffer grows, as
                    // `Vec` grows it (#1187).
                    if let Some(budget) = budget
                        && buf.len() + take > buf.capacity()
                        && budget.active()
                    {
                        let grown = (2 * buf.capacity()).max(buf.len() + take);
                        if let Err(e) = budget.check_alloc(grown - buf.capacity()) {
                            result = Err(e);
                            break;
                        }
                    }
                    if let (1, Some(b)) = (take, out.front()) {
                        // ASCIIHex decodes one byte per pull: skip the
                        // slice copy for a lone byte.
                        buf.push(*b);
                        out.pop_front();
                    } else {
                        let (a, b) = out.as_slices();
                        let from_a = take.min(a.len());
                        buf.extend_from_slice(&a[..from_a]);
                        buf.extend_from_slice(&b[..take - from_a]);
                        out.drain(..take);
                    }
                }
                if result.is_ok() && max > 0 && buf.len() - start == max {
                    result = Self::refill_when_empty(source, dec, out, eod, deferred, budget);
                }
            }
            Kind::Proc { feed, slot } => {
                let mut st = feed.state.borrow_mut();
                let take = max.min(st.data.len() - st.pos);
                buf.extend_from_slice(&st.data[st.pos..st.pos + take]);
                st.pos += take;
                if take < max && !st.finished {
                    drop(st);
                    *slot.borrow_mut() = Some(feed.clone());
                    result = Err(PsError::NeedInput);
                }
            }
            Kind::Output(_) | Kind::Encode { .. } => return Err(PsError::Io),
        }
        self.count_read(&buf[start..]);
        result.map(|()| buf.len() - start)
    }

    /// A read that takes the last of the buffer makes gs fill it again at
    /// once, so a CCITT filter whose image ends there has read its
    /// end-of-block marker (an error found on the way waits for the next
    /// read). Other filters fill when the next read comes.
    fn refill_when_empty(
        source: &FileHandle,
        dec: &mut Decoder,
        out: &mut VecDeque<u8>,
        eod: &mut bool,
        deferred: &mut Option<PsError>,
        budget: &Option<std::rc::Rc<DecodeBudget>>,
    ) -> Result<(), PsError> {
        if !out.is_empty() || *eod || !dec.refills_when_empty() {
            return Ok(());
        }
        match Self::ensure_output(source, dec, out, eod, deferred, budget.as_deref()) {
            Err(PsError::Io) => {
                *deferred = Some(PsError::Io);
                Ok(())
            }
            // The refill is a nicety: a procedure source with nothing ready
            // is called when the next read finds the buffer empty (#1697).
            Err(PsError::NeedInput) => Ok(()),
            r => r,
        }
    }

    /// How many of the next `want` bytes this file has (a raw file's rest, or
    /// a filter's output decoded far enough to say), without taking any:
    /// fewer than `want` means the data ends there. A decoder that has to
    /// look ahead of what it takes (CCITTFaxDecode, #1277) asks its source.
    /// A decoding error waits behind the bytes before it, as in a read.
    pub(crate) fn bytes_ahead(&mut self, want: usize) -> Result<usize, PsError> {
        if self.closed {
            return Ok(0);
        }
        match &mut self.kind {
            Kind::Bytes { data, pos } => Ok((data.len() - *pos).min(want)),
            Kind::Filter {
                source,
                dec,
                out,
                eod,
                budget,
                deferred,
            } => {
                let charged = budget.as_deref().filter(|b| b.active());
                while out.len() < want && !*eod && deferred.is_none() {
                    let before = out.len();
                    match dec.pull(source, out, eod, budget.as_deref()) {
                        Ok(()) => {}
                        Err(PsError::Io) => *deferred = Some(PsError::Io),
                        Err(e) => return Err(e),
                    }
                    if let Some(b) = charged {
                        b.charge(out.len() - before)?;
                    }
                }
                Ok(out.len().min(want))
            }
            Kind::Proc { feed, slot } => {
                let st = feed.state.borrow();
                let avail = st.data.len() - st.pos;
                if avail >= want || st.finished {
                    return Ok(avail.min(want));
                }
                drop(st);
                *slot.borrow_mut() = Some(feed.clone());
                Err(PsError::NeedInput)
            }
            Kind::Output(_) | Kind::Encode { .. } => Ok(0),
        }
    }

    /// `readstring` has filled its whole string: see [`Self::refill_when_empty`].
    pub(crate) fn exact_read_done(&mut self) -> Result<(), PsError> {
        if self.closed {
            return Ok(());
        }
        match &mut self.kind {
            Kind::Filter {
                source,
                dec,
                out,
                eod,
                budget,
                deferred,
            } => Self::refill_when_empty(source, dec, out, eod, deferred, budget),
            _ => Ok(()),
        }
    }

    /// The bookkeeping [`Self::read_byte`] does, over bytes just handed out:
    /// every CR and every LF ends a line, except the LF of a CR LF pair
    /// (one straddling the previous read included). One pass without
    /// branches, since it runs over every sample of an image (#896).
    fn count_read(&mut self, bytes: &[u8]) {
        self.consumed += bytes.len();
        let (lines, last_cr) = count_lines(bytes, self.last_was_cr);
        self.line += lines;
        self.last_was_cr = last_cr;
    }

    /// Lend `f` the bytes this file can hand out now without decoding
    /// more (a raw file's rest, or a filter's decoded run; empty at end of
    /// data or once closed), and consume the count `f` returns, with the
    /// bookkeeping [`Self::read_byte`] does. A decoder that takes its input
    /// in bulk (FlateDecode, #1187) reads its source this way and still
    /// leaves every byte after its own end unread. `ioerror` for an output
    /// file.
    pub(crate) fn with_input<R>(
        &mut self,
        f: impl FnOnce(&[u8]) -> (usize, R),
    ) -> Result<R, PsError> {
        if self.closed {
            return Ok(f(&[]).1);
        }
        let (n, r, lines, last_cr) = match &mut self.kind {
            Kind::Bytes { data, pos } => {
                let rest = &data[*pos..];
                let (n, r) = f(rest);
                let n = n.min(rest.len());
                let (lines, last_cr) = count_lines(&rest[..n], self.last_was_cr);
                *pos += n;
                (n, r, lines, last_cr)
            }
            Kind::Filter {
                source,
                dec,
                out,
                eod,
                budget,
                deferred,
            } => {
                Self::ensure_output(source, dec, out, eod, deferred, budget.as_deref())?;
                let front = out.as_slices().0;
                let (n, r) = f(front);
                let n = n.min(front.len());
                let (lines, last_cr) = count_lines(&front[..n], self.last_was_cr);
                out.drain(..n);
                (n, r, lines, last_cr)
            }
            Kind::Proc { feed, slot } => {
                let mut st = feed.state.borrow_mut();
                if st.pos >= st.data.len() && !st.finished {
                    drop(st);
                    *slot.borrow_mut() = Some(feed.clone());
                    return Err(PsError::NeedInput);
                }
                let (n, r) = f(&st.data[st.pos..]);
                let n = n.min(st.data.len() - st.pos);
                let (lines, last_cr) = count_lines(&st.data[st.pos..st.pos + n], self.last_was_cr);
                st.pos += n;
                (n, r, lines, last_cr)
            }
            Kind::Output(_) | Kind::Encode { .. } => return Err(PsError::Io),
        };
        self.consumed += n;
        self.line += lines;
        self.last_was_cr = last_cr;
        Ok(r)
    }

    pub fn peek_byte(&mut self) -> Result<Option<u8>, PsError> {
        if self.closed {
            return Ok(None);
        }
        Ok(match &mut self.kind {
            Kind::Bytes { data, pos } => data.get(*pos).copied(),
            Kind::Filter {
                source,
                dec,
                out,
                eod,
                budget,
                deferred,
            } => {
                Self::ensure_output(source, dec, out, eod, deferred, budget.as_deref())?;
                out.front().copied()
            }
            Kind::Proc { feed, slot } => proc_next(feed, slot, false)?,
            Kind::Output(_) | Kind::Encode { .. } => return Err(PsError::Io),
        })
    }

    /// Pull until there is decoded output or the filter is at its end.
    /// Every pull's output is charged to the interpreter's limits, so a
    /// drain of any length looks at them, and so does a decoder that skips
    /// input (an ASCIIHex filter over gigabytes of decoded spaces): the
    /// layer below it charges what it decodes (#1187).
    fn ensure_output(
        source: &FileHandle,
        dec: &mut Decoder,
        out: &mut VecDeque<u8>,
        eod: &mut bool,
        deferred: &mut Option<PsError>,
        budget: Option<&DecodeBudget>,
    ) -> Result<(), PsError> {
        if !out.is_empty() {
            return Ok(());
        }
        if let Some(e) = deferred.take() {
            return Err(e);
        }
        // Fill the output buffer, not just one byte of it (#1576). A
        // decoding filter reads its source a buffer ahead, and a program
        // can count on it: `currentfile /ASCII85Decode filter /RunLengthDecode
        // filter rstr readstring pop` leaves the file after the `~>` that
        // ends the line, though the 100 bytes asked for come before the
        // run-length EOD and the `~>` (GIMP's PostScript plug-in writes an
        // image that way, three procedures to a row). A filter that stopped
        // at the last byte asked for would leave the rest of the line to
        // the next filter, or to the scanner.
        let charged = budget.filter(|b| b.active());
        let want = if dec.reads_ahead() { dec.fill_to() } else { 1 };
        while out.len() < want && !*eod {
            let before = out.len();
            if let Err(e) = dec.pull(source, out, eod, budget) {
                // A procedure source with nothing ready (#1697). Ghostscript
                // calls the procedure only when a read has no bytes to hand
                // over (a read of 2048 bytes from chunks of 100 calls it 21
                // times, not as many as a read-ahead would): with bytes in
                // the buffer, hand them over and stop filling; with none,
                // the interpreter runs the procedure and the read starts
                // again. (A pull that starves has made no output: every
                // decoder says what it has made only when it returns.)
                if e == PsError::NeedInput {
                    return if out.is_empty() { Err(e) } else { Ok(()) };
                }
                // A decode error (`ioerror`) waits behind the bytes decoded
                // before it: it comes with the next read, as it would have
                // without the read-ahead. A limit, from this filter or one
                // it reads, never waits: it stops the operator that hit it.
                if out.is_empty() || e != PsError::Io {
                    return Err(e);
                }
                *deferred = Some(e);
                return Ok(());
            }
            // A limit stops the program now, never parked behind bytes.
            if let Some(b) = charged {
                b.charge(out.len() - before)?;
            }
        }
        // The buffer is full: if the data ends right here, take its end
        // marker too, as a filter that read on would have.
        if !*eod
            && want > 1
            && let Err(e) = dec.take_marker(source, out, eod, budget)
        {
            // A procedure source with nothing ready is not asked for the
            // marker: the next read finds it (#1697).
            if e == PsError::NeedInput {
                return Ok(());
            }
            if e != PsError::Io {
                return Err(e);
            }
            *deferred = Some(e);
        }
        Ok(())
    }

    pub fn close(&mut self) {
        if !self.closed
            && let Reuse::View { close_source } = &mut self.reuse
            && let Some(source) = close_source.take()
        {
            source.borrow_mut().close();
        }
        self.closed = true;
        // Drop a disk file's handle now; `%stdout`/`%stderr` only mark
        // this file object closed, never the process's streams.
        match &mut self.kind {
            Kind::Output(sink) => *sink = None,
            // What it held and never encoded is dropped, as in gs.
            Kind::Encode { filter, .. } => filter.clear(),
            _ => {}
        }
    }

    pub fn is_open(&self) -> bool {
        !self.closed
    }

    /// `fileposition`: the byte offset of the next read or write.
    /// `ioerror` for a file that cannot be positioned (a filter, `%stdout`,
    /// `%stderr`) and for a closed one.
    pub fn file_position(&mut self) -> Result<u64, PsError> {
        if self.closed {
            return Err(PsError::Io);
        }
        match &mut self.kind {
            Kind::Bytes { pos, .. } => Ok(*pos as u64),
            Kind::Output(Some(Sink::Disk(d))) => d.position(),
            Kind::Filter { .. } | Kind::Proc { .. } | Kind::Output(_) | Kind::Encode { .. } => {
                Err(PsError::Io)
            }
        }
    }

    /// `setfileposition`: move the next read or write to `to`.
    /// `rangecheck` for a position outside `0..=length`; `ioerror` as for
    /// [`Self::file_position`]. The line count follows the new position.
    pub fn set_file_position(&mut self, to: i64) -> Result<(), PsError> {
        if self.closed {
            return Err(PsError::Io);
        }
        match &mut self.kind {
            Kind::Bytes { data, pos } => {
                if !matches!(self.reuse, Reuse::No) && to >= 0 && to as u64 > data.len() as u64 {
                    // A reusable stream's seek past its end fails in the
                    // stream, not in the operator's range check (gs).
                    return Err(PsError::Io);
                }
                let to = usize::try_from(to)
                    .ok()
                    .filter(|t| *t <= data.len())
                    .ok_or(PsError::Rangecheck)?;
                *pos = to;
                self.consumed = to;
                // Recount lines up to here: CR, LF and CRLF end one each.
                let mut line = 1;
                let mut prev_cr = false;
                for &b in &data[..to] {
                    match b {
                        b'\r' => line += 1,
                        b'\n' if !prev_cr => line += 1,
                        _ => {}
                    }
                    prev_cr = b == b'\r';
                }
                self.line = line;
                self.last_was_cr = prev_cr;
                Ok(())
            }
            Kind::Output(Some(Sink::Disk(d))) => {
                d.seek(u64::try_from(to).map_err(|_| PsError::Rangecheck)?)
            }
            Kind::Filter { .. } | Kind::Proc { .. } | Kind::Output(_) | Kind::Encode { .. } => {
                Err(PsError::Io)
            }
        }
    }

    /// `resetfile`: an output file throws away what it has buffered and
    /// forgets a write error, and an encode filter the bytes it has not
    /// encoded (its encoder keeps its state, as gs's does); an input file
    /// holds no buffer of its own (its bytes are in memory), so nothing
    /// changes. A closed file is not an error, as in Ghostscript.
    pub fn reset(&mut self) {
        if self.closed {
            return;
        }
        match &mut self.kind {
            Kind::Output(Some(Sink::Disk(d))) => d.reset(),
            Kind::Encode { filter, .. } => filter.clear(),
            // A reusable stream's reset is a rewind (gs).
            Kind::Bytes { pos, .. } if matches!(self.reuse, Reuse::Stream) => {
                *pos = 0;
                self.consumed = 0;
                self.line = 1;
                self.last_was_cr = false;
            }
            _ => {}
        }
    }

    /// Flush a disk output file's buffer (no-op for anything else).
    pub fn flush_disk(&mut self) -> Result<(), PsError> {
        match self.sink_mut() {
            Some(Sink::Disk(d)) => d.flush(),
            _ => Ok(()),
        }
    }

    /// `bytesavailable`: None means unknown (filters), per the PLRM's -1.
    pub fn bytes_available(&self) -> Option<usize> {
        // A closed file has no count, as in gs (#1739).
        if self.closed {
            return None;
        }
        match &self.kind {
            Kind::Bytes { data, pos } => Some(data.len() - pos),
            Kind::Filter { .. } | Kind::Proc { .. } | Kind::Output(_) | Kind::Encode { .. } => None,
        }
    }

    pub fn pos(&self) -> usize {
        self.consumed
    }

    /// The bytes of an in-memory source from `at` on, `None` for a filter
    /// or an output file. The lint reads the name of the token a scanner is
    /// running from here (#1338), so nothing is kept per token.
    pub(crate) fn bytes_from(&self, at: usize) -> Option<&[u8]> {
        match &self.kind {
            Kind::Bytes { data, .. } => data.get(at..),
            Kind::Filter { .. } | Kind::Proc { .. } | Kind::Output(_) | Kind::Encode { .. } => None,
        }
    }

    /// 1-indexed line of the next unread byte.
    pub fn line(&self) -> usize {
        self.line
    }

    /// Whether this file is a decode filter (as opposed to raw bytes).
    /// `image` drains filter sources to their EOD marker on completion
    /// — that's how the scanner gets past an inline image's trailing
    /// `>` or `~>` (pinned against gs); raw files are left exact.
    pub fn is_filter(&self) -> bool {
        matches!(self.kind, Kind::Filter { .. })
    }

    /// A filter's underlying source, for draining chains: each layer
    /// must reach its own EOD marker so the bottom raw file ends up
    /// positioned right after all the encoded data.
    pub fn filter_source(&self) -> Option<FileHandle> {
        match &self.kind {
            Kind::Filter { source, .. } => Some(source.clone()),
            Kind::Bytes { .. } | Kind::Proc { .. } | Kind::Output(_) | Kind::Encode { .. } => None,
        }
    }

    /// Whether this is a `SubFileDecode` filter (#1603).
    pub(crate) fn is_subfile(&self) -> bool {
        matches!(
            self.kind,
            Kind::Filter {
                dec: Decoder::SubFile(_),
                ..
            }
        )
    }

    pub fn same_object(a: &FileHandle, b: &FileHandle) -> bool {
        Rc::ptr_eq(a, b)
    }
}

/// The lines `bytes` ends (CR, LF, and CR LF one each, a pair straddling
/// the previous read included: `prev_cr` says the byte before was a CR),
/// and whether its last byte is a CR. One pass without branches, since it
/// runs over every sample of an image (#896).
/// A file's read counters at a moment ([`PsFile::mark`]).
#[derive(Clone, Copy)]
pub(crate) struct ReadMark {
    consumed: usize,
    line: usize,
    last_was_cr: bool,
}

/// The next byte of a procedure source (taken, or only looked at), `None` at
/// its end, and the request for the interpreter to run the procedure when it
/// has none ready.
fn proc_next(feed: &Rc<ProcFeed>, slot: &FeedSlot, take: bool) -> Result<Option<u8>, PsError> {
    let mut st = feed.state.borrow_mut();
    if let Some(&b) = st.data.get(st.pos) {
        if take {
            st.pos += 1;
        }
        return Ok(Some(b));
    }
    if st.finished {
        return Ok(None);
    }
    drop(st);
    *slot.borrow_mut() = Some(feed.clone());
    Err(PsError::NeedInput)
}

fn count_lines(bytes: &[u8], prev_cr: bool) -> (usize, bool) {
    let mut prev_cr = prev_cr;
    let mut lines = 0;
    for &b in bytes {
        let cr = b == b'\r';
        lines += usize::from(cr | (b == b'\n' && !prev_cr));
        prev_cr = cr;
    }
    (lines, prev_cr)
}

/// Streaming decoders. Each `pull` produces at least one output byte or
/// sets `eod` (end of data — the filter's own marker, or source
/// exhaustion, which the PLRM treats as premature-but-terminal).
pub enum Decoder {
    AsciiHex {
        hi: Option<u8>,
    },
    Ascii85 {
        group: [u8; 5],
        n: usize,
    },
    RunLength,
    /// The eexec / Type 1 charstring cipher. Sniffs hexadecimal vs
    /// binary form from the first four bytes, per the Type 1 spec, and
    /// discards `skip` leading plaintext bytes.
    Eexec {
        r: u16,
        skip: usize,
        mode: EexecMode,
    },
    /// zlib (RFC 1950) — PostScript FlateDecode.
    Flate(Box<FlateState>),
    /// PostScript LZWDecode: variable 9–12 bit codes, MSB-first,
    /// EarlyChange=1.
    Lzw(Box<LzwState>),
    /// DCTDecode (JPEG, via zune-jpeg). The one decoder that buffers:
    /// JPEG needs whole-stream context (Huffman tables, progressive
    /// scans), so the first pull reads one complete JPEG — marker-aware,
    /// stopping exactly at the EOI — and decodes it all at once. The
    /// flag records that the image has been consumed. The scan for its end
    /// ([`JpegScan`]) keeps its place when a procedure source runs dry
    /// (#1697).
    Dct {
        done: bool,
        scan: Box<JpegScan>,
        /// The `ColorTransform` parameter, -1 when it is not given (#1728).
        color_transform: i8,
    },
    /// PLRM `SubFileDecode`: the source up to a byte count or an
    /// end-of-data string; see [`SubFileState`].
    SubFile(Box<SubFileState>),
    /// `CCITTFaxDecode` (T.4 / T.6), one row a pull (#1277).
    #[cfg(not(feature = "slim"))]
    CcittFax(Box<crate::ccitt::FaxState>),
    /// The `Predictor` of an `LZWDecode` or `FlateDecode` filter, a filter
    /// of its own over the decompressor's (#1704).
    Predict(Box<crate::decode_predict::PredictState>),
}

/// The most source bytes one `SubFileDecode` pull looks at before it gives
/// the limits a turn: the stretch between two output bytes is as long as
/// the EODString, which a program chooses.
const SUBFILE_PULL_SCAN: usize = 64 * 1024;

/// A `SubFileDecode` filter (PLRM 3.13.3), as Ghostscript 10.07.1 runs it:
///
/// * An empty EODString passes `EODCount` bytes and then ends; with an
///   EODCount of 0 it passes the source to its end.
/// * A non-empty EODString is searched for in the source, matches never
///   overlapping. With an EODCount of 0 the filter ends at the first match,
///   which it consumes and does not pass. With an EODCount of n > 0 the
///   matches are passed with the rest of the data and the filter ends just
///   after the n-th, so what follows it stays in the source.
/// * Bytes held back as a partial match when the source ends are not
///   passed, as in gs (`(abcEO)` through `(EOD)` is `abc`).
///
/// It reads its source a buffer ahead like the other decoders (#1576) and
/// never past its own end: the source is left exactly after the EODString
/// (count 0), after the n-th match, or after the byte count. When the
/// buffer fills, it also takes on the bytes that go on matching the string
/// (`take_marker`, #1625), so a string that starts right at the buffer's
/// end is consumed with the data, as in gs.
pub struct SubFileState {
    eod: Vec<u8>,
    /// Knuth-Morris-Pratt table: `fail[i]` is the length of the longest
    /// proper prefix of `eod[..=i]` that is also its suffix.
    fail: Vec<u32>,
    /// EODCount: how many matches pass (string mode) or how many bytes
    /// (empty string, where 0 is no limit).
    count: u64,
    /// Bytes of `eod` matched and held back so far.
    k: usize,
}

impl SubFileState {
    /// The heap a filter over an EODString of `len` bytes can take: the
    /// copy of the string, its table (4 bytes a byte), and the run of
    /// output a failed partial match releases at once (up to the string
    /// again). The caller asks the memory cap for all of it before
    /// building one, so no pull needs to ask for a run.
    pub(crate) fn heap_for(len: usize) -> usize {
        len.saturating_mul(2 + std::mem::size_of::<u32>())
    }

    pub(crate) fn new(eod: Vec<u8>, count: u64) -> Self {
        let mut fail = vec![0u32; eod.len()];
        let mut k = 0usize;
        for i in 1..eod.len() {
            while k > 0 && eod[i] != eod[k] {
                k = fail[k - 1] as usize;
            }
            if eod[i] == eod[k] {
                k += 1;
            }
            fail[i] = k as u32;
        }
        SubFileState {
            eod,
            fail,
            count,
            k: 0,
        }
    }

    /// Read source bytes until at least one is ready to pass, the filter
    /// ends, or [`SUBFILE_PULL_SCAN`] bytes were looked at (the caller
    /// pulls again). Bytes looked at that did not pass are charged here;
    /// the ones that did are charged by `ensure_output`.
    fn pull(
        &mut self,
        source: &FileHandle,
        out: &mut VecDeque<u8>,
        eod: &mut bool,
        budget: Option<&DecodeBudget>,
    ) -> Result<(), PsError> {
        let next = || source.borrow_mut().read_byte();
        if self.eod.is_empty() {
            let Some(b) = next()? else {
                *eod = true;
                return Ok(());
            };
            out.push_back(b);
            if self.count > 0 {
                self.count -= 1;
                *eod = self.count == 0;
            }
            return Ok(());
        }
        let start = out.len();
        let mut scanned = 0usize;
        let result = (|| -> Result<(), PsError> {
            while scanned < SUBFILE_PULL_SCAN {
                let Some(b) = next()? else {
                    *eod = true;
                    return Ok(());
                };
                scanned += 1;
                // Fall back along the table until `b` extends a match; the
                // bytes that fall out of the match are plain data.
                while self.k > 0 && self.eod[self.k] != b {
                    let kept = self.fail[self.k - 1] as usize;
                    out.extend(&self.eod[..self.k - kept]);
                    self.k = kept;
                }
                if self.eod[self.k] == b {
                    self.k += 1;
                } else {
                    out.push_back(b);
                }
                if self.k == self.eod.len() {
                    self.k = 0;
                    if self.count == 0 {
                        *eod = true;
                        return Ok(());
                    }
                    out.extend(&self.eod);
                    self.count -= 1;
                    if self.count == 0 {
                        *eod = true;
                        return Ok(());
                    }
                }
                if out.len() > start {
                    return Ok(());
                }
            }
            Ok(())
        })();
        let unpaid = scanned.saturating_sub(out.len() - start);
        let charged = match budget {
            Some(b) if unpaid > 0 => b.charge(unpaid),
            _ => Ok(()),
        };
        result.and(charged)
    }

    /// The output buffer is full (#1625): take on the source bytes that go
    /// on matching the EODString, as gs 10.07.1 does. Its SubFileDecode
    /// needs no output room to hold a matching byte, only to release one, so
    /// with a full buffer it consumes the bytes that extend the match and
    /// stops, unread, at the first that does not (2048 bytes then `EEOD`
    /// through `(EOD)` leaves `EOD` in the source, not nothing). A whole
    /// match ends the data (count 0) or is passed, ending the data if it was
    /// the last of the EODCount; one match at most, since the buffer is
    /// already full. The look-ahead is at most the rest of the string; its
    /// bytes are charged in slices of [`SUBFILE_PULL_SCAN`] as they are
    /// looked at, and a passed match is charged and asked of the memory cap
    /// before its last byte is taken, so a refusal leaves the match partial.
    fn take_marker(
        &mut self,
        source: &FileHandle,
        out: &mut VecDeque<u8>,
        eod: &mut bool,
        budget: Option<&DecodeBudget>,
    ) -> Result<(), PsError> {
        // An empty EODString counts bytes and has no terminator to take
        // (its `k == eod.len()` would read as a match).
        if self.eod.is_empty() {
            return Ok(());
        }
        let charge = |n: usize| match budget {
            Some(b) if n > 0 => b.charge(n),
            _ => Ok(()),
        };
        let mut unpaid = 0usize;
        while self.k < self.eod.len() {
            if unpaid >= SUBFILE_PULL_SCAN {
                charge(std::mem::take(&mut unpaid))?;
            }
            let next = source.borrow_mut().peek_byte()?;
            if next != Some(self.eod[self.k]) {
                // A byte that breaks the match, or the end of the source:
                // the next pull deals with it, as it would have.
                break;
            }
            let last = self.k + 1 == self.eod.len();
            if last && self.count > 0 {
                if let Some(b) = budget {
                    b.check_alloc(self.eod.len())?;
                }
                charge(std::mem::take(&mut unpaid) + self.eod.len())?;
            }
            source.borrow_mut().read_byte()?;
            unpaid += 1;
            self.k += 1;
        }
        let matched = self.k == self.eod.len();
        if matched {
            self.k = 0;
            if self.count == 0 {
                *eod = true;
            } else {
                out.extend(&self.eod);
                self.count -= 1;
                *eod = self.count == 0;
            }
        }
        charge(unpaid)
    }
}

pub struct LzwState {
    /// Bit reservoir, MSB-aligned.
    acc: u32,
    nbits: u32,
    code_width: u32,
    /// Dictionary entries beyond the 256 literals + 2 control codes.
    table: Vec<Vec<u8>>,
    prev: Option<Vec<u8>>,
}

impl Default for LzwState {
    fn default() -> Self {
        LzwState {
            acc: 0,
            nbits: 0,
            code_width: 9,
            table: Vec::new(),
            prev: None,
        }
    }
}

/// A FlateDecode filter's inflater, and the run of output it decodes into.
pub struct FlateState {
    z: flate2::Decompress,
    /// Reused for every pull, so a pull that decodes a few bytes does not
    /// clear a fresh buffer.
    chunk: Vec<u8>,
    /// The stream is corrupt: the output before the damage has been handed
    /// out, and the next pull is the `ioerror`.
    failed: bool,
}

/// How many decoded bytes a filter reads ahead when its output runs dry
/// (#1576). Ghostscript's filter buffers hold 2048 bytes and a decoder runs
/// until its buffer is full or its data ends, so a read of 100 bytes from a
/// filter whose data is 150 long consumes all 150 (measured with gs 10.07.1
/// on an ASCIIHexDecode filter over `currentfile`: 2048 decoded bytes
/// consumed, the next one left).
const READ_AHEAD: usize = 2048;

/// The most a FlateDecode pull decodes. A bomb is drained a chunk at a
/// time, each one charged to the limits.
const FLATE_CHUNK: usize = 32 * 1024;

impl FlateState {
    /// Decode up to `FLATE_CHUNK` bytes into `out`, or set `eod`.
    ///
    /// The inflater gets the source's whole decoded run at once and says
    /// how much of it it took; only that much is consumed, so the source
    /// still stops at the byte after the zlib stream (#1187). It used to
    /// get one byte at a time and a 512-byte buffer, and drop the byte
    /// when the inflater did not take it: an inflater with output still to
    /// hand over takes no input in that call, so any byte that expanded
    /// past 512 bytes lost the byte after it, and the stream came out cut
    /// short or corrupt.
    fn pull(
        &mut self,
        source: &FileHandle,
        out: &mut VecDeque<u8>,
        eod: &mut bool,
    ) -> Result<(), PsError> {
        if self.failed {
            return Err(PsError::Io);
        }
        loop {
            self.chunk.clear();
            self.chunk.reserve(FLATE_CHUNK);
            let (z, chunk) = (&mut self.z, &mut self.chunk);
            // A limit error from a filter below comes out of `with_input`
            // as itself; only the inflater's own failure is an `ioerror`.
            let (status, took, at_end) = source.borrow_mut().with_input(|input| {
                let before = z.total_in();
                let status = z.decompress_vec(input, chunk, flate2::FlushDecompress::None);
                let took = (z.total_in() - before) as usize;
                (took, (status, took, input.is_empty()))
            })?;
            let made = self.chunk.len();
            out.extend(&self.chunk);
            match status {
                // A corrupt stream: what came before the damage first,
                // then the error.
                Err(_) if made > 0 => {
                    self.failed = true;
                    return Ok(());
                }
                Err(_) => return Err(PsError::Io),
                Ok(flate2::Status::StreamEnd) => {
                    *eod = true;
                    return Ok(());
                }
                Ok(_) if made > 0 => return Ok(()),
                // The source ended before the stream did, and nothing is
                // left to hand over: premature end of data, as before.
                Ok(_) if at_end => {
                    *eod = true;
                    return Ok(());
                }
                Ok(_) if took > 0 => {}
                // Input offered, room to write, and nothing taken or made:
                // the inflater cannot go on. Never spin on it.
                Ok(_) => return Err(PsError::Io),
            }
        }
    }
}

pub enum EexecMode {
    Unknown,
    Binary,
    /// Buffered pending high nibble of a hex pair.
    Hex(Option<u8>),
}

impl Decoder {
    pub fn ascii_hex() -> Self {
        Decoder::AsciiHex { hi: None }
    }

    pub fn ascii85() -> Self {
        Decoder::Ascii85 {
            group: [0; 5],
            n: 0,
        }
    }

    pub fn eexec() -> Self {
        Decoder::Eexec {
            r: 55665,
            skip: 4,
            mode: EexecMode::Unknown,
        }
    }

    pub fn flate() -> Self {
        Decoder::Flate(Box::new(FlateState {
            z: flate2::Decompress::new(true),
            chunk: Vec::new(),
            failed: false,
        }))
    }

    pub fn lzw() -> Self {
        Decoder::Lzw(Box::default())
    }

    pub fn dct() -> Self {
        Self::dct_with(-1)
    }

    /// `DCTDecode` with a `ColorTransform` parameter (-1 to 2; -1 is
    /// unset). The Adobe marker, if the JPEG has one, wins over it, as in gs.
    pub fn dct_with(color_transform: i8) -> Self {
        Decoder::Dct {
            done: false,
            scan: Box::default(),
            color_transform,
        }
    }

    /// `CCITTFaxDecode` with the given parameters. The caller has put
    /// `params.heap_bytes()` to the memory cap.
    #[cfg(not(feature = "slim"))]
    pub fn ccitt_fax(params: crate::ccitt::FaxParams) -> Self {
        Decoder::CcittFax(Box::new(crate::ccitt::FaxState::new(params)))
    }

    /// A predictor over an `LZWDecode` or `FlateDecode` filter. The caller
    /// has put `state.heap_bytes()` to the memory cap.
    pub(crate) fn predict(state: crate::decode_predict::PredictState) -> Self {
        Decoder::Predict(Box::new(state))
    }

    /// `SubFileDecode` with the given EODString and EODCount.
    pub fn subfile(eod: Vec<u8>, count: u64) -> Self {
        Decoder::SubFile(Box::new(SubFileState::new(eod, count)))
    }

    /// Whether `ensure_output` fills a buffer at a time. Every decoder
    /// whose data ends in its own marker does; eexec has none (a program
    /// ends it with `closefile`, and the file after it, the zeros and
    /// `cleartomark`, is the program's), so it decodes only what is asked.
    fn reads_ahead(&self) -> bool {
        !matches!(self, Decoder::Eexec { .. })
    }

    /// Whether a read that takes the last of the buffer fills it again at
    /// once (CCITTFaxDecode, measured with gs 10.07.1: a program that reads
    /// exactly the image finds the file after the end-of-block marker).
    fn refills_when_empty(&self) -> bool {
        #[cfg(not(feature = "slim"))]
        return matches!(self, Decoder::CcittFax(_));
        #[cfg(feature = "slim")]
        false
    }

    /// How many decoded bytes a filter reads ahead when its output runs
    /// dry. CCITTFaxDecode decodes rows while it has no more than the
    /// buffer's 2048 bytes, so a row that fills the buffer exactly is
    /// followed by one more (measured with gs 10.07.1 on files of 1 to 2500
    /// bytes a row: `floor(2048 / row) + 1` rows).
    fn fill_to(&self) -> usize {
        match self {
            #[cfg(not(feature = "slim"))]
            Decoder::CcittFax(_) => READ_AHEAD + 1,
            _ => READ_AHEAD,
        }
    }

    /// A buffer filled to the brim ends where its data may end: when the
    /// next thing in the source is this decoder's end marker (the `>` of
    /// ASCIIHex, the `~>` of ASCII85 after a whole group, the 128 of
    /// RunLength; blanks first for the first two) take it and end the data.
    /// Ghostscript's decoders run on until they meet it, so a program that
    /// reads exactly a buffer's worth finds the marker gone (#1576).
    ///
    /// `SubFileDecode` has no fixed marker; it takes on the bytes that go on
    /// matching its EODString ([`SubFileState::take_marker`], #1625).
    fn take_marker(
        &mut self,
        source: &FileHandle,
        out: &mut VecDeque<u8>,
        eod: &mut bool,
        budget: Option<&DecodeBudget>,
    ) -> Result<(), PsError> {
        let (marker, blanks) = match self {
            Decoder::AsciiHex { hi: None } => (b'>', true),
            Decoder::Ascii85 { n: 0, .. } => (b'~', true),
            Decoder::RunLength => (128, false),
            Decoder::SubFile(st) => return st.take_marker(source, out, eod, budget),
            _ => return Ok(()),
        };
        loop {
            let next = source.borrow_mut().peek_byte()?;
            match next {
                Some(b) if blanks && is_ps_whitespace(b) => {
                    source.borrow_mut().read_byte()?;
                }
                Some(b) if b == marker => {
                    if marker == b'~' && source.borrow().starves() {
                        // The `>` is made ready before the `~` is taken.
                        source.borrow_mut().bytes_ahead(2)?;
                    }
                    source.borrow_mut().read_byte()?;
                    if marker == b'~' {
                        // The '>' of the '~>' (EOF after '~' is tolerated).
                        source.borrow_mut().read_byte()?;
                    }
                    *eod = true;
                    return Ok(());
                }
                _ => return Ok(()),
            }
        }
    }

    fn pull(
        &mut self,
        source: &FileHandle,
        out: &mut VecDeque<u8>,
        eod: &mut bool,
        budget: Option<&DecodeBudget>,
    ) -> Result<(), PsError> {
        let next = || source.borrow_mut().read_byte();
        // (Looked at only by the decoders that make a unit of input ready first.)
        let starves = || source.borrow().starves();
        match self {
            Decoder::AsciiHex { hi } => loop {
                let Some(b) = next()? else {
                    if let Some(h) = hi.take() {
                        out.push_back(h << 4);
                    }
                    *eod = true;
                    return Ok(());
                };
                match b {
                    b'>' => {
                        // An odd final digit is padded with zero.
                        if let Some(h) = hi.take() {
                            out.push_back(h << 4);
                        }
                        *eod = true;
                        return Ok(());
                    }
                    _ if is_ps_whitespace(b) => {}
                    _ => match (b as char).to_digit(16) {
                        Some(v) => match hi.take() {
                            Some(h) => {
                                out.push_back((h << 4) | v as u8);
                                return Ok(());
                            }
                            None => *hi = Some(v as u8),
                        },
                        None => return Err(PsError::Io),
                    },
                }
            },
            Decoder::Ascii85 { group, n } => loop {
                // A procedure source: the `>` that follows a `~` is made
                // ready before the `~` is taken, so a refill between them
                // loses nothing (#1697).
                if starves() && source.borrow_mut().peek_byte()? == Some(b'~') {
                    source.borrow_mut().bytes_ahead(2)?;
                }
                let Some(b) = next()? else {
                    *eod = true;
                    return flush_a85(group, *n, out);
                };
                match b {
                    b'~' => {
                        // The '>' of the '~>' EOD; tolerate EOF after '~'.
                        let _ = next()?;
                        *eod = true;
                        return flush_a85(group, *n, out);
                    }
                    _ if is_ps_whitespace(b) => {}
                    b'z' if *n == 0 => {
                        out.extend([0, 0, 0, 0]);
                        return Ok(());
                    }
                    b'!'..=b'u' => {
                        group[*n] = b - b'!';
                        *n += 1;
                        if *n == 5 {
                            let v = group.iter().fold(0u32, |acc, d| {
                                acc.wrapping_mul(85).wrapping_add(u32::from(*d))
                            });
                            out.extend(v.to_be_bytes());
                            *n = 0;
                            return Ok(());
                        }
                    }
                    _ => return Err(PsError::Io),
                }
            },
            Decoder::RunLength => {
                // A procedure source: the control byte and the data it
                // counts are made ready before any is taken, so a refill
                // in between loses nothing (#1697).
                let first = if starves() {
                    source.borrow_mut().peek_byte()?
                } else {
                    None
                };
                if let Some(len) = first {
                    let need = match len {
                        0..=127 => usize::from(len) + 2,
                        128 => 1,
                        _ => 2,
                    };
                    source.borrow_mut().bytes_ahead(need)?;
                }
                let Some(len) = next()? else {
                    *eod = true;
                    return Ok(());
                };
                match len {
                    128 => *eod = true,
                    0..=127 => {
                        for _ in 0..=len {
                            let Some(b) = next()? else {
                                *eod = true;
                                return Ok(());
                            };
                            out.push_back(b);
                        }
                    }
                    _ => {
                        let Some(b) = next()? else {
                            *eod = true;
                            return Ok(());
                        };
                        for _ in 0..257 - usize::from(len) {
                            out.push_back(b);
                        }
                    }
                }
                Ok(())
            }
            Decoder::Flate(st) => st.pull(source, out, eod),
            Decoder::SubFile(st) => st.pull(source, out, eod, budget),
            #[cfg(not(feature = "slim"))]
            Decoder::CcittFax(st) => st.pull(source, out, eod, budget),
            Decoder::Predict(st) => st.pull(source, out, eod, budget),
            Decoder::Lzw(st) => loop {
                // Refill the bit reservoir to one code's worth.
                while st.nbits < st.code_width {
                    let Some(b) = next()? else {
                        *eod = true;
                        return Ok(());
                    };
                    st.acc = (st.acc << 8) | u32::from(b);
                    st.nbits += 8;
                }
                st.nbits -= st.code_width;
                let code = (st.acc >> st.nbits) & ((1 << st.code_width) - 1);
                match code {
                    256 => {
                        st.table.clear();
                        st.code_width = 9;
                        st.prev = None;
                    }
                    257 => {
                        *eod = true;
                        return Ok(());
                    }
                    _ => {
                        let entry: Vec<u8> = if code < 256 {
                            vec![code as u8]
                        } else if let Some(e) = st.table.get(code as usize - 258) {
                            e.clone()
                        } else if let Some(prev) = &st.prev {
                            // The classic KwKwK case: code == next slot.
                            let mut e = prev.clone();
                            e.push(prev[0]);
                            e
                        } else {
                            return Err(PsError::Io);
                        };
                        if let Some(prev) = st.prev.take() {
                            // A 12-bit code names 4096 entries at most, so a
                            // full table takes no more: without this a stream
                            // that never sends a clear code grows the table
                            // for as long as it runs, each entry up to ~4 KB
                            // for a 1.5-byte code (found reading the decoder
                            // for the `filters` fuzz target, issue #704).
                            if st.table.len() + 258 < 4096 {
                                let mut new = prev;
                                new.push(entry[0]);
                                st.table.push(new);
                            }
                        }
                        // EarlyChange=1: widen one code early.
                        let filled = st.table.len() + 258;
                        if filled + 1 >= (1 << st.code_width) && st.code_width < 12 {
                            st.code_width += 1;
                        }
                        st.prev = Some(entry.clone());
                        out.extend(entry);
                        return Ok(());
                    }
                }
            },
            Decoder::Dct {
                done,
                scan,
                color_transform,
            } => {
                if *done {
                    *eod = true;
                    return Ok(());
                }
                // A source that runs dry keeps the scan where it is: the
                // image is read on once the procedure has run (#1697);
                // anything else ends it.
                let read = scan.run(source, budget);
                *done = !matches!(read, Err(PsError::NeedInput));
                read?;
                let data = std::mem::take(&mut scan.buf);
                // zune-jpeg is third-party code on untrusted bytes, and a
                // crafted progressive JPEG can trip an `assert!` in its NEON
                // upsampler (aarch64; found by the `filters` fuzz target,
                // issue #704). A panic there must be an `ioerror` like any
                // other undecodable image, not the end of the process.
                let decoded = crate::guard::catch(|| decode_jpeg(data, *color_transform, budget))
                    .ok_or(PsError::Io)??;
                out.extend(decoded);
                *eod = true;
                Ok(())
            }
            Decoder::Eexec { r, skip, mode } => {
                if matches!(mode, EexecMode::Unknown) {
                    // Skip leading whitespace, then sniff the first four
                    // bytes: all-hex means the hexadecimal form.
                    let mut first4 = [0u8; 4];
                    let mut i = 0;
                    while i < 4 {
                        let Some(b) = next()? else {
                            *eod = true;
                            return Ok(());
                        };
                        if i == 0 && is_ps_whitespace(b) {
                            continue;
                        }
                        first4[i] = b;
                        i += 1;
                    }
                    let hex = first4.iter().all(u8::is_ascii_hexdigit);
                    *mode = if hex {
                        EexecMode::Hex(None)
                    } else {
                        EexecMode::Binary
                    };
                    for b in first4 {
                        eexec_byte(b, r, skip, mode, out)?;
                    }
                    return Ok(());
                }
                loop {
                    let Some(b) = next()? else {
                        *eod = true;
                        return Ok(());
                    };
                    let before = out.len();
                    eexec_byte(b, r, skip, mode, out)?;
                    if out.len() > before {
                        return Ok(());
                    }
                }
            }
        }
    }
}

/// Decode one buffered JPEG to one byte per PostScript sample: grayscale
/// yields 1 component, CMYK/YCCK 4, and everything else (the usual YCbCr)
/// RGB triples.
///
/// The colour transform of a 3- or 4-component image is gs's rule
/// ([`crate::jpeg_color`]): the Adobe marker if there is one, else
/// `color_transform` (-1: on for 3 components, off for 4). A YCCK image
/// comes out as CMYK as libjpeg converts it, with no inversion (#1728).
///
/// The whole image is decoded in one go, so its size (from the header: a
/// few hundred bytes can claim 65535 x 65535) is put to the memory cap
/// first (#1187).
fn decode_jpeg(
    mut data: Vec<u8>,
    color_transform: i8,
    budget: Option<&DecodeBudget>,
) -> Result<Vec<u8>, PsError> {
    use crate::jpeg_color::{scan_headers, steer_zune, transform_on, ycc_to_rgb, ycck_to_cmyk};
    use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};
    let headers = scan_headers(&data);
    let transform = transform_on(&headers, &data, color_transform);
    steer_zune(&mut data, &headers, transform, budget)?;
    let mut dec = zune_jpeg::JpegDecoder::new(std::io::Cursor::new(data));
    dec.decode_headers().map_err(|_| PsError::Io)?;
    // Three components are RGB samples whatever zune calls the input (it
    // calls a 3-component image with an Adobe transform 0 CMYK until it has
    // counted them).
    let want = match (headers.components, dec.input_colorspace()) {
        (3, _) => ColorSpace::RGB,
        (_, Some(ColorSpace::Luma)) => ColorSpace::Luma,
        (_, Some(ColorSpace::CMYK | ColorSpace::YCCK)) => ColorSpace::CMYK,
        _ => ColorSpace::RGB,
    };
    if let (Some(budget), Some((w, h))) = (budget, dec.dimensions()) {
        budget.check_alloc(w.saturating_mul(h).saturating_mul(want.num_components()))?;
    }
    dec.set_options(DecoderOptions::default().jpeg_set_out_colorspace(want));
    let mut out = dec.decode().map_err(|_| PsError::Io)?;
    match headers.components {
        4 if transform && want == ColorSpace::CMYK => ycck_to_cmyk(&mut out, budget)?,
        3 if transform && headers.rgb_ids => ycc_to_rgb(&mut out, budget)?,
        _ => {}
    }
    Ok(out)
}

/// The scan for the end of one JPEG in a source: it takes the bytes of one
/// complete JPEG (marker-aware, stopping exactly at the EOI) and keeps its
/// place between calls, so a read that finds a procedure source with nothing
/// ready (#1697) goes on from the byte it stopped at.
///
/// Segment lengths are honored (an EXIF thumbnail's embedded EOI is skipped,
/// not mistaken for the end) and entropy-coded data is scanned respecting
/// FF00 byte stuffing and RST0-7 restart markers. Premature EOF just ends the
/// buffer: zune-jpeg reports the damage.
#[derive(Default)]
pub struct JpegScan {
    buf: Vec<u8>,
    phase: JpegPhase,
}

#[derive(Default, Clone, Copy)]
enum JpegPhase {
    /// Looking for an FF (entropy-coded data, fill bytes).
    #[default]
    Scan,
    /// After an FF: the marker code, skipping further FFs.
    Code,
    /// A segment's length: its high byte, then its low byte.
    LenHigh,
    LenLow(u8),
    /// This many bytes of a segment's payload are left.
    Skip(usize),
}

impl JpegScan {
    /// Take bytes from `source` until the EOI or the end of the data
    /// (`Ok`; the bytes are in `buf`), or until the source has nothing ready
    /// (`NeedInput`; call again).
    fn run(&mut self, source: &FileHandle, budget: Option<&DecodeBudget>) -> Result<(), PsError> {
        use JpegPhase::{Code, LenHigh, LenLow, Scan, Skip};
        loop {
            let got = source.borrow_mut().read_byte()?;
            let Some(b) = got else {
                return Ok(());
            };
            if self.buf.len() == self.buf.capacity()
                && let Some(budget) = budget
            {
                // The buffer doubles: asked of the memory cap first, so a
                // source that expands far (a decompression bomb) cannot
                // pass it by the buffer's size. (The bytes are work already
                // counted: by the filter below, which charges what it
                // decodes, or by the interpreter, which counts each string a
                // procedure hands over.)
                budget.check_alloc(self.buf.capacity().max(4096))?;
            }
            self.buf.push(b);
            self.phase = match self.phase {
                Scan if b == 0xFF => Code,
                Scan => Scan,
                Code => match b {
                    0xFF => Code,
                    // Stuffing and restart markers are data.
                    0x00 | 0xD0..=0xD7 => Scan,
                    // EOI.
                    0xD9 => return Ok(()),
                    // SOI, TEM: no payload.
                    0xD8 | 0x01 => Scan,
                    // Every other marker carries a 16-bit length that counts
                    // itself; SOS's header is followed by entropy data,
                    // which the scan walks through.
                    _ => LenHigh,
                },
                LenHigh => LenLow(b),
                LenLow(hi) => {
                    let len = usize::from(hi) << 8 | usize::from(b);
                    match len.saturating_sub(2) {
                        0 => Scan,
                        n => Skip(n),
                    }
                }
                Skip(1) => Scan,
                Skip(n) => Skip(n - 1),
            };
        }
    }
}

/// One input byte of an eexec stream (already past mode sniffing):
/// assemble hex pairs if applicable, decrypt, and emit unless still in
/// the 4-byte plaintext lead-in.
fn eexec_byte(
    b: u8,
    r: &mut u16,
    skip: &mut usize,
    mode: &mut EexecMode,
    out: &mut VecDeque<u8>,
) -> Result<(), PsError> {
    let cipher = match mode {
        EexecMode::Binary => b,
        EexecMode::Hex(hi) => {
            if is_ps_whitespace(b) {
                return Ok(());
            }
            let v = (b as char).to_digit(16).ok_or(PsError::Io)? as u8;
            match hi.take() {
                Some(h) => (h << 4) | v,
                None => {
                    *hi = Some(v);
                    return Ok(());
                }
            }
        }
        EexecMode::Unknown => unreachable!("sniffed before decrypting"),
    };
    let plain = decrypt_byte(cipher, r);
    if *skip > 0 {
        *skip -= 1;
    } else {
        out.push_back(plain);
    }
    Ok(())
}

/// The shared eexec/charstring cipher step (Type 1 spec, C1/C2).
pub fn decrypt_byte(cipher: u8, r: &mut u16) -> u8 {
    let plain = cipher ^ (*r >> 8) as u8;
    *r = (u16::from(cipher).wrapping_add(*r))
        .wrapping_mul(52845)
        .wrapping_add(22719);
    plain
}

/// Charstring decryption: whole-buffer form, dropping `len_iv` leading
/// plaintext bytes (Private dict /lenIV, default 4).
pub fn decrypt_charstring(data: &[u8], len_iv: usize) -> Vec<u8> {
    let mut r: u16 = 4330;
    let mut out = Vec::with_capacity(data.len().saturating_sub(len_iv));
    for (i, &c) in data.iter().enumerate() {
        let p = decrypt_byte(c, &mut r);
        if i >= len_iv {
            out.push(p);
        }
    }
    out
}

fn flush_a85(group: &mut [u8; 5], n: usize, out: &mut VecDeque<u8>) -> Result<(), PsError> {
    match n {
        0 => Ok(()),
        1 => Err(PsError::Io),
        _ => {
            for slot in group.iter_mut().skip(n) {
                *slot = 84;
            }
            let v = group.iter().fold(0u32, |acc, d| {
                acc.wrapping_mul(85).wrapping_add(u32::from(*d))
            });
            out.extend(v.to_be_bytes().into_iter().take(n - 1));
            Ok(())
        }
    }
}

fn is_ps_whitespace(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | b'\0')
}

/// Bytes per read when a whole file is read under execution limits
/// ([`read_path_limited`]): the limits are looked at once per chunk.
#[cfg(not(target_arch = "wasm32"))]
const READ_CHUNK: usize = 64 * 1024;

/// How often the limits are looked at while a read waits for a FIFO, a
/// terminal or a socket to produce bytes.
#[cfg(not(target_arch = "wasm32"))]
const READ_POLL: std::time::Duration = std::time::Duration::from_millis(10);

/// The interpreter's look at its limits during a whole-file read
/// (`Interp::poll_read`): the whole KiB read since the last look (0 while
/// waiting; see [`read_path_limited`]) and the heap the buffer is about to
/// take (0 for none).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type ReadPoll<'a> = &'a mut dyn FnMut(usize, usize) -> Result<(), PsError>;

/// Make room for `chunk` more bytes in `data`, telling `poll` first how much
/// more heap that takes (the live count already holds the old capacity): `Vec::reserve` grows to `max(2 * capacity, len + chunk)`.
#[cfg(not(target_arch = "wasm32"))]
fn make_room(data: &mut Vec<u8>, chunk: usize, poll: ReadPoll<'_>) -> Result<(), PsError> {
    if data.len() + chunk > data.capacity() {
        let grown = (2 * data.capacity()).max(data.len() + chunk);
        poll(0, grown - data.capacity())?;
        data.reserve(chunk);
    }
    Ok(())
}

/// [`read_path_limited`] for a regular file that is already open (issue
/// #1177): the resolver opens a search-order candidate once, non-blocking,
/// checks the handle, and passes that handle here, so the path is never
/// opened a second time. The file is read on the calling thread, in
/// `READ_CHUNK` pieces, into a buffer sized from its length when the limits
/// allow it. `Ok(None)` when it cannot be read, or is (or grows to be) larger
/// than `cap` bytes, which `path` is named for on stderr as at
/// `paths::read_handle`; the cap is checked on every chunk, besides the
/// limits, so a file that grows after the resolver validated it cannot be
/// read whole.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_file_limited(
    mut f: std::fs::File,
    path: &std::path::Path,
    cap: u64,
    poll: ReadPoll<'_>,
) -> Result<Option<Vec<u8>>, PsError> {
    use std::io::Read;
    let Ok(meta) = f.metadata() else {
        return Ok(None);
    };
    let mut carry = 0usize;
    let mut kib = |n: usize| {
        carry += n;
        let k = carry / 1024;
        carry %= 1024;
        k
    };
    let mut data: Vec<u8> = Vec::new();
    if meta.len() > cap {
        crate::paths::too_large(path, cap);
        return Ok(None);
    }
    let size = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    poll(0, size)?;
    // The whole file's room in one go: no doubling to be refused halfway
    // for a file that passed the check above. A size that cannot be had
    // reads as unreadable, as `std::fs::read` fails on it.
    if data.try_reserve_exact(size.saturating_add(1)).is_err() {
        return Ok(None);
    }
    loop {
        // Fill the room the size gave (no growth for a file that is what
        // `metadata` said); make more only once it is full.
        if data.len() == data.capacity() {
            make_room(&mut data, READ_CHUNK, poll)?;
        }
        let room = (data.capacity() - data.len()).min(READ_CHUNK);
        match f.by_ref().take(room as u64).read_to_end(&mut data) {
            Ok(0) => return Ok(Some(data)),
            Ok(n) => {
                poll(kib(n), 0)?;
                if data.len() as u64 > cap {
                    crate::paths::too_large(path, cap);
                    return Ok(None);
                }
            }
            Err(_) => return Ok(None),
        }
    }
}

/// Read the whole of `path` the way `std::fs::read` does (`Ok(None)` when it
/// cannot be opened or read), but look at the execution limits as the bytes
/// arrive instead of after the last one (issue #702). An `Err` from `poll`
/// stops the read and is returned.
///
/// - A regular file is read on the calling thread, `READ_CHUNK` bytes at a
///   time, into a buffer sized from its length when the limits allow it.
/// - Anything else (`/dev/zero`, a FIFO, a terminal, a socket) may never end
///   or never produce a byte, and the open itself can block, so it is read on
///   a helper thread that hands over chunks through a small channel while
///   this thread waits `READ_POLL` at a time and looks at the limits between
///   waits. When a limit stops the read, the helper is left behind: it exits
///   as soon as its next send fails, or stays blocked in the kernel until the
///   process ends.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_path_limited(
    path: &std::path::Path,
    poll: ReadPoll<'_>,
) -> Result<Option<Vec<u8>>, PsError> {
    use std::io::Read;
    use std::sync::mpsc::{RecvTimeoutError, sync_channel};

    let Ok(meta) = std::fs::metadata(path) else {
        return Ok(None);
    };
    // Steps are charged per whole KiB read, however the source splits its
    // reads: a pipe that returns one byte at a time costs the same as one
    // that returns 64 KiB (the remainder under a KiB is never charged).
    let mut carry = 0usize;
    let mut kib = |n: usize| {
        carry += n;
        let k = carry / 1024;
        carry %= 1024;
        k
    };
    if meta.is_file() {
        let Ok(f) = std::fs::File::open(path) else {
            return Ok(None);
        };
        return read_file_limited(f, path, u64::MAX, poll);
    }
    let mut data: Vec<u8> = Vec::new();
    let (tx, rx) = sync_channel::<std::io::Result<Vec<u8>>>(2);
    let owned = path.to_path_buf();
    let spawned = std::thread::Builder::new()
        .name("pscat-read".into())
        .spawn(move || {
            let mut f = match std::fs::File::open(&owned) {
                Ok(f) => f,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            };
            let mut buf = vec![0u8; READ_CHUNK];
            loop {
                match f.read(&mut buf) {
                    Ok(0) => return,
                    Ok(n) => {
                        if tx.send(Ok(buf[..n].to_vec())).is_err() {
                            return;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                }
            }
        });
    if spawned.is_err() {
        return Ok(None);
    }
    loop {
        match rx.recv_timeout(READ_POLL) {
            Ok(Ok(chunk)) => {
                // The helper allocated the chunk and this thread frees it,
                // whichever way this arm ends: count it as this thread's
                // own, or the free would cancel the copy in `data` out of
                // the interpreter's memory count (`Limits::max_interp_memory`,
                // #1567).
                crate::memtrack::adopt(chunk.capacity() as isize);
                make_room(&mut data, chunk.len(), poll)?;
                data.extend_from_slice(&chunk);
                let n = chunk.len();
                drop(chunk);
                poll(kib(n), 0)?;
            }
            Ok(Err(_)) => return Ok(None),
            Err(RecvTimeoutError::Timeout) => poll(0, 0)?,
            Err(RecvTimeoutError::Disconnected) => return Ok(Some(data)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(f: &FileHandle) -> Vec<u8> {
        let mut out = Vec::new();
        while let Some(b) = f.borrow_mut().read_byte().expect("read") {
            out.push(b);
        }
        out
    }

    fn zlib(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(data).expect("compress in memory");
        z.finish().expect("compress in memory")
    }

    /// Flat runs, text and noise, the mix a page image has.
    fn mixed(len: usize) -> Vec<u8> {
        let mut x: u32 = 9;
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            match (x >> 28) % 4 {
                0 => out.extend(std::iter::repeat_n((x >> 8) as u8, 20_000)),
                1 => out.extend_from_slice(b"the quick brown fox jumps over the lazy dog\n"),
                _ => out.extend((0..500).map(|i| (x >> (i % 24)) as u8)),
            }
        }
        out.truncate(len);
        out
    }

    #[test]
    fn flate_decodes_every_byte_and_stops_at_the_end_of_its_stream() {
        // #1187: one compressed byte that expanded past 512 bytes lost
        // the byte after it. The source must still stop exactly after
        // the zlib stream, whether it is raw bytes or another filter
        // (here ASCIIHex, which hands over one byte per pull).
        for data in [
            vec![b' '; 1 << 20],
            mixed(3 << 20),
            Vec::new(),
            b"x".to_vec(),
        ] {
            let z = zlib(&data);
            let mut raw = z.clone();
            raw.extend_from_slice(b"TAIL");
            let src = PsFile::from_bytes(raw);
            let f = PsFile::filtered(src.clone(), Decoder::flate());
            assert!(drain(&f) == data, "{} bytes from raw", data.len());
            assert_eq!(drain(&src), b"TAIL");

            let mut hex: Vec<u8> = z
                .iter()
                .flat_map(|b| format!("{b:02x}").into_bytes())
                .collect();
            hex.extend_from_slice(b">TAIL");
            let src = PsFile::from_bytes(hex);
            let unhex = PsFile::filtered(src.clone(), Decoder::ascii_hex());
            let f = PsFile::filtered(unhex.clone(), Decoder::flate());
            let mut got = Vec::new();
            f.borrow_mut()
                .read_into(&mut got, usize::MAX)
                .expect("read");
            assert!(got == data, "{} bytes through ASCIIHex", data.len());
            assert_eq!(drain(&unhex), b"", "the hex filter is at its EOD");
            assert_eq!(drain(&src), b"TAIL");
        }
    }

    #[test]
    fn a_corrupt_flate_stream_hands_over_what_came_before_the_damage() {
        let data = mixed(200_000);
        let mut z = zlib(&data);
        let at = z.len() / 2;
        for b in &mut z[at..at + 8] {
            *b ^= 0xA5;
        }
        let f = PsFile::filtered(PsFile::from_bytes(z), Decoder::flate());
        let mut got = Vec::new();
        let r = f.borrow_mut().read_into(&mut got, usize::MAX);
        assert_eq!(r, Err(PsError::Io));
        assert!(!got.is_empty() && data.starts_with(&got[..got.len().min(1000)]));
        assert_eq!(
            f.borrow_mut().read_byte(),
            Err(PsError::Io),
            "and stays broken"
        );

        // A stream cut short is a premature end of data, not an error.
        let z = zlib(&data);
        let f = PsFile::filtered(
            PsFile::from_bytes(z[..z.len() / 2].to_vec()),
            Decoder::flate(),
        );
        let got = drain(&f);
        assert!(!got.is_empty() && data.starts_with(&got));
    }

    #[cfg(unix)]
    #[test]
    fn a_limited_handle_read_enforces_its_own_cap() {
        // Issue #1177: the cap is the limited reader's own, not a trust in
        // what the resolver saw when it opened the file. No limit is hit:
        // `poll` always allows, as a time-only limit does.
        let dir = std::env::temp_dir().join(format!("pscat-limited-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lib.ps");
        std::fs::write(&path, vec![b'x'; 5000]).unwrap();
        let mut allow = |_: usize, _: usize| Ok(());
        let open = || std::fs::File::open(&path).unwrap();
        let got = read_file_limited(open(), &path, 5000, &mut allow).unwrap();
        assert_eq!(got.map(|d| d.len()), Some(5000));
        assert_eq!(read_file_limited(open(), &path, 4999, &mut allow), Ok(None));
        assert_eq!(read_file_limited(open(), &path, 100, &mut allow), Ok(None));
        // A file that grows after it was opened and sized: 100 KiB when
        // opened (the cap), 10 KiB more appended after the first chunk.
        let grow = dir.join("grow.ps");
        std::fs::write(&grow, vec![b'y'; 100 * 1024]).unwrap();
        let mut appended = false;
        let mut poll_and_grow = |_: usize, _: usize| {
            if !appended {
                appended = true;
                use std::io::Write;
                let mut a = std::fs::OpenOptions::new()
                    .append(true)
                    .open(&grow)
                    .unwrap();
                a.write_all(&vec![b'z'; 10 * 1024]).unwrap();
            }
            Ok(())
        };
        let f = std::fs::File::open(&grow).unwrap();
        let got = read_file_limited(f, &grow, 100 * 1024, &mut poll_and_grow);
        assert_eq!(got, Ok(None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dropped_file_that_could_not_write_leaves_a_note() {
        let path = std::env::temp_dir().join(format!("pscat-lost-{}", std::process::id()));
        std::fs::write(&path, b"x").unwrap();
        // A read-only handle: buffering succeeds, the flush at drop cannot.
        let lost = Rc::new(Cell::new(false));
        let mut sink = DiskSink::new(std::fs::File::open(&path).unwrap(), lost.clone());
        sink.write(b"data").unwrap();
        assert!(!lost.get());
        drop(sink);
        assert!(lost.get());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn setting_the_position_recounts_lines_and_the_consumed_count() {
        let f = PsFile::from_bytes(b"a\r\nb\rc\nd".to_vec());
        let at = |pos: i64| {
            f.borrow_mut().set_file_position(pos).unwrap();
            (f.borrow().line(), f.borrow().pos())
        };
        // After the CR of a CRLF pair the LF half must not count again.
        assert_eq!(at(2), (2, 2));
        assert_eq!(at(3), (2, 3));
        f.borrow_mut().read_byte().unwrap();
        assert_eq!(f.borrow().line(), 2);
        assert_eq!(at(4), (2, 4));
        assert_eq!(at(5), (3, 5));
        assert_eq!(at(0), (1, 0));
        assert_eq!(at(7), (4, 7));
        // Reading on from a CR whose LF follows counts one line ending.
        f.borrow_mut().set_file_position(2).unwrap();
        assert_eq!(drain(&f), b"\nb\rc\nd");
        assert_eq!(f.borrow().line(), 4);
        assert_eq!(
            f.borrow_mut().set_file_position(9),
            Err(PsError::Rangecheck)
        );
        assert_eq!(
            f.borrow_mut().set_file_position(-1),
            Err(PsError::Rangecheck)
        );
    }

    /// What a `SubFileDecode` filter over `src` passes, and how far into
    /// `src` it read (`EODCount` 0 means no limit for an empty string).
    fn subfile(src: &[u8], eod: &[u8], count: u64) -> (Vec<u8>, usize) {
        let source = PsFile::from_bytes(src.to_vec());
        let f = PsFile::filtered(source.clone(), Decoder::subfile(eod.to_vec(), count));
        let out = drain(&f);
        let at = source.borrow().pos();
        (out, at)
    }

    /// The source is left exactly after the filter's last byte: the
    /// EODString consumed (count 0) or passed (count n), nothing more, so
    /// the scanner resumes on the next byte.
    #[test]
    fn subfile_stops_exactly_at_its_end() {
        assert_eq!(subfile(b"abcEODdefEOD", b"EOD", 0), (b"abc".to_vec(), 6));
        assert_eq!(subfile(b"abcEODdefEOD", b"EOD", 1), (b"abcEOD".to_vec(), 6));
        assert_eq!(
            subfile(b"abcEODdefEOD", b"EOD", 2),
            (b"abcEODdefEOD".to_vec(), 12)
        );
        assert_eq!(subfile(b"0123456789", b"", 4), (b"0123".to_vec(), 4));
        assert_eq!(subfile(b"0123", b"", 0), (b"0123".to_vec(), 4));
    }

    /// Like the other decoders it fills a buffer when asked for a byte
    /// (#1576), so one `read` takes the source on to the filter's end;
    /// it never goes past the end.
    #[test]
    fn subfile_reads_ahead_but_never_past_its_end() {
        let source = PsFile::from_bytes(b"abcdefEODtail".to_vec());
        let f = PsFile::filtered(source.clone(), Decoder::subfile(b"EOD".to_vec(), 0));
        assert_eq!(f.borrow_mut().read_byte().expect("read"), Some(b'a'));
        assert_eq!(source.borrow().pos(), 9);
        let source = PsFile::from_bytes(b"0123456789".to_vec());
        let f = PsFile::filtered(source.clone(), Decoder::subfile(Vec::new(), 4));
        assert_eq!(f.borrow_mut().read_byte().expect("read"), Some(b'0'));
        assert_eq!(source.borrow().pos(), 4);
    }

    /// Matches never overlap, a partial match is released as plain data
    /// when it fails, and is dropped when the source ends inside it (gs).
    #[test]
    fn subfile_matches_like_ghostscript() {
        assert_eq!(subfile(b"xaaay", b"aa", 1).0, b"xaa");
        assert_eq!(subfile(b"xaaay", b"aa", 2).0, b"xaaay");
        assert_eq!(subfile(b"aaabaaabaab", b"aab", 0).0, b"a");
        assert_eq!(subfile(b"abababcab", b"ababc", 0).0, b"ab");
        assert_eq!(subfile(b"abcEO", b"EOD", 0).0, b"abc");
        assert_eq!(subfile(b"abcdef", b"abcdefg", 0).0, b"");
    }

    /// A string that is all one byte makes the failure table's fallback
    /// walk its longest chain: it must stay linear, and still right.
    #[test]
    fn subfile_table_handles_a_repetitive_string() {
        let eod = vec![b'a'; 1000];
        let mut src = vec![b'a'; 999];
        src.push(b'b');
        src.extend(vec![b'a'; 1000]);
        src.extend(b"tail");
        let (out, at) = subfile(&src, &eod, 0);
        assert_eq!(out.len(), 1000);
        assert_eq!(at, 999 + 1 + 1000);
    }

    /// `read_into` against a `read_byte` loop (#896), through
    /// [`crate::fuzzing::filters`], which builds the chain twice and panics
    /// on any difference in bytes, error, byte and line counts or the
    /// bottom file's position. Every committed filter seed (DCT included),
    /// at each of the four chunk sizes, plus decoded output full of CR and
    /// LF (so the line counts are exercised), errors after some output,
    /// and pseudo-random bytes for every decoder pair.
    #[test]
    fn bulk_reads_match_byte_reads_through_every_filter() {
        let check = |sel: u8, payload: &[u8]| {
            for size in 0..4u8 {
                let mut input = vec![(sel & 0x3f) | (size << 6)];
                input.extend_from_slice(payload);
                crate::fuzzing::filters(&input);
            }
        };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz");
        let mut seeds = 0;
        for kind in ["seeds", "regressions"] {
            let Ok(dir) = std::fs::read_dir(root.join(kind).join("filters")) else {
                continue;
            };
            for entry in dir.flatten() {
                let data = std::fs::read(entry.path()).expect("seed");
                if let Some((&sel, payload)) = data.split_first() {
                    check(sel, payload);
                    seeds += 1;
                }
            }
        }
        assert!(seeds >= 8, "filter seeds went missing");
        // Single decoders (the second slot 7 is none): selector = code | 7 << 3.
        let one = |code: u8| code | (7 << 3);
        let crlf = b"0d0a0d0d0a0a 41 0a 0d 42>tail\r\n";
        check(one(0), crlf);
        check(one(0), b"0d0a0dzz>"); // ioerror after three bytes
        check(one(1), b"!<N?+\"\n!<N?+~>\rrest");
        check(
            one(2),
            &[3, b'\r', b'\n', b'\r', b'x', 252, b'\n', 128, b'\r'],
        );
        check(one(5), &lzw_pack(&[256, 13, 10, 13, 258, 259, 10, 257]));
        // SubFileDecode is the bottom decoder when the first code is 7: the
        // payload's first byte is the EODString's length (top two bits) and
        // the EODCount (low three), then the string, then the data.
        check(one(7), b"\xc1EODabc\r\nEODdef\rEODghi");
        check(one(7), b"\xc0EODabcEODdef");
        check(one(7), b"\x03abcdefgh\n");
        check(7 | (1 << 3), b"\xc0>>616263>EODdef");
        {
            use std::io::Write;
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            let text: Vec<u8> = (0..5000u32)
                .map(|i| b"ab\r\n\rc\n"[(i % 7) as usize])
                .collect();
            z.write_all(&text).unwrap();
            let mut packed = z.finish().unwrap();
            packed.extend_from_slice(b"\nafter");
            check(one(4), &packed);
            packed.truncate(packed.len() / 2); // data runs out mid-stream
            check(one(4), &packed);
        }
        // Hex over hex: a chain, the inner layer's lines counted too.
        check(0, b"3044 3041 3044 3e>\n");
        // Pseudo-random bytes for every decoder pair (xorshift, fixed seed).
        let mut x: u32 = 0x9e37_79b9;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for sel in 0..64u8 {
            for len in [0usize, 1, 5, 40, 700] {
                let payload: Vec<u8> = (0..len).map(|_| next() as u8).collect();
                check(sel, &payload);
                // The same, as ASCII hex digits and line ends only.
                let hexish: Vec<u8> = payload
                    .iter()
                    .map(|b| b"0123456789abcdef\r\n> "[usize::from(b % 20)])
                    .collect();
                check(sel, &hexish);
            }
        }
    }

    #[test]
    fn ascii_hex_decodes_and_stops_at_eod() {
        let src = PsFile::from_bytes(b"48 65 6c6C6f>tail".to_vec());
        let f = PsFile::filtered(src.clone(), Decoder::ascii_hex());
        assert_eq!(drain(&f), b"Hello");
        // The filter consumed exactly through '>' — 'tail' remains.
        assert_eq!(src.borrow_mut().read_byte().expect("read"), Some(b't'));
    }

    #[test]
    fn ascii85_matches_the_lexer() {
        let src = PsFile::from_bytes(b"BOu!r~>rest".to_vec());
        let f = PsFile::filtered(src.clone(), Decoder::ascii85());
        assert_eq!(drain(&f), b"hell");
        assert_eq!(src.borrow_mut().read_byte().expect("read"), Some(b'r'));
    }

    #[test]
    fn a_filter_reads_on_to_its_end_marker_whatever_was_asked() {
        // One byte asked of "AB": the `>` is taken too (#1576).
        let src = PsFile::from_bytes(b"4142>rest".to_vec());
        let f = PsFile::filtered(src.clone(), Decoder::AsciiHex { hi: None });
        assert_eq!(f.borrow_mut().read_byte().expect("read"), Some(b'A'));
        assert_eq!(src.borrow_mut().read_byte().expect("read"), Some(b'r'));
        // ASCII85 over run-length, the shape of GIMP's rows: "abc" and the
        // EOD, five bytes, so the last ASCII85 group is partial; one byte
        // asked, and the `~>` is behind it.
        let src = PsFile::from_bytes(b"!b#PJJ,~>rest".to_vec());
        let a85 = PsFile::filtered(src.clone(), Decoder::ascii85());
        let rl = PsFile::filtered(a85, Decoder::RunLength);
        assert!(rl.borrow_mut().read_byte().expect("read").is_some());
        assert_eq!(src.borrow_mut().read_byte().expect("read"), Some(b'r'));
    }

    #[test]
    fn run_length_end_marker_is_taken_at_a_full_buffer() {
        // 2048 bytes in two runs, then the EOD: reading the lot takes the EOD.
        let mut data = vec![127];
        data.extend([b'x'; 128]);
        for _ in 0..15 {
            data.extend([127]);
            data.extend([b'x'; 128]);
        }
        data.extend([128, b'R']);
        let src = PsFile::from_bytes(data);
        let f = PsFile::filtered(src.clone(), Decoder::RunLength);
        assert_eq!(f.borrow_mut().read_byte().expect("read"), Some(b'x'));
        assert_eq!(src.borrow_mut().read_byte().expect("read"), Some(b'R'));
    }

    #[test]
    fn bytes_before_a_decode_error_come_first() {
        // "AB" then a bad digit: the two bytes are read, then the `ioerror`
        // (read ahead met it first and held it).
        let src = PsFile::from_bytes(b"4142zz>".to_vec());
        let f = PsFile::filtered(src, Decoder::AsciiHex { hi: None });
        assert_eq!(f.borrow_mut().read_byte().expect("read"), Some(b'A'));
        assert_eq!(f.borrow_mut().read_byte().expect("read"), Some(b'B'));
        assert_eq!(f.borrow_mut().read_byte(), Err(PsError::Io));
    }

    #[test]
    fn run_length_roundtrip() {
        // literal "ab", then 'c' x 4, then EOD.
        let src = PsFile::from_bytes(vec![1, b'a', b'b', 253, b'c', 128, b'X']);
        let f = PsFile::filtered(src.clone(), Decoder::RunLength);
        assert_eq!(drain(&f), b"abcccc");
        assert_eq!(src.borrow_mut().read_byte().expect("read"), Some(b'X'));
    }

    /// Pack LZW codes MSB-first at the widths the decoder expects (9 bits,
    /// widening one code early as the table fills, EarlyChange=1).
    fn lzw_pack(codes: &[u32]) -> Vec<u8> {
        let (mut acc, mut nbits, mut width, mut entries) = (0u64, 0u32, 9u32, 0usize);
        let mut first = true;
        let mut out = Vec::new();
        for &c in codes {
            acc = (acc << width) | u64::from(c);
            nbits += width;
            while nbits >= 8 {
                out.push((acc >> (nbits - 8)) as u8);
                nbits -= 8;
            }
            acc &= (1 << nbits) - 1;
            if c == 256 {
                (width, entries, first) = (9, 0, true);
            } else if c != 257 {
                if first {
                    first = false;
                } else {
                    entries += 1;
                }
                if entries + 258 + 1 >= 1 << width && width < 12 {
                    width += 1;
                }
            }
        }
        if nbits > 0 {
            out.push((acc << (8 - nbits)) as u8);
        }
        out
    }

    #[test]
    fn lzw_table_stops_growing_when_full() {
        // 'a', then each next code is the slot about to be defined, so every
        // entry is one byte longer than the last; then the longest valid
        // code, over and over, with no clear code in sight.
        let mut codes = vec![256, 97];
        codes.extend(258..4096);
        codes.extend(std::iter::repeat_n(4095, 500));
        let f = PsFile::filtered(PsFile::from_bytes(lzw_pack(&codes)), Decoder::lzw());
        let out = drain(&f);
        // 'a' + entries of length 2..=3839 for the ramp + 500 x 3839.
        assert!(out.len() > 500 * 3800, "decoded {} bytes", out.len());
        let Kind::Filter {
            dec: Decoder::Lzw(st),
            ..
        } = &f.borrow().kind
        else {
            panic!("not an LZW filter");
        };
        assert_eq!(
            st.table.len(),
            4096 - 258,
            "the table is capped at 4096 codes"
        );
    }

    #[test]
    fn eexec_binary_roundtrip() {
        // Encrypt "42 =" with the eexec cipher (4-byte lead), decrypt back.
        let mut r: u16 = 55665;
        let mut enc = Vec::new();
        for &p in b"\0\0\0\0" {
            let c = p ^ (r >> 8) as u8;
            r = (u16::from(c).wrapping_add(r))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            enc.push(c);
        }
        for &p in b"42 =" {
            let c = p ^ (r >> 8) as u8;
            r = (u16::from(c).wrapping_add(r))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            enc.push(c);
        }
        let f = PsFile::filtered(PsFile::from_bytes(enc), Decoder::eexec());
        assert_eq!(drain(&f), b"42 =");
    }

    #[test]
    fn charstring_decrypt_roundtrip() {
        let mut r: u16 = 4330;
        let mut enc = Vec::new();
        for &p in &[0u8, 0, 0, 0, 13, 14] {
            let c = p ^ (r >> 8) as u8;
            r = (u16::from(c).wrapping_add(r))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            enc.push(c);
        }
        assert_eq!(decrypt_charstring(&enc, 4), vec![13, 14]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn limited_reads_charge_whole_kib_and_return_every_byte() {
        let path = std::env::temp_dir().join(format!("pscat-file-kib-{}.bin", std::process::id()));
        let body: Vec<u8> = (0..(3 * READ_CHUNK + 1500))
            .map(|i| (i % 251) as u8)
            .collect();
        std::fs::write(&path, &body).unwrap();
        let mut kib_total = 0usize;
        let got = read_path_limited(&path, &mut |k, _| {
            kib_total += k;
            Ok(())
        });
        let _ = std::fs::remove_file(&path);
        assert_eq!(got, Ok(Some(body.clone())));
        assert_eq!(kib_total, body.len() / 1024, "whole KiB only");
        // A limit from the poll stops the read and is what comes back.
        let path = std::env::temp_dir().join(format!("pscat-file-kib2-{}.bin", std::process::id()));
        std::fs::write(&path, &body).unwrap();
        let got = read_path_limited(&path, &mut |_, _| Err(PsError::TimeExceeded));
        let _ = std::fs::remove_file(&path);
        assert_eq!(got, Err(PsError::TimeExceeded));
        // Not there: unreadable, not an error.
        assert_eq!(
            read_path_limited(std::path::Path::new("/no/such/pscat/file"), &mut |_, _| Ok(
                ()
            )),
            Ok(None)
        );
    }
}
