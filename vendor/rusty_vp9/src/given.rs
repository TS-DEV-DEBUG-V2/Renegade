//! Added by Renegade: decoding a frame whose headers were already read by somebody else.
//!
//! What a console hands to its decoder are the values of both headers and the probabilities, which the driver adapts
//! itself, and then only the tiles.

use std::sync::Arc;

use crate::decode::{decode_frame, setup_compound_reference_mode, FrameContext, RefFrame};
use crate::mv::MvRef;
use crate::prob_tables::{NmvComp, NmvContext};
use crate::{Error, FrameHeader, Result};

/// A decoded frame, which others can refer to.
#[derive(Clone)]
pub struct Pixels(Arc<RefFrame>);

impl Pixels {
    /// The samples of a plane, how many there are from line to line, and its width and height.
    pub fn plane(&self, i: usize) -> (&[u16], usize, usize, usize) {
        let f = &self.0;
        (&f.planes[i], f.stride[i], f.w[i], f.h[i])
    }

    pub fn bit_depth(&self) -> u32 {
        self.0.bit_depth
    }
}

/// What the next frame can use of this one.
#[derive(Clone, Default)]
pub struct Carried {
    motion: Option<Arc<Vec<MvRef>>>,
    segments: Option<Arc<Vec<u8>>>,
}

/// All probabilities of a frame, in the order of the specification.
#[derive(Clone)]
pub struct Probabilities {
    pub coefficients: [[[[[[u8; 3]; 6]; 6]; 2]; 2]; 4],
    pub skip: [u8; 3],
    pub tx_8x8: [[u8; 1]; 2],
    pub tx_16x16: [[u8; 2]; 2],
    pub tx_32x32: [[u8; 3]; 2],
    pub y_mode: [[u8; 9]; 4],
    pub uv_mode: [[u8; 9]; 10],
    pub partition: [[u8; 3]; 16],
    pub inter_mode: [[u8; 3]; 7],
    pub is_inter: [u8; 4],
    pub comp_mode: [u8; 5],
    pub comp_ref: [u8; 5],
    pub single_ref: [[u8; 2]; 5],
    pub filter: [[u8; 2]; 4],
    pub joints: [u8; 3],
    /// Of the vertical and the horizontal part of a vector.
    pub sign: [u8; 2],
    pub classes: [[u8; 10]; 2],
    pub class0: [u8; 2],
    pub bits: [[u8; 10]; 2],
    pub class0_fraction: [[[u8; 3]; 2]; 2],
    pub fraction: [[u8; 3]; 2],
    pub class0_high: [u8; 2],
    pub high: [u8; 2],
}

pub struct Given<'a> {
    /// The two headers, with everything that lasts from earlier frames filled in.
    pub header: &'a FrameHeader,
    pub probabilities: &'a Probabilities,
    /// 0 to 3 for the largest transform, and 4 if each block chooses.
    pub transform: usize,
    /// 0 for one reference, 1 for two, 2 if each block chooses.
    pub references: usize,
    pub tiles: &'a [u8],
    /// The last, the golden and the alternative frame.
    pub frames: [Option<Pixels>; 3],
    /// Vectors can be predicted from those of the frame before.
    pub uses_motion: bool,
}

/// `carried` is from the frame before, and becomes that of this one.
pub fn decode_given(given: Given, carried: &mut Carried) -> Result<Pixels> {
    let (h, p) = (given.header, given.probabilities);
    let comp = |i: usize| NmvComp {
        sign: p.sign[i],
        classes: p.classes[i],
        class0: [p.class0[i]],
        bits: p.bits[i],
        class0_fp: p.class0_fraction[i],
        fp: p.fraction[i],
        class0_hp: p.class0_high[i],
        hp: p.high[i],
    };
    let mut context = FrameContext {
        coef_probs: p.coefficients,
        skip_probs: p.skip,
        tx_p8x8: p.tx_8x8,
        tx_p16x16: p.tx_16x16,
        tx_p32x32: p.tx_32x32,
        tx_mode: given.transform.min(4),
        y_mode_prob: p.y_mode,
        uv_mode_prob: p.uv_mode,
        partition_prob: p.partition,
        inter_mode_probs: p.inter_mode,
        intra_inter_prob: p.is_inter,
        comp_inter_prob: p.comp_mode,
        comp_ref_prob: p.comp_ref,
        single_ref_prob: p.single_ref,
        switchable_interp_prob: p.filter,
        nmvc: NmvContext { joints: p.joints, comps: [comp(0), comp(1)] },
        reference_mode: given.references.min(2),
        ..FrameContext::defaults()
    };
    if context.reference_mode != 0 {
        setup_compound_reference_mode(&mut context, &h.ref_sign_bias);
    }
    let units = (h.width as usize).div_ceil(8) * (h.height as usize).div_ceil(8);
    let motion = carried.motion.clone().filter(|m| m.len() == units);
    let segments = carried.segments.clone().filter(|m| m.len() == units);
    let frames = given.frames.map(|f| f.map(|f| f.0));
    let uses_motion = given.uses_motion && motion.is_some();
    // As in the usual decoder: broken data can lead anywhere, and only this frame is lost.
    let decoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (before, tiles) = (FrameContext::defaults(), given.tiles);
        decode_frame(h, tiles, &frames, &before, false, motion, uses_motion, segments, None, Some(context))
    }));
    let (frame, _, motion, segments) = decoded.map_err(|_| Error::invalid("vp9: decode aborted on malformed input"))??;
    carried.motion = Some(motion);
    if h.seg_enabled {
        carried.segments = Some(segments);
    } else if h.key_frame || h.intra_only || h.error_resilient {
        carried.segments = None;
    }
    Ok(Pixels(Arc::new(frame)))
}

