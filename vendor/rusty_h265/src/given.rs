//! Added by Renegade: references that are known without reading them from the slice header.
//!
//! What a console hands to its decoder has no reference picture sets of the sequence, which slice headers point into. It
//! says how many bits of the header are about references, and which pictures those are.

use std::sync::Arc;

use crate::frame::Picture;
use crate::ps::ShortTermRps;
use crate::Decoder;

#[derive(Debug, Clone, Default)]
pub struct GivenReferences {
    /// The place of the picture in the order of showing.
    pub poc: i32,
    /// From behind the slice type to behind the long-term references, in bits.
    pub skip: u32,
    pub short_term: ShortTermRps,
    /// How far before the current picture each long-term one is, and whether it is used.
    pub long_term: Vec<(i32, bool)>,
}

impl Decoder {
    /// The references of the pictures that follow. Without them, they are read as usual.
    pub fn give_references(&mut self, references: Option<GivenReferences>) {
        self.given = references;
    }

    /// Finishes the picture whose slices were all pushed, without waiting for the next one, and returns it.
    pub fn finish(&mut self) -> Option<Arc<Picture>> {
        self.cur.as_ref()?;
        self.finish_picture();
        self.output.clear();
        self.dpb.last().map(|e| e.pic.clone())
    }
}
