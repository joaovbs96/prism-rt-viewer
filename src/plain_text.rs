//! A licence file as plain text, without the markup of Markdown and HTML.

use std::path::Path;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    Prose,
    Heading,
    /// Laid out with spaces, as licence files are.
    Fixed,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Line {
    pub text: String,
    pub style: Style,
}

/// The bytes 0x80 to 0x9F of Windows-1252, which are its quotes and dashes. Five of them have no character.
const WINDOWS_1252: &str = "€\u{fffd}‚ƒ„…†‡ˆ‰Š‹Œ\u{fffd}Ž\u{fffd}\u{fffd}‘’“”•–—˜™š›œ\u{fffd}žŸ";

/// A file's text: UTF-8, else Windows-1252.
pub fn decode(bytes: Vec<u8>) -> String {
    let char_of = |b: u8| WINDOWS_1252.chars().nth(usize::from(b).wrapping_sub(0x80)).unwrap_or(char::from(b));
    let t = String::from_utf8(bytes).unwrap_or_else(|e| e.into_bytes().into_iter().map(char_of).collect());
    t.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n")
}

/// The lines of a file, without the markup of Markdown and HTML.
pub fn plain_text(file: &Path, t: &str) -> Vec<Line> {
    let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut out = match ext.as_str() {
        "md" => markdown(t),
        "html" | "htm" => html(t),
        _ => t.lines().map(|l| Line { text: l.to_string(), style: Style::Fixed }).collect(),
    };
    for l in &mut out {
        l.text = l.text.replace('\t', "    ");
        l.text.retain(|c| !c.is_control());
    }
    out
}

fn markdown(t: &str) -> Vec<Line> {
    let lines: Vec<&str> = t.lines().collect();
    let mut out = Vec::new();
    let mut put = |text: String, style| out.push(Line { text, style });
    let mut fence = None;
    let mut heads: Vec<String> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        if let Some(f) = fence {
            if t == f {
                fence = None
            } else {
                put(l.to_string(), Style::Fixed)
            }
            continue;
        }
        let (marks, name) = t.split_at(t.len() - t.trim_start_matches(['`', '~']).len());
        if marks.len() >= 3 && !name.contains('`') {
            fence = Some(marks);
            continue;
        }
        if t.starts_with('|') {
            if is_rule(t) {
                continue;
            }
            let cells = cells(t);
            // A row becomes a line for each cell, with the column's name.
            if lines.get(i + 1).is_some_and(|n| is_rule(n.trim()))
                && lines.get(i + 2).is_some_and(|n| n.trim().starts_with('|'))
            {
                heads = cells;
                continue;
            }
            for (k, c) in cells.iter().enumerate().filter(|(_, c)| !c.trim().is_empty()) {
                match heads.get(k).filter(|h| !h.is_empty()) {
                    Some(h) => put(format!("{}{h}: {c}", if k > 0 { "    " } else { "" }), Style::Prose),
                    None => put(c.clone(), Style::Prose),
                }
            }
            put(String::new(), Style::Prose);
            continue;
        }
        heads.clear();
        let n = t.bytes().take_while(|b| *b == b'#').count();
        if (1..=6).contains(&n) && t[n..].starts_with(' ') {
            put(inline(t[n..].trim()), Style::Heading);
        } else {
            put(inline(l.trim_end()), Style::Prose);
        }
    }
    out
}

/// The line between a table's column names and its rows.
fn is_rule(t: &str) -> bool {
    t.starts_with('|') && t.contains('-') && t.chars().all(|c| "|-: ".contains(c))
}

fn cells(t: &str) -> Vec<String> {
    let t = t.strip_prefix('|').unwrap_or(t).replace("\\|", "\u{1}");
    t.strip_suffix('|').unwrap_or(&t).split('|').map(|c| inline(&c.trim().replace('\u{1}', "|"))).collect()
}

/// A line of Markdown without its marks. A link keeps its address; what is no known mark stays.
fn inline(t: &str) -> String {
    let mut out = String::new();
    let mut address = None;
    let mut rest = t;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        let done = match c {
            '`' => {
                let n = rest.bytes().take_while(|b| *b == b'`').count();
                rest[n..].find(&rest[..n]).map(|end| (rest[n..n + end].to_string(), 2 * n + end))
            }
            '*' if after.starts_with('*') => {
                after[1..].find("**").filter(|e| *e > 0).map(|end| (inline(&after[1..1 + end]), end + 4))
            }
            '\\' if after.starts_with(|c: char| c.is_ascii_punctuation()) => Some((after[..1].to_string(), 2)),
            '!' if after.starts_with('[') => link(after).map(|(t, n)| (t, n + 1)),
            '[' => link(rest),
            '<' => bare_link(rest).or_else(|| {
                let (name, href, n) = tag(rest).filter(|t| !PAGE_TAGS.contains(&t.0.trim_start_matches('/')))?;
                let shown = match name.as_str() {
                    "a" | "/a" => shown_address(&out, std::mem::replace(&mut address, href)),
                    // Two words around a line break stay two words.
                    _ if !INLINE_TAGS.contains(&name.trim_start_matches('/'))
                        && !out.is_empty()
                        && !out.ends_with(' ')
                        && !rest[n..].starts_with(' ') =>
                    {
                        " ".into()
                    }
                    _ => String::new(),
                };
                Some((shown, n))
            }),
            '&' => entity(rest).map(|(c, n)| (c.to_string(), n)),
            _ => None,
        };
        match done {
            Some((t, n)) => {
                out += &t;
                rest = &rest[n..];
            }
            None => {
                out.push(c);
                rest = after;
            }
        }
    }
    out += &shown_address(&out, address);
    out
}

/// `[text](address)` at the start of `t`: what to show and its length.
fn link(t: &str) -> Option<(String, usize)> {
    let close = |t: &str, a: char, b: char| {
        let mut depth = 0;
        t.char_indices().find_map(|(i, c)| {
            depth += (c == a) as i32 - (c == b) as i32;
            (depth == 0).then_some(i)
        })
    };
    let end = close(t, '[', ']')?;
    let (name, rest) = (&t[1..end], &t[end + 1..]);
    if !rest.starts_with('(') {
        return None;
    }
    let stop = close(rest, '(', ')')?;
    let (name, url) = (inline(name), &rest[1..stop]);
    let shown = if name == url || url.starts_with('#') { name } else { format!("{name} ({url})") };
    Some((shown, end + 1 + stop + 1))
}

/// The known tags inside a line. What is in none of the three lists is wording and stays.
const INLINE_TAGS: [&str; 25] = [
    "a", "abbr", "b", "big", "cite", "code", "del", "dfn", "em", "font", "i", "ins", "kbd", "mark", "s", "samp",
    "small", "span", "strong", "sub", "sup", "tt", "u", "var", "wbr",
];
/// The known tags that end a line.
const BLOCK_TAGS: [&str; 31] = [
    "blockquote",
    "br",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "li",
    "ol",
    "p",
    "pre",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
];
/// The known tags that end a line of a page. In a Markdown file they are wording, such as `<title>`.
const PAGE_TAGS: [&str; 16] = [
    "address", "article", "aside", "body", "footer", "head", "header", "html", "link", "main", "meta", "nav", "script",
    "section", "style", "title",
];

/// The known tag at the start of `t`: its name in lower case, its `href` and its length.
/// An attribute without a value makes it wording.
fn tag(t: &str) -> Option<(String, Option<&str>, usize)> {
    let start = if t.starts_with("</") { 2 } else { 1 };
    let len = t[start..].bytes().take_while(u8::is_ascii_alphanumeric).count();
    let name = t[start..start + len].to_lowercase();
    if ![&INLINE_TAGS[..], &BLOCK_TAGS, &PAGE_TAGS].iter().any(|l| l.contains(&name.as_str())) {
        return None;
    }
    let (mut rest, mut href) = (&t[start + len..], None);
    loop {
        let next = rest.trim_start();
        if let Some(after) = next.strip_prefix('>').or_else(|| next.strip_prefix("/>")) {
            return Some((format!("{}{name}", &t[1..start]), href, t.len() - after.len()));
        }
        let len = next.bytes().take_while(|b| b.is_ascii_alphanumeric() || b"-_:".contains(b)).count();
        if len == 0 || next.len() == rest.len() {
            return None;
        }
        let value = next[len..].strip_prefix('=')?;
        let (value, after) = match value.chars().next()? {
            q @ ('"' | '\'') => value[1..].split_once(q)?,
            _ => value.split_at(value.find(|c: char| c.is_whitespace() || c == '>')?),
        };
        if next[..len].eq_ignore_ascii_case("href") {
            href = Some(value);
        }
        rest = after;
    }
}

/// `<https://…>` at the start of `t`: the address and the length.
fn bare_link(t: &str) -> Option<(String, usize)> {
    let end = t.find('>')?;
    let address = &t[1..end];
    let scheme = address.split_once(':')?.0;
    let is_link = !scheme.is_empty()
        && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
        && !address.contains(|c: char| c.is_whitespace() || c == '<');
    is_link.then(|| (address.to_string(), end + 1))
}

/// A link's address behind its text, unless it is the text or a place in the same file.
fn shown_address(text: &str, address: Option<&str>) -> String {
    address
        .filter(|a| !a.is_empty() && !a.starts_with('#') && !text.ends_with(a))
        .map_or(String::new(), |a| format!(" ({a})"))
}

/// The character of an HTML entity at the start of `t`, and the entity's length.
fn entity(t: &str) -> Option<(char, usize)> {
    let end = t.bytes().take(11).position(|b| b == b';')?;
    let name = &t[1..end];
    let c = match name {
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "copy" => '©',
        _ => {
            let n = name.strip_prefix('#')?;
            char::from_u32(
                n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?,
            )?
        }
    };
    Some((c, end + 1))
}

/// A page's text: a line for each block, preformatted text as it is. A link keeps its address.
fn html(t: &str) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut cur = String::new();
    let (mut style, mut pre, mut address) = (Style::Prose, false, None);
    let mut rest = t;
    while let Some(c) = rest.chars().next() {
        if c == '<'
            && rest.get(..9).is_some_and(|d| d.eq_ignore_ascii_case("<!doctype"))
            && let Some((_, after)) = rest.split_once('>')
        {
            rest = after;
            continue;
        }
        if c == '<'
            && let Some((name, href, n)) = tag(rest)
        {
            rest = &rest[n..];
            match name.as_str() {
                "style" | "script" => rest = rest.find("</").map_or(rest, |e| &rest[e..]),
                "a" | "/a" => cur += &shown_address(&cur, std::mem::replace(&mut address, href)),
                _ if INLINE_TAGS.contains(&name.trim_start_matches('/')) => {}
                _ => {
                    let last = std::mem::take(&mut cur);
                    if !last.trim().is_empty() {
                        out.push(Line { text: last.trim_end().to_string(), style });
                    }
                    if matches!(
                        name.as_str(),
                        "/p" | "/pre" | "/ul" | "/ol" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "summary"
                    ) && out.last().is_some_and(|l| !l.text.is_empty())
                    {
                        out.push(Line { text: String::new(), style: Style::Prose });
                    }
                    pre = name == "pre";
                    style = match name.as_str() {
                        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "title" | "summary" => Style::Heading,
                        "pre" => Style::Fixed,
                        _ => Style::Prose,
                    };
                    if name == "li" {
                        cur = "- ".into();
                    }
                }
            }
            continue;
        }
        let (c, n) = if c == '&' { entity(rest) } else { None }.unwrap_or((c, c.len_utf8()));
        rest = &rest[n..];
        if pre && c == '\n' {
            out.push(Line { text: std::mem::take(&mut cur), style });
        } else if pre || !c.is_whitespace() {
            cur.push(c);
        } else if !cur.is_empty() && !cur.ends_with(' ') {
            cur.push(' ');
        }
    }
    cur += &shown_address(&cur, address);
    if !cur.trim().is_empty() {
        out.push(Line { text: cur, style });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(name: &str, t: &str) -> String {
        plain_text(Path::new(name), t).iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_file_that_is_not_utf8_is_shown_whole() {
        assert_eq!(decode(b"\xef\xbb\xbfcopyright \xc2\xa9 Caf\xc3\xa9\r\nend".to_vec()), "copyright © Café\nend");
        assert_eq!(decode(b"copyright \xa9 Caf\xe9".to_vec()), "copyright © Café");
        assert_eq!(
            decode(b"\x80 licensor\x92s \x93AS IS\x94 \x96 1\x972 \x81 \x9f".to_vec()),
            "€ licensor’s “AS IS” – 1—2 \u{fffd} Ÿ"
        );
        assert_eq!(decode(b"one\rtwo\r\nthree".to_vec()), "one\ntwo\nthree");
    }

    #[test]
    fn markdown_loses_its_marks_only() {
        let t = "# Notices #1\n\nSee [the *page*](https://x.org/a_(b)) and `a|b*`, **not** <br>``AS IS'' <year> <https://y.org> &copy; [1] 2 * 3 \\| 4.\n\n| Part | Licence |\n| --- | :-: |\n| [zlib](https://z.net) | Zlib |\n| &nbsp;&nbsp;with png | `MIT` \\| BSD |\n\n```text\n  # kept **as it is** &amp;\n```\nend";
        let want = "Notices #1\n\nSee the *page* (https://x.org/a_(b)) and a|b*, not ``AS IS'' <year> https://y.org © [1] 2 * 3 | 4.\n\nPart: zlib (https://z.net)\n    Licence: Zlib\n\nPart:   with png\n    Licence: MIT | BSD\n\n\n  # kept **as it is** &amp;\nend";
        assert_eq!(text_of("a.md", t), want);
        assert_eq!(text_of("a.md", "| only | a head |\n| --- | --- |"), "only\na head\n");
        assert_eq!(text_of("a.md", "| A | B |\n| - | - |\n|| second |"), "    B: second\n");
        assert_eq!(text_of("a.md", "```MIT``` or\n````\n**BSD**\n````"), "MIT or\n**BSD**");
    }

    #[test]
    fn a_page_loses_its_tags_only() {
        let t = "<!DOCTYPE html><html><head><title>Licences</title><style>p { color: red }</style></head><body>\n<h1>The   standard\nlibrary</h1><p>Under <b>MIT</b>,\n see <a href=\"https://x.org/\">the page</a> &#38; <a href=\"#b\">below</a>.</p><ul><li>one</li><li>two</li></ul><details><summary>core</summary><pre>\n  Copyright &#60;year&#62;\n\n    THE &quot;SOFTWARE&quot;</pre></details>a < b</body></html>";
        let want = "Licences\n\nThe standard library\nUnder MIT, see the page (https://x.org/) & below.\n\n- one\n- two\n\ncore\n\n  Copyright <year>\n\n    THE \"SOFTWARE\"\n\na < b";
        assert_eq!(text_of("a.html", t), want);
    }

    #[test]
    fn what_is_no_known_tag_stays() {
        for t in [
            "<URL: http://x.org/>",
            "<Note: any text>",
            "a <b and c> d",
            "a <b c=d",
            "<me@x.org>",
            "<year> a < b > c",
            "<img src=\"l.png\" alt=\"The logo\">",
        ] {
            assert_eq!(text_of("a.md", t), t);
            assert_eq!(text_of("a.html", t), t);
        }
        assert_eq!(text_of("a.md", "The <title> at <address>"), "The <title> at <address>");
        assert_eq!(text_of("a.html", "<!-- a note --><p>text"), "<!-- a note -->\ntext");
    }

    #[test]
    fn tags_join_no_words_and_lose_no_address() {
        for (t, want) in [
            ("MIT<br>Apache<br/> <B class='x'>BSD</B>", "MIT Apache BSD"),
            ("see <a href=\"https://x.org\">the text</a>.", "see the text (https://x.org)."),
            ("see <a href='LICENSE.txt'>it</a>, <a href=#top>up</a>", "see it (LICENSE.txt), up"),
            ("<a href=https://x.org>open", "open (https://x.org)"),
        ] {
            assert_eq!(text_of("a.md", t), want);
            assert_eq!(text_of("a.html", t).split_whitespace().collect::<Vec<_>>().join(" "), want);
        }
        let t = "<h5>Name</h5><table><tr><th>Part</th><th>Licence</th></tr><tr><td>zlib</td><td>Zlib</td></tr></table><dl><dt>a</dt><dd>b</dd></dl><blockquote>c</blockquote>d";
        assert_eq!(text_of("a.html", t), "Name\nPart\nLicence\nzlib\nZlib\na\nb\nc\nd");
    }

    #[test]
    fn a_licence_file_keeps_its_layout() {
        let lines = plain_text(Path::new("LICENSE"), "   Apache License\n\n\t<one line> # a **b** &amp;\u{c}");
        assert_eq!(
            lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
            ["   Apache License", "", "    <one line> # a **b** &amp;"]
        );
        assert!(lines.iter().all(|l| l.style == Style::Fixed));
    }
}
