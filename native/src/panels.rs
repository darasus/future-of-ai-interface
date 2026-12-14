use super::*;
use chrono::{DateTime, Local};

pub const CLOSE: &str = "M6 6l12 12 M18 6L6 18";
const FOLDER: &str = "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";
const SETTINGS: &str = "M4 7h10 M18 7h2 M4 17h2 M10 17h10 M17 7a2 2 0 1 0-4 0a2 2 0 1 0 4 0 M10 17a2 2 0 1 0-4 0a2 2 0 1 0 4 0";
const GUIDE: &str = "M12 6Q7 3 2 5v14q5-2 10 1 M12 6q5-3 10-1v14q-5-2-10 1 M12 6v14";

pub fn status(t: &Value) -> (&'static str, &'static str, u32) {
    match text(&t["status"]) {
        "done" => ("Done", "Done", 0x80c6a9),
        "error" => ("Failed", "Failed", 0xf28a8f),
        "waiting" => ("Active", "Needs you", 0xe9b46b),
        "running" => ("Active", "Working", BLUE),
        _ => ("Active", "Queued", MUTED),
    }
}
fn date(ms: i64) -> String {
    let Some(time) = DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&Local)) else {
        return String::new();
    };
    time.format(if time.date_naive() == Local::now().date_naive() {
        "%-I:%M %p"
    } else {
        "%b %-d"
    })
    .to_string()
}
pub fn heading(name: &str) -> Div {
    div()
        .text_size(px(18.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(name.to_owned())
}
pub fn close(cx: &Context<Board>) -> Stateful<Div> {
    button("close", |s, _| s.close_page(), cx).child(icon(CLOSE, 16., 0xb3b3b7))
}
impl Board {
    pub fn board_panel(&self, cx: &Context<Self>) -> Div {
        let mut filters = row()
            .gap(px(2.))
            .text_size(px(12.5))
            .text_color(rgb(0xb3b3b7));
        for category in ["All", "Active", "Done", "Failed"] {
            if category == "Failed"
                && self.filter != category
                && !self.threads.iter().any(|t| t["status"] == "error")
            {
                continue;
            }
            filters = filters.child(
                button(category, move |s, _| s.filter = category, cx)
                    .when(self.filter == category, |d| {
                        d.bg(rgba(0xffffff11)).text_color(rgb(TEXT))
                    })
                    .child(category),
            )
        }
        let expand = if self.expanded {
            "M4 9h5V4 M15 4v5h5 M9 20v-5H4 M20 15h-5v5"
        } else {
            "M9 4H4v5 M15 4h5v5 M4 15v5h5 M20 15v5h-5"
        };
        let header = row()
            .justify_between()
            .px(px(8.))
            .pb(px(12.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(heading("Threads"))
            .child(
                filters
                    .child(div().mx(px(4.)).h(px(18.)).w(px(1.)).bg(rgb(LINE)))
                    .child(
                        button("expand", |s, _| s.expanded = !s.expanded, cx)
                            .child(icon(expand, 16., 0xb3b3b7)),
                    ),
            );
        let mut rows = col()
            .min_h_0()
            .id(SharedString::from(format!("rows-{}", self.filter)))
            .overflow_y_scroll();
        let mut count = 0;
        for t in &self.threads {
            let (category, label, color) = status(t);
            if self.filter != "All" && self.filter != category {
                continue;
            }
            count += 1;
            let id = text(&t["id"]).to_owned();
            let state = if text(&t["activity"]).is_empty() {
                text(&t["preview"])
            } else {
                text(&t["activity"])
            };
            let provider = if t["provider"] == "codex" {
                "Codex"
            } else {
                "Claude"
            };
            let stamp = date(t["updatedAt"].as_i64().unwrap_or_default());
            rows = rows.child(
                button(
                    SharedString::from(id.clone()),
                    move |s, _| s.open(Page::Thread(id.clone())),
                    cx,
                )
                .w_full()
                .flex_none()
                .h(px(71.))
                .gap(px(14.))
                .pr(px(38.))
                .rounded(px(12.))
                .child(
                    div()
                        .size(px(8.))
                        .border_1()
                        .border_color(rgb(color))
                        .when(label != "Done", |d| d.bg(rgb(color))),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.))
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(14.))
                                .child(text(&t["title"]).to_owned()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.5))
                                .text_color(rgb(MUTED))
                                .child(if state.is_empty() {
                                    provider.to_owned()
                                } else {
                                    format!("{provider} · {state}")
                                }),
                        ),
                )
                .child(
                    row()
                        .w(px(136.))
                        .gap(px(6.))
                        .text_color(rgb(0xb3b3b7))
                        .text_size(px(12.))
                        .child(icon(FOLDER, 14., 0xb3b3b7))
                        .child(div().truncate().child(folder(text(&t["cwd"])).to_owned())),
                )
                .child(
                    div()
                        .w(px(76.))
                        .font_family("Menlo")
                        .text_size(px(11.5))
                        .text_color(rgb(color))
                        .child(label),
                )
                .child(
                    div()
                        .w(px(76.))
                        .font_family("Menlo")
                        .text_size(px(11.5))
                        .text_right()
                        .text_color(rgb(MUTED))
                        .child(stamp),
                ),
            )
        }
        if count == 0 {
            rows = rows.child(div().p(px(34.)).text_color(rgb(MUTED)).text_center().child(
                if self.filter == "Done" {
                    "No finished threads yet".into()
                } else {
                    format!("No {} threads", self.filter.to_lowercase())
                },
            ))
        }
        col()
            .w(px(880.))
            .h_full()
            .pb(px(14.))
            .child(header)
            .child(rows)
    }

    pub fn options(&self, cx: &Context<Self>) -> Div {
        let mut layer = div()
            .absolute()
            .bottom(px(14.))
            .right(px(14.))
            .w(px(34.))
            .h(px(34.));
        let update = matches!(
            text(&self.updates["state"]["_tag"]),
            "Available" | "Ready" | "Downloading"
        );
        if self.menu {
            let mut menu = col()
                .absolute()
                .right_0()
                .bottom(px(40.))
                .w(px(244.))
                .p(px(5.))
                .bg(rgb(0x19191a))
                .border_1()
                .border_color(rgb(0x333334))
                .rounded(px(13.))
                .shadow_lg()
                .text_size(px(13.))
                .occlude();
            let settings = self.page == Page::Settings;
            for (name, path, hint) in [
                (
                    "Default folder",
                    FOLDER,
                    folder(text(&self.settings["defaultCwd"])),
                ),
                ("Voice guide", GUIDE, "?"),
                (
                    if settings {
                        "Close settings"
                    } else {
                        "Settings"
                    },
                    SETTINGS,
                    if update { "Update" } else { "⌘," },
                ),
            ] {
                if name == "Default folder" && self.page != Page::Board {
                    continue;
                }
                menu = menu.child(
                    button(
                        name,
                        move |s, _| {
                            s.menu = false;
                            match name {
                                "Default folder" => s.send("dialog.pickFolder"),
                                "Voice guide" => s.guide = true,
                                "Settings" => s.open(Page::Settings),
                                _ => s.close_page(),
                            }
                        },
                        cx,
                    )
                    .h(px(36.))
                    .gap(px(10.))
                    .child(icon(path, 16., 0xb3b3b7))
                    .child(name)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_right()
                            .truncate()
                            .text_color(rgb(MUTED))
                            .text_size(px(12.))
                            .child(hint.to_owned()),
                    ),
                )
            }
            layer = layer.child(menu);
        }
        layer
            .on_mouse_down_out(cx.listener(|s, e: &MouseDownEvent, win, cx| {
                if !s.menu {
                    return;
                }
                let bounds = win.viewport_size();
                let right = bounds.width - e.position.x;
                let bottom = bounds.height - e.position.y;
                if right >= px(14.) && right <= px(258.) && bottom >= px(54.) && bottom <= px(174.)
                {
                    return;
                }
                s.menu = false;
                cx.notify();
            }))
            .child(
                button("options", |s, _| s.menu = !s.menu, cx)
                    .size(px(34.))
                    .gap(px(3.))
                    .when(self.menu, |d| d.bg(rgb(0x202021)))
                    .children((0..3).map(|i| {
                        div()
                            .size(px(3.))
                            .flex_none()
                            .rounded_full()
                            .bg(rgb(if i == 2 && update { BLUE } else { 0xb3b3b7 }))
                    })),
            )
    }

    pub fn guide_panel(&self, cx: &Context<Self>) -> Div {
        let mut card=col().w(px(540.)).p(px(26.)).rounded(px(20.)).bg(rgb(0x151516)).border_1().border_color(rgb(0x303032)).occlude()
            .child(row().justify_between().child(heading("Voice guide")).child(button("dismiss-guide",|s,_|s.guide=false,cx).child(icon(CLOSE,16.,MUTED))))
            .child(div().my(px(14.)).text_color(rgb(0xb3b3b7)).child("Press Space to start a conversation. Press it again to stop listening. Your threads keep running."));
        for (label, example) in [
            (
                "Start a thread",
                "Build a landing page in the studio project.",
            ),
            ("Choose an agent", "Use Codex to review the landing page."),
            (
                "Plan first",
                "Plan a new settings page. Wait for my approval.",
            ),
            (
                "Use the screen",
                "Look at this error on my screen and fix it.",
            ),
            (
                "Check progress",
                "What’s the landing page thread working on?",
            ),
            ("Review a request", "Allow it. Or decline it."),
            ("Follow up", "Tell that thread to add a dark theme."),
            ("Stop work", "Stop the landing page thread."),
        ] {
            card = card.child(
                row()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .py(px(11.))
                    .child(div().w(px(165.)).text_color(rgb(0xb3b3b7)).child(label))
                    .child(div().flex_1().child(format!("“{example}”"))),
            )
        }
        row()
            .absolute()
            .inset_0()
            .justify_center()
            .bg(rgba(0x000000b0))
            .occlude()
            .child(
                card.on_mouse_down_out(cx.listener(|s, _, _, cx| {
                    s.guide = false;
                    cx.notify()
                }))
                .child(
                    div()
                        .mt(px(12.))
                        .text_color(rgb(0xb3b3b7))
                        .child("Click a thread to read it. Press Esc to go back."),
                ),
            )
    }
}
