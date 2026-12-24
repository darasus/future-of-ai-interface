use super::*;
use panels::{close, heading, status};
use reader::Reader;
fn note(s: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.5))
        .text_color(rgb(MUTED))
        .child(s.into())
}
fn file_format(ext: &str) -> Option<&'static str> {
    match ext {
        "md" | "mdx" | "mdown" | "markdown" | "mkdn" | "mkd" => Some("markdown"),
        "htm" | "html" => Some("html"),
        _ => None,
    }
}
fn metadata(t: &Value) -> String {
    let mut parts =
        vec![folder(t["worktree"]["repo"].as_str().unwrap_or(text(&t["cwd"]))).to_owned()];
    if let Some(branch) = t["worktree"]["branch"].as_str() {
        parts.push(branch.into())
    }
    parts.push(
        if t["provider"] == "codex" {
            "Codex"
        } else {
            "Claude"
        }
        .into(),
    );
    if let Some(model) = t["model"].as_str() {
        parts.push(
            model
                .trim_start_matches("claude-")
                .split('[')
                .next()
                .unwrap_or_default()
                .into(),
        )
    }
    if let Some(effort) = t["effort"].as_str() {
        parts.push(format!("{effort} effort"))
    }
    let cost = t["stats"]["costUsd"].as_f64().unwrap_or_default();
    if let Some(budget) = t["budgetUsd"].as_f64() {
        parts.push(format!("${cost:.2} of ${budget:.2}"))
    } else if cost >= 0.005 {
        parts.push(format!("${cost:.2}"))
    }
    if t["permissionMode"] == "plan" {
        parts.push("Planning".into())
    }
    parts.join("  ·  ")
}

