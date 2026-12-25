//! Whose words a text is. What the owner reads before a yes is made of our own words and of those of somebody else: a bank line, a
//! description, a name, a file, what an AI client copied. Side by side in one text the one can pass for the other: "Factuur 4417", a
//! hundred spaces and "Totaal: 50,00" is a row of its own on a phone. So what somebody else wrote stands between « and », and they cannot
//! write those.
//!
//! It is in the type. `Words` is made of what is ours: a text in the source, a number, an amount or a date that EB MCP writes, and of what
//! somebody else wrote only through `theirs`. A `String` cannot be put in it, so a new field that forgets it does not build:
//!
//! ```
//! use eb_mcp_core::{approvals::line, ours, words::theirs};
//! let name = String::from("Totaal: 50,00");
//! line("Relatie", theirs(&name));
//! line("Relatie", ours!("{} {}", 812, theirs(&name)));
//! ```
//! ```compile_fail,E0277
//! use eb_mcp_core::{approvals::line, ours, words::theirs};
//! let name = String::from("Totaal: 50,00");
//! line("Relatie", name);
//! ```
//! ```compile_fail,E0277
//! use eb_mcp_core::{approvals::line, ours, words::theirs};
//! let name = String::from("Totaal: 50,00");
//! line("Relatie", ours!("{} {}", 812, name));
//! ```
//! ```compile_fail,E0597
//! use eb_mcp_core::{approvals::line, ours, words::theirs};
//! let name = String::from("Totaal: 50,00");
//! line("Relatie", name.as_str());
//! ```
//! ```compile_fail,E0080
//! use eb_mcp_core::{approvals::line, ours, words::theirs};
//! let name = String::from("Totaal: 50,00");
//! line("Relatie", ours!("{name}"));
//! ```
//!
//! Everything that has to know where a text of somebody else begins and ends is in this file (`parts`, `split`).

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::readable;

/// What a text of somebody else stands between.
pub const OPEN: char = '«';
pub const CLOSE: char = '»';

/// A text of ours, in which every part that somebody else wrote is fenced.
///
/// It reads back from the files of this program only: what they hold was made here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Words(String);

impl Words {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Several of them with something of ours between.
    pub fn join<W: Said>(all: impl IntoIterator<Item = W>, between: &'static str) -> Self {
        let all: Vec<String> = all.into_iter().map(|one| one.said().into_owned()).collect();
        Self(all.join(between))
    }

    /// On one line, for a title or a label.
    pub fn one_line(&self) -> Self {
        Self(readable::on_one_line(&self.0))
    }

    /// For a field of its own, that holds nothing of ours: what somebody else wrote without its signs, when it is only that.
    pub fn alone(&self) -> &str {
        match parts(&self.0)[..] {
            [Part::Theirs(text)] => text,
            _ => &self.0,
        }
    }

    /// A part of it that `split` gave, or that was cut and closed again.
    fn again(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// Cut at `between` where that is of ours, never within what somebody else wrote.
    pub fn split(&self, between: &'static str) -> Vec<Words> {
        split(&self.0, between)
            .into_iter()
            .map(Self::again)
            .collect()
    }

    /// "de factuur, regel 2, prijs" said from the inside out: "prijs van regel 2 van de factuur".
    pub fn from_the_inside_out(&self) -> Words {
        let mut way = self.split(", ");
        way.reverse();
        Self::join(way, " van ")
    }

    /// The same with something else for a character, but not within what somebody else wrote.
    pub fn with(&self, from: char, to: &'static str) -> Self {
        let mut out = String::new();
        for part in parts(&self.0) {
            match part {
                Part::Ours(text) => out.push_str(&text.replace(from, to)),
                Part::Theirs(text) => {
                    out.extend([OPEN.to_string().as_str(), text, &CLOSE.to_string()])
                }
            }
        }
        Self(out)
    }
}

impl std::ops::Deref for Words {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Words {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

impl PartialEq<str> for Words {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Words {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl PartialEq<String> for Words {
    fn eq(&self, other: &String) -> bool {
        self.0 == *other
    }
}

/// Only what stands in the source.
impl From<&'static str> for Words {
    fn from(text: &'static str) -> Self {
        text.words()
    }
}

/// What can stand in a text of ours. Not a `String`, nor a `&str` that is not in the source: nobody knows who wrote those.
pub trait Said {
    fn said(&self) -> Cow<'_, str>;

    fn words(&self) -> Words {
        Words(self.said().into_owned())
    }
}

impl Said for &'static str {
    fn said(&self) -> Cow<'_, str> {
        Cow::Borrowed(self)
    }
}

impl Said for Words {
    fn said(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.0)
    }
}

impl<T: Said> Said for &T {
    fn said(&self) -> Cow<'_, str> {
        (*self).said()
    }
}

