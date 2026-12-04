//! image / imagemask / colorimage operand adapters, plus the minimal
//! color-space bookkeeping the Level 2 dict form needs. The engine is
//! `crate::image`.

use crate::error::PsError;
use crate::gfx::ColorSpace;
use crate::image::{ImageColor, ImageCtx, ImageSource};
use crate::interp::Interp;
use crate::object::{Dict, Object, Operator, Value};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "image", image);
    op(dict, "imagemask", imagemask);
    op(dict, "colorimage", colorimage);
    // setcolorspace/currentcolorspace/setcolor live in ops::color.
}

pub(crate) fn read_matrix6(obj: &Object) -> Result<[f64; 6], PsError> {
    let Value::Array(a) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    if a.len() != 6 {
        return Err(PsError::Rangecheck);
    }
    let mut m = [0.0; 6];
    for (i, slot) in m.iter_mut().enumerate() {
        *slot = match a.get(i).as_ref().map(|o| &o.value) {
            Some(Value::Integer(n)) => *n as f64,
            Some(Value::Real(r)) => *r,
            _ => return Err(PsError::Typecheck),
        };
    }
    Ok(m)
}

/// A singular ImageMatrix is `undefinedresult` before any data is read
/// (gs-pinned, #534): the image would have no footprint. gs skips the
/// check for a Level 1 `image`/`colorimage` with no samples.
fn check_invertible(m: &[f64; 6]) -> Result<(), PsError> {
    match crate::image::invert6(*m) {
        Some(_) => Ok(()),
        None => Err(PsError::UndefinedResult),
    }
}

fn data_source(obj: &Object) -> Result<ImageSource, PsError> {
    Ok(match &obj.value {
        Value::Array(_) if obj.executable => ImageSource::Proc(obj.clone()),
        Value::File(f) => ImageSource::File(f.clone()),
        Value::String(s) => ImageSource::Bytes(s.to_vec()),
        _ => return Err(PsError::Typecheck),
    })
}

/// Sample depths the engine reads: 1, 2, 4, 8, and (#781) 12 and 16.
/// Anything wider than 8 bits is reduced to 8 on output, in PNG, SVG and
/// PDF alike (the output pipeline is 8-bit RGB throughout).
fn valid_bits(bits: i64) -> bool {
    matches!(bits, 1 | 2 | 4 | 8 | 12 | 16)
}

fn pop_dims(it: &mut Interp) -> Result<(usize, usize), PsError> {
    let h = it.pop_int()?;
    let w = it.pop_int()?;
    if w < 0 || h < 0 {
        return Err(PsError::Rangecheck);
    }
    Ok((w as usize, h as usize))
}

fn default_decode(ncomp: u32) -> Vec<f32> {
    let mut d = Vec::with_capacity(ncomp as usize * 2);
    for _ in 0..ncomp {
        d.extend([0.0, 1.0]);
    }
    d
}

/// Level 1: width height bits matrix datasrc image (DeviceGray), or
/// Level 2: dict image (components from the current color space).
fn image(it: &mut Interp) -> Result<(), PsError> {
    // A Separation space's tint transform is made a function first, the
    // dictionary still on the stack: sampling it runs `image` again after.
    let sep = if matches!(it.ostack.last().map(|o| &o.value), Some(Value::Dict(_))) {
        match separation_function(it)? {
            None => return Ok(()),
            Some(sep) => sep,
        }
    } else {
        it.gfx.pending_tint = None;
        None
    };
    let top = it.pop()?;
    if let Value::Dict(d) = &top.value {
        let ncomp = it.gfx.colorspace_ncomp();
        if matches!(
            d.borrow().get("ImageType").as_ref().map(|o| &o.value),
            Some(Value::Integer(3))
        ) {
            return image_type3(it, d.clone(), ncomp, sep);
        }
        return dict_image(it, d.clone(), ncomp, None, sep);
    }
    let source = data_source(&top)?;
    let matrix = read_matrix6(&it.pop()?)?;
    let bits = it.pop_int()?;
    let (w, h) = pop_dims(it)?;
    if !valid_bits(bits) {
        return Err(PsError::Rangecheck);
    }
    // gs skips the matrix check when there are no samples.
    if w > 0 && h > 0 {
        check_invertible(&matrix)?;
    }
    it.begin_image(
        ImageCtx::new(
            w,
            h,
            bits as u32,
            1,
            default_decode(1),
            matrix,
            None,
            ImageColor::Direct,
            source,
        ),
        Operator {
            name: "image",
            func: image,
        },
    )
}

