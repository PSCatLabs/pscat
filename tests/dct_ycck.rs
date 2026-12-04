//! `DCTDecode` of 3- and 4-component JPEGs: the colour transform (YCCK to CMYK,
//! YCbCr to RGB) as Ghostscript 10.07.1 picks and does it (#1728,
//! `notes/1728-dctdecode-ycck.md`).
//!
//! `tests/data/ycck_cases.txt` pins gs's decode of JPEGs gs wrote (and a few
//! with their Adobe marker's transform byte rewritten). pscat's decoder is
//! zune-jpeg, whose IDCT and chroma upsampling differ from libjpeg's (a level
//! or two on smooth images, the same as for every JPEG pscat decodes), so each
//! case has an allowed difference (3 for most, 25 for hard-edged images with
//! chroma at half resolution: zune-jpeg's upsampling is not libjpeg's, and that
//! gap is the same for every subsampled JPEG pscat decodes, 3 components
//! included); the colour conversion itself is exact, and its unit
//! test (`src/jpeg_color.rs`) checks it to the byte against gs's own
//! unconverted samples. `scripts/gen_ycck_cases.py` regenerates the file.

use pscat::{Interp, Limits, PsError};

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// What `prog` printed, or the PostScript error it stopped with.
fn run(prog: &str) -> Result<Vec<u8>, String> {
    let mut it = Interp::new();
    it.capture_stdout();
    let src = format!(
        "{{ {prog} }} stopped {{ (\\n%ERR ) print $error /errorname get 40 string cvs print }} if flush"
    );
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("{prog}: {}", it.error_report(&e)));
    let out = it.captured_stdout().to_vec();
    match out.windows(6).position(|w| w == b"\n%ERR ") {
        Some(at) => Err(String::from_utf8_lossy(&out[at + 6..]).into_owned()),
        None => Ok(out),
    }
}

/// `DCTDecode` of the JPEG `jpeg` (hex) with `ColorTransform` `ct` (-1: not given).
fn decode(jpeg: &str, ct: i32) -> Result<Vec<u8>, String> {
    let param = if ct < 0 {
        String::new()
    } else {
        format!("<< /ColorTransform {ct} >>")
    };
    run(&format!(
        "<{jpeg}> {param} /DCTDecode filter /b 100000 string def b readstring pop print"
    ))
}

struct Case {
    name: String,
    ct: i32,
    jpeg: String,
    gs: Vec<u8>,
    tol: u8,
}

fn cases() -> Vec<Case> {
    include_str!("data/ycck_cases.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            Case {
                name: f[0].into(),
                ct: f[1].parse().unwrap(),
                jpeg: f[2].into(),
                gs: hex(f[3]),
                tol: f[4].parse().unwrap(),
            }
        })
        .collect()
}

fn diff(a: &[u8], b: &[u8]) -> (u8, f64) {
    assert_eq!(a.len(), b.len());
    let d: Vec<u8> = a.iter().zip(b).map(|(&x, &y)| x.abs_diff(y)).collect();
    (
        *d.iter().max().unwrap_or(&0),
        d.iter().map(|&x| f64::from(x)).sum::<f64>() / d.len() as f64,
    )
}

/// Every JPEG gs decoded, with each `ColorTransform` (unset, 0, 1), decodes to
/// gs's samples within the case's allowance: CMYK from YCCK included, the Adobe
/// marker (transform 0, 1, 2 or any other) deciding over the parameter, and the
/// parameter deciding when there is no marker.
#[test]
fn decodes_what_gs_decodes() {
    let cases = cases();
    assert_eq!(cases.len(), 42);
    for c in &cases {
        let got = decode(&c.jpeg, c.ct)
            .unwrap_or_else(|e| panic!("{} ColorTransform {}: {e}", c.name, c.ct));
        assert_eq!(got.len(), c.gs.len(), "{} ColorTransform {}", c.name, c.ct);
        let (max, mean) = diff(&got, &c.gs);
        assert!(
            max <= c.tol,
            "{} ColorTransform {}: off by {max}, allowed {}",
            c.name,
            c.ct,
            c.tol
        );
        // The subsampled hard-edged images are the zune-jpeg upsampling gap.
        let mean_cap = if c.tol <= 3 { 0.5 } else { 1.5 };
        assert!(
            mean < mean_cap,
            "{} ColorTransform {}: mean {mean}",
            c.name,
            c.ct
        );
    }
}

/// The parameter changes nothing when the JPEG has an Adobe marker (as gs's
/// `s_DCTD_process` overrides it with the marker's), and does when it has
/// none; so the same JPEG decodes the way the marker, then the parameter, says.
#[test]
fn the_marker_wins_over_the_color_transform_parameter() {
    let cases = cases();
    let get = |name: &str, ct: i32| {
        let c = cases
            .iter()
            .find(|c| c.name == name && c.ct == ct)
            .unwrap_or_else(|| panic!("{name} {ct}"));
        decode(&c.jpeg, ct).unwrap()
    };
    for name in [
        "ycck",
        "cmyk-adobe",
        "ycc",
        "rgb-adobe",
        "ycck-transform1",
        "ycc-transform3",
    ] {
        let base = get(name, -1);
        assert_eq!(get(name, 0), base, "{name}: 0 does not override the marker");
        assert_eq!(get(name, 1), base, "{name}: 1 does not override the marker");
    }
    // No marker: unset is on for 3 components and off for 4; 1 is on, 0 off.
    for (name, unset_is_on) in [
        ("ycck-nomarker", false),
        ("cmyk-nomarker", false),
        ("ycc-nomarker", true),
        ("rgb-ids", true),
    ] {
        let (unset, off, on) = (get(name, -1), get(name, 0), get(name, 1));
        assert_ne!(on, off, "{name}: the parameter does something");
        assert_eq!(unset, if unset_is_on { on } else { off }, "{name}");
    }
}