/// Forgets what was carried over, as key frames and others that stand for themselves do.
impl Carried {
    pub fn forget_segments(&mut self) {
        self.segments = None;
    }
}

/// What a driver would hand over for a frame, for tests.
#[doc(hidden)]
pub struct Read {
    pub header: FrameHeader,
    pub probabilities: Probabilities,
    pub transform: usize,
    pub references: usize,
    /// Where the tiles start.
    pub start: usize,
}

impl crate::Vp9Decoder {
    /// Reads the headers of the frame that will be decoded next, without decoding it.
    #[doc(hidden)]
    pub fn read_ahead(&self, data: &[u8]) -> Result<Read> {
        let mut h = crate::parse_uncompressed_header(&mut crate::BitReader::new(data), &self.ref_dims())?;
        let is_new = h.key_frame || h.intra_only || h.error_resilient;
        let (ref_deltas, mode_deltas) = if is_new { ([1, 0, -1, -1], [0; 2]) } else { (self.lf_ref_deltas, self.lf_mode_deltas) };
        let keep = |is_new: bool, new: i32, old: i32| if is_new { new } else { old };
        h.lf_ref_deltas = std::array::from_fn(|i| keep(h.lf_ref_delta_updated[i], h.lf_ref_deltas[i], ref_deltas[i]));
        h.lf_mode_deltas = std::array::from_fn(|i| keep(h.lf_mode_delta_updated[i], h.lf_mode_deltas[i], mode_deltas[i]));
        if !h.seg_update_data && !(h.key_frame || h.intra_only) {
            h.seg_feature_enabled = self.seg_feature_enabled;
            h.seg_feature_data = self.seg_feature_data;
            h.seg_abs_delta = self.seg_abs_delta;
        }
        let context = if is_new { FrameContext::defaults() } else { self.frame_contexts[h.frame_context_idx as usize].clone() };
        let start = h.uncompressed_bytes + h.header_size as usize;
        let headers = data.get(h.uncompressed_bytes..start).ok_or(Error::Eof)?;
        let c = crate::decode::parse_compressed_header(headers, &h, &context)?;
        let both = |f: fn(&NmvComp) -> u8| [f(&c.nmvc.comps[0]), f(&c.nmvc.comps[1])];
        let probabilities = Probabilities {
            coefficients: c.coef_probs,
            skip: c.skip_probs,
            tx_8x8: c.tx_p8x8,
            tx_16x16: c.tx_p16x16,
            tx_32x32: c.tx_p32x32,
            y_mode: c.y_mode_prob,
            uv_mode: c.uv_mode_prob,
            partition: c.partition_prob,
            inter_mode: c.inter_mode_probs,
            is_inter: c.intra_inter_prob,
            comp_mode: c.comp_inter_prob,
            comp_ref: c.comp_ref_prob,
            single_ref: c.single_ref_prob,
            filter: c.switchable_interp_prob,
            joints: c.nmvc.joints,
            sign: both(|c| c.sign),
            classes: [c.nmvc.comps[0].classes, c.nmvc.comps[1].classes],
            class0: both(|c| c.class0[0]),
            bits: [c.nmvc.comps[0].bits, c.nmvc.comps[1].bits],
            class0_fraction: [c.nmvc.comps[0].class0_fp, c.nmvc.comps[1].class0_fp],
            fraction: [c.nmvc.comps[0].fp, c.nmvc.comps[1].fp],
            class0_high: both(|c| c.class0_hp),
            high: both(|c| c.hp),
        };
        Ok(Read { header: h, probabilities, transform: c.tx_mode, references: c.reference_mode, start })
    }
}
