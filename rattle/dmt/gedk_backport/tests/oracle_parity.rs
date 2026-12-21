use std::path::PathBuf;

use dmt_gedk::dsp::{DdmtF32Engine, DdmtPlan, DdmtU8Engine, FdmtEngine, FdmtMode, FdmtPlan};
use dmt_gedk::ui::DmtView;

fn oracle_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../oracle")
}

fn read_f32(rel: &str) -> Vec<f32> {
    let bytes = std::fs::read(oracle_dir().join(rel)).expect("read oracle f32");
    assert_eq!(bytes.len() % 4, 0);
    bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn read_i32(rel: &str) -> Vec<i32> {
    let bytes = std::fs::read(oracle_dir().join(rel)).expect("read oracle i32");
    assert_eq!(bytes.len() % 4, 0);
    bytes
        .chunks_exact(4)
        .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn read_u64(rel: &str) -> Vec<u64> {
    let bytes = std::fs::read(oracle_dir().join(rel)).expect("read oracle u64");
    assert_eq!(bytes.len() % 8, 0);
    bytes
        .chunks_exact(8)
        .map(|c| u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
        .collect()
}

fn read_u8(rel: &str) -> Vec<u8> {
    std::fs::read(oracle_dir().join(rel)).expect("read oracle u8")
}

fn assert_f32_exact(name: &str, got: &[f32], want: &[f32]) {
    assert_eq!(got.len(), want.len(), "{name}: length mismatch");
    let mut max_ulp: u32 = 0;
    let mut max_abs: f32 = 0.0;
    let mut non_finite = 0usize;
    let mut mismatches = 0usize;
    for (&g, &w) in got.iter().zip(want.iter()) {
        if !g.is_finite() {
            non_finite += 1;
        }
        let abs = (g - w).abs();
        if abs > max_abs {
            max_abs = abs;
        }
        let gb = g.to_bits();
        let wb = w.to_bits();
        if gb != wb {
            mismatches += 1;
            let ulp = if (gb >> 31) == (wb >> 31) {
                gb.abs_diff(wb)
            } else {
                (gb & 0x7fff_ffff).saturating_add(wb & 0x7fff_ffff)
            };
            if ulp > max_ulp {
                max_ulp = ulp;
            }
        }
    }
    eprintln!(
        "[{name}] len={} max_abs={max_abs:.3e} max_ulp={max_ulp} mismatches={mismatches} non_finite={non_finite}",
        got.len()
    );
    assert_eq!(non_finite, 0, "{name}: non-finite values");
    assert_eq!(mismatches, 0, "{name}: expected 0 ULP bit-exact parity");
}

#[test]
fn ui_anchor_constructs() {
    let v = DmtView::new("DMT", 64, 65, 12.5);
    assert_eq!(v.nchans, 64);
    assert_eq!(v.ndms, 65);
}

#[test]
fn fdmt_valid_box_and_nobox_64ch_streaming() {
    let wf0 = read_f32("inputs/wf_64x1024_b0.bin");
    let wf1 = read_f32("inputs/wf_64x1024_b1.bin");

    // Box smearing = true
    let plan = FdmtPlan::new(1200.0, 1500.0, 64, 1024, 0.001, 64, 0, 1, FdmtMode::Valid);
    let mut eng = FdmtEngine::new(plan, true);
    let mut out0 = vec![0.0f32; eng.plan.dmt_size()];
    let mut out1 = vec![0.0f32; eng.plan.dmt_size()];
    eng.execute(&wf0, &mut out0);
    eng.execute(&wf1, &mut out1);
    assert_f32_exact(
        "fdmt_valid_box_64ch_b0",
        &out0,
        &read_f32("golden/fdmt_valid_box_64ch_b0.bin"),
    );
    assert_f32_exact(
        "fdmt_valid_box_64ch_b1",
        &out1,
        &read_f32("golden/fdmt_valid_box_64ch_b1.bin"),
    );

    // Box smearing = false
    let plan2 = FdmtPlan::new(1200.0, 1500.0, 64, 1024, 0.001, 64, 0, 1, FdmtMode::Valid);
    let mut eng2 = FdmtEngine::new(plan2, false);
    let mut nb0 = vec![0.0f32; eng2.plan.dmt_size()];
    let mut nb1 = vec![0.0f32; eng2.plan.dmt_size()];
    eng2.execute(&wf0, &mut nb0);
    eng2.execute(&wf1, &mut nb1);
    assert_f32_exact(
        "fdmt_valid_nobox_64ch_b0",
        &nb0,
        &read_f32("golden/fdmt_valid_nobox_64ch_b0.bin"),
    );
    assert_f32_exact(
        "fdmt_valid_nobox_64ch_b1",
        &nb1,
        &read_f32("golden/fdmt_valid_nobox_64ch_b1.bin"),
    );
}

#[test]
fn fdmt_full_roll_128ch_and_zero() {
    let wf0 = read_f32("inputs/wf_64x1024_b0.bin");

    // Full mode
    let plan_full = FdmtPlan::new(1200.0, 1500.0, 64, 1024, 0.001, 64, 0, 1, FdmtMode::Full);
    let mut eng_full = FdmtEngine::new(plan_full, true);
    let mut out_full = vec![0.0f32; eng_full.plan.dmt_size()];
    eng_full.execute(&wf0, &mut out_full);
    assert_f32_exact(
        "fdmt_full_box_64ch",
        &out_full,
        &read_f32("golden/fdmt_full_box_64ch.bin"),
    );

    // Roll mode
    let plan_roll = FdmtPlan::new(1200.0, 1500.0, 64, 1024, 0.001, 64, 0, 1, FdmtMode::Roll);
    let mut eng_roll = FdmtEngine::new(plan_roll, true);
    let mut out_roll = vec![0.0f32; eng_roll.plan.dmt_size()];
    eng_roll.execute(&wf0, &mut out_roll);
    assert_f32_exact(
        "fdmt_roll_box_64ch",
        &out_roll,
        &read_f32("golden/fdmt_roll_box_64ch.bin"),
    );

    // 128ch x 2048s x dt_max=128
    let wf128 = read_f32("inputs/wf_128x2048.bin");
    let plan_128 = FdmtPlan::new(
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
    let mut eng_128 = FdmtEngine::new(plan_128, true);
    let mut out_128 = vec![0.0f32; eng_128.plan.dmt_size()];
    eng_128.execute(&wf128, &mut out_128);
    assert_f32_exact(
        "fdmt_valid_box_128ch",
        &out_128,
        &read_f32("golden/fdmt_valid_box_128ch.bin"),
    );

    // Silence / zero
    let wf_zero = vec![0.0f32; 32 * 256];
    let plan_z = FdmtPlan::new(1200.0, 1500.0, 32, 256, 0.001, 32, 0, 1, FdmtMode::Valid);
    let mut eng_z = FdmtEngine::new(plan_z, true);
    let mut out_z = vec![1.0f32; eng_z.plan.dmt_size()];
    eng_z.execute(&wf_zero, &mut out_z);
    assert_f32_exact(
        "fdmt_valid_zero_32ch",
        &out_z,
        &read_f32("golden/fdmt_valid_zero_32ch.bin"),
    );
}

#[test]
fn ddmt_f32_and_u8_64ch_streaming() {
    let mut kill_mask = vec![1u8; 64];
    kill_mask[7] = 0;
    kill_mask[19] = 0;
    kill_mask[42] = 0;
    kill_mask[55] = 0;

    let plan = DdmtPlan::new_linear(1200.0, 1500.0, 64, 0.001, 100.0, 2.0, 0.0, &kill_mask, None);
    let want_dms = read_f32("golden/ddmt_f32_64ch_dms.bin");
    assert_f32_exact("ddmt_dms", &plan.dm_arr, &want_dms);

    let want_delays = read_u64("golden/ddmt_f32_64ch_delays.bin");
    let got_delays: Vec<u64> = plan.delay_table.iter().map(|&d| d as u64).collect();
    assert_eq!(got_delays, want_delays, "ddmt delay table mismatch");

    // f32 DDMT streaming
    let wf0 = read_f32("inputs/wf_64x1024_b0.bin");
    let wf1 = read_f32("inputs/wf_64x1024_b1.bin");
    let mut eng_f32 = DdmtF32Engine::new(plan.clone());
    let n0 = eng_f32.output_nsamps(1024);
    let mut out0 = vec![0.0f32; plan.ndms() * n0];
    eng_f32.execute(&wf0, &mut out0);
    let n1 = eng_f32.output_nsamps(1024);
    let mut out1 = vec![0.0f32; plan.ndms() * n1];
    eng_f32.execute(&wf1, &mut out1);
    assert_f32_exact(
        "ddmt_f32_64ch_b0",
        &out0,
        &read_f32("golden/ddmt_f32_64ch_b0.bin"),
    );
    assert_f32_exact(
        "ddmt_f32_64ch_b1",
        &out1,
        &read_f32("golden/ddmt_f32_64ch_b1.bin"),
    );

    // u8 -> i32 DDMT streaming (Regime A exact integer)
    let wfu0 = read_u8("inputs/wf_u8_64x1024_b0.bin");
    let wfu1 = read_u8("inputs/wf_u8_64x1024_b1.bin");
    let mut eng_u8 = DdmtU8Engine::new(plan.clone());
    let u0_n = eng_u8.output_nsamps(1024);
    let mut uout0 = vec![0i32; plan.ndms() * u0_n];
    eng_u8.execute(&wfu0, 1024, &mut uout0);
    let u1_n = eng_u8.output_nsamps(1024);
    let mut uout1 = vec![0i32; plan.ndms() * u1_n];
    eng_u8.execute(&wfu1, 1024, &mut uout1);
    assert_eq!(
        uout0,
        read_i32("golden/ddmt_u8_64ch_b0.bin"),
        "ddmt_u8_64ch_b0 mismatch"
    );
    assert_eq!(
        uout1,
        read_i32("golden/ddmt_u8_64ch_b1.bin"),
        "ddmt_u8_64ch_b1 mismatch"
    );
    eprintln!(
        "[ddmt_u8_64ch] b0={} b1={} EXACT 0 LSB",
        uout0.len(),
        uout1.len()
    );
}