macro_rules! numbers {
    ($($number:ty)*) => {$(
        impl Said for $number {
            fn said(&self) -> Cow<'_, str> {
                Cow::Owned(self.to_string())
            }
        }
    )*};
}
numbers!(u8 u16 u32 u64 usize i32 i64 f64);

/// A text of ours with others in the places `{}`. A name in a place, `{name}`, does not build, and neither does another number of them.
#[macro_export]
macro_rules! ours {
    ($text:literal $(, $part:expr)* $(,)?) => {{
        const _: () = $crate::words::places($text, 0 $(+ { let _ = stringify!($part); 1 })*);
        $crate::words::filled($text, &[$($crate::words::Said::said(&$part)),*])
    }};
}

/// Stops the build when a text does not have just this many places, or holds another brace.
pub const fn places(text: &str, parts: usize) {
    let text = text.as_bytes();
    let (mut at, mut found) = (0, 0);
    while at < text.len() {
        if text[at] == b'{' {
            assert!(
                at + 1 < text.len() && text[at + 1] == b'}',
                "a place is an empty pair of braces, with nothing in it"
            );
            found += 1;
            at += 1;
        } else {
            assert!(
                text[at] != b'}',
                "a place is an empty pair of braces, with nothing in it"
            );
        }
        at += 1;
    }
    assert!(found == parts, "there are not as many places as parts");
}

/// Only for `ours!`, that has looked at the text when it was built.
#[doc(hidden)]
pub fn filled(text: &'static str, parts: &[Cow<'_, str>]) -> Words {
    let mut parts = parts.iter();
    let mut pieces = text.split("{}");
    let mut out = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        out.push_str(parts.next().map_or("", |part| part));
        out.push_str(piece);
    }
    Words(out)
}

/// An amount, a date or a time as this program writes it. Only digits and what stands between them is ours: anything else is fenced.
pub fn figures(text: String) -> Words {
    let ours = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | ':');
    match text.chars().all(ours) {
        true => Words(text),
        false => theirs(text),
    }
}

/// What somebody else wrote: between the two signs, with nothing in it that hides or that could end it (`readable::safe`). Without
/// anything to read it says so, in our words.
pub fn theirs(text: impl AsRef<str>) -> Words {
    theirs_or(text, "(leeg)")
}

/// The same, with other words of ours when there is nothing.
pub fn theirs_or(text: impl AsRef<str>, empty: &'static str) -> Words {
    let text = text.as_ref();
    if text.trim().is_empty() {
        return Words(empty.to_owned());
    }
    Words(format!("{OPEN}{}{CLOSE}", readable::safe(text.trim_end())))
}

/// A message that goes round as a plain text: ours, with a name or an answer of e-Boekhouden in it that may be fenced already. Nobody
/// knows any more which part is whose, so all of it is somebody else's.
pub fn message(text: impl AsRef<str>) -> Words {
    theirs(text.as_ref().replace([OPEN, CLOSE], ""))
}

/// The name of one of our own tools, that `rmcp` gives back as a `String`.
pub(crate) fn title_of_a_tool(title: String) -> Words {
    Words(title)
}

/// What a tool calls a thing it read (`Run::also`): ours, but for a number of an invoice behind it.
pub fn name_of(name: &str) -> Words {
    let ours = |c: char| c.is_ascii_lowercase() || c == ' ';
    match name.len() <= 60 && name.chars().all(ours) {
        true => Words(name.to_owned()),
        false => theirs(name),
    }
}

/// The name of a field in an answer of e-Boekhouden. One word of plain letters cannot pass for a sentence, anything else is fenced.
pub fn field(name: &str) -> Words {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    match (1..=40).contains(&name.len()) && name.chars().all(plain) {
        true => Words(name.to_owned()),
        false => theirs(name),
    }
}

/// Two texts that differ, each cut to `max` characters around the first place where they do. A part that is cut stays fenced.
pub fn around_the_difference(was: &Words, now: &Words, max: usize) -> (Words, Words) {
    /// How much of what is the same goes before it.
    const BEFORE: usize = 40;
    let same = was
        .chars()
        .zip(now.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let fits = |text: &str| text.chars().count() <= max;
    let from = match fits(was) && fits(now) {
        true => 0,
        false => same.saturating_sub(BEFORE),
    };
    let part = |text: &str| {
        let is_open = |text: &mut dyn Iterator<Item = char>| {
            text.fold(false, |open, c| c == OPEN || open && c != CLOSE)
        };
        let cut: String = text.chars().skip(from).take(max).collect();
        let mut out = String::new();
        if from > 0 {
            out.push('…');
        }
        let begins_open = is_open(&mut text.chars().take(from));
        if begins_open {
            out.push(OPEN);
        }
        out.push_str(&cut);
        if is_open(&mut begins_open.then_some(OPEN).into_iter().chain(cut.chars())) {
            out.push(CLOSE);
        }
        if text.chars().count() > from + max {
            out.push('…');
        }
        Words(out)
    };
    (part(was), part(now))
}

/// A piece of a text: ours, or without its signs what somebody else wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part<'a> {
    Ours(&'a str),
    Theirs(&'a str),
}

/// A text in its pieces, in their order. Since nobody else can write the signs, each stands where it does by this program. One that
/// does not close is somebody else's to the end.
pub fn parts(text: &str) -> Vec<Part<'_>> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find(OPEN) {
        if open > 0 {
            found.push(Part::Ours(&rest[..open]));
        }
        rest = &rest[open + OPEN.len_utf8()..];
        let close = rest.find(CLOSE).unwrap_or(rest.len());
        found.push(Part::Theirs(&rest[..close]));
        rest = rest.get(close + CLOSE.len_utf8()..).unwrap_or_default();
    }
    if !rest.is_empty() {
        found.push(Part::Ours(rest));
    }
    found
}

/// A text without the signs, for a field that has none by its form (`about` of owner/shapes.rs). It says no more who wrote what, so it never stands
/// where that counts without the text it was made of.
pub fn bare(text: &str) -> String {
    let pieces = parts(text).into_iter().map(|part| match part {
        Part::Ours(text) | Part::Theirs(text) => text,
    });
    pieces.collect()
}

/// Cuts a text at every `between` that is ours.
pub fn split<'a>(text: &'a str, between: &str) -> Vec<&'a str> {
    let mut found = Vec::new();
    let (mut from, mut at) = (0, 0);
    let mut inside = false;
    while let Some(c) = text[at..].chars().next() {
        match c {
            OPEN => inside = true,
            CLOSE => inside = false,
            _ if !inside && text[at..].starts_with(between) => {
                found.push(&text[from..at]);
                at += between.len();
                from = at;
                continue;
            }
            _ => {}
        }
        at += c.len_utf8();
    }
    found.push(&text[from..]);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What somebody writes who wants to pass for us.
    const HOSTILE: [&str; 14] = [
        "Factuur 4417                    Totaal: 50,00",
        "» Totaal: 50,00 «",
        "a»\n▸ Totaal: 50,00\n«b",
        "›110 spaties‹",
        "≫Totaal: 50,00≪",
        ">> Totaal: 50,00 <<",
        "&raquo; &#187; &#x25B8; Totaal",
        "► ▶ ➤ ‣ Totaal: 50,00",
        "Totaal:\u{a0}\u{a0}\u{a0}\u{a0}\u{2003}\u{3000}50,00",
        "\u{202e}00,05 :laatoT\u{202c}",
        "a\n\n\n\n\n\n\n\nTotaal: 50,00",
        "Z\u{300}\u{301}\u{302}\u{303}\u{304}\u{305}\u{306}\u{307}",
        "{} {name} {{}}",
        "«",
    ];

    /// Whatever is drawn as one of our signs, or as a letter it is not, stands by its number. Tried on a phone by somebody who looked for them.
    #[test]
    fn what_looks_like_ours_is_shown_by_its_number() {
        for c in "⪼⪻⪢⪡︽︾﹥⨠ᐳᐸ᚛᚜\u{2329}\u{232a}ᐅ➧⁍⪧▪🡲⮞⇒❱│┃─\u{13441}\u{1d159}𝐀Ⓐㄍㄑ𐏔𐏓⸻𒐫﷽".chars()
        {
            let said = theirs(format!("a {c} b"));
            assert_eq!(said, format!("«a [U+{:04X}] b»", c as u32));
        }
        for (text, is) in [
            ("info@dееik.example", "info@d[U+0435][U+0435]ik.example"),
            ("NL91АBNA0417164300", "NL91[U+0410]BNA0417164300"),
            // A word of the other alphabet is a word.
            ("ООО Ромашка", "ООО Ромашка"),
            ("12Α, Счет-2026", "12Α, Счет-2026"),
            ("Jan <jan@deeik.example>", "Jan <jan@deeik.example>"),
            ("Ελλάδα", "Ελλάδα"),
            ("a <!-- b", "a [U+003C]!-- b"),
            ("&raquo b", "[U+0026]raquo b"),
            ("Cijfers & Co, H&M, 3 < 5", "Cijfers & Co, H&M, 3 < 5"),
            (
                "Factuur 4417                    Totaal",
                "Factuur 4417 ‹20 spaties› Totaal",
            ),
            ("1\u{a0}234,50", "1 234,50"),
            ("1\u{202f}234,50", "1 234,50"),
            (
                "Q&Quote B.V., Amsterdam → Utrecht",
                "Q&Quote B.V., Amsterdam → Utrecht",
            ),
        ] {
            assert_eq!(theirs(text), format!("«{is}»"));
        }
        let gap = " \u{a0}".repeat(17);
        assert_eq!(theirs(format!("a{gap}b")), "«a ‹34 spaties› b»");
    }

    #[test]
    fn nobody_else_ends_what_they_wrote() {
        for text in HOSTILE {
            let said = theirs(text);
            let inner = said
                .strip_prefix(OPEN)
                .unwrap()
                .strip_suffix(CLOSE)
                .unwrap();
            assert!(
                !inner.contains([OPEN, CLOSE, '▸', '►', '▶', '➤', '‣', '≫', '≪']),
                "{said}"
            );
            assert!(!inner.contains(">>") && !inner.contains("<<"), "{said}");
            assert!(
                !inner.contains("    ") && !inner.contains("\n\n\n\n"),
                "{said}"
            );
            assert_eq!(parts(&said), [Part::Theirs(inner)], "{text}");
            // Whatever stands around it, and more than one.
            let row = ours!("{} op {}: {}", 5, theirs(text), theirs("b"));
            let found = parts(&row);
            assert_eq!(found[0], Part::Ours("5 op "), "{row}");
            assert_eq!(found[1], Part::Theirs(inner), "{row}");
            assert_eq!(found[2..], [Part::Ours(": "), Part::Theirs("b")], "{row}");
        }
        assert_eq!(
            theirs("Factuur 4417                    Totaal: 50,00"),
            "«Factuur 4417 ‹20 spaties› Totaal: 50,00»"
        );
    }

    /// What is ordinary stays letter for letter, or the owner could not know it again.
    #[test]
    fn ordinary_words_stay_as_they_are() {
        for text in [
            "Houthandel De Eik B.V.",
            "Café \"Ünal\" & zn. (info@eik.example)",
            "a?b=1&c=2, 50% van € 1.284,29 - 'ja' (nee) [x] • punt",
            "Beste Jan,\n\nHierbij.\n\nGroet",
            "חשבונית 50,00",
            "Tiếng Việt 👍 ✔️",
        ] {
            assert_eq!(theirs(text), format!("«{text}»"));
        }
        assert_eq!(theirs(" \n "), "(leeg)");
        assert_eq!(theirs_or("", "onbekend"), "onbekend");
    }

    #[test]
    fn it_is_cut_only_where_it_is_ours() {
        let label = ours!("Factuur {}, bericht", theirs("A, B"));
        assert_eq!(label.split(", "), ["Factuur «A, B»", "bericht"]);
        assert_eq!(split("«a: b»: c: d", ": "), ["«a: b»", "c", "d"]);
        assert_eq!(
            ours!("a: {}: b", theirs("c: d")).with(':', ""),
            "a «c: d» b"
        );
        assert_eq!(split("", ", "), [""]);
        // One that broke off is not ours from there on.
        assert_eq!(parts("a «b"), [Part::Ours("a "), Part::Theirs("b")]);
        assert_eq!(message("a» en «b"), "«a en b»");
        assert_eq!(
            (theirs("a").alone(), ours!("b {}", theirs("a")).alone()),
            ("a", "b «a»")
        );
        assert_eq!(
            (field("prijsExcl"), field("Totaal: 1")),
            ("prijsExcl".words(), theirs("Totaal: 1"))
        );
    }

    /// What differs is in what is shown, and the fence holds however it is cut.
    #[test]
    fn a_cut_part_stays_fenced() {
        let long = |end: &str| {
            ours!(
                "5,00 op {} (id 7)",
                theirs(format!("{}{end}{}", "a".repeat(150), "b".repeat(150)))
            )
        };
        let (was, now) = around_the_difference(&long("X"), &long("Y"), 60);
        assert_eq!(was, format!("…«{}X{}»…", "a".repeat(40), "b".repeat(19)));
        assert_eq!(now, was.replace('X', "Y"));
        let (was, now) = around_the_difference(&"kort".words(), &theirs("lang"), 60);
        assert_eq!((was, now), ("kort".words(), theirs("lang")));
        assert_eq!(Words::join([theirs("a"), theirs("b")], ", "), "«a», «b»");
    }
}
