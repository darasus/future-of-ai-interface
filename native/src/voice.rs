use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub struct Ticker {
    words: VecDeque<(bool, String)>,
    space: bool,
    offset: Option<f32>,
}
impl Ticker {
    pub fn append(&mut self, assistant: bool, delta: &str) {
        for c in delta.chars() {
            if c.is_whitespace() {
                self.space = true;
                continue;
            }
            if self.space
                || self
                    .words
                    .back()
                    .is_none_or(|(a, w)| *a != assistant || w.len() >= 1024)
            {
                self.words.push_back((assistant, String::new()));
                self.space = false;
            }
            self.words.back_mut().unwrap().1.push(c);
        }
    }

    fn line(&mut self, dt: f32, still: bool, win: &Window) -> impl IntoElement {
        let mut lines = Vec::new();
        let mut width = 0.;
        let mut skip = 0.;
        for (i, (assistant, word)) in self.words.iter().enumerate() {
            let word = SharedString::from(format!("{word} "));
            let run = TextRun {
                len: word.len(),
                font: font(".SystemUIFont"),
                color: rgb(if *assistant { 0x93abc9 } else { 0xa4a4aa }).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = win.text_system().shape_line(word, px(13.), &[run], None);
            if i + 48 < self.words.len() {
                skip += f32::from(line.width());
            }
            width += f32::from(line.width());
            lines.push((line, *assistant));
        }
        let target = ((480. - width) * 0.5).min(444. - width);
        let x = if still {
            target
        } else {
            target + (self.offset.unwrap_or(target) - target).clamp(0., 420.) * (-dt / 0.115).exp()
        };
        self.offset = Some(x + skip);
        while self.words.len() > 48 {
            self.words.pop_front();
        }
        let mut strip = div()
            .relative()
            .w(px(480.))
            .h(px(24.))
            .overflow_hidden()
            .text_size(px(13.))
            .line_height(px(24.));
        let mut cursor = x;
        for (line, assistant) in lines {
            let len = f32::from(line.width());
            let mid = cursor + len / 2.;
            let opacity = (mid / 84.).min((480. - mid) / 38.).clamp(0., 1.);
            if opacity > 0. {
                strip = strip.child(
                    div()
                        .absolute()
                        .left(px(cursor))
                        .opacity(opacity)
                        .whitespace_nowrap()
                        .text_color(rgb(if assistant { 0x93abc9 } else { 0xa4a4aa }))
                        .child(line.text),
                );
            }
            cursor += len;
        }
        strip
    }
}

impl Board {
    fn talk(&self, dock: bool, cx: &Context<Self>) -> impl IntoElement {
        let m = self.matrix;
        let active = m.mode != Mode::Off;
        let label = match m.mode {
            Mode::Off if self.settings["hasOpenAiKey"] == false => "Set up voice",
            Mode::Off => "Start talking",
            Mode::Connecting => "Connecting",
            Mode::Live if m.speaking => "Speaking",
            Mode::Live if !self.activity.is_empty() => &self.activity,
            Mode::Live => "Listening",
        };
        let working = active && !self.activity.is_empty() && !m.speaking;
        let elapsed = m.time - m.started;
        let mut control = row()
            .id("talk")
            .relative()
            .flex_none()
            .w(px(224.))
            .h(px(if dock { 42. } else { 48. }))
            .pl(px(15.))
            .pr(px(13.))
            .gap(px(7.))
            .rounded(px(13.))
            .border_1()
            .border_color(rgba(if m.speaking {
                0xd7e8ff80
            } else if active {
                0x82b8ff88
            } else {
                0xffffff30
            }))
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgb(if active { 0x202124 } else { 0x2a2a2b }), 0.),
                linear_color_stop(rgb(if active { 0x151619 } else { 0x202021 }), 1.),
            ))
            .shadow(vec![BoxShadow {
                inset: false,
                color: rgba(if active { 0x428bff25 } else { 0x00000066 }).into(),
                offset: point(px(0.), px(if active { 0. } else { 4. })),
                blur_radius: px(16.),
                spread_radius: px(0.),
            }])
            .cursor_pointer()
            .hover(|d| {
                d.border_color(rgba(if active { 0xb4d4ffd1 } else { 0xffffff55 }))
                    .bg(rgb(0x28282a))
            })
            .active(|d| d.bg(rgb(0x161618)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle();
                cx.notify()
            }));
        if active && !m.still && elapsed < 0.68 {
            let p = 1. - (1. - elapsed / 0.68).powi(3);
            let d = px(-1. - 12. * p);
            control = control
                .child(
                    div()
                        .absolute()
                        .left(d)
                        .right(d)
                        .top(d)
                        .bottom(d)
                        .border_1()
                        .rounded(px(13. + 12. * p))
                        .border_color(rgba(0x97c6ff00 | ((1. - p) * 220.) as u32)),
                )
                .child(
                    canvas(
                        |_, _, _| (),
                        move |b, _, win, _| {
                            let front = (1. - (1. - elapsed / 0.68).powi(2)) * 340. - 60.;
                            for x in (4..220).step_by(5) {
                                let amount = (1. - (front - x as f32).abs() / 49.).max(0.);
                                if amount == 0. {
                                    continue;
                                }
                                for y in (4..f32::from(b.size.height) as i32 - 4).step_by(5) {
                                    win.paint_quad(fill(
                                        Bounds::new(
                                            b.origin + point(px(x as f32), px(y as f32)),
                                            size(px(3.), px(3.)),
                                        ),
                                        rgba(0xa9d2ff00 | (amount * 78.) as u32),
                                    ));
                                }
                            }
                        },
                    )
                    .absolute()
                    .inset_0()
                    .size_full(),
                )
        }
        let symbol = row().justify_center().w(px(27.)).flex_none()
            .when(active,|d|d.child(m.meter()))
            .when(!active,|d|d.child(icon("M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3z M5 11a7 7 0 0 0 14 0 M12 18v3",20.,BLUE)));
        let caption = div()
            .flex_1()
            .text_center()
            .text_size(px(if working { 13. } else { 15. }))
            .font_weight(FontWeight::MEDIUM)
            .truncate()
            .child(label.to_owned())
            .with_animation(
                SharedString::from(format!("label-{label}")),
                Animation::new(Duration::from_millis(170)),
                |d, p| d.opacity(p),
            );
        control.child(symbol).child(caption).child(
            row()
                .flex_none()
                .h(px(24.))
                .px(px(7.))
                .gap(px(5.))
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(0x373738))
                .bg(rgba(0x00000033))
                .font_family("Menlo")
                .text_size(px(12.))
                .text_color(rgb(0xc6c6ca))
                .when(active, |d| d.child(div().size(px(7.)).bg(rgb(0xc6c6ca))))
                .when(!working, |d| d.child("Space")),
        )
    }

    pub fn stage(
        &mut self,
        vh: f32,
        height: f32,
        dock: bool,
        dt: f32,
        win: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let welcome = self.welcome;
        let padding = height * 0.03 + welcome * (height * 0.47 - 286.).max(0.);
        let caption = if dock { 35. } else { 76. + 20. * welcome };
        let button_y = if dock { 35. } else { vh - padding - 48. };
        let region = (button_y - caption - padding).max(0.);
        let matrix_h = if dock { 68. } else { (region + 24.).min(540.) };
        let offset = if dock {
            vh - 69.
        } else {
            padding + (region + 24. - matrix_h) * 0.5
        };
        let mut stage = div().relative().flex_none().w_full().h(px(vh)).child(
            div()
                .absolute()
                .top(px(offset))
                .left_0()
                .w_full()
                .h(px(matrix_h))
                .overflow_hidden()
                .id("sphere")
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle();
                    cx.notify()
                }))
                .child(self.matrix.surface()),
        );
        let mut slot = row()
            .absolute()
            .w_full()
            .justify_center()
            .top(px(button_y - caption))
            .h(px(caption));
        if !self.error.is_empty() {
            slot = slot.child(
                button("dismiss", |s, _| s.error.clear(), cx)
                    .max_w(px(720.))
                    .text_color(rgb(0xf28a8f))
                    .child(div().truncate().child(self.error.clone()))
                    .child("  ×"),
            );
        } else if self.matrix.mode != Mode::Off && !self.ticker.words.is_empty() {
            slot = slot.child(div().overflow_hidden().child(self.ticker.line(
                dt,
                self.matrix.still,
                win,
            )));
        }
        stage = stage.child(slot);
        let button = row().absolute().top(px(button_y)).w_full().justify_center();
        stage.child(
            if self.page == Page::Settings && self.settings["hasOpenAiKey"] == false {
                button
                    .text_color(rgb(MUTED))
                    .child("Save your OpenAI API key to enable voice.")
            } else {
                button.child(self.talk(dock, cx))
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Ticker;
    #[test]
    fn streamed_syllables_and_role_changes_preserve_word_boundaries() {
        let mut t = Ticker::default();
        t.append(false, "  How ar");
        t.append(false, "e you?");
        t.append(true, "Doing");
        t.append(true, " well.");
        assert_eq!(
            t.words.into_iter().collect::<Vec<_>>(),
            vec![
                (false, "How".into()),
                (false, "are".into()),
                (false, "you?".into()),
                (true, "Doing".into()),
                (true, "well.".into())
            ]
        );
    }
}
