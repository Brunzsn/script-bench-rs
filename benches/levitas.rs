mod common;

use criterion::{criterion_group, criterion_main, Criterion};

use script_bench::levitas::{LevitasEngine, LevitasInterop};

fn benchmark(c: &mut Criterion) {
    script_bench::harness::run_cases::<LevitasEngine>(|name, func| {
        c.bench_function(name, |b| b.iter(|| func()));
    })
    .unwrap();
    script_bench::interop::run_interop_cases::<LevitasInterop>(|name, func| {
        c.bench_function(name, |b| b.iter(|| func()));
    })
    .unwrap();
}

criterion_group! {
    name = benches;
    config = common::config();
    targets = benchmark,
}

criterion_main!(benches);