//! Font packs (issue #599), through the real `pscat` binary: precedence
//! between a `fonts/catalog/` override and an installed pack, the
//! pinned/user-selected report, install from a pack built by
//! `scripts/font_packs.py`, and that script's own checks.
//!
//! The binary runs with `PSCAT_HOME` and `HOME` pointed at scratch
//! directories. Test builds also see the checkout's `fonts/catalog/`
//! (debug-assertion builds keep the checkout heuristics), so the
//! precedence tests use a face name the checkout does not have.

mod common;
use common::CommandDeadline as _;

use std::path::{Path, PathBuf};
use std::process::Command;

use pscat::fontpacks::pinned::PINNED_INDEX;
use sha2::{Digest, Sha256};

const PSCAT: &str = env!("CARGO_BIN_EXE_pscat");

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// `pscat` with a scratch PSCAT_HOME and HOME, from a scratch cwd.
fn pscat(home: &Path, args: &[&str]) -> (bool, String, String) {
    let work = home.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let out = Command::new(PSCAT)
        .args(args)
        .current_dir(&work)
        .env("PSCAT_HOME", home)
        .env("HOME", home.join("user"))
        .env("XDG_DATA_HOME", home.join("user/data"))
        .env_remove("PSCAT_ROOT")
        .env_remove("PSCAT_LIB")
        .env_remove("APPDATA")
        .output_deadline()
        .expect("run pscat");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn tar_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, data) in entries {
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..107].copy_from_slice(b"0000644");
        h[108..115].copy_from_slice(b"0000000");
        h[116..123].copy_from_slice(b"0000000");
        h[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        h[136..147].copy_from_slice(b"00000000000");
        h[156] = b'0';
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        out.extend_from_slice(&h);
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.extend_from_slice(&[0u8; 1024]);
    out
}

/// A one-file pack `name` at `tag` holding `file` with `bytes`.
fn pack(name: &str, tag: &str, file: &str, bytes: &[u8]) -> Vec<u8> {
    let manifest = serde_json::json!({
        "manifest_schema": 1, "pack": name, "tag": tag,
        "files": [{ "path": file, "kind": "font", "license": "OFL-1.1",
                    "copyright": "test", "sha256": sha(bytes), "size": bytes.len() }],
    })
    .to_string();
    let tar = tar_of(&[(file, bytes), ("manifest.json", manifest.as_bytes())]);
    ruzstd::encoding::compress_to_vec(&tar[..], ruzstd::encoding::CompressionLevel::Fastest)
}

/// Which face `face` resolved to, told apart by advance width: "i" is
/// 600/1000 em in Liberation Mono, narrower in Serif, 222 in the
/// Helvetica substitute (FontName is the file stem either way).
fn face_of(home: &Path, face: &str) -> &'static str {
    let (ok, out, err) = pscat(
        home,
        &[
            "-e",
            &format!("/{face} findfont 1000 scalefont setfont (i) stringwidth pop round cvi =="),
        ],
    );
    assert!(ok, "{err}");
    match out.trim() {
        "600" => "mono",
        "278" => "serif",
        "222" => "substitute",
        other => panic!("unexpected width {other}"),
    }
}

