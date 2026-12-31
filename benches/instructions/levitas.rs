mod common;

use gungraun::prelude::*;
use script_bench::levitas::LevitasEngine;

fn setup(_: u32) -> LevitasEngine {
    common::setup::<LevitasEngine>()
}

#[library_benchmark(setup = setup)]
#[bench::sort(0)]
fn sort_userdata(mut engine: LevitasEngine) {
    common::run(&mut engine);
}

library_benchmark_group!(
    name = levitas_group,
    benchmarks = sort_userdata
);

main!(library_benchmark_groups = levitas_group);