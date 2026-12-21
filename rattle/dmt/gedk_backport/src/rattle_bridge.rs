//! C ABI bridge to proved `pravirkr/dmt` Rattle kernels (`libdmt_rattle.so`).
//! All slice arguments are passed as explicit `(ptr, len)` pairs matching Rattle's C ABI.

#[cfg(feature = "rattle")]
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RattleMode {
    Rust,
    Base,
    Opt,
    All,
}

#[cfg(feature = "rattle")]
#[inline]
pub fn mode() -> RattleMode {
    static MODE: OnceLock<RattleMode> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("DMT_RATTLE").as_deref() {
        Ok("rust") => RattleMode::Rust,
        Ok("base") => RattleMode::Base,
        Ok("opt") => RattleMode::Opt,
        Ok("all") | Err(_) => RattleMode::All,
        _ => RattleMode::All,
    })
}

#[cfg(not(feature = "rattle"))]
#[inline(always)]
pub fn mode() -> RattleMode {
    RattleMode::Rust
}

#[cfg(feature = "rattle")]
unsafe extern "C" {
    fn dmt_rattle_fdmt_add_slices_base(
        a_ptr: *const f32,
        a_len: usize,
        b_ptr: *const f32,
        b_len: usize,
        out_ptr: *mut f32,
        out_len: usize,
        n: usize,
    );
    fn dmt_rattle_fdmt_add_slices_opt(
        a_ptr: *const f32,
        a_len: usize,
        b_ptr: *const f32,
        b_len: usize,
        out_ptr: *mut f32,
        out_len: usize,
        n: usize,
    );
    fn dmt_rattle_fdmt_box_extend1_base(
        wf_ptr: *const f32,
        wf_len: usize,
        acc_ptr: *mut f32,
        acc_len: usize,
        out_ptr: *mut f32,
        out_len: usize,
        n: usize,
        w: f32,
    );
    fn dmt_rattle_fdmt_box_extend1_opt(
        wf_ptr: *const f32,
        wf_len: usize,
        acc_ptr: *mut f32,
        acc_len: usize,
        out_ptr: *mut f32,
        out_len: usize,
        n: usize,
        w: f32,
    );
    fn dmt_rattle_fdmt_box_extend4_opt(
        wf_ptr: *const f32,
        wf_len: usize,
        acc_ptr: *mut f32,
        acc_len: usize,
        out0_ptr: *mut f32,
        out0_len: usize,
        out1_ptr: *mut f32,
        out1_len: usize,
        out2_ptr: *mut f32,
        out2_len: usize,
        out3_ptr: *mut f32,
        out3_len: usize,
        s0: usize,
        head: usize,
        nsamps: usize,
        w0: f32,
        w1: f32,
        w2: f32,
        w3: f32,
        keep_acc: usize,
    );
    fn dmt_rattle_fdmt_offset_add_valid_base(
        tail_ptr: *const f32,
        tail_len: usize,
        head_ptr: *const f32,
        head_len: usize,
        out_ptr: *mut f32,
        out_len: usize,
        hist_ptr: *mut f32,
        hist_len: usize,
        delay: usize,
        n: usize,
        stream_pos: usize,
    );
    fn dmt_rattle_fdmt_offset_add_valid_opt(
        tail_ptr: *const f32,
        tail_len: usize,
        head_ptr: *const f32,
        head_len: usize,
        out_ptr: *mut f32,
        out_len: usize,
        hist_ptr: *mut f32,
        hist_len: usize,
        delay: usize,
        n: usize,
        stream_pos: usize,
    );
    fn dmt_rattle_ddmt_delay_sum_f32_base(
        stitched_ptr: *const f32,
        stitched_len: usize,
        offsets_ptr: *const usize,
        offsets_len: usize,
        n_active: usize,
        ndm: usize,
        n_out: usize,
        out_ptr: *mut f32,
        out_len: usize,
    );
    fn dmt_rattle_ddmt_delay_sum_f32_opt(
        stitched_ptr: *const f32,
        stitched_len: usize,
        offsets_ptr: *const usize,
        offsets_len: usize,
        n_active: usize,
        ndm: usize,
        n_out: usize,
        out_ptr: *mut f32,
        out_len: usize,
    );
    fn dmt_rattle_ddmt_delay_sum_u8_base(
        stitched_ptr: *const u8,
        stitched_len: usize,
        offsets_ptr: *const usize,
        offsets_len: usize,
        n_active: usize,
        ndm: usize,
        n_out: usize,
        out_ptr: *mut i32,
        out_len: usize,
    );
    fn dmt_rattle_ddmt_delay_sum_u8_opt(
        stitched_ptr: *const u8,
        stitched_len: usize,
        offsets_ptr: *const usize,
        offsets_len: usize,
        n_active: usize,
        ndm: usize,
        n_out: usize,
        out_ptr: *mut i32,
        out_len: usize,
    );
}

