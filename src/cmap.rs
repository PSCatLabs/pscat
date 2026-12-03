//! CMap resources (#1655, part 1 of `composefont`, #1272): the code-to-CID
//! map the CIDInit procedure set (`ops/cidinit.rs`) builds between
//! `begincmap` and `endcmap`, and the decoder a Type 0 font's `show` will
//! read strings through (#1657).
//!
//! Everything here follows Ghostscript 10.07.1, whose behaviour the tests
//! pin (`tests/cmap_resources.rs`): the records `gs_cmap.ps` makes of each
//! `end...range`/`end...char` call (a shared prefix, a key per entry, and
//! consecutive records with the same shape merged), the checks `.buildcmap`
//! (`zfcmap.c`) makes at `defineresource`, and the decoding of
//! `gs_cmap_adobe1_decode_next` (`gsfcmap1.c`), quirks included:
//!
//! - The code space ranges are not used to decode, only checked at
//!   `defineresource`. A code is matched against the mappings themselves.
//! - Records are searched last-defined first, so a later block (or the
//!   program's own blocks after `usecmap`) wins; within one merged record the
//!   first matching entry wins.
//! - Only the first `endnotdef...` call of a CMap maps every code of a range
//!   to its one CID; a later call maps a range like `cidrange` does (gs
//!   rewrites the value type of the first notdef block only).
//! - A code that matches nothing is CID 0, and its length comes from a
//!   partial match (gs's own rule, odd as it is) or else from the shortest
//!   mapping; a tail shorter than that is no glyph at all.
//!
//! A range is stored as its two ends, never expanded, so `<00000000>
//! <ffffffff>` costs what `<00> <01>` does. Decoding walks every record and
//! reports that walk in [`Decoded::work`] for the caller to charge.

use crate::error::PsError;

/// The longest code a CMap can map (`MAX_CMAP_CODE_SIZE` in gs).
pub const MAX_CODE_SIZE: usize = 4;

/// How a record turns a matched code into a CID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    /// The record's value plus the code's position in its range
    /// (`CODE_VALUE_CID`).
    Cid,
    /// The record's value for every code of its range (`CODE_VALUE_NOTDEF`).
    Notdef,
}

/// One entry of a record: the low and high key (equal for a `...char`
/// entry) and the CID they map to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    lo: [u8; MAX_CODE_SIZE],
    hi: [u8; MAX_CODE_SIZE],
    value: u16,
}

/// A record (`gx_cmap_lookup_range_t`): codes that start with `prefix` and
/// go on with `key_size` more bytes, each matched against the entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lookup {
    prefix: [u8; MAX_CODE_SIZE],
    prefix_len: u8,
    key_size: u8,
    is_range: bool,
    kind: ValueKind,
    font_index: u8,
    entries: Vec<Entry>,
}

impl Lookup {
    fn code_len(&self) -> usize {
        usize::from(self.prefix_len) + usize::from(self.key_size)
    }

    fn prefix(&self) -> &[u8] {
        &self.prefix[..usize::from(self.prefix_len)]
    }

    /// Whether `other` would merge into this record (gs compares the
    /// prefix, the parameters and the font index).
    fn same_shape(&self, other: &Lookup) -> bool {
        self.prefix() == other.prefix()
            && self.key_size == other.key_size
            && self.is_range == other.is_range
            && self.kind == other.kind
            && self.font_index == other.font_index
    }
}

/// One code space range: low and high code, `len` bytes each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CodeRange {
    lo: [u8; MAX_CODE_SIZE],
    hi: [u8; MAX_CODE_SIZE],
    len: u8,
}

/// The three maps of a CMap (gs's `.CodeMapData`), and whether anything
/// went into them that `.buildcmap` refuses with `rangecheck`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Maps {
    codespace: Vec<CodeRange>,
    def: Vec<Lookup>,
    notdef: Vec<Lookup>,
    /// Something `.buildcmap` rejects (a code space range that is not two
    /// strings of one length from 1 to 4 bytes in order, an odd item left
    /// over, a code longer than 4 bytes, a range whose ends differ in length).
    defect: bool,
}

