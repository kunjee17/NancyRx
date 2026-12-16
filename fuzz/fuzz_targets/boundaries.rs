#![no_main]
#[path = "../../tests/support/boundaries.rs"]
pub mod boundaries;
use std::sync::OnceLock;
static HARNESS: OnceLock<boundaries::BoundaryHarness> = OnceLock::new();
libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    HARNESS
        .get_or_init(boundaries::BoundaryHarness::new)
        .exercise(data);
});
