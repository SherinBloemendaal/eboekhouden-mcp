//! What a person reads before a yes, made so that nothing in it can hide or pass for something else. The words of a
//! proposal come from invoices, bank lines, mails and arguments of an AI client: anyone may have written them.

/// Characters that show nothing, or turn the text around them, and so can make a line read as another one. With the blanks that are no
/// ordinary space it is the list of Gideon (`web/src/lib/unseen.ts`), but for the numbers Unicode gave no character yet.
fn unseen(c: char) -> bool {
    is_blank(c)
        || matches!(c,
        '\u{0}'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}'
        | '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
        | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
        | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}'
        | '\u{600}'..='\u{605}' | '\u{6dd}' | '\u{70f}' | '\u{890}' | '\u{891}' | '\u{8e2}' | '\u{110bd}' | '\u{110cd}'
        | '\u{13430}'..='\u{1343f}' | '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}')
}

/// A blank of another width than a space. Whoever looks in a text takes it for one.
fn is_blank(c: char) -> bool {
    matches!(
        c,
        '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// More blanks in a row than this are counted, and more empty lines, and more marks on one letter.
const BLANKS: usize = 3;
const EMPTY_LINES: usize = 2;
const MARKS: usize = 3;

/// The text with every character that does not show by its number: "[U+202E]", and a run of blanks as "‹110 spaties›". With enough of
/// them whatever stands behind it begins a row of its own. Line breaks stay.
pub fn shown(text: &str) -> String {
    each(&even(text), |_, _| false)
}

/// The same for what somebody else wrote and that stands among our words (`words::theirs`): also by its number whatever is no ordinary
/// letter or sign, since one of those may look like a sign that only this program writes there, and a letter of another alphabet that
/// passes for one of ours in an address.
pub fn safe(text: &str) -> String {
    // The narrow blanks people put in an amount are blanks.
    let text = even(text).replace(['\u{2007}', '\u{2009}', '\u{202f}'], " ");
    let passes = passing_for_ours(&text);
    let whole = text.len();
    each(&text, |before, rest| {
        passes.contains(&(whole - rest.len())) || !is_ordinary(before, rest)
    })
}

/// Line ends of one kind, and one kind of space.
fn even(text: &str) -> String {
    text.replace("\r\n", "\n").replace(['\t', '\u{a0}'], " ")
}

/// Letters of another alphabet that are drawn as one of ours.
const LOOKS_LATIN: &str = "АВЕЅІЈКМНОРСТУХЗаеорсухіјѕԁԛԝһӏνοριυΑΒΕΖΗΙΚΜΝΟΡΤΥΧϲϳօհոսԱՍ";

/// Where such a letter stands in a word with ours: `info@dееik.example`. A word that is all of the other alphabet is a word.
fn passing_for_ours(text: &str) -> std::collections::HashSet<usize> {
    let mut found = std::collections::HashSet::new();
    let of_a_word = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '@' | '+');
    let mut from = 0;
    for word in text.split_inclusive(|c| !of_a_word(c)) {
        if word.contains(|c: char| c.is_ascii_alphabetic()) {
            let there = word.char_indices();
            let there = there.filter(|(_, c)| LOOKS_LATIN.contains(*c));
            found.extend(there.map(|(at, _)| from + at));
        }
        from += word.len();
    }
    found
}

/// A letter, a digit, or a sign people write with. Not one of our own, and nothing that points, frames or is drawn like them: which of the
/// thousands do is not worked out, so whatever is not here is shown by its number.
fn is_ordinary(before: Option<char>, rest: &str) -> bool {
    use icu_properties::props::{EmojiPresentation, GeneralCategory as Of, Script};
    use icu_properties::{CodePointMapData, CodePointSetData};
    const SIGNS: &str = "‘’“”‛‟‚„¡¿§¶·…•†‡‰′″‼⁇⁈⁉、。・！？：；，．％＆＃＠＊／،؛؟۔।॥։׃״׳፡።፣（）［］「」『』【】±×÷¬−≠≈≤≥∞¨´¯¸©®°№™℮→●○■□✓✔✗✘★☆☎✉♥♡☺☹♪♫";
    // Emoji that are an arrow, a triangle or a block.
    const POINT: [std::ops::RangeInclusive<char>; 5] = [
        '\u{23e9}'..='\u{23ec}',
        '\u{25a0}'..='\u{25ff}',
        '\u{2b00}'..='\u{2b4f}',
        '\u{1f519}'..='\u{1f51d}',
        '\u{1f536}'..='\u{1f53d}',
    ];
    const ALPHABETS: [Script; 32] = [
        Script::Common,
        Script::Inherited,
        Script::Latin,
        Script::Greek,
        Script::Cyrillic,
        Script::Armenian,
        Script::Georgian,
        Script::Hebrew,
        Script::Arabic,
        Script::Syriac,
        Script::Thaana,
        Script::Ethiopic,
        Script::Devanagari,
        Script::Bengali,
        Script::Gurmukhi,
        Script::Gujarati,
        Script::Oriya,
        Script::Tamil,
        Script::Telugu,
        Script::Kannada,
        Script::Malayalam,
        Script::Sinhala,
        Script::Thai,
        Script::Lao,
        Script::Tibetan,
        Script::Myanmar,
        Script::Khmer,
        Script::Mongolian,
        Script::Han,
        Script::Hiragana,
        Script::Katakana,
        Script::Hangul,
    ];
    let mut chars = rest.chars();
    let (Some(c), next) = (chars.next(), chars.next()) else {
        return true;
    };
    match c {
        // Two of these are a « in small letters, and one before a letter begins a tag for a client that draws the text as a page.
        '<' => {
            before != Some('<')
                && (is_address_between(rest)
                    || !next
                        .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '!' | '/' | '?')))
        }
        '>' => before != Some('>'),
        '&' => !is_entity(rest),
        // Whole alphabets of bold and slanted letters that pass for the plain ones.
        '\u{1d400}'..='\u{1d7ff}' => false,
        c if c.is_ascii() || SIGNS.contains(c) => true,
        // What does not show is looked at before this, with the marks.
        '\u{fe0f}' => true,
        // Whole words and lines in one letter, wider than a row.
        '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}' => false,
        '\u{2010}'..='\u{2015}' => true,
        c => match CodePointMapData::<Of>::new().get(c) {
            Of::UppercaseLetter
            | Of::LowercaseLetter
            | Of::TitlecaseLetter
            | Of::ModifierLetter
            | Of::OtherLetter
            | Of::DecimalNumber
            | Of::LetterNumber
            | Of::OtherNumber
            | Of::CurrencySymbol
            | Of::NonspacingMark
            | Of::SpacingMark => ALPHABETS.contains(&CodePointMapData::<Script>::new().get(c)),
            _ => {
                let drawn = CodePointSetData::new::<EmojiPresentation>().contains(c)
                    || next == Some('\u{fe0f}')
                        && !matches!(c, '\u{2190}'..='\u{21ff}' | '\u{2794}'..='\u{27bf}' | '\u{2900}'..='\u{297f}');
                let tone = matches!(c, '\u{1f3fb}'..='\u{1f3ff}');
                (drawn || tone) && !POINT.iter().any(|some| some.contains(&c))
            }
        },
    }
}

