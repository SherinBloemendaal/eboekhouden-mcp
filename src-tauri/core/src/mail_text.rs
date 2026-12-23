//! What an HTML message says and where it points, for the person who has to say yes to it. A mail program shows more than the
//! words between the tags: the text of an image that does not load, what stands in a field, the address behind a
//! link, a form or a background.

use crate::readable;

/// A message in pieces, cut as a mail program cuts it.
enum Piece<'a> {
    Text(&'a str),
    Tag(Tag<'a>),
}

struct Tag<'a> {
    /// In small letters, with its slash: "br", "/p".
    name: String,
    /// The names in small letters, the values as they stand.
    attributes: Vec<(String, &'a str)>,
}

/// Only what a mail program takes for a tag is one: a `<` before a letter, `/`, `!` or `?`, up to its `>`, where a
/// `>` between the quotes of a value does not count. A loose one, or one that never ends, is text.
fn pieces(html: &str) -> Vec<Piece<'_>> {
    let mut found = Vec::new();
    let (mut text, mut at) = (0, 0);
    while let Some(next) = html[at..].find('<') {
        let start = at + next;
        match tag(&html[start + 1..]) {
            Some((tag, length)) => {
                found.push(Piece::Text(&html[text..start]));
                found.push(Piece::Tag(tag));
                at = start + 1 + length;
                text = at;
            }
            None => at = start + 1,
        }
    }
    found.push(Piece::Text(&html[text..]));
    found
}

/// The tag whose inside starts here, and how long it is with its `>`.
fn tag(inside: &str) -> Option<(Tag<'_>, usize)> {
    if !inside.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')) {
        return None;
    }
    let space = |c: char| c.is_ascii_whitespace() || c == '/';
    let name_end = inside[1..]
        .find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>'))
        .map(|end| end + 1)?;
    let name = inside[..name_end].to_ascii_lowercase();
    let mut attributes = Vec::new();
    let mut at = name_end;
    loop {
        at += inside[at..].find(|c: char| !space(c))?;
        if inside[at..].starts_with('>') {
            return Some((Tag { name, attributes }, at + 1));
        }
        // A `=` at the start belongs to the name, as in a browser.
        let first = inside[at..].chars().next()?.len_utf8();
        let end =
            at + first + inside[at + first..].find(|c: char| space(c) || matches!(c, '=' | '>'))?;
        let attribute = inside[at..end].to_ascii_lowercase();
        at = end + inside[end..].find(|c: char| !c.is_ascii_whitespace())?;
        let mut value = "";
        if inside[at..].starts_with('=') {
            at += 1;
            at += inside[at..].find(|c: char| !c.is_ascii_whitespace())?;
            match inside[at..].chars().next()? {
                quote @ ('"' | '\'') => {
                    let length = inside[at + 1..].find(quote)?;
                    value = &inside[at + 1..at + 1 + length];
                    at += length + 2;
                }
                _ => {
                    let length =
                        inside[at..].find(|c: char| c.is_ascii_whitespace() || c == '>')?;
                    value = &inside[at..at + length];
                    at += length;
                }
            }
        }
        attributes.push((attribute, value));
    }
}

/// The attributes a mail program shows as words, or reads out.
const SAID: [&str; 8] = [
    "alt",
    "value",
    "placeholder",
    "title",
    "label",
    "aria-label",
    "summary",
    "srcdoc",
];

/// A message as plain words: the user reads what will be sent, not markup.
pub fn plain(html: &str) -> String {
    // Line ends in the source are only white space in HTML; the breaks come from the tags.
    let html = html.replace(['\n', '\r'], " ");
    let mut out = String::new();
    for piece in pieces(&html) {
        match piece {
            Piece::Text(text) => out.push_str(&entities(text)),
            Piece::Tag(tag) => {
                if matches!(
                    tag.name.as_str(),
                    "br" | "/p" | "/div" | "/li" | "/tr" | "/h1" | "/h2" | "/h3" | "/h4" | "/table"
                ) {
                    out.push('\n');
                }
                for (name, value) in &tag.attributes {
                    if SAID.contains(&name.as_str()) && !value.trim().is_empty() {
                        out.push_str(&format!(" [{name}: {}] ", entities(value).trim()));
                    }
                }
            }
        }
    }
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    let mut text = String::new();
    for line in lines {
        if line.is_empty() && (text.is_empty() || text.ends_with("\n\n")) {
            continue;
        }
        text.push_str(line);
        text.push('\n');
    }
    text.trim().to_owned()
}

/// Every address a message points at that its plain words do not have to show: behind a link, an image, a form or a
/// background, in a style, in a comment. A link's words can say one thing and lead somewhere else, and an image
/// can report that the mail was opened.
pub fn links(html: &str) -> Vec<String> {
    /// Attributes that hold an address, also one without `https://` before it.
    const POINTS: [&str; 14] = [
        "href",
        "src",
        "action",
        "formaction",
        "background",
        "poster",
        "cite",
        "data",
        "srcset",
        "xlink:href",
        "longdesc",
        "ping",
        "codebase",
        "lowsrc",
    ];
    let mut found: Vec<String> = Vec::new();
    let mut add = |link: &str| {
        let link = link.trim();
        if !link.is_empty() && !found.iter().any(|f| f == link) {
            found.push(link.to_owned());
        }
    };
    for piece in pieces(html) {
        let Piece::Tag(tag) = piece else { continue };
        for (name, value) in &tag.attributes {
            let value = entities(value);
            if POINTS.contains(&name.as_str()) {
                add(&value);
            }
        }
    }
    // The whole source, as one text: whatever carries an address in a place nobody thought of.
    let source = entities(html);
    let lower = source.to_ascii_lowercase();
    for (at, _) in lower.match_indices("url(") {
        let inside = source[at + 4..].split(')').next().unwrap_or_default();
        add(inside.trim().trim_matches(['"', '\'']));
    }
    for link in readable::links(&source) {
        if !found.iter().any(|f| f.contains(&link)) {
            found.push(link);
        }
    }
    found
}

