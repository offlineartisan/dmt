use gedk::prelude::*;

pub struct DmtView {
    pub title: String,
    pub nchans: usize,
    pub ndms: usize,
    pub peak_snr: f32,
}

impl DmtView {
    pub fn new(title: impl Into<String>, nchans: usize, ndms: usize, peak_snr: f32) -> Self {
        Self {
            title: title.into(),
            nchans,
            ndms,
            peak_snr,
        }
    }
}

impl Render for DmtView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().child(format!(
            "{} | chans={} dms={} peak={:.3}",
            self.title, self.nchans, self.ndms, self.peak_snr
        ))
    }
}