/// `<jan@deeik.example>`, as mail programs write it.
fn is_address_between(rest: &str) -> bool {
    let inside = rest[1..].split_once('>').map(|(inside, _)| inside);
    inside.is_some_and(|inside| {
        let of_one =
            |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+' | '@');
        inside.contains('@') && inside.chars().all(of_one)
    })
}

/// What a client that draws the text as a page makes another sign of. Some of the old names need no semicolon.
fn is_entity(rest: &str) -> bool {
    const OLD: [&str; 13] = [
        "lt", "LT", "gt", "GT", "amp", "AMP", "quot", "QUOT", "nbsp", "laquo", "raquo", "middot",
        "shy",
    ];
    let name = &rest[1..];
    let end = name
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(name.len());
    name.starts_with('#')
        || end > 0 && name[end..].starts_with(';')
        || OLD.iter().any(|old| name.starts_with(old))
}

/// `ours`: also by its number, by what stands before it and the text from there on.
fn each(text: &str, ours: impl Fn(Option<char>, &str) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut at, mut before) = (0, None);
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let run = |of: &dyn Fn(char) -> bool| {
            let end = rest.find(|c| !of(c)).unwrap_or(rest.len());
            &rest[..end]
        };
        let piece = if matches!(c, ' ' | '\n') {
            let blank = run(&|c| matches!(c, ' ' | '\n'));
            out.push_str(&counted(blank, at == 0));
            blank
        } else if is_mark(c) {
            let marks = run(&is_mark);
            let on_a_letter = before.is_some_and(|c: char| !c.is_whitespace());
            for (nth, mark) in marks.chars().take(MARKS).enumerate() {
                match on_a_letter || nth > 0 {
                    true => out.push(mark),
                    false => out.push_str(&number(mark)),
                }
            }
            match marks.chars().count().saturating_sub(MARKS) {
                0 => {}
                more => out.push_str(&format!("‹en nog {more} tekens op deze letter›")),
            }
            marks
        } else {
            let ordinary = c == '\u{fe0f}' && before.is_some_and(is_symbol);
            if unseen(c) && !ordinary || ours(before, rest) {
                out.push_str(&number(c));
            } else {
                out.push(c);
            }
            &rest[..c.len_utf8()]
        };
        before = piece.chars().next_back();
        at += piece.len();
    }
    out
}

