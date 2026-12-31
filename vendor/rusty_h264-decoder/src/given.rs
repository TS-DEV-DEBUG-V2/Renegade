//! Added by Renegade: an outside list of the references that are still there.
//!
//! What a console hands to its decoder has no `max_num_ref_frames`. It lists the references of every picture instead, so
//! what is not in that list has left the window.

use crate::Decoder;

impl Decoder {
    /// Drops all references but some. Short-term ones are given to `keep` by their `frame_num` and `false`, long-term ones
    /// by their index and `true`. Call it between pictures.
    pub fn keep_references(&mut self, keep: impl Fn(u32, bool) -> bool) {
        self.retire_retain(|r| if r.is_long_term() { keep(r.lt_idx(), true) } else { keep(r.frame_num, false) });
    }
}