impl Maps {
    fn slots(&self) -> usize {
        self.codespace.len()
            + self.def.iter().map(|l| 1 + l.entries.len()).sum::<usize>()
            + self
                .notdef
                .iter()
                .map(|l| 1 + l.entries.len())
                .sum::<usize>()
    }
}

/// The blocks made since `begincmap` (gs's `.TempMaps`), added to the maps
/// by `endcmap`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Open {
    maps: Maps,
    /// `endnotdef...` calls so far, and the records the first one made:
    /// those become [`ValueKind::Notdef`] at `endcmap`.
    notdef_calls: usize,
    first_notdef_records: usize,
}

/// A CMap's code map: the value of its `CodeMap` entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CMap {
    maps: Maps,
    open: Option<Open>,
    built: bool,
}

/// Which map an `end...` call adds to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// `endcidrange`, `endcidchar`.
    Cid,
    /// `endnotdefrange`, `endnotdefchar`.
    Notdef,
}

/// One code decoded by [`CMap::decode_next`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoded {
    /// The CID, or `None` for a tail too short to be a code (gs's
    /// `GS_NO_GLYPH`; its `show` draws CID 0 for it).
    pub cid: Option<u32>,
    /// The descendant font (`usefont`; always 0 for now).
    pub font_index: u8,
    /// Bytes of the string the code took: at least 1, at most what is left.
    pub consumed: usize,
    /// Records and entries the lookup visited, for the caller to charge.
    pub work: usize,
}

/// An item of an `end...` call: a code or a CID.
#[derive(Clone, Copy, Debug)]
pub enum Item<'a> {
    /// A string operand.
    Code(&'a [u8]),
    /// An integer operand.
    Int(i64),
    /// Anything else.
    Other,
}

fn code(item: Item<'_>) -> Result<&[u8], PsError> {
    match item {
        Item::Code(c) => Ok(c),
        _ => Err(PsError::Typecheck),
    }
}

/// gs's `.endmapvalue`: a CID is stored in two bytes.
fn cid_value(item: Item<'_>) -> Result<u16, PsError> {
    match item {
        Item::Int(i) => u16::try_from(i).map_err(|_| PsError::Rangecheck),
        _ => Err(PsError::Typecheck),
    }
}

fn array4(bytes: &[u8]) -> [u8; MAX_CODE_SIZE] {
    let mut out = [0; MAX_CODE_SIZE];
    out[..bytes.len()].copy_from_slice(bytes);
    out
}

/// A record before the defect check: `None` when gs would build a record
/// `.buildcmap` refuses.
type Made = Option<Lookup>;

/// gs's `.endmapranges` for one `lo hi cid` group.
fn range_record(
    lo: Item<'_>,
    hi: Item<'_>,
    cid: Item<'_>,
    kind: ValueKind,
) -> Result<Made, PsError> {
    let hi = code(hi)?;
    let lo = code(lo)?;
    let len = hi.len();
    let prefix_len = if lo == hi {
        // A single code: no prefix for one byte, the first byte otherwise.
        if len == 0 {
            return Err(PsError::Rangecheck);
        }
        usize::from(len != 1)
    } else {
        // The leading bytes the two ends share, at most all but the last.
        let mut n = 0;
        while n + 1 < len {
            let Some(&b) = lo.get(n) else {
                return Err(PsError::Rangecheck);
            };
            if b != hi[n] {
                break;
            }
            n += 1;
        }
        n
    };
    let key_size = len - prefix_len;
    if key_size > 255 {
        return Err(PsError::Rangecheck);
    }
    if lo.len() < prefix_len {
        return Err(PsError::Rangecheck);
    }
    let value = cid_value(cid)?;
    if lo.len() != len || len > MAX_CODE_SIZE || key_size == 0 {
        return Ok(None);
    }
    Ok(Some(Lookup {
        prefix: array4(&hi[..prefix_len]),
        prefix_len: prefix_len as u8,
        key_size: key_size as u8,
        is_range: true,
        kind,
        font_index: 0,
        entries: vec![Entry {
            lo: array4(&lo[prefix_len..]),
            hi: array4(&hi[prefix_len..]),
            value,
        }],
    }))
}

