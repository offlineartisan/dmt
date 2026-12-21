//! Pure-Rust port of `pravirkr/dmt` CPU dedispersion core:
//! - `FdmtPlan` + `FdmtEngine`: Fast Dispersion Measure Transform (`valid`, `full`, `roll`;
//!   with and without dyadic box smearing; cross-block ring-buffer streaming history).
//! - `DdmtPlan` + `DdmtF32Engine` + `DdmtU8Engine`: Direct (brute-force) delay-and-sum
//!   incoherent dedispersion for `f32` (Regime B) and packed `u8 -> i32` (Regime A), with
//!   RFI `kill_mask` and cross-block overlap-save history.

pub const K_DISP_COEFF: f64 = -2.0;
pub const K_DISP_CONST: f64 = 1.0 / 2.41e-4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FdmtMode {
    Full,
    Valid,
    Roll,
}

#[derive(Clone, Debug)]
pub struct FdmtCoord {
    pub i_sub: usize,
    pub i_dt: usize,
    pub nsamps: usize,
    pub buf_offset: usize,
    pub i_coord_tail: usize,
    pub i_coord_head: usize, // usize::MAX for copy op
    pub delay: usize,
    pub tail_buf_offset: usize,
    pub tail_nsamps: usize,
    pub head_buf_offset: usize,
    pub head_nsamps: usize,
    pub hist_offset: usize,
}

#[derive(Clone, Debug)]
pub struct FdmtCoordGrid {
    pub dt_grid: Vec<isize>,
    pub ndt: usize,
    pub coord_offset: usize,
    pub f_start: f32,
    pub f_end: f32,
    pub chan_begin: usize,
    pub chan_end: usize,
}

#[derive(Clone, Debug)]
pub struct FdmtShape {
    pub nchans: usize,
    pub ndt_min: usize,
    pub ndt_max: usize,
    pub ncoords: usize,
    pub nsamps: usize,
    pub nelements: usize,
    pub dt_max: usize,
}

#[derive(Clone, Debug)]
struct TreeNode {
    chan_begin: usize,
    chan_end: usize,
    tail: usize,
    head: usize, // usize::MAX for single-channel copy
}

#[derive(Clone, Debug)]
pub struct FdmtPlan {
    pub f_min: f32,
    pub f_max: f32,
    pub nchans: usize,
    pub nsamps: usize,
    pub tsamp: f32,
    pub dt_min: isize,
    pub dt_max: isize,
    pub dt_step: usize,
    pub mode: FdmtMode,
    pub df: f32,
    pub niters: usize,
    pub state_shape: Vec<FdmtShape>,
    pub grids: Vec<Vec<FdmtCoordGrid>>,
    pub coordinates: Vec<Vec<FdmtCoord>>,
    pub tree_history_size: usize,
    pub buffer_size: usize,
    pub box_weights_f32: Vec<f32>,
}

#[inline]
pub fn cff(f_start: f32, f_end: f32, f_min: f32, f_max: f32) -> f32 {
    let g = |f: f32| (f as f64).powf(K_DISP_COEFF);
    ((g(f_start) - g(f_end)) / (g(f_min) - g(f_max))) as f32
}

#[inline]
pub fn box_fraction_bits(dt0_max: usize) -> usize {
    let mut bits = 0usize;
    while (1usize << bits) < dt0_max + 1 {
        bits += 1;
    }
    bits + 2
}

#[inline]
pub fn box_weight(box_len: usize, bits: usize) -> u32 {
    let own = box_fraction_bits(box_len - 1);
    let weight = ((1usize << own) + (box_len / 2)) / box_len;
    (weight << (bits - own)) as u32
}

fn find_nearest_sorted_idx(arr: &[isize], val: isize) -> usize {
    assert!(!arr.is_empty());
    let mut idx = arr.partition_point(|&x| x < val);
    if idx == arr.len() {
        return arr.len() - 1;
    }
    if idx > 0 {
        let prev = arr[idx - 1];
        let curr = arr[idx];
        if val >= prev && val <= curr && (val - prev) <= (curr - val) {
            idx -= 1;
        }
    }
    idx
}

