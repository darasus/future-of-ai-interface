use super::*;
use chrono::{DateTime, Local};

pub const CLOSE: &str = "M6 6l12 12 M18 6L6 18";
const FOLDER: &str = "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";
const SETTINGS: &str = "M4 7h10 M18 7h2 M4 17h2 M10 17h10 M17 7a2 2 0 1 0-4 0a2 2 0 1 0 4 0 M10 17a2 2 0 1 0-4 0a2 2 0 1 0 4 0";
const GUIDE: &str = "M12 6Q7 3 2 5v14q5-2 10 1 M12 6q5-3 10-1v14q-5-2-10 1 M12 6v14";

pub fn status(t: &Value) -> (&'static str, &'static str, u32) {
    match text(&t["status"]) {
        "done" => ("Done", "Done", 0x72cfb7),
        "error" => ("Failed", "Failed", 0xf28a8f),
        "waiting" => ("Active", "Needs you", 0xffbf69),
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
    button("close", |s, _| s.close_page(), cx).child(icon(CLOSE, 16., SECONDARY))
}
impl Board {
    pub fn board_panel(&self, cx: &Context<Self>) -> Div {
        let mut filters = row().gap(px(2.)).text_size(px(12.5)).text_color(rgb(MUTED));
        for category in ["All", "Active", "Done", "Failed"] {
            if category == "Failed"
                && self.filter != category
                && !self.threads.iter().any(|t| t["status"] == "error")
            {
                continue;
            }
            filters = filters.child(
                button(category, move |s, _| s.filter = category, cx)
                    .when(self.filter == category, |d| d.text_color(rgb(BLUE)))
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
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Threads"),
            )
            .child(
                filters
                    .child(div().mx(px(4.)).h(px(18.)).w(px(1.)).bg(rgb(LINE)))
                    .child(
                        button("expand", |s, _| s.expanded = !s.expanded, cx)
                            .child(icon(expand, 16., SECONDARY)),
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
            let project = t["worktree"]["repo"]
                .as_str()
                .unwrap_or_else(|| text(&t["cwd"]));
            let stamp = date(t["updatedAt"].as_i64().unwrap_or_default());
            let done = category == "Done";
            let mut context = format!("{provider}  ·  {}", folder(project));
            if !done {
                context.push_str(&format!("  ·  {stamp}"));
            }
            if !state.is_empty() {
                context.push_str(&format!("  ·  {state}"));
            }
            rows = rows.child(
                button(
                    SharedString::from(id.clone()),
                    move |s, _| s.open(Page::Thread(id.clone())),
                    cx,
                )
                .role(Role::Button)
                .aria_label(format!("{} · {label} · {context}", text(&t["title"])))
                .group("thread-row")
                .w_full()
                .flex_none()
                .h(px(63.))
                .gap(px(18.))
                .rounded(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.5))
                        .text_color(rgb(if done { SECONDARY } else { TEXT }))
                        .child(text(&t["title"]).to_owned()),
                )
                .relative()
                .child(
                    div()
                        .absolute()
                        .left(px(10.))
                        .right(px(110.))
                        .top(px(43.))
                        .opacity(0.)
                        .group_hover("thread-row", |d| d.opacity(1.))
                        .text_size(px(12.))
                        .truncate()
                        .text_color(rgb(MUTED))
                        .child(context),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(12.5))
                        .text_color(rgb(if done { MUTED } else { color }))
                        .child(if done { stamp } else { label.to_owned() }),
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
            .w(px(740.))
            .max_w_full()
            .px(px(10.))
            .h_full()
            .pb(px(14.))
            .child(header)
            .child(rows)
    }

    pub fn toolbar(&self, cx: &Context<Self>) -> Div {
        let settings = self.page == Page::Settings;
        let update = matches!(
            text(&self.updates["state"]["_tag"]),
            "Available" | "Ready" | "Downloading"
        );
        row()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(44.))
            .pl(px(85.))
            .pr(px(16.))
            .gap(px(4.))
            .text_size(px(12.5))
            .text_color(rgb(MUTED))
            .when(self.page == Page::Board, |d| {
                d.child(
                    button("folder", |s, _| s.send("dialog.pickFolder"), cx)
                        .gap(px(8.))
                        .child(icon(FOLDER, 15., MUTED))
                        .child(
                            div().max_w(px(220.)).truncate().child(
                                match folder(text(&self.settings["defaultCwd"])) {
                                    "" => "Default folder",
                                    name => name,
                                }
                                .to_owned(),
                            ),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .on_mouse_down(MouseButton::Left, |_, win, _| win.start_window_move()),
            )
            .child(
                button("guide", |s, _| s.guide = true, cx)
                    .role(Role::Button)
                    .aria_label("Voice guide")
                    .child(icon(GUIDE, 16., MUTED)),
            )
            .child(
                button(
                    "settings",
                    move |s, _| {
                        if settings {
                            s.close_page()
                        } else {
                            s.open(Page::Settings)
                        }
                    },
                    cx,
                )
                .role(Role::Button)
                .aria_label(if settings {
                    "Close settings"
                } else {
                    "Settings"
                })
                .gap(px(8.))
                .child(icon(SETTINGS, 17., if settings { BLUE } else { MUTED }))
                .when(update, |d| {
                    d.child(div().size(px(6.)).rounded_full().bg(rgb(BLUE)))
                }),
            )
    }

    pub fn guide_panel(&self, cx: &Context<Self>) -> Div {
        let mut card=col().w(px(590.)).p(px(26.)).rounded(px(10.)).bg(rgb(0x081722)).border_1().border_color(rgb(0x265063)).occlude()
            .child(row().justify_between().child(heading("Voice guide")).child(button("dismiss-guide",|s,_|s.guide=false,cx).child(icon(CLOSE,16.,MUTED))))
            .child(div().my(px(14.)).text_color(rgb(SECONDARY)).child("Press Space to start a conversation. Press it again to stop listening. Your threads keep running."));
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
                    .child(div().w(px(165.)).text_color(rgb(BLUE)).child(label))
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
                        .text_color(rgb(SECONDARY))
                        .child("Click a thread to read it. Press Esc to go back."),
                ),
            )
    }
}
