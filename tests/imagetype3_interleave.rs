//! `ImageType 3` with `InterleaveType` 1 and 2 (#765): the mask's samples travel in the DataDict's
//! own data source. The layout, the polarity and the `rangecheck`s were read off Ghostscript
//! 10.07.1 (see `notes/765-imagetype3-interleave-imagetype4-colour-key.md`):
//!
//! - Type 1: each cell is its mask sample, THEN its components, all `BitsPerComponent` wide, rows
//!   padded to a byte. A mask sample that is not 0 is a 1.
//! - Type 2: each mask row (1 bit a sample, padded to a byte) comes BEFORE its image rows. The
//!   mask's own Width is free; its Height divides the data's or is divided by it, and the mask
//!   lies over the image's footprint (its ImageMatrix is not read).
//!
//! The strongest check here builds a random picture, writes it as `InterleaveType` 1, 2 and 3, and
//! requires the PNG, the SVG and the PDF to agree: the same masked image, however it was carried.

use pscat::{Interp, Limits, PsError};

mod common;

const BG: (u8, u8, u8) = (255, 255, 255);

fn page() -> Interp {
    Interp::with_page(100, 100).expect("test page")
}

fn run(src: &str) -> Interp {
    let mut it = page();
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}\n{src}", it.error_report(&e)));
    it
}

fn pixel(it: &Interp, x: u32, y: u32) -> (u8, u8, u8) {
    let p = it.gfx().pixmap.pixel(x, y).expect("pixel in bounds");
    (p.red(), p.green(), p.blue())
}

/// Run `src` and return the canvas plus the SVG and PDF it recorded.
fn render(src: &str) -> (Vec<u8>, String, Vec<u8>) {
    let mut it = page();
    it.gfx_mut().enable_svg();
    it.gfx_mut().enable_pdf();
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}\n{src}", it.error_report(&e)));
    let svg = it.gfx().svg_pages().expect("svg")[0].clone();
    let pdf = it.gfx().pdf_document().expect("pdf");
    (it.gfx().pixmap.data().to_vec(), svg, pdf)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `values` of `bits` bits, most significant first, the last byte padded with zeros.
fn pack(values: &[u32], bits: usize) -> Vec<u8> {
    let mut out = vec![0u8; (values.len() * bits).div_ceil(8)];
    for (i, v) in values.iter().enumerate() {
        for b in 0..bits {
            if (v >> (bits - 1 - b)) & 1 != 0 {
                let at = i * bits + b;
                out[at / 8] |= 0x80 >> (at % 8);
            }
        }
    }
    out
}

/// A small deterministic generator, so the pictures are the same on every machine.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, below: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as u32) % below
    }
}

/// One picture: `w x h` cells of `ncomp` components of `bits` bits, and a mask of `mw x mh`
/// samples, each 0 or 1.
struct Picture {
    bits: usize,
    ncomp: usize,
    w: usize,
    h: usize,
    mw: usize,
    mh: usize,
    cells: Vec<u32>,
    mask: Vec<u32>,
}

impl Picture {
    fn new(
        seed: u64,
        bits: usize,
        ncomp: usize,
        (w, h): (usize, usize),
        (mw, mh): (usize, usize),
    ) -> Self {
        let mut rng = Lcg(seed);
        let top = 1u32 << bits;
        let cells = (0..w * h * ncomp).map(|_| rng.next(top)).collect();
        let mask = (0..mw * mh).map(|_| rng.next(2)).collect();
        Picture {
            bits,
            ncomp,
            w,
            h,
            mw,
            mh,
            cells,
            mask,
        }
    }