/// gs's `.endmapchars` for one `code cid` pair.
fn char_record(c: Item<'_>, cid: Item<'_>, kind: ValueKind) -> Result<Made, PsError> {
    let c = code(c)?;
    if c.is_empty() {
        return Err(PsError::Rangecheck);
    }
    // gs writes the key length into a byte of the record's parameters.
    if c.len() - 1 > 255 {
        return Err(PsError::Rangecheck);
    }
    let value = cid_value(cid)?;
    if c.len() > MAX_CODE_SIZE {
        return Ok(None);
    }
    // One byte is all prefix; a longer code keeps its first byte as the
    // prefix and the rest as the key.
    let prefix_len = 1;
    let key = array4(&c[prefix_len..]);
    Ok(Some(Lookup {
        prefix: array4(&c[..prefix_len]),
        prefix_len: prefix_len as u8,
        key_size: (c.len() - prefix_len) as u8,
        is_range: false,
        kind,
        font_index: 0,
        entries: vec![Entry {
            lo: key,
            hi: key,
            value,
        }],
    }))
}

/// The records one `end...` call makes of its items, merged as gs merges
/// consecutive records of one shape, and whether a record gs would refuse
/// at `defineresource` was among them. gs refuses a code that is not a
/// string or a CID that is not an integer (`typecheck`), an empty code, a CID
/// outside 0 to 65535 or a key over 255 bytes (`rangecheck`) there and then.
/// `tick` is called once a group, for the caller to poll its limits.
pub fn records(
    items: &[Item<'_>],
    ranges: bool,
    kind: ValueKind,
    tick: &mut dyn FnMut() -> Result<(), PsError>,
) -> Result<(Vec<Lookup>, bool), PsError> {
    let group = if ranges { 3 } else { 2 };
    let mut out: Vec<Lookup> = Vec::new();
    let mut defect = !items.len().is_multiple_of(group);
    for g in items.chunks_exact(group) {
        tick()?;
        let made = if ranges {
            range_record(g[0], g[1], g[2], kind)?
        } else {
            char_record(g[0], g[1], kind)?
        };
        let Some(rec) = made else {
            defect = true;
            continue;
        };
        match out.last_mut() {
            Some(last) if last.same_shape(&rec) => {
                // Two one-byte chars of one code merge into a record with no
                // key bytes and two values, which `.buildcmap` refuses.
                defect |= rec.key_size == 0;
                last.entries.extend(rec.entries);
            }
            _ => out.push(rec),
        }
    }
    Ok((out, defect))
}

/// The code space ranges of one `endcodespacerange` call. gs checks them at
/// `defineresource` only, so a bad one is a defect, not an error.
pub fn codespace(items: &[Item<'_>]) -> (Vec<CodeRangeOut>, bool) {
    let mut out = Vec::new();
    let mut defect = !items.len().is_multiple_of(2);
    for pair in items.chunks_exact(2) {
        match (pair[0], pair[1]) {
            (Item::Code(lo), Item::Code(hi))
                if !lo.is_empty()
                    && lo.len() <= MAX_CODE_SIZE
                    && hi.len() == lo.len()
                    && lo <= hi =>
            {
                out.push(CodeRangeOut(CodeRange {
                    lo: array4(lo),
                    hi: array4(hi),
                    len: lo.len() as u8,
                }));
            }
            _ => defect = true,
        }
    }
    (out, defect)
}

/// A code space range [`codespace`] made, for [`CMap::add_codespace`].
#[derive(Clone, Copy, Debug)]
pub struct CodeRangeOut(CodeRange);

/// Why `defineresource` refuses a CMap's code map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildError;

impl CMap {
    /// The map `begincmap` starts: empty and open for blocks.
    pub fn begin() -> CMap {
        CMap {
            open: Some(Open::default()),
            ..CMap::default()
        }
    }

    /// Whether blocks can be added (`begincmap` was run and `endcmap` not
    /// yet): gs's `.TempMaps` exists.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether `defineresource` has checked and built it (gs's `CodeMap` is
    /// no longer `null`). Only a built map can be decoded through a font.
    pub fn is_built(&self) -> bool {
        self.built
    }

    /// Slots a copy of the map holds, for charging the copy.
    pub fn slots(&self) -> usize {
        self.maps.slots() + self.open.as_ref().map_or(0, |o| o.maps.slots())
    }

    /// Records and entries, for a decode's worst-case work.
    pub fn records(&self) -> usize {
        self.maps.def.len() + self.maps.notdef.len()
    }

    /// `endcodespacerange`: the ranges go into the open blocks.
    pub fn add_codespace(&mut self, ranges: Vec<CodeRangeOut>, defect: bool) {
        if let Some(open) = &mut self.open {
            open.maps.codespace.extend(ranges.into_iter().map(|r| r.0));
            open.maps.defect |= defect;
        }
    }

    /// `endcidrange` and the rest: the call's records go into the open
    /// blocks, as one block.
    pub fn add_records(&mut self, target: Target, records: Vec<Lookup>, defect: bool) {
        let Some(open) = &mut self.open else {
            return;
        };
        open.maps.defect |= defect;
        match target {
            Target::Cid => open.maps.def.extend(records),
            Target::Notdef => {
                if open.notdef_calls == 0 {
                    open.first_notdef_records = records.len();
                }
                open.notdef_calls += 1;
                open.maps.notdef.extend(records);
            }
        }
    }

    /// `usecmap`: the maps become a copy of `parent`'s (gs copies its
    /// `.CodeMapData`); blocks still open stay open, and `endcmap` adds them
    /// after the parent's, so they win.
    pub fn use_cmap(&mut self, parent: &CMap) {
        self.maps = parent.maps.clone();
    }

    /// `endcmap`: the open blocks are added to the maps, the first
    /// `endnotdef...` call's records mapping every code of a range to one
    /// CID. `false` when no `begincmap` is open.
    pub fn end(&mut self) -> bool {
        let Some(mut open) = self.open.take() else {
            return false;
        };
        for rec in open.maps.notdef.iter_mut().take(open.first_notdef_records) {
            rec.kind = ValueKind::Notdef;
        }
        self.maps.codespace.append(&mut open.maps.codespace);
        self.maps.def.append(&mut open.maps.def);
        self.maps.notdef.append(&mut open.maps.notdef);
        self.maps.defect |= open.maps.defect;
        true
    }

    /// `.buildcmap`'s checks of the maps: at least one code space range and
    /// nothing refused (`rangecheck` in gs).
    pub fn check(&self) -> Result<(), BuildError> {
        if self.maps.codespace.is_empty() || self.maps.defect {
            return Err(BuildError);
        }
        Ok(())
    }

    /// Mark the map built, once [`check`](Self::check) passed.
    pub fn set_built(&mut self) {
        self.built = true;
    }

    /// [`check`](Self::check), then [`set_built`](Self::set_built).
    pub fn build(&mut self) -> Result<(), BuildError> {
        self.check()?;
        self.set_built();
        Ok(())
    }

    /// gs's `gs_cmap_get_shortest_chr`: the shortest code a mapping takes,
    /// and its font, the earliest such record winning a tie; 4 with none.
    fn shortest(&self) -> (usize, u8) {
        let mut len = MAX_CODE_SIZE;
        let mut font = 0;
        for l in self.maps.def.iter().rev() {
            if l.code_len() <= len {
                len = l.code_len();
                font = l.font_index;
            }
        }
        (len, font)
    }

    /// Decode the code at the start of `s` (not empty), as gs's
    /// `gs_cmap_adobe1_decode_next` does: the mappings, then the notdef
    /// mappings, then CID 0 with the length of a partial match, or of the
    /// shortest mapping, or of the rest of `s` when that is shorter.
    pub fn decode_next(&self, s: &[u8]) -> Decoded {
        debug_assert!(!s.is_empty());
        let mut work = 0;
        let def = scan(&self.maps.def, s, &mut work);
        if let Scan::Found { cid, len, font } = def {
            return Decoded {
                cid: Some(cid),
                font_index: font,
                consumed: len,
                work,
            };
        }
        let notdef = scan(&self.maps.notdef, s, &mut work);
        if let Scan::Found { cid, len, font } = notdef {
            return Decoded {
                cid: Some(cid),
                font_index: font,
                consumed: len,
                work,
            };
        }
        if let Scan::Partial(Some((len, font))) = def {
            return Decoded {
                cid: Some(0),
                font_index: font,
                consumed: len,
                work,
            };
        }
        let (len, font) = self.shortest();
        work += self.maps.def.len();
        if len <= s.len() {
            Decoded {
                cid: Some(0),
                font_index: font,
                consumed: len,
                work,
            }
        } else {
            // gs moves to the end of the string (and past it, by the notdef
            // pass's partial match: clamped here).
            Decoded {
                cid: None,
                font_index: font,
                consumed: s.len(),
                work,
            }
        }
    }
}

/// What one pass over a map found.
#[derive(Clone, Copy, Debug)]
enum Scan {
    Found {
        cid: u32,
        len: usize,
        font: u8,
    },
    /// No mapping; the length and font of the partial match, if any.
    Partial(Option<(usize, u8)>),
}

/// gs's `code_map_decode_next_multidim_regime`: records last first, entries
/// first first. Its partial-match bookkeeping is kept as gs has it: a record
/// counts as a partial match when more of its bytes matched than the longest
/// partial match's *length* so far (gs compares a count with a length).
fn scan(map: &[Lookup], s: &[u8], work: &mut usize) -> Scan {
    let mut pm_max = 0;
    let mut pm = None;
    for rec in map.iter().rev() {
        *work += 1;
        let pre = usize::from(rec.prefix_len);
        let ks = usize::from(rec.key_size);
        let len = pre + ks;
        if s.len() < len {
            continue;
        }
        if pre > 0 {
            let j = rec
                .prefix()
                .iter()
                .zip(s)
                .take_while(|(a, b)| a == b)
                .count();
            if j == 0 {
                continue;
            }
            if j < pre {
                if pm_max < j {
                    pm_max = len;
                    pm = Some((len, rec.font_index));
                }
                continue;
            }
        }
        let key = &s[pre..len];
        for e in &rec.entries {
            *work += 1;
            let l = key
                .iter()
                .enumerate()
                .take_while(|&(i, &c)| e.lo[i] <= c && c <= e.hi[i])
                .count();
            if pm_max < pre + l {
                pm_max = len;
                pm = Some((len, rec.font_index));
            }
            if l == ks {
                let cid = match rec.kind {
                    ValueKind::Notdef => u32::from(e.value),
                    // gs adds in a C `int`: wraps at 32 bits.
                    ValueKind::Cid => u32::from(e.value).wrapping_add(offset(key, e)),
                };
                return Scan::Found {
                    cid,
                    len,
                    font: rec.font_index,
                };
            }
        }
    }
    Scan::Partial(pm)
}

/// gs's `gs_multidim_CID_offset`: the key's place in its range, read as a
/// many-dimensional array whose last byte varies fastest.
fn offset(key: &[u8], e: &Entry) -> u32 {
    key.iter().enumerate().fold(0u32, |acc, (i, &c)| {
        acc.wrapping_mul(u32::from(e.hi[i] - e.lo[i]) + 1)
            .wrapping_add(u32::from(c - e.lo[i]))
    })
}

/// The maps of `Identity-H` (and, through `usecmap`, `Identity-V`), built
/// from the ranges of gs's `Resource/CMap/Identity-H` in its three blocks:
/// `<XX00> <XXff>` to `XX * 256`, the code space `<0000> <ffff>`.
pub fn identity() -> CMap {
    let mut cmap = CMap::begin();
    let (ranges, _) = codespace(&[Item::Code(&[0, 0]), Item::Code(&[0xff, 0xff])]);
    cmap.add_codespace(ranges, false);
    for block in [0..100u16, 100..200, 200..256] {
        let mut ends = Vec::new();
        for hi in block {
            let b = hi as u8;
            ends.push(([b, 0], [b, 0xff], i64::from(hi) * 256));
        }
        let items: Vec<Item<'_>> = ends
            .iter()
            .flat_map(|(lo, hi, cid)| [Item::Code(lo), Item::Code(hi), Item::Int(*cid)])
            .collect();
        let (recs, defect) =
            records(&items, true, ValueKind::Cid, &mut || Ok(())).expect("fixed ranges");
        cmap.add_records(Target::Cid, recs, defect);
    }
    cmap.end();
    cmap.build().expect("a code space range");
    cmap
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(blocks: &[(Target, bool, &[Item<'_>])]) -> CMap {
        let mut m = CMap::begin();
        let (r, d) = codespace(&[Item::Code(&[0]), Item::Code(&[0xff])]);
        m.add_codespace(r, d);
        for (target, ranges, items) in blocks {
            let kind = ValueKind::Cid;
            let (recs, defect) = records(items, *ranges, kind, &mut || Ok(())).unwrap();
            m.add_records(*target, recs, defect);
        }
        assert!(m.end());
        m.build().unwrap();
        m
    }

    fn cids(m: &CMap, mut s: &[u8]) -> Vec<Option<u32>> {
        let mut out = Vec::new();
        while !s.is_empty() {
            let d = m.decode_next(s);
            assert!(d.consumed >= 1 && d.consumed <= s.len());
            out.push(d.cid);
            s = &s[d.consumed..];
        }
        out
    }

    #[test]
    fn identity_maps_two_bytes_to_their_value() {
        let m = identity();
        assert_eq!(m.maps.def.len(), 256);
        assert_eq!(
            cids(&m, b"\x00A\x01\x02\xff\xff\x00"),
            vec![Some(65), Some(258), Some(65535), None]
        );
    }

    #[test]
    fn a_merged_record_takes_its_first_match_and_a_later_block_wins() {
        let a = [Item::Code(b"A"), Item::Code(b"E"), Item::Int(100)];
        let b = [Item::Code(b"C"), Item::Code(b"D"), Item::Int(200)];
        let both: Vec<_> = a.iter().chain(&b).copied().collect();
        let merged = build(&[(Target::Cid, true, &both)]);
        assert_eq!(merged.maps.def.len(), 1);
        assert_eq!(cids(&merged, b"CF")[0], Some(102));
        let split = build(&[(Target::Cid, true, &a), (Target::Cid, true, &b)]);
        assert_eq!(cids(&split, b"C")[0], Some(200));
    }

    /// Whatever the maps, a decode takes at least one byte and no more than
    /// are left, and never panics: `show` (#1657) loops on it. `cids`
    /// asserts both.
    #[test]
    fn decoding_always_moves_on_and_stays_in_the_string() {
        let mut seed = 0x1655_u64;
        let mut next = move |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..300 {
            let mut m = CMap::begin();
            let (r, d) = codespace(&[Item::Code(&[0]), Item::Code(&[0xff])]);
            m.add_codespace(r, d);
            let mut codes: Vec<Vec<u8>> = Vec::new();
            let mut cids_in = Vec::new();
            for _ in 0..1 + next(12) {
                let len = 1 + next(5) as usize;
                let lo: Vec<u8> = (0..len).map(|_| next(256) as u8).collect();
                let hi: Vec<u8> = lo
                    .iter()
                    .map(|&b| b.saturating_add(next(4) as u8))
                    .collect();
                codes.push(lo);
                codes.push(hi);
                cids_in.push(next(70_000) as i64);
            }
            for target in [Target::Cid, Target::Notdef] {
                let ranges = next(2) == 0;
                let mut items = Vec::new();
                for (i, cid) in cids_in.iter().enumerate() {
                    items.push(Item::Code(&codes[2 * i]));
                    if ranges {
                        items.push(Item::Code(&codes[2 * i + 1]));
                    }
                    items.push(Item::Int(*cid));
                }
                if let Ok((recs, defect)) = records(&items, ranges, ValueKind::Cid, &mut || Ok(()))
                {
                    m.add_records(target, recs, defect);
                }
            }
            m.end();
            for _ in 0..20 {
                let s: Vec<u8> = (0..next(9)).map(|_| next(256) as u8).collect();
                cids(&m, &s);
            }
        }
    }

    #[test]
    fn a_four_byte_range_wraps_at_32_bits() {
        let mut m = CMap::begin();
        let (r, d) = codespace(&[Item::Code(&[0; 4]), Item::Code(&[0xff; 4])]);
        m.add_codespace(r, d);
        let items = [
            Item::Code(&[0; 4]),
            Item::Code(&[0xff; 4]),
            Item::Int(65535),
        ];
        let (recs, defect) = records(&items, true, ValueKind::Cid, &mut || Ok(())).unwrap();
        m.add_records(Target::Cid, recs, defect);
        m.end();
        assert_eq!(cids(&m, &[0xff; 4]), vec![Some(65534)]);
    }
}
