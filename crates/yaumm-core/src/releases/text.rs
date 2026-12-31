//! Turns Markdown and HTML into a few kinds of plain text blocks. Nothing is
//! executed or loaded, and only the words survive.

/// Longer texts are histories of many versions.
const MAX_BLOCKS: usize = 60;
/// Their content is not meant to be read.
const HIDDEN: [&str; 4] = ["head", "style", "script", "title"];
const ENTITIES: [(&str, &str); 15] = [
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", " "),
    ("ndash", "–"),
    ("mdash", "—"),
    ("hellip", "…"),
    ("bull", "•"),
    ("lsquo", "‘"),
    ("rsquo", "’"),
    ("ldquo", "“"),
    ("rdquo", "”"),
    ("copy", "©"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading(String),
    /// An entry of a list. `depth` starts at 0.
    Point {
        depth: usize,
        text: String,
    },
    Paragraph(String),
}

pub(super) fn is_html(text: &str) -> bool {
    text.contains("</") || text.contains("<br") || text.contains("<li")
}

pub(super) fn from_html(html: &str) -> Vec<Block> {
    from_lines(&without_tags(html, true))
}

/// Markdown can contain HTML, too.
pub(super) fn from_markdown(markdown: &str) -> Vec<Block> {
    from_lines(&without_tags(markdown, false))
}

/// Replaces tags by the Markdown that means the same.
fn without_tags(text: &str, is_html: bool) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    let mut list_depth: usize = 0;
    let mut is_code = false;
    while let Some(c) = rest.chars().next() {
        if c == '<'
            && !is_code
            && let Some((tag, after)) = split_tag(rest)
        {
            rest = after;
            let name = tag
                .split(|c: char| c.is_whitespace() || c == '>')
                .next()
                .unwrap_or_default()
                .trim_end_matches('/')
                .to_lowercase();
            match name.as_str() {
                _ if tag.contains("://") && !tag.contains(char::is_whitespace) => {
                    output.push_str(tag);
                }
                hidden if HIDDEN.contains(&hidden) => rest = after_element(rest, hidden),
                "ul" | "ol" => {
                    list_depth += 1;
                    output.push('\n');
                }
                "/ul" | "/ol" => {
                    list_depth = list_depth.saturating_sub(1);
                    output.push('\n');
                }
                "li" => {
                    output.push('\n');
                    output.push_str(&"  ".repeat(list_depth.saturating_sub(1)));
                    output.push_str("- ");
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => output.push_str("\n\n# "),
                "/h1" | "/h2" | "/h3" | "/h4" | "/h5" | "/h6" | "/p" | "/div" | "/tr" => {
                    output.push_str("\n\n");
                }
                // Inside of a point, a paragraph is only its text.
                "p" | "div" if !output.ends_with("- ") => output.push_str("\n\n"),
                "br" => output.push('\n'),
                _ => {}
            }
            continue;
        }
        if c == '&'
            && !is_code
            && let Some((character, after)) = split_entity(rest)
        {
            output.push_str(&character);
            rest = after;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        if !is_html {
            is_code ^= c == '`';
            output.push(c);
        } else if !c.is_whitespace() {
            output.push(c);
        } else if !output.ends_with(char::is_whitespace) {
            output.push(' ');
        }
    }
    output
}

/// A lone `<` is part of the text.
fn split_tag(text: &str) -> Option<(&str, &str)> {
    if let Some(comment) = text.strip_prefix("<!--") {
        let (_, after) = comment.split_once("-->")?;
        return Some(("", after));
    }
    let content = text.strip_prefix('<')?;
    let is_tag = content.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
    content.split_once('>').filter(|_| is_tag)
}

fn after_element<'a>(text: &'a str, name: &str) -> &'a str {
    let end = format!("</{name}");
    // Works on bytes, so that the position stays right for every language.
    let start = text
        .as_bytes()
        .windows(end.len())
        .position(|part| part.eq_ignore_ascii_case(end.as_bytes()));
    start
        .and_then(|start| text[start..].split_once('>'))
        .map_or("", |(_, after)| after)
}

pub(super) fn entity(name: &str) -> Option<String> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        return char::from_u32(code.ok()?).map(String::from);
    }
    let (_, text) = ENTITIES.iter().find(|(known, _)| *known == name)?;
    Some((*text).to_owned())
}

fn split_entity(text: &str) -> Option<(String, &str)> {
    let (name, after) = text.strip_prefix('&')?.split_once(';')?;
    Some((entity(name)?, after))
}

fn from_lines(text: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    // Whether the next line can belong to the last block.
    let mut is_open = false;
    for line in text.lines() {
        let content = line.trim_start().trim_start_matches("> ").trim();
        let is_rule = content.len() >= 3 && content.chars().all(|c| "-=*_ ".contains(c));
        if content.is_empty() || is_rule || content.starts_with("```") || content.starts_with('|') {
            is_open = false;
            continue;
        }
        let indentation = line.len() - line.trim_start().len();
        if let Some(heading) = heading(content) {
            push(&mut blocks, Block::Heading(heading));
            is_open = false;
        } else if let Some(point) = point(content) {
            // Some texts have no other mark for a heading.
            if is_open
                && let Some(Block::Paragraph(title)) = blocks.last()
                && title.ends_with(':')
                && !title.contains('\n')
            {
                let title = title.trim_end_matches(':').to_owned();
                blocks.pop();
                blocks.push(Block::Heading(title));
            }
            let depth = (indentation / 2).min(3);
            push(&mut blocks, Block::Point { depth, text: point });
            is_open = true;
        } else {
            let content = words(content);
            match blocks.last_mut() {
                Some(Block::Point { text, .. }) if is_open => {
                    text.push(' ');
                    text.push_str(&content);
                }
                Some(Block::Paragraph(text)) if is_open => {
                    text.push('\n');
                    text.push_str(&content);
                }
                _ => {
                    push(&mut blocks, Block::Paragraph(content));
                    is_open = true;
                }
            }
        }
        if blocks.len() > MAX_BLOCKS {
            blocks.truncate(MAX_BLOCKS);
            blocks.push(Block::Paragraph("…".to_owned()));
            break;
        }
    }
    // Headings without content belong to what was left out, e.g. a table.
    let is_followed =
        |index: usize| !matches!(blocks.get(index + 1), None | Some(Block::Heading(_)));
    let mut kept: Vec<Block> = blocks
        .iter()
        .enumerate()
        .filter(|(index, block)| !matches!(block, Block::Heading(_)) || is_followed(*index))
        .map(|(_, block)| block.clone())
        .collect();
    let shift = kept.iter().filter_map(depth_of).min().unwrap_or(0);
    for block in &mut kept {
        if let Block::Point { depth, .. } = block {
            *depth -= shift;
        }
    }
    kept
}

fn depth_of(block: &Block) -> Option<usize> {
    match block {
        Block::Point { depth, .. } => Some(*depth),
        _ => None,
    }
}

fn push(blocks: &mut Vec<Block>, block: Block) {
    let (Block::Heading(text) | Block::Paragraph(text) | Block::Point { text, .. }) = &block;
    // GitHub adds this link to every generated text.
    if !text.is_empty() && !text.starts_with("Full Changelog") {
        blocks.push(block);
    }
}

fn heading(line: &str) -> Option<String> {
    let text = line.trim_start_matches('#');
    let is_heading = text.len() < line.len() && text.starts_with(char::is_whitespace);
    if is_heading {
        return Some(words(
            text.trim_matches(['#', ' ', '\t']).trim_end_matches(':'),
        ));
    }
    // A line that is bold as a whole.
    let text = line.strip_prefix("**")?.strip_suffix("**")?;
    (!text.contains("**")).then(|| words(text.trim_end_matches(':')))
}

fn point(line: &str) -> Option<String> {
    let text = ["- ", "* ", "+ ", "• "]
        .iter()
        .find_map(|mark| line.strip_prefix(mark))
        .or_else(|| {
            let (number, text) = line.split_once(['.', ')'])?;
            let is_number = (1..=2).contains(&number.len())
                && number.chars().all(|c| c.is_ascii_digit())
                && text.starts_with(' ');
            is_number.then_some(text)
        })?;
    let text = text.trim();
    let text = ["[x] ", "[X] ", "[ ] "]
        .iter()
        .find_map(|mark| text.strip_prefix(mark))
        .unwrap_or(text);
    Some(words(without_author(text)))
}

/// GitHub appends the person and the request to every change.
fn without_author(text: &str) -> &str {
    match text.rsplit_once(" by @") {
        Some((change, origin)) if origin.contains(" in https://github.com/") => change,
        _ => text,
    }
}

/// Removes links, pictures and emphasis from a line.
fn words(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let (is_picture, link) = match rest.strip_prefix('!') {
            Some(link) => (true, link),
            None => (false, rest),
        };
        if let Some((title, after)) = split_link(link) {
            if !is_picture {
                output.push_str(&words(title));
            }
            rest = after;
        } else if let Some(after) = rest.strip_prefix("**") {
            rest = after;
        } else {
            rest = &rest[c.len_utf8()..];
            let is_escape = c == '\\' && rest.starts_with(|c: char| c.is_ascii_punctuation());
            if c != '`' && !is_escape {
                output.push(c);
            }
        }
    }
    output.trim().to_owned()
}

/// Splits `[title](address) rest`. The title can contain brackets itself.
fn split_link(text: &str) -> Option<(&str, &str)> {
    let content = text.strip_prefix('[')?;
    let mut depth = 1_usize;
    let end = content.find(|c| {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        depth == 0
    })?;
    let (_, after) = content[end + 1..].strip_prefix('(')?.split_once(')')?;
    Some((&content[..end], after))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heading(text: &str) -> Block {
        Block::Heading(text.to_owned())
    }

    fn paragraph(text: &str) -> Block {
        Block::Paragraph(text.to_owned())
    }

    fn point(depth: usize, text: &str) -> Block {
        let text = text.to_owned();
        Block::Point { depth, text }
    }

    #[test]
    fn markdown_of_real_projects_becomes_readable() {
        let text = "> 🌐 [English](#english)\r\n\r\n<a id=\"x\"></a>\r\n## English\r\n\r\n\
            Two `lines`\r\nof **text**.\r\n\r\n### What's New:\r\n\r\n\
            1. Fixed a crash ([#1](https://x.example/1) [ #2](https://x.example/2)).\r\n\
            - [x] \"Update All\" - #476\r\n  * Nested\r\n\
            * Faster by @me in https://github.com/a/b/pull/3\r\n\r\n\
            **Full Changelog**: https://github.com/a/b/compare/1...2";
        assert_eq!(
            from_markdown(text),
            [
                paragraph("🌐 English"),
                heading("English"),
                paragraph("Two lines\nof text."),
                heading("What's New"),
                point(0, "Fixed a crash (#1 #2)."),
                point(0, "\"Update All\" - #476"),
                point(1, "Nested"),
                point(0, "Faster"),
            ]
        );
    }

    #[test]
    fn pictures_and_tables_are_left_out() {
        let text = "[![badge](https://x.example/a.png)](https://x.example)\n\n## Downloads\n\n\
            | Mac | Windows |\n|---|---|\n| [a](b) | c |\n<!-- a <b> -->\n---\n";
        assert_eq!(from_markdown(text), []);
    }

    #[test]
    fn html_pages_become_readable() {
        let html = "<html><head><title>No</title><style>li { a: b }</style></head><body>\n\
            <h2>Demo&nbsp;8.3 &amp; more</h2>\n<ul class=\"x\">\n\t<li>[UA] One\n\t  <span>VB-1</span></li>\n\
            <li><p>Two &#8211; &lt;b&gt;</p><ul><li>Nested</li></ul></li></ul>\n\
            <p>First<br/>second <a href=\"x\">link</a></p><script>alert('</p>')</script></body></html>";
        assert!(is_html(html));
        assert_eq!(
            from_html(html),
            [
                heading("Demo 8.3 & more"),
                point(0, "[UA] One VB-1"),
                point(0, "Two – <b>"),
                point(1, "Nested"),
                paragraph("First\nsecond link"),
            ]
        );
    }

    #[test]
    fn wrapped_plain_text_is_joined() {
        let text = "Version 2\n\nNew Features:\n- A new window with\n  a list\n- 1 < 2 & 3\n";
        assert!(!is_html(text));
        assert_eq!(
            from_markdown(text),
            [
                paragraph("Version 2"),
                heading("New Features"),
                point(0, "A new window with a list"),
                point(0, "1 < 2 & 3"),
            ]
        );
    }

    #[test]
    fn long_texts_are_cut_and_broken_ones_are_harmless() {
        assert_eq!(from_markdown(&"- a\n".repeat(500)).len(), MAX_BLOCKS + 1);
        for text in [
            "<",
            "<a",
            "[a](",
            "![",
            "&#xFFFFFFFF;",
            "**",
            "\\",
            "<style>ä",
            "`<",
        ] {
            from_markdown(text);
            from_html(text);
        }
        assert_eq!(
            from_markdown("a <https://x.example>"),
            [paragraph("a https://x.example")]
        );
    }
}
