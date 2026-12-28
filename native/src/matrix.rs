use gpui::{prelude::*, *};

// Evenly spaced samples along an OKLab gradient, with a longer fade from red.
// Keep the stops and the ribbon geometry in sync with VoiceMatrix.ts.
const RAMP: [u32; 13] = [
    crate::BACKGROUND,
    0x132a7c,
    0x1f4bff,
    0x8aa9f6,
    0xfff0dc,
    0xffc18e,
    0xff8f2b,
    0xf4682c,
    0xe8382c,
    0xbe332a,
    0x952c27,
    0x491d1e,
    crate::BACKGROUND,
];
const ROWS: usize = 14;

fn color(position: f32) -> Rgba {
    let index = position * (RAMP.len() - 1) as f32;
    let i = (index as usize).min(RAMP.len() - 2);
    rgb(RAMP[i]).blend(rgb(RAMP[i + 1]).alpha(index - i as f32))
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Mode {
    #[default]
    Off,
    Connecting,
    Live,
}

#[derive(Clone, Copy)]
pub struct Matrix {
    pub mode: Mode,
    pub time: f32,
    pub still: bool,
    pub speaking: bool,
    bands: [f32; 64],
    input: f32,
    output: f32,
    connecting: f32,
    hold: f32,
}

impl Default for Matrix {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            time: 0.,
            still: false,
            speaking: false,
            bands: [0.; 64],
            input: 0.,
            output: 0.,
            connecting: 0.,
            hold: 0.,
        }
    }
}

