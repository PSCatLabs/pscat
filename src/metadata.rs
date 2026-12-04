//! Provenance metadata for the files pscat writes (#1071): which program
//! made a PNG, SVG or PDF found in the wild, and anything its maker chose to
//! add (the agent harness, the model).
//!
//! By default every file says one thing, `pscat X.Y.Z` (the crate version),
//! in the place each format keeps it:
//!
//! - **PNG**: a `tEXt` chunk, keyword `Software`, and an XMP packet (below).
//! - **SVG**: a `<!-- Generator: ... -->` comment and a `<metadata>` element,
//!   which also holds the XMP packet.
//! - **PDF**: the Info dictionary's `/Producer`.
//!
//! The XMP packet (#1708) says the same thing in the form that survives more
//! re-encoding (Apple's ImageIO keeps it through a PNG to JPEG conversion,
//! where it drops the `tEXt` chunk): `xmp:CreatorTool` is `pscat X.Y.Z` and
//! the IPTC `Iptc4xmpExt:DigitalSourceType` is [`DIGITAL_SOURCE_TYPE`]
//! (`algorithmicMedia`: made by software from a formula). `--meta
//! DigitalSourceType=URI` changes the type, `--meta Software=...` changes the
//! tool name there as it does everywhere, and `--meta
//! 'XML:com.adobe.xmp=<packet>'` replaces the whole packet. It is switched
//! off with the default entry (`--no-meta`).
//!
//! There is no timestamp, user name or host name, so the same program at the
//! same version still gives byte-identical files. [`Metadata::set`] adds an
//! entry of the host's own (`--meta KEY=VALUE` on the command line): a PNG
//! `iTXt` chunk (UTF-8), a child of the SVG `<metadata>`, an Info entry in
//! the PDF. [`Metadata::none`] (`--no-meta`) writes nothing at all. The
//! interpreter never guesses an agent or a model: a host that knows them says
//! so.

use std::fmt;

/// `pscat X.Y.Z`: this build, what the default entry says.
pub const SOFTWARE: &str = concat!("pscat ", env!("CARGO_PKG_VERSION"));

/// The IPTC `DigitalSourceType` the XMP packet claims by default: media
/// "created purely by an algorithm not based on any sampled training data".
pub const DIGITAL_SOURCE_TYPE: &str =
    "http://cv.iptc.org/newscodes/digitalsourcetype/algorithmicMedia";

/// The PNG keyword an XMP packet lives under (Adobe's XMP specification, part 3).
pub const XMP_KEY: &str = "XML:com.adobe.xmp";

/// The most characters a key may have: the PNG keyword limit.
pub const MAX_KEY_LEN: usize = 79;
/// The most bytes a value may have.
pub const MAX_VALUE_LEN: usize = 64 * 1024;
/// The most entries a [`Metadata`] may hold.
pub const MAX_ENTRIES: usize = 256;

/// Why [`Metadata::set`] refused an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MetadataError {
    /// The key is empty, over 79 characters, has a character outside
    /// printable ASCII, or starts or ends with a space (the PNG keyword
    /// rule, which is the strictest of the three formats).
    BadKey(String),
    /// The value is over 64 KiB, or holds a control character other than
    /// tab, newline or carriage return, or U+FFFE or U+FFFF (XML cannot
    /// carry them).
    BadValue(String),
    /// Already 256 entries.
    TooMany,
}

impl fmt::Display for MetadataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MetadataError::BadKey(k) => write!(
                f,
                "invalid metadata key {k:?} (1 to {MAX_KEY_LEN} printable ASCII characters, \
                 no leading or trailing space)"
            ),
            MetadataError::BadValue(k) => write!(
                f,
                "invalid metadata value for {k:?} (at most {MAX_VALUE_LEN} bytes, no control \
                 characters but tab, newline and carriage return)"
            ),
            MetadataError::TooMany => {
                write!(f, "too many metadata entries (at most {MAX_ENTRIES})")
            }
        }
    }
}

impl std::error::Error for MetadataError {}

/// What to record in a written file about where it came from.
///
/// ```
/// let mut meta = pscat::Metadata::default();
/// meta.set("Generator", "Claude Code").unwrap();
/// meta.set("Model", "claude-sonnet-5-5").unwrap();
/// assert_eq!(meta.entries().len(), 2);
/// assert!(pscat::Metadata::none().is_empty());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    /// Whether the default `pscat X.Y.Z` entry is written.
    software: bool,
    /// The host's own entries, in the order set; a key appears once.
    entries: Vec<(String, String)>,
}

impl Default for Metadata {
    /// The default entry only: `pscat X.Y.Z`.
    fn default() -> Self {
        Metadata {
            software: true,
            entries: Vec::new(),
        }
    }
}

