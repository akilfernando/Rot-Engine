//! The creator guide and the Lua and Visual Script references, embedded so
//! the editor's Documentation window and `rot_tools` work offline.
//!
//! Each page splits into sections at its headings. A section's anchor is the
//! fragment GitHub gives the heading, so guide links work in both places.

use std::ops::Range;
use std::sync::OnceLock;

/// Longest search accepted, in characters. Longer searches find nothing.
pub const QUERY_LIMIT: usize = 120;
/// Most results one search returns.
pub const RESULT_LIMIT: usize = 50;
/// Characters of body text shown under a result, before ellipses.
const SNIPPET_CHARS: usize = 150;
/// Characters of context kept before the first match in a snippet.
const SNIPPET_LEAD: usize = 40;
/// Body matches rank by mentions up to this many, then by page order.
const MENTION_CAP: usize = 5;

/// One embedded Markdown file.
pub struct Page {
    /// Repository-relative path, such as `docs/guide/physics.md`.
    pub path: &'static str,
    pub source: &'static str,
}

macro_rules! pages {
    ($($path:literal,)+) => {
        &[$(Page {
            path: $path,
            source: include_str!(concat!("../../../", $path)),
        },)+]
    };
}

/// The guide in its contents order, then the two references.
pub static PAGES: &[Page] = pages![
    "docs/guide/README.md",
    "docs/guide/getting-started.md",
    "docs/guide/scene.md",
    "docs/guide/assets.md",
    "docs/guide/look.md",
    "docs/guide/harbor-bell-lighting.md",
    "docs/guide/scripting.md",
    "docs/guide/walk-controller.md",
    "docs/guide/visual-scripts.md",
    "docs/guide/ui.md",
    "docs/guide/input.md",
    "docs/guide/localization.md",
    "docs/guide/audio.md",
    "docs/guide/physics.md",
    "docs/guide/terrain.md",
    "docs/guide/particles.md",
    "docs/guide/2d.md",
    "docs/guide/animation.md",
    "docs/guide/timeline.md",
    "docs/guide/play-and-build.md",
    "docs/guide/ai.md",
    "docs/guide/agent-context.md",
    "docs/guide/networking.md",
    "docs/guide/editor-scripts.md",
    "docs/guide/music.md",
    "docs/guide/components.md",
    "docs/guide/upgrading.md",
    "docs/LUA-API.md",
    "docs/VISUAL-SCRIPT.md",
];

/// The page at a repository-relative path.
pub fn page_index(path: &str) -> Option<usize> {
    PAGES.iter().position(|page| page.path == path)
}

/// A heading and the text under it, up to the next heading of any level.
pub struct Section {
    pub page: usize,
    /// 1 for a page title, 2 to 6 for headings.
    pub level: u8,
    /// The heading as displayed, without Markdown marks.
    pub title: String,
    /// The heading's fragment, numbered like GitHub's when a heading repeats.
    pub anchor: String,
    /// Bytes of the page source from the heading line to the next heading.
    pub range: Range<usize>,
    body: String,
    title_key: String,
    body_key: String,
}

/// One search result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Index into [`Corpus::sections`].
    pub section: usize,
    /// About a line of the section's text around the first match.
    pub snippet: String,
}

/// Where a link in a page leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link<'a> {
    /// A section of an embedded page: the top of the page when the link
    /// names no heading.
    Section(usize),
    /// A file or folder in the repository that is not embedded, such as an
    /// example scene; it opens on GitHub.
    Repository {
        path: String,
        anchor: Option<&'a str>,
    },
    /// An `https` address.
    Web(&'a str),
    /// A heading that does not exist, a path outside the repository or an
    /// address that is not `https`.
    Broken,
}

pub struct Corpus {
    sections: Vec<Section>,
    pages: Vec<Range<usize>>,
}

/// The embedded pages, split into sections on first use.
pub fn corpus() -> &'static Corpus {
    static CORPUS: OnceLock<Corpus> = OnceLock::new();
    CORPUS.get_or_init(|| Corpus::build(PAGES))
}