impl FdmtPlan {
    pub fn new(
        f_min: f32,
        f_max: f32,
        nchans: usize,
        nsamps: usize,
        tsamp: f32,
        dt_max: isize,
        dt_min: isize,
        dt_step: usize,
        mode: FdmtMode,
    ) -> Self {
        assert!(nchans >= 2 && nsamps > 0 && dt_step > 0 && dt_min < dt_max);
        let df = (f_max - f_min) / (nchans as f32);
        let niters = (usize::BITS - (nchans - 1).leading_zeros()) as usize;

        // Step 1: build top-down halving tree
        let mut tree: Vec<Vec<TreeNode>> = vec![Vec::new(); niters + 1];
        tree[niters].push(TreeNode {
            chan_begin: 0,
            chan_end: nchans,
            tail: usize::MAX,
            head: usize::MAX,
        });
        for l in (1..=niters).rev() {
            let mut prev_nodes = Vec::new();
            for node in &mut tree[l] {
                let width = node.chan_end - node.chan_begin;
                node.tail = prev_nodes.len();
                if width >= 2 {
                    let mid = node.chan_begin + (width + 1) / 2;
                    node.head = prev_nodes.len() + 1;
                    prev_nodes.push(TreeNode {
                        chan_begin: node.chan_begin,
                        chan_end: mid,
                        tail: usize::MAX,
                        head: usize::MAX,
                    });
                    prev_nodes.push(TreeNode {
                        chan_begin: mid,
                        chan_end: node.chan_end,
                        tail: usize::MAX,
                        head: usize::MAX,
                    });
                } else {
                    node.head = usize::MAX;
                    prev_nodes.push(TreeNode {
                        chan_begin: node.chan_begin,
                        chan_end: node.chan_end,
                        tail: usize::MAX,
                        head: usize::MAX,
                    });
                }
            }
            tree[l - 1] = prev_nodes;
        }

        let chan_freq = |c: usize| (df * (c as f32)) + f_min;
        let node_freqs = |node: &TreeNode, prev: &[TreeNode]| -> (f32, f32, f32) {
            let f_start = chan_freq(node.chan_begin);
            let tail = &prev[node.tail];
            let f_mid = f_start + (df * ((tail.chan_end - tail.chan_begin) as f32));
            let f_end = f_start + (df * ((node.chan_end - node.chan_begin) as f32));
            (f_start, f_mid, f_end)
        };

        // Step 2: top-down active delay grids
        let mut active_dts: Vec<Vec<Vec<isize>>> = (0..=niters)
            .map(|l| vec![Vec::new(); tree[l].len()])
            .collect();
        {
            let root = &mut active_dts[niters][0];
            let mut dt = dt_min;
            while dt <= dt_max {
                root.push(dt);
                dt += dt_step as isize;
            }
        }
        for l in (1..=niters).rev() {
            let cur_tree = &tree[l];
            let prev_tree = &tree[l - 1];
            let cur_active = active_dts[l].clone();
            let prev_active = &mut active_dts[l - 1];
            for (i_sub, node) in cur_tree.iter().enumerate() {
                let cur_dts = &cur_active[i_sub];
                if cur_dts.is_empty() {
                    continue;
                }
                if node.head == usize::MAX {
                    prev_active[node.tail].extend_from_slice(cur_dts);
                    continue;
                }
                let (f_start, f_mid, f_end) = node_freqs(node, prev_tree);
                let tail_phi = cff(f_start, f_mid, f_start, f_end);
                for &dt in cur_dts {
                    let dt_tail = ((dt as f32) * tail_phi).round_ties_even() as isize;
                    let dt_head = dt - dt_tail;
                    prev_active[node.tail].push(dt_tail);
                    prev_active[node.head].push(dt_head);
                }
            }
            for v in prev_active.iter_mut() {
                v.sort_unstable();
                v.dedup();
            }
        }

        // Step 3: build level-0 plan
        let mut grids: Vec<Vec<FdmtCoordGrid>> = vec![Vec::new(); niters + 1];
        let mut coordinates: Vec<Vec<FdmtCoord>> = vec![Vec::new(); niters + 1];
        let mut state_shape: Vec<FdmtShape> = Vec::with_capacity(niters + 1);

        let mut buf_offset0 = 0usize;
        let mut ncoords0 = 0usize;
        let mut max_dt0 = 0usize;
        for i_sub in 0..nchans {
            let f_start = chan_freq(i_sub);
            let f_end = f_start + df;
            let (min_dt, max_dt) = if !active_dts[0][i_sub].is_empty() {
                (
                    active_dts[0][i_sub][0],
                    *active_dts[0][i_sub].last().unwrap(),
                )
            } else {
                (0, 0)
            };
            max_dt0 = max_dt0
                .max(min_dt.unsigned_abs())
                .max(max_dt.unsigned_abs());
            let dt_sub: Vec<isize> = (min_dt..=max_dt).collect();
            let ndt_sub = dt_sub.len();
            for i_dt in 0..ndt_sub {
                coordinates[0].push(FdmtCoord {
                    i_sub,
                    i_dt,
                    nsamps,
                    buf_offset: buf_offset0,
                    i_coord_tail: usize::MAX,
                    i_coord_head: usize::MAX,
                    delay: usize::MAX,
                    tail_buf_offset: usize::MAX,
                    tail_nsamps: usize::MAX,
                    head_buf_offset: usize::MAX,
                    head_nsamps: usize::MAX,
                    hist_offset: 0,
                });
                buf_offset0 += nsamps;
            }
            grids[0].push(FdmtCoordGrid {
                dt_grid: dt_sub,
                ndt: ndt_sub,
                coord_offset: ncoords0,
                f_start,
                f_end,
                chan_begin: i_sub,
                chan_end: i_sub + 1,
            });
            ncoords0 += ndt_sub;
        }
        let ndt_min0 = grids[0].iter().map(|g| g.ndt).min().unwrap();
        let ndt_max0 = grids[0].iter().map(|g| g.ndt).max().unwrap();
        state_shape.push(FdmtShape {
            nchans,
            ndt_min: ndt_min0,
            ndt_max: ndt_max0,
            ncoords: ncoords0,
            nsamps,
            nelements: ncoords0 * nsamps,
            dt_max: max_dt0,
        });

        // Step 4: build levels 1..=niters
        let mut total_tree_hist = 0usize;
        for i_iter in 1..=niters {
            let nodes = &tree[i_iter];
            let prev_nodes = &tree[i_iter - 1];
            let nsubs = nodes.len();
            let mut dt_max_iter = 0usize;
            for i_sub in 0..nsubs {
                if !active_dts[i_iter][i_sub].is_empty() {
                    let f = active_dts[i_iter][i_sub][0].unsigned_abs();
                    let b = active_dts[i_iter][i_sub].last().unwrap().unsigned_abs();
                    dt_max_iter = dt_max_iter.max(f).max(b);
                }
            }
            let nsamps_iter = nsamps
                + if mode == FdmtMode::Full {
                    dt_max_iter
                } else {
                    0
                };
            let mut buf_offset = 0usize;
            let mut ncoords = 0usize;
            let mut cur_coords = Vec::new();
            let mut cur_grids = Vec::with_capacity(nsubs);

            for i_sub in 0..nsubs {
                let node = &nodes[i_sub];
                let is_copy = node.head == usize::MAX;
                let grids_tail = &grids[i_iter - 1][node.tail];
                let (f_start, f_mid, f_end) = node_freqs(node, prev_nodes);
                let dt_sub = active_dts[i_iter][i_sub].clone();
                let ndt_sub = dt_sub.len();
                let tail_phi = cff(f_start, f_mid, f_start, f_end);

                for (i_dt, &dt) in dt_sub.iter().enumerate() {
                    if is_copy {
                        let i_dt_tail = find_nearest_sorted_idx(&grids_tail.dt_grid, dt);
                        let i_coord_tail = grids_tail.coord_offset + i_dt_tail;
                        let prev_c = &coordinates[i_iter - 1][i_coord_tail];
                        cur_coords.push(FdmtCoord {
                            i_sub,
                            i_dt,
                            nsamps: nsamps_iter,
                            buf_offset,
                            i_coord_tail,
                            i_coord_head: usize::MAX,
                            delay: 0,
                            tail_buf_offset: prev_c.buf_offset,
                            tail_nsamps: prev_c.nsamps,
                            head_buf_offset: usize::MAX,
                            head_nsamps: usize::MAX,
                            hist_offset: 0,
                        });
                    } else {
                        let grids_head = &grids[i_iter - 1][node.head];
                        let dt_tail = ((dt as f32) * tail_phi).round_ties_even() as isize;
                        let dt_head = dt - dt_tail;
                        let i_dt_tail = find_nearest_sorted_idx(&grids_tail.dt_grid, dt_tail);
                        let i_dt_head = find_nearest_sorted_idx(&grids_head.dt_grid, dt_head);
                        let i_coord_tail = grids_tail.coord_offset + i_dt_tail;
                        let i_coord_head = grids_head.coord_offset + i_dt_head;
                        let (delay_shift, tail_offset, tail_n, head_offset, head_n) = if dt >= 0 {
                            let tc = &coordinates[i_iter - 1][i_coord_tail];
                            let hc = &coordinates[i_iter - 1][i_coord_head];
                            (
                                dt_tail as usize,
                                tc.buf_offset,
                                tc.nsamps,
                                hc.buf_offset,
                                hc.nsamps,
                            )
                        } else {
                            let hc = &coordinates[i_iter - 1][i_coord_head];
                            let tc = &coordinates[i_iter - 1][i_coord_tail];
                            (
                                dt_head.unsigned_abs(),
                                hc.buf_offset,
                                hc.nsamps,
                                tc.buf_offset,
                                tc.nsamps,
                            )
                        };
                        let hist_offset = if delay_shift > 0 {
                            let off = total_tree_hist;
                            total_tree_hist += delay_shift;
                            off
                        } else {
                            0
                        };
                        cur_coords.push(FdmtCoord {
                            i_sub,
                            i_dt,
                            nsamps: nsamps_iter,
                            buf_offset,
                            i_coord_tail,
                            i_coord_head,
                            delay: delay_shift,
                            tail_buf_offset: tail_offset,
                            tail_nsamps: tail_n,
                            head_buf_offset: head_offset,
                            head_nsamps: head_n,
                            hist_offset,
                        });
                    }
                    buf_offset += nsamps_iter;
                }
                cur_grids.push(FdmtCoordGrid {
                    dt_grid: dt_sub,
                    ndt: ndt_sub,
                    coord_offset: ncoords,
                    f_start,
                    f_end,
                    chan_begin: node.chan_begin,
                    chan_end: node.chan_end,
                });
                ncoords += ndt_sub;
            }
            let ndt_min = cur_grids.iter().map(|g| g.ndt).min().unwrap();
            let ndt_max = cur_grids.iter().map(|g| g.ndt).max().unwrap();
            state_shape.push(FdmtShape {
                nchans: nsubs,
                ndt_min,
                ndt_max,
                ncoords,
                nsamps: nsamps_iter,
                nelements: ncoords * nsamps_iter,
                dt_max: dt_max_iter,
            });
            grids[i_iter] = cur_grids;
            coordinates[i_iter] = cur_coords;
        }

        let buffer_size = state_shape.iter().map(|s| s.nelements).max().unwrap_or(0);

        // Build level-0 dyadic float box weights
        let frac_bits = box_fraction_bits(max_dt0);
        let w_unit = (2.0f32).powi(-(frac_bits as i32));
        let box_weights_f32: Vec<f32> = (0..=max_dt0)
            .map(|s| (box_weight(s + 1, frac_bits) as f32) * w_unit)
            .collect();

        Self {
            f_min,
            f_max,
            nchans,
            nsamps,
            tsamp,
            dt_min,
            dt_max,
            dt_step,
            mode,
            df,
            niters,
            state_shape,
            grids,
            coordinates,
            tree_history_size: total_tree_hist,
            buffer_size,
            box_weights_f32,
        }
    }

