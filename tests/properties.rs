#[path = "support/boundaries.rs"]
mod boundaries;
use boundaries::BoundaryHarness;
use proptest::prelude::*;
use proptest::test_runner::{Config, FileFailurePersistence, RngSeed};
fn configuration() -> Config {
    Config {
        cases: 128,
        rng_seed: RngSeed::Fixed(202610),
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "tests/corpus/proptest-regressions.txt",
        ))),
        ..Default::default()
    }
}
#[test]
fn generated_boundary_inputs_never_become_internal_server_errors_or_escape_resource_limits() {
    let harness = BoundaryHarness::new();
    proptest!(configuration(),|(data in proptest::collection::vec(any::<u8>(),1..2048))|{harness.exercise(&data);});
}
#[test]
fn encoded_utf8_captures_decode_exactly_once() {
    let harness = BoundaryHarness::new();
    let characters = vec!['a', 'Z', '0', ' ', '+', '%', '雪', '🙂', 'é', '-', '_'];
    proptest!(configuration(),|(characters in proptest::collection::vec(proptest::sample::select(characters.clone()),1..64))|{
        let value:String=characters.into_iter().collect();prop_assert_eq!(harness.capture(&value),value);
    });
}
#[test]
fn deterministic_regression_seeds_are_shared_with_the_native_fuzzer() {
    let harness = BoundaryHarness::new();
    for seed in [
        include_bytes!("../fuzz/seeds/boundaries/json-duplicate").as_slice(),
        include_bytes!("../fuzz/seeds/boundaries/malformed-path").as_slice(),
        include_bytes!("../fuzz/seeds/boundaries/media-quality").as_slice(),
        include_bytes!("../fuzz/seeds/boundaries/multipart-incomplete").as_slice(),
        include_bytes!("../fuzz/seeds/boundaries/protected-token").as_slice(),
        include_bytes!("../fuzz/seeds/boundaries/proxy-quoted-ipv6").as_slice(),
    ] {
        harness.exercise(seed);
    }
}
