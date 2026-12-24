use super::*;
use panels::{close, heading};

fn group(title: &'static str) -> Div {
    col()
        .flex_none()
        .gap(px(12.))
        .py(px(20.))
        .border_t_1()
        .border_color(rgb(LINE))
        .child(
            div()
                .font_family("Menlo")
                .text_color(rgb(BLUE))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_uppercase()),
        )
}
impl Board {
    fn save_field(&mut self) {
        if let Some(key) = self.field
            && !self.edit.trim().is_empty()
        {
            self.engine
                .send("settings.update", json!({(key):self.edit.trim()}));
            self.edit.clear();
            self.field = None;
        }
    }
    pub fn edit_key(&mut self, k: &Keystroke, cx: &Context<Self>) {
        let s = match k.key.as_str() {
            "enter" => return self.save_field(),
            "a" if k.modifiers.platform => {
                self.select_all = true;
                return;
            }
            "v" if k.modifiers.platform => cx
                .read_from_clipboard()
                .and_then(|v| v.text())
                .unwrap_or_default(),
            "backspace" | "delete" => {
                if self.select_all {
                    self.edit.clear()
                } else {
                    self.edit.pop();
                }
                self.select_all = false;
                return;
            }
            _ if k.modifiers.platform || k.modifiers.control => return,
            _ => k.key_char.clone().unwrap_or_default(),
        };
        if s.is_empty() {
            return;
        }
        if self.select_all {
            self.edit.clear();
            self.select_all = false;
        }
        self.edit.extend(
            s.chars()
                .filter(|c| !c.is_control())
                .take(1024usize.saturating_sub(self.edit.len())),
        );
    }