impl Metadata {
    /// Write nothing at all, not even the default entry (`--no-meta`).
    pub fn none() -> Self {
        Metadata {
            software: false,
            entries: Vec::new(),
        }
    }

    /// Drop the default `pscat X.Y.Z` entry, keeping the host's own.
    pub fn without_software(mut self) -> Self {
        self.software = false;
        self
    }

    /// Whether the default `pscat X.Y.Z` entry is on.
    pub fn software(&self) -> bool {
        self.software
    }

    /// The host's own entries, in the order they were set.
    pub fn entries(&self) -> &[(String, String)] {
        &self.entries
    }

    /// True when nothing at all would be written.
    pub fn is_empty(&self) -> bool {
        !self.software && self.entries.is_empty()
    }

    /// Add an entry; setting a key again replaces its value in place. A key
    /// that is the one a format keeps `pscat X.Y.Z` under (`Software` in a
    /// PNG or SVG, `Producer` in a PDF) replaces that default there. Three
    /// keys also steer the XMP packet (#1708): `Software` is its tool name,
    /// `DigitalSourceType` its source-type URI, and `XML:com.adobe.xmp`
    /// replaces the generated packet.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), MetadataError> {
        let key_ok = !key.is_empty()
            && key.len() <= MAX_KEY_LEN
            && key.bytes().all(|b| (0x20..=0x7e).contains(&b))
            && !key.starts_with(' ')
            && !key.ends_with(' ')
            && !key.contains("  ");
        if !key_ok {
            return Err(MetadataError::BadKey(key.to_string()));
        }
        let value_ok = value.len() <= MAX_VALUE_LEN
            && !value.chars().any(|c| {
                (c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
                    || c == '\u{fffe}'
                    || c == '\u{ffff}'
            });
        if !value_ok {
            return Err(MetadataError::BadValue(key.to_string()));
        }
        if let Some(slot) = self.entries.iter_mut().find(|(k, _)| k == key) {
            slot.1 = value.to_string();
        } else if self.entries.len() >= MAX_ENTRIES {
            return Err(MetadataError::TooMany);
        } else {
            self.entries.push((key.to_string(), value.to_string()));
        }
        Ok(())
    }

    /// [`set`](Self::set), by value, for building one in a chain.
    pub fn with(mut self, key: &str, value: &str) -> Result<Self, MetadataError> {
        self.set(key, value)?;
        Ok(self)
    }

    /// Parse `KEY=VALUE` (the command line's `--meta`): the key ends at the
    /// first `=`, so a value may hold more of them.
    pub fn set_pair(&mut self, pair: &str) -> Result<(), MetadataError> {
        match pair.split_once('=') {
            Some((k, v)) => self.set(k, v),
            None => Err(MetadataError::BadKey(pair.to_string())),
        }
    }

    /// The entries a format writes, `default_key` first: the default
    /// `pscat X.Y.Z` under that key unless it is off or the host set the key
    /// itself, then the host's entries.
    pub(crate) fn effective<'a>(&'a self, default_key: &'a str) -> Vec<(&'a str, &'a str)> {
        let mut out = Vec::with_capacity(self.entries.len() + 1);
        let overridden = self.entries.iter().any(|(k, _)| k == default_key);
        if self.software && !overridden {
            out.push((default_key, SOFTWARE));
        }
        out.extend(self.entries.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        out
    }

