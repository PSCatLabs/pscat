//! The gallery piece `gallery/still_water.ps`: a scene graph built with
//! lib/oop.ps whose shapes, groups and transforms draw and hit-test from one
//! `/outline` method each. The check is that the two agree: at every sampled
//! point above the waterline whose pixel is not on an edge, the object the
//! root's `/hit` answers is the one whose colour is on the page. The samples
//! include the windmill's sails (a rotated Slab inside a rotated Layer inside
//! a scaled Layer), the leaning boat and the far forest (a Group drawn and
//! hit as one silhouette). Turning the rotor after the page is drawn must
//! make the check fail, so it measures the transforms and not just the inks.
use pscat::Interp;
use std::collections::BTreeMap;

const W: usize = 960;
const H: usize = 720;

/// Regions to sample, `x0 y0 x1 y1 step` in points: the windmill, the boat
/// and the cabin closely, the whole sky coarsely.
const REGIONS: [[u32; 5]; 4] = [
    [770, 302, 880, 420, 2],
    [440, 302, 540, 400, 2],
    [96, 318, 212, 404, 2],
    [0, 302, 960, 720, 14],
];
const WINDMILL: [[u32; 5]; 1] = [REGIONS[0]];

/// `x0 x1 step y probe-row` prints `x y r g b tag` for each sample of one
/// row: the point, the colour its answerer gives there (`/tint`), and the
/// answerer's tag. Points sit at pixel centres. One row per run keeps the
/// output under the interpreter's stdout capture limit.
const PROBE: &str = "
/probe-row {
    /py exch 0.5 add def /st exch def /x1 exch def /x0 exch def
    x0 st x1 {
      /px exch 0.5 add def
      px py who dup null eq { pop sky } if
      px =only ( ) print py =only ( ) print
      px py /tint 3 index send
      3 -1 roll =only ( ) print exch =only ( ) print =only ( ) print
      /tag get =
    } for
} def
";

struct Sample {
    x: f64,
    y: f64,
    rgb: [f64; 3],
    tag: String,
}

fn render() -> Interp {
    let mut it = Interp::with_page(W as u32, H as u32).expect("page");
    it.run_str("(gallery/still_water.ps) run")
        .unwrap_or_else(|e| panic!("still_water: {}", it.error_report(&e)));
    assert!(it.operand_stack().is_empty(), "the piece left operands");
    assert_eq!(it.dict_stack_len(), 3, "the piece left a dictionary open");
    it
}

fn probe(it: &mut Interp, regions: &[[u32; 5]]) -> Vec<Sample> {
    it.run_str(PROBE)
        .unwrap_or_else(|e| panic!("probe: {}", it.error_report(&e)));
    let mut samples = Vec::new();
    for &[x0, y0, x1, y1, step] in regions {
        for y in (y0..=y1).step_by(step as usize) {
            it.capture_stdout();
            it.run_str(&format!("{x0} {x1} {step} {y} probe-row"))
                .unwrap_or_else(|e| panic!("probe: {}", it.error_report(&e)));
            let out = String::from_utf8_lossy(it.captured_stdout()).into_owned();
            samples.extend(out.lines().map(parse));
        }
    }
    samples
}

fn parse(line: &str) -> Sample {
    let mut f = line.splitn(6, ' ');
    let mut num = || {
        f.next()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or_else(|| panic!("probe line {line:?}"))
    };
    let (x, y) = (num(), num());
    let rgb = [num(), num(), num()];
    let tag = f.next().expect("tag").to_string();
    Sample { x, y, rgb, tag }
}

/// For each sample whose 3x3 pixel neighbourhood is flat (not an
/// antialiased edge), whether the page shows the answerer's colour.
/// Returns (agreeing, disagreeing) counts per tag.
fn agreement(it: &Interp, samples: &[Sample]) -> BTreeMap<String, (usize, usize)> {
    let page = it.pages().pop().expect("a page");
    assert_eq!((page.width() as usize, page.height() as usize), (W, H));
    let px = page.rgba8();
    let at = |c: usize, r: usize| {
        let i = (r * W + c) * 4;
        [px[i], px[i + 1], px[i + 2]]
    };
    let mut out: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for s in samples {
        let c = s.x.floor() as usize;
        let r = H - 1 - s.y.floor() as usize;
        if c == 0 || c + 1 >= W || r == 0 || r + 1 >= H {
            continue;
        }
        let here = at(c, r);
        let flat = (r - 1..=r + 1).all(|rr| {
            (c - 1..=c + 1).all(|cc| {
                let p = at(cc, rr);
                (0..3).all(|k| p[k].abs_diff(here[k]) <= 3)
            })
        });
        if !flat {
            continue;
        }
        let agrees = (0..3).all(|k| (f64::from(here[k]) - s.rgb[k] * 255.0).abs() <= 3.0);
        let e = out.entry(s.tag.clone()).or_default();
        if agrees {
            e.0 += 1;
        } else {
            e.1 += 1;
        }
    }
    out
}

#[test]
fn what_hit_answers_is_what_draw_painted() {
    let mut it = render();
    let samples = probe(&mut it, &REGIONS);
    assert!(samples.len() > 8000, "only {} samples", samples.len());
    let tally = agreement(&it, &samples);
    let wrong: Vec<_> = tally.iter().filter(|(_, (_, bad))| *bad > 0).collect();
    assert!(
        wrong.is_empty(),
        "hit and draw disagree: {wrong:?}\nall: {tally:?}"
    );
    // the transforms and groups that matter were actually sampled
    for (tag, at_least) in [
        ("sky", 1000),
        ("sail cloth", 40),
        ("mainsail", 100),
        ("jib", 40),
        ("tower", 40),
        ("window", 40),
        ("forest", 10),
        ("cloud", 10),
    ] {
        let seen = tally.get(tag).map_or(0, |t| t.0);
        assert!(
            seen >= at_least,
            "{tag}: {seen} flat samples agree, want {at_least}\n{tally:?}"
        );
    }

    // Turn the rotor after the page is drawn: hit now answers for sails that
    // are not where they were painted, and the same check must see it.
    it.run_str("rotor /angle 0 put")
        .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    let turned = probe(&mut it, &WINDMILL);
    let tally = agreement(&it, &turned);
    let bad: usize = tally.values().map(|t| t.1).sum();
    assert!(bad > 30, "a turned rotor went unnoticed: {tally:?}");
}
