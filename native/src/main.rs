mod art;
mod document;
mod engine;
mod matrix;
mod panels;
#[cfg(feature = "snapshots")]
mod preview;
mod reader;
mod settings;
mod thread;
mod voice;
use engine::{Engine, Event, Spectrum};
use gpui::{AnimationExt as _, prelude::*, *};
use matrix::{Matrix, Mode};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const TEXT: u32 = 0xe3ecf2;
const SECONDARY: u32 = 0xb0beca;
const MUTED: u32 = 0x8a9baa;
const BLUE: u32 = 0x77deed;
const LINE: u32 = 0x1d2b37;

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn folder(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
}
fn row() -> Div {
    div().flex().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn icon(path: &str, size: f32, color: u32) -> Svg {
    let image = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"#
    );
    svg()
        .data(image.as_bytes())
        .size(px(size))
        .text_color(rgb(color))
        .flex_none()
}
fn button(
    id: impl Into<ElementId>,
    action: impl Fn(&mut Board, &mut Context<Board>) + 'static,
    cx: &Context<Board>,
) -> Stateful<Div> {
    row()
        .id(id)
        .cursor_pointer()
        .justify_center()
        .rounded(px(5.))
        .h(px(30.))
        .px(px(10.))
        .hover(|s| s.bg(rgba(0xb2eaff0b)))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            action(this, cx);
            cx.notify();
        }))
}

#[derive(Default, PartialEq, Clone)]
enum Page {
    #[default]
    Board,
    Settings,
    Thread(String),
}
struct Board {
    focus: FocusHandle,
    engine: Engine,
    disconnected: bool,
    settings: Value,
    account: Value,
    memories: Value,
    updates: Value,
    page: Page,
    threads: Vec<Value>,
    detail: Value,
    background: std::sync::Arc<RenderImage>,
    dial: std::sync::Arc<RenderImage>,
    picture: Option<std::sync::Arc<Image>>,
    previous: Page,
    confirm_delete: bool,
    files: bool,
    artifact: Option<(String, Value)>,
    expanded: bool,
    filter: &'static str,
    guide: bool,
    error: String,
    field: Option<&'static str>,
    edit: String,
    select_all: bool,
    last: Instant,
    matrix: Matrix,
    spectrum: Spectrum,
    activity: String,
    ticker: voice::Ticker,
    welcome: f32,
    scroll: ScrollHandle,
    file_scroll: ScrollHandle,
    reader: reader::Reader,
    disclosures: std::collections::HashSet<String>,
    source: bool,
    #[cfg(feature = "snapshots")]
    snapshot: Option<(String, u8)>,
}