#[test]
fn an_override_beats_an_installed_pack_and_status_is_reported() {
    let home = common::scratch_dir("fontpack-precedence");
    let serif = std::fs::read(root().join("fonts/LiberationSerif-Regular.ttf")).unwrap();
    let mono = std::fs::read(root().join("fonts/LiberationMono-Regular.ttf")).unwrap();
    let file = home.join("zz.tar.zst");
    std::fs::write(
        &file,
        pack(
            "zztest",
            "fonts-2026.10",
            "Zztest/Zztest-Regular.ttf",
            &serif,
        ),
    )
    .unwrap();

    let (ok, out, err) = pscat(
        &home,
        &["fonts", "install", "--from", file.to_str().unwrap()],
    );
    assert!(ok, "{err}");
    assert!(
        out.contains("installed zztest fonts-2026.10 (user-selected)"),
        "{out}"
    );
    assert!(
        home.join("fonts/packs/zztest/Zztest/Zztest-Regular.ttf")
            .is_file()
    );
    assert_eq!(face_of(&home, "Zztest"), "serif");

    // An explicit fonts/catalog/ override wins over the pack.
    let over = home.join("fonts/catalog/Zztest");
    std::fs::create_dir_all(&over).unwrap();
    std::fs::write(over.join("Zztest-Regular.ttf"), &mono).unwrap();
    assert_eq!(face_of(&home, "Zztest"), "mono");

    // Both are reported: the override and the pack, user-selected.
    let (ok, out, _) = pscat(&home, &["--fonts"]);
    assert!(ok);
    assert!(out.contains("# font-override "), "{out}");
    // The searched directories are listed too (#1113), in resolver order:
    // overrides before pack directories, $PSCAT_HOME first, with what
    // exists marked. Existence is checked per line, not by counting.
    let search: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with("# font-search "))
        .collect();
    let at = |kind: &str, mark: &str, path: &Path| {
        let want = format!("# font-search {kind} {mark} {}", path.display());
        search.iter().position(|l| *l == want)
    };
    let home_catalog = at("override", "exists", &home.join("fonts/catalog")).expect(&out);
    // The user data directory is absent on Windows (no APPDATA here), so
    // it is checked only when listed. Every override line comes before
    // every pack-dir line, and $PSCAT_HOME's catalog before its packs.
    let user = home.join("user").display().to_string();
    if let Some(user_catalog) = search
        .iter()
        .position(|l| l.starts_with("# font-search override missing ") && l.contains(&user))
    {
        assert!(home_catalog < user_catalog, "{out}");
    }
    let home_packs = at("pack-dir", "exists", &home.join("fonts/packs")).expect(&out);
    let last_override = search
        .iter()
        .rposition(|l| l.contains(" override "))
        .expect(&out);
    let first_pack = search
        .iter()
        .position(|l| l.contains(" pack-dir "))
        .expect(&out);
    assert!(
        last_override < first_pack && home_catalog < home_packs,
        "overrides come before pack directories:\n{out}"
    );
    assert!(
        out.lines()
            .any(|l| l.starts_with("# font-pack zztest fonts-2026.10 user-selected ")),
        "{out}"
    );
    let (ok, out, _) = pscat(&home, &["--capabilities"]);
    assert!(ok);
    let caps: serde_json::Value = serde_json::from_str(&out).unwrap();
    let fp = &caps["font_packs"];
    assert_eq!(fp["installed"][0]["name"], "zztest");
    assert_eq!(fp["installed"][0]["status"], "user-selected");
    assert!(fp["overrides"].as_array().unwrap().iter().any(|o| {
        o["path"]
            .as_str()
            .unwrap()
            .starts_with(home.to_str().unwrap())
    }));
    // The build's own pin, whatever it is (none until a fonts-* release
    // is pinned): an index that doesn't match it stays user-selected.
    let pinned = match PINNED_INDEX {
        None => serde_json::Value::Null,
        Some(p) => serde_json::json!({"tag": p.tag, "sha256": p.sha256}),
    };
    assert_eq!(fp["pinned_index"], pinned);

    // Without the override the pack serves again; without the pack a
    // name no pack table lists substitutes as before.
    std::fs::remove_dir_all(home.join("fonts/catalog")).unwrap();
    assert_eq!(face_of(&home, "Zztest"), "serif");
    let (ok, out, err) = pscat(&home, &["fonts", "remove", "zztest"]);
    assert!(ok, "{err}");
    assert!(out.contains("removed zztest"));
    assert_eq!(face_of(&home, "Zztest"), "substitute");
}