fn clamp(x: f32) -> f32 {
    x.clamp(0., 1.)
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn band(data: &[u8], hz: f32, i: usize) -> f32 {
    if hz <= 0. || data.is_empty() {
        return 0.;
    }
    let bin = |j| 90. * (5000_f32 / 90.).powf(j as f32 / 64.) / hz;
    let low = bin(i);
    let span = bin(i + 1) - low;
    let samples = (span.ceil() as usize).clamp(1, data.len());
    let mut sum = 0.;
    for s in 0..samples {
        let p = (low + (s as f32 + 0.5) * span / samples as f32).min((data.len() - 1) as f32);
        sum += mix(
            data[p.floor() as usize] as f32,
            data[p.ceil() as usize] as f32,
            p.fract(),
        );
    }
    clamp((sum / samples as f32 / 255. - 0.24) / 0.6).powf(1.5)
}

impl Matrix {
    pub fn tick(&mut self, dt: f32, input: &[u8], output: &[u8], hz: f32) {
        self.time += dt;
        let follow = |level: f32, target: f32| {
            mix(
                target,
                level,
                (-dt / if target > level { 0.05 } else { 0.235 }).exp(),
            )
        };
        let mut yours = 0_f32;
        let mut reply = 0_f32;
        for (i, b) in self.bands.iter_mut().enumerate() {
            let (a, c) = if self.mode == Mode::Live {
                (band(input, hz, i), band(output, hz, i))
            } else {
                (0., 0.)
            };
            *b = follow(*b, a.max(c));
            yours = yours.max(a);
            reply = reply.max(c);
        }
        self.input = follow(self.input, yours);
        self.output = follow(self.output, reply);
        self.hold = if self.mode != Mode::Live {
            0.
        } else if reply > 0.06 {
            0.36
        } else {
            (self.hold - dt).max(0.)
        };
        self.speaking = self.mode == Mode::Live && self.hold > 0.;
        let target = if self.mode == Mode::Connecting && !self.still {
            1.
        } else {
            0.
        };
        self.connecting = mix(target, self.connecting, (-dt / 0.145).exp());
    }

    // Sample one vertical slice of the ribbon. Low to high pitches run left to
    // right. Microphone energy widens the blue edge, playback the warm edge.
    fn column(&self, x: f32, span: f32) -> (f32, f32) {
        let phase = 3.8 + (x - 0.5) * span;
        let (t, pulse, level, input, output) = if self.still {
            (0., 0., 0., 0., 0.)
        } else {
            let band = (x * (self.bands.len() - 1) as f32).round() as usize;
            (
                self.time,
                self.connecting,
                self.bands[band],
                self.input,
                self.output,
            )
        };
        let center = 0.5
            + 0.155 * (phase - 0.41 * t - 0.2).sin()
            + 0.05 * (2.35 * phase + 0.31 * t - 2.45).sin()
            + 0.04 * pulse * (phase - 3. * t).sin();
        let half = 0.28 + 0.02 * (phase - 0.3 * t).sin() + 0.065 * level;
        let top = (center - half - 0.055 * input).max(0.);
        let bottom = (center + half + 0.055 * output).min(1.);
        (top, bottom)
    }

    pub fn surface(self) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, _, win, _| win.paint_layer(|win| self.paint(bounds, win)),
        )
        .size_full()
    }

    fn paint(&self, bounds: Bounds<Pixels>, win: &mut Window) {
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        if width <= 0. || height <= 0. {
            return;
        }
        // Keep the central crest in place as the thread list shortens the stage.
        let span = (2.7 * width / height).clamp(7.6, 12.4);
        // Snap shared edges, not individual widths. Only the colors move.
        let cell = height / ROWS as f32;
        for col in 0..(width / cell).ceil() as usize {
            let x = ((col as f32 + 0.5) * cell / width).min(1.);
            let (top, bottom) = self.column(x, span);
            let left = (col as f32 * cell).round();
            let right = ((col + 1) as f32 * cell).min(width).round();
            for row in 0..ROWS {
                let y = (row as f32 + 0.5) / ROWS as f32;
                if y <= top || y >= bottom {
                    continue;
                }
                let y0 = (row as f32 * cell).round();
                let y1 = ((row + 1) as f32 * cell).round();
                let rect = Bounds::new(
                    bounds.origin + point(px(left), px(y0)),
                    size(px(right - left), px(y1 - y0)),
                );
                win.paint_quad(fill(rect, color((y - top) / (bottom - top))));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Matrix, Mode, band};

    #[test]
    fn microphone_and_playback_push_opposite_edges_of_the_ribbon() {
        let mut mic = Matrix {
            mode: Mode::Live,
            ..Default::default()
        };
        let mut playback = mic;
        mic.tick(0.1, &[220; 240], &[], 24.);
        playback.tick(0.1, &[], &[220; 240], 24.);
        let (mic_top, mic_bottom) = mic.column(0.5, 7.6);
        let (speaker_top, speaker_bottom) = playback.column(0.5, 7.6);
        assert!(mic_top < speaker_top && mic_bottom < speaker_bottom);
    }

    #[test]
    fn reduced_motion_freezes_the_ribbon_but_not_speech_detection() {
        let mut matrix = Matrix {
            mode: Mode::Live,
            still: true,
            ..Default::default()
        };
        let before = matrix.column(0.25, 12.4);
        matrix.tick(0.25, &[], &[220; 240], 24.);
        assert!(matrix.speaking);
        assert_eq!(matrix.column(0.25, 12.4), before);
    }

    #[test]
    fn speech_follows_playback_from_the_worker() {
        let mut matrix = Matrix {
            mode: Mode::Live,
            ..Default::default()
        };
        matrix.tick(0.1, &[220; 240], &[], 24.);
        assert!(!matrix.speaking && matrix.input > 0.6);
        matrix.tick(0.1, &[], &[220; 240], 24.);
        assert!(matrix.speaking);
        let mut stopped = matrix;
        stopped.mode = Mode::Off;
        stopped.tick(0.01, &[], &[], 24.);
        stopped.mode = Mode::Live;
        stopped.tick(0.01, &[], &[], 24.);
        assert!(!stopped.speaking);
        matrix.tick(0.25, &[], &[], 24.);
        assert!(matrix.speaking);
        matrix.tick(0.12, &[], &[], 24.);
        assert!(!matrix.speaking);
        matrix.mode = Mode::Off;
        matrix.tick(0.1, &[], &[220; 240], 24.);
        assert!(!matrix.speaking);
    }
    #[test]
    fn silence_and_partial_audio_packets_are_safe() {
        assert_eq!(band(&[], 0., 0), 0.);
        assert_eq!(band(&[10; 16], 12., 63), 0.);
        assert_eq!(band(&[255], 24., 63), 1.);
    }
}