    /// The XMP `x:xmpmeta` element for the default entry, or `None` when the
    /// default is off or the host brought a packet of its own (its
    /// [`XMP_KEY`] entry). The tool name follows a host `Software` key and
    /// the type a host `DigitalSourceType` key. No timestamp and no
    /// identifier, so the same program gives the same bytes.
    fn xmp_element(&self) -> Option<String> {
        if !self.software || self.entries.iter().any(|(k, _)| k == XMP_KEY) {
            return None;
        }
        let value_of = |key: &str, default: &'static str| {
            self.entries
                .iter()
                .find(|(k, _)| k == key)
                .map_or(default, |(_, v)| v.as_str())
        };
        let mut out = String::with_capacity(640);
        out.push_str(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
             <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
             <rdf:Description rdf:about=\"\" \
             xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" \
             xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\">\
             <xmp:CreatorTool>",
        );
        xml_escape(&mut out, value_of("Software", SOFTWARE), false);
        out.push_str("</xmp:CreatorTool><Iptc4xmpExt:DigitalSourceType>");
        xml_escape(
            &mut out,
            value_of("DigitalSourceType", DIGITAL_SOURCE_TYPE),
            false,
        );
        out.push_str("</Iptc4xmpExt:DigitalSourceType></rdf:Description></rdf:RDF></x:xmpmeta>");
        Some(out)
    }

    /// The PNG chunks (`tEXt` for the default entry, the XMP packet, then
    /// `iTXt` for the host's) to put before the first `IDAT`.
    pub(crate) fn png_chunks(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let overridden = self.entries.iter().any(|(k, _)| k == "Software");
        if self.software && !overridden {
            let mut data = Vec::from(&b"Software\0"[..]);
            data.extend_from_slice(SOFTWARE.as_bytes());
            png_chunk(&mut out, b"tEXt", &data);
        }
        if let Some(element) = self.xmp_element() {
            // The packet in the shape Adobe's tools write: the wrapper
            // processing instructions around the element, the byte order
            // mark (U+FEFF) in `begin`, no padding.
            let packet = format!(
                "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
                 {element}\n<?xpacket end=\"w\"?>"
            );
            png_itxt(&mut out, XMP_KEY, &packet);
        }
        for (key, value) in &self.entries {
            png_itxt(&mut out, key, value);
        }
        out
    }

    /// The SVG fragment that goes just inside `<svg ...>`: the generator
    /// comment and the `<metadata>` element. Empty for [`Metadata::none`].
    pub(crate) fn svg_fragment(&self) -> String {
        let mut out = String::new();
        if self.software {
            // SOFTWARE is the crate version: no `--`, nothing to escape.
            out.push_str("<!-- Generator: ");
            out.push_str(SOFTWARE);
            out.push_str(" -->");
        }
        let xmp = self.xmp_element();
        let entries = self.effective("Software");
        if xmp.is_some() || !entries.is_empty() {
            out.push_str("<metadata>");
            if let Some(element) = xmp {
                out.push_str(&element);
            }
            if !entries.is_empty() {
                out.push_str("<pscat:meta xmlns:pscat=\"urn:pscat:metadata\">");
                for (key, value) in entries {
                    out.push_str("<pscat:entry key=\"");
                    xml_escape(&mut out, key, true);
                    out.push_str("\">");
                    xml_escape(&mut out, value, false);
                    out.push_str("</pscat:entry>");
                }
                out.push_str("</pscat:meta>");
            }
            out.push_str("</metadata>");
        }
        out
    }
}

/// Append one PNG chunk: length, type, data, CRC.
fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = flate2::Crc::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
}

/// Append an uncompressed UTF-8 `iTXt` chunk.
fn png_itxt(out: &mut Vec<u8>, key: &str, value: &str) {
    // keyword, NUL, compression flag 0 (text is not compressed), method 0,
    // language tag (empty) + NUL, translated keyword (empty) + NUL, then
    // the UTF-8 text.
    let mut data = Vec::with_capacity(key.len() + 5 + value.len());
    data.extend_from_slice(key.as_bytes());
    data.extend_from_slice(&[0, 0, 0, 0, 0]);
    data.extend_from_slice(value.as_bytes());
    png_chunk(out, b"iTXt", &data);
}

