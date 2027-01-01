//! Added for Renegade: tells the program the finished code of shaders, so that it can give it back at a later start, instead
//! of the text that it was made from. Everything happens on the thread that builds the pipeline.

use std::{cell::RefCell, vec::Vec};

type Code = (naga::ShaderStage, Vec<u8>);

thread_local! {
    static SEEN: RefCell<Option<Vec<Code>>> = const { RefCell::new(None) };
}

/// Collects the code of all shaders that this thread makes from now on.
pub fn watch() {
    SEEN.set(Some(Vec::new()));
}

/// What was made since then.
pub fn take() -> Vec<Code> {
    SEEN.take().unwrap_or_default()
}

pub(crate) fn note(stage: naga::ShaderStage, code: &[u8]) {
    SEEN.with_borrow_mut(|seen| {
        if let Some(seen) = seen {
            seen.push((stage, code.to_vec()));
        }
    });
}