    pub fn dmt_size(&self) -> usize {
        self.state_shape[self.niters].nelements
    }

    pub fn ndms(&self) -> usize {
        self.state_shape[self.niters].ncoords
    }
}

pub struct FdmtEngine {
    pub plan: FdmtPlan,
    pub use_box_smearing: bool,
    state_a: Vec<f32>,
    state_b: Vec<f32>,
    acc_scratch: Vec<f32>,
    input_hist: Vec<f32>,
    tree_hist: Vec<f32>,
    stream_pos: usize,
}

impl FdmtEngine {
    pub fn new(plan: FdmtPlan, use_box_smearing: bool) -> Self {
        let buf_sz = plan.buffer_size;
        let hist0_len = if plan.mode == FdmtMode::Valid {
            plan.nchans * plan.state_shape[0].dt_max
        } else {
            0
        };
        let tree_hist_len = if plan.mode == FdmtMode::Valid {
            plan.tree_history_size
        } else {
            0
        };
        let nsamps = plan.nsamps;
        Self {
            plan,
            use_box_smearing,
            state_a: vec![0.0; buf_sz],
            state_b: vec![0.0; buf_sz],
            acc_scratch: vec![0.0; nsamps],
            input_hist: vec![0.0; hist0_len],
            tree_hist: vec![0.0; tree_hist_len],
            stream_pos: 0,
        }
    }

    pub fn reset_history(&mut self) {
        self.input_hist.fill(0.0);
        self.tree_hist.fill(0.0);
        self.stream_pos = 0;
    }

    pub fn execute(&mut self, waterfall: &[f32], dmt_out: &mut [f32]) {
        let nchans = self.plan.nchans;
        let nsamps = self.plan.nsamps;
        assert_eq!(waterfall.len(), nchans * nsamps);
        assert_eq!(dmt_out.len(), self.plan.dmt_size());

        let mode = self.plan.mode;
        let hist_len = self.plan.state_shape[0].dt_max;

        // Level 0 into state_a
        for i_sub in 0..nchans {
            let wf_sub = &waterfall[i_sub * nsamps..(i_sub + 1) * nsamps];
            let grid = &self.plan.grids[0][i_sub];
            let base_off = grid.coord_offset * nsamps;
            let hist_sub = if mode == FdmtMode::Valid && hist_len > 0 {
                &self.input_hist[i_sub * hist_len..(i_sub + 1) * hist_len]
            } else {
                &[]
            };

            if self.use_box_smearing {
                fdmt_init_subband_box(
                    mode,
                    wf_sub,
                    hist_sub,
                    &mut self.state_a[base_off..base_off + grid.ndt * nsamps],
                    &grid.dt_grid,
                    hist_len,
                    nsamps,
                    &mut self.acc_scratch,
                    &self.plan.box_weights_f32,
                );
            } else {
                for (i_dt, &dt) in grid.dt_grid.iter().enumerate() {
                    let s = dt.unsigned_abs();
                    let row =
                        &mut self.state_a[base_off + i_dt * nsamps..base_off + (i_dt + 1) * nsamps];
                    fdmt_init_row_shift(mode, wf_sub, hist_sub, row, s, hist_len, nsamps);
                }
            }

            if mode == FdmtMode::Valid && hist_len > 0 {
                let h_mut = &mut self.input_hist[i_sub * hist_len..(i_sub + 1) * hist_len];
                advance_history_window(wf_sub, h_mut, nsamps, hist_len);
            }
        }

        // Levels 1..=niters ping-ponging between state_a and state_b,
        // writing the final level directly into `dmt_out` (zero final copy).
        let mut src_is_a = true;
        let niters = self.plan.niters;
        let stream_pos = self.stream_pos;

        for i_iter in 1..=niters {
            let coords = &self.plan.coordinates[i_iter];
            let (src, dst): (&[f32], &mut [f32]) = if i_iter == niters {
                let s = if src_is_a {
                    &self.state_a
                } else {
                    &self.state_b
                };
                (s, dmt_out)
            } else if src_is_a {
                (&self.state_a, &mut self.state_b)
            } else {
                (&self.state_b, &mut self.state_a)
            };

            for coord in coords {
                let out_slice = &mut dst[coord.buf_offset..coord.buf_offset + coord.nsamps];
                if coord.i_coord_head == usize::MAX {
                    let tail_slice =
                        &src[coord.tail_buf_offset..coord.tail_buf_offset + coord.tail_nsamps];
                    out_slice[..coord.tail_nsamps].copy_from_slice(tail_slice);
                    if coord.nsamps > coord.tail_nsamps {
                        out_slice[coord.tail_nsamps..].fill(0.0);
                    }
                } else {
                    let tail_slice =
                        &src[coord.tail_buf_offset..coord.tail_buf_offset + coord.tail_nsamps];
                    let head_slice =
                        &src[coord.head_buf_offset..coord.head_buf_offset + coord.head_nsamps];
                    let hist_slice = if mode == FdmtMode::Valid && coord.delay > 0 {
                        Some(
                            &mut self.tree_hist[coord.hist_offset..coord.hist_offset + coord.delay],
                        )
                    } else {
                        None
                    };
                    fdmt_offset_add(
                        mode,
                        tail_slice,
                        head_slice,
                        out_slice,
                        coord.delay,
                        hist_slice,
                        stream_pos,
                    );
                }
            }
            src_is_a = !src_is_a;
        }

        if mode == FdmtMode::Valid {
            self.stream_pos += nsamps;
        }
    }
}

