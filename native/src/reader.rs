use super::*;
use document::{Block, Rich};
use std::{collections::HashMap, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;
use url::Url;

#[derive(Clone, Debug, PartialEq)]
enum Action {
    Open(String),
    File(String),
    Jump(String),
    Copy(String),
}

struct LinkHint(String);
impl Render for LinkHint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded(px(7.))
            .bg(rgb(0x102632))
            .border_1()
            .border_color(rgb(0x2b5060))
            .px(px(9.))
            .py(px(5.))
            .max_w(px(440.))
            .text_size(px(12.))
            .text_color(rgb(TEXT))
            .child(self.0.clone())
    }
}

// Resolve local references against the document, then match the thread's
// recorded artifacts. Never hand a file path or a custom scheme to the OS.
fn target(s: &str, thread: &Value, base: Option<&str>) -> Option<Action> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(fragment) = s.strip_prefix('#') {
        return Some(Action::Jump(fragment.into()));
    }
    if let Ok(url) = Url::parse(s) {
        if matches!(url.scheme(), "http" | "https") && url.has_host() {
            return Some(Action::Open(url.into()));
        }
        if url.scheme() != "file" {
            return None;
        }
    }
    let mut path = s.split(['?', '#']).next()?;
    for _ in 0..2 {
        if let Some((p, line)) = path.rsplit_once(':')
            && line.parse::<usize>().is_ok()
        {
            path = p
        }
    }
    let base = base
        .and_then(|s| Url::from_file_path(s).ok())
        .or_else(|| Url::from_directory_path(text(&thread["cwd"])).ok());
    let resolved = base
        .and_then(|b| b.join(path).ok())
        .and_then(|u| u.to_file_path().ok());
    let files = list(&thread["artifacts"]);
    let found = files
        .iter()
        .find(|f| {
            resolved
                .as_ref()
                .and_then(|p| p.to_str())
                .is_some_and(|s| s == f["path"])
        })
        .or_else(|| {
            files
                .iter()
                .find(|f| f["relPath"] == path.trim_start_matches("./") || f["path"] == path)
        })
        .or_else(|| {
            let mut matching = files.iter().filter(|f| folder(text(&f["path"])) == path);
            let one = matching.next()?;
            matching.next().is_none().then_some(one)
        })?;
    Some(Action::File(text(&found["id"]).to_owned()))
}

type Position = (usize, usize); // block in reading order, UTF-8 byte in that block
struct Entry {
    layout: TextLayout,
    text: SharedString,
    links: Vec<(Range<usize>, Action)>,
    heading: bool,
    separator: &'static str,
}

type Documents = HashMap<String, (Rc<Vec<Block>>, bool)>;

#[derive(Default)]
pub struct Reader {
    entries: Vec<Entry>,
    selection: Option<(Position, Position)>,
    press: Option<(Point<Pixels>, Option<Action>)>,
    pub copied: Option<Instant>,
    cache: HashMap<String, Documents>,
    #[cfg(feature = "snapshots")]
    pub last_action: String,
}

