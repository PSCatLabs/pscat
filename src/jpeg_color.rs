//! How `DCTDecode` picks a JPEG's colour transform, as Ghostscript 10.07.1
//! does (`base/sdctd.c`, #1728, `notes/1728-dctdecode-ycck.md`), and the
//! YCCK to CMYK conversion libjpeg does for it.
//!
//! zune-jpeg reads the Adobe APP14 marker itself and has no YCCK to CMYK
//! conversion (a 4-component JPEG with the Adobe transform 2 is an error), so
//! pscat decides the transform here, tells zune to hand the components back
//! as they are (rewriting the marker's transform byte, or adding a marker),
//! and does the conversion on the samples.

use crate::error::PsError;
use crate::limits::DecodeBudget;

/// What the headers of one JPEG say about its colour.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Headers {
    /// The frame's component count, 0 before a SOF is seen.
    pub components: u8,
    /// The frame has 3 components with the ids `R`, `G`, `B`, which zune
    /// takes as RGB samples whatever the marker or gs says.
    pub rgb_ids: bool,
    /// Offset of the transform byte of every Adobe APP14 marker, in file order.
    pub adobe: Vec<usize>,
}

/// Read the markers up to the first scan: the frame's component count and
/// where each Adobe marker's transform byte is. Stops quietly at anything it
/// cannot follow (zune reports the damage).
pub(crate) fn scan_headers(data: &[u8]) -> Headers {
    let mut h = Headers::default();
    if data.get(..2) != Some(&[0xFF, 0xD8]) {
        return h;
    }
    let mut pos = 2;
    while let Some(&b) = data.get(pos) {
        if b != 0xFF {
            break;
        }
        let Some(&code) = data.get(pos + 1) else {
            break;
        };
        match code {
            // A fill byte: the next FF is the marker.
            0xFF => pos += 1,
            // SOI, TEM, RSTn: no payload.
            0x01 | 0xD0..=0xD8 => pos += 2,
            // EOI, and SOS: what follows is entropy-coded data.
            0xD9 | 0xDA => break,
            _ => {
                let (Some(&hi), Some(&lo)) = (data.get(pos + 2), data.get(pos + 3)) else {
                    break;
                };
                let len = usize::from(hi) << 8 | usize::from(lo);
                if len < 2 || pos + 2 + len > data.len() {
                    break;
                }
                let payload = &data[pos + 4..pos + 2 + len];
                match code {
                    // SOFn, but not DHT (C4), JPG (C8) or DAC (CC).
                    0xC0..=0xCF if !matches!(code, 0xC4 | 0xC8 | 0xCC) => {
                        if h.components == 0 && payload.len() > 5 {
                            h.components = payload[5];
                            h.rgb_ids = h.components == 3
                                && payload.len() >= 15
                                && [payload[6], payload[9], payload[12]] == *b"RGB";
                        }
                    }
                    // APP14: libjpeg takes it as Adobe's from 12 data bytes
                    // (the transform is the twelfth).
                    0xEE if payload.len() >= 12 && &payload[..5] == b"Adobe" => {
                        h.adobe.push(pos + 4 + 11);
                    }
                    _ => {}
                }
                pos += 2 + len;
            }
        }
    }
    h
}

/// Whether the colour transform is on, as gs 10.07.1 decides it for a JPEG of
/// 3 or 4 components: an Adobe marker's transform byte, if there is one
/// (nonzero is on; the last marker wins, as libjpeg's reader leaves it),
/// otherwise the `ColorTransform` parameter, and with that unset (`-1`) on for
/// 3 components and off for 4. The parameter does NOT override the marker.
pub(crate) fn transform_on(h: &Headers, data: &[u8], param: i8) -> bool {
    if let Some(&at) = h.adobe.last() {
        return data[at] != 0;
    }
    if param < 0 {
        h.components == 3
    } else {
        param != 0
    }
}

/// The 16 bytes of an Adobe APP14 marker with this transform byte.
fn adobe_marker(transform: u8) -> [u8; 16] {
    let mut m = *b"\xFF\xEE\x00\x0EAdobe\x00\x64\x00\x00\x00\x00\x00";
    m[15] = transform;
    m
}

/// Make zune-jpeg return the components of a 3- or 4-component JPEG the way
/// `on` says: a 4-component image always raw (YCCK or CMYK; [`ycck_to_cmyk`]
/// is the conversion), a 3-component image as YCbCr (`on`) or RGB (off), and
/// a 3-component image with the ids `RGB` always raw ([`ycc_to_rgb`] when
/// `on`). Rewrites every Adobe marker's transform byte; a 3-component JPEG
/// with no marker that is to be RGB gets one after the SOI (the other cases
/// are zune's defaults). `Err` when the memory cap refuses the 16 bytes.
pub(crate) fn steer_zune(
    data: &mut Vec<u8>,
    h: &Headers,
    on: bool,
    budget: Option<&DecodeBudget>,
) -> Result<(), PsError> {
    let to = match (h.components, on) {
        (4, _) | (3, false) => 0,
        (3, true) if h.rgb_ids => 0,
        (3, true) => 1,
        _ => return Ok(()),
    };
    for &at in &h.adobe {
        data[at] = to;
    }
    if h.adobe.is_empty() && h.components == 3 && !on && !h.rgb_ids {
        if data.capacity() - data.len() < 16
            && let Some(budget) = budget
        {
            budget.check_alloc(data.len().max(16))?;
        }
        // alloc-checked: the cap was asked for the buffer's growth just above.
        data.splice(2..2, adobe_marker(0));
    }
    Ok(())
}

/// Bytes a conversion pass takes at a time: a whole number of 3- and 4-byte
/// pixels (12 x 4096), about 48 KiB, the clock's pace.
const CHUNK: usize = 12 * 4096;

/// libjpeg's `ycc_rgb_convert` arithmetic (`jdcolor.c`): the RGB of one YCbCr
/// sample, not yet clamped.
#[inline]
fn ycc_rgb(y: u8, cb: u8, cr: u8) -> (i32, i32, i32) {
    const FIX_1_40200: i32 = 91881;
    const FIX_1_77200: i32 = 116130;
    const FIX_0_71414: i32 = 46802;
    const FIX_0_34414: i32 = 22554;
    const ONE_HALF: i32 = 1 << 15;
    let y = i32::from(y);
    let cb = i32::from(cb) - 128;
    let cr = i32::from(cr) - 128;
    (
        y + ((FIX_1_40200 * cr + ONE_HALF) >> 16),
        y + ((-FIX_0_34414 * cb + ONE_HALF - FIX_0_71414 * cr) >> 16),
        y + ((FIX_1_77200 * cb + ONE_HALF) >> 16),
    )
}

/// libjpeg's `ycck_cmyk_convert` (`jdcolor.c`, as libjpeg-turbo runs it), in
/// place on interleaved Y, Cb, Cr, K samples: C, M, Y are 255 minus the RGB
/// of the YCbCr, K passes through. Nothing is inverted: an Adobe CMYK JPEG
/// stays in Adobe's inverted convention, as gs hands it on.
///
/// Charged to `budget` and the clock polled a chunk ([`CHUNK`]) at a time.
pub(crate) fn ycck_to_cmyk(px: &mut [u8], budget: Option<&DecodeBudget>) -> Result<(), PsError> {
    for chunk in px.chunks_mut(CHUNK) {
        if let Some(budget) = budget {
            budget.charge(chunk.len())?;
        }
        for p in chunk.as_chunks_mut::<4>().0 {
            let (r, g, b) = ycc_rgb(p[0], p[1], p[2]);
            p[0] = (255 - r).clamp(0, 255) as u8;
            p[1] = (255 - g).clamp(0, 255) as u8;
            p[2] = (255 - b).clamp(0, 255) as u8;
        }
    }
    Ok(())
}

/// The same for a 3-component image zune returned as raw samples (the ids
/// `RGB`): Y, Cb, Cr become R, G, B in place. Charged as [`ycck_to_cmyk`].
pub(crate) fn ycc_to_rgb(px: &mut [u8], budget: Option<&DecodeBudget>) -> Result<(), PsError> {
    for chunk in px.chunks_mut(CHUNK) {
        if let Some(budget) = budget {
            budget.charge(chunk.len())?;
        }
        for p in chunk.as_chunks_mut::<3>().0 {
            let (r, g, b) = ycc_rgb(p[0], p[1], p[2]);
            p[0] = r.clamp(0, 255) as u8;
            p[1] = g.clamp(0, 255) as u8;
            p[2] = b.clamp(0, 255) as u8;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(sof_components: u8, adobe: Option<u8>) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8];
        if let Some(t) = adobe {
            v.extend(adobe_marker(t));
        }
        // SOF0: length 8 + 3n.
        v.extend([
            0xFF,
            0xC0,
            0,
            8 + 3 * sof_components,
            8,
            0,
            1,
            0,
            1,
            sof_components,
        ]);
        v.extend(vec![0; 3 * usize::from(sof_components)]);
        v.extend([0xFF, 0xDA, 0, 2]);
        v
    }

    #[test]
    fn headers_find_components_and_every_adobe_byte() {
        let d = jpeg(4, Some(2));
        let h = scan_headers(&d);
        assert_eq!(h.components, 4);
        assert_eq!(h.adobe, vec![2 + 15]);
        assert_eq!(d[h.adobe[0]], 2);
        assert_eq!(scan_headers(&jpeg(3, None)).adobe, Vec::<usize>::new());
        assert_eq!(scan_headers(b"not a jpeg"), Headers::default());
        // A truncated segment ends the scan, never a panic.
        let d = jpeg(4, Some(2));
        for n in 0..d.len() {
            let _ = scan_headers(&d[..n]);
        }
    }

    #[test]
    fn the_marker_wins_over_the_parameter() {
        for (comps, adobe, param, want) in [
            (4, Some(2), -1, true),
            (4, Some(2), 0, true),
            (4, Some(1), 0, true),
            (4, Some(0), 1, false),
            (3, Some(0), 1, false),
            (3, Some(1), 0, true),
            (4, None, -1, false),
            (4, None, 1, true),
            (4, None, 2, true),
            (4, None, 0, false),
            (3, None, -1, true),
            (3, None, 0, false),
            (3, None, 1, true),
        ] {
            let d = jpeg(comps, adobe);
            assert_eq!(
                transform_on(&scan_headers(&d), &d, param),
                want,
                "{comps} components, marker {adobe:?}, ColorTransform {param}"
            );
        }
    }

    #[test]
    fn steering_rewrites_or_adds_the_marker() {
        let mut d = jpeg(4, Some(2));
        let h = scan_headers(&d);
        steer_zune(&mut d, &h, true, None).unwrap();
        assert_eq!(d[h.adobe[0]], 0);
        let mut d = jpeg(3, Some(0));
        let h = scan_headers(&d);
        steer_zune(&mut d, &h, true, None).unwrap();
        assert_eq!(d[h.adobe[0]], 1);
        // No marker, RGB wanted: one is added; YCbCr is zune's default.
        let mut d = jpeg(3, None);
        let h = scan_headers(&d);
        steer_zune(&mut d, &h, true, None).unwrap();
        assert_eq!(d, jpeg(3, None));
        steer_zune(&mut d, &h, false, None).unwrap();
        assert_eq!(d, jpeg(3, Some(0)));
        // Grey is left alone.
        let mut d = jpeg(1, None);
        let h = scan_headers(&d);
        steer_zune(&mut d, &h, true, None).unwrap();
        assert_eq!(d, jpeg(1, None));
    }

    #[test]
    fn a_long_image_converts_every_pixel() {
        let n = 3 * CHUNK + 36;
        let src: Vec<u8> = (0..n).map(|i| (i * 7 % 251) as u8).collect();
        let mut rgb = src[..n / 3 * 3].to_vec();
        ycc_to_rgb(&mut rgb, None).unwrap();
        for (a, b) in rgb.chunks(3).zip(src.chunks(3)) {
            let (r, g, bl) = ycc_rgb(b[0], b[1], b[2]);
            assert_eq!(a, [r, g, bl].map(|v| v.clamp(0, 255) as u8));
        }
        let mut cmyk = src[..n / 4 * 4].to_vec();
        ycck_to_cmyk(&mut cmyk, None).unwrap();
        for (a, b) in cmyk.chunks(4).zip(src.chunks(4)) {
            let (r, g, bl) = ycc_rgb(b[0], b[1], b[2]);
            assert_eq!(
                a,
                [255 - r, 255 - g, 255 - bl, i32::from(b[3])].map(|v| v.clamp(0, 255) as u8)
            );
        }
    }

    #[test]
    fn ycck_conversion_is_libjpegs() {
        // Grey chroma: C = M = Y = 255 - Y; K unchanged.
        let mut px = [100, 128, 128, 7, 0, 128, 128, 255, 255, 128, 128, 0];
        ycck_to_cmyk(&mut px, None).unwrap();
        assert_eq!(px, [155, 155, 155, 7, 255, 255, 255, 255, 0, 0, 0, 0]);
        // Full red chroma clamps both ways.
        let mut px = [128, 0, 255, 9];
        ycck_to_cmyk(&mut px, None).unwrap();
        assert_eq!(px[3], 9);
    }

    /// libjpeg's conversion, exactly: gs's own decode of a JPEG with the
    /// transform switched off (libjpeg's IDCT output, unconverted) run through
    /// ours is gs's decode with it on, to the byte.
    #[test]
    fn conversions_equal_gss_on_gss_own_samples() {
        let mut seen = 0;
        for line in include_str!("../tests/data/ycck_cases.txt").lines() {
            let f: Vec<&str> = line.split('\t').collect();
            if line.starts_with('#') || f.len() != 6 || f[5] == "-" || f[1] != "-1" {
                continue;
            }
            let hex = |s: &str| -> Vec<u8> {
                (0..s.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
                    .collect()
            };
            let mut px = hex(f[5]);
            match f[0] {
                "ycck" => ycck_to_cmyk(&mut px, None).unwrap(),
                "ycc" => ycc_to_rgb(&mut px, None).unwrap(),
                other => panic!("{other}"),
            }
            assert_eq!(px, hex(f[3]), "{}", f[0]);
            seen += 1;
        }
        assert_eq!(seen, 2);
    }
}