/// The characters HTML writes by name or by number, as a mail program shows them. One pass, so `&amp;lt;` stays
/// `&lt;`.
fn entities(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match entity(rest) {
            Some((c, length)) => {
                out.push(c);
                rest = &rest[length..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The character the entity at the start of `text` stands for, and how long it is written.
fn entity(text: &str) -> Option<(char, usize)> {
    if let Some(number) = text.strip_prefix("&#") {
        let (digits, radix) = match number.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16),
            None => (number, 10),
        };
        let length = digits
            .find(|c: char| !c.is_digit(radix))
            .unwrap_or(digits.len());
        let c = char::from_u32(u32::from_str_radix(&digits[..length], radix).ok()?)?;
        // The `;` may be left out after a number.
        let end = text.len() - digits.len() + length;
        return Some((c, end + usize::from(text[end..].starts_with(';'))));
    }
    let end = text.find(';').filter(|end| *end <= 10)?;
    let c = match &text[1..end] {
        "nbsp" => '\u{a0}',
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "euro" => '€',
        "ensp" | "emsp" | "thinsp" => ' ',
        "shy" => '\u{ad}',
        "zwj" => '\u{200d}',
        "zwnj" => '\u{200c}',
        "colon" => ':',
        "sol" => '/',
        "period" => '.',
        "commat" => '@',
        _ => return None,
    };
    Some((c, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only what a mail program takes for a tag is left out of the text of a mail.
    #[test]
    fn a_loose_angle_bracket_hides_nothing() {
        for (html, text) in [
            ("1 < 2 en betaal op NL91", "1 < 2 en betaal op NL91"),
            ("<p>a</p><3 b", "a\n<3 b"),
            ("a <b>b</b> <!-- c --> <?d?>e", "a b  e"),
            // A tag that never ends: a mail program may drop the rest, and the user has to know of it.
            ("a <a href='x' b c", "a <a href='x' b c"),
            ("a <a href=\"x>b</a> c", "a <a href=\"x>b c"),
            // A `>` between quotes does not end it.
            ("a <a rel='1 > 0'>b</a>", "a b"),
            (
                "a &lt;b&gt; &#78;L &#78L &#x4e;L &amp;lt; &onzin; &",
                "a <b> NL NL NL &lt; &onzin; &",
            ),
            ("een<br>twee<BR/>drie</DIV>vier", "een\ntwee\ndrie\nvier"),
        ] {
            assert_eq!(plain(html), text, "{html}");
        }
    }

    #[test]
    fn says_what_an_image_and_a_field_say() {
        let html = "<img src='x.png' alt=\"Betaal op NL91 ABNA 0417 1643 00\"><input value='NL20INGB0001234567'>\
                    <input placeholder=\"bel 0900-12345678\"><a title=\"&#78;ieuw\">hier</a>";
        let text = plain(html);
        for says in [
            "[alt: Betaal op NL91 ABNA 0417 1643 00]",
            "[value: NL20INGB0001234567]",
            "[placeholder: bel 0900-12345678]",
            "[title: Nieuw] hier",
        ] {
            assert!(text.contains(says), "{says} in {text}");
        }
    }

    #[test]
    fn finds_every_address_a_message_points_at() {
        for (html, link) in [
            (
                "<a href=\"https://evil.example/x\">https://bank.nl</a>",
                "https://evil.example/x",
            ),
            (
                "<img SRC='https://t.example/p.gif'>",
                "https://t.example/p.gif",
            ),
            (
                "<a href=https://evil.example/x>nog eens</a>",
                "https://evil.example/x",
            ),
            (
                "<form action='https://evil.example/f'>",
                "https://evil.example/f",
            ),
            ("<form action=/betaal>", "/betaal"),
            ("<a href=\"&#47;betaal/9\">x</a>", "/betaal/9"),
            (
                "<button formaction=\"//evil.example/b\">",
                "//evil.example/b",
            ),
            (
                "<td background=\"https://evil.example/bg.png\">",
                "https://evil.example/bg.png",
            ),
            (
                "<div style=\"background: url('https://evil.example/c.png')\">",
                "https://evil.example/c.png",
            ),
            ("<style>a{background:URL(/beeld/7)}</style>", "/beeld/7"),
            (
                "<style>@import 'https://evil.example/s.css';</style>",
                "https://evil.example/s.css",
            ),
            (
                "<!-- https://evil.example/comment -->",
                "https://evil.example/comment",
            ),
            (
                "<a href=\"&#104;ttps&colon;//evil.example/e\">x</a>",
                "https://evil.example/e",
            ),
            (
                "<a data-later=\"https://evil.example/d\">x</a>",
                "https://evil.example/d",
            ),
            (
                "<a href=\"mailto:info@evil.example\">x</a>",
                "mailto:info@evil.example",
            ),
        ] {
            assert!(
                links(html).iter().any(|l| l == link),
                "{html}: {:?}",
                links(html)
            );
        }
        assert!(links("<p style=\"color: red\">Geen links, 3 < 4.</p>").is_empty());
    }
}