    fn space(&self) -> &'static str {
        if self.ncomp == 1 {
            "/DeviceGray"
        } else {
            "/DeviceRGB"
        }
    }

    fn decode(&self) -> String {
        format!("[{}]", "0 1 ".repeat(self.ncomp).trim_end())
    }

    fn image_row(&self, y: usize) -> Vec<u8> {
        let n = self.ncomp;
        pack(&self.cells[y * self.w * n..(y + 1) * self.w * n], self.bits)
    }

    fn mask_row(&self, y: usize) -> Vec<u8> {
        pack(&self.mask[y * self.mw..(y + 1) * self.mw], 1)
    }

    /// `InterleaveType 1`'s data (the mask is as big as the image; a mask sample is the bit,
    /// widened to the sample size, and `wide` makes a nonzero sample that is not 1).
    fn type1_data(&self, wide: bool) -> Vec<u8> {
        let n = self.ncomp;
        let mut out = Vec::new();
        for y in 0..self.h {
            let mut row = Vec::new();
            for x in 0..self.w {
                let m = self.mask[y * self.mw + x];
                let m = if m != 0 && wide {
                    (1u32 << self.bits) - 1
                } else {
                    m
                };
                row.push(m);
                row.extend(&self.cells[(y * self.w + x) * n..(y * self.w + x + 1) * n]);
            }
            out.extend(pack(&row, self.bits));
        }
        out
    }

    /// `InterleaveType 2`'s data: blocks of mask rows then image rows.
    fn type2_data(&self) -> Vec<u8> {
        let g = self.h.min(self.mh);
        let (mpg, dpg) = (self.mh / g, self.h / g);
        let mut out = Vec::new();
        for b in 0..g {
            for r in 0..mpg {
                out.extend(self.mask_row(b * mpg + r));
            }
            for r in 0..dpg {
                out.extend(self.image_row(b * dpg + r));
            }
        }
        out
    }

    fn type3_data(&self) -> Vec<u8> {
        (0..self.h).flat_map(|y| self.image_row(y)).collect()
    }

    fn type3_mask(&self) -> Vec<u8> {
        (0..self.mh).flat_map(|y| self.mask_row(y)).collect()
    }

    fn data_dict(&self, source: &str) -> String {
        format!(
            "<< /ImageType 1 /Width {w} /Height {h} /BitsPerComponent {bits} /Decode {dec} \
             /ImageMatrix [{w} 0 0 -{h} 0 {h}] /DataSource {source} >>",
            w = self.w,
            h = self.h,
            bits = self.bits,
            dec = self.decode()
        )
    }

    fn mask_dict(&self, bits: usize, source: &str) -> String {
        format!(
            "<< /ImageType 1 /Width {mw} /Height {mh} /BitsPerComponent {bits} /Decode [1 0] \
             /ImageMatrix [{mw} 0 0 -{mh} 0 {mh}] {source} >>",
            mw = self.mw,
            mh = self.mh
        )
    }

    fn program(&self, body: &str) -> String {
        format!(
            "0.9 0.9 0.6 setrgbcolor 0 0 100 100 rectfill 10 10 translate 80 80 scale {} setcolorspace {body} image",
            self.space()
        )
    }

    fn as_type1(&self) -> String {
        self.program(&format!(
            "<< /ImageType 3 /InterleaveType 1 /DataDict {} /MaskDict {} >>",
            self.data_dict(&format!("<{}>", hex(&self.type1_data(false)))),
            self.mask_dict(self.bits, "")
        ))
    }

    fn as_type2(&self) -> String {
        self.program(&format!(
            "<< /ImageType 3 /InterleaveType 2 /DataDict {} /MaskDict {} >>",
            self.data_dict(&format!("<{}>", hex(&self.type2_data()))),
            self.mask_dict(1, "")
        ))
    }

    fn as_type3(&self) -> String {
        self.program(&format!(
            "<< /ImageType 3 /InterleaveType 3 /DataDict {} /MaskDict {} >>",
            self.data_dict(&format!("<{}>", hex(&self.type3_data()))),
            self.mask_dict(1, &format!("/DataSource <{}>", hex(&self.type3_mask())))
        ))
    }
}

/// The same picture carried three ways is one picture, in the PNG, the SVG and the PDF.
fn same(a: &str, b: &str, what: &str) {
    let (pa, sa, da) = render(a);
    let (pb, sb, db) = render(b);
    assert!(pa == pb, "{what}: PNG rasters differ");
    assert_eq!(sa, sb, "{what}: SVG differs");
    assert!(da == db, "{what}: PDF differs");
    assert!(
        pa.chunks(4).any(|p| p[..3] != [255, 255, 255]),
        "{what}: the picture is blank"
    );
}

#[test]
fn type_1_is_the_same_picture_as_type_3_at_every_depth() {
    for bits in [1usize, 2, 4, 8, 12] {
        for ncomp in [1usize, 3] {
            for (w, h) in [(1, 1), (5, 3), (8, 8), (13, 7)] {
                let pic = Picture::new(
                    (bits * 100 + ncomp * 10 + w) as u64,
                    bits,
                    ncomp,
                    (w, h),
                    (w, h),
                );
                same(
                    &pic.as_type1(),
                    &pic.as_type3(),
                    &format!("type 1, {bits} bits, {ncomp} comps, {w}x{h}"),
                );
            }
        }
    }
}

#[test]
fn a_type_1_mask_sample_is_1_when_it_is_not_0() {
    // gs: any nonzero sample of a wide mask is a 1 (2, 4, 8 and 12 bits).
    for bits in [2usize, 4, 8, 12] {
        let pic = Picture::new(bits as u64, bits, 3, (6, 5), (6, 5));
        let wide = pic.program(&format!(
            "<< /ImageType 3 /InterleaveType 1 /DataDict {} /MaskDict {} >>",
            pic.data_dict(&format!("<{}>", hex(&pic.type1_data(true)))),
            pic.mask_dict(bits, "")
        ));
        same(&wide, &pic.as_type3(), &format!("{bits}-bit mask samples"));
    }
}

#[test]
fn type_2_is_the_same_picture_as_type_3_with_any_mask_size() {
    // Equal heights, the mask wider or narrower than the image, taller (a multiple) and shorter
    // (a divisor). The mask lies over the image's footprint, so type 3 with a mask matrix of its
    // own size is the same picture.
    let shapes = [
        ((4, 4), (4, 4)),
        ((3, 2), (9, 2)),
        ((9, 3), (3, 3)),
        ((4, 2), (16, 4)),
        ((4, 4), (8, 2)),
        ((5, 6), (7, 3)),
        ((3, 1), (24, 5)),
        ((2, 8), (17, 1)),
    ];
    for bits in [1usize, 4, 8, 12] {
        for ncomp in [1usize, 3] {
            for (i, ((w, h), (mw, mh))) in shapes.into_iter().enumerate() {
                if mh % h != 0 && h % mh != 0 {
                    continue;
                }
                let pic =
                    Picture::new((bits * 7 + ncomp + i) as u64, bits, ncomp, (w, h), (mw, mh));
                same(
                    &pic.as_type2(),
                    &pic.as_type3(),
                    &format!("type 2, {bits} bits, {ncomp} comps, {w}x{h} under {mw}x{mh}"),
                );
            }
        }
    }
}

#[test]
fn type_2_ignores_the_masks_own_image_matrix() {
    let pic = Picture::new(3, 8, 3, (4, 4), (8, 4));
    let plain = pic.as_type2();
    for matrix in [
        "[8 0 0 4 0 0]",
        "[-8 0 0 -4 8 4]",
        "[16 0 0 -8 3 1]",
        "[0 4 8 0 0 0]",
    ] {
        let moved = plain.replace(
            "/ImageMatrix [8 0 0 -4 0 4]",
            &format!("/ImageMatrix {matrix}"),
        );
        assert_ne!(moved, plain, "the mask matrix was found");
        same(&moved, &plain, matrix);
    }
}

#[test]
fn the_layout_is_the_mask_first_and_polarity_follows_decode() {
    // 2x1 gray, 8 bits. Cell 0: mask 01 gray 20; cell 1: mask 00 gray 80 (type 1: mask first).
    let t1 = |decode: &str, data: &str| {
        run(&format!(
            "10 40 translate 80 20 scale /DeviceGray setcolorspace
             << /ImageType 3 /InterleaveType 1
                /DataDict << /ImageType 1 /Width 2 /Height 1 /BitsPerComponent 8 /Decode [0 1]
                   /ImageMatrix [2 0 0 -1 0 1] /DataSource {data} >>
                /MaskDict << /ImageType 1 /Width 2 /Height 1 /BitsPerComponent 8 {decode}
                   /ImageMatrix [2 0 0 -1 0 1] >> >> image"
        ))
    };
    let ones = t1("/Decode [1 0]", "<01 20 00 80>");
    assert_eq!(
        pixel(&ones, 25, 50),
        (32, 32, 32),
        "mask 1 paints, mask first: gray 0x20"
    );
    assert_eq!(pixel(&ones, 75, 50), BG);
    let zeros = t1("/Decode [0 1]", "<01 20 00 80>");
    assert_eq!(pixel(&zeros, 25, 50), BG);
    assert_eq!(
        pixel(&zeros, 75, 50),
        (128, 128, 128),
        "mask 0 paints: gray 0x80"
    );
    // No Decode at all paints the 1s, as for InterleaveType 3.
    let none = t1("", "<ff 20 00 80>");
    assert_eq!(pixel(&none, 25, 50), (32, 32, 32));
    assert_eq!(pixel(&none, 75, 50), BG);
    // Any nonzero 8-bit sample is a 1.
    for m in [0x01, 0x10, 0x7f, 0x80, 0xfe, 0xff] {
        let it = t1("/Decode [1 0]", &format!("<{m:02x} 20 00 80>"));
        assert_eq!(pixel(&it, 25, 50), (32, 32, 32), "mask sample {m:#x}");
    }

    // Type 2, 2x2 gray 8 bits: mask row first, then the image row.
    let it = run("10 40 translate 80 20 scale /DeviceGray setcolorspace
         << /ImageType 3 /InterleaveType 2
            /DataDict << /ImageType 1 /Width 2 /Height 2 /BitsPerComponent 8 /Decode [0 1]
               /ImageMatrix [2 0 0 -2 0 2] /DataSource <80 30 40  40 50 60> >>
            /MaskDict << /ImageType 1 /Width 2 /Height 2 /BitsPerComponent 1 /Decode [1 0]
               /ImageMatrix [2 0 0 -2 0 2] >> >> image");
    // Row 0 (y 40..50): mask 10, image 30 40. Row 1 (y 50..60): mask 01, image 50 60.
    assert_eq!(pixel(&it, 25, 45), (0x30, 0x30, 0x30));
    assert_eq!(pixel(&it, 75, 45), BG);
    assert_eq!(pixel(&it, 25, 55), BG);
    assert_eq!(pixel(&it, 75, 55), (0x60, 0x60, 0x60));
}

#[test]
fn type_2_blocks_when_the_heights_differ() {
    // Data 2 rows, mask 4 rows: each image row is preceded by two mask rows. The mask rows of a
    // block (80 80) and (40 40) both cover their image row's half.
    let tall = |data: &str| {
        run(&format!(
            "10 40 translate 80 20 scale /DeviceGray setcolorspace
             << /ImageType 3 /InterleaveType 2
                /DataDict << /ImageType 1 /Width 2 /Height 2 /BitsPerComponent 8 /Decode [0 1]
                   /ImageMatrix [2 0 0 -2 0 2] /DataSource <{data}> >>
                /MaskDict << /ImageType 1 /Width 2 /Height 4 /BitsPerComponent 1 /Decode [1 0]
                   /ImageMatrix [2 0 0 -4 0 4] >> >> image"
        ))
    };
    let it = tall("80 80 30 40  40 40 50 60");
    assert_eq!(pixel(&it, 25, 45), (0x30, 0x30, 0x30));
    assert_eq!(pixel(&it, 75, 45), BG);
    assert_eq!(pixel(&it, 25, 55), BG);
    assert_eq!(pixel(&it, 75, 55), (0x60, 0x60, 0x60));
    // Data 4 rows, mask 2 rows: one mask row then two image rows, in each block. The mask rows
    // c0 (both cells) are consumed before 4 image bytes' worth: rows 11 22 / 33 44, then 55 66 / 77 88.
    let it = run("10 40 translate 80 20 scale /DeviceGray setcolorspace
         << /ImageType 3 /InterleaveType 2
            /DataDict << /ImageType 1 /Width 2 /Height 4 /BitsPerComponent 8 /Decode [0 1]
               /ImageMatrix [2 0 0 -4 0 4] /DataSource <c0 1122 3344 c0 5566 7788> >>
            /MaskDict << /ImageType 1 /Width 2 /Height 2 /BitsPerComponent 1 /Decode [1 0]
               /ImageMatrix [2 0 0 -2 0 2] >> >> image");
    for (row, want) in [[0x11u8, 0x22], [0x33, 0x44], [0x55, 0x66], [0x77, 0x88]]
        .into_iter()
        .enumerate()
    {
        let y = 40 + 5 * row as u32 + 2;
        assert_eq!(pixel(&it, 25, y), (want[0], want[0], want[0]), "row {row}");
        assert_eq!(pixel(&it, 75, y), (want[1], want[1], want[1]), "row {row}");
    }
}

#[test]
fn every_source_kind_gives_the_same_picture() {
    let pic = Picture::new(21, 8, 3, (6, 5), (6, 5));
    let data = pic.type1_data(false);
    let hexed = hex(&data);
    let program = |src: &str| {
        pic.program(&format!(
            "<< /ImageType 3 /InterleaveType 1 /DataDict {} /MaskDict {} >>",
            pic.data_dict(src),
            pic.mask_dict(8, "")
        ))
    };
    let baseline = render(&program(&format!("<{hexed}>")));
    let agrees = |src: String, what: &str| {
        let r = render(&src);
        assert!(r.0 == baseline.0, "{what}: PNG differs");
        assert!(r.1 == baseline.1, "{what}: SVG differs");
        assert!(r.2 == baseline.2, "{what}: PDF differs");
    };
    // A procedure that hands the data over a few bytes at a time, then ().
    let pieces: Vec<String> = data.chunks(7).map(|c| format!("<{}>", hex(c))).collect();
    agrees(
        format!(
            "/pieces [ {} ] def /next 0 def {}",
            pieces.join(" "),
            program(
                "{ next pieces length lt { pieces next get /next next 1 add store } { () } ifelse }"
            )
        ),
        "procedure",
    );
    // Data after the operator, through ASCIIHexDecode on currentfile.
    agrees(
        format!(
            "{}\n{hexed}>\n",
            program("currentfile /ASCIIHexDecode filter")
        ),
        "currentfile filter",
    );
    // A filter whose own source is a procedure (PLRM 3.13.1; #1697).
    let hex_pieces: Vec<String> = hexed
        .as_bytes()
        .chunks(11)
        .map(|c| format!("({})", std::str::from_utf8(c).expect("ascii")))
        .collect();
    agrees(
        format!(
            "/hp [ {} ] def /hn 0 def {}",
            hex_pieces.join(" "),
            program(
                "{ hn hp length lt { hp hn get /hn hn 1 add store } { (>) } ifelse } /ASCIIHexDecode filter"
            )
        ),
        "filter over a procedure",
    );
    // A filter on a string.
    agrees(
        program(&format!("({hexed}>) /ASCIIHexDecode filter")),
        "filter on a string",
    );
}

#[test]
fn type_2_reads_every_source_kind_too() {
    let pic = Picture::new(4, 4, 3, (5, 4), (11, 2));
    let data = pic.type2_data();
    let hexed = hex(&data);
    let program = |src: &str| {
        pic.program(&format!(
            "<< /ImageType 3 /InterleaveType 2 /DataDict {} /MaskDict {} >>",
            pic.data_dict(src),
            pic.mask_dict(1, "")
        ))
    };
    let baseline = render(&program(&format!("<{hexed}>")));
    let pieces: Vec<String> = data.chunks(3).map(|c| format!("<{}>", hex(c))).collect();
    let r = render(&format!(
        "/pieces [ {} ] def /next 0 def {}",
        pieces.join(" "),
        program(
            "{ next pieces length lt { pieces next get /next next 1 add store } { () } ifelse }"
        )
    ));
    assert!(
        r.0 == baseline.0 && r.1 == baseline.1 && r.2 == baseline.2,
        "procedure source"
    );
    let r = render(&format!(
        "{}\n{hexed}>\n",
        program("currentfile /ASCIIHexDecode filter")
    ));
    assert!(
        r.0 == baseline.0 && r.1 == baseline.1 && r.2 == baseline.2,
        "currentfile filter"
    );
}

#[test]
fn the_other_colour_spaces_read_the_same_layout() {
    // Indexed (8-bit index), then a DeviceN and a Separation: the component count is the space's.
    let spaces = [
        (
            "[/Indexed /DeviceRGB 3 <ff0000 00ff00 0000ff ffff00>]",
            "[0 255]",
            1usize,
        ),
        ("[/DeviceN [/A /B] /DeviceRGB {0 exch}]", "[0 1 0 1]", 2),
        (
            "[/Separation /Spot /DeviceRGB {dup 1 exch sub exch 0.5 mul 0.2}]",
            "[0 1]",
            1,
        ),
        (
            "[/CIEBasedABC << /RangeABC [0 1 0 1 0 1] /WhitePoint [0.95 1 1.09] >>]",
            "[0 1 0 1 0 1]",
            3,
        ),
    ];
    for (space, decode, n) in spaces {
        let mut pic = Picture::new(n as u64 * 31, 8, n, (5, 4), (5, 4));
        if n == 1 && space.contains("Indexed") {
            for c in &mut pic.cells {
                *c %= 4;
            }
        }
        let build = |ty: u8, body: String| {
            format!(
                "0.9 0.9 0.6 setrgbcolor 0 0 100 100 rectfill 10 10 translate 80 80 scale {space} setcolorspace \
                 << /ImageType 3 /InterleaveType {ty} {body} >> image"
            )
        };
        let dd = |src: String| {
            format!(
                "<< /ImageType 1 /Width 5 /Height 4 /BitsPerComponent 8 /Decode {decode} \
                 /ImageMatrix [5 0 0 -4 0 4] /DataSource <{src}> >>"
            )
        };
        let md = |bits: usize, src: &str| {
            format!(
                "<< /ImageType 1 /Width 5 /Height 4 /BitsPerComponent {bits} /Decode [1 0] \
                 /ImageMatrix [5 0 0 -4 0 4] {src} >>"
            )
        };
        let t1 = build(
            1,
            format!(
                "/DataDict {} /MaskDict {}",
                dd(hex(&pic.type1_data(false))),
                md(8, "")
            ),
        );
        let t2 = build(
            2,
            format!(
                "/DataDict {} /MaskDict {}",
                dd(hex(&pic.type2_data())),
                md(1, "")
            ),
        );
        let t3 = build(
            3,
            format!(
                "/DataDict {} /MaskDict {}",
                dd(hex(&pic.type3_data())),
                md(1, &format!("/DataSource <{}>", hex(&pic.type3_mask())))
            ),
        );
        same(&t1, &t3, &format!("type 1 over {space}"));
        same(&t2, &t3, &format!("type 2 over {space}"));
    }
}

#[test]
fn short_data_draws_the_rows_that_arrived() {
    // gs paints stale buffer contents past the end of the data (undefined), pscat reads 0: a mask
    // sample of 0 unpainted under Decode [1 0], so what is missing leaves the page alone.
    let pic = Picture::new(8, 8, 1, (4, 4), (4, 4));
    let data = pic.type1_data(false);
    let cut = |keep: usize| {
        pic.program(&format!(
            "<< /ImageType 3 /InterleaveType 1 /DataDict {} /MaskDict {} >>",
            pic.data_dict(&format!("<{}>", hex(&data[..keep]))),
            pic.mask_dict(8, "")
        ))
    };
    // Whole rows (8 bytes each): 2 rows of 4 arrive, the rest is blank.
    let part = run(&cut(16));
    let full = run(&cut(32));
    for y in 50..90 {
        for x in 10..90 {
            assert_eq!(
                pixel(&part, x, y),
                (230, 230, 153),
                "({x},{y}) lies past the data"
            );
        }
    }
    for y in 10..50 {
        for x in 10..90 {
            assert_eq!(
                pixel(&part, x, y),
                pixel(&full, x, y),
                "({x},{y}) lies in the data"
            );
        }
    }
    // A row ending mid-cell, and no data at all: no panic, and no stray pixel past the data.
    for keep in [0, 1, 5, 13, 31] {
        run(&cut(keep));
    }
    let t2 = Picture::new(9, 8, 1, (4, 4), (8, 2));
    let d2 = t2.type2_data();
    for keep in [0, 1, 2, 5, d2.len() - 1] {
        run(&t2.program(&format!(
            "<< /ImageType 3 /InterleaveType 2 /DataDict {} /MaskDict {} >>",
            t2.data_dict(&format!("<{}>", hex(&d2[..keep]))),
            t2.mask_dict(1, "")
        )));
    }
}

fn run_err(src: &str) -> PsError {
    let mut it = page();
    it.run_str(src).expect_err("the image is refused")
}

#[test]
fn what_gs_refuses_is_a_rangecheck() {
    let t = |ty: u8, data: &str, mask: &str| {
        format!(
            "/DeviceGray setcolorspace << /ImageType 3 /InterleaveType {ty} /DataDict << /ImageType 1 {data} >> \
             /MaskDict << /ImageType 1 {mask} >> >> image"
        )
    };
    let d = "/Width 2 /Height 2 /BitsPerComponent 8 /ImageMatrix [2 0 0 -2 0 2] /DataSource <00 00 00 00 00 00 00 00 00 00 00 00>";
    let ok1 = "/Width 2 /Height 2 /BitsPerComponent 8 /ImageMatrix [2 0 0 -2 0 2]";
    let ok2 = "/Width 2 /Height 2 /BitsPerComponent 1 /ImageMatrix [2 0 0 -2 0 2]";
    page().run_str(&t(1, d, ok1)).expect("the plain forms run");
    page().run_str(&t(2, d, ok2)).expect("the plain forms run");
    let rc = PsError::Rangecheck;
    // The mask has no source of its own.
    assert_eq!(run_err(&t(1, d, &format!("{ok1} /DataSource <00>"))), rc);
    assert_eq!(run_err(&t(2, d, &format!("{ok2} /DataSource <00>"))), rc);
    // Type 1: the mask has the data's depth, size and matrix.
    for bad in [
        "/Width 2 /Height 2 /BitsPerComponent 1 /ImageMatrix [2 0 0 -2 0 2]",
        "/Width 3 /Height 2 /BitsPerComponent 8 /ImageMatrix [2 0 0 -2 0 2]",
        "/Width 2 /Height 4 /BitsPerComponent 8 /ImageMatrix [2 0 0 -2 0 2]",
        "/Width 2 /Height 2 /BitsPerComponent 8 /ImageMatrix [2 0 0 2 0 0]",
    ] {
        assert_eq!(run_err(&t(1, d, bad)), rc, "{bad}");
    }
    // Type 2: a 1-bit mask, its height a multiple or a divisor of the data's.
    for bad in [
        "/Width 2 /Height 2 /BitsPerComponent 8 /ImageMatrix [2 0 0 -2 0 2]",
        "/Width 2 /Height 3 /BitsPerComponent 1 /ImageMatrix [2 0 0 -3 0 3]",
    ] {
        assert_eq!(run_err(&t(2, d, bad)), rc, "{bad}");
    }
    let tall =
        "/Width 2 /Height 3 /BitsPerComponent 8 /ImageMatrix [2 0 0 -3 0 3] /DataSource <00>";
    assert_eq!(
        run_err(&t(2, tall, ok2)),
        rc,
        "3 data rows under 2 mask rows"
    );
    // 16-bit samples and an empty picture are refused, as in gs; MultipleDataSources too.
    let sixteen =
        "/Width 2 /Height 2 /BitsPerComponent 16 /ImageMatrix [2 0 0 -2 0 2] /DataSource <00>";
    assert_eq!(run_err(&t(1, sixteen, &ok1.replace('8', "16"))), rc);
    for zero in [
        "/Width 0 /Height 2 /BitsPerComponent 8 /ImageMatrix [2 0 0 -2 0 2] /DataSource <00>",
        "/Width 2 /Height 0 /BitsPerComponent 8 /ImageMatrix [2 0 0 -2 0 2] /DataSource <00>",
    ] {
        assert_eq!(run_err(&t(1, zero, ok1)), rc, "{zero}");
        assert_eq!(run_err(&t(2, zero, ok2)), rc, "{zero}");
    }
    assert_eq!(
        run_err(&t(
            1,
            "/Width 2 /Height 2 /BitsPerComponent 8 /ImageMatrix [2 0 0 -2 0 2] /MultipleDataSources true /DataSource [<00>]",
            ok1
        )),
        rc
    );
    assert_eq!(
        run_err(&t(
            2,
            "/Width 2 /Height 2 /BitsPerComponent 8 /ImageMatrix [2 0 0 -2 0 2] /MultipleDataSources true /DataSource [<00>]",
            ok2
        )),
        rc
    );
    // The other keys' errors are as for InterleaveType 3.
    let mut it = page();
    assert_eq!(
        it.run_str("<< /ImageType 3 /InterleaveType 7 >> image"),
        Err(rc)
    );
    assert_eq!(
        page().run_str("<< /ImageType 3 /InterleaveType 1 /DataDict 1 >> image"),
        Err(PsError::Typecheck)
    );
}

#[test]
fn smoothing_is_not_applied() {
    // gs draws /Interpolate true as the nearest sample on both interleaved forms.
    let pic = Picture::new(5, 8, 1, (3, 1), (3, 1));
    for make in [Picture::as_type1, Picture::as_type2] {
        let plain = make(&pic);
        let smooth = plain.replace("/Decode [0 1]", "/Decode [0 1] /Interpolate true");
        assert_ne!(plain, smooth);
        assert!(
            render(&plain).0 == render(&smooth).0,
            "Interpolate changes the picture"
        );
    }
}

#[test]
fn nulldevice_discards_the_image_but_reads_it() {
    // Nothing is painted, and the data source is still read (the procedure still runs).
    let mut it = page();
    it.run_str(
        "/calls 0 def nulldevice /DeviceGray setcolorspace
         << /ImageType 3 /InterleaveType 1
            /DataDict << /ImageType 1 /Width 2 /Height 1 /BitsPerComponent 8 /Decode [0 1]
               /ImageMatrix [2 0 0 -1 0 1] /DataSource { /calls calls 1 add store calls 1 eq { <ff00ff00> } { () } ifelse } >>
            /MaskDict << /ImageType 1 /Width 2 /Height 1 /BitsPerComponent 8 /ImageMatrix [2 0 0 -1 0 1] >> >> image
         calls 1 eq",
    )
    .expect("runs");
    assert_eq!(it.pop().expect("result").repr(), "true");
}

// ---- backends and gs ---------------------------------------------------------------------

#[test]
fn svg_and_pdf_carry_one_masked_image() {
    let pic = Picture::new(6, 8, 3, (4, 4), (16, 4));
    let (_, svg, pdf) = render(&pic.as_type2());
    assert_eq!(svg.matches("<image ").count(), 1, "{svg}");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/SMask "), "the PDF image has a soft mask");
}

/// `body` with the mask dictionary's ImageMatrix (the one with no data source after it) replaced.
fn with_mask_matrix(body: &str, matrix: &str) -> String {
    let moved = body.replace(
        "/ImageMatrix [4 0 0 -4 0 4]  >>",
        &format!("/ImageMatrix {matrix}  >>"),
    );
    assert_ne!(moved, body, "the mask's matrix was found");
    moved
}

/// Pixels of `program` on a 100 x 100 page from gs (`ppmraw`, 72 dpi), top row first.
fn gs_pixels(program: &str) -> Vec<u8> {
    use common::CommandDeadline;
    let dir = common::scratch_dir("pscat-it3-interleave-gs");
    let file = dir.join("t.ps");
    std::fs::write(&file, program).expect("write");
    let out = dir.join("t.ppm");
    let status = std::process::Command::new("gs")
        .args([
            "-q",
            "-dNOSAFER",
            "-dBATCH",
            "-dNOPAUSE",
            "-sDEVICE=ppmraw",
            "-r72",
            "-g100x100",
        ])
        .arg(format!("-sOutputFile={}", out.display()))
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .status_deadline()
        .expect("run gs");
    assert!(status.success(), "gs rejected the program");
    let ppm = std::fs::read(&out).expect("gs output");
    let _ = std::fs::remove_dir_all(&dir);
    ppm[ppm.len() - 30000..].to_vec()
}

/// Ghostscript 10.07.1 paints these pictures within 1 level of pscat (rounding of the gray ramp);
/// the tolerance leaves 2 levels more for CI's gs 10.06.0. Only cases with full data and a Decode
/// are compared: gs reads stale buffer past the end of short data, and without a Decode on
/// ImageType 4 it paints black, neither of which pscat copies.
#[test]
fn ghostscript_paints_the_same() {
    if !common::gs_available() {
        return;
    }
    const TOLERANCE: u8 = 3;
    let cases: Vec<(String, String)> = vec![
        (
            "type 1, gray 8".into(),
            Picture::new(1, 8, 1, (6, 6), (6, 6)).as_type1(),
        ),
        (
            "type 1, rgb 4".into(),
            Picture::new(2, 4, 3, (7, 5), (7, 5)).as_type1(),
        ),
        (
            "type 1, gray 1".into(),
            Picture::new(3, 1, 1, (9, 6), (9, 6)).as_type1(),
        ),
        (
            "type 1, gray 12".into(),
            Picture::new(4, 12, 1, (5, 5), (5, 5)).as_type1(),
        ),
        (
            "type 2, equal sizes".into(),
            Picture::new(5, 8, 3, (4, 4), (4, 4)).as_type2(),
        ),
        (
            "type 2, wider mask".into(),
            Picture::new(6, 8, 1, (3, 2), (9, 2)).as_type2(),
        ),
        (
            "type 2, taller mask".into(),
            Picture::new(7, 8, 1, (4, 2), (16, 4)).as_type2(),
        ),
        (
            "type 2, shorter mask".into(),
            Picture::new(8, 8, 3, (4, 4), (8, 2)).as_type2(),
        ),
        (
            "type 2, 4 bits".into(),
            Picture::new(9, 4, 1, (5, 3), (5, 3)).as_type2(),
        ),
        (
            "type 2, mask matrix of its own".into(),
            with_mask_matrix(
                &Picture::new(10, 8, 1, (4, 4), (4, 4)).as_type2(),
                "[4 0 0 4 1 0]",
            ),
        ),
    ];
    for (what, body) in cases {
        let gs = gs_pixels(&format!("%!PS\n{body}\nshowpage\n"));
        let mut it = page();
        it.run_str(&format!("{body}\nshowpage\n"))
            .unwrap_or_else(|e| panic!("{what}: pscat failed: {}", it.error_report(&e)));
        let shown = it.gfx().pages().last().expect("a page");
        let mut worst = 0u8;
        let mut bad = 0;
        for y in 0..100u32 {
            for x in 0..100u32 {
                let p = shown.pixel(x, y).expect("pixel");
                let at = ((y * 100 + x) * 3) as usize;
                for (c, v) in [p.red(), p.green(), p.blue()].into_iter().enumerate() {
                    let d = v.abs_diff(gs[at + c]);
                    worst = worst.max(d);
                    if d > TOLERANCE {
                        bad += 1;
                    }
                }
            }
        }
        assert_eq!(
            bad, 0,
            "{what}: {bad} samples off by more than {TOLERANCE} (worst {worst})"
        );
    }
}

// ---- limits --------------------------------------------------------------------------------

/// A 1024-wide, `rows`-high gray image carried as `InterleaveType 1` (a mask byte and a gray byte
/// a cell: 2048 bytes a row) in one string of zeros.
fn big_type1(rows: usize) -> String {
    format!(
        "/data {size} string def /DeviceGray setcolorspace 100 100 scale \
         << /ImageType 3 /InterleaveType 1 \
         /DataDict << /ImageType 1 /Width 1024 /Height {rows} /BitsPerComponent 8 /Decode [0 1] \
           /ImageMatrix [1024 0 0 -{rows} 0 {rows}] /DataSource data >> \
         /MaskDict << /ImageType 1 /Width 1024 /Height {rows} /BitsPerComponent 8 \
           /ImageMatrix [1024 0 0 -{rows} 0 {rows}] >> >> image",
        size = rows * 2048
    )
}

/// The same as `InterleaveType 2`: a mask row (128 bytes) then an image row (1024) each.
fn big_type2(rows: usize) -> String {
    format!(
        "/data {size} string def /DeviceGray setcolorspace 100 100 scale \
         << /ImageType 3 /InterleaveType 2 \
         /DataDict << /ImageType 1 /Width 1024 /Height {rows} /BitsPerComponent 8 /Decode [0 1] \
           /ImageMatrix [1024 0 0 -{rows} 0 {rows}] /DataSource data >> \
         /MaskDict << /ImageType 1 /Width 1024 /Height {rows} /BitsPerComponent 1 \
           /ImageMatrix [1024 0 0 -{rows} 0 {rows}] >> >> image",
        size = rows * 1152
    )
}

#[test]
fn splitting_the_data_is_charged_by_its_size() {
    // 4 MiB of data is 4096 steps' worth (a step per KiB) in the split alone; the program itself
    // takes a few dozen. Under a limit of 1500 the image stops inside `image`; with no charge it
    // would run to its end.
    for (what, src, kib) in [
        ("type 1", big_type1(2048), 4096),
        ("type 2", big_type2(3641), 4096),
    ] {
        let mut it = page();
        it.set_limits(Limits::none().with_max_steps(1500))
            .expect("limits");
        assert_eq!(it.run_str(&src), Err(PsError::StepsExceeded), "{what}");
        let mut it = page();
        it.set_limits(Limits::none().with_max_steps(1_000_000))
            .expect("limits");
        it.run_str(&src).expect("fits a large limit");
        assert!(
            it.steps_used() >= kib,
            "{what}: steps_used {}",
            it.steps_used()
        );
    }
}

// ---- a hostile size and the mask's matrix --------------------------------------------------

#[test]
fn a_declared_size_far_past_the_data_is_no_trouble() {
    // Width 2^61 with a few bytes of data: the buffers follow the data, and the recorders'
    // composite, which cannot be that size, is `limitcheck`, not a panic or a wrapped size.
    const W: &str = "2305843009213693952";
    let progs = [
        format!(
            "/DeviceGray setcolorspace 50 50 scale << /ImageType 3 /InterleaveType 1 \
             /DataDict << /ImageType 1 /Width {W} /Height 1 /BitsPerComponent 8 /Decode [0 1] \
               /ImageMatrix [{W} 0 0 -1 0 1] /DataSource <01 20 00 80> >> \
             /MaskDict << /ImageType 1 /Width {W} /Height 1 /BitsPerComponent 8 \
               /ImageMatrix [{W} 0 0 -1 0 1] >> >> image"
        ),
        format!(
            "/DeviceGray setcolorspace 50 50 scale << /ImageType 3 /InterleaveType 2 \
             /DataDict << /ImageType 1 /Width 2 /Height 1 /BitsPerComponent 8 /Decode [0 1] \
               /ImageMatrix [2 0 0 -1 0 1] /DataSource <80 20 80> >> \
             /MaskDict << /ImageType 1 /Width {W} /Height 1 /BitsPerComponent 1 \
               /ImageMatrix [{W} 0 0 -1 0 1] >> >> image"
        ),
        format!(
            "/DeviceGray setcolorspace 50 50 scale << /ImageType 3 /InterleaveType 2 \
             /DataDict << /ImageType 1 /Width {W} /Height 1 /BitsPerComponent 8 /Decode [0 1] \
               /ImageMatrix [{W} 0 0 -1 0 1] /DataSource <80 20 80> >> \
             /MaskDict << /ImageType 1 /Width 2 /Height 1 /BitsPerComponent 1 \
               /ImageMatrix [2 0 0 -1 0 1] >> >> image"
        ),
    ];
    for src in &progs {
        run(src);
        for (svg, pdf) in [(true, false), (false, true)] {
            let mut it = page();
            if svg {
                it.gfx_mut().enable_svg();
            }
            if pdf {
                it.gfx_mut().enable_pdf();
            }
            let r = it.run_str(src);
            assert!(
                r.is_ok() || r == Err(PsError::Limitcheck),
                "{r:?} for {src}"
            );
        }
    }
}

#[test]
fn type_2_needs_a_mask_matrix_but_does_not_use_it() {
    // gs: a 6-array is needed (typecheck without, rangecheck for a short one); a singular one is fine.
    let pic = Picture::new(1, 8, 1, (4, 4), (4, 4));
    let plain = pic.as_type2();
    let singular = with_mask_matrix(&plain, "[0 0 0 0 0 0]");
    same(&singular, &plain, "a singular mask matrix");
    let missing = plain.replace("/ImageMatrix [4 0 0 -4 0 4]  >>", ">>");
    assert_ne!(missing, plain);
    assert_eq!(run_err(&missing), PsError::Typecheck);
    assert_eq!(
        run_err(&with_mask_matrix(&plain, "[1 2]")),
        PsError::Rangecheck
    );
    // Type 1 reads it: it must be the image's own, so a singular one is `undefinedresult`.
    let t1 = pic.as_type1().replace(
        "/BitsPerComponent 8 /Decode [1 0] /ImageMatrix [4 0 0 -4 0 4]  >>",
        "/BitsPerComponent 8 /Decode [1 0] /ImageMatrix [0 0 0 0 0 0]  >>",
    );
    assert_ne!(t1, pic.as_type1());
    assert_eq!(run_err(&t1), PsError::UndefinedResult);
}