impl Board {
    pub fn refresh_file(&mut self, previous: &Value) {
        let Some((id, _)) = &self.artifact else {
            return;
        };
        let files = list(&self.detail["artifacts"]);
        let before = list(&previous["artifacts"]).iter().find(|f| f["id"] == *id);
        let after = files.iter().find(|f| f["id"] == *id);
        if after == before {
            return;
        }
        if after.is_some() {
            if self.files {
                self.reader.clear()
            }
            self.engine.send(
                "artifacts.read",
                json!({"threadId":self.detail["id"],"artifactId":id}),
            );
        } else {
            self.picture = None;
            self.artifact = None;
            if self.files {
                self.reader.clear();
                if let Some(first) = files.first() {
                    self.select_file(text(&first["id"]).to_owned())
                } else {
                    self.files = false
                }
            }
        }
    }
    pub fn select_file(&mut self, id: String) {
        self.reader.clear();
        self.file_scroll = ScrollHandle::new();
        self.files = true;
        self.source = false;
        self.engine.send(
            "artifacts.read",
            json!({"threadId":self.detail["id"],"artifactId":id}),
        );
        self.picture = None;
        self.artifact = Some((id, Value::Null));
    }
    fn files_panel(&self, reader: &mut Reader, cx: &Context<Self>) -> Div {
        let mut tabs = row()
            .flex_none()
            .id("files-list")
            .overflow_x_scroll()
            .gap(px(4.));
        for file in list(&self.detail["artifacts"]) {
            let id = text(&file["id"]).to_owned();
            let selected = self.artifact.as_ref().is_some_and(|(key, _)| *key == id);
            tabs = tabs.child(
                button(
                    SharedString::from(id.clone()),
                    move |s, _| s.select_file(id.clone()),
                    cx,
                )
                .flex_none()
                .when(selected, |d| d.bg(rgb(LINE)))
                .child(text(&file["relPath"]).to_owned()),
            )
        }
        let mut panel = col().flex_1().min_h_0().gap(px(10.));
        if let Some((id, file)) = &self.artifact {
            let args = json!({"threadId":self.detail["id"],"artifactId":id});
            let ext = text(&file["path"])
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let preview = match text(&file["format"]) {
                "html" => Some("html"),
                "text" => file_format(&ext),
                _ => None,
            };
            let mut bar = row()
                .justify_between()
                .flex_none()
                .child(tabs.min_w_0().flex_1());
            if preview.is_some() {
                bar = bar.child(
                    button(
                        "source",
                        |s, _| {
                            s.source = !s.source;
                            s.reader.clear();
                            s.file_scroll = ScrollHandle::new();
                        },
                        cx,
                    )
                    .child(if self.source { "Preview" } else { "Source" }),
                );
            }
            bar = bar.child(
                button(
                    "reveal",
                    move |s, _| s.engine.send("artifacts.reveal", args.clone()),
                    cx,
                )
                .text_color(rgb(BLUE))
                .child("Show in Finder"),
            );
            let body = match text(&file["format"]) {
                "binary" => "Open this file in Finder.",
                "missing" => "This file is no longer available.",
                "image" => "Open this image in Finder.",
                "" => "Loading…",
                _ => text(&file["text"]),
            };
            panel = panel.child(bar);
            if let Some(image) = &self.picture {
                return panel.child(
                    img(image.clone())
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .object_fit(ObjectFit::Contain),
                );
            }
            let kind = if !self.source { preview } else { None };
            let format = match text(&file["format"]) {
                "html" | "text" => kind
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("code:{ext}")),
                _ => "plain".to_owned(),
            };
            let mut view = col()
                .text_size(px(14.))
                .line_height(px(22.))
                .gap(px(10.))
                .child(
                    reader
                        .doc(
                            if body.is_empty() { "Empty file" } else { body },
                            if body.is_empty() { "plain" } else { &format },
                            self,
                            cx,
                        )
                        .flex_none(),
                );
            if file["truncated"] == true {
                view = view.child(note("Preview truncated. Open the full file in Finder."));
            }
            panel = panel.child(self.viewport(view, cx));
        }
        panel
    }
    pub fn thread_panel(&mut self, cx: &Context<Self>) -> Div {
        let mut reader = std::mem::take(&mut self.reader);
        reader.begin();
        let panel = self.render_thread(&mut reader, cx);
        self.reader = reader;
        panel
    }
    fn render_thread(&self, reader: &mut Reader, cx: &Context<Self>) -> Div {
        let t = &self.detail;
        let files = list(&t["artifacts"]);
        let (.., label, color) = status(t);
        let mut head = row()
            .flex_none()
            .justify_between()
            .border_b_1()
            .border_color(rgb(LINE))
            .pb(px(16.))
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .child(
                        heading(if t.is_null() {
                            "Opening thread"
                        } else {
                            text(&t["title"])
                        })
                        .truncate(),
                    )
                    .child(
                        row()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child(div().text_color(rgb(color)).child(label))
                            .child(div().truncate().child(metadata(t)))
                            .when(t["permissionMode"] == "bypassPermissions", |d| {
                                d.child(div().text_color(rgb(0xf28a8f)).child("Bypass"))
                            }),
                    ),
            );
        if reader
            .copied
            .is_some_and(|at| at.elapsed() < Duration::from_millis(1450))
        {
            head = head.child(note("Copied").pr(px(10.)));
        } else if reader.selected() {
            head = head.child(
                button(
                    "copy-selection",
                    |s, cx| s.copy_text(s.reader.selection_text(), cx),
                    cx,
                )
                .text_color(rgb(BLUE))
                .child("Copy"),
            );
        }
        if !files.is_empty() {
            let first = text(&files[0]["id"]).to_owned();
            head = head.child(
                button(
                    "files",
                    move |s, _| {
                        s.reader.clear();
                        s.files = !s.files;
                        if s.files && s.artifact.is_none() {
                            s.select_file(first.clone())
                        }
                    },
                    cx,
                )
                .when(self.files, |d| d.bg(rgb(LINE)))
                .child(if self.files {
                    "Thread".to_owned()
                } else {
                    format!(
                        "{} file{}",
                        files.len(),
                        if files.len() == 1 { "" } else { "s" }
                    )
                }),
            );
        }
        if let Some(id) = t["id"].as_str() {
            let id = id.to_owned();
            head = head.child(
                button(
                    "delete",
                    move |s, _| {
                        if s.confirm_delete {
                            s.engine.send("threads.delete", json!({"id":id}));
                            s.confirm_delete = false
                        } else {
                            s.confirm_delete = true
                        }
                    },
                    cx,
                )
                .when(self.confirm_delete, |d| {
                    d.text_color(rgb(0xf28a8f)).child("Delete thread?")
                })
                .when(!self.confirm_delete, |d| {
                    d.child(icon(
                        "M4 7h16 M9 7V4h6v3 M6 7l1 14h10l1-14 M10 11v6 M14 11v6",
                        16.,
                        MUTED,
                    ))
                }),
            )
        }
        let mut panel = col()
            .w(px(800.))
            .h_full()
            .gap(px(16.))
            .child(head.child(close(cx)));
        if self.files {
            return panel.child(self.files_panel(reader, cx));
        }
        let items = list(&t["items"]);
        let mut log = col()
            .gap(px(17.))
            .text_size(px(14.))
            .line_height(px(22.))
            .pb(px(10.));
        for turn in items.chunk_by(|_, next| next["_tag"] != "User") {
            if let Some(item) = turn.first().filter(|v| v["_tag"] == "User") {
                let mut asked = reader
                    .doc(text(&item["text"]), "markdown", self, cx)
                    .flex_none()
                    .bg(rgb(0x0b2433))
                    .border_l_2()
                    .border_color(rgb(BLUE))
                    .rounded(px(4.))
                    .p(px(14.));
                if item["screenshot"] == true {
                    asked = asked.child(note("Screen included"))
                }
                if item["undone"] == true {
                    asked = asked.child(note("File changes undone"))
                }
                log = log.child(asked);
            }
            for item in turn
                .iter()
                .filter(|v| v["_tag"] == "Tasks" && !list(&v["todos"]).is_empty())
            {
                log = log.child(self.tasks(item, reader, cx));
            }
            let tools: Vec<_> = turn.iter().filter(|v| v["_tag"] == "Tool").collect();
            let last_work = turn.iter().rposition(|v| {
                matches!(
                    text(&v["_tag"]),
                    "Tool" | "Question" | "Plan" | "Permission"
                )
            });
            let step = |i: usize, v: &Value| {
                !tools.is_empty()
                    && match text(&v["_tag"]) {
                        "Tool" => true,
                        "Assistant" => last_work.is_some_and(|n| i < n),
                        "Permission" => v["status"] != "pending",
                        "Notice" => v["level"] != "error",
                        _ => false,
                    }
            };
            if !tools.is_empty() {
                let key = format!("turn-{}", text(&turn[0]["id"]));
                let mut group =
                    col()
                        .flex_none()
                        .gap(px(7.))
                        .child(self.disclosure(&key, summary(&tools), cx));
                if self.disclosures.contains(&key) {
                    let mut steps = col()
                        .gap(px(9.))
                        .border_l_1()
                        .border_color(rgb(LINE))
                        .pl(px(14.))
                        .ml(px(10.));
                    for (i, item) in turn.iter().enumerate().filter(|(i, v)| step(*i, v)) {
                        steps = steps.child(self.item(item, i, reader, cx))
                    }
                    group = group.child(steps)
                }
                log = log.child(group);
            }
            for (i, item) in turn.iter().enumerate() {
                if !matches!(text(&item["_tag"]), "Tasks" | "User") && !step(i, item) {
                    log = log.child(self.item(item, i, reader, cx))
                }
            }
        }
        if t["status"] == "running" && !items.iter().any(|v| v["status"] == "pending") {
            let now = items
                .last()
                .filter(|v| v["_tag"] == "Tool" && v["status"] == "running")
                .map(|v| text(&v["summary"]))
                .filter(|s| !s.is_empty())
                .unwrap_or("Working…");
            log = log.child(note(now.to_owned()).text_color(rgb(BLUE)).flex_none())
        }
        if items.is_empty() && t["id"].is_string() && t["status"] != "running" {
            log = log.child(note("No messages yet."))
        }
        panel = panel.child(self.viewport(log, cx));
        panel
    }
    fn disclosure(&self, key: &str, label: String, cx: &Context<Self>) -> Stateful<Div> {
        let open = self.disclosures.contains(key);
        let id = key.to_owned();
        button(
            SharedString::from(id.clone()),
            move |s, _| {
                s.reader.clear();
                if !s.disclosures.remove(&id) {
                    s.disclosures.insert(id.clone());
                }
            },
            cx,
        )
        .justify_start()
        .gap(px(6.))
        .px(px(4.))
        .text_size(px(13.))
        .text_color(rgb(SECONDARY))
        .child(icon(
            if open { "M6 9l6 6 6-6" } else { "M9 6l6 6-6 6" },
            14.,
            MUTED,
        ))
        .child(div().truncate().child(label))
    }
    fn tasks(&self, item: &Value, r: &mut Reader, cx: &Context<Self>) -> Div {
        let todos = list(&item["todos"]);
        let done = todos.iter().filter(|v| v["status"] == "completed").count();
        let bar = div().h(px(3.)).w(px(90.)).bg(rgb(LINE)).child(
            div()
                .h_full()
                .bg(rgb(BLUE))
                .w(relative(done as f32 / todos.len() as f32)),
        );
        let mut view = col().flex_none().gap(px(4.)).child(
            row()
                .gap(px(10.))
                .child(note(format!("Tasks    {done} of {}", todos.len())))
                .child(bar),
        );
        for todo in todos {
            let (mark, color, body) = match text(&todo["status"]) {
                "completed" => ("✓", MUTED, text(&todo["content"])),
                "in_progress" => (
                    "●",
                    BLUE,
                    todo["activeForm"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(text(&todo["content"])),
                ),
                _ => ("○", TEXT, text(&todo["content"])),
            };
            view = view.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .text_color(rgb(color))
                    .child(mark)
                    .child(r.doc(body, "markdown", self, cx).flex_1()),
            );
        }
        view
    }
    fn item(&self, item: &Value, index: usize, r: &mut Reader, cx: &Context<Self>) -> Div {
        let tag = text(&item["_tag"]);
        let state = text(&item["status"]);
        let pending = state == "pending";
        let key = item["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{tag}-{index}"));
        let open = self.disclosures.contains(&key);
        let mut card = col().flex_none().gap(px(8.)).when(pending, |d| {
            d.border_1()
                .rounded(px(6.))
                .p(px(14.))
                .border_color(rgb(0x80592e))
                .bg(rgb(0x211c16))
        });
        let hint = |s: &'static str| note(s).text_color(rgb(0xf3cb90));
        match tag {
            "Tool" | "Permission" => {
                let is_tool = tag == "Tool";
                let title = if is_tool {
                    format!(
                        "{}   ·   {}   {}",
                        text(&item["name"]),
                        state,
                        text(&item["summary"])
                    )
                } else {
                    let action = match state {
                        "pending" => "Request to use",
                        "allowed" => "Allowed",
                        _ => "Declined",
                    };
                    format!("{action} {}", text(&item["toolName"]))
                };
                card = card.child(
                    self.disclosure(&key, title, cx)
                        .when(state == "error", |d| d.text_color(rgb(0xf28a8f))),
                );
                let summary = text(&item["summary"]);
                if (!is_tool || open) && !summary.is_empty() {
                    let is_file = list(&self.detail["artifacts"])
                        .iter()
                        .any(|f| f["relPath"] == summary || f["path"] == summary);
                    card = card.child(r.doc(
                        summary,
                        if is_file { "file" } else { "plain" },
                        self,
                        cx,
                    ));
                }
                if open {
                    for (k, label) in [("input", "Input"), ("output", "Output")] {
                        let body = text(&item[k]);
                        if !body.is_empty() {
                            let kind = if k == "output" && item["name"] == "Read" {
                                let ext = summary
                                    .rsplit_once('.')
                                    .map(|(_, s)| s.to_ascii_lowercase())
                                    .unwrap_or_default();
                                file_format(&ext)
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| format!("code:{ext}"))
                            } else if body.trim_start().starts_with(['{', '[']) {
                                "code:json".into()
                            } else if k == "input" && item["name"] == "Bash" {
                                "code:sh".into()
                            } else {
                                "code:".into()
                            };
                            card = card.child(note(label)).child(r.doc(body, &kind, self, cx))
                        }
                    }
                }
                if pending {
                    card = card.child(hint("Say “allow it” or “decline it”."))
                }
            }
            "Question" => {
                let questions = list(&item["questions"]);
                for (n, q) in questions.iter().enumerate() {
                    if !text(&q["header"]).is_empty() {
                        card = card.child(note(text(&q["header"]).to_owned()))
                    }
                    card = card.child(
                        r.doc(text(&q["question"]), "markdown", self, cx)
                            .font_weight(FontWeight::SEMIBOLD),
                    );
                    if pending {
                        for opt in list(&q["options"]) {
                            card = card.child(
                                r.doc(text(&opt["label"]), "markdown", self, cx)
                                    .text_color(rgb(0x9feafa)),
                            );
                            if !text(&opt["description"]).is_empty() {
                                card = card.child(
                                    r.doc(text(&opt["description"]), "markdown", self, cx)
                                        .text_color(rgb(SECONDARY)),
                                )
                            }
                        }
                    } else {
                        card = card.child(
                            r.doc(
                                item["answers"][n].as_str().unwrap_or("No answer"),
                                "markdown",
                                self,
                                cx,
                            )
                            .text_color(rgb(BLUE)),
                        );
                    }
                }
                if pending {
                    card = card.child(hint(
                        if questions.iter().any(|q| q["multiSelect"] == true) {
                            "Say your answer. You can choose more than one."
                        } else {
                            "Say your choice or give another answer."
                        },
                    ))
                }
            }
            "Plan" => {
                if pending {
                    card = card.child(hint("Plan"))
                } else {
                    card = card.child(
                        self.disclosure(
                            &key,
                            match state {
                                "approved" => "Plan approved",
                                "changed" => "Changes requested",
                                _ => "Plan unanswered",
                            }
                            .into(),
                            cx,
                        ),
                    );
                    if !text(&item["changes"]).is_empty() {
                        card = card.child(r.doc(text(&item["changes"]), "markdown", self, cx))
                    }
                }
                if open || pending {
                    card = card.child(r.doc(text(&item["plan"]), "markdown", self, cx))
                }
                if pending {
                    card = card.child(hint("Say “go ahead” or describe what to change."))
                }
            }
            _ => {
                card = card
                    .child(r.doc(text(&item["text"]), "markdown", self, cx))
                    .when(tag == "Notice", |d| {
                        d.text_color(rgb(if item["level"] == "error" {
                            0xf28a8f
                        } else {
                            MUTED
                        }))
                    })
            }
        }
        card
    }
}
fn summary(tools: &[&Value]) -> String {
    let mut parts = vec![];
    for (count, label) in [
        (tools.len(), "step"),
        (
            tools
                .iter()
                .filter(|v| {
                    matches!(
                        text(&v["name"]),
                        "Write" | "Edit" | "MultiEdit" | "NotebookEdit"
                    )
                })
                .count(),
            "edit",
        ),
        (
            tools.iter().filter(|v| v["name"] == "Bash").count(),
            "command",
        ),
        (
            tools.iter().filter(|v| v["status"] == "error").count(),
            "failed",
        ),
    ] {
        if count > 0 {
            parts.push(format!(
                "{count} {label}{}",
                if count == 1 || label == "failed" {
                    ""
                } else {
                    "s"
                }
            ))
        }
    }
    parts.join("  ·  ")
}
