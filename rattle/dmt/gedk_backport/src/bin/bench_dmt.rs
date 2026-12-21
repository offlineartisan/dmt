use std::hint::black_box;
use std::path::PathBuf;
use std::time::Instant;

use dmt_gedk::dsp::{DdmtF32Engine, DdmtPlan, DdmtU8Engine, FdmtEngine, FdmtMode, FdmtPlan};

fn oracle_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../oracle")
}

fn read_f32(rel: &str) -> Vec<f32> {
    let bytes = std::fs::read(oracle_dir().join(rel)).expect("read f32");
    bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn read_u8(rel: &str) -> Vec<u8> {
    std::fs::read(oracle_dir().join(rel)).expect("read u8")
}

fn measure<F: FnMut() -> f64>(iters: usize, mut f: F) -> (f64, f64, f64) {
    // warmup
    let mut sink = 0.0;
    for _ in 0..3 {
        sink += f();
    }
    black_box(sink);

    let mut samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let t0 = Instant::now();
        let v = f();
        let dt = t0.elapsed().as_secs_f64() * 1e6;
        black_box(v);
        samples.push(dt);
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let med = samples[samples.len() / 2];
    let p95 = samples[(samples.len() * 95) / 100];
    let mean = samples.iter().sum::<f64>() / (samples.len() as f64);
    (med, p95, mean)
}

fn main() {
    let wf64_0 = read_f32("inputs/wf_64x1024_b0.bin");
    let wf64_1 = read_f32("inputs/wf_64x1024_b1.bin");
    let wf128 = read_f32("inputs/wf_128x2048.bin");
    let wfu8_0 = read_u8("inputs/wf_u8_64x1024_b0.bin");
    let wfu8_1 = read_u8("inputs/wf_u8_64x1024_b1.bin");

    let mut kill_mask = vec![1u8; 64];
    kill_mask[7] = 0;
    kill_mask[19] = 0;
    kill_mask[42] = 0;
    kill_mask[55] = 0;

    // 1. FDMT 64ch x 1024s x dt=64 (box smearing, 2 streaming blocks)
    let plan_fdmt64 = FdmtPlan::new(1200.0, 1500.0, 64, 1024, 0.001, 64, 0, 1, FdmtMode::Valid);
    let mut eng_fdmt64 = FdmtEngine::new(plan_fdmt64, true);
    let mut out_fdmt64 = vec![0.0f32; eng_fdmt64.plan.dmt_size()];
    let (m_f64, p95_f64, _) = measure(40, || {
        eng_fdmt64.reset_history();
        eng_fdmt64.execute(&wf64_0, &mut out_fdmt64);
        eng_fdmt64.execute(&wf64_1, &mut out_fdmt64);
        out_fdmt64[0] as f64
    });

    // 2. FDMT 128ch x 2048s x dt=128 (box smearing)
    let plan_fdmt128 = FdmtPlan::new(
        1100.0,
        1500.0,
        128,
        2048,
        0.0005,
        128,
        0,
        1,
        FdmtMode::Valid,
    );
    let mut eng_fdmt128 = FdmtEngine::new(plan_fdmt128, true);
    let mut out_fdmt128 = vec![0.0f32; eng_fdmt128.plan.dmt_size()];
    let (m_f128, p95_f128, _) = measure(25, || {
        eng_fdmt128.reset_history();
        eng_fdmt128.execute(&wf128, &mut out_fdmt128);
        out_fdmt128[0] as f64
    });

    // 3. DDMT f32 64ch x 1024s x 51 DMs (2 streaming blocks)
    let plan_ddmt =
        DdmtPlan::new_linear(1200.0, 1500.0, 64, 0.001, 100.0, 2.0, 0.0, &kill_mask, None);
    let mut eng_ddmt_f32 = DdmtF32Engine::new(plan_ddmt.clone());
    let n0 = eng_ddmt_f32.output_nsamps(1024);
    let mut out_df0 = vec![0.0f32; plan_ddmt.ndms() * n0];
    let mut out_df1 = vec![0.0f32; plan_ddmt.ndms() * 1024];
    let (m_df32, p95_df32, _) = measure(40, || {
        eng_ddmt_f32.reset_history();
        eng_ddmt_f32.execute(&wf64_0, &mut out_df0);
        eng_ddmt_f32.execute(&wf64_1, &mut out_df1);
        out_df1[0] as f64
    });

    // 4. DDMT u8 -> i32 64ch x 1024s x 51 DMs (2 streaming blocks)
    let mut eng_ddmt_u8 = DdmtU8Engine::new(plan_ddmt.clone());
    let mut out_du0 = vec![0i32; plan_ddmt.ndms() * n0];
    let mut out_du1 = vec![0i32; plan_ddmt.ndms() * 1024];
    let (m_du8, p95_du8, _) = measure(40, || {
        eng_ddmt_u8.reset_history();
        eng_ddmt_u8.execute(&wfu8_0, 1024, &mut out_du0);
        eng_ddmt_u8.execute(&wfu8_1, 1024, &mut out_du1);
        out_du1[0] as f64
    });

    let sum = m_f64 + m_f128 + m_df32 + m_du8;
    println!("fdmt_valid_box_64ch_2blk: median={m_f64:.2} us p95={p95_f64:.2} us");
    println!("fdmt_valid_box_128ch:     median={m_f128:.2} us p95={p95_f128:.2} us");
    println!("ddmt_f32_64ch_2blk:       median={m_df32:.2} us p95={p95_df32:.2} us");
    println!("ddmt_u8_64ch_2blk:        median={m_du8:.2} us p95={p95_du8:.2} us");
    println!("end_to_end_sum:           median={sum:.2} us");
}