/// width height polarity matrix datasrc imagemask, or dict imagemask.
/// Paints the current color where the (1-bit) sample matches polarity —
/// true ≡ Decode [1 0] ≡ paint the 1s (pinned against gs).
fn imagemask(it: &mut Interp) -> Result<(), PsError> {
    if it.pattern_gate(crate::object::Operator {
        name: "imagemask",
        func: imagemask,
    })? {
        return Ok(());
    }
    let top = it.pop()?;
    if let Value::Dict(d) = &top.value {
        return dict_image(it, d.clone(), 1, Some(true), None);
    }
    let source = data_source(&top)?;
    let matrix = read_matrix6(&it.pop()?)?;
    let Value::Boolean(polarity) = it.pop()?.value else {
        return Err(PsError::Typecheck);
    };
    let (w, h) = pop_dims(it)?;
    check_invertible(&matrix)?;
    it.begin_image(
        ImageCtx::new(
            w,
            h,
            1,
            1,
            default_decode(1),
            matrix,
            Some(polarity),
            ImageColor::Direct,
            source,
        ),
        Operator {
            name: "imagemask",
            func: imagemask,
        },
    )
}

/// width height bits matrix datasrc(s) multi ncomp colorimage.
/// With `multi` false one interleaved source; with `multi` true `ncomp`
/// sources, one per component, pushed first component deepest (so
/// `datasrc_red datasrc_green datasrc_blue true 3 colorimage`; #781).
fn colorimage(it: &mut Interp) -> Result<(), PsError> {
    let ncomp = it.pop_int()?;
    let Value::Boolean(multi) = it.pop()?.value else {
        return Err(PsError::Typecheck);
    };
    if !matches!(ncomp, 1 | 3 | 4) {
        return Err(PsError::Rangecheck);
    }
    let mut sources = Vec::new();
    for _ in 0..if multi { ncomp } else { 1 } {
        sources.push(data_source(&it.pop()?)?);
    }
    sources.reverse();
    let matrix = read_matrix6(&it.pop()?)?;
    let bits = it.pop_int()?;
    let (w, h) = pop_dims(it)?;
    if !valid_bits(bits) {
        return Err(PsError::Rangecheck);
    }
    if w > 0 && h > 0 {
        check_invertible(&matrix)?; // as `image`
    }
    it.begin_image(
        with_sources(
            ImageCtx::new(
                w,
                h,
                bits as u32,
                ncomp as u32,
                default_decode(ncomp as u32),
                matrix,
                None,
                ImageColor::Direct,
                ImageSource::Bytes(Vec::new()),
            ),
            sources,
            multi,
        ),
        Operator {
            name: "colorimage",
            func: colorimage,
        },
    )
}

/// Attach the data: one interleaved source, or (`multi`) one per component.
fn with_sources(mut ctx: ImageCtx, mut sources: Vec<ImageSource>, multi: bool) -> ImageCtx {
    if multi {
        ctx.with_planes(sources)
    } else {
        ctx.source = sources.remove(0);
        ctx
    }
}

/// A spot Separation space's function for an image, if it has one (#1638).
type SepFn = Option<std::rc::Rc<crate::tint::DeviceN>>;

/// A Separation space's tint transform as the function its image reads
/// (#1638), as a DeviceN image reads its own (#1275): `Some(None)` when the
/// space is not a spot Separation one, `Some(Some(space))` when its tint
/// transform has a function (a calculator function, or one sampled for this
/// `image`), and `None` when the procedure is being sampled now: `image`
/// runs again when that is done, its operands as they were. gs samples it at
/// `setcolorspace`; pscat waits for an image, so fills, which run the
/// procedure itself, are as they were.
fn separation_function(it: &mut Interp) -> Result<Option<SepFn>, PsError> {
    let ColorSpace::Separation {
        alt_ncomp,
        tint_proc,
        kind: crate::tint::SepKind::Spot,
        cie,
        ..
    } = it.gfx.colorspace()
    else {
        // A function left by a run whose operator then failed before it
        // got here is not for this one.
        it.gfx.pending_tint = None;
        return Ok(Some(None));
    };
    let mut spec = crate::tint::separation_spec(tint_proc.clone(), *alt_ncomp as usize);
    // A CIE-based alternate (#1731), sampled when the space was set.
    spec.cie = cie.clone();
    if let Some(calc) = super::color::compile_tint(it, &spec)? {
        it.gfx.pending_tint = None;
        let func = crate::tint::TintFn::Calc(std::rc::Rc::new(calc));
        return Ok(Some(Some(crate::tint::device_n(
            spec,
            func,
            it.gfx.cmyk_model(),
        ))));
    }
    if let Some(sampled) = crate::tint::take_pending(&mut it.gfx, &spec) {
        let func = crate::tint::TintFn::Sampled(sampled);
        return Ok(Some(Some(crate::tint::device_n(
            spec,
            func,
            it.gfx.cmyk_model(),
        ))));
    }
    it.check_alloc(crate::tint::Run::table_bytes(spec.n, spec.alt_ncomp))?;
    let run = crate::tint::Run::new(
        spec.tint.clone(),
        spec.n,
        spec.alt_ncomp,
        crate::tint::Then::Pending,
    )
    .ranged(spec.out_range());
    it.begin_tint(
        run,
        Some(Operator {
            name: "image",
            func: image,
        }),
    )?;
    Ok(None)
}

