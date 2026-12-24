use gpui::{prelude::*, *};
use std::f32::consts::PI;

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
    fn motion(&self) -> f32 {
        if self.still { 0. } else { self.time }
    }

    pub fn surface(self) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, _, win, _| win.paint_layer(|win| self.paint(bounds, win)),
        )
        .size_full()
    }

    fn paint(&self, bounds: Bounds<Pixels>, win: &mut Window) {
        let scale = f32::from(bounds.size.height) / 400.;
        let center = bounds.center();
        let t = self.motion();
        let energy = if self.still {
            0.
        } else {
            self.input.max(self.output)
        };
        let (light, shadow) = match self.mode {
            Mode::Live if self.speaking => (0xa5ebff, 0x9985ff),
            Mode::Live => (0x8cffe2, 0x30bad7),
            _ => (0x92faff, 0x658aff),
        };

        // A family of slightly offset curves converges at the folds,
        // concentrating light there without a second set of animated rings.
        for j in -8i32..=8 {
            let strand = j as f32 / 8.;
            let width = if j == 0 { 1.65 } else { 0.85 };
            let mut curve = PathBuilder::stroke(px(width * scale.max(0.75)));
            for i in 0..144 {
                let a = i as f32 * (2. * PI / 144.);
                let (y, x) = a.sin_cos();
                let phase = a * 2. + t * 0.5;
                let fold = (phase + strand * 1.35).sin() + 0.6 * (a * 3. - t * 0.4 - strand).cos();
                let r = 122.
                    + (10. + energy * 10.) * fold
                    + 4. * (a + t * 0.38 + strand).cos()
                    + self.connecting * (a * 3. - t * 4.).sin() * 5.;
                let p = center + point(px(x * r * scale), px(y * r * scale));
                if i == 0 {
                    curve.move_to(p);
                } else {
                    curve.line_to(p);
                }
            }
            curve.close();
            let alpha = if j == 0 {
                242
            } else {
                30 + (8 - j.abs()) as u32 * 5
            };
            if let Ok(path) = curve.build() {
                win.paint_path(
                    path,
                    linear_gradient(
                        140.,
                        linear_color_stop(rgba(light << 8 | alpha), 0.),
                        linear_color_stop(rgba(shadow << 8 | alpha), 1.),
                    ),
                );
            }
        }

        for (i, base) in [10., 26., 40., 22., 10.].into_iter().enumerate() {
            let level = if self.still {
                0.
            } else {
                self.bands[i * 12 + 4]
            };
            let h = (base + level * 32.) * scale;
            let w = 4. * scale;
            let origin = center + point(px((i as f32 - 2.) * 10. * scale - w * 0.5), px(-h * 0.5));
            win.paint_quad(quad(
                Bounds::new(origin, size(px(w), px(h))),
                px(w / 2.),
                rgb(light),
                px(0.),
                rgba(0),
                BorderStyle::default(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Matrix, Mode, band};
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
