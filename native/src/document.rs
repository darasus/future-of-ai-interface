//! Markdown and HTML share an inert document tree. Only text, formatting and
//! link destinations reach the UI. No resource loading, scripts or web view.
use super::*;
use html5ever::{parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use std::{ops::Range, sync::LazyLock};
use syntect::{
    easy::HighlightLines, highlighting::ThemeSet, parsing::SyntaxSet, util::LinesWithEndings,
};

#[derive(Clone, Debug, Default)]
pub struct Format {
    pub style: HighlightStyle,
    pub mono: bool,
    pub href: Option<String>,
}

#[derive(Default)]
pub struct Rich {
    pub body: String,
    pub spans: Vec<(Range<usize>, Format)>,
}
impl Rich {
    fn push(&mut self, s: &str, fmt: &Format) {
        if s.is_empty() {
            return;
        }
        let start = self.body.len();
        self.body.push_str(s);
        self.spans.push((start..self.body.len(), fmt.clone()));
    }
    fn prose(&mut self, s: &str, f: &Format) {
        if f.mono || f.href.is_some() {
            self.push(s, f);
            return;
        }
        let mut offset = 0;
        for link in linkify::LinkFinder::new().links(s) {
            if link.kind() != &linkify::LinkKind::Url {
                continue;
            }
            self.push(&s[offset..link.start()], f);
            let mut linked = f.clone();
            linked.href = Some(link.as_str().into());
            self.push(link.as_str(), &linked);
            offset = link.end();
        }
        self.push(&s[offset..], f)
    }
}

pub enum Block {
    Text(usize, Rich),
    Code(String, Rich),
    Quote(Vec<Block>),
    Item(String, Vec<Block>),
    Table(Vec<Vec<Rich>>),
    Rule,
}

fn name(node: &Handle) -> &str {
    if let NodeData::Element { name, .. } = &node.data {
        name.local.as_ref()
    } else {
        ""
    }
}
fn attr(node: &Handle, key: &str) -> Option<String> {
    if let NodeData::Element { attrs, .. } = &node.data {
        attrs
            .borrow()
            .iter()
            .find(|a| a.name.local.as_ref() == key)
            .map(|a| a.value.to_string())
    } else {
        None
    }
}
fn raw(node: &Handle, out: &mut String, depth: usize) {
    if depth > 96 {
        return;
    }
    if let NodeData::Text { contents } = &node.data {
        out.push_str(&contents.borrow())
    }
    for child in node.children.borrow().iter() {
        raw(child, out, depth + 1)
    }
}
fn inline(node: &Handle, mut fmt: Format, out: &mut Rich, depth: usize) {
    if depth > 96 {
        return;
    }
    if let NodeData::Text { contents } = &node.data {
        let s = contents.borrow();
        let s = if out.body.is_empty() {
            s.trim_start_matches('\n')
        } else {
            &s
        };
        out.prose(s, &fmt);
        return;
    }
    match name(node) {
        "script" | "style" | "head" | "iframe" | "object" | "template" | "svg" | "noscript" => {
            return;
        }
        "strong" | "b" => fmt.style.font_weight = Some(FontWeight::SEMIBOLD),
        "em" | "i" => fmt.style.font_style = Some(FontStyle::Italic),
        "del" | "s" | "strike" => {
            fmt.style.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.),
                color: None,
            })
        }
        "u" => {
            fmt.style.underline = Some(UnderlineStyle {
                thickness: px(1.),
                ..Default::default()
            })
        }
        "code" | "kbd" | "samp" | "mark" => {
            fmt.mono = true;
            fmt.style.background_color = Some(rgb(0x102e40).into());
            fmt.style.color = Some(rgb(0xa2e9ff).into());
        }
        "a" => fmt.href = attr(node, "href"),
        "br" => out.push("\n", &fmt),
        "input" if attr(node, "type").as_deref() == Some("checkbox") => out.push(
            if attr(node, "checked").is_some() {
                "☑"
            } else {
                "☐"
            },
            &fmt,
        ),
        "img" => {
            if fmt.href.is_none() {
                fmt.href = attr(node, "src")
            }
            let alt = attr(node, "alt")
                .filter(|s| !s.is_empty())
                .unwrap_or("Image".into());
            out.push(&alt, &fmt);
        }
        _ => (),
    }
    for child in node.children.borrow().iter() {
        inline(child, fmt.clone(), out, depth + 1)
    }
}
fn formatted(node: &Handle) -> Rich {
    let mut r = Rich::default();
    inline(node, Format::default(), &mut r, 0);
    r
}
fn table(node: &Handle, rows: &mut Vec<Vec<Rich>>) {
    for child in node.children.borrow().iter() {
        match name(child) {
            "thead" | "tbody" | "tfoot" => table(child, rows),
            "tr" => rows.push(
                child
                    .children
                    .borrow()
                    .iter()
                    .filter(|n| matches!(name(n), "td" | "th"))
                    .map(formatted)
                    .collect(),
            ),
            _ => (),
        }
    }
}
fn blocks(node: &Handle, depth: usize) -> Vec<Block> {
    if depth > 64 {
        return vec![];
    }
    let mut result = vec![];
    let mut current = Rich::default();
    let flush = |out: &mut Vec<Block>, r: &mut Rich| {
        if !r.body.trim().is_empty() {
            out.push(Block::Text(0, std::mem::take(r)))
        } else {
            *r = Rich::default()
        }
    };
    for child in node.children.borrow().iter() {
        let tag = name(child);
        let b = match tag {
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Block::Text(
                tag.strip_prefix('h')
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0),
                formatted(child),
            ),
            "html" | "body" | "article" | "aside" | "header" | "footer" | "section" | "main"
            | "div" | "details" | "summary" | "dl" | "dt" | "dd" => {
                flush(&mut result, &mut current);
                result.extend(blocks(child, depth + 1));
                continue;
            }
            "hr" => Block::Rule,
            "blockquote" => Block::Quote(blocks(child, depth + 1)),
            "ul" | "ol" => {
                flush(&mut result, &mut current);
                let start = attr(child, "start")
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(1);
                for (i, item) in child
                    .children
                    .borrow()
                    .iter()
                    .filter(|n| name(n) == "li")
                    .enumerate()
                {
                    let inner = blocks(item, depth + 1);
                    let check = matches!(inner.first(),Some(Block::Text(_,r)) if r.body.starts_with(['☑','☐']));
                    let marker = if tag == "ol" {
                        format!("{}.", start.saturating_add(i))
                    } else if check {
                        String::new()
                    } else {
                        "•".into()
                    };
                    result.push(Block::Item(marker, inner));
                }
                continue;
            }
            "table" => {
                let mut rows = vec![];
                table(child, &mut rows);
                Block::Table(rows)
            }
            "pre" => {
                let mut s = String::new();
                raw(child, &mut s, 0);
                let lang = child
                    .children
                    .borrow()
                    .iter()
                    .find_map(|n| attr(n, "class"))
                    .and_then(|s| {
                        s.split_ascii_whitespace()
                            .find_map(|c| c.strip_prefix("language-").map(String::from))
                    })
                    .unwrap_or_default();
                Block::Code(
                    lang.clone(),
                    code(s.strip_suffix('\n').unwrap_or(&s), &lang),
                )
            }
            _ => {
                inline(child, Format::default(), &mut current, 0);
                continue;
            }
        };
        flush(&mut result, &mut current);
        result.push(b)
    }
    flush(&mut result, &mut current);
    result
}
pub fn parse(source: &str, html: bool) -> Vec<Block> {
    let markup = if html {
        source.to_owned()
    } else {
        let mut opts = markdown::Options::gfm();
        // Keep inline HTML for the allowlisted formatting above. Never send
        // this intermediate string to a browser.
        opts.compile.allow_dangerous_html = true;
        markdown::to_html_with_options(source, &opts).unwrap_or_else(|_| markdown::to_html(source))
    };
    let dom = parse_document(RcDom::default(), Default::default()).one(markup);
    blocks(&dom.document, 0)
}