impl Board {
    fn new(win: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        win.focus(&focus, cx);
        #[cfg(feature = "snapshots")]
        let preview = std::env::var("FAI_SNAPSHOT").ok();
        #[cfg(not(feature = "snapshots"))]
        let preview: Option<String> = None;
        let engine = if preview.is_none() {
            let (engine, rx) = Engine::spawn()
                .expect("Could not start voice services. Run pnpm install and pnpm build first.");
            cx.spawn(async move |this, cx| {
                while let Ok(event) = rx.recv().await {
                    if this
                        .update(cx, |board, cx| {
                            match event {
                                Event::Audio(audio) => board.spectrum = audio,
                                Event::Message(msg) => board.message(msg, cx),
                                Event::Closed if Engine::packaged() => cx.quit(),
                                Event::Closed => {
                                    board.disconnected = true;
                                    board.matrix.mode = Mode::Off;
                                    board.error =
                                        "Voice services stopped. Restart the app to reconnect."
                                            .into();
                                }
                            }
                            cx.notify()
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            engine
        } else {
            #[cfg(feature = "snapshots")]
            {
                Engine::offline()
            }
            #[cfg(not(feature = "snapshots"))]
            {
                unreachable!()
            }
        };
        if Engine::packaged() {
            let board = cx.weak_entity();
            win.on_window_should_close(cx, move |_, cx| {
                let _ = board.update(cx, |board, cx| board.hide_window(cx));
                false
            });
        }
        cx.observe_window_visibility(win, |board, visibility, _, _| {
            board
                .engine
                .send("visible", json!(visibility == WindowVisibility::Visible));
        })
        .detach();
        cx.observe_window_activation(win, |board, win, _| {
            board.engine.send("focus", json!(win.is_window_active()));
        })
        .detach();
        let mut board = Self {
            focus,
            engine,
            disconnected: false,
            settings: Value::Null,
            account: Value::Null,
            memories: Value::Null,
            updates: Value::Null,
            background: art::backdrop(),
            dial: cx
                .svg_renderer()
                .render_single_frame(include_bytes!("../../src/renderer/src/art/dial.svg"), 1.)
                .unwrap(),
            picture: None,
            previous: Page::Board,
            confirm_delete: false,
            page: Page::Board,
            threads: vec![],
            detail: Value::Null,
            files: false,
            artifact: None,
            expanded: false,
            filter: "All",
            guide: false,
            error: String::new(),
            field: None,
            edit: String::new(),
            select_all: false,
            last: Instant::now(),
            matrix: Matrix::default(),
            spectrum: Spectrum::default(),
            activity: String::new(),
            ticker: voice::Ticker::default(),
            welcome: 1.,
            scroll: ScrollHandle::new(),
            file_scroll: ScrollHandle::new(),
            reader: reader::Reader::default(),
            disclosures: Default::default(),
            source: false,
            #[cfg(feature = "snapshots")]
            snapshot: preview.map(|path| (path, 18)),
        };
        board.matrix.still = cx.reduce_motion();
        #[cfg(feature = "snapshots")]
        if board.snapshot.is_some() {
            board.preview(cx);
            // Hidden windows receive no display-link ticks. Advance the same
            // input callbacks and paint pipeline without taking desktop focus.
            win.spawn(cx, async |cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(17))
                        .await;
                    if cx
                        .update(|win, cx| {
                            win.simulate_next_frame(cx);
                            win.draw(cx).clear(cx);
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        board
    }
    fn send(&mut self, name: &str) {
        self.engine.send(name, Value::Null)
    }
    fn open(&mut self, page: Page) {
        self.guide = false;
        self.field = None;
        self.edit.clear();
        if page == Page::Settings && self.page != Page::Settings {
            self.previous = self.page.clone();
        }
        if page != Page::Settings {
            self.previous = Page::Board;
        }
        self.picture = None;
        self.confirm_delete = false;
        self.files = false;
        self.artifact = None;
        self.detail = Value::Null;
        self.scroll = ScrollHandle::new();
        self.file_scroll = ScrollHandle::new();
        self.reader = reader::Reader::default();
        self.disclosures.clear();
        self.source = false;
        if let Page::Thread(id) = &page {
            self.engine.send("threads.get", json!({"id":id}));
            self.engine.send("show", json!(id));
        } else {
            self.send("show");
            if page == Page::Settings {
                self.send("memory.list");
                self.send("settings.get");
            }
        }
        self.page = page;
    }
    fn hide_window(&mut self, cx: &mut Context<Self>) {
        if self.matrix.mode != Mode::Off {
            self.toggle()
        }
        cx.hide();
    }
    fn toggle(&mut self) {
        if self.matrix.mode != Mode::Off {
            self.matrix.mode = Mode::Off;
            self.matrix.speaking = false;
            if !self.settings.is_null() {
                self.send("stop");
            }
            self.spectrum = Spectrum::default();
        } else if self.disconnected {
            self.error = "Voice services stopped. Restart the app to reconnect.".into();
        } else {
            if self.settings["hasOpenAiKey"] == false {
                self.open(Page::Settings);
                self.field = Some("openAiKey");
                return;
            }
            self.matrix.mode = Mode::Connecting;
            self.ticker = voice::Ticker::default();
            self.activity.clear();
            self.error.clear();
            // The first press may arrive while the helper is still starting.
            // Only honour it after checking the key and if it was not cancelled.
            if !self.settings.is_null() {
                self.send("start");
            }
        }
    }
    fn summaries(&mut self, v: &mut Value) {
        let first = self.threads.is_empty();
        self.threads = v.as_array_mut().map(std::mem::take).unwrap_or_default();
        #[cfg(target_os = "macos")]
        if Engine::packaged() {
            use objc2_app_kit::NSApplication;
            use objc2_foundation::{MainThreadMarker, NSString};
            let count = self
                .threads
                .iter()
                .filter(|t| t["status"] == "waiting")
                .count();
            let badge = (count > 0).then(|| NSString::from_str(&count.to_string()));
            NSApplication::sharedApplication(MainThreadMarker::new().unwrap())
                .dockTile()
                .setBadgeLabel(badge.as_deref());
        }
        self.threads.sort_by_key(|t| {
            (
                match text(&t["status"]) {
                    "waiting" | "error" => 0,
                    "done" => 2,
                    _ => 1,
                },
                std::cmp::Reverse(t["updatedAt"].as_i64().unwrap_or_default()),
            )
        });
        if first && !self.threads.is_empty() && self.matrix.time < 1. {
            self.welcome = 0.
        }
        if self.threads.is_empty() {
            self.expanded = false;
        }
    }
    fn thread(&mut self, v: Value) {
        if let Page::Thread(id) = &self.page
            && v["id"] == *id
        {
            let at_end = self.detail.is_null()
                || self.scroll.max_offset().y + self.scroll.offset().y < px(96.);
            let previous = std::mem::replace(&mut self.detail, v);
            self.refresh_file(&previous);
            if at_end && !self.reader.busy() {
                self.scroll.scroll_to_bottom();
            }
        }
    }
    fn message(&mut self, mut msg: Value, cx: &mut Context<Self>) {
        match text(&msg["_tag"]) {
            "Activate" => cx.activate(true),
            "Ready" => {
                for name in ["settings.get", "threads.list", "account.get", "updates.get"] {
                    self.send(name)
                }
            }
            "Reply" => {
                let request = &msg["request"];
                if msg["name"] == "threads.get"
                    && !matches!(&self.page,Page::Thread(id) if request["id"]==*id && self.detail.is_null())
                {
                    return;
                }
                if msg["name"] == "artifacts.read"
                    && (request["threadId"] != self.detail["id"]
                        || !self
                            .artifact
                            .as_ref()
                            .is_some_and(|(id, _)| request["artifactId"] == *id))
                {
                    return;
                }
                if msg["ok"] != true {
                    if msg["name"] == "threads.get" {
                        self.open(Page::Board)
                    }
                    if msg["name"] == "artifacts.read"
                        && let Some((_, file)) = &mut self.artifact
                    {
                        *file = json!({"format":"missing"});
                        self.picture = None;
                    }
                    self.error = text(&msg["error"]).into();
                    return;
                }
                let mut v = msg["value"].take();
                match text(&msg["name"]) {
                    "settings.get" | "settings.update" => {
                        let pending =
                            self.settings.is_null() && self.matrix.mode == Mode::Connecting;
                        self.settings = v;
                        if pending {
                            self.matrix.mode = Mode::Off;
                            self.toggle();
                        }
                    }
                    "account.get" => self.account = v,
                    "updates.get" => self.updates = v,
                    "threads.list" => self.summaries(&mut v),
                    "threads.get" if v.is_null() => {
                        self.open(Page::Board);
                        self.error = "This thread is no longer available.".into();
                    }
                    "threads.get" => self.thread(v),
                    "memory.list" => self.memories = v,
                    "dialog.pickFolder" if v.is_string() => {
                        self.engine.send("settings.update", json!({"defaultCwd":v}))
                    }
                    "artifacts.read" => {
                        if let Some((id, _)) = &self.artifact
                            && list(&self.detail["artifacts"]).iter().any(|a| {
                                a["id"] == *id
                                    && (a["path"] == v["path"] || v["format"] == "missing")
                            })
                        {
                            self.picture = art::picture(text(&v["dataUrl"]));
                            v["dataUrl"] = Value::Null;
                            self.artifact = Some((id.clone(), v))
                        }
                    }
                    _ => {}
                }
            }
            "Summaries" => self.summaries(&mut msg["summaries"]),
            "Memories" => self.memories = msg["memories"].take(),
            "Account" => self.account = msg["account"].take(),
            "Update" => self.updates = msg["status"].take(),
            "Thread" => self.thread(msg["thread"].take()),
            "ThreadDeleted" => {
                if matches!(&self.previous, Page::Thread(id) if msg["id"] == *id) {
                    self.previous = Page::Board;
                }
                if matches!(&self.page, Page::Thread(id) if msg["id"] == *id) {
                    self.open(Page::Board)
                }
            }
            "Reveal" | "Show" => {
                self.open(
                    msg["threadId"]
                        .as_str()
                        .map(|id| Page::Thread(id.to_owned()))
                        .unwrap_or_default(),
                );
                if msg["_tag"] == "Reveal" {
                    cx.activate(true);
                }
            }
            "ToggleVoice" => self.toggle(),
            "Ended" => {
                self.matrix.mode = Mode::Off;
                self.spectrum = Spectrum::default();
                self.error = text(&msg["reason"]).into();
            }
            "Listening" if self.matrix.mode == Mode::Connecting => self.matrix.mode = Mode::Live,
            "Heard" if self.matrix.mode != Mode::Off => {
                self.ticker
                    .append(msg["role"] == "assistant", text(&msg["delta"]));
                self.activity.clear();
            }
            "UsedTool" => {
                self.activity = match text(&msg["name"]) {
                    "start_thread" => "Starting a thread",
                    "list_threads" => "Checking board",
                    "read_thread" => "Reading thread",
                    "message_thread" => "Sending message",
                    "stop_thread" => "Stopping thread",
                    "open_thread" => "Opening thread",
                    "remember" => "Remembering",
                    "forget" => "Forgetting",
                    "find_project" => "Finding project",
                    _ => "Working",
                }
                .into()
            }
            _ => {}
        }
    }
    fn close_page(&mut self) {
        self.open(self.previous.clone())
    }
    fn escape(&mut self) {
        if self.guide {
            self.guide = false
        } else if self.field.is_some() {
            self.field = None;
            self.edit.clear()
        } else if self.confirm_delete {
            self.confirm_delete = false
        } else if self.reader.selected() {
            self.reader.clear()
        } else if self.files {
            self.reader.clear();
            self.files = false
        } else if self.page != Page::Board {
            self.close_page()
        } else {
            self.expanded = false
        }
    }
    fn key(&mut self, e: &KeyDownEvent, win: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        match k.key.as_str() {
            "q" if k.modifiers.platform => cx.quit(),
            "w" if k.modifiers.platform && Engine::packaged() => self.hide_window(cx),
            "w" if k.modifiers.platform => win.remove_window(),
            "escape" => self.escape(),
            _ if self.guide => return,
            "," if k.modifiers.platform => {
                if self.page == Page::Settings {
                    self.close_page()
                } else {
                    self.open(Page::Settings)
                }
            }
            _ if self.field.is_some() => self.edit_key(k, cx),
            "a" if k.modifiers.platform && matches!(self.page, Page::Thread(_)) => {
                self.reader.all()
            }
            "c" if k.modifiers.platform && matches!(self.page, Page::Thread(_)) => {
                self.copy_text(self.reader.selection_text(), cx)
            }
            "pageup" | "pagedown" | "home" | "end" if matches!(self.page, Page::Thread(_)) => {
                let scroll = self.active_scroll();
                let delta = scroll.bounds().size.height * 0.85;
                let y = match k.key.as_str() {
                    "home" => px(0.),
                    "end" => -scroll.max_offset().y,
                    "pageup" => scroll.offset().y + delta,
                    _ => scroll.offset().y - delta,
                };
                scroll.set_offset(point(px(0.), y));
            }
            "space"
                if !e.is_held
                    && !k.modifiers.platform
                    && !k.modifiers.control
                    && !k.modifiers.alt =>
            {
                self.toggle()
            }
            "?" | "/" if k.modifiers.shift || k.key == "?" => {
                self.guide = !self.guide;
            }
            _ => return,
        }
        cx.notify();
    }
}

impl Render for Board {
    fn render(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        self.matrix.still = cx.reduce_motion();
        self.matrix.tick(
            dt,
            &self.spectrum.input,
            &self.spectrum.output,
            self.spectrum.bin_hz,
        );
        let target = if self.threads.is_empty() { 1. } else { 0. };
        self.welcome = if self.matrix.still || (self.welcome - target).abs() < 0.001 {
            target
        } else {
            target + (self.welcome - target) * (-dt / 0.075).exp()
        };
        #[cfg(feature = "snapshots")]
        if let Some((_, count)) = &self.snapshot {
            match std::env::var("FAI_VIEW").as_deref() {
                Ok("hover") if *count == 14 => win.on_next_frame(|win, cx| {
                    let size = win.viewport_size();
                    win.simulate_mouse_move(
                        point(size.width * 0.5, size.height * 0.52 + px(76.)),
                        cx,
                    );
                }),
                Ok("controls") => preview::controls(self, win, *count),
                Ok("reader") => preview::reader(self, win, *count),
                _ => (),
            }
        }
        #[cfg(feature = "snapshots")]
        if let Some((path, count)) = &mut self.snapshot {
            if *count == 0 {
                win.render_to_image().unwrap().save(path).unwrap();
                cx.quit();
            } else {
                *count -= 1;
                win.request_animation_frame();
            }
        }
        let dock = self.page != Page::Board || self.expanded;
        if (!dock && !self.matrix.still) || self.matrix.mode != Mode::Off || self.matrix.time < 1. {
            win.request_animation_frame();
        }
        let height = f32::from(win.viewport_size().height);
        let vh = if dock {
            91.
        } else {
            let board = (height * 0.52).min(530.);
            board + (height - board) * self.welcome
        };
        let mut shell = col()
            .size_full()
            .relative()
            .bg(rgb(0x070b11))
            .text_color(rgb(TEXT))
            .font_family(".SystemUIFont")
            .text_size(px(13.5))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(
                img(self.background.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            );
        if !dock {
            shell = shell.child(self.stage(vh, false, dt, win, cx));
        }
        let panel_height = height - vh;
        if dock || !self.threads.is_empty() {
            let panel = match &self.page {
                Page::Settings => self.settings_panel(cx).into_any_element(),
                Page::Thread(_) => self.thread_panel(cx).into_any_element(),
                Page::Board => self.board_panel(cx).into_any_element(),
            };
            let panel_id = match &self.page {
                Page::Settings => "settings-view",
                Page::Thread(_) => "thread-view",
                Page::Board if dock => "expanded-view",
                Page::Board => "board-view",
            };
            shell = shell.child(
                col()
                    .w_full()
                    .h(px(panel_height))
                    .overflow_hidden()
                    .items_center()
                    .when(dock, |d| d.pt(px(76.)))
                    .child(panel)
                    .with_animation(
                        panel_id,
                        Animation::new(Duration::from_millis(190)),
                        |view, p| view.opacity(p),
                    ),
            )
        }
        if dock {
            shell = shell.child(self.stage(vh, true, dt, win, cx));
        }
        shell
            .child(self.toolbar(cx))
            .when(self.guide, |d| d.child(self.guide_panel(cx)))
    }
}

fn main() {
    gpui_platform::application().run(|cx| {
        let initial = size(px(1480.), px(940.));
        #[cfg(feature = "snapshots")]
        let initial = if std::env::var_os("FAI_COMPACT").is_some() {
            size(px(980.), px(640.))
        } else {
            initial
        };
        let visible = !cfg!(feature = "snapshots") || std::env::var_os("FAI_SNAPSHOT").is_none();
        let bounds = Bounds::centered(None, initial, cx);
        cx.open_window(
            WindowOptions {
                app_owns_titlebar_drag: true,
                show: visible,
                focus: visible,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(980.), px(640.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Future of AI Interface".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(14.), px(14.))),
                }),
                ..Default::default()
            },
            |win, cx| cx.new(|cx| Board::new(win, cx)),
        )
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        if visible {
            cx.activate(true);
        }
    })
}
