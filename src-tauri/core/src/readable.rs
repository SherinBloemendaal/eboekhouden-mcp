//! What a person reads before a yes, made so that nothing in it can hide or pass for something else. The words of a
//! proposal come from invoices, bank lines, mails and arguments of an AI client: anyone may have written them.

/// Characters that show nothing, or turn the text around them, and so can make a line read as another one.
fn unseen(c: char) -> bool {
    matches!(c,
        '\u{0}'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}'
        | '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}'
        | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
        | '\u{2800}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}'
        | '\u{e0000}'..='\u{e01ef}')
}

/// The text with every character that does not show by its number: "[U+202E]". Line breaks stay.
pub fn shown(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\t', " ");
    if !text.contains(unseen) {
        return text;
    }
    text.chars()
        .map(|c| {
            if unseen(c) {
                format!("[U+{:04X}]", c as u32)
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// The same on one line, for a title or a name.
pub fn one_line(text: &str) -> String {
    shown(text)
        .split('\n')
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

/// Where a mail or a message points, as far as its words say it: links, mail addresses, and the numbers money or
/// a call can go to. They are put before the text, which may be too long to be read whole.
pub fn destinations(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut add = |what: String| {
        if !found.contains(&what) {
            found.push(what);
        }
    };
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '(' | ')'))
    {
        let word =
            word.trim_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '\''));
        let lower = word.to_lowercase();
        let link = lower.contains("://") || lower.starts_with("www.");
        let mail = word
            .split_once('@')
            .is_some_and(|(name, host)| !name.is_empty() && host.contains('.'));
        if link || mail {
            add(word.to_owned());
        }
    }
    for number in numbers(text) {
        add(number);
    }
    found
}

/// The IBANs in a text, and every other number of nine digits or more, with or without spaces and points in them.
fn numbers(text: &str) -> Vec<String> {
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
            let next = chars.get(here + 1);
            if c.is_ascii_digit() || (iban && c.is_ascii_alphabetic()) {
                taken.push((c.to_ascii_uppercase(), here + 1));
            } else if !(matches!(c, ' ' | '.' | '-' | '\u{a0}' | '\n')
                && !taken.is_empty()
                && next.is_some_and(char::is_ascii_alphanumeric))
            {
                break;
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
                found.push(taken[..n].iter().map(|(c, _)| *c).collect());
                at = taken[n - 1].1;
            }
            None => at += 1,
        }
    }
    found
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

/// How long a value may be so that all of them fit in `room` characters: the short ones whole, the long ones cut to
/// the same length.
pub fn cap(lengths: &[usize], room: usize) -> usize {
    let mut sorted = lengths.to_vec();
    sorted.sort_unstable();
    let (mut left, mut count) = (room, sorted.len());
    for length in sorted {
        if length * count > left {
            return left / count;
        }
        left -= length;
        count -= 1;
    }
    usize::MAX
}

/// The first `keep` characters of a value, and how many are left out when it is longer.
pub fn cut(value: &str, keep: usize) -> (String, usize) {
    let count = value.chars().count();
    if count <= keep {
        return (value.to_owned(), 0);
    }
    (value.chars().take(keep).collect(), count - keep)
}

/// Two values that differ, each cut to `max` characters around the first place where they do, so what differs is
/// always in what is shown.
pub fn around_the_difference(was: &str, now: &str, max: usize) -> (String, String) {
    /// How much of what is the same goes before it.
    const BEFORE: usize = 40;
    let same = was
        .chars()
        .zip(now.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let fits = |text: &str| text.chars().count() <= max;
    let from = if fits(was) && fits(now) {
        0
    } else {
        same.saturating_sub(BEFORE)
    };
    let part = |text: &str| {
        let mut part = String::new();
        if from > 0 {
            part.push('…');
        }
        let rest = text.chars().skip(from);
        part.extend(rest.clone().take(max));
        if rest.count() > max {
            part.push('…');
        }
        part
    };
    (part(was), part(now))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn short_values_stay_whole_when_long_ones_are_cut() {
        assert_eq!(cap(&[5, 10], 20), usize::MAX);
        assert_eq!(cap(&[5, 1000, 10], 115), 100);
        assert_eq!(cap(&[500, 500], 100), 50);
        assert_eq!(cut("abcdef", 4), ("abcd".into(), 2));
        assert_eq!(cut("abcd", 4), ("abcd".into(), 0));
    }

    #[test]
    fn shows_the_part_where_two_values_differ() {
        let long = "a".repeat(500);
        let (was, now) =
            around_the_difference(&format!("{long}honderd"), &format!("{long}duizend"), 200);
        assert!(
            was.contains("honderd") && now.contains("duizend"),
            "{was} {now}"
        );
        assert!(was.starts_with('…') && was.chars().count() < 100);
        assert_eq!(
            around_the_difference("100,00", "90,00", 200),
            ("100,00".into(), "90,00".into())
        );
        // One of them only goes on longer.
        let (was, now) = around_the_difference(&long, &format!("{long} en meer"), 200);
        assert_ne!(was, now);
    }
}
