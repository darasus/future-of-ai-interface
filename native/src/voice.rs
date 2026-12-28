use super::*;
use std::collections::VecDeque;

const MIC: &str =
    "M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3z M5 11a7 7 0 0 0 14 0 M12 18v3";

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
            let color = rgb(if *assistant { 0xffe6ce } else { 0xb3caff });
            let run = TextRun {
                len: word.len(),
                font: font(".SystemUIFont"),
                color: color.into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = win.text_system().shape_line(word, px(13.), &[run], None);
            if i + 48 < self.words.len() {
                skip += f32::from(line.width());
            }
            width += f32::from(line.width());
            lines.push((line, color));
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
        for (line, color) in lines {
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
                        .text_color(color)
                        .child(line.text),
                );
            }
            cursor += len;
        }
        strip
    }
}

impl Board {
    fn talk(&self, cx: &Context<Self>) -> impl IntoElement {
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
        row()
            .id("talk")
            .role(Role::Button)
            .aria_label(if active {
                format!("{label}, stop talking")
            } else {
                label.to_owned()
            })
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle();
                cx.notify()
            }))
            .h(px(44.))
            .pl(px(19.))
            .pr(px(14.))
            .gap(px(10.))
            .rounded_full()
            .bg(rgb(TEXT))
            .hover(|s| s.bg(rgb(0xffffff)))
            .active(|s| s.bg(rgb(0xdcdde5)))
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(BACKGROUND))
            .child(if active {
                div()
                    .size(px(10.))
                    .rounded(px(2.))
                    .bg(rgb(if m.speaking { 0xd83927 } else { 0x1f4bff }))
                    .into_any_element()
            } else {
                icon(MIC, 17., BACKGROUND).into_any_element()
            })
            .child(label.to_owned())
            .child(
                div()
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(5.))
                    .text_size(px(11.))
                    .text_color(rgb(0x51515b))
                    .bg(rgba(0x07080f08))
                    .border_1()
                    .border_color(rgba(0x07080f22))
                    .child("Space"),
            )
    }

    pub fn stage(&mut self, vh: f32, dock: bool, dt: f32, win: &Window, cx: &Context<Self>) -> Div {
        let caption = if dock { 35. } else { 32. };
        let button_y = if dock {
            caption
        } else {
            vh - 44. - (vh * 0.12 - 18.).clamp(24., 108.)
        };
        let mut stage = col()
            .relative()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(vh));
        if !dock {
            let height = button_y - caption - 44.;
            // The art spans the window. Keep the microphone shortcut centered
            // so a click in the margins can't start a conversation.
            let target = height.min(410.);
            stage = stage
                .child(
                    div()
                        .absolute()
                        .top(px(44.))
                        .h(px(height))
                        .w_full()
                        .child(self.matrix.surface()),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(44. + (height - target) * 0.5))
                        .w(px(410.))
                        .h(px(target))
                        .id("ribbon")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle();
                            cx.notify()
                        })),
                );
        }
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
                button.child(self.talk(cx))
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