#[test]
fn a_tampered_pack_is_refused_with_nothing_left_behind() {
    let home = common::scratch_dir("fontpack-tamper");
    let serif = std::fs::read(root().join("fonts/LiberationSerif-Regular.ttf")).unwrap();
    let mut good = pack(
        "zztest",
        "fonts-2026.10",
        "Zztest/Zztest-Regular.ttf",
        &serif,
    );
    // Flip a byte inside the compressed data: either zstd or the
    // per-file checksum must catch it.
    let mid = good.len() / 2;
    good[mid] ^= 0xff;
    let file = home.join("bad.tar.zst");
    std::fs::write(&file, &good).unwrap();
    let (ok, _, err) = pscat(
        &home,
        &["fonts", "install", "--from", file.to_str().unwrap()],
    );
    assert!(!ok, "a tampered pack installed");
    assert!(err.starts_with("pscat fonts: "), "{err}");
    let packs = home.join("fonts/packs");
    let left: Vec<_> = std::fs::read_dir(&packs)
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "left behind: {left:?}");
}

#[test]
fn fonts_list_reports_the_builds_pin() {
    let home = common::scratch_dir("fontpack-pin");
    let (ok, out, _) = pscat(&home, &["fonts", "list"]);
    assert!(ok);
    match PINNED_INDEX {
        None => assert!(out.contains("pinned release: none"), "{out}"),
        Some(p) => assert!(out.contains(p.tag), "{out}"),
    }
    assert!(out.contains("not installed: extras"), "{out}");
}

/// #1426: the Type 3 faces in lib/ are listed too, each with the `run` line
/// that defines it, since `findfont` alone does not reach them.
#[test]
fn fonts_list_names_the_type3_faces_and_how_to_load_them() {
    let home = common::scratch_dir("fontpack-type3");
    let (ok, out, _) = pscat(&home, &["fonts", "list"]);
    assert!(ok);
    for line in [
        "type3 face: /Phosphor (load with: (lib/fonts/phosphor.ps) run)",
        "type3 face: /Pinpoint-NLQ (load with: (lib/fonts/pinpoint.ps) run)",
        "type3 face: /Diode5 (load with: (lib/fonts/diode5.ps) run)",
        "type3 face: /Neon (load with: (lib/fonts/neon.ps) run)",
    ] {
        assert!(
            out.lines().any(|l| l == line),
            "missing {line:?} in:\n{out}"
        );
    }
}

#[test]
fn bare_install_without_a_pin_says_so_and_touches_nothing() {
    // A pinned build would download the pinned release here; that path
    // is covered by the release-fonts pinned smoke test, not offline tests.
    if PINNED_INDEX.is_some() {
        return;
    }
    let home = common::scratch_dir("fontpack-nopin");
    let (ok, _, err) = pscat(&home, &["fonts", "install"]);
    assert!(!ok);
    assert!(err.contains("pins no font-pack release"), "{err}");
    assert!(!home.join("fonts/packs").exists());
    let (ok, out, _) = pscat(&home, &["fonts", "list"]);
    assert!(ok);
    assert!(out.contains("pinned release: none"), "{out}");
    assert!(out.contains("not installed: extras"), "{out}");
}

#[test]
fn fonts_subcommand_rejects_bad_usage() {
    let home = common::scratch_dir("fontpack-usage");
    for args in [
        &["fonts", "frobnicate"][..],
        &["fonts", "install", "--version", "v0.6.0"],
        &[
            "fonts",
            "install",
            "--version",
            "fonts-2026.10",
            "--from",
            "x",
        ],
        &["fonts", "install", "--pack"],
        &["fonts", "remove", "--all"],
    ] {
        let (ok, _, err) = pscat(&home, args);
        assert!(!ok, "{args:?} succeeded");
        assert!(err.starts_with("pscat fonts: "), "{args:?}: {err}");
    }
    let (ok, out, _) = pscat(&home, &["fonts", "help"]);
    assert!(ok && out.contains("pscat fonts install"));
}