impl Reader {
    pub fn begin(&mut self) {
        self.entries.clear();
        // Keep only documents in use, including the latest streaming revision.
        self.cache.retain(|_, docs| {
            docs.retain(|_, (_, used)| std::mem::take(used));
            !docs.is_empty()
        });
    }
    pub fn clear(&mut self) {
        self.press = None;
        self.selection = None;
    }
    pub fn busy(&self) -> bool {
        self.press.is_some() || self.selected()
    }
    pub fn selected(&self) -> bool {
        matches!(self.selection,Some((a,b)) if a!=b)
    }
    pub fn all(&mut self) {
        if let Some(last) = self.entries.last() {
            self.selection = Some(((0, 0), (self.entries.len() - 1, last.text.len())));
        }
    }
    fn range(&self, i: usize, s: &str) -> Range<usize> {
        let Some((a, b)) = self.selection else {
            return 0..0;
        };
        let (lo, hi) = (a.min(b), a.max(b));
        if i < lo.0 || i > hi.0 {
            return 0..0;
        }
        let start = if i == lo.0 {
            s.floor_char_boundary(lo.1)
        } else {
            0
        };
        let end = if i == hi.0 {
            s.floor_char_boundary(hi.1)
        } else {
            s.len()
        };
        start..end
    }
    pub fn selection_text(&self) -> String {
        let mut out = String::new();
        for (i, e) in self.entries.iter().enumerate() {
            let r = self.range(i, &e.text);
            if !r.is_empty() {
                if !out.is_empty() {
                    out.push_str(e.separator)
                }
                out.push_str(&e.text[r]);
            }
        }
        out
    }
    fn locate(&self, p: Point<Pixels>) -> Option<(Position, Option<Action>)> {
        let (i, e) = self.entries.iter().enumerate().min_by_key(|(_, e)| {
            let b = e.layout.bounds();
            let x = (b.left() - p.x).max(p.x - b.right()).max(px(0.));
            let y = (b.top() - p.y).max(p.y - b.bottom()).max(px(0.));
            x + y * 4.
        })?;
        let ix = e.layout.index_for_position(p);
        let action = ix
            .ok()
            .filter(|_| e.layout.bounds().contains(&p))
            .and_then(|idx| {
                e.links
                    .iter()
                    .find(|(r, _)| r.contains(&idx))
                    .map(|(_, a)| a.clone())
            });
        Some((
            (i, e.text.floor_char_boundary(ix.unwrap_or_else(|n| n))),
            action,
        ))
    }
    fn down(&mut self, e: &MouseDownEvent) {
        self.press = None;
        let Some((pos, action)) = self.locate(e.position) else {
            return;
        };
        let (i, ix) = pos;
        let entry = &self.entries[i];
        if !entry.layout.bounds().contains(&e.position) {
            self.clear();
            return;
        }
        let s = &entry.text;
        if e.click_count >= 3 {
            self.selection = Some(((i, 0), (i, s.len())));
        } else if e.click_count == 2 {
            self.selection = s
                .split_word_bound_indices()
                .find(|(start, w)| *start + w.len() > ix)
                .map(|(start, w)| ((i, start), (i, start + w.len())));
        } else {
            let anchor = if e.modifiers.shift {
                self.selection.map_or(pos, |s| s.0)
            } else {
                pos
            };
            self.selection = Some((anchor, pos));
            self.press = Some((e.position, if e.modifiers.shift { None } else { action }));
        }
    }
    fn drag(&mut self, p: Point<Pixels>) {
        if let Some((start, _)) = self.press
            && (start.x - p.x).abs() + (start.y - p.y).abs() >= px(3.)
        {
            self.press = Some((start, None));
            if let Some((pos, _)) = self.locate(p)
                && let Some(s) = &mut self.selection
            {
                s.1 = pos
            }
        }
    }
    fn release(&mut self, p: Point<Pixels>) -> Option<Action> {
        self.drag(p);
        let (_, action) = self.press.take()?;
        let action = action?;
        (self.locate(p)?.1.as_ref() == Some(&action)).then_some(action)
    }