impl Corpus {
    fn build(pages: &[Page]) -> Self {
        let mut sections = Vec::new();
        let mut ranges = Vec::with_capacity(pages.len());
        for (page, file) in pages.iter().enumerate() {
            let first = sections.len();
            let headings = headings(file.source);
            let anchors = numbered_anchors(headings.iter().map(|heading| heading.title.as_str()));
            for (index, (heading, anchor)) in headings.iter().zip(anchors).enumerate() {
                let end = headings
                    .get(index + 1)
                    .map_or(file.source.len(), |next| next.start);
                let body_start = file.source[heading.start..end]
                    .find('\n')
                    .map_or(end, |newline| heading.start + newline + 1);
                let body = plain(&file.source[body_start..end]);
                sections.push(Section {
                    page,
                    level: heading.level,
                    title_key: key(&heading.title),
                    title: heading.title.clone(),
                    anchor,
                    range: heading.start..end,
                    body_key: key(&body),
                    body,
                });
            }
            ranges.push(first..sections.len());
        }
        Self {
            sections,
            pages: ranges,
        }
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// Indices of the page's sections, in page order.
    pub fn page_sections(&self, page: usize) -> Range<usize> {
        self.pages[page].clone()
    }

    /// The page's first heading.
    pub fn page_title(&self, page: usize) -> &str {
        self.sections
            .get(self.pages[page].start)
            .map_or(PAGES[page].path, |section| section.title.as_str())
    }

    /// The section of `page` with this anchor.
    pub fn find(&self, page: usize, anchor: &str) -> Option<usize> {
        let anchor = anchor.to_lowercase();
        self.page_sections(page)
            .find(|&index| self.sections[index].anchor == anchor)
    }

    /// Sections whose page title, heading or text contain every word of
    /// `query` as the start of a word, ignoring case. Page titles rank
    /// first, then headings (an exact heading before a phrase before
    /// scattered words), then text (the phrase first, then more mentions).
    /// Ties keep page order. An empty or oversized search finds nothing.
    pub fn search(&self, query: &str) -> Vec<Hit> {
        if query.chars().take(QUERY_LIMIT + 1).count() > QUERY_LIMIT {
            return Vec::new();
        }
        let words = words(query);
        if words.is_empty() {
            return Vec::new();
        }
        let exact = format!(" {} ", words.join(" "));
        let phrase = format!(" {}", words.join(" "));
        let starts: Vec<_> = words.iter().map(|word| format!(" {word}")).collect();
        let mut ranked = Vec::new();
        for (index, section) in self.sections.iter().enumerate() {
            let rank = if starts.iter().all(|start| section.title_key.contains(start)) {
                (
                    u8::from(section.level > 1),
                    u8::from(section.title_key != exact),
                    u8::from(!section.title_key.contains(&phrase)),
                    0,
                )
            } else if starts.iter().all(|start| section.body_key.contains(start)) {
                let in_order = section.body_key.contains(&phrase);
                let needle = if in_order { &phrase } else { &starts[0] };
                let mentions = section.body_key.matches(needle.as_str()).count();
                (
                    2,
                    1,
                    u8::from(!in_order),
                    MENTION_CAP - mentions.min(MENTION_CAP),
                )
            } else {
                continue;
            };
            ranked.push((rank, index));
        }
        ranked.sort_unstable();
        ranked
            .into_iter()
            .take(RESULT_LIMIT)
            .map(|((tier, ..), section)| Hit {
                section,
                // A matching heading is introduced by its first lines.
                snippet: snippet(
                    &self.sections[section].body,
                    if tier < 2 { &[] } else { &words },
                ),
            })
            .collect()
    }

    /// Where the link `target` in `page` leads.
    pub fn resolve<'a>(&self, page: usize, target: &'a str) -> Link<'a> {
        if target.starts_with("https://") {
            return Link::Web(target);
        }
        if target.contains(':') {
            return Link::Broken;
        }
        let (path, anchor) = match target.split_once('#') {
            Some((path, anchor)) => (path, Some(anchor).filter(|anchor| !anchor.is_empty())),
            None => (target, None),
        };
        let destination = if path.is_empty() {
            page
        } else {
            let Some(path) = join(PAGES[page].path, path) else {
                return Link::Broken;
            };
            match page_index(&path) {
                Some(destination) => destination,
                // Not embedded: an example, a crate or another document.
                None => return Link::Repository { path, anchor },
            }
        };
        match anchor {
            None => Link::Section(self.pages[destination].start),
            Some(anchor) => self
                .find(destination, anchor)
                .map_or(Link::Broken, Link::Section),
        }
    }
}