/// `pscat` as a bare install runs it: no packs, and the checkout's
/// `fonts/catalog/` hidden (`PSCAT_NO_CHECKOUT`, debug-assertion builds).
fn pscat_bare(home: &Path, args: &[&str]) -> (bool, String, String) {
    let work = home.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let out = Command::new(PSCAT)
        .args(args)
        .current_dir(&work)
        .env("PSCAT_HOME", home)
        .env("HOME", home.join("user"))
        .env("XDG_DATA_HOME", home.join("user/data"))
        .env("PSCAT_NO_CHECKOUT", "1")
        .env_remove("PSCAT_ROOT")
        .env_remove("PSCAT_LIB")
        .env_remove("APPDATA")
        .output_deadline()
        .expect("run pscat");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Issue #728: a face from a pack that is not installed stands in as the
/// closest built-in face, the run exits 0, and one stderr line names the
/// pack and the install command.
#[test]
fn a_missing_pack_face_stands_in_and_says_which_pack() {
    let home = common::scratch_dir("fontpack-standin");
    for (face, pack, stand_in) in [
        ("Bangers", "extras", "Helvetica"),
        ("CourierPrime", "extras", "Courier"),
        ("JetBrainsMono-Regular", "extras", "Courier"),
        ("NotoSansKR-Regular", "cjk-thai", "Helvetica"),
    ] {
        let (ok, out, err) = pscat_bare(
            &home,
            &["-e", &format!("/{face} findfont /FontName get ==")],
        );
        assert!(ok, "{face}: {err}");
        assert_eq!(out.trim(), format!("/{stand_in}"), "{face}");
        assert_eq!(err.trim().lines().count(), 1, "{face}: one line: {err}");
        assert!(
            err.contains(&format!("/{face} is in the {pack} font pack"))
                && err.contains(&format!("`pscat fonts install --pack {pack}`")),
            "{face}: {err}"
        );
    }
    // A name no pack has is Ghostscript-style, as before: Helvetica, no note.
    let (ok, out, err) = pscat_bare(&home, &["-e", "/NoSuchFont-Bold findfont /FontName get =="]);
    assert!(
        ok && out.trim() == "/Helvetica" && err.is_empty(),
        "{out}{err}"
    );
}

/// Issue #1214: `resourcestatus` answers `true` for exactly the faces
/// `findfont` loads and `false` for a pack face whose pack is not
/// installed (where `findfont` hands back a stand-in), so a program can
/// stop instead of printing blank Hangul. Ghostscript 10.07.1 reports a
/// face it has not loaded as `2 -1 true` and an unknown name as `false`.
#[test]
fn resourcestatus_reports_installed_pack_faces_and_not_missing_ones() {
    let home = common::scratch_dir("fontpack-resourcestatus");
    let status = |face: &str| {
        let (ok, out, err) = pscat_bare(
            &home,
            &[
                "-e",
                &format!(
                    "/{face} /Font resourcestatus {{ exch 20 string cvs print ( ) print 20 string cvs print }} {{ (false) print }} ifelse"
                ),
            ],
        );
        assert!(ok, "{face}: {err}");
        out
    };
    // Bare install: the standard 35 are compiled in; pack faces are not.
    assert_eq!(status("NewCenturySchlbk-Roman"), "2 -1");
    assert_eq!(status("Helvetica"), "2 -1");
    assert_eq!(status("NotoSansKR-Regular"), "false");
    assert_eq!(status("Bangers"), "false");
    assert_eq!(status("NoSuchFont-Bold"), "false");

    // Install a pack carrying Zztest-Regular: that face, and only it,
    // becomes available, and findfont loads the real face for it.
    let serif = std::fs::read(root().join("fonts/LiberationSerif-Regular.ttf")).unwrap();
    let file = home.join("zz.tar.zst");
    std::fs::write(
        &file,
        pack(
            "zztest",
            "fonts-2026.10",
            "Zztest/Zztest-Regular.ttf",
            &serif,
        ),
    )
    .unwrap();
    assert_eq!(status("Zztest-Regular"), "false", "before the install");
    let (ok, _, err) = pscat_bare(
        &home,
        &["fonts", "install", "--from", file.to_str().unwrap()],
    );
    assert!(ok, "{err}");
    assert_eq!(status("Zztest-Regular"), "2 -1");
    assert_eq!(status("Zztest"), "2 -1", "the family name, as findfont");
    assert_eq!(status("Zztest-Bold"), "false");
    assert_eq!(
        status("NotoSansKR-Regular"),
        "false",
        "other packs unaffected"
    );
    let (ok, out, err) = pscat_bare(&home, &["-e", "/Zztest-Regular findfont /FontName get =="]);
    assert!(ok && err.is_empty(), "{err}");
    assert_eq!(out.trim(), "/Zztest-Regular");
}

/// Issue #1218: `resourceforall` on `Font` lists the names `findfont` loads
/// and `resourcestatus` reports, nothing else. On a bare install that is the
/// standard 35; installing a pack adds its faces, and a face a program
/// defines with `definefont` is listed too. Every name listed answers `true`
/// to `resourcestatus` (the two share `font::locate`'s names).
#[test]
fn resourceforall_lists_the_fonts_resourcestatus_reports() {
    let home = common::scratch_dir("fontpack-resourceforall");
    // One line per name: `listed status`, where status is true or false.
    let program = "(*) { dup 100 string cvs print ( ) print \
        cvn /Font resourcestatus { pop pop (true) } { (false) } ifelse = } 200 string /Font resourceforall";
    let lines = |home: &Path| {
        let (ok, out, err) = pscat_bare(home, &["-e", program]);
        assert!(ok, "{err}");
        out.lines().map(str::to_string).collect::<Vec<_>>()
    };
    let before = lines(&home);
    assert!(
        before.len() >= 35,
        "the standard 35 at least: {}",
        before.len()
    );
    for name in ["Helvetica", "Times-Roman", "Symbol", "Palatino-Roman"] {
        assert!(before.contains(&format!("{name} true")), "{name} listed");
    }
    assert!(
        before.iter().all(|l| l.ends_with(" true")),
        "every listed name has a status: {:?}",
        before.iter().find(|l| !l.ends_with(" true"))
    );
    assert!(
        !before.iter().any(|l| l.starts_with("Zztest")),
        "not installed yet"
    );
    // A pack's face appears, with its family name, and still agrees.
    let serif = std::fs::read(root().join("fonts/LiberationSerif-Regular.ttf")).unwrap();
    let file = home.join("zz.tar.zst");
    std::fs::write(
        &file,
        pack(
            "zztest",
            "fonts-2026.10",
            "Zztest/Zztest-Regular.ttf",
            &serif,
        ),
    )
    .unwrap();
    let (ok, _, err) = pscat_bare(
        &home,
        &["fonts", "install", "--from", file.to_str().unwrap()],
    );
    assert!(ok, "{err}");
    let after = lines(&home);
    assert!(
        after.contains(&"Zztest-Regular true".to_string()),
        "{after:?}"
    );
    assert!(
        after.contains(&"Zztest true".to_string()),
        "the family name"
    );
    assert!(after.iter().all(|l| l.ends_with(" true")));
    assert_eq!(
        after.len(),
        before.len() + 2,
        "the pack adds its face and the family alias"
    );
    // A face the program defines is in FontDirectory, so it is listed; a
    // template narrows the list, and `exit` stops it.
    let (ok, out, err) = pscat_bare(
        &home,
        &[
            "-e",
            "/MyF 5 dict dup begin /FontType 3 def /FontMatrix [0.001 0 0 0.001 0 0] def \
               /Encoding 256 array def /BuildChar { pop pop } def end definefont pop \
             (My*) { = } 200 string /Font resourceforall \
             (Zz*) { = exit } 200 string /Font resourceforall",
        ],
    );
    assert!(ok, "{err}");
    assert_eq!(out, "MyF\nZztest\n");
}

/// Issue #1214, Codex round 1: a family name (`/Zztest` for the file
/// `Zztest-Regular`) used to miss the face cache on every lookup, so each
/// `resourcestatus` read, parsed and kept the file again (about 10 MB per
/// query for a CJK face). Faces are numbered in the order they register, so
/// a registered duplicate shows as a later FID: after 25 status queries the
/// face `findfont` gets has the FID it gets in a run that never asked, and
/// every spelling of the name lands on one face.
#[test]
fn repeated_status_queries_on_a_family_name_register_the_face_once() {
    let home = common::scratch_dir("fontpack-status-cache");
    let serif = std::fs::read(root().join("fonts/LiberationSerif-Regular.ttf")).unwrap();
    let file = home.join("zz.tar.zst");
    std::fs::write(
        &file,
        pack(
            "zztest",
            "fonts-2026.10",
            "Zztest/Zztest-Regular.ttf",
            &serif,
        ),
    )
    .unwrap();
    let (ok, _, err) = pscat_bare(
        &home,
        &["fonts", "install", "--from", file.to_str().unwrap()],
    );
    assert!(ok, "{err}");
    let run = |program: &str| {
        let (ok, out, err) = pscat_bare(&home, &["-e", program]);
        assert!(ok && err.is_empty(), "{err}");
        out.trim().to_string()
    };
    let fid = |name: &str| format!("/{name} findfont /FID get ==");
    let baseline = run(&fid("Zztest"));
    let asked = run(&format!(
        "25 {{ /Zztest /Font resourcestatus pop pop pop (Zztest) /Font resourcestatus pop pop pop }} repeat {}",
        fid("Zztest")
    ));
    assert_eq!(asked, baseline, "status queries registered extra faces");
    // The exact stem and the family name, in either order, are one face.
    let spellings = run(
        "/Zztest-Regular findfont /FID get == /Zztest findfont /FID get == \
         /zztest findfont /FID get == (Zztest) findfont /FID get ==",
    );
    let fids: Vec<&str> = spellings.lines().collect();
    assert!(fids.iter().all(|f| *f == fids[0]), "{spellings}");
}

/// With the face on disk (a checkout's catalog stands in for an installed
/// pack) nothing changes: the real face, and silence.
#[test]
fn an_available_pack_face_is_unchanged() {
    let home = common::scratch_dir("fontpack-present");
    let (ok, out, err) = pscat(&home, &["-e", "/Bangers findfont /FontName get =="]);
    assert!(ok, "{err}");
    assert_eq!(out.trim(), "/Bangers-Regular");
    assert!(err.is_empty(), "{err}");
}

/// Issue #757: all of the standard 35 are compiled in, so a bare install
/// finds each one, with its own FontName and no note.
#[test]
fn the_standard_35_resolve_on_a_bare_install() {
    let home = common::scratch_dir("fontpack-base35");
    for (face, font_name) in [
        ("Palatino-Italic", "texgyrepagella-italic"),
        ("Bookman-Demi", "texgyrebonum-bold"),
        ("NewCenturySchlbk-BoldItalic", "texgyreschola-bolditalic"),
        ("AvantGarde-DemiOblique", "texgyreadventor-bolditalic"),
        ("ZapfChancery-MediumItalic", "texgyrechorus-mediumitalic"),
        ("Helvetica-Narrow-Bold", "texgyreheroscn-bold"),
        ("Symbol", "StandardSymbolsPS"),
        ("ZapfDingbats", "D050000L"),
    ] {
        let (ok, out, err) = pscat_bare(
            &home,
            &["-e", &format!("/{face} findfont /FontName get ==")],
        );
        assert!(ok, "{face}: {err}");
        assert_eq!(out.trim(), format!("/{font_name}"), "{face}");
        assert!(err.is_empty(), "{face}: {err}");
    }
    // They are listed as built in, on `--fonts` too.
    let (ok, out, err) = pscat_bare(&home, &["--fonts"]);
    assert!(ok, "{err}");
    for name in ["texgyrepagella-regular", "StandardSymbolsPS", "D050000L"] {
        assert!(
            out.lines().any(|l| l == name),
            "{name} not in --fonts:\n{out}"
        );
    }
    assert!(
        out.lines()
            .any(|l| l == "Palatino-Roman -> texgyrepagella-regular"),
        "{out}"
    );
}

/// The texgyre pack is retired (issue #757): asking for it succeeds,
/// says why, fetches nothing and installs nothing, so scripts that ran
/// `pscat fonts install --pack texgyre` keep working.
#[test]
fn installing_the_retired_texgyre_pack_says_so_and_succeeds() {
    let home = common::scratch_dir("fontpack-retired");
    let (ok, out, err) = pscat_bare(&home, &["fonts", "install", "--pack", "texgyre"]);
    assert!(ok, "{out}{err}");
    assert!(
        err.contains("the texgyre font pack is retired") && err.contains("nothing to install"),
        "{err}"
    );
    assert!(!home.join("fonts/packs/texgyre").exists());
}

/// The note prints once per name per run, even when `restore` journals
/// the font directory entry away between calls.
#[test]
fn the_stand_in_note_prints_once_per_name() {
    let home = common::scratch_dir("fontpack-once");
    let (ok, _, err) = pscat_bare(
        &home,
        &[
            "-e",
            "1 1 5 { pop save /Bangers findfont pop /CourierPrime findfont pop restore } for",
        ],
    );
    assert!(ok, "{err}");
    assert_eq!(err.matches("/Bangers is in").count(), 1, "{err}");
    assert_eq!(err.matches("/CourierPrime is in").count(), 1, "{err}");
}

/// The substitution is visible, so the render is pinned: text in a missing
/// pack face is drawn exactly as its stand-in draws it.
#[test]
fn a_stand_in_renders_exactly_as_the_builtin_does() {
    let home = common::scratch_dir("fontpack-render");
    let render = |face: &str| {
        let png = home.join(format!("{face}.png"));
        let prog = format!(
            "/{face} findfont 40 scalefont setfont 20 30 moveto (Hello, Real) show showpage"
        );
        let (ok, _, err) = pscat_bare(
            &home,
            &[
                "--page",
                "300x90",
                "--png",
                common::ps_path(&png).as_str(),
                "-e",
                &prog,
            ],
        );
        assert!(ok, "{face}: {err}");
        std::fs::read(png).unwrap()
    };
    assert_eq!(render("Bangers"), render("Helvetica"));
    assert_eq!(render("CourierPrime"), render("Courier"));
    assert_ne!(
        render("Courier"),
        render("Helvetica"),
        "the comparison can differ"
    );
}

/// `pscat sheet` draws a Hangul label as `?` and warns once about the pack
/// (issue #707). It must not take the #728 stand-in for the real face:
/// that would silently draw nothing, and the warning would be lost.
#[test]
fn sheet_still_warns_about_a_missing_cjk_pack() {
    let home = common::scratch_dir("fontpack-sheet");
    let ps = home.join("cell.ps");
    std::fs::write(&ps, "0.9 0.2 0.2 setrgbcolor 0 0 50 50 rectfill").unwrap();
    let out = home.join("sheet.png");
    let (ok, _, err) = pscat_bare(
        &home,
        &[
            "sheet",
            "--label",
            "\u{d55c}\u{ae00}",
            "--page",
            "50x50",
            "-o",
            out.to_str().unwrap(),
            ps.to_str().unwrap(),
        ],
    );
    assert!(ok, "{err}");
    assert_eq!(
        err.matches("pscat sheet: font /NotoSansKR-Regular is in the cjk-thai font pack")
            .count(),
        1,
        "{err}"
    );
    assert!(!err.contains("pscat: warning"), "{err}");
}

/// Issue #728: the font-checking libraries still refuse a face that is
/// not really there, a stand-in included, each by its own name.
#[test]
fn the_libraries_still_reject_a_stand_in_face() {
    let home = common::scratch_dir("fontpack-libs");
    for (lib, call, named) in [
        (
            "headline",
            "(Bangers) hlfontcheck",
            "headline-font-not-found",
        ),
        (
            "lettering",
            "(CourierPrime) ltfontcheck",
            "lettering-font-not-found",
        ),
        (
            "jersey",
            "/PermanentMarker jyfontcheck",
            "jersey-font-not-found",
        ),
        (
            "headline",
            "(NoSuchFace) hlfontcheck",
            "headline-font-not-found",
        ),
    ] {
        // lettering calls artkit, which it `@require`s (#1225).
        let prog = format!("(lib/artkit.ps) run (lib/{lib}.ps) run {call} clear");
        let (ok, _, err) = pscat_bare(&home, &["-e", &prog]);
        assert!(!ok, "{call} passed");
        assert!(
            err.contains(&format!("OffendingCommand: {named}")),
            "{call}: {err}"
        );
    }
    // Faces that are what was asked for still pass.
    for (lib, call) in [
        ("headline", "(Times-Italic) hlfontcheck"),
        ("lettering", "(Helvetica-Bold) ltfontcheck"),
        ("jersey", "/Courier jyfontcheck"),
        // Compiled in since issue #757, so the real face.
        ("headline", "(Palatino-Italic) hlfontcheck"),
        ("jersey", "/ZapfChancery jyfontcheck"),
    ] {
        // lettering calls artkit, which it `@require`s (#1225).
        let prog = format!("(lib/artkit.ps) run (lib/{lib}.ps) run {call} clear");
        let (ok, _, err) = pscat_bare(&home, &["-e", &prog]);
        assert!(ok, "{call}: {err}");
    }
}

#[test]
fn font_packs_script_checks_and_self_tests_pass() {
    for (script, args) in [
        ("font_packs.py", &["check"][..]),
        ("test_font_packs.py", &[][..]),
    ] {
        let out = Command::new("python3")
            .arg(root().join("scripts").join(script))
            .args(args)
            .current_dir(root())
            .output()
            .expect("run python3");
        assert!(
            out.status.success(),
            "scripts/{script} failed:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// The real builder's output (python ustar + the zstd CLI at -19)
/// installs through the Rust reader. Skipped without a `zstd` CLI.
#[test]
fn a_pack_built_by_the_script_installs() {
    if Command::new("zstd").arg("--version").output().is_err() {
        eprintln!("skipping: no zstd CLI");
        return;
    }
    let home = common::scratch_dir("fontpack-script");
    let out_dir: PathBuf = home.join("dist");
    let out = Command::new("python3")
        .arg(root().join("scripts/font_packs.py"))
        .args(["build", "--tag", "fonts-2026.10", "--out"])
        .arg(&out_dir)
        .args(["--pack", "extras"])
        .output()
        .expect("run font_packs.py");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let index = out_dir.join("font-index.json");
    let (ok, out, err) = pscat(
        &home,
        &["fonts", "install", "--from", index.to_str().unwrap()],
    );
    assert!(ok, "{err}");
    assert!(out.contains("installed extras fonts-2026.10"), "{out}");
    let (ok, out, err) = pscat(&home, &["fonts", "list"]);
    assert!(ok, "{err}");
    assert!(out.contains("80 files verified"), "{out}");
    let m: serde_json::Value = serde_json::from_slice(
        &std::fs::read(home.join("fonts/packs/extras/manifest.json")).unwrap(),
    )
    .unwrap();
    let files = m["files"].as_array().unwrap();
    let licence = |path: &str| {
        files
            .iter()
            .find(|f| f["path"] == path)
            .map(|f| f["license"].clone())
    };
    assert_eq!(licence("Bangers/OFL.txt"), Some("OFL-1.1".into()));
    assert_eq!(
        licence("SpecialElite/LICENSE.txt"),
        Some("Apache-2.0".into())
    );
    // Compiled in since issue #757, so not in the pack.
    assert!(
        !files
            .iter()
            .any(|f| f["path"].as_str().unwrap().starts_with("URW-symbols/"))
    );
}
