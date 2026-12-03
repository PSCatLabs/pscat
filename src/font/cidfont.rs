//! CIDFont resources over the catalog's CJK faces (#1656, part 2 of
//! `composefont`, #1272). `docs/dev/FONTS.md`, "CIDFont resources", has the
//! design; `notes/1656-cidfont-resources.md` the Ghostscript measurements.
//!
//! Ghostscript 10.07.1 exposes its CJK substitute as the CIDFont
//! `CIDFallBack`: a CIDFontType 2 (TrueType) font over DroidSansFallback, with
//! the `Adobe-Identity-0` character collection and an identity `CIDMap`, so a
//! CID is the face's glyph index. pscat does the same over the catalog's Noto
//! Sans KR and JP faces, and names each face as a CIDFont of its own too. A
//! CIDFont dict is built from the face on the first `findresource`, never by
//! `resourcestatus` or `resourceforall` (a face is about 10 MB).

use ttf_parser::Face;

use super::{CatalogFile, FACE_KEY, catalog_file, face_entry_fid, face_for};
use crate::object::{Dict, Object, Value};

/// The CIDFonts pscat provides and the catalog faces (file stems) behind
/// each, the first one installed winning. `CIDFallBack` is Ghostscript's name
/// for its CJK substitute; Noto Sans KR comes first there because it has the
/// Hangul syllables and the kana as well as 8,000-odd ideographs, where Noto
/// Sans JP has no Hangul.
const CATALOG_CIDFONTS: &[(&str, &[&str])] = &[
    ("CIDFallBack", &["NotoSansKR-Regular", "NotoSansJP-Regular"]),
    ("NotoSansJP-Regular", &["NotoSansJP-Regular"]),
    ("NotoSansKR-Regular", &["NotoSansKR-Regular"]),
];

/// `CIDCount` of an `Identity` CIDFont: every two-byte CID, as Ghostscript
/// gives `CIDFallBack` whatever its face's glyph count.
const IDENTITY_CID_COUNT: i64 = 65536;

/// Whether `font` is a CIDFont: `/FontType` 9 (CIDFontType 0), 10
/// (CIDFontType 1) or 11 (CIDFontType 2), the types Ghostscript's
/// `.buildcidfont` gives them.
pub fn is_cid_font(font: &Dict) -> bool {
    matches!(
        font.get("FontType").map(|o| o.value),
        Some(Value::Integer(9..=11))
    )
}

/// The catalog face behind the CIDFont `name`, if `name` is one of pscat's
/// and a face for it is installed: its file stem and where it stands. Reads
/// no font file.
pub(crate) fn backing(name: &str) -> Option<(&'static str, CatalogFile)> {
    let (_, stems) = CATALOG_CIDFONTS.iter().find(|(n, _)| *n == name)?;
    stems.iter().find_map(|&stem| match catalog_file(stem) {
        CatalogFile::Missing => None,
        found => Some((stem, found)),
    })
}

/// The names of the CIDFonts a face is installed for, for `resourceforall`
/// and `resourcestatus`. Reads no font file.
pub(crate) fn available_names() -> Vec<&'static str> {
    CATALOG_CIDFONTS
        .iter()
        .filter(|(name, _)| backing(name).is_some())
        .map(|(name, _)| *name)
        .collect()
}