/// The address of a repository file on GitHub, with an optional heading.
pub fn github_url(path: &str, anchor: Option<&str>) -> String {
    let repository = env!("CARGO_PKG_REPOSITORY");
    match anchor {
        Some(anchor) => format!("{repository}/blob/main/{path}#{anchor}"),
        None => format!("{repository}/blob/main/{path}"),
    }
}

/// `relative` resolved against the folder of the repository file `from`.
/// `None` when it leaves the repository or is absolute.
fn join(from: &str, relative: &str) -> Option<String> {
    if relative.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The fragment GitHub gives a Markdown heading: lower case, punctuation other
/// than `-` and `_` dropped, spaces turned into `-`.
pub fn anchor(heading: &str) -> String {
    heading
        .trim()
        .chars()
        .flat_map(char::to_lowercase)
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// Every heading's fragment in `page`, in order. A repeated heading gains
/// `-1`, `-2` as on GitHub.
pub fn heading_anchors(page: &str) -> Vec<String> {
    numbered_anchors(headings(page).iter().map(|heading| heading.title.as_str()))
}

fn numbered_anchors<'a>(titles: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut anchors = Vec::new();
    let mut bases: Vec<String> = Vec::new();
    for title in titles {
        let base = anchor(title);
        let repeats = bases.iter().filter(|seen| **seen == base).count();
        bases.push(base.clone());
        anchors.push(if repeats == 0 {
            base
        } else {
            format!("{base}-{repeats}")
        });
    }
    anchors
}

struct Heading {
    /// Byte offset of the heading line.
    start: usize,
    level: u8,
    title: String,
}

/// ATX headings outside fenced code, as CommonMark reads them at the top
/// level of a page.
fn headings(source: &str) -> Vec<Heading> {
    let mut headings = Vec::new();
    let mut fence = Fence::default();
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        if fence.step(line) {
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        if indent > 3 {
            continue;
        }
        let marked = &line[indent..];
        let level = marked.bytes().take_while(|&byte| byte == b'#').count();
        let rest = &marked[level..];
        if !(1..=6).contains(&level) || !(rest.trim().is_empty() || rest.starts_with([' ', '\t'])) {
            continue;
        }
        let mut title = rest.trim();
        // An optional closing sequence of `#` after a space.
        let closed = title.trim_end_matches('#');
        if closed.len() < title.len() && (closed.is_empty() || closed.ends_with([' ', '\t'])) {
            title = closed.trim_end();
        }
        let mut text = String::new();
        inline_plain(title, &mut text);
        headings.push(Heading {
            start,
            level: level as u8,
            title: text,
        });
    }
    headings
}

/// Tracks fenced code blocks line by line.
#[derive(Default)]
struct Fence {
    open: Option<(u8, usize)>,
}

impl Fence {
    /// Whether `line` belongs to a fence: an opening or closing line, or code.
    fn step(&mut self, line: &str) -> bool {
        let trimmed = line.trim_start();
        let marker = trimmed.bytes().next();
        let run = |marker: u8| trimmed.bytes().take_while(|&byte| byte == marker).count();
        match self.open {
            Some((marker_byte, length)) => {
                if marker == Some(marker_byte)
                    && run(marker_byte) >= length
                    && trimmed[run(marker_byte)..].trim().is_empty()
                {
                    self.open = None;
                }
                true
            }
            None => match marker {
                Some(marker @ (b'`' | b'~')) if run(marker) >= 3 => {
                    self.open = Some((marker, run(marker)));
                    true
                }
                _ => false,
            },
        }
    }
}

/// Section text without Markdown marks: link text without the address,
/// no emphasis or code marks, table cells separated by spaces. Code in
/// fences is kept as it is.
fn plain(markdown: &str) -> String {
    let mut text = String::with_capacity(markdown.len());
    let mut fence = Fence::default();
    for line in markdown.lines() {
        let fenced = fence.open.is_some();
        if fence.step(line) {
            if fenced && fence.open.is_some() {
                text.push_str(line);
                text.push('\n');
            }
            continue;
        }
        let line = line.trim_start().trim_start_matches('>').trim_start();
        // Table delimiter rows carry no words.
        if line.contains('-')
            && line
                .chars()
                .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
        {
            continue;
        }
        inline_plain(line, &mut text);
        text.push('\n');
    }
    text
}

fn inline_plain(line: &str, out: &mut String) {
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        match c {
            '\\' => match after.chars().next() {
                Some(escaped) if escaped.is_ascii_punctuation() => {
                    out.push(escaped);
                    rest = &after[1..];
                    continue;
                }
                _ => out.push('\\'),
            },
            '`' | '*' => {}
            '|' => out.push(' '),
            '!' if after.starts_with('[') => {}
            '[' => {
                if let Some((label, remainder)) = link_parts(after) {
                    inline_plain(label, out);
                    rest = remainder;
                    continue;
                }
                out.push('[');
            }
            c => out.push(c),
        }
        rest = after;
    }
}