/// A stretch of blanks and line ends as it is shown. `first`: the text begins with it.
fn counted(blank: &str, first: bool) -> String {
    let spaces = |blanks: &str, starts: bool| match blanks.len() {
        n if n > BLANKS => format!("{}‹{n} spaties› ", if starts { "" } else { " " }),
        _ => blanks.to_owned(),
    };
    // Lines with nothing but blanks in them are empty as well.
    let lines = blank.matches('\n').count();
    let Some((_, indent)) = blank.rsplit_once('\n') else {
        return spaces(blank, first);
    };
    let ends = match lines - 1 {
        empty if empty > EMPTY_LINES => format!("\n‹{empty} lege regels›\n"),
        _ => "\n".repeat(lines),
    };
    ends + &spaces(indent, true)
}

fn number(c: char) -> String {
    format!("[U+{:04X}]", c as u32)
}

/// A mark that is drawn on the letter before it, or over the lines around it when there are many.
pub(crate) fn is_mark(c: char) -> bool {
    use icu_properties::{CodePointMapData, props::GeneralCategory};
    // The selectors of an emoji are marks as well, and those are told apart by `unseen`.
    !unseen(c)
        && matches!(
            CodePointMapData::<GeneralCategory>::new().get(c),
            GeneralCategory::NonspacingMark
                | GeneralCategory::SpacingMark
                | GeneralCategory::EnclosingMark
        )
}

/// Whether it has letters that are written from right to left: those turn the order of what stands around them on the row.
pub fn turns(text: &str) -> bool {
    use icu_properties::{CodePointMapData, props::BidiClass};
    let classes = CodePointMapData::<BidiClass>::new();
    text.chars().any(|c| {
        matches!(
            classes.get(c),
            BidiClass::RightToLeft | BidiClass::ArabicLetter | BidiClass::ArabicNumber
        )
    })
}

/// A sign that has a coloured form, which U+FE0F right behind it asks for: an ordinary emoji. Not a letter, a digit or anything
/// an amount or an address is written with.
fn is_symbol(c: char) -> bool {
    matches!(c, '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{2122}' | '\u{2139}' | '\u{2190}'..='\u{27bf}' | '\u{2900}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}')
}

/// The same on one line, for a title or a name.
pub fn one_line(text: &str) -> String {
    on_one_line(&shown(text))
}

/// A text of this program on one line.
pub fn on_one_line(text: &str) -> String {
    text.split('\n')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" / ")
}

/// A value of several lines below its label: each further line starts with a mark, so none of them reads as a
/// line of the question itself.
pub fn below(value: &str) -> String {
    value.replace('\n', "\n  | ")
}

/// A text as it is meant to be read, to look in and never to show: the unseen characters gone, every space a plain one, and
/// digits and letters that only look like the plain ones made plain.
pub fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !unseen(*c) || *c == '\u{2028}' || is_blank(*c))
        .map(|c| match c {
            '\n' => '\n',
            c if c.is_whitespace() => ' ',
            // The full-width forms of ASCII.
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            // Letters and digits of mathematics: bold, italic, script and the rest, in runs of 52 and of 10.
            '\u{1d400}'..='\u{1d6a3}' => {
                let nth = (c as u32 - 0x1d400) % 52;
                char::from_u32(if nth < 26 {
                    0x41 + nth
                } else {
                    0x61 + nth - 26
                })
                .unwrap_or(c)
            }
            '\u{1d7ce}'..='\u{1d7ff}' => digit((c as u32 - 0x1d7ce) % 10),
            '⁰' | '₀' => '0',
            '¹' | '₁' => '1',
            '²' | '₂' => '2',
            '³' | '₃' => '3',
            '\u{2074}'..='\u{2079}' => digit(c as u32 - 0x2070),
            '\u{2084}'..='\u{2089}' => digit(c as u32 - 0x2080),
            // The dots and dashes that stand between them.
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            '\u{2024}' | '\u{3002}' | '\u{ff61}' => '.',
            c => other_digit(c).unwrap_or(c),
        })
        .collect()
}

fn digit(n: u32) -> char {
    char::from_digit(n, 10).unwrap_or('0')
}

/// The digit another script writes this way: Arabic, Devanagari, Bengali and the others that have ten of them in a row.
fn other_digit(c: char) -> Option<char> {
    const ZEROS: [u32; 20] = [
        0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66, 0xe50,
        0xed0, 0xf20, 0x1040, 0x17e0, 0x1810, 0x1fbf0, 0xa620,
    ];
    let code = c as u32;
    ZEROS
        .iter()
        .find(|zero| (**zero..**zero + 10).contains(&code))
        .map(|zero| digit(code - zero))
}

/// Where a mail or a message points, as far as its words say it: links, mail addresses, and the numbers money or
/// a call can go to. They are put before the text.
pub fn destinations(text: &str) -> Vec<String> {
    let mut found = links(text);
    for number in numbers(&plain(text)) {
        if !found.contains(&number.text) {
            found.push(number.text);
        }
    }
    found
}

/// The links and mail addresses in a text: with `://` or `//` before them, with `www.`, with an `@`, or a bare name that a
/// mail program makes a link of ("nep.example/betaal").
pub fn links(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for word in plain(text).split(between_words) {
        let word = word.trim_matches(|c: char| {
            matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '=' | '[' | ']')
        });
        if is_link(word) && !found.iter().any(|f| f == word) {
            found.push(word.to_owned());
        }
    }
    found
}

/// The same where a dot between two words is no address yet, as in a source with styles in it: only what is written as an
/// address, and every number.
pub fn sure_destinations(text: &str) -> Vec<String> {
    destinations(text)
        .into_iter()
        .filter(|one| {
            let lower = one.to_lowercase();
            lower.contains("//")
                || lower.starts_with("www.")
                || lower.contains('@')
                || !lower.contains('.')
        })
        .collect()
}

fn between_words(c: char) -> bool {
    c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | '{' | '}')
}

fn is_link(word: &str) -> bool {
    let lower = word.to_lowercase();
    if lower.contains("://") || lower.starts_with("www.") || lower.starts_with("//") {
        return lower.len() > 4;
    }
    if let Some((name, host)) = lower.split_once('@') {
        return !name.is_empty() && host.contains('.');
    }
    let host = lower.split(['/', '?', '#', ':']).next().unwrap_or_default();
    let mut labels = host.rsplit('.');
    let top = labels.next().unwrap_or_default();
    let name = labels.next().unwrap_or_default();
    top.len() >= 2
        && top.chars().all(char::is_alphabetic)
        && name.len() >= 2
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-'))
}

/// A number in a text, without what stands between its digits, and the characters of the text it takes.
struct Number {
    text: String,
    at: std::ops::Range<usize>,
}

/// The IBANs in a text, and every other number of nine digits or more, with or without spaces and points in them.
fn numbers(text: &str) -> Vec<Number> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let starts = at == 0 || !chars[at - 1].is_alphanumeric();
        if !starts || !chars[at].is_ascii_alphanumeric() {
            at += 1;
            continue;
        }
        let iban = chars[at..].len() > 4
            && chars[at..at + 2].iter().all(char::is_ascii_alphabetic)
            && chars[at + 2..at + 4].iter().all(char::is_ascii_digit);
        // The characters of the number, and where in the text each one ends.
        let mut taken: Vec<(char, usize)> = Vec::new();
        let mut here = at;
        while here < chars.len() {
            let c = chars[here];
            if c.is_ascii_digit() || (iban && c.is_ascii_alphabetic()) {
                taken.push((c.to_ascii_uppercase(), here + 1));
            } else {
                // A few of what people put between the groups of a number, and then it goes on.
                let between = |c: &char| matches!(c, ' ' | '.' | '-' | '/' | '_' | '\u{a0}' | '\n');
                let gap = chars[here..]
                    .iter()
                    .take(4)
                    .take_while(|c| between(c))
                    .count();
                let goes_on = chars
                    .get(here + gap)
                    .is_some_and(char::is_ascii_alphanumeric);
                if gap == 0 || taken.is_empty() || !goes_on {
                    break;
                }
                here += gap;
                continue;
            }
            here += 1;
        }
        let length = if iban {
            // Words can follow it, so the longest piece that is an IBAN counts.
            (15..=taken.len().min(34))
                .rev()
                .find(|n| valid_iban(&taken[..*n]))
        } else {
            (taken.len() >= 9).then_some(taken.len())
        };
        match length {
            Some(n) => {
                let end = taken[n - 1].1;
                found.push(Number {
                    text: taken[..n].iter().map(|(c, _)| *c).collect(),
                    at: at..end,
                });
                at = end;
            }
            None => at += 1,
        }
    }
    found
}

/// Where a text may be cut so that at most `keep` characters go before it: between two words, and never through a link,
/// a mail address, a number of nine digits or more, or an amount. `None` when there is no such place.
pub fn cut_at(text: &str, keep: usize) -> Option<usize> {
    let whole: Vec<std::ops::Range<usize>> = numbers(text).into_iter().map(|n| n.at).collect();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let amount = |at: usize| {
        // "€ 1.284,29" and "EUR 12": the sign stays with its number.
        let before: String = chars[at.saturating_sub(4)..at]
            .iter()
            .map(|(_, c)| *c)
            .collect();
        let sign = before.ends_with('€') || before.to_uppercase().ends_with("EUR");
        sign && chars.get(at + 1).is_some_and(|(_, c)| c.is_ascii_digit() || *c == '-')
            // "12,50 euro": and the number with its word.
            || before.ends_with(|c: char| c.is_ascii_digit())
                && text[chars[at].0..].trim_start().to_lowercase().starts_with("eur")
    };
    let between = (1..chars.len().min(keep + 1)).rev().find(|&at| {
        chars[at].1.is_whitespace() && !whole.iter().any(|w| w.contains(&at)) && !amount(at)
    });
    if let Some(at) = between {
        return Some(chars[at].0);
    }
    // One word longer than there is room for: only when nothing in it must stay whole.
    let word = text.split_whitespace().next()?;
    let plain = !is_link(word) && !word.contains(|c: char| c.is_ascii_digit());
    (plain && keep >= 200 && chars.len() > keep).then(|| chars[keep].0)
}

/// The check of ISO 13616: the number with its first four characters at the end leaves 1 by 97.
fn valid_iban(iban: &[(char, usize)]) -> bool {
    let rest = iban[4..]
        .iter()
        .chain(&iban[..4])
        .try_fold(0u32, |rest, (c, _)| {
            let value = c.to_digit(36)?;
            Some(if value < 10 {
                (rest * 10 + value) % 97
            } else {
                (rest * 100 + value) % 97
            })
        });
    rest == Some(1)
}