/// The CIDFontType 2 dict of the CIDFont `name`, over the registry face
/// `fid` whose file stem is `stem`. Keys and values as Ghostscript 10.07.1
/// gives `CIDFallBack` (`CIDFontType`, `FontType`, `CIDSystemInfo`,
/// `CIDCount`, `GDBytes`, `FontMatrix`, `FontBBox` in em, `PaintType`,
/// `Encoding`, `CharStrings`, `FontName` a string, `NumGlyphs`, `FontInfo`),
/// except `CIDMap`, which is the integer 0 (the PLRM's "add this to the
/// CID") rather than gs's 131 KB of identity strings. Ghostscript's internal
/// keys (`Path`, `File`, `sfnts`, `TT_cmap`, `Decoding`, `OrigFont`, ...) are
/// not there. `FID` and [`FACE_KEY`] name the face. `None` when `fid` is no
/// face.
pub(crate) fn build(name: &str, stem: &str, fid: i64) -> Option<Dict> {
    let face = face_for(fid).ok()?;
    let em = f64::from(face.units_per_em());
    let bbox = face.global_bounding_box();
    let mut d = Dict::new();
    d.put("CIDFontName".into(), Object::name(name));
    d.put("CIDFontType".into(), Object::int(2));
    d.put("FontType".into(), Object::int(11));
    d.put("CIDSystemInfo".into(), identity_system_info());
    d.put("CIDCount".into(), Object::int(IDENTITY_CID_COUNT));
    d.put("GDBytes".into(), Object::int(2));
    d.put("CIDMap".into(), Object::int(0));
    d.put("FontMatrix".into(), reals(&[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
    d.put(
        "FontBBox".into(),
        reals(&[
            f64::from(bbox.x_min) / em,
            f64::from(bbox.y_min) / em,
            f64::from(bbox.x_max) / em,
            f64::from(bbox.y_max) / em,
        ]),
    );
    // The name and metric reads walk tables nothing else has read for these
    // stems (`prepare_face` takes their name from the file stem): a panic in
    // the parser is a font without `FontInfo`, not a dead interpreter.
    let info = crate::guard::catch(|| font_info(face, em)).unwrap_or_else(|| dict(Dict::new()));
    d.put("FontInfo".into(), info);
    d.put("PaintType".into(), Object::int(0));
    d.put("Encoding".into(), Object::array(Vec::new()));
    let mut charstrings = Dict::new();
    charstrings.put(".notdef".into(), Object::int(0));
    d.put("CharStrings".into(), dict(charstrings));
    d.put("FontName".into(), Object::string(stem.as_bytes().to_vec()));
    d.put(
        "NumGlyphs".into(),
        Object::int(i64::from(face.number_of_glyphs())),
    );
    d.put(FACE_KEY.into(), Object::int(fid));
    d.put("FID".into(), Object::int(fid));
    Some(d)
}

fn dict(d: Dict) -> Object {
    Object::lit(Value::Dict(std::rc::Rc::new(std::cell::RefCell::new(d))))
}

fn reals(values: &[f64]) -> Object {
    Object::array(values.iter().map(|&v| Object::real(v)).collect())
}

/// `<< /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>`.
fn identity_system_info() -> Object {
    let mut d = Dict::new();
    d.put("Registry".into(), Object::string(b"Adobe".to_vec()));
    d.put("Ordering".into(), Object::string(b"Identity".to_vec()));
    d.put("Supplement".into(), Object::int(0));
    dict(d)
}

/// `FontInfo` from the face's `post` and `name` tables, lengths in em as
/// Ghostscript gives them. `FullName` is left out: the Noto faces are
/// variable fonts whose name table says `Thin`, the default instance, while
/// the catalog draws them at Regular (`docs/dev/FONTS.md`).
fn font_info(face: &Face, em: f64) -> Object {
    let mut d = Dict::new();
    let name = |id: u16| {
        face.names()
            .into_iter()
            .filter(|n| n.name_id == id)
            .find_map(|n| n.to_string())
            .filter(|s| !s.is_empty())
    };
    if let Some(family) =
        name(ttf_parser::name_id::TYPOGRAPHIC_FAMILY).or_else(|| name(ttf_parser::name_id::FAMILY))
    {
        d.put("FamilyName".into(), Object::string(family.into_bytes()));
    }
    if let Some(notice) = name(ttf_parser::name_id::COPYRIGHT_NOTICE) {
        d.put("Notice".into(), Object::string(notice.into_bytes()));
    }
    if let Some(version) = name(ttf_parser::name_id::VERSION) {
        d.put("Version".into(), Object::string(version.into_bytes()));
    }
    d.put(
        "ItalicAngle".into(),
        Object::real(f64::from(face.italic_angle())),
    );
    d.put("isFixedPitch".into(), Object::bool(face.is_monospaced()));
    if let Some(u) = face.underline_metrics() {
        d.put(
            "UnderlinePosition".into(),
            Object::real(f64::from(u.position) / em),
        );
        d.put(
            "UnderlineThickness".into(),
            Object::real(f64::from(u.thickness) / em),
        );
    }
    dict(d)
}

/// The registry face and the glyph index the CID `cid` of the CIDFont
/// `font` draws with: the seam a Type 0 font's `show` (#1657) and a CID
/// `glyphshow` go through. A CIDFontType 2 dict whose face is a registry
/// face (`FID` or [`FACE_KEY`]), with an integer `CIDMap` (the glyph index is
/// the CID plus it). `None` for a CID at or past `CIDCount`, a glyph index
/// the face does not have, or any other dict; the caller draws CID 0 then,
/// as Ghostscript draws `.notdef`.
pub fn glyph_for_cid(font: &Dict, cid: u32) -> Option<(i64, u16)> {
    let int = |key: &str| match font.get(key).map(|o| o.value) {
        Some(Value::Integer(n)) => Some(n),
        _ => None,
    };
    if int("CIDFontType")? != 2 || i64::from(cid) >= int("CIDCount")? {
        return None;
    }
    let fid = face_entry_fid(font).or_else(|| int("FID").filter(|&f| face_for(f).is_ok()))?;
    let gid = i64::from(cid).checked_add(int("CIDMap")?)?;
    let face = face_for(fid).ok()?;
    if gid < 0 || gid >= i64::from(face.number_of_glyphs()) {
        return None;
    }
    Some((fid, u16::try_from(gid).ok()?))
}
