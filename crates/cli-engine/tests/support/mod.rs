//! Fixed corpus and shrinking budget for CLI engine properties.
use proptest::test_runner::{Config, FileFailurePersistence, RngAlgorithm, RngSeed, TestRunner};

pub fn runner(name: &'static str, seed: u64) -> TestRunner {
    let file = std::env::temp_dir().join(format!("roci-property-{name}.regressions"));
    let path = Box::leak(file.to_string_lossy().into_owned().into_boxed_str());
    TestRunner::new(Config {
        cases: 256,
        max_local_rejects: 1024,
        max_global_rejects: 256,
        max_flat_map_regens: 1024,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(path))),
        test_name: Some(name),
        max_shrink_time: 5000,
        max_shrink_iters: 1024,
        max_default_size_range: 100,
        verbose: 0,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(seed),
        ..Config::default()
    })
}