#[cfg(feature = "rattle")]
#[inline]
pub fn try_fdmt_add_slices(a: &[f32], b: &[f32], out: &mut [f32], n: usize) -> bool {
    if n > a.len() || n > b.len() || n > out.len() {
        return false;
    }
    match mode() {
        RattleMode::Rust => false,
        RattleMode::Base => {
            unsafe {
                dmt_rattle_fdmt_add_slices_base(
                    a.as_ptr(),
                    a.len(),
                    b.as_ptr(),
                    b.len(),
                    out.as_mut_ptr(),
                    out.len(),
                    n,
                );
            }
            true
        }
        RattleMode::Opt | RattleMode::All => {
            unsafe {
                dmt_rattle_fdmt_add_slices_opt(
                    a.as_ptr(),
                    a.len(),
                    b.as_ptr(),
                    b.len(),
                    out.as_mut_ptr(),
                    out.len(),
                    n,
                );
            }
            true
        }
    }
}

#[cfg(not(feature = "rattle"))]
#[inline(always)]
pub fn try_fdmt_add_slices(_a: &[f32], _b: &[f32], _out: &mut [f32], _n: usize) -> bool {
    false
}

#[cfg(feature = "rattle")]
#[inline]
pub fn try_fdmt_box_extend1(
    wf: &[f32],
    acc: &mut [f32],
    out: &mut [f32],
    n: usize,
    w: f32,
) -> bool {
    if n > wf.len() || n > acc.len() || n > out.len() {
        return false;
    }
    match mode() {
        RattleMode::Rust => false,
        RattleMode::Base => {
            unsafe {
                dmt_rattle_fdmt_box_extend1_base(
                    wf.as_ptr(),
                    wf.len(),
                    acc.as_mut_ptr(),
                    acc.len(),
                    out.as_mut_ptr(),
                    out.len(),
                    n,
                    w,
                );
            }
            true
        }
        RattleMode::Opt | RattleMode::All => {
            unsafe {
                dmt_rattle_fdmt_box_extend1_opt(
                    wf.as_ptr(),
                    wf.len(),
                    acc.as_mut_ptr(),
                    acc.len(),
                    out.as_mut_ptr(),
                    out.len(),
                    n,
                    w,
                );
            }
            true
        }
    }
}

#[cfg(not(feature = "rattle"))]
#[inline(always)]
pub fn try_fdmt_box_extend1(
    _wf: &[f32],
    _acc: &mut [f32],
    _out: &mut [f32],
    _n: usize,
    _w: f32,
) -> bool {
    false
}

#[cfg(feature = "rattle")]
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn try_fdmt_box_extend4(
    wf: &[f32],
    acc: &mut [f32],
    out0: &mut [f32],
    out1: &mut [f32],
    out2: &mut [f32],
    out3: &mut [f32],
    s0: usize,
    head: usize,
    nsamps: usize,
    w0: f32,
    w1: f32,
    w2: f32,
    w3: f32,
    keep_acc: bool,
) -> bool {
    if s0 + 3 > head
        || head > nsamps
        || nsamps > wf.len()
        || nsamps > acc.len()
        || nsamps > out0.len()
        || nsamps > out1.len()
        || nsamps > out2.len()
        || nsamps > out3.len()
    {
        return false;
    }
    match mode() {
        RattleMode::Opt | RattleMode::All => {
            unsafe {
                dmt_rattle_fdmt_box_extend4_opt(
                    wf.as_ptr(),
                    wf.len(),
                    acc.as_mut_ptr(),
                    acc.len(),
                    out0.as_mut_ptr(),
                    out0.len(),
                    out1.as_mut_ptr(),
                    out1.len(),
                    out2.as_mut_ptr(),
                    out2.len(),
                    out3.as_mut_ptr(),
                    out3.len(),
                    s0,
                    head,
                    nsamps,
                    w0,
                    w1,
                    w2,
                    w3,
                    usize::from(keep_acc),
                );
            }
            true
        }
        RattleMode::Rust | RattleMode::Base => false,
    }
}

#[cfg(not(feature = "rattle"))]
#[allow(clippy::too_many_arguments)]
#[inline(always)]
pub fn try_fdmt_box_extend4(
    _wf: &[f32],
    _acc: &mut [f32],
    _out0: &mut [f32],
    _out1: &mut [f32],
    _out2: &mut [f32],
    _out3: &mut [f32],
    _s0: usize,
    _head: usize,
    _nsamps: usize,
    _w0: f32,
    _w1: f32,
    _w2: f32,
    _w3: f32,
    _keep_acc: bool,
) -> bool {
    false
}

