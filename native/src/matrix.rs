//! Draw the same square lattice as the voice display in 0.1.5. All distances
//! are in logical pixels, even on a Retina display.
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
    pub started: f32,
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
            started: 0.,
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
fn grain(x: i32, y: i32) -> f32 {
    let h = (x as u32)
        .wrapping_mul(374761393)
        .wrapping_add((y as u32).wrapping_mul(668265263));
    let v = (h ^ (h >> 13)).wrapping_mul(1274126177);
    (v ^ (v >> 16)) as f32 / u32::MAX as f32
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

const GRAPHITE: [u32; 8] = [
    0x09090a, 0x171719, 0x292a2d, 0x42454b, 0x5a6474, 0x6797dd, 0xa2caff, 0xf0f6ff,
];
const SILVER: [u32; 5] = [0x0c0c0d, 0x323235, 0x66696e, 0xb5b9c1, 0xfafbfd];
fn palette(mic: f32) -> [u32; 256] {
    std::array::from_fn(|i| {
        let mut color = 0;
        for shift in [16, 8, 0] {
            let channel = |ramp: &[u32]| {
                let p = (i as f32 / 255.) * (ramp.len() - 1) as f32;
                let at = |j: usize| ((ramp[j] >> shift) & 255u32) as f32;
                mix(at(p.floor() as usize), at(p.ceil() as usize), p.fract())
            };
            color |= (mix(channel(&GRAPHITE), channel(&SILVER), mic).round() as u32) << shift;
        }
        color
    })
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
        self.hold = if reply > 0.06 {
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

    pub fn meter(self) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, _, win, _| {
                let color = if self.speaking { 0xd4e5ff } else { 0x86bdff };
                let linking = self.mode == Mode::Connecting;
                let t = self.motion() * if linking { 8. } else { 3.2 };
                for col in 0..7 {
                    let c = col as f32;
                    let pulse = 0.5 + 0.5 * (t - c * 0.96).sin();
                    let h = (1. - (c - 3.).abs() / 4.)
                        * if linking {
                            2.8 * pulse
                        } else {
                            0.28 + pulse * 0.86 + 4. * self.bands[8 * col + 5]
                        };
                    for j in -3i32..=3 {
                        pixel(
                            win,
                            bounds,
                            c * 4.,
                            (12 + j * 4) as f32,
                            3.,
                            color,
                            clamp(h + 1. - j.abs() as f32),
                        );
                    }
                }
            },
        )
        .size(px(27.))
    }

    pub fn surface(self) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, _, win, _| win.paint_layer(|win| self.paint(bounds, win)),
        )
        .size_full()
    }

    fn paint(&self, bounds: Bounds<Pixels>, win: &mut Window) {
        let w = f32::from(bounds.size.width).round() as i32;
        let h = f32::from(bounds.size.height).round() as i32;
        if w < 2 || h < 2 {
            return;
        }
        let dock = h < 100;
        let (cx, cy) = ((w + 1) / 2, (h + 1) / 2);
        let t = self.motion();
        let energy = self.input.max(self.output);
        let mic = clamp((self.input - self.output - 0.04) * 1.65);
        let light = palette(mic);
        let base = (w as f32 * 0.23).min(h as f32 * 0.345).min(160.);
        let radius = if dock {
            0.
        } else if self.still {
            base
        } else {
            base * (1. + 0.009 * (t * 1.5).sin() + energy * 0.042)
        };
        let pitch = if dock || w >= 1200 { 4 } else { 3 };
        let edge = radius as i32 / pitch * pitch;
        let sz = (pitch - 1) as f32;
        if !dock {
            for j in (-cy / 8)..=cy / 8 {
                for i in (-cx / 8)..=cx / 8 {
                    let x = i * 8;
                    let y = j * 8;
                    let d = (x as f32 / cx as f32).hypot(y as f32 / cy as f32);
                    pixel(
                        win,
                        bounds,
                        (cx + x) as f32,
                        (cy + y) as f32,
                        1.5,
                        0xbcbcc2,
                        0.12 * clamp(1. - d),
                    );
                }
            }
            for i in 0..(w as f32 * 0.38) as i32 {
                let x = (w as f32 * grain(i, 2)).round();
                let y = (h as f32 * grain(i, 3) + (i as f32 + t * 0.5).sin() * 4.).round();
                let b = grain(i, 4);
                let a = clamp((y / h as f32 * PI).sin()) * (0.32 + 0.16 * (i as f32 + t).sin()) * b;
                if b > 0.982 {
                    for j in -3..=3 {
                        pixel(win, bounds, x + j as f32, y, 1., 0x86bafa, a);
                        if j != 0 {
                            pixel(win, bounds, x, y + j as f32, 1., 0x86bafa, a);
                        }
                    }
                } else {
                    pixel(
                        win,
                        bounds,
                        x,
                        y,
                        if b > 0.7 { 2. } else { 1. },
                        0xbcbcc2,
                        a,
                    );
                }
            }
        }
        let amplitude = if dock {
            h as f32 * 0.16
        } else {
            68_f32.min(h as f32 * 0.155)
        };
        let depth = if dock { 6 } else { 16 };
        for x in (cx % pitch..w).step_by(pitch as usize) {
            let dx = x - cx;
            if !dock && dx.abs() <= edge {
                continue;
            }
            let away = dx.abs() as f32 - radius;
            let reach = if dock {
                1.
            } else {
                clamp(away / (radius * 1.15))
            };
            let spread = reach * reach * (3. - 2. * reach);
            let d = clamp(away / (cx as f32 - radius).max(1.));
            let fade = if dock { clamp((d - 0.22) / 0.78) } else { 1. };
            if fade == 0. {
                continue;
            }
            let k = d * 63.;
            let sound = mix(
                self.bands[k.floor() as usize],
                self.bands[k.ceil() as usize],
                k.fract(),
            );
            let phase = dx as f32 / (w as f32 * 0.064).max(48.);
            let sweep = self.connecting * clamp(1. - (d - 0.5 + 0.5 * (t * 4.).cos()).abs() * 5.);
            let power = clamp(sound + sweep * 0.7);
            let envelope = 0.25 + 0.75 * (d * PI * 0.84).sin();
            // The center strand paints last. All rows converge on the first
            // free pixel at each side of the sphere, including at peak volume.
            for row in (0..=depth * 2).rev() {
                let z = (if row % 2 == 0 { row } else { -row - 1 }) as f32 / (depth * 2) as f32;
                let wave = 0.63 * (phase + t * 0.65 + z * 2.4).sin()
                    + 0.34 * (phase * 1.84 - t * 0.47 - z * 2.).sin()
                    + 0.16 * (phase * 0.55 + t).sin();
                let offset =
                    wave * envelope + z * (0.68 + if self.still { 0. } else { power * 1.15 });
                let y = cy as f32 + (amplitude * spread * offset).round() - 1.;
                let brightness =
                    (0.09 + (1. - z.abs()).powi(3) * 0.48 + power * 0.44) * (1. - 0.66 * d.powi(3));
                let alpha = clamp(brightness * (0.68 + grain(x, row) * 0.32));
                let (s, color, a) = if row == 0 {
                    (
                        sz,
                        light[(211. - 23. * spread).round() as usize],
                        1. - spread * (1. - alpha),
                    )
                } else {
                    (
                        2.,
                        if z < 0. { 0x828388 } else { 0xa5a6aa },
                        alpha * spread * if dock { 1. } else { pitch as f32 / 5. },
                    )
                };
                pixel(win, bounds, (x - 1) as f32, y, s, color, a * fade);
            }
        }
        if dock {
            return;
        }
        let count = (radius * 1.3 / pitch as f32).ceil() as i32;
        let turn = t * 0.24;
        let (sn, cs) = turn.sin_cos();
        let dark = palette(0.);
        for j in -count..=count {
            for i in -count..=count {
                let x = (i * pitch) as f32 / radius;
                let y = (j * pitch) as f32 / radius;
                let r2 = x * x + y * y;
                let noise = grain(i, j);
                let px = (cx + i * pitch - 1) as f32;
                let py = (cy + j * pitch - 1) as f32;
                if r2 > 1. {
                    if y.abs() >= 0.1 && noise >= 0.68 + (r2 - 1.) * 0.65 {
                        pixel(
                            win,
                            bounds,
                            px,
                            py,
                            sz,
                            dark[(30. + grain(j, i) * 125. * (1.5 - r2)).round() as usize],
                            1.,
                        );
                    }
                    continue;
                }
                let z = (1. - r2).sqrt();
                let u = x * cs + z * sn;
                let v = z * cs - x * sn;
                let swirl = y
                    + 0.24 * (3. * u + 2. * y + turn).sin()
                    + 0.19 * (4. * v - y * 3.).cos()
                    + 0.08 * (u * 7. - v * 3. + turn * 2.).sin();
                let band = (swirl * 8. + 1.8 * (u * 4. + y * 3.).cos() + turn * 3.).sin();
                let detail = (swirl * 31. + 1.5 * band + turn * 4.).sin();
                let sheen = (-0.5 * x - 0.74 * y + 0.45 * z).max(0.);
                let scan = self.connecting * clamp(1. - 4. * (y - (t * 4.).sin()).abs());
                let value = 0.16
                    + 0.46 * sheen.powi(2)
                    + 0.48 * (1. - z).powi(2)
                    + 0.16 * band
                    + 0.07 * detail
                    + 0.21 * (noise - 0.45)
                    + 0.13 * energy
                    + 0.05 * self.output
                    + 0.14 * scan;
                let inset = (edge - (i * pitch).abs()) as f32 / radius;
                let bend = inset * inset * (t * 0.65 + x * 2.).sin() * 1.6;
                let seam =
                    clamp(1. - inset * 3.) * clamp(1. - (y - bend).abs() / (0.045 + inset * 0.35));
                pixel(
                    win,
                    bounds,
                    px,
                    py,
                    sz,
                    light[(clamp(mix(value, 0.83, seam)) * 255.).round() as usize],
                    1.,
                );
            }
        }
    }
}

fn pixel(win: &mut Window, b: Bounds<Pixels>, x: f32, y: f32, s: f32, c: u32, alpha: f32) {
    if alpha < 0.004 {
        return;
    }
    let bounds = Bounds::new(b.origin + point(px(x), px(y)), size(px(s), px(s)));
    win.paint_quad(fill(bounds, rgba(c << 8 | (alpha * 255.).round() as u32)));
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