/// Escape `s` for XML text, or for a double-quoted attribute value when
/// `attr`. A carriage return and a tab or newline in an attribute are
/// written as character references, because a parser would otherwise
/// normalise them away.
fn xml_escape(out: &mut String, s: &str, attr: bool) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            '\n' if attr => out.push_str("&#10;"),
            '\t' if attr => out.push_str("&#9;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_the_crate_version() {
        let m = Metadata::default();
        assert!(SOFTWARE.starts_with("pscat "));
        assert_eq!(m.effective("Producer"), [("Producer", SOFTWARE)]);
        assert!(Metadata::none().effective("Producer").is_empty());
        assert!(Metadata::none().png_chunks().is_empty());
        assert!(Metadata::none().svg_fragment().is_empty());
    }

    #[test]
    fn a_host_key_replaces_the_default_in_its_format() {
        let m = Metadata::default().with("Producer", "mine").unwrap();
        assert_eq!(m.effective("Producer"), [("Producer", "mine")]);
        // A PNG still gets its default: the key is not `Software`.
        assert!(m.png_chunks().windows(8).any(|w| w == b"Software"));
        let m = Metadata::default().with("Software", "mine").unwrap();
        assert!(!m.png_chunks().windows(4).any(|w| w == b"tEXt"));
    }

    #[test]
    fn set_validates_and_replaces() {
        let mut m = Metadata::none();
        assert!(m.set("", "x").is_err());
        assert!(m.set(" a", "x").is_err());
        assert!(m.set("a ", "x").is_err());
        assert!(m.set("a  b", "x").is_err());
        assert!(m.set("caf\u{e9}", "x").is_err());
        assert!(m.set(&"k".repeat(80), "x").is_err());
        assert!(m.set("k", "a\0b").is_err());
        assert!(m.set("k", "a\u{1b}b").is_err());
        assert!(m.set("k", "a\u{fffe}b").is_err());
        assert!(m.set("k", "a\u{ffff}b").is_err());
        assert!(m.set("ws", "tab\there\r\nok").is_ok());
        assert!(m.set("k", &"v".repeat(MAX_VALUE_LEN + 1)).is_err());
        m.set("Creation Time", "2026-12-02").unwrap();
        m.set("k", "1").unwrap();
        m.set("k", "2").unwrap();
        assert_eq!(m.entries().len(), 3);
        assert_eq!(m.entries()[2], ("k".to_string(), "2".to_string()));
        m.set_pair("Note=a=b").unwrap();
        assert_eq!(m.entries()[3].1, "a=b");
        assert!(m.set_pair("no equals").is_err());
        for i in 0..MAX_ENTRIES {
            let _ = m.set(&format!("k{i}"), "v");
        }
        assert_eq!(m.set("one more", "v"), Err(MetadataError::TooMany));
    }

    #[test]
    fn png_chunks_are_well_formed() {
        let m = Metadata::default()
            .with("Model", "caf\u{e9} \u{1f408}")
            .unwrap();
        let bytes = m.png_chunks();
        let mut at = 0;
        let mut kinds = Vec::new();
        while at < bytes.len() {
            let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            let kind = &bytes[at + 4..at + 8];
            let data = &bytes[at + 8..at + 8 + len];
            let mut crc = flate2::Crc::new();
            crc.update(kind);
            crc.update(data);
            let want = u32::from_be_bytes(bytes[at + 8 + len..at + 12 + len].try_into().unwrap());
            assert_eq!(crc.sum(), want);
            kinds.push((kind.to_vec(), data.to_vec()));
            at += 12 + len;
        }
        assert_eq!(kinds[0].0, b"tEXt");
        assert_eq!(
            kinds[0].1,
            [&b"Software\0"[..], SOFTWARE.as_bytes()].concat()
        );
        // The XMP packet comes next, then the host's entry.
        assert_eq!(kinds[1].0, b"iTXt");
        assert!(kinds[1].1.starts_with(b"XML:com.adobe.xmp\0\0\0\0\0"));
        assert_eq!(kinds[2].0, b"iTXt");
        assert_eq!(
            kinds[2].1,
            [&b"Model\0\0\0\0\0"[..], "caf\u{e9} \u{1f408}".as_bytes()].concat()
        );
        assert_eq!(kinds.len(), 3);
    }

    #[test]
    fn the_xmp_packet_names_the_tool_and_the_source_type() {
        let packet = |m: &Metadata| {
            let chunks = m.png_chunks();
            let text = String::from_utf8_lossy(&chunks).into_owned();
            text.split("<?xpacket begin").nth(1).map(str::to_string)
        };
        let dflt = packet(&Metadata::default()).expect("packet");
        assert!(dflt.contains(&format!("<xmp:CreatorTool>{SOFTWARE}</xmp:CreatorTool>")));
        assert!(dflt.contains(&format!(
            "<Iptc4xmpExt:DigitalSourceType>{DIGITAL_SOURCE_TYPE}</Iptc4xmpExt:DigitalSourceType>"
        )));
        assert!(dflt.contains("<?xpacket end=\"w\"?>"));
        // Nothing that varies from run to run.
        assert_eq!(packet(&Metadata::default()), Some(dflt));
        // Off with the default entry; replaced by a host packet.
        assert!(packet(&Metadata::none()).is_none());
        assert!(packet(&Metadata::default().without_software()).is_none());
        let m = Metadata::default().with(XMP_KEY, "<mine/>").unwrap();
        assert!(!String::from_utf8_lossy(&m.png_chunks()).contains("CreatorTool"));
        assert!(!m.svg_fragment().contains("CreatorTool"));
        // The type and the tool name follow the host's keys, escaped.
        let m = Metadata::default()
            .with("DigitalSourceType", "http://x/?a=1&b=<2>")
            .unwrap()
            .with("Software", "tool & co")
            .unwrap();
        let p = packet(&m).unwrap();
        assert!(p.contains(">http://x/?a=1&amp;b=&lt;2&gt;<"), "{p}");
        assert!(p.contains("<xmp:CreatorTool>tool &amp; co<"), "{p}");
    }

    #[test]
    fn svg_fragment_escapes() {
        let m = Metadata::default()
            .with("a&b\"<c>", "x <y> & \"z\"\r\nw")
            .unwrap();
        let s = m.svg_fragment();
        assert!(s.starts_with(&format!("<!-- Generator: {SOFTWARE} -->")));
        assert!(s.contains("key=\"a&amp;b&quot;&lt;c&gt;\""));
        assert!(s.contains(">x &lt;y&gt; &amp; \"z\"&#13;\nw<"));
        assert!(!s.contains("<y>"));
        // The XMP element comes first inside <metadata>.
        assert!(s.contains("<metadata><x:xmpmeta "));
        assert!(s.contains("</x:xmpmeta><pscat:meta "));
    }
}