pub fn code(source: &str, lang: &str) -> Rich {
    static SYNTAX: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
    static THEMES: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);
    let mut rich = Rich::default();
    if !lang.is_empty()
        && source.len() <= 64000
        && source.lines().all(|l| l.len() < 2000)
        && let Some(syntax) = SYNTAX.find_syntax_by_token(lang)
    {
        let mut highlighter = HighlightLines::new(syntax, &THEMES.themes["base16-ocean.dark"]);
        for line in LinesWithEndings::from(source) {
            if let Ok(parts) = highlighter.highlight_line(line, &SYNTAX) {
                for (style, s) in parts {
                    let c = style.foreground;
                    let mut f = Format::default();
                    f.style.color = Some(rgb(u32::from_be_bytes([0, c.r, c.g, c.b])).into());
                    if s.contains("://") {
                        rich.prose(s, &f)
                    } else {
                        rich.push(s, &f)
                    }
                }
            } else {
                rich.push(line, &Format::default())
            }
        }
    } else {
        rich.prose(source, &Format::default())
    }
    rich
}

#[cfg(test)]
mod tests {
    use super::{Block, parse};
    #[test]
    fn gfm_structure_and_text() {
        let doc = parse(
            "# Résumé\n\n**bold** and [東京](https://example.org) with `cargo`\n\n- [x] Done\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n> note\n\n```rust\nlet a = 1;\n```",
            false,
        );
        let [
            Block::Text(1, title),
            Block::Text(0, line),
            Block::Item(_, task),
            Block::Table(rows),
            Block::Quote(_),
            Block::Code(lang, code),
        ] = doc.as_slice()
        else {
            panic!("missing GFM blocks")
        };
        assert_eq!(title.body, "Résumé");
        assert_eq!(line.body, "bold and 東京 with cargo");
        assert!(line.spans[0].1.style.font_weight.is_some());
        assert!(
            line.spans
                .iter()
                .any(|(r, f)| &line.body[r.clone()] == "東京"
                    && f.href.as_deref() == Some("https://example.org"))
        );
        assert!(line.spans.last().unwrap().1.mono);
        assert!(matches!(&task[0],Block::Text(_,r) if r.body.contains("☑")));
        assert_eq!(rows[1][1].body, "2");
        assert_eq!(lang, "rust");
        assert_eq!(code.body, "let a = 1;");
        assert!(code.spans.len() > 1);
    }
    #[test]
    fn inert_html_and_autolinks() {
        let doc = parse(
            "<head><title>ignore</title></head><script>hidden</script><p>A &amp; B <strong>here</strong> https://example.com.</p><iframe>hidden</iframe>",
            true,
        );
        let [Block::Text(0, line)] = doc.as_slice() else {
            panic!("unexpected HTML blocks")
        };
        assert_eq!(line.body, "A & B here https://example.com.");
        assert!(
            line.spans
                .iter()
                .any(|(_, f)| f.href.as_deref() == Some("https://example.com"))
        );
    }
}