fn advance_history_window(new_data: &[f32], hist: &mut [f32], nsamps: usize, capacity: usize) {
    if capacity == 0 {
        return;
    }
    if nsamps >= capacity {
        hist.copy_from_slice(&new_data[nsamps - capacity..nsamps]);
    } else {
        hist.copy_within(nsamps..capacity, 0);
        hist[capacity - nsamps..capacity].copy_from_slice(&new_data[..nsamps]);
    }
}

pub fn fdmt_init_row_shift(
    mode: FdmtMode,
    wf_sub: &[f32],
    hist_sub: &[f32],
    row: &mut [f32],
    shift: usize,
    hist_len: usize,
    nsamps: usize,
) {
    if nsamps == 0 {
        return;
    }
    match mode {
        FdmtMode::Valid => {
            let boundary = shift.min(nsamps);
            for i in 0..boundary {
                row[i] = hist_sub[hist_len - shift + i];
            }
            for i in shift..nsamps {
                row[i] = wf_sub[i - shift];
            }
        }
        FdmtMode::Roll => {
            let s = shift % nsamps;
            for i in 0..s {
                row[i] = wf_sub[nsamps - s + i];
            }
            for i in s..nsamps {
                row[i] = wf_sub[i - s];
            }
        }
        FdmtMode::Full => {
            let s = shift.min(nsamps);
            row[..s].fill(0.0);
            for i in s..nsamps {
                row[i] = wf_sub[i - s];
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn fdmt_init_subband_box(
    mode: FdmtMode,
    wf_sub: &[f32],
    hist_sub: &[f32],
    buf_base: &mut [f32],
    dt_grid: &[isize],
    hist_len: usize,
    nsamps: usize,
    acc: &mut [f32],
    weights: &[f32],
) {
    let dt_first = dt_grid[0];
    let dt_last = *dt_grid.last().unwrap();
    let abs_first = dt_first.unsigned_abs();
    let abs_last = dt_last.unsigned_abs();
    let s_lo = if dt_first >= 0 {
        abs_first
    } else if dt_last >= 0 {
        0
    } else {
        abs_first.min(abs_last)
    };
    let s_hi = abs_first.max(abs_last);

    let row_indices = |s: usize| -> (usize, Option<usize>) {
        let ss = s as isize;
        let plus = if ss >= dt_first && ss <= dt_last {
            Some((ss - dt_first) as usize)
        } else {
            None
        };
        let minus = if ss != 0 && -ss >= dt_first && -ss <= dt_last {
            Some((-ss - dt_first) as usize)
        } else {
            None
        };
        match (plus, minus) {
            (Some(p), m) => (p, m),
            (None, Some(m)) => (m, None),
            (None, None) => unreachable!("level-0 dt grids are dense"),
        }
    };

    // Row s_lo
    {
        let (r0, r1) = row_indices(s_lo);
        let w = weights[s_lo];
        let out = &mut buf_base[r0 * nsamps..(r0 + 1) * nsamps];
        if s_lo == 0 {
            if (w - 1.0).abs() == 0.0 {
                acc[..nsamps].copy_from_slice(&wf_sub[..nsamps]);
                out[..nsamps].copy_from_slice(&wf_sub[..nsamps]);
            } else {
                for ((a, o), &v) in acc[..nsamps]
                    .iter_mut()
                    .zip(out[..nsamps].iter_mut())
                    .zip(wf_sub[..nsamps].iter())
                {
                    *a = v;
                    *o = v * w;
                }
            }
        } else {
            acc[..nsamps].copy_from_slice(&wf_sub[..nsamps]);
            for s in 1..=s_lo {
                let nb = s.min(nsamps);
                match mode {
                    FdmtMode::Roll => {
                        let rem = if nsamps > 0 { s % nsamps } else { 0 };
                        for i in 0..nb {
                            let src = if i >= rem { i - rem } else { nsamps - rem + i };
                            acc[i] += wf_sub[src];
                        }
                    }
                    FdmtMode::Valid => {
                        for i in 0..nb {
                            acc[i] += hist_sub[hist_len - s + i];
                        }
                    }
                    FdmtMode::Full => {}
                }
                if s < s_lo {
                    for i in s..nsamps {
                        acc[i] += wf_sub[i - s];
                    }
                } else {
                    for i in 0..nb {
                        out[i] = acc[i] * w;
                    }
                    for i in s..nsamps {
                        acc[i] += wf_sub[i - s];
                        out[i] = acc[i] * w;
                    }
                }
            }
        }
        if let Some(r_dup) = r1 {
            let (src_start, dst_start) = (r0 * nsamps, r_dup * nsamps);
            for i in 0..nsamps {
                buf_base[dst_start + i] = buf_base[src_start + i];
            }
        }
    }

    // Extend s_lo + 1 ..= s_hi using 4-width register-blocked passes (`kBoxBlock = 4`)
    // followed by single-width passes for remaining widths.
    let mut s = s_lo + 1;
    while s + 3 <= s_hi {
        let (r0_0, r1_0) = row_indices(s);
        let (r0_1, r1_1) = row_indices(s + 1);
        let (r0_2, r1_2) = row_indices(s + 2);
        let (r0_3, r1_3) = row_indices(s + 3);
        if r0_1 == r0_0 + 1 && r0_2 == r0_0 + 2 && r0_3 == r0_0 + 3 {
            let ws = [weights[s], weights[s + 1], weights[s + 2], weights[s + 3]];
            let head = (s + 3).min(nsamps);
            let keep_acc = s + 3 < s_hi;
            let (out0, rest1) = buf_base[r0_0 * nsamps..(r0_0 + 4) * nsamps].split_at_mut(nsamps);
            let (out1, rest2) = rest1.split_at_mut(nsamps);
            let (out2, out3) = rest2.split_at_mut(nsamps);
            let outs: [&mut [f32]; 4] = [out0, out1, out2, out3];
            // Prefix samples `0..head` row-by-row (matching upstream kBoxBlock = 4)
            for k in 0..4 {
                let sk = s + k;
                let w = ws[k];
                let out = &mut *outs[k];
                let nb = sk.min(head);
                match mode {
                    FdmtMode::Roll => {
                        let rem = if nsamps > 0 { sk % nsamps } else { 0 };
                        for i in 0..nb {
                            let src = if i >= rem { i - rem } else { nsamps - rem + i };
                            acc[i] += wf_sub[src];
                        }
                    }
                    FdmtMode::Valid => {
                        for i in 0..nb {
                            acc[i] += hist_sub[hist_len - sk + i];
                        }
                    }
                    FdmtMode::Full => {}
                }
                for i in 0..nb {
                    out[i] = acc[i] * w;
                }
                for i in sk..head {
                    acc[i] += wf_sub[i - sk];
                    out[i] = acc[i] * w;
                }
            }
            let [out0, out1, out2, out3] = outs;
            if head < nsamps
                && !crate::rattle_bridge::try_fdmt_box_extend4(
                    wf_sub, acc, out0, out1, out2, out3, s, head, nsamps, ws[0], ws[1], ws[2],
                    ws[3], keep_acc,
                )
            {
                let rem_n = nsamps - head;
                let a_sl = &mut acc[head..nsamps];
                let x0_sl = &wf_sub[head - s..head - s + rem_n];
                let x1_sl = &wf_sub[head - s - 1..head - s - 1 + rem_n];
                let x2_sl = &wf_sub[head - s - 2..head - s - 2 + rem_n];
                let x3_sl = &wf_sub[head - s - 3..head - s - 3 + rem_n];
                let o0_sl = &mut out0[head..nsamps];
                let o1_sl = &mut out1[head..nsamps];
                let o2_sl = &mut out2[head..nsamps];
                let o3_sl = &mut out3[head..nsamps];
                let w0 = ws[0];
                let w1 = ws[1];
                let w2 = ws[2];
                let w3 = ws[3];
                if keep_acc {
                    for i in 0..rem_n {
                        let mut a = a_sl[i];
                        a += x0_sl[i];
                        o0_sl[i] = a * w0;
                        a += x1_sl[i];
                        o1_sl[i] = a * w1;
                        a += x2_sl[i];
                        o2_sl[i] = a * w2;
                        a += x3_sl[i];
                        o3_sl[i] = a * w3;
                        a_sl[i] = a;
                    }
                } else {
                    for i in 0..rem_n {
                        let mut a = a_sl[i];
                        a += x0_sl[i];
                        o0_sl[i] = a * w0;
                        a += x1_sl[i];
                        o1_sl[i] = a * w1;
                        a += x2_sl[i];
                        o2_sl[i] = a * w2;
                        a += x3_sl[i];
                        o3_sl[i] = a * w3;
                    }
                }
            }
            for (r0_k, r1_k) in [(r0_0, r1_0), (r0_1, r1_1), (r0_2, r1_2), (r0_3, r1_3)] {
                if let Some(r_dup) = r1_k {
                    let (src_start, dst_start) = (r0_k * nsamps, r_dup * nsamps);
                    for i in 0..nsamps {
                        buf_base[dst_start + i] = buf_base[src_start + i];
                    }
                }
            }
            s += 4;
            continue;
        }
        break;
    }

    for s in s..=s_hi {
        let (r0, r1) = row_indices(s);
        let w = weights[s];
        let out = &mut buf_base[r0 * nsamps..(r0 + 1) * nsamps];
        let nb = s.min(nsamps);
        match mode {
            FdmtMode::Roll => {
                let rem = if nsamps > 0 { s % nsamps } else { 0 };
                for i in 0..nb {
                    let src = if i >= rem { i - rem } else { nsamps - rem + i };
                    acc[i] += wf_sub[src];
                }
            }
            FdmtMode::Valid => {
                for i in 0..nb {
                    acc[i] += hist_sub[hist_len - s + i];
                }
            }
            FdmtMode::Full => {}
        }
        for i in 0..nb {
            out[i] = acc[i] * w;
        }
        if s < nsamps {
            let rem_n = nsamps - s;
            if !crate::rattle_bridge::try_fdmt_box_extend1(
                &wf_sub[..rem_n],
                &mut acc[s..nsamps],
                &mut out[s..nsamps],
                rem_n,
                w,
            ) {
                for ((a, o), &x) in acc[s..nsamps]
                    .iter_mut()
                    .zip(out[s..nsamps].iter_mut())
                    .zip(wf_sub[..rem_n].iter())
                {
                    *a += x;
                    *o = *a * w;
                }
            }
        }
        if let Some(r_dup) = r1 {
            let (src_start, dst_start) = (r0 * nsamps, r_dup * nsamps);
            for i in 0..nsamps {
                buf_base[dst_start + i] = buf_base[src_start + i];
            }
        }
    }
}

#[inline]
fn fdmt_add_slices_rust(a: &[f32], b: &[f32], out: &mut [f32]) {
    let n = a.len().min(b.len()).min(out.len());
    for ((o, &av), &bv) in out[..n].iter_mut().zip(a[..n].iter()).zip(b[..n].iter()) {
        *o = av + bv;
    }
}

pub fn fdmt_offset_add(
    mode: FdmtMode,
    tail: &[f32],
    head: &[f32],
    out: &mut [f32],
    delay: usize,
    hist: Option<&mut [f32]>,
    stream_pos: usize,
) {
    let n = tail.len();
    match mode {
        FdmtMode::Full => {
            out[..delay].copy_from_slice(&tail[..delay]);
            let nsum = n - delay;
            if !crate::rattle_bridge::try_fdmt_add_slices(
                &tail[delay..delay + nsum],
                &head[..nsum],
                &mut out[delay..delay + nsum],
                nsum,
            ) {
                fdmt_add_slices_rust(
                    &tail[delay..delay + nsum],
                    &head[..nsum],
                    &mut out[delay..delay + nsum],
                );
            }
            let nrest = delay.min(out.len() - n);
            if nrest > 0 {
                out[n..n + nrest].copy_from_slice(&head[nsum..nsum + nrest]);
            }
            let filled = n + nrest;
            if filled < out.len() {
                out[filled..].fill(0.0);
            }
        }
        FdmtMode::Valid => {
            if let Some(h) = hist {
                if crate::rattle_bridge::try_fdmt_offset_add_valid(
                    tail, head, out, h, delay, n, stream_pos,
                ) {
                    return;
                }
                if delay > 0 {
                    let d = delay;
                    let pos = stream_pos % d;
                    let nb = d.min(n);
                    let first = nb.min(d - pos);
                    if n <= d {
                        for j in 0..first {
                            let hv = h[pos + j];
                            h[pos + j] = head[j];
                            out[j] = tail[j] + hv;
                        }
                        for j in first..n {
                            let slot = j - first;
                            let hv = h[slot];
                            h[slot] = head[j];
                            out[j] = tail[j] + hv;
                        }
                        return;
                    }
                    fdmt_add_slices_rust(&tail[..first], &h[pos..pos + first], &mut out[..first]);
                    let second = nb - first;
                    if second > 0 {
                        fdmt_add_slices_rust(&tail[first..nb], &h[..second], &mut out[first..nb]);
                    }
                    let skip = n - nb;
                    let slot0 = (pos + skip) % d;
                    let first2 = nb.min(d - slot0);
                    h[slot0..slot0 + first2].copy_from_slice(&head[skip..skip + first2]);
                    h[0..nb - first2].copy_from_slice(&head[skip + first2..skip + nb]);
                } else {
                    out[..delay].copy_from_slice(&tail[..delay]);
                }
            } else {
                out[..delay].copy_from_slice(&tail[..delay]);
            }
            if delay < n {
                let nsum = n - delay;
                if !crate::rattle_bridge::try_fdmt_add_slices(
                    &tail[delay..delay + nsum],
                    &head[..nsum],
                    &mut out[delay..delay + nsum],
                    nsum,
                ) {
                    fdmt_add_slices_rust(
                        &tail[delay..delay + nsum],
                        &head[..nsum],
                        &mut out[delay..delay + nsum],
                    );
                }
            }
        }
        FdmtMode::Roll => {
            if !crate::rattle_bridge::try_fdmt_add_slices(
                &tail[..delay],
                &head[n - delay..n],
                &mut out[..delay],
                delay,
            ) {
                fdmt_add_slices_rust(&tail[..delay], &head[n - delay..n], &mut out[..delay]);
            }
            let nsum = n - delay;
            if !crate::rattle_bridge::try_fdmt_add_slices(
                &tail[delay..delay + nsum],
                &head[..nsum],
                &mut out[delay..delay + nsum],
                nsum,
            ) {
                fdmt_add_slices_rust(
                    &tail[delay..delay + nsum],
                    &head[..nsum],
                    &mut out[delay..delay + nsum],
                );
            }
        }
    }
}

// ============================================================================
// DDMT: Direct (Brute-Force) Delay-and-Sum Incoherent Dedispersion
// ============================================================================

#[derive(Clone, Debug)]
pub struct DdmtPlan {
    pub f_min: f32,
    pub f_max: f32,
    pub f_ref: f32,
    pub nchans: usize,
    pub tsamp: f32,
    pub dm_arr: Vec<f32>,
    pub delay_table: Vec<usize>,
    pub time_offset: usize,
    pub kill_mask: Vec<u8>,
    pub active_chans: Vec<usize>,
    pub max_delay: usize,
}

#[inline]
fn ddmt_delay_rate(c: usize, f_min: f32, df: f64, tsamp: f32, f_ref: f64) -> f64 {
    let f = (f_min as f64) + (df * ((c as f64) + 0.5));
    let inv_ref = 1.0 / (f_ref * f_ref);
    (K_DISP_CONST / (tsamp as f64)) * ((1.0 / (f * f)) - inv_ref)
}

impl DdmtPlan {
    pub fn new_linear(
        f_min: f32,
        f_max: f32,
        nchans: usize,
        tsamp: f32,
        dm_max: f32,
        dm_step: f32,
        dm_min: f32,
        kill_mask: &[u8],
        f_ref: Option<f32>,
    ) -> Self {
        let steps = (((dm_max as f64) - (dm_min as f64)) / (dm_step as f64)).floor();
        let count = (steps as usize) + 1;
        let mut dm_arr = Vec::with_capacity(count);
        for i in 0..count {
            dm_arr.push(dm_min + ((i as f32) * dm_step));
        }
        Self::new_from_dms(f_min, f_max, nchans, tsamp, dm_arr, kill_mask, f_ref)
    }

    pub fn new_from_dms(
        f_min: f32,
        f_max: f32,
        nchans: usize,
        tsamp: f32,
        dm_arr: Vec<f32>,
        kill_mask: &[u8],
        f_ref: Option<f32>,
    ) -> Self {
        let f_ref_val = f_ref.unwrap_or(f_min);
        let mask: Vec<u8> = if kill_mask.is_empty() {
            vec![1; nchans]
        } else {
            assert_eq!(kill_mask.len(), nchans);
            kill_mask
                .iter()
                .map(|&v| if v == 0 { 0 } else { 1 })
                .collect()
        };
        let active_chans: Vec<usize> = (0..nchans).filter(|&c| mask[c] != 0).collect();

        let df = ((f_max as f64) - (f_min as f64)) / (nchans as f64);
        let f_ref_d = f_ref_val as f64;

        let mut dm_lo = dm_arr[0];
        let mut dm_hi = dm_arr[0];
        for &d in &dm_arr[1..] {
            if d < dm_lo {
                dm_lo = d;
            }
            if d > dm_hi {
                dm_hi = d;
            }
        }
        let top_rate = ddmt_delay_rate(nchans - 1, f_min, df, tsamp, f_ref_d);
        let most_neg = if top_rate < 0.0 {
            (dm_hi as f64) * top_rate
        } else {
            (dm_lo as f64) * top_rate
        };
        let time_offset = (-most_neg).max(0.0).ceil() as usize;

        let rates: Vec<f64> = (0..nchans)
            .map(|c| ddmt_delay_rate(c, f_min, df, tsamp, f_ref_d))
            .collect();
        let ndm = dm_arr.len();
        let mut delay_table = vec![0usize; ndm * nchans];
        let mut max_delay = 0usize;
        for (idm, &dm) in dm_arr.iter().enumerate() {
            let dm_d = dm as f64;
            for c in 0..nchans {
                let total = ((time_offset as f64) + (dm_d * rates[c]).round_ties_even()) as usize;
                delay_table[idm * nchans + c] = total;
                if total > max_delay {
                    max_delay = total;
                }
            }
        }

        Self {
            f_min,
            f_max,
            f_ref: f_ref_val,
            nchans,
            tsamp,
            dm_arr,
            delay_table,
            time_offset,
            kill_mask: mask,
            active_chans,
            max_delay,
        }
    }

    pub fn ndms(&self) -> usize {
        self.dm_arr.len()
    }
}

fn fill_active_offsets(plan: &DdmtPlan, total_stride: usize, offsets: &mut Vec<usize>) {
    let ndm = plan.ndms();
    let nchans = plan.nchans;
    let n_active = plan.active_chans.len();
    offsets.resize(ndm * n_active, 0);
    for idm in 0..ndm {
        let d_row = &plan.delay_table[idm * nchans..(idm + 1) * nchans];
        let o_row = &mut offsets[idm * n_active..(idm + 1) * n_active];
        for (k, &c) in plan.active_chans.iter().enumerate() {
            o_row[k] = c * total_stride + d_row[c];
        }
    }
}

pub struct DdmtF32Engine {
    pub plan: DdmtPlan,
    hist: Vec<f32>,
    hist_len: usize,
    stitched_scratch: Vec<f32>,
    offsets_scratch: Vec<usize>,
    cached_total_stride: usize,
}

impl DdmtF32Engine {
    pub fn new(plan: DdmtPlan) -> Self {
        let cap = plan.nchans * plan.max_delay;
        let off_cap = plan.ndms() * plan.active_chans.len();
        Self {
            plan,
            hist: vec![0.0; cap],
            hist_len: 0,
            stitched_scratch: Vec::new(),
            offsets_scratch: vec![0; off_cap],
            cached_total_stride: 0,
        }
    }

    pub fn reset_history(&mut self) {
        self.hist_len = 0;
    }

    pub fn output_nsamps(&self, input_nsamps: usize) -> usize {
        let total = self.hist_len + input_nsamps;
        total.saturating_sub(self.plan.max_delay)
    }

    pub fn execute(&mut self, waterfall: &[f32], dmt_out: &mut [f32]) {
        let nchans = self.plan.nchans;
        let nsamps = waterfall.len() / nchans;
        assert_eq!(waterfall.len(), nchans * nsamps);
        let n_out = self.output_nsamps(nsamps);
        let ndm = self.plan.ndms();
        assert_eq!(dmt_out.len(), ndm * n_out);

        let a_len = self.hist_len;
        let total = a_len + nsamps;
        let max_delay = self.plan.max_delay;

        if n_out > 0 {
            let need = nchans * total;
            if self.stitched_scratch.len() < need {
                self.stitched_scratch.resize(need, 0.0);
            }
            let stitched = &mut self.stitched_scratch[..need];
            for c in 0..nchans {
                let dst = &mut stitched[c * total..(c + 1) * total];
                if a_len > 0 {
                    dst[..a_len].copy_from_slice(&self.hist[c * max_delay..c * max_delay + a_len]);
                }
                dst[a_len..total].copy_from_slice(&waterfall[c * nsamps..(c + 1) * nsamps]);
            }

            if self.cached_total_stride != total {
                fill_active_offsets(&self.plan, total, &mut self.offsets_scratch);
                self.cached_total_stride = total;
            }

            let n_active = self.plan.active_chans.len();
            if !crate::rattle_bridge::try_ddmt_delay_sum_f32(
                stitched,
                &self.offsets_scratch,
                n_active,
                ndm,
                n_out,
                dmt_out,
            ) {
                ddmt_delay_sum_f32_tiled(
                    stitched,
                    &self.offsets_scratch,
                    n_active,
                    ndm,
                    n_out,
                    dmt_out,
                );
            }

            // Save trailing max_delay samples into history
            if max_delay > 0 {
                let start = total - max_delay;
                for c in 0..nchans {
                    let src = &stitched[c * total + start..c * total + total];
                    self.hist[c * max_delay..(c + 1) * max_delay].copy_from_slice(src);
                }
                self.hist_len = max_delay;
            }
        } else if max_delay > 0 {
            for c in 0..nchans {
                self.hist[c * max_delay + a_len..c * max_delay + a_len + nsamps]
                    .copy_from_slice(&waterfall[c * nsamps..(c + 1) * nsamps]);
            }
            self.hist_len = total;
        }
    }
}

/// Safe pure-Rust backport of the L1d-cache-tiled 64-sample, 32-channel-blocked DDMT `f32`
/// delay-and-sum (`0 ULP` exact left-to-right ascending active-channel order).
pub fn ddmt_delay_sum_f32_tiled(
    stitched: &[f32],
    active_offsets: &[usize],
    n_active: usize,
    ndm: usize,
    n_out: usize,
    dmt_out: &mut [f32],
) {
    if ndm == 0 {
        return;
    }
    if n_active == 0 {
        dmt_out[..ndm * n_out].fill(0.0);
        return;
    }

    let mut t = 0usize;
    while n_out - t >= 64 {
        let mut c0 = 0usize;
        while c0 < n_active {
            let c_end = (c0 + 32).min(n_active);
            for idm in 0..ndm {
                let out_off = idm * n_out + t;
                let off_base = idm * n_active;
                let mut acc = [0.0f32; 64];
                if c0 > 0 {
                    acc.copy_from_slice(&dmt_out[out_off..out_off + 64]);
                }
                for &base_off in &active_offsets[off_base + c0..off_base + c_end] {
                    let src = &stitched[base_off + t..base_off + t + 64];
                    for lane in 0..64 {
                        acc[lane] += src[lane];
                    }
                }
                dmt_out[out_off..out_off + 64].copy_from_slice(&acc);
            }
            c0 = c_end;
        }
        t += 64;
    }

    if t < n_out {
        for idm in 0..ndm {
            let out_base = idm * n_out;
            let off_base = idm * n_active;
            let mut t2 = t;
            while n_out - t2 >= 8 {
                let mut acc = [0.0f32; 8];
                for &base_off in &active_offsets[off_base..off_base + n_active] {
                    let src = &stitched[base_off + t2..base_off + t2 + 8];
                    for lane in 0..8 {
                        acc[lane] += src[lane];
                    }
                }
                dmt_out[out_base + t2..out_base + t2 + 8].copy_from_slice(&acc);
                t2 += 8;
            }
            while t2 < n_out {
                let mut acc = 0.0f32;
                for &base_off in &active_offsets[off_base..off_base + n_active] {
                    acc += stitched[base_off + t2];
                }
                dmt_out[out_base + t2] = acc;
                t2 += 1;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn ddmt_delay_sum_f32(
    stitched: &[f32],
    total_stride: usize,
    delay_table: &[usize],
    active_chans: &[usize],
    nchans: usize,
    ndm: usize,
    n_out: usize,
    dmt_out: &mut [f32],
) {
    let n_active = active_chans.len();
    let mut offsets = vec![0usize; ndm * n_active];
    for idm in 0..ndm {
        let d_row = &delay_table[idm * nchans..(idm + 1) * nchans];
        let o_row = &mut offsets[idm * n_active..(idm + 1) * n_active];
        for (k, &c) in active_chans.iter().enumerate() {
            o_row[k] = c * total_stride + d_row[c];
        }
    }
    ddmt_delay_sum_f32_tiled(stitched, &offsets, n_active, ndm, n_out, dmt_out);
}

pub struct DdmtU8Engine {
    pub plan: DdmtPlan,
    hist: Vec<u8>,
    hist_len: usize,
    stitched_scratch: Vec<u8>,
    offsets_scratch: Vec<usize>,
    cached_total_stride: usize,
}

impl DdmtU8Engine {
    pub fn new(plan: DdmtPlan) -> Self {
        let cap = plan.nchans * plan.max_delay;
        let off_cap = plan.ndms() * plan.active_chans.len();
        Self {
            plan,
            hist: vec![0; cap],
            hist_len: 0,
            stitched_scratch: Vec::new(),
            offsets_scratch: vec![0; off_cap],
            cached_total_stride: 0,
        }
    }

    pub fn reset_history(&mut self) {
        self.hist_len = 0;
    }

    pub fn output_nsamps(&self, input_nsamps: usize) -> usize {
        let total = self.hist_len + input_nsamps;
        total.saturating_sub(self.plan.max_delay)
    }

    pub fn execute(&mut self, waterfall: &[u8], nsamps: usize, dmt_out: &mut [i32]) {
        let nchans = self.plan.nchans;
        assert_eq!(waterfall.len(), nchans * nsamps);
        let n_out = self.output_nsamps(nsamps);
        let ndm = self.plan.ndms();
        assert_eq!(dmt_out.len(), ndm * n_out);

        let a_len = self.hist_len;
        let total = a_len + nsamps;
        let max_delay = self.plan.max_delay;

        if n_out > 0 {
            let need = nchans * total;
            if self.stitched_scratch.len() < need {
                self.stitched_scratch.resize(need, 0);
            }
            let stitched = &mut self.stitched_scratch[..need];
            for c in 0..nchans {
                let dst = &mut stitched[c * total..(c + 1) * total];
                if a_len > 0 {
                    dst[..a_len].copy_from_slice(&self.hist[c * max_delay..c * max_delay + a_len]);
                }
                dst[a_len..total].copy_from_slice(&waterfall[c * nsamps..(c + 1) * nsamps]);
            }

            if self.cached_total_stride != total {
                fill_active_offsets(&self.plan, total, &mut self.offsets_scratch);
                self.cached_total_stride = total;
            }

            let n_active = self.plan.active_chans.len();
            if !crate::rattle_bridge::try_ddmt_delay_sum_u8(
                stitched,
                &self.offsets_scratch,
                n_active,
                ndm,
                n_out,
                dmt_out,
            ) {
                ddmt_delay_sum_u8_tiled(
                    stitched,
                    &self.offsets_scratch,
                    n_active,
                    ndm,
                    n_out,
                    dmt_out,
                );
            }

            if max_delay > 0 {
                let start = total - max_delay;
                for c in 0..nchans {
                    let src = &stitched[c * total + start..c * total + total];
                    self.hist[c * max_delay..(c + 1) * max_delay].copy_from_slice(src);
                }
                self.hist_len = max_delay;
            }
        } else if max_delay > 0 {
            for c in 0..nchans {
                self.hist[c * max_delay + a_len..c * max_delay + a_len + nsamps]
                    .copy_from_slice(&waterfall[c * nsamps..(c + 1) * nsamps]);
            }
            self.hist_len = total;
        }
    }
}

/// Safe pure-Rust backport of the L1d-cache-tiled 64-sample `u8 -> u16 -> i32`
/// (255-channel-blocked) DDMT delay-and-sum (`0 LSB` exact integer parity).
pub fn ddmt_delay_sum_u8_tiled(
    stitched: &[u8],
    active_offsets: &[usize],
    n_active: usize,
    ndm: usize,
    n_out: usize,
    dmt_out: &mut [i32],
) {
    if ndm == 0 {
        return;
    }
    let mut t = 0usize;
    while n_out - t >= 64 {
        for idm in 0..ndm {
            let out_off = idm * n_out + t;
            let off_base = idm * n_active;
            if n_active <= 255 {
                let mut sub = [0u16; 64];
                for &base_off in &active_offsets[off_base..off_base + n_active] {
                    let src = &stitched[base_off + t..base_off + t + 64];
                    for lane in 0..64 {
                        sub[lane] += src[lane] as u16;
                    }
                }
                let out = &mut dmt_out[out_off..out_off + 64];
                for lane in 0..64 {
                    out[lane] = sub[lane] as i32;
                }
            } else {
                let mut acc = [0i32; 64];
                let mut k = 0usize;
                while k < n_active {
                    let blk_end = (k + 255).min(n_active);
                    let mut sub = [0u16; 64];
                    for &base_off in &active_offsets[off_base + k..off_base + blk_end] {
                        let src = &stitched[base_off + t..base_off + t + 64];
                        for lane in 0..64 {
                            sub[lane] += src[lane] as u16;
                        }
                    }
                    for lane in 0..64 {
                        acc[lane] += sub[lane] as i32;
                    }
                    k = blk_end;
                }
                dmt_out[out_off..out_off + 64].copy_from_slice(&acc);
            }
        }
        t += 64;
    }

    if t < n_out {
        for idm in 0..ndm {
            let out_base = idm * n_out;
            let off_base = idm * n_active;
            let mut t2 = t;
            while n_out - t2 >= 8 {
                let mut acc = [0i32; 8];
                for &base_off in &active_offsets[off_base..off_base + n_active] {
                    let src = &stitched[base_off + t2..base_off + t2 + 8];
                    for lane in 0..8 {
                        acc[lane] += src[lane] as i32;
                    }
                }
                dmt_out[out_base + t2..out_base + t2 + 8].copy_from_slice(&acc);
                t2 += 8;
            }
            while t2 < n_out {
                let mut acc = 0i32;
                for &base_off in &active_offsets[off_base..off_base + n_active] {
                    acc += stitched[base_off + t2] as i32;
                }
                dmt_out[out_base + t2] = acc;
                t2 += 1;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn ddmt_delay_sum_u8(
    stitched: &[u8],
    total_stride: usize,
    delay_table: &[usize],
    active_chans: &[usize],
    nchans: usize,
    ndm: usize,
    n_out: usize,
    dmt_out: &mut [i32],
) {
    let n_active = active_chans.len();
    let mut offsets = vec![0usize; ndm * n_active];
    for idm in 0..ndm {
        let d_row = &delay_table[idm * nchans..(idm + 1) * nchans];
        let o_row = &mut offsets[idm * n_active..(idm + 1) * n_active];
        for (k, &c) in active_chans.iter().enumerate() {
            o_row[k] = c * total_stride + d_row[c];
        }
    }
    ddmt_delay_sum_u8_tiled(stitched, &offsets, n_active, ndm, n_out, dmt_out);
}