/// The Level 2 dict form, shared by image and imagemask.
fn dict_image(
    it: &mut Interp,
    d: std::rc::Rc<std::cell::RefCell<Dict>>,
    ncomp: u32,
    mask: Option<bool>,
    sep: SepFn,
) -> Result<(), PsError> {
    let ctx = image_ctx(it, &d.borrow(), ncomp, mask, sep.as_ref())?;
    let op = if mask.is_some() {
        Operator {
            name: "imagemask",
            func: imagemask,
        }
    } else {
        Operator {
            name: "image",
            func: image,
        }
    };
    it.begin_image(ctx, op)
}

/// Level 3 `ImageType 3` (#739): an image gated by a 1-bit stencil.
/// Only `InterleaveType 3` (separate DataDict and MaskDict sources) is
/// implemented; types 1 and 2 (mask samples interleaved into the data
/// source) raise `limitcheck` (#765 tracks them).
/// The stencil keeps its own size, Decode and ImageMatrix, so mask and
/// image may differ in resolution; MaskDict's Decode picks the polarity
/// as for `imagemask` (`[1 0]` paints the image where the mask sample is
/// 1, `[0 1]` where it is 0; absent, gs paints the 1s and so do we).
fn image_type3(
    it: &mut Interp,
    d: std::rc::Rc<std::cell::RefCell<Dict>>,
    ncomp: u32,
    sep: SepFn,
) -> Result<(), PsError> {
    let d = d.borrow();
    match d.get("InterleaveType").as_ref().map(|o| &o.value) {
        Some(Value::Integer(3)) => {}
        Some(Value::Integer(1 | 2)) => return Err(PsError::Limitcheck),
        Some(Value::Integer(_)) => return Err(PsError::Rangecheck),
        _ => return Err(PsError::Typecheck),
    }
    let sub = |key: &str| match d.get(key).as_ref().map(|o| &o.value) {
        Some(Value::Dict(sub)) => Ok(sub.clone()),
        _ => Err(PsError::Typecheck),
    };
    let (data_dict, mask_dict) = (sub("DataDict")?, sub("MaskDict")?);
    // A mask has one bit per sample; image_ctx would force it and misread.
    if let Some(Value::Integer(b)) = mask_dict.borrow().get("BitsPerComponent").map(|o| o.value)
        && b != 1
    {
        return Err(PsError::Rangecheck);
    }
    let image = image_ctx(it, &data_dict.borrow(), ncomp, None, sep.as_ref())?;
    let mut stencil = image_ctx(it, &mask_dict.borrow(), 1, Some(true), None)?;
    if mask_dict.borrow().get("Decode").is_none() {
        // gs-pinned: a MaskDict with no Decode paints the 1s, unlike a
        // plain `imagemask` dict, whose default [0 1] paints the 0s.
        stencil.mask = Some(true);
    }
    let op = Operator {
        name: "image",
        func: self::image,
    };
    it.begin_image(image.with_stencil(stencil), op)
}

