//! Added for Renegade: lets the program keep compiled shaders, as the compilers of DirectX take long and have no memory.

use std::sync::{Arc, PoisonError, RwLock};

/// Where compiled shaders are kept. The same source, entry point and stage always lead to the same code.
pub trait Kept: Send + Sync {
    fn get(&self, source: &str, entry: &str, stage: &str) -> Option<Vec<u8>>;
    fn add(&self, source: &str, entry: &str, stage: &str, code: &[u8]);
}

static KEPT: RwLock<Option<Arc<dyn Kept>>> = RwLock::new(None);

/// Counts for all devices from now on.
pub fn keep_shaders(kept: Option<Arc<dyn Kept>>) {
    *KEPT.write().unwrap_or_else(PoisonError::into_inner) = kept;
}

pub(super) fn kept() -> Option<Arc<dyn Kept>> {
    KEPT.read().unwrap_or_else(PoisonError::into_inner).clone()
}