    fn input(&self, key: &'static str, label: &'static str, cx: &Context<Self>) -> Div {
        let selected = self.field == Some(key);
        let value = if selected {
            if key == "openAiKey" {
                "•".repeat(self.edit.chars().count().min(36))
            } else {
                self.edit.clone()
            }
        } else {
            text(&self.settings[key]).to_owned()
        };
        let mut line = row()
            .gap(px(10.))
            .child(div().w(px(128.)).text_color(rgb(SECONDARY)).child(label));
        let field = button(
            key,
            move |s, _| {
                if s.field != Some(key) {
                    s.field = Some(key);
                    s.edit = text(&s.settings[key]).to_owned();
                    s.select_all = true;
                }
            },
            cx,
        )
        .flex_1()
        .min_w_0()
        .h(px(36.))
        .justify_start()
        .border_1()
        .border_color(rgb(if selected { BLUE } else { 0x234454 }))
        .bg(rgb(0x091925))
        .cursor_text()
        .child(
            div()
                .truncate()
                .when(selected && self.select_all, |d| d.bg(rgb(0x16607b)))
                .when(value.is_empty(), |d| d.text_color(rgb(MUTED)))
                .child(if value.is_empty() {
                    if key == "openAiKey" {
                        "Paste your OpenAI key".to_owned()
                    } else {
                        "Enter model".to_owned()
                    }
                } else {
                    value
                }),
        )
        .when(selected, |d| {
            d.child(div().w(px(1.)).h(px(16.)).bg(rgb(BLUE)))
        });
        line = line.child(field);
        if selected {
            line = line.child(
                button("save", |s, _| s.save_field(), cx)
                    .bg(rgb(LINE))
                    .child(if key == "openAiKey" {
                        "Save key"
                    } else {
                        "Save"
                    }),
            )
        } else if key == "openAiKey" && self.settings["hasOpenAiKey"] == true {
            line = line.child(
                button(
                    "clear",
                    |s, _| s.engine.send("settings.update", json!({"openAiKey":""})),
                    cx,
                )
                .text_color(rgb(MUTED))
                .child("Remove"),
            )
        }
        line
    }
    fn shortcuts(&self, cx: &Context<Self>) -> Div {
        if !Engine::packaged() || std::env::var_os("FAI_DATA_DIR").is_some() {
            return div().text_color(rgb(MUTED)).child(
                "Press Space in this window. Global shortcuts are disabled in this test copy.",
            );
        }
        let mut choices = row().gap(px(4.)).child("Global shortcut");
        for (binding, label) in [
            (None, "Off"),
            (Some("Control+Shift+Space"), "⌃⇧Space"),
            (Some("Alt+Space"), "⌥Space"),
            (Some("Control+Alt+Command+Space"), "⌃⌥⌘Space"),
        ] {
            choices = choices.child(
                button(
                    label,
                    move |s, _| {
                        s.engine
                            .send("settings.update", json!({"voiceShortcut":binding}))
                    },
                    cx,
                )
                .when(self.settings["voiceShortcut"].as_str() == binding, |d| {
                    d.bg(rgb(LINE)).text_color(rgb(BLUE))
                })
                .child(label),
            );
        }
        col().child(choices).when(
            self.settings["voiceShortcut"].is_string()
                && self.settings["voiceShortcutActive"] == false,
            |d| {
                d.child(
                    div()
                        .text_color(rgb(0xf3cb90))
                        .child("Shortcut unavailable. Choose another combination."),
                )
            },
        )
    }
    fn update_section(&self, modes: Div, cx: &Context<Self>) -> Div {
        let state = &self.updates["state"];
        let version = text(&state["version"]);
        let (label, action) = match text(&state["_tag"]) {
            "Available" => (
                format!("Version {version} available"),
                Some(("Download", "updates.download")),
            ),
            "Ready" => (
                format!("Version {version} ready"),
                Some(("Restart to update", "updates.install")),
            ),
            "Downloading" => (
                format!(
                    "Downloading {version} · {:.0}%",
                    state["percent"].as_f64().unwrap_or_default()
                ),
                None,
            ),
            "Checking" => ("Checking for updates…".to_owned(), None),
            "Installing" => ("Restarting…".to_owned(), None),
            "Unavailable" => return group("Updates").child(text(&state["reason"]).to_owned()),
            tag => (
                if tag == "Failed" {
                    text(&state["message"]).to_owned()
                } else {
                    format!(
                        "Version {}{}",
                        text(&self.updates["current"]),
                        if tag == "UpToDate" {
                            " · Up to date"
                        } else {
                            ""
                        }
                    )
                },
                Some(("Check for updates", "updates.check")),
            ),
        };
        let mut status = row().gap(px(12.)).child(div().flex_1().child(label));
        if let Some((title, method)) = action {
            status = status.child(
                button("update-action", move |s, _| s.send(method), cx)
                    .bg(rgb(LINE))
                    .child(title),
            )
        }
        group("Updates")
            .child(status)
            .when(self.updates["notes"].is_string(), |d| {
                d.child(
                    div()
                        .text_color(rgb(MUTED))
                        .child(text(&self.updates["notes"]).to_owned()),
                )
            })
            .child(modes)
    }
    pub fn settings_panel(&self, cx: &Context<Self>) -> Div {
        let settings = &self.settings;
        let key = settings["hasOpenAiKey"] == true;
        let login = settings["preferSubscription"] == true;
        let mut providers = row().gap(px(6.));
        for (provider, label) in [("claude", "Claude"), ("codex", "Codex")] {
            providers = providers.child(
                button(
                    provider,
                    move |s, _| {
                        s.engine
                            .send("settings.update", json!({"defaultProvider":provider}))
                    },
                    cx,
                )
                .when(
                    settings["defaultProvider"].as_str().unwrap_or("claude") == provider,
                    |d| d.bg(rgb(LINE)).text_color(rgb(BLUE)),
                )
                .child(label),
            )
        }
        let mut memory = group("Memory");
        for note in list(&self.memories) {
            let id = text(&note["id"]).to_owned();
            memory = memory.child(
                row()
                    .gap(px(10.))
                    .child(div().flex_1().child(text(&note["text"]).to_owned()))
                    .child(
                        button(
                            SharedString::from(id.clone()),
                            move |s, _| s.engine.send("memory.remove", json!({"id":id})),
                            cx,
                        )
                        .child("Forget"),
                    ),
            )
        }
        if list(&self.memories).is_empty() {
            memory = memory.child(
                div()
                    .text_color(rgb(MUTED))
                    .child("Ask the assistant to remember something for future conversations."),
            )
        }
        let mut modes = row().gap(px(6.));
        for (mode, label) in [
            ("offer", "Ask first"),
            ("download", "Download"),
            ("install", "Install"),
        ] {
            modes = modes.child(
                button(
                    mode,
                    move |s, _| s.engine.send("updates.setMode", json!({"mode":mode})),
                    cx,
                )
                .when(self.updates["mode"] == mode, |d| {
                    d.bg(rgb(LINE)).text_color(rgb(BLUE))
                })
                .child(label),
            )
        }
        let body = col()
            .min_h_0()
            .id("settings-scroll")
            .overflow_y_scroll()
            .child(
                group("Live voice")
                    .child(div().text_color(rgb(SECONDARY)).child(if key {
                        "OpenAI API key configured"
                    } else {
                        "Add an OpenAI API key to talk to the board"
                    }))
                    .child(self.input("openAiKey", "OpenAI API key", cx))
                    .child(self.input("voiceModel", "Voice model", cx))
                    .child(self.input("voiceBackendModel", "Reasoning model", cx))
                    .child(self.shortcuts(cx)),
            )
            .child(
                group("Coding agents")
                    .child(
                        row()
                            .justify_between()
                            .child("Default agent")
                            .child(providers),
                    )
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .child("Name either agent by voice for a new thread. For Codex, install the CLI and run codex login in Terminal."),
                    )
                    .when(!text(&self.account["detail"]).is_empty(), |d| {
                        d.child(
                            div()
                                .text_color(rgb(SECONDARY))
                                .child(format!("Claude · {}", text(&self.account["detail"]))),
                        )
                    })
                    .child(
                        button(
                            "login",
                            move |s, _| {
                                s.engine
                                    .send("settings.update", json!({"preferSubscription":!login}))
                            },
                            cx,
                        )
                        .justify_start()
                        .gap(px(10.))
                        .child(
                            div()
                                .size(px(14.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(rgb(MUTED))
                                .when(login, |d| d.bg(rgb(BLUE)).border_color(rgb(BLUE))),
                        )
                        .child("Use my Claude login"),
                    )
                    .child(
                        row()
                            .gap(px(16.))
                            .child("Default folder")
                            .child(
                                div()
                                    .truncate()
                                    .flex_1()
                                    .text_size(px(12.))
                                    .text_color(rgb(MUTED))
                                    .child(text(&settings["defaultCwd"]).to_owned()),
                            )
                            .child(
                                button("change", |s, _| s.send("dialog.pickFolder"), cx)
                                    .bg(rgb(LINE))
                                    .child("Change"),
                            ),
                    ),
            )
            .child(memory)
            .child(self.update_section(modes, cx));
        col()
            .h_full()
            .w(px(720.))
            .child(
                row()
                    .justify_between()
                    .pb(px(16.))
                    .child(heading("Settings"))
                    .child(close(cx)),
            )
            .child(body)
    }
}