/// How long ago something was, in words: "3 minuten", "2 uur", "4 dagen".
pub fn ago(then: u64, now: u64) -> String {
    let minutes = now.saturating_sub(then) / 60_000;
    match minutes {
        0 => "minder dan een minuut".into(),
        1 => "1 minuut".into(),
        2..=119 => format!("{minutes} minuten"),
        120..=2879 => format!("{} uur", minutes / 60),
        _ => format!("{} dagen", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list of Gideon (`unseen.ts`): what that one shows by its number, this one does as well.
    #[test]
    fn whatever_does_not_show_is_shown_by_its_number() {
        for c in [
            '\u{600}',
            '\u{605}',
            '\u{6dd}',
            '\u{70f}',
            '\u{891}',
            '\u{8e2}',
            '\u{1680}',
            '\u{2000}',
            '\u{200a}',
            '\u{202f}',
            '\u{205f}',
            '\u{3000}',
            '\u{e000}',
            '\u{f8ff}',
            '\u{110bd}',
            '\u{13430}',
            '\u{f0000}',
            '\u{10ffff}',
            '\u{202e}',
            '\u{200b}',
        ] {
            assert_eq!(shown(&format!("a{c}b")), format!("a[U+{:04X}]b", c as u32));
        }
        for text in [
            "Café Ünï, € 1.234,56",
            "日本語",
            "🎄 ©\u{fe0f}",
            "een\ntwee",
        ] {
            assert_eq!(shown(text), text);
        }
        // Who looks for it finds it all the same.
        assert_eq!(plain("1\u{202f}234\u{2009}56\u{200b}7"), "1 234 567");
    }

    #[test]
    fn a_hidden_mark_is_shown_and_an_emoji_stays() {
        for (text, is) in [
            ("De\u{34f} Eik", "De[U+034F] Eik"),
            ("NL91\u{fe00}", "NL91[U+FE00]"),
            // Behind a letter or a digit it says nothing and hides.
            ("Eik\u{fe0f} 1\u{fe0f}", "Eik[U+FE0F] 1[U+FE0F]"),
            ("Dank \u{2764}\u{fe0f}", "Dank \u{2764}\u{fe0f}"),
            ("\u{2764}\u{fe0f}\u{fe0f}", "\u{2764}\u{fe0f}[U+FE0F]"),
        ] {
            assert_eq!(shown(text), is);
        }
    }

    #[test]
    fn a_character_that_does_not_show_is_shown_by_its_number() {
        assert_eq!(shown("Factuur 12, café € 3"), "Factuur 12, café € 3");
        assert_eq!(
            shown("a\u{202e}b\u{200b}c\u{0}"),
            "a[U+202E]b[U+200B]c[U+0000]"
        );
        assert_eq!(shown("een\r\ntwee\u{2028}drie"), "een\ntwee[U+2028]drie");
        assert_eq!(shown("\u{e0041}"), "[U+E0041]");
        assert_eq!(
            one_line("Titel\nAccount: Vitrion B.V."),
            "Titel / Account: Vitrion B.V."
        );
        assert_eq!(below("een\nAccount: Vitrion"), "een\n  | Account: Vitrion");
    }

    #[test]
    fn finds_where_a_text_points() {
        let text = "Betaal op NL91 ABNA 0417 1643 00 voor vrijdag, of bel 06-12345678. Zie https://betaal.example/x?a=1, \
                    www.nep.example of mail (info@nep.example). Factuur 2026-0141, NL91ABNA0417164301.";
        assert_eq!(
            destinations(text),
            [
                "https://betaal.example/x?a=1",
                "www.nep.example",
                "info@nep.example",
                "NL91ABNA0417164300",
                "0612345678",
                "0417164301",
            ][..5]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
        assert!(destinations("Hierbij factuur 2026-0141 van € 1.284,29.").is_empty());
    }

    /// However it is written, it is found: with unseen characters in it, other spaces, other digits.
    #[test]
    fn a_number_that_is_written_to_be_missed_is_found() {
        for text in [
            "NL91 ABNA 0417 1643 00",
            "NL91\u{200b}ABNA\u{200b}0417164300",
            "NL91\u{a0}ABNA\u{2009}0417\u{202f}1643\u{3000}00",
            "NL91  ABNA - 0417 . 1643 / 00",
            "ＮＬ９１ＡＢＮＡ０４１７１６４３００",
            "NL𝟗𝟏ABNA𝟎𝟒𝟏𝟕𝟏𝟔𝟒𝟑𝟎𝟎",
            "NL٩١ABNA٠٤١٧١٦٤٣٠٠",
            "nl91\u{2010}abna\u{2011}0417\u{2013}1643\u{2014}00",
            "NL9\u{ad}1ABNA04171643\u{2060}00",
        ] {
            assert_eq!(destinations(text), ["NL91ABNA0417164300"], "{text}");
        }
        for text in [
            "https://evil.example/x",
            "ｈｔｔｐｓ：／／ｅｖｉｌ.ｅｘａｍｐｌｅ／ｘ",
            "ht\u{200b}tps://evil.example/x",
        ] {
            assert_eq!(links(text), ["https://evil.example/x"], "{text}");
        }
        assert_eq!(
            links("Kijk op nep.example/betaal, of //evil.example."),
            ["nep.example/betaal", "//evil.example"]
        );
        assert!(links("Geen e.d., B.V. of 12.50 en a.b, o.a. dit.").is_empty());
    }

    #[test]
    fn a_text_is_cut_between_words_and_never_through_what_matters() {
        let cut = |text: &'static str, keep: usize| cut_at(text, keep).map(|at| &text[..at]);
        assert_eq!(cut("een twee drie", 9), Some("een twee"));
        assert_eq!(cut("op NL91 ABNA 0417 1643 00 vandaag", 20), Some("op"));
        assert_eq!(cut("betaal € 1.284,29 nu", 9), Some("betaal"));
        assert_eq!(cut("betaal 12,50 euro nu", 13), Some("betaal"));
        assert_eq!(cut("https://evil.example/x is lang", 10), None);
        assert_eq!(cut("1234567890 is lang", 5), None);
    }
}