    fn rich(&mut self, r: &Rich, board: &Board, heading: bool, sep: &'static str) -> Div {
        let i = self.entries.len();
        let selection = self.range(i, &r.body);
        let mut highlights = vec![];
        let mut fonts = vec![];
        let mut links = vec![];
        let base = board
            .artifact
            .as_ref()
            .filter(|_| board.files)
            .map(|(_, v)| text(&v["path"]));
        for (range, f) in &r.spans {
            let mut style = f.style;
            let value = &r.body[range.clone()];
            let action = if let Some(href) = &f.href {
                target(href, &board.detail, base)
            } else if f.mono {
                Some(
                    target(value, &board.detail, base)
                        .filter(|action| !matches!(action, Action::Jump(_)))
                        .unwrap_or_else(|| Action::Copy(value.into())),
                )
            } else {
                None
            };
            if f.mono {
                fonts.push((range.clone(), SharedString::from("Menlo")))
            }
            if let Some(action) = action {
                if !matches!(action, Action::Copy(_)) {
                    style.color = Some(rgb(BLUE).into());
                    style.underline = Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(rgb(0x228499).into()),
                        ..Default::default()
                    });
                }
                links.push((range.clone(), action));
            }
            let a = range.start.max(selection.start);
            let b = range.end.min(selection.end);
            if a < b {
                if a > range.start {
                    highlights.push((range.start..a, style))
                }
                let selected = HighlightStyle {
                    background_color: Some(rgb(0x16607b).into()),
                    color: Some(rgb(0xffffff).into()),
                    ..style
                };
                highlights.push((a..b, selected));
                if b < range.end {
                    highlights.push((b..range.end, style))
                }
            } else {
                highlights.push((range.clone(), style))
            }
        }
        let text = SharedString::from(r.body.clone());
        let styled = StyledText::new(text.clone())
            .with_highlights(highlights)
            .with_font_family_overrides(fonts);
        let layout = styled.layout().clone();
        let line = div().min_w_0().cursor_text();
        let line = if links.is_empty() {
            line.child(styled)
        } else {
            // InteractiveText supplies the hand cursor. The scroll view handles
            // activation so dragging across even one link is always a selection.
            let hints: Vec<_> = links
                .iter()
                .map(|(range, action)| {
                    let label = match action {
                        Action::Open(url) => url.clone(),
                        Action::File(id) => list(&board.detail["artifacts"])
                            .iter()
                            .find(|f| f["id"] == *id)
                            .map(|f| format!("Open {}", super::text(&f["relPath"])))
                            .unwrap_or_else(|| "Open file".into()),
                        Action::Jump(slug) => format!("Go to #{slug}"),
                        Action::Copy(_) => "Click to copy".into(),
                    };
                    (range.clone(), label)
                })
                .collect();
            line.child(
                InteractiveText::new(("inline", i), styled)
                    .on_click(links.iter().map(|(r, _)| r.clone()).collect(), |_, _, _| {})
                    .tooltip(move |index, _, cx| {
                        let (_, label) = hints.iter().find(|(r, _)| r.contains(&index))?;
                        Some(cx.new(|_| LinkHint(label.clone())).into())
                    }),
            )
        };
        self.entries.push(Entry {
            layout,
            text,
            links,
            heading,
            separator: sep,
        });
        line
    }

    pub fn doc(&mut self, source: &str, kind: &str, board: &Board, cx: &Context<Board>) -> Div {
        let docs = self.cache.entry(kind.to_owned()).or_default();
        let (blocks, used) = if let Some(entry) = docs.get_mut(source) {
            entry
        } else {
            let parsed = match kind {
                "markdown" | "html" => document::parse(source, kind == "html"),
                "file" => vec![Block::Text(
                    0,
                    Rich {
                        body: source.into(),
                        spans: vec![(
                            0..source.len(),
                            document::Format {
                                href: Some(source.into()),
                                ..Default::default()
                            },
                        )],
                    },
                )],
                "plain" => vec![Block::Text(0, document::code(source, ""))],
                _ => {
                    let lang = kind.strip_prefix("code:").unwrap_or(kind);
                    vec![Block::Code(lang.into(), document::code(source, lang))]
                }
            };
            docs.entry(source.into()).or_insert((Rc::new(parsed), true))
        };
        *used = true;
        let blocks = blocks.clone();
        self.blocks(&blocks, board, cx)
    }
    fn blocks(&mut self, blocks: &[Block], board: &Board, cx: &Context<Board>) -> Div {
        let mut content = col().min_w_0().gap(px(9.));
        for block in blocks {
            let item = match block {
                Block::Text(level, r) => {
                    if r.body.is_empty() {
                        continue;
                    }
                    let line = self.rich(r, board, *level != 0, "\n");
                    if *level > 0 {
                        let size = [0., 22., 19., 16., 15., 14., 14.][*level];
                        line.font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(size))
                            .line_height(px(size + 8.))
                    } else {
                        line
                    }
                }
                Block::Rule => div().h(px(1.)).bg(rgb(LINE)),
                Block::Quote(inner) => self
                    .blocks(inner, board, cx)
                    .border_l_2()
                    .border_color(rgb(0x35768a))
                    .pl(px(12.))
                    .text_color(rgb(0xacc9d6)),
                Block::Item(marker, inner) => {
                    let mut line = div().flex().gap(px(6.));
                    if !marker.is_empty() {
                        line = line.child(
                            self.rich(&document::code(marker, ""), board, false, "\n")
                                .text_color(rgb(MUTED))
                                .min_w(px(14.)),
                        )
                    }
                    let first = self.entries.len();
                    let body = self.blocks(inner, board, cx);
                    if !marker.is_empty()
                        && let Some(e) = self.entries.get_mut(first)
                    {
                        e.separator = " "
                    }
                    line.child(body.flex_1())
                }
                Block::Table(rows) => {
                    let mut table = col()
                        .border_1()
                        .border_color(rgb(LINE))
                        .rounded(px(9.))
                        .overflow_hidden();
                    for (n, row) in rows.iter().enumerate() {
                        let mut cells = div()
                            .flex()
                            .when(n == 0, |d| {
                                d.bg(rgb(0x0e2736)).font_weight(FontWeight::SEMIBOLD)
                            })
                            .when(n > 0, |d| d.border_t_1().border_color(rgb(LINE)));
                        for (j, cell) in row.iter().enumerate() {
                            let mut c = div()
                                .flex_1()
                                .min_w_0()
                                .px(px(11.))
                                .py(px(6.))
                                .when(j > 0, |d| d.border_l_1().border_color(rgb(LINE)));
                            if !cell.body.is_empty() {
                                c = c.child(self.rich(
                                    cell,
                                    board,
                                    false,
                                    if j == 0 { "\n" } else { "\t" },
                                ))
                            }
                            cells = cells.child(c)
                        }
                        table = table.child(cells)
                    }
                    table
                }
                Block::Code(lang, r) => {
                    let index = self.entries.len();
                    let bar = row()
                        .justify_between()
                        .bg(rgb(0x0a1c29))
                        .pl(px(13.))
                        .pr(px(4.))
                        .text_size(px(12.))
                        .text_color(rgb(MUTED))
                        .child(if lang.is_empty() {
                            "Code".to_owned()
                        } else {
                            lang.clone()
                        })
                        .child(
                            button(
                                ("copy-code", index),
                                move |s, cx| {
                                    if let Some(entry) = s.reader.entries.get(index) {
                                        s.copy_text(entry.text.to_string(), cx)
                                    }
                                },
                                cx,
                            )
                            .child("Copy"),
                        );
                    col()
                        .bg(rgb(0x050f18))
                        .border_1()
                        .border_color(rgb(LINE))
                        .rounded(px(10.))
                        .overflow_hidden()
                        .child(bar)
                        .child(
                            self.rich(r, board, false, "\n")
                                .p(px(13.))
                                .font_family("Menlo")
                                .text_size(px(12.5))
                                .line_height(px(20.)),
                        )
                }
            };
            content = content.child(item.flex_none());
        }
        content
    }
}