/// For text after `[`, the link label and the text after `](target)`.
fn link_parts(after_bracket: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (at, c) in after_bracket.char_indices() {
        match c {
            '[' => depth += 1,
            ']' if depth > 0 => depth -= 1,
            ']' => {
                let target = after_bracket[at + 1..].strip_prefix('(')?;
                let close = target.find(')')?;
                return Some((&after_bracket[..at], &target[close + 1..]));
            }
            _ => {}
        }
    }
    None
}

/// Lower-case words: runs of letters and digits.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The words of `text` between spaces, with a space at each end, so
/// `" word"` finds a word start and `" word "` a whole word.
fn key(text: &str) -> String {
    let mut key = String::with_capacity(text.len() + 2);
    key.push(' ');
    for word in words(text) {
        key.push_str(&word);
        key.push(' ');
    }
    key
}

fn snippet(body: &str, words: &[String]) -> String {
    let lower = body.to_ascii_lowercase();
    let first = words
        .iter()
        .filter_map(|word| word_start(&lower, word))
        .min()
        .unwrap_or(0);
    let mut start = first.saturating_sub(SNIPPET_LEAD);
    while !body.is_char_boundary(start) {
        start -= 1;
    }
    if start > 0 {
        // Begin at a word.
        start = body[start..first]
            .find(char::is_whitespace)
            .map_or(start, |space| start + space + 1);
    }
    let mut snippet = String::new();
    if start > 0 {
        snippet.push('…');
    }
    // Whitespace runs become one space; the cut falls between words unless
    // one word runs on far past the limit.
    let mut count = 0;
    let mut space = false;
    let mut truncated = false;
    for c in body[start..].chars() {
        if c.is_whitespace() {
            space = count > 0;
            continue;
        }
        if (space && count >= SNIPPET_CHARS) || count >= 2 * SNIPPET_CHARS {
            truncated = true;
            break;
        }
        if space {
            snippet.push(' ');
            count += 1;
            space = false;
        }
        snippet.push(c);
        count += 1;
    }
    if truncated {
        snippet.push('…');
    }
    snippet
}

fn word_start(text: &str, word: &str) -> Option<usize> {
    text.match_indices(word).map(|(at, _)| at).find(|&at| {
        !text[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
    })
}

#[cfg(test)]
#[path = "docs_tests.rs"]
mod tests;
