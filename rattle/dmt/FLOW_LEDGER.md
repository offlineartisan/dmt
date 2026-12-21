# Rattle DSP Flow Ledger — `dmt`

- **Upstream repo:** `https://github.com/pravirkr/dmt` (MIT)
- **Upstream commit SHA:** `2d98ac2fedfc665d8444c9fd36b9112116ee2a4e`
- **Contract:**
  - `FDMT` (`f32`): **Regime B** (`0 ULP` bit-exact IEEE-754 binary32 parity vs upstream CPU tree compiled with `RelWithDebInfo` `-O2 -fno-fast-math`, `DMT_GPU=OFF`, `DMT_ENABLE_NATIVE_ARCH=OFF`, `Exec::cpu(1)`).
  - `DDMT` (`f32`): **Regime B** (`0 ULP` bit-exact IEEE-754 binary32 parity vs upstream scalar ascending active-channel sum).
  - `DDMT` (`u8 -> i32`): **Regime A** (`0 LSB` exact integer parity).

## Stage 1 — Oracle Freeze (`dsp_flow/dmt/oracle/`)
- Driver: `dsp_flow/dmt/oracle/gen_oracle.cpp`
- 19 deterministic SHA-256 fixtures (5 inputs, 14 goldens) verified identical (`0` diff bytes across 2 runs; `sha256sum -c sha256sums.txt` exit `0`):
  - `fdmt_valid_box_64ch` (2 streaming blocks, `66,560` floats/block)
  - `fdmt_valid_nobox_64ch` (2 streaming blocks, `66,560` floats/block)
  - `fdmt_full_box_64ch` (`70,720` floats), `fdmt_roll_box_64ch` (`66,560` floats)
  - `fdmt_valid_box_128ch` (`264,192` floats, 128ch x 2048s x `dt_max=128`)
  - `fdmt_valid_zero_32ch` (`8,448` floats, silence/zero preservation)
  - `ddmt_f32_64ch` (51 DMs, RFI `kill_mask={7,19,42,55}`, 2 streaming blocks `46,920` + `52,224` floats + DM/delay tables)
  - `ddmt_u8_64ch` (51 DMs, RFI `kill_mask={7,19,42,55}`, 2 streaming blocks `46,920` + `52,224` `i32`s)

## Stage 2 — GEDK Pure-Rust Port & Baseline (`dsp_flow/dmt/gedk_app/`)
- Standalone offline crate `dmt_gedk` pinning only `gedk` (`default-features = false`), zero crates.io dependencies.
- `cargo test --offline --release -- --nocapture`: `4 passed; 0 failed` (`0` warnings in `dmt_gedk`, `0 ULP` / `0 LSB`, `0` NaN/Inf across all 14 golden files).
- Untouched baseline snapshot saved at `dsp_flow/dmt/gedk_app/orig_snapshot/dsp.rs`.
- Pinned CPU-0 (`taskset -c 0`) baseline floor (`bench_dmt`):
  - `fdmt_valid_box_64ch_2blk`: median `213.28 us`
  - `fdmt_valid_box_128ch`: median `444.70 us`
  - `ddmt_f32_64ch_2blk`: median `754.87 us`
  - `ddmt_u8_64ch_2blk`: median `767.96 us`
  - `end_to_end_sum`: median `2180.81 us`

## Stage 3 — Proved Rattle Baseline (`prototypes/dmt/base/`)
- **Status:** `done` (`#![total]`, `proved = True`, 0 forbidden tokens; `//dmt/base:dmt_base_test` PASSED).
- **Mechanized proofs:** `DmtTheorems.antt` (`box_weight_unity`, `box_weight_pos`, `fdmt_offset_add_linear_q`, `ring_wrap_bounds`, `ddmt_sum_nonneg`/`upper_bound`/`append`/`swap`).

## Stage 4 — Proved Rattle Optimization (`prototypes/dmt/opt/` & bridge)
- **Status:** `done` (`#![total]`, `proved = True`, 0 forbidden tokens; `//dmt/opt:dmt_opt_test` PASSED; `libdmt_rattle.so` built with `o3 = True, whole_program = True`, `-fuse-ld=bfd`).
- **Optimizations proved:** `f32x8` `fdmt_add_slices_opt`, `box_block4_f32x8` (`0 ULP` non-FMA), `ddmt_delay_sum_f32_opt`, `vpmovzxbw`+`vpaddw`+`vpmovzxwd` `ddmt_delay_sum_u8_opt` (`0 LSB`).
- **Planted bugs rejected & restored:** 3/3 semantic bugs rejected (`fdmt_add_slices_base` `add32 -> mul32`, `box_step_f32x8` wrong var, `widen_add_u8x16_u16x16` constant `+1`).
- **`objdump -d` audit:** `0` `ud2` across all 6 hot kernels (`ddmt_delay_sum_u8_opt`: `156` `%ymm`, `fdmt_offset_add_valid_opt`: `132` `%ymm`, `fdmt_box_extend4_opt`: `70` `%ymm`).

## Stage 5 — Backport & 3-Way Benchmark (`dsp_flow/dmt/bench/`)
- **Status:** `done` (zero-`unsafe` pure-Rust backport in `gedk_app/src/dsp.rs`, `0` warnings, `4/4` tests pass at `0 ULP` / `0 LSB`).
- **15-round pinned CPU-0 medians (`bench/{timings.csv,run.json}`):**
  - `ddmt_u8_64ch_2blk`: `414.45 -> 93.73 us` (**`4.42×`** Rattle) / `154.20 us` (**`2.69×`** backport, `81.1%` capture)
  - `ddmt_f32_64ch_2blk`: `444.30 -> 256.15 us` (**`1.73×`** Rattle) / `317.70 us` (**`1.40×`** backport, `67.3%` capture)
  - `fdmt_valid_box_64ch_2blk`: `149.77 -> 123.78 us` (**`1.21×`** Rattle) / `132.65 us` (**`1.13×`** backport, `65.9%` capture)
  - `end_to_end_sum`: `1330.91 -> 744.39 us` (**`1.79×`** Rattle) / `898.41 us` (**`1.48×`** backport, `73.7%` capture)

## Stage 6 — Final Check
- **Status:** `done` (`./dsp_flow/dmt/check` exited `0`, verified by lead audit).