impl Board {
    pub fn copy_text(&mut self, s: String, cx: &mut Context<Self>) {
        if s.is_empty() {
            return;
        }
        self.reader.copied = Some(Instant::now());
        #[cfg(feature = "snapshots")]
        if self.snapshot.is_some() {
            self.reader.last_action = s;
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(s));
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
    fn activate_link(&mut self, a: Action, cx: &mut Context<Self>) {
        match a {
            Action::Open(url) => {
                #[cfg(feature = "snapshots")]
                if self.snapshot.is_some() {
                    self.reader.last_action = url;
                    return;
                }
                cx.open_url(&url);
            }
            Action::File(id) => self.select_file(id),
            Action::Copy(value) => self.copy_text(value, cx),
            Action::Jump(slug) => {
                let scroll = self.active_scroll();
                if let Some(e) = self.reader.entries.iter().find(|e| {
                    e.heading && e.text.to_lowercase().replace(' ', "-") == slug.to_lowercase()
                }) {
                    let y = scroll.offset().y + scroll.bounds().top() - e.layout.bounds().top();
                    scroll.set_offset(point(px(0.), y));
                }
            }
        }
    }
    pub fn active_scroll(&self) -> &ScrollHandle {
        if self.files {
            &self.file_scroll
        } else {
            &self.scroll
        }
    }
    pub fn viewport(&self, content: Div, cx: &Context<Self>) -> Stateful<Div> {
        content
            .min_h_0()
            .flex_1()
            .w_full()
            .id(if self.files {
                "file-view"
            } else {
                "transcript"
            })
            .overflow_y_scroll()
            .track_scroll(self.active_scroll())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, _, cx| {
                    s.reader.down(e);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if s.reader.press.is_some() && e.pressed_button == Some(MouseButton::Left) {
                    let scroll = s.active_scroll();
                    let b = scroll.bounds();
                    let dy = (b.top() + px(20.) - e.position.y).max(px(0.))
                        - (e.position.y + px(20.) - b.bottom()).max(px(0.));
                    if dy != px(0.) {
                        scroll.set_offset(scroll.offset() + point(px(0.), dy * 0.5))
                    }
                    s.reader.drag(e.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e: &MouseUpEvent, _, cx| {
                    if let Some(a) = s.reader.release(e.position) {
                        s.activate_link(a, cx)
                    }
                    cx.notify()
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, _, _, _| s.reader.press = None),
            )
    }
}

#[cfg(feature = "snapshots")]
impl Reader {
    pub fn point_at(&self, s: &str) -> Point<Pixels> {
        self.entries
            .iter()
            .find_map(|e| {
                let index = e.text.find(s)?;
                let p = e.layout.position_for_index(index)?;
                Some(p + point(px(1.), e.layout.line_height() * 0.5))
            })
            .expect("fixture text must be laid out")
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Reader, target};
    use serde_json::json;
    #[test]
    fn links_resolve_only_to_web_or_recorded_files() {
        let t = json!({"cwd":"/work","artifacts":[
            {"id":"a","relPath":"docs/report.md","path":"/work/docs/report.md"},
            {"id":"b","relPath":"other/report.md","path":"/work/other/report.md"}
        ]});
        let file = Some(Action::File("a".into()));
        assert_eq!(target("report.md", &t, Some("/work/docs/index.md")), file);
        assert_eq!(target("./docs/report.md:7:2", &t, None), file);
        assert_eq!(target("/work/docs/report.md#section", &t, None), file);
        assert_eq!(
            target("https://example.com", &t, None),
            Some(Action::Open("https://example.com/".into()))
        );
        for blocked in [
            "javascript:alert(1)",
            "data:text/html,test",
            "file:///etc/hosts",
            "report.md",
            "ssh://host/foo",
            "/not/recorded",
        ] {
            assert_eq!(target(blocked, &t, None), None);
        }
    }
    #[test]
    fn backwards_selection_is_clamped_after_streaming() {
        let r = Reader {
            selection: Some(((3, 90), (1, 1))),
            ..Default::default()
        };
        assert_eq!(r.range(0, "no"), 0..0);
        assert_eq!(r.range(1, "éa"), 0..3);
        assert_eq!(r.range(2, "中"), 0..3);
        assert_eq!(r.range(3, "ok"), 0..2);
    }
}