/// gs reads `ColorTransform` as an integer from -1 to 2, before the source.
#[test]
fn the_color_transform_parameter_is_checked_as_gs_checks_it() {
    let jpeg = &cases()[0].jpeg;
    let with = |v: &str| {
        run(&format!(
            "<{jpeg}> << /ColorTransform {v} >> /DCTDecode filter pop"
        ))
    };
    for ok in ["-1", "0", "1", "2"] {
        assert_eq!(with(ok), Ok(vec![]), "{ok}");
    }
    assert_eq!(with("3"), Err("rangecheck".into()));
    assert_eq!(with("-2"), Err("rangecheck".into()));
    assert_eq!(with("1.0"), Err("typecheck".into()));
    assert_eq!(with("true"), Err("typecheck".into()));
    assert_eq!(with("(1)"), Err("typecheck".into()));
    // The parameters come before the source, which is also wrong here.
    assert_eq!(
        run("5 << /ColorTransform 3 >> /DCTDecode filter"),
        Err("rangecheck".into())
    );
}

/// An 80 x 48 image of `colors` samples, smooth with a little texture.
const IMAGE: &str = "/w 80 def /h 48 def /d w h mul COLORS mul string def \
0 1 h 1 sub { /y exch def 0 1 w 1 sub { /x exch def 0 1 COLORS 1 sub { /k exch def \
d y w mul x add COLORS mul k add \
20 k 30 mul add x add y add x y mul 7 mod 2 mul add put } for } for } for ";

fn image(colors: u32) -> String {
    IMAGE.replace("COLORS", &colors.to_string())
}

/// pscat's own `DCTEncode`, with `/ColorTransform 1`, reads back through its own
/// `DCTDecode`: the encoder writes a YCCK JPEG (the Adobe marker's transform 2)
/// that used to be an `ioerror`, and the samples come back as written (not
/// inverted, not shifted), as close as JPEG leaves them.
#[test]
fn pscats_own_ycck_round_trips() {
    // With no marker the decoder is told: the parameter is all it has.
    for (extra, adobe, dparam) in [
        ("/ColorTransform 1", Some(2u8), ""),
        ("/ColorTransform 0", Some(0), ""),
        (
            "/ColorTransform 1 /HSamples [2 1 1 2] /VSamples [2 1 1 2]",
            Some(2),
            "",
        ),
        (
            "/ColorTransform 1 /NoMarker true",
            None,
            "<< /ColorTransform 1 >>",
        ),
    ] {
        let out = run(&format!(
            "{} /S w h mul 4 mul 4000 add string def \
             /F S << /Columns w /Rows h /Colors 4 {extra} >> /DCTEncode filter def \
             F d writestring F closefile S {dparam} /DCTDecode filter /r w h mul 4 mul string def \
             r readstring pop pop d print r print \
             S 0 40 getinterval print",
            image(4)
        ))
        .unwrap_or_else(|e| panic!("{extra}: {e}"));
        let n = 80 * 48 * 4;
        let (d, rest) = out.split_at(n);
        let (r, head) = rest.split_at(n);
        // The Adobe marker leads the file, as gs writes it: transform 2 for YCCK.
        match adobe {
            Some(t) => assert_eq!(
                (&head[2..6], head[17]),
                (&b"\xff\xee\x00\x0e"[..], t),
                "{extra}"
            ),
            None => assert_ne!(&head[2..4], b"\xff\xee", "{extra}"),
        }
        let mse = d
            .iter()
            .zip(r)
            .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
            .sum::<f64>()
            / n as f64;
        // 33 dB (the floor `tests/flate_dct_encode.rs` keeps for subsampling).
        assert!(mse <= 32.6, "{extra}: mean squared error {mse:.1}");
    }
}

/// The YCCK to CMYK pass is charged to the step limit as the decode is: a
/// YCCK image costs more steps than the same image with no transform, and a
/// cap under that stops it inside the filter's read.
#[test]
fn the_ycck_pass_is_charged() {
    let enc = |ct: u8| {
        format!(
            "{} /S w h mul 4 mul 4000 add string def \
             /F S << /Columns w /Rows h /Colors 4 /ColorTransform {ct} >> /DCTEncode filter def \
             F d writestring F closefile ",
            image(4)
        )
    };
    let read = "S /DCTDecode filter /r w h mul 4 mul string def r readstring pop pop ";
    let used = |ct: u8, cap: u64| {
        let mut it = Interp::new();
        it.set_limits(Limits::none().with_max_steps(cap)).unwrap();
        let r = it.run_str(&format!("{}{read}", enc(ct)));
        (r, it.steps_used())
    };
    let (r0, cmyk) = used(0, 1 << 40);
    let (r1, ycck) = used(1, 1 << 40);
    assert!(r0.is_ok() && r1.is_ok());
    assert!(cmyk > 0);
    // 80 x 48 x 4 bytes is 15 KiB: 15 steps more for the pass.
    assert!(ycck >= cmyk + 14, "ycck {ycck} steps, cmyk {cmyk}");
    // A cap between the two stops YCCK in the read and lets CMYK finish.
    let cap = cmyk + 7;
    assert!(used(0, cap).0.is_ok());
    assert!(matches!(used(1, cap).0, Err(PsError::StepsExceeded)));
}
