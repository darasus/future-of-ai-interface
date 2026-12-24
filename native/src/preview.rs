//! Offline visual regression fixtures. This feature never starts a microphone,
//! reads saved conversations, or sends a request to an agent.
use super::*;

impl Board {
    pub fn preview(&mut self, cx: &mut Context<Self>) {
        self.settings = json!({"hasOpenAiKey":true,"voiceModel":"realtime","voiceBackendModel":"reasoning","defaultCwd":"/projects/studio","preferSubscription":true});
        let view = std::env::var("FAI_VIEW").unwrap_or_default();
        if view == "controls" {
            self.snapshot.as_mut().unwrap().1 = 23;
        }
        if view == "settings" {
            self.open(Page::Settings);
            return;
        }
        if view == "guide" {
            self.guide = true;
            return;
        }
        if view.is_empty() {
            return;
        }
        let mut threads = vec![];
        for (i, (title, activity, status, cwd)) in [
            (
                "Fix the login redirect",
                "Needs permission to run a command",
                "waiting",
                "api",
            ),
            (
                "Redesign the account page",
                "Running tests",
                "running",
                "studio",
            ),
            (
                "Audit keyboard accessibility",
                "Found two missing focus states and added a skip link.",
                "done",
                "web",
            ),
            (
                "Build an interactive dashboard",
                "Added a date picker and a weekly activity chart.",
                "done",
                "studio",
            ),
            (
                "Add a dark theme",
                "The new theme follows the system setting.",
                "done",
                "app",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            threads.push(json!({"id":i.to_string(),"title":title,"activity":activity,"status":status,"cwd":cwd,
                "provider":if i%3==0 {"codex"} else {"claude"},
                "updatedAt":chrono::Local::now().timestamp_millis()-i as i64*1000000}));
        }
        self.message(json!({"_tag":"Summaries","summaries":threads}), cx);
        if matches!(view.as_str(), "rich" | "reader" | "file" | "steps") {
            self.open(Page::Thread("2".into()));
            let mut t = threads[2].clone();
            t["model"] = json!("claude-sonnet-4-6");
            t["stats"] = json!({"costUsd":0.14});
            t["artifacts"] =
                json!([{"id":"report","path":"/web/report.md","relPath":"report.md","edits":1}]);
            let markdown = r#"## Keyboard navigation

I fixed **two focus states** and added a [skip link](https://example.org/skip). See the [full report](report.md) or run `pnpm test`.

| Component | Before | Now |
| --- | --- | --- |
| Navigation | Focus hidden | Visible outline |
| Search | Mouse only | Keyboard ready |

> Tab through the page to check the new focus order.

```rust
fn main() {
    println!("Ready");
}
```

- [x] Tested on macOS
- [ ] Verify on the next release"#;
            t["items"] = json!([
                {"_tag":"User","id":"ask","text":"Can you check keyboard navigation and fix the issues?"},
                {"_tag":"Tool","id":"edit","name":"Edit","status":"ok","summary":"Updated the focus styles","input":"{\"path\":\"styles.css\"}","output":"Updated two selectors."},
                {"_tag":"Tool","id":"tests","name":"Bash","status":"ok","summary":"Run keyboard checks","input":"pnpm test","output":"12 checks passed"},
                {"_tag":"Assistant","id":"answer","text":markdown}
            ]);
            self.thread(t);
            if view == "steps" {
                self.disclosures.extend(["turn-ask".into(), "tests".into()]);
                self.scroll = ScrollHandle::new();
            }
            if view == "reader" {
                self.select_file("report".into());
                let mut newer = self.detail.clone();
                newer["artifacts"][0]["edits"] = json!(2);
                self.thread(newer.clone());
                self.message(json!({"_tag":"Reply","name":"artifacts.read","request":{"artifactId":"report","threadId":"other"},"ok":true,"value":{"path":"/web/report.md","format":"text","text":"old"}}),cx);
                assert!(self.artifact.as_ref().unwrap().1.is_null());
                self.message(json!({"_tag":"Reply","name":"artifacts.read","request":{"artifactId":"report","threadId":"2"},"ok":true,"value":{"path":"/web/report.md","format":"text","text":"new"}}),cx);
                assert_eq!(self.artifact.as_ref().unwrap().1["text"], "new");
                let mut empty = newer.clone();
                empty["artifacts"] = json!([]);
                self.thread(empty);
                assert!(!self.files && self.artifact.is_none());
                self.thread(newer);
            }
            if view == "file" {
                self.select_file("report".into());
                self.message(json!({"_tag":"Reply","name":"artifacts.read","request":{"artifactId":"report","threadId":"2"},"ok":true,"value":{"path":"/web/report.md","format":"text","text":markdown}}),cx);
            }
        }
        if view == "plan" {
            self.open(Page::Thread("0".into()));
            let mut t = threads[0].clone();
            t["items"] = json!([
                {"_tag":"User","id":"u","text":"Can you fix the login redirect?"},
                {"_tag":"Tasks","todos":[{"status":"completed","content":"Reproduce the issue"},{"status":"in_progress","activeForm":"Checking session handling"}]},
                {"_tag":"Question","id":"q","status":"answered","questions":[{"header":"Scope","question":"Which platform?"}],"answers":["Desktop"]},
                {"_tag":"Plan","id":"p","status":"pending","plan":"### Session redirect\n\n1. Keep the **original URL** during authentication.\n2. Test the return path in `session.ts`."}
            ]);
            self.thread(t);
        }
        if view == "thread" {
            self.open(Page::Thread("0".into()));
            let mut t = threads[0].clone();
            t["items"] = json!([{"_tag":"User","text":"Can you fix the login redirect?"},{"_tag":"Assistant","text":"I found the cause in the session handler."},{"_tag":"Permission","toolName":"Bash","status":"pending","summary":"Run the authentication tests"}]);
            self.thread(t);
        }
        if view == "listening" {
            self.matrix.mode = Mode::Live;
            self.spectrum = Spectrum {
                input: vec![161; 240],
                output: vec![],
                bin_hz: 24.,
            };
            self.ticker.append(false, "What needs my attention?");
        }
        if view == "speaking" || view == "thread" {
            self.matrix.mode = Mode::Live;
            self.matrix.time = 1.;
            self.spectrum = Spectrum {
                input: vec![],
                output: vec![169; 240],
                bin_hz: 24.,
            };
            self.ticker.append(false, "What needs me?");
            self.ticker
                .append(true, "The login fix needs permission to run tests.");
        }
    }
}

// Exercise GPUI's actual hit testing and key dispatch with the worker disabled.
// Each assertion runs after the previous input has been painted.
pub fn controls(board: &Board, win: &mut Window, step: u8) {
    let size = win.viewport_size();
    let w = f32::from(size.width);
    let h = f32::from(size.height);
    let key = |key: &'static str| {
        win.on_next_frame(move |win, cx| {
            win.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        })
    };
    let click = |x, y| {
        win.on_next_frame(move |win, cx| {
            let position = point(px(x), px(y));
            win.simulate_mouse_move(position, cx);
            win.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            win.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        })
    };
    match step {
        21 => click(w / 2., h * 0.52 - if h > 800. { 62. } else { 48. }),
        19 => {
            assert!(board.matrix.mode == Mode::Connecting);
            key("space")
        }
        17 => {
            assert!(board.matrix.mode == Mode::Off);
            click(w - 34., 22.)
        }
        15 => {
            assert!(board.page == Page::Settings);
            click(w - 76., 22.)
        }
        13 => {
            assert!(board.guide);
            key("escape")
        }
        11 => {
            assert!(!board.guide);
            key("escape")
        }
        9 => {
            assert!(board.page == Page::Board);
            click(w / 2. + 270., h * 0.52 + 15.)
        }
        7 => {
            assert_eq!(board.filter, "Done");
            click(w / 2., h * 0.52 + 76.)
        }
        5 => {
            assert!(board.page == Page::Thread("2".into()));
            key("escape")
        }
        3 => {
            assert!(board.page == Page::Board);
            click(w / 2., h * 0.197)
        }
        1 => {
            assert!(board.matrix.mode == Mode::Connecting);
            key("space")
        }
        _ => (),
    }
}

// Use actual GPUI text positions so the test follows font and window changes.
// Snapshot mode intercepts URLs and clipboard writes before they reach macOS.
pub fn reader(board: &Board, win: &mut Window, step: u8) {
    let gesture = |start: &str, end: &str| {
        let p = board.reader.point_at(start);
        let q = board.reader.point_at(end);
        win.on_next_frame(move |win, cx| {
            win.simulate_mouse_move(p, cx);
            win.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            if p != q {
                win.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: q,
                        pressed_button: Some(MouseButton::Left),
                        ..Default::default()
                    }),
                    cx,
                );
            }
            win.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: q,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        })
    };
    let key = |s: &'static str| {
        win.on_next_frame(move |win, cx| {
            win.dispatch_keystroke(Keystroke::parse(s).unwrap(), cx);
        })
    };
    let r = &board.reader;
    match step {
        16 => gesture("skip link", "skip link"),
        14 => {
            assert_eq!(r.last_action, "https://example.org/skip");
            gesture("pnpm test", "pnpm test")
        }
        12 => {
            assert_eq!(r.last_action, "pnpm test");
            gesture("skip link", "link. See")
        }
        10 => {
            assert_eq!(r.last_action, "pnpm test");
            assert_eq!(r.selection_text(), "skip ");
            key("cmd-c")
        }
        8 => {
            assert_eq!(r.last_action, "skip ");
            key("cmd-a")
        }
        6 => {
            assert!(r.selection_text().contains("Component\tBefore\tNow"));
            key("escape")
        }
        4 => {
            assert!(!r.selected());
            gesture("full report", "full report")
        }
        2 => {
            assert!(board.files);
            assert_eq!(board.artifact.as_ref().unwrap().0, "report");
            key("escape")
        }
        0 => assert!(!board.files && matches!(board.page, Page::Thread(_))),
        _ => (),
    }
}