/// Build the engine context for one Level 2 image dictionary.
fn image_ctx(
    it: &Interp,
    d: &Dict,
    ncomp: u32,
    mask: Option<bool>,
    sep: Option<&std::rc::Rc<crate::tint::DeviceN>>,
) -> Result<ImageCtx, PsError> {
    let geti = |k: &str| -> Result<i64, PsError> {
        match d.get(k).as_ref().map(|o| &o.value) {
            Some(Value::Integer(n)) => Ok(*n),
            _ => Err(PsError::Typecheck),
        }
    };
    let w = geti("Width")?;
    let h = geti("Height")?;
    if w < 0 || h < 0 {
        return Err(PsError::Rangecheck);
    }
    let bits = if mask.is_some() {
        1
    } else {
        geti("BitsPerComponent")?
    };
    if !valid_bits(bits) {
        return Err(PsError::Rangecheck);
    }
    let matrix = read_matrix6(&d.get("ImageMatrix").ok_or(PsError::Typecheck)?)?;
    check_invertible(&matrix)?;
    // `/MultipleDataSources true` (#781): DataSource is a literal array of
    // one source per component of the current colour space.
    let multi = mask.is_none()
        && match d.get("MultipleDataSources").as_ref().map(|o| &o.value) {
            None => false,
            Some(Value::Boolean(b)) => *b,
            Some(_) => return Err(PsError::Typecheck),
        };
    let data_obj = d.get("DataSource").ok_or(PsError::Typecheck)?;
    let sources = if multi {
        let Value::Array(a) = &data_obj.value else {
            return Err(PsError::Typecheck);
        };
        if data_obj.executable {
            return Err(PsError::Typecheck);
        }
        if a.len() != ncomp as usize {
            return Err(PsError::Rangecheck);
        }
        (0..a.len())
            .map(|i| data_source(&a.get(i).ok_or(PsError::Typecheck)?))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        vec![data_source(&data_obj)?]
    };
    // Color interpretation comes from the current space (masks stencil
    // the current color and ignore it). Indexed images default Decode
    // to [0, 2^bits-1] — the sample *is* an index, per the PLRM.
    let color = if mask.is_some() {
        ImageColor::Direct
    } else {
        match it.gfx.colorspace() {
            // Over a Separation `/None` base, as for `/None` itself (#1639).
            ColorSpace::Indexed { table, .. } if table.no_ink => ImageColor::NoMark,
            ColorSpace::Indexed { table, .. } => ImageColor::Indexed(table.clone()),
            // Through the tint transform's function (#1638), `/All` as
            // `1 - tint` gray, and `/None` not at all, as gs paints them.
            ColorSpace::Separation { kind, .. } => match (kind, sep) {
                (crate::tint::SepKind::None, _) => ImageColor::NoMark,
                (crate::tint::SepKind::Spot, Some(dn)) => {
                    ImageColor::DeviceN(dn.clone(), Vec::new(), (0.0, 0.0, 0.0))
                }
                _ => ImageColor::SeparationAll,
            },
            ColorSpace::DeviceN { dn, .. } => {
                ImageColor::DeviceN(dn.clone(), Vec::new(), (0.0, 0.0, 0.0))
            }
            ColorSpace::Cie { space, .. } => {
                ImageColor::Cie(space.clone(), Vec::new(), (0.0, 0.0, 0.0))
            }
            // Samples cannot be patterns (#1038).
            ColorSpace::Pattern { .. } => return Err(PsError::Rangecheck),
            ColorSpace::Gray | ColorSpace::Rgb | ColorSpace::Cmyk => ImageColor::Direct,
        }
    };
    let mut decode = if matches!(color, ImageColor::Indexed(_)) {
        vec![0.0, ((1u32 << bits) - 1) as f32]
    } else if let ImageColor::Cie(space, ..) = &color {
        // The PLRM's default for a CIE-based image: its components' ranges.
        space.range().iter().map(|&v| v as f32).collect()
    } else {
        default_decode(ncomp)
    };
    if let Some(Value::Array(a)) = d.get("Decode").as_ref().map(|o| &o.value) {
        decode.clear();
        for i in 0..a.len() {
            match a.get(i).as_ref().map(|o| &o.value) {
                Some(Value::Integer(n)) => decode.push(*n as f32),
                Some(Value::Real(r)) => decode.push(*r as f32),
                _ => return Err(PsError::Typecheck),
            }
        }
    }
    // Mask polarity from Decode: [1 0] paints the 1s (≡ operand true);
    // the default [0 1] paints the 0s.
    let mask = mask.map(|_| decode.first().copied().unwrap_or(0.0) == 1.0);
    // `/Interpolate true` (#730): smooth a magnified colour image. Only a
    // boolean true counts; imagemask (a hard stencil) ignores it.
    let interpolate = mask.is_none()
        && matches!(
            d.get("Interpolate").as_ref().map(|o| &o.value),
            Some(Value::Boolean(true))
        );
    let ctx = ImageCtx::new(
        w as usize,
        h as usize,
        bits as u32,
        ncomp,
        decode,
        matrix,
        mask,
        color,
        ImageSource::Bytes(Vec::new()),
    )
    .with_interpolate(interpolate);
    Ok(with_sources(ctx, sources, multi))
}