#[cfg(feature = "rattle")]
#[inline]
pub fn try_fdmt_offset_add_valid(
    tail: &[f32],
    head: &[f32],
    out: &mut [f32],
    hist: &mut [f32],
    delay: usize,
    n: usize,
    stream_pos: usize,
) -> bool {
    if n > tail.len() || n > head.len() || n > out.len() || delay > hist.len() {
        return false;
    }
    match mode() {
        RattleMode::Rust => false,
        RattleMode::Base => {
            unsafe {
                dmt_rattle_fdmt_offset_add_valid_base(
                    tail.as_ptr(),
                    tail.len(),
                    head.as_ptr(),
                    head.len(),
                    out.as_mut_ptr(),
                    out.len(),
                    hist.as_mut_ptr(),
                    hist.len(),
                    delay,
                    n,
                    stream_pos,
                );
            }
            true
        }
        RattleMode::Opt | RattleMode::All => {
            unsafe {
                dmt_rattle_fdmt_offset_add_valid_opt(
                    tail.as_ptr(),
                    tail.len(),
                    head.as_ptr(),
                    head.len(),
                    out.as_mut_ptr(),
                    out.len(),
                    hist.as_mut_ptr(),
                    hist.len(),
                    delay,
                    n,
                    stream_pos,
                );
            }
            true
        }
    }
}

#[cfg(not(feature = "rattle"))]
#[inline(always)]
pub fn try_fdmt_offset_add_valid(
    _tail: &[f32],
    _head: &[f32],
    _out: &mut [f32],
    _hist: &mut [f32],
    _delay: usize,
    _n: usize,
    _stream_pos: usize,
) -> bool {
    false
}

#[cfg(feature = "rattle")]
#[inline]
pub fn try_ddmt_delay_sum_f32(
    stitched: &[f32],
    active_offsets: &[usize],
    n_active: usize,
    ndm: usize,
    n_out: usize,
    dmt_out: &mut [f32],
) -> bool {
    let total_off = match ndm.checked_mul(n_active) {
        Some(v) => v,
        None => return false,
    };
    let total_out = match ndm.checked_mul(n_out) {
        Some(v) => v,
        None => return false,
    };
    if total_off > active_offsets.len() || total_out > dmt_out.len() {
        return false;
    }
    if active_offsets[..total_off]
        .iter()
        .any(|&o| o.saturating_add(n_out) > stitched.len())
    {
        return false;
    }
    match mode() {
        RattleMode::Rust => false,
        RattleMode::Base => {
            unsafe {
                dmt_rattle_ddmt_delay_sum_f32_base(
                    stitched.as_ptr(),
                    stitched.len(),
                    active_offsets.as_ptr(),
                    active_offsets.len(),
                    n_active,
                    ndm,
                    n_out,
                    dmt_out.as_mut_ptr(),
                    dmt_out.len(),
                );
            }
            true
        }
        RattleMode::Opt | RattleMode::All => {
            unsafe {
                dmt_rattle_ddmt_delay_sum_f32_opt(
                    stitched.as_ptr(),
                    stitched.len(),
                    active_offsets.as_ptr(),
                    active_offsets.len(),
                    n_active,
                    ndm,
                    n_out,
                    dmt_out.as_mut_ptr(),
                    dmt_out.len(),
                );
            }
            true
        }
    }
}

#[cfg(not(feature = "rattle"))]
#[inline(always)]
pub fn try_ddmt_delay_sum_f32(
    _stitched: &[f32],
    _active_offsets: &[usize],
    _n_active: usize,
    _ndm: usize,
    _n_out: usize,
    _dmt_out: &mut [f32],
) -> bool {
    false
}

#[cfg(feature = "rattle")]
#[inline]
pub fn try_ddmt_delay_sum_u8(
    stitched: &[u8],
    active_offsets: &[usize],
    n_active: usize,
    ndm: usize,
    n_out: usize,
    dmt_out: &mut [i32],
) -> bool {
    if n_active > 8_000_000 {
        return false;
    }
    let total_off = match ndm.checked_mul(n_active) {
        Some(v) => v,
        None => return false,
    };
    let total_out = match ndm.checked_mul(n_out) {
        Some(v) => v,
        None => return false,
    };
    if total_off > active_offsets.len() || total_out > dmt_out.len() {
        return false;
    }
    if active_offsets[..total_off]
        .iter()
        .any(|&o| o.saturating_add(n_out) > stitched.len())
    {
        return false;
    }
    match mode() {
        RattleMode::Rust => false,
        RattleMode::Base => {
            unsafe {
                dmt_rattle_ddmt_delay_sum_u8_base(
                    stitched.as_ptr(),
                    stitched.len(),
                    active_offsets.as_ptr(),
                    active_offsets.len(),
                    n_active,
                    ndm,
                    n_out,
                    dmt_out.as_mut_ptr(),
                    dmt_out.len(),
                );
            }
            true
        }
        RattleMode::Opt | RattleMode::All => {
            unsafe {
                dmt_rattle_ddmt_delay_sum_u8_opt(
                    stitched.as_ptr(),
                    stitched.len(),
                    active_offsets.as_ptr(),
                    active_offsets.len(),
                    n_active,
                    ndm,
                    n_out,
                    dmt_out.as_mut_ptr(),
                    dmt_out.len(),
                );
            }
            true
        }
    }
}

#[cfg(not(feature = "rattle"))]
#[inline(always)]
pub fn try_ddmt_delay_sum_u8(
    _stitched: &[u8],
    _active_offsets: &[usize],
    _n_active: usize,
    _ndm: usize,
    _n_out: usize,
    _dmt_out: &mut [i32],
) -> bool {
    false
}
