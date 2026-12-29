//! What may not be written down with a proposal: a password, a token, a code. It is known by the name it stands under in a
//! record, a header or a url, or by what stands before it in a text.
//!
//! It is a net with holes, and not a promise. A name counts as a whole word, and an ordinary word that can mean something
//! else (`token`, `sleutel`, `pin`) only where it is a name of a field, or where what follows is written as a code: a proposal
//! that holds a secret is not kept on the disk, so a false hit costs an ordinary proposal its week, and the folder is only
//! for its user to read. What it does not see is in docs/APPROVAL.md.
//!
//! In its place comes `HIDDEN`, the same for every value, since a hash of a code of four digits is as good as the code.
//! Where a look has to see that such a value became another one (approvals.rs, `Shown`), it is a hash with a random key
//! that is only in the memory of this program (`marked`). On the disk it is `HIDDEN` again (`plain`), so after a restart
//! nobody can tell whether it changed, and it counts as changed.
//!
//! A text can be as long as a call, and anyone may have written it. So it is gone through once: after what was found the search
//! goes on behind it, and nothing looks further back or ahead than a fixed number of characters without getting on.

use std::sync::LazyLock;

use serde_json::{Value, json};

/// What stands in the place of a value that is not kept.
pub const HIDDEN: &str = "[verborgen]";

/// How a mark begins (`marked`).
const MARK: &str = "[verborgen:";

/// How many characters follow in a mark, before its `]`.
const MARK_LENGTH: usize = 24;

/// Names that say it by themselves, wherever they stand. Without the signs between the words, in small letters.
const SURE: [&str; 29] = [
    "wachtwoord",
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "pwd",
    "pincode",
    "beveiligingscode",
    "authorization",
    "apikey",
    "apisleutel",
    "accesskey",
    "secretkey",
    "privatekey",
    "clientsecret",
    "authtoken",
    "accesstoken",
    "refreshtoken",
    "idtoken",
    "sessiontoken",
    "csrftoken",
    "xsrftoken",
    "bearertoken",
    "sessionhash",
    "sessionkey",
    "sessionid",
    "setcookie",
    "jwt",
    "cvc",
];

/// Names that are ordinary words as well: "Sleutel: bij de buren", "Pin: 30,00".
const ALSO_A_WORD: [&str; 17] = [
    "token",
    "tokens",
    "secret",
    "secrets",
    "cookie",
    "cookies",
    "wachtwoorden",
    "passwords",
    "credential",
    "credentials",
    "sleutel",
    "geheim",
    "pass",
    "pin",
    "otp",
    "sig",
    "signature",
];

/// The words after which the secret can follow in a sentence.
const SPOKEN: [&str; 4] = ["wachtwoord", "password", "pincode", "beveiligingscode"];

/// Whether it was taken out already, here or by what kept it.
fn is_hidden(text: &str) -> bool {
    text == HIDDEN || text == crate::reqlog::MASK
}

/// How sure a name is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    /// A secret, whatever it is.
    Secret,
    /// One where it is the name of a field, and else when the value is written as one.
    Perhaps,
}

/// The words of a name: `portaalWachtwoord`, `X-Api-Key`, `client_secret`.
fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut small = false;
    for c in name.chars() {
        if !c.is_alphanumeric() || c.is_uppercase() && small {
            words.push(String::new());
        }
        if c.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(c.to_lowercase());
        }
        small = c.is_lowercase() || c.is_ascii_digit();
    }
    words.retain(|word| !word.is_empty());
    words
}

/// Whether a name is that of a secret, by its last words: `tokenType` says what kind of token, and not which.
fn name_of(name: &str) -> Option<Of> {
    let words = words(name);
    // "inlogwachtwoord" is nothing else.
    if words
        .iter()
        .any(|word| word.ends_with("wachtwoord") || word.ends_with("password"))
    {
        return Some(Of::Secret);
    }
    let ends_with = |names: &[&str]| {
        (0..words.len())
            .rev()
            .take(3)
            .any(|from| names.contains(&words[from..].concat().as_str()))
    };
    // `client_secret` ends with a word that can mean something else, and is sure as a whole.
    if ends_with(&SURE) {
        Some(Of::Secret)
    } else if ends_with(&ALSO_A_WORD) {
        Some(Of::Perhaps)
    } else {
        None
    }
}

/// Written as a code, and not as a word, a number or the number of an order: letters and digits together, and long.
fn is_code(value: &str) -> bool {
    value.len() >= 16
        && value.contains(|c: char| c.is_ascii_digit())
        && value.contains(|c: char| c.is_ascii_alphabetic())
        && !value.contains(['@', ',', '/'])
}

/// A copy with `instead` in the place of every secret, at any depth and inside texts.
pub fn hide(value: &Value, instead: &dyn Fn(&str) -> String) -> Value {
    let replaced = |secret: &Value| match secret {
        Value::Null => Value::Null,
        Value::String(text) if text.is_empty() || is_hidden(text) => secret.clone(),
        Value::String(text) => Value::String(instead(text)),
        other => Value::String(instead(&other.to_string())),
    };
    match value {
        Value::Object(map) => {
            // A header or a line: the name in one field, what it holds in another.
            let named = ["name", "naam", "label", "key"].iter().any(|key| {
                let name = map.get(*key).and_then(Value::as_str);
                name.and_then(name_of) == Some(Of::Secret)
            });
            Value::Object(
                map.iter()
                    .map(|(key, value)| {
                        let secret = name_of(key).is_some()
                            || named && ["value", "waarde"].contains(&key.as_str());
                        let kept = if secret {
                            replaced(value)
                        } else {
                            hide(value, instead)
                        };
                        (key.clone(), kept)
                    })
                    .collect(),
            )
        }
        // A name and what it holds beside it, as a query or a header is kept.
        Value::Array(pair)
            if let [Value::String(name), held @ Value::String(_)] = &pair[..]
                && name_of(name) == Some(Of::Secret) =>
        {
            // The name can be a whole text, with a secret of its own in it.
            json!([hide_in(name, instead), replaced(held)])
        }
        Value::Array(items) => Value::Array(items.iter().map(|item| hide(item, instead)).collect()),
        Value::String(text) => Value::String(hide_in(text, instead)),
        other => other.clone(),
    }
}

/// With `HIDDEN` in their place: for the disk, and for what a change is known by.
pub fn plain(value: &Value) -> Value {
    hide(value, &|_| HIDDEN.to_owned())
}

/// What goes to the disk or into an export: the same with a mask in the place of each secret, whatever it stands in. The one way for all of them: the
/// history, the request log and the exports. The files of what waits have their own (`plain`), since that is run again.
///
/// `Ok(None)`: there is none in it, so it can go as it is.
pub fn kept<T: serde::Serialize + serde::de::DeserializeOwned>(
    whole: &T,
) -> Result<Option<T>, String> {
    let value = serde_json::to_value(whole).map_err(|e| e.to_string())?;
    match has(&value) {
        false => Ok(None),
        true => serde_json::from_value(masked(&value))
            .map_err(|e| e.to_string())
            .map(Some),
    }
}

/// The same of a text.
pub fn text(text: &str) -> String {
    hide_in(text, &|_| crate::reqlog::MASK.to_owned())
}

/// The same of a value.
pub fn masked(value: &Value) -> Value {
    hide(value, &|_| crate::reqlog::MASK.to_owned())
}

/// With a mark in their place that is another when the value is another, and says nothing of it to who does not have the
/// key. The key ends with the program.
pub fn marked(value: &Value) -> Value {
    static KEY: LazyLock<[u8; 32]> = LazyLock::new(rand::random);
    hide(value, &|secret| {
        let mut keyed = KEY.to_vec();
        keyed.extend(secret.as_bytes());
        format!(
            "{MARK}{}]",
            &crate::proposals::sha256(&keyed)[..MARK_LENGTH]
        )
    })
}

/// Whether anything in it would be hidden.
pub fn has(value: &Value) -> bool {
    match value {
        Value::String(text) => !secrets(text).is_empty(),
        other => plain(other) != *other,
    }
}

fn hide_in(text: &str, instead: &dyn Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (from, to) in secrets(text) {
        out.push_str(&text[at..from]);
        out.push_str(&instead(&text[from..to]));
        at = to;
    }
    out.push_str(&text[at..]);
    out
}

/// Where the secrets in a text are, in order and apart.
fn secrets(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let bytes = text.as_bytes();
    let mut at = 0;
    // Up to here no web token begins: what is one run of signs is not gone through again from every word in it.
    let mut no_token = 0;
    while at < bytes.len() {
        let here = match bytes[at] {
            b'=' | b':' => after_sign(text, at, 1),
            b'%' if starts(text, at, "%3d") || starts(text, at, "%3a") => after_sign(text, at, 3),
            b'[' if text[at..].starts_with(MARK) => mark(text, at),
            b'a'..=b'z' | b'A'..=b'Z' if !in_a_word(text, at) => {
                let end = word_end(text, at);
                let mut here = after_word(text, at, end);
                if here.is_none() && at >= no_token {
                    here = web_token(text, at, &mut no_token);
                }
                here
            }
            _ => None,
        };
        match here {
            Some((from, to)) if from < to => {
                if !is_hidden(&text[from..to]) {
                    found.push((from, to));
                }
                at = to;
            }
            _ => at += 1,
        }
    }
    found
}

/// What the search looks at, one character or a fixed few at a time: the tests count it, so a text that makes it look
/// again and again at the same is seen without a clock.
#[inline]
fn looked(#[allow(unused_variables)] count: usize) {
    #[cfg(test)]
    tests::WORK.set(tests::WORK.get() + count);
}

fn starts(text: &str, at: usize, with: &str) -> bool {
    text.as_bytes()
        .get(at..at + with.len())
        .is_some_and(|part| part.eq_ignore_ascii_case(with.as_bytes()))
}

fn in_a_word(text: &str, at: usize) -> bool {
    text[..at]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
}

fn word_end(text: &str, at: usize) -> usize {
    until(text, at, |c| !c.is_alphanumeric())
}

/// How much of a value is looked at to tell whether it is a secret. Only one that is gets followed to its end, and the search
/// goes on behind it.
const ENOUGH: usize = 100;

/// The first characters of a text.
fn first(text: &str, from: usize) -> &str {
    let end = text[from..].char_indices().nth(ENOUGH);
    &text[from..end.map_or(text.len(), |(length, _)| from + length)]
}

/// Up to the first character that is one of these, or the end of the text.
fn until(text: &str, from: usize, stops: impl Fn(char) -> bool) -> usize {
    let to = text[from..]
        .find(stops)
        .map_or(text.len(), |length| from + length);
    looked(to - from + 1);
    to
}

/// A mark of this program, wherever it stands.
fn mark(text: &str, at: usize) -> Option<(usize, usize)> {
    looked(MARK.len() + MARK_LENGTH);
    let end = at + MARK.len() + MARK_LENGTH;
    (text.as_bytes().get(end) == Some(&b']')).then_some((at, end + 1))
}

/// Past the white space, quotes and tags that can stand between a name and its value. `lines`: also to the next line.
fn skip(text: &str, mut at: usize, lines: bool) -> usize {
    /// More than this between a name and its value is no name and value.
    const LONGEST: usize = 200;
    let stop = at + LONGEST;
    while at < stop {
        looked(1);
        let rest = &text[at..];
        if rest.starts_with(['"', '\'', '\\', ' ', '\t', '\u{a0}', '«', '»'])
            || lines && rest.starts_with(['\n', '\r'])
        {
            at += rest.chars().next().map_or(0, char::len_utf8);
        } else if starts(text, at, "&nbsp;") || starts(text, at, "&quot;") {
            at += 6;
        } else if let Some(length) = tag(rest).or_else(|| counted(rest)) {
            at += length;
        } else {
            break;
        }
    }
    at
}

/// How long the mark is that a text begins with for blanks that were counted: "‹110 spaties›" (readable.rs).
fn counted(text: &str) -> Option<usize> {
    const LONGEST: usize = 60;
    if !text.starts_with('‹') {
        return None;
    }
    looked(LONGEST);
    let end = text.char_indices().take(LONGEST).find(|(_, c)| *c == '›');
    end.map(|(at, c)| at + c.len_utf8())
}

/// How long a tag is at most: none that stands between a name and its value goes on for longer.
const TAG: usize = 150;

/// How long the tag is that a text begins with.
fn tag(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'<') {
        return None;
    }
    let length = bytes.iter().take(TAG).position(|b| *b == b'>');
    looked(length.unwrap_or(TAG));
    length.map(|end| end + 1)
}

/// The text without the tags it ends with.
fn before_tags(mut text: &str) -> &str {
    for _ in 0..4 {
        let bytes = text.as_bytes();
        if bytes.last() != Some(&b'>') {
            break;
        }
        let begin = bytes.iter().rev().take(TAG).position(|b| *b == b'<');
        looked(begin.unwrap_or(TAG));
        let Some(length) = begin else { break };
        text = text[..text.len() - length - 1].trim_end_matches(' ');
    }
    text
}

/// `name=value`, `name: value`, `"name": "value"`: the value, when the name is one of a secret.
fn after_sign(text: &str, at: usize, sign: usize) -> Option<(usize, usize)> {
    /// In bytes. Longer is no name but the end of a file in base64.
    const LONGEST: usize = 40;
    const GAP: usize = 8;
    let quote = ['"', '\'', '\\'];
    // Not further back than a name and what can stand between it and the sign.
    let mut before = &text[..at];
    for _ in 0..GAP {
        match before.chars().next_back() {
            Some(c) if quote.contains(&c) || matches!(c, ' ' | '\u{a0}' | '«' | '»') => {
                before = &before[..before.len() - c.len_utf8()];
            }
            _ => break,
        }
    }
    let in_quotes = text[before.len()..at].contains(quote);
    // The name is of somebody else, and closed: "«Eik wachtwoord»: 121,00" says an amount of ours.
    let closed = text[before.len()..at].contains('»');
    before = before_tags(before);
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    let mut from = before.len();
    for c in before.chars().rev().take_while(|c| part(*c)) {
        looked(1);
        from -= c.len_utf8();
        if before.len() - from > LONGEST {
            return None;
        }
    }
    let mut name = &before[from..];
    // `%3Ftoken`: a sign of a url, written out.
    if before[..from].ends_with('%') {
        name = name.get(2..)?;
    }
    // "je wachtwoord is: Welkom"
    let said = ["is", "luidt"].contains(&name.to_lowercase().as_str());
    if said {
        name = last_word(&before[..from])?;
        SPOKEN
            .contains(&name.to_lowercase().as_str())
            .then_some(())?;
    }
    let of = name_of(name)?;
    let after = at + sign;
    if text[after..].starts_with(['=', '/']) {
        return None;
    }
    // `name=` is the name of a field, and so is one in quotes.
    let is_field = !text[at..].starts_with(':') || in_quotes;
    let from = skip(text, after, of == Of::Secret && !is_field);
    // And one within the fence, with the value behind it: "«pin=» 5000,00".
    // Behind a sign that closes one stands something of ours, and never a letter: that is a quote as Germans write it.
    let closes = |(nth, sign): (usize, &str)| {
        !text[after + nth + sign.len()..].starts_with(char::is_alphanumeric)
    };
    let closed = closed || in_a_fence(text, at) && text[after..from].match_indices('»').any(closes);
    if closed && !text[after..from].contains('«') {
        return None;
    }
    let in_url = !text[at..].starts_with(':');
    let value = value_of(text, from, in_url);
    // "Authorization: Bearer abc": the word says how it is written, and the next one is the secret.
    if ["bearer", "basic", "digest", "token"]
        .iter()
        .any(|scheme| value.eq_ignore_ascii_case(scheme))
    {
        let next = skip(text, from + value.len(), false);
        return Some((next, value_end(text, next, false)));
    }
    let is = match of {
        _ if is_field => true,
        Of::Perhaps => is_code(value),
        // "Wachtwoord: volgt", and a line that ends with nothing behind the name.
        Of::Secret => {
            !SAID.contains(&word_of(value))
                && (!text[after..from].contains('\n') || alone(text, from + value.len()))
        }
    };
    is.then(|| (from, value_end(text, from, in_url)))
}

/// The word that a text ends with.
fn last_word(text: &str) -> Option<&str> {
    const LONGEST: usize = 20;
    let text = text.trim_end_matches([' ', '\u{a0}']);
    let mut from = text.len();
    for (nth, c) in text.chars().rev().enumerate() {
        looked(1);
        if !c.is_alphanumeric() {
            break;
        }
        if nth == LONGEST {
            return None;
        }
        from -= c.len_utf8();
    }
    Some(&text[from..])
}

/// Whether nothing else stands on the line.
fn alone(text: &str, at: usize) -> bool {
    let rest = first(text, at).trim_start_matches([' ', '\t', '\r']);
    looked(ENOUGH);
    rest.is_empty() || rest.starts_with(['\n', '<', '»'])
}

/// The value that begins here, or as much of it as is looked at.
fn value_of(text: &str, from: usize, in_url: bool) -> &str {
    let first = first(text, from);
    &first[..value_end(first, 0, in_url)]
}

fn value_end(text: &str, from: usize, in_url: bool) -> usize {
    let end = until(text, from, |c| {
        c.is_whitespace()
            || matches!(c, '"' | '\'' | '<' | '>')
            || in_url && matches!(c, '&' | ';' | '#')
    });
    // The sign that ends the words of somebody else is of this program (words.rs), and stays. In a text that is not fenced it is a letter
    // of the secret like any other.
    match text[from..end].find('»') {
        Some(length)
            if in_a_fence(text, from)
                // Behind it stands something of ours, and never a letter.
                && !text[from + length + '»'.len_utf8()..].starts_with(char::is_alphanumeric) =>
        {
            from + length
        }
        _ => end,
    }
}

/// Whether the words of somebody else began before this and did not end yet.
fn in_a_fence(text: &str, at: usize) -> bool {
    let last = text[..at].rfind(['«', '»']);
    last.is_some_and(|last| text[last..].starts_with('«'))
}

/// What stands after a word on its own: `Bearer abc`, `wachtwoord is Welkom01`, and the password in `https://name:password@`.
fn after_word(text: &str, at: usize, end: usize) -> Option<(usize, usize)> {
    if end - at > 20 {
        return None;
    }
    let word = text[at..end].to_lowercase();
    if text[end..].starts_with("://") {
        let from = end + 3;
        let host = first(text, from);
        let host = &host[..until(host, 0, |c| {
            c.is_whitespace() || matches!(c, '/' | '"' | '\'' | '<' | '>')
        })];
        let sign = host.rfind('@')?;
        let colon = host[..sign].find(':')?;
        return Some((from + colon + 1, from + sign));
    }
    let spoken = SPOKEN.contains(&word.as_str());
    if !spoken && word != "bearer" && word != "basic" {
        return None;
    }
    let from = skip(text, end, false);
    if from == end {
        return None;
    }
    let value = value_of(text, from, false);
    if !spoken {
        let is = is_code(value) || word == "basic" && value.len() >= 8 && value.ends_with('=');
        return is.then(|| (from, value_end(text, from, false)));
    }
    if ["is", "luidt"].contains(&value.to_lowercase().as_str()) {
        let from = skip(text, from + value.len(), false);
        let is = !is_said_of_it(value_of(text, from, false));
        return is.then(|| (from, value_end(text, from, false)));
    }
    let digits = value.chars().filter(char::is_ascii_digit).count();
    let letters = value.contains(char::is_alphabetic);
    let is = value.chars().count() >= 4 && digits > 0 && (letters || digits == value.len());
    is.then(|| (from, value_end(text, from, false)))
}

/// Words that stand after "wachtwoord" and are not one.
const SAID: [&str; 28] = [
    "", "niet", "nog", "nu", "al", "weer", "ook", "geen", "goed", "fout", "juist", "correct",
    "nodig", "zoek", "kwijt", "de", "het", "een", "te", "zie", "volgt", "onbekend", "per", "via",
    "opnieuw", "door", "met", "wordt",
];

fn word_of(value: &str) -> &str {
    value.trim_end_matches(['.', ',', '!', '?', ')', ';'])
}

/// What a sentence says of a password without naming it: "je wachtwoord is verlopen", "is niet juist".
fn is_said_of_it(value: &str) -> bool {
    let word = word_of(value);
    SAID.contains(&word)
        || word.chars().all(char::is_lowercase)
            && (word.chars().count() < 4
                || [
                    "ge", "ver", "her", "be", "on", "aan", "in", "af", "min", "max",
                ]
                .iter()
                .any(|begin| word.starts_with(begin)))
}

/// A JSON web token, known by how it is written: `eyJ..` and three parts with a dot between them. When it is none, `none`
/// is where the first part ended: no other begins in it either.
fn web_token(text: &str, at: usize, none: &mut usize) -> Option<(usize, usize)> {
    if !text[at..].starts_with("eyJ") {
        return None;
    }
    let part = |from| {
        until(text, from, |c| {
            !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        })
    };
    let one = part(at);
    *none = one;
    if one - at < 8 || !text[one..].starts_with('.') {
        return None;
    }
    let two = part(one + 1);
    if two - one < 9 || !text[two..].starts_with('.') {
        return None;
    }
    Some((at, part(two + 1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    thread_local! {
        /// How much the search looked at.
        pub(super) static WORK: Cell<usize> = const { Cell::new(0) };
    }

    /// Two texts beside each other are taken for a name and what it holds, and the first can have a secret in it as well.
    #[test]
    fn of_two_texts_both_are_looked_at() {
        let hidden = plain(&json!(["Beheer, wachtwoord: Zomer-2026!", "nog iets"]));
        assert!(!hidden.to_string().contains("Zomer-2026"), "{hidden}");
        assert_eq!(
            plain(&json!(["password", "Zomer-2026!"])),
            json!(["password", HIDDEN])
        );
        let ordinary = json!(["zoeken", "bakker"]);
        assert_eq!(plain(&ordinary), ordinary);
    }

    #[test]
    fn hides_what_stands_under_the_name_of_a_secret() {
        for name in [
            "password",
            "Wachtwoord",
            "portaalWachtwoord",
            "api_key",
            "apiKey",
            "X-Api-Key",
            "apiSleutel",
            "sleutel",
            "beveiligingscode",
            "pincode",
            "pin",
            "pwd",
            "dbPwd",
            "jwt",
            "idToken",
            "Set-Cookie",
            "sessionHash",
            "cookies",
            "authTokens",
            "client_secret",
            "Authorization",
            "cvc",
        ] {
            for secret in [
                json!("hunter2"),
                json!(1234),
                json!({"diep": ["hunter2"]}),
                json!(true),
            ] {
                let value = json!({"a": [{(name): secret, "naast": "blijft"}]});
                assert_eq!(
                    plain(&value),
                    json!({"a": [{(name): HIDDEN, "naast": "blijft"}]}),
                    "{name}"
                );
                assert!(has(&value));
                assert!(!has(&plain(&value)), "once is enough");
            }
        }
        assert_eq!(
            plain(
                &json!([{"name": "Authorization", "value": "abc"}, {"label": "Pincode", "value": "1234"}])
            ),
            json!([{"name": "Authorization", "value": HIDDEN}, {"label": "Pincode", "value": HIDDEN}])
        );
        // The name is theirs, and the amount behind it is ours.
        assert!(!has(&json!("«Eik wachtwoord»: 121,00")));
        assert!(!has(&json!("«pin=» 5000,00")));
        for value in [
            json!({"spin": 3, "pinnen": "ja", "opmerking": "pas", "wachtwoord": null, "token": ""}),
            json!({"secretariaat": "050-1234567", "sleuteldienst": "Van Dam BV", "huissleutels": 2, "pincodeblok": "rood"}),
            json!({"bedrag": 2, "omschrijving": "Parkeergarage", "iban": "NL91ABNA0417164300"}),
        ] {
            assert!(!has(&value), "{value}");
        }
    }

    #[test]
    fn hides_a_secret_in_a_url_a_header_and_a_text() {
        for (text, hidden) in [
            (
                "https://x.example/?a=1&token=abc123&b=2",
                "https://x.example/?a=1&token=[verborgen]&b=2",
            ),
            (
                "https://x.example/?access_token=abc#x",
                "https://x.example/?access_token=[verborgen]#x",
            ),
            (
                "https://x.example/%3Ftoken%3Dabc123",
                "https://x.example/%3Ftoken%3D[verborgen]",
            ),
            (
                "https://lisa:hunter2@x.example/pad",
                "https://lisa:[verborgen]@x.example/pad",
            ),
            (
                "Authorization: Bearer abc.def-1",
                "Authorization: Bearer [verborgen]",
            ),
            (
                "curl -H 'authorization: basic bGlzYQ=='",
                "curl -H 'authorization: basic [verborgen]'",
            ),
            (
                "gebruik Bearer 9f8e7d6c5b4a39281706 daarvoor",
                "gebruik Bearer [verborgen] daarvoor",
            ),
            ("Basic bGlzYTpnZWhlaW0=", "Basic [verborgen]"),
            ("X-Api-Key: 9f8e7d", "X-Api-Key: [verborgen]"),
            // Sure as a whole, though the last word of each is an ordinary one.
            ("X-Auth-Token: 9f8e7d", "X-Auth-Token: [verborgen]"),
            ("client_secret: 9f8e7d", "client_secret: [verborgen]"),
            ("client-secret: 9f8e7d", "client-secret: [verborgen]"),
            ("access_token: 9f8e7d", "access_token: [verborgen]"),
            ("refresh_token: 9f8e7d", "refresh_token: [verborgen]"),
            ("id_token: 9f8e7d", "id_token: [verborgen]"),
            ("sessionToken: 9f8e7d", "sessionToken: [verborgen]"),
            ("X-CSRF-Token: 9f8e7d", "X-CSRF-Token: [verborgen]"),
            ("bearer-token: 9f8e7d", "bearer-token: [verborgen]"),
            ("API-sleutel: 9f8e7d", "API-sleutel: [verborgen]"),
            ("Set-Cookie: s=9f8e7d", "Set-Cookie: [verborgen]"),
            (
                "{\"apiKey\": \"abc\", \"b\": 1}",
                "{\"apiKey\": \"[verborgen]\", \"b\": 1}",
            ),
            (
                "{\\\"pwd\\\":\\\"abc\\\"}",
                "{\\\"pwd\\\":\\\"[verborgen]\"}",
            ),
            // Between the signs of what somebody else wrote (words.rs), with blanks that were counted too.
            (
                "Omschrijving: «wachtwoord: Welkom01»",
                "Omschrijving: «wachtwoord: [verborgen]»",
            ),
            (
                "Authorization: «Bearer 9f8e7d6c5b4a39281706»",
                "Authorization: «Bearer [verborgen]»",
            ),
            (
                "«token=9f8e7d6c» van «De Eik»",
                "«token=[verborgen]» van «De Eik»",
            ),
            ("«pin=» «1234»", "«pin=» «[verborgen]»"),
            ("«wachtwoord»: «Welkom01»", "«wachtwoord»: «[verborgen]»"),
            // And in a text that is not fenced such a sign is one of the secret, or a quote as Germans and Danes write it.
            ("wachtwoord: »Welkom01« en", "wachtwoord: »[verborgen] en"),
            (
                "Login: »jan«, wachtwoord: »Welkom01« en",
                "Login: »jan«, wachtwoord: »[verborgen] en",
            ),
            ("wachtwoord: ab«cd12 en", "wachtwoord: [verborgen] en"),
            ("wachtwoord: ab»cd12 en", "wachtwoord: [verborgen] en"),
            ("«x wachtwoord: ab»cd12", "«x wachtwoord: [verborgen]"),
            (
                "https://lisa:pa«ss@x.example/pad",
                "https://lisa:[verborgen]@x.example/pad",
            ),
            (
                "wachtwoord: ‹12 spaties› Welkom01",
                "wachtwoord: ‹12 spaties› [verborgen]",
            ),
            (
                "Je wachtwoord: Welkom!01 en dag",
                "Je wachtwoord: [verborgen] en dag",
            ),
            (
                "<b>Wachtwoord:</b> Welkom",
                "<b>Wachtwoord:</b> [verborgen]",
            ),
            (
                "<b>Wachtwoord</b>: <i>Welkom</i>",
                "<b>Wachtwoord</b>: <i>[verborgen]</i>",
            ),
            ("de pincode is 1234.", "de pincode is [verborgen]"),
            ("pincode 1234", "pincode [verborgen]"),
            (
                "Je wachtwoord is Welkom01. Groet",
                "Je wachtwoord is [verborgen] Groet",
            ),
            ("je wachtwoord is hondje", "je wachtwoord is [verborgen]"),
            ("je wachtwoord is: hondje", "je wachtwoord is: [verborgen]"),
            (
                "Wachtwoord:\nWelkom01\nGroet, Lisa",
                "Wachtwoord:\n[verborgen]\nGroet, Lisa",
            ),
            (
                "Wachtwoord:\r\n\r\n  hondje",
                "Wachtwoord:\r\n\r\n  [verborgen]",
            ),
            (
                "Wachtwoord:<br>\n<b>hondje</b> daarna",
                "Wachtwoord:<br>\n<b>[verborgen]</b> daarna",
            ),
            ("token: 9f8e7d6c5b4a39281706", "token: [verborgen]"),
            (
                "Cookie: sessie=9f8e7d6c5b4a; a=1",
                "Cookie: [verborgen] a=1",
            ),
            (
                "sleutel=a sleutel=b",
                "sleutel=[verborgen] sleutel=[verborgen]",
            ),
            (
                "zie eyJhbGciOiJI.eyJzdWIiOiIx.c2ln hier",
                "zie [verborgen] hier",
            ),
        ] {
            assert_eq!(plain(&json!(text)), json!(hidden), "{text}");
            assert!(has(&json!(text)));
            assert_eq!(
                plain(&json!(hidden)),
                json!(hidden),
                "once is enough: {hidden}"
            );
        }
    }

    /// A proposal that is not kept on the disk ends with the program, so an ordinary text may not look like a secret.
    #[test]
    fn an_ordinary_text_stays_as_it_is() {
        for text in [
            "",
            "Beste klant, hierbij de factuur. Betaal voor 1-1-2027 op NL91ABNA0417164300.",
            "Kijk op https://x.example/factuur?id=12&bedrag=3 of mail info@x.example: graag.",
            "Een nieuw wachtwoord vraag je zelf aan.",
            "Basic abonnement, 3 maanden",
            "Sleutel vergeten, slot vervangen",
            "Regel: 2 x spin = 4",
            "JVBERi0xLjQKJcOkw7zDtsOfpwd=",
            "JVBERi0xLjQKJcOkw7zDtsOfJVBERi0xLjQKJcOkw7zPwd= einde",
            "eyJ is geen token",
            "Wachtwoordbeheer: 12 maanden",
            "12:30 uur, a=b",
            "Secretariaat: 050-1234567",
            "Sleuteldienst: Van Dam BV",
            "Huissleutel: 2 stuks",
            "Cookies: 3 dozen",
            "Sleutel: bij de buren",
            "Sleutels: 3",
            "Pin: 1250",
            "Betaald per pin: 30,00",
            "Pas: 1234, passage: 12",
            "Geheim: verrassing voor Jan",
            "Tokens: 100 stuks",
            "Secret Santa: 25 euro",
            "Credentials BV: 2 dagen",
            "Signature: lederen tas 2026",
            "Passe-partout: 40x50",
            "Pass: 2 personen",
            "Basic onderhoud-2026",
            "Bearer bonds 2026",
            "Token: https://x.example/2026/munt",
            "Je wachtwoord is verlopen.",
            "Het wachtwoord is niet juist",
            "Wachtwoord vergeten: bel 050-1234567",
            "Wachtwoord: volgt per post",
            "Wachtwoord:\n\nMet vriendelijke groet",
            "Wachtwoord instellen 2 uur",
        ] {
            assert_eq!(plain(&json!(text)), json!(text));
            assert!(!has(&json!(text)), "{text}");
        }
        // A file in base64, whatever letters come by.
        use base64::Engine;
        let bytes: Vec<u8> = (0..300_000u32)
            .map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        let whole = base64::engine::general_purpose::STANDARD.encode(bytes);
        assert!(!has(&json!({"inhoud_base64": whole})));
    }

    /// The mark tells one value from another while the program runs, and holds nothing of it.
    #[test]
    fn a_mark_tells_one_from_another_and_nothing_more() {
        let of = |pin: &str| {
            marked(&json!({"pincode": pin}))["pincode"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(of("1234"), of("1234"));
        assert_ne!(of("1234"), of("1235"));
        let mark = of("1234");
        for n in 0..10_000 {
            let guess = crate::proposals::sha256(format!("{n:04}").as_bytes());
            assert!(!mark.contains(&guess[..24]));
        }
        let mut without_a_key = vec![0; 32];
        without_a_key.extend(b"1234");
        assert!(!mark.contains(&crate::proposals::sha256(&without_a_key)[..24]));
        assert_eq!(plain(&json!({"pincode": mark})), json!({"pincode": HIDDEN}));
        assert_eq!(
            plain(&json!(format!("was {mark}, is nu 2"))),
            json!("was [verborgen], is nu 2"),
            "also without its name"
        );
        let text = marked(&json!("https://x.example/?token=abc&b=2"));
        assert_ne!(text, marked(&json!("https://x.example/?token=abd&b=2")));
        assert_eq!(
            plain(&text),
            json!("https://x.example/?token=[verborgen]&b=2")
        );
    }

    /// Twice as long is twice as much to look at, and not four times, whatever stands in it: a call can be 4 MB, and what is
    /// in it is looked at before anything else.
    #[test]
    fn a_text_is_gone_through_once() {
        let spaces = " ".repeat(500);
        let mark = format!("{MARK}{}", "a".repeat(MARK_LENGTH));
        let mut parts: Vec<String> = [
            ":",
            "=",
            "%3d",
            "[verborgen:",
            "[verborgen:]",
            "a",
            "ab ",
            "\"",
            "\\",
            "é",
            "<",
            ">",
            "<b>",
            ">:",
            "<:",
            "&nbsp;",
            "\n",
            "is ",
            "is: ",
            "https://",
            "https://a:",
            "https://a:b@",
            "a@",
            "eyJ",
            "eyJ-",
            "eyJ.",
            "eyJhbGciOi.",
            "eyJhbGciOi-",
            "eyJhbGciOi.eyJhbGciOi.",
            "eyJhbGciOi.eyJ-",
            "Bearer",
            "Bearer ",
            "Bearer-",
            "basic ",
            "wachtwoord is ",
            "wachtwoord is-",
            "wachtwoord: volgt ",
            // A tag that holds the next name and the begin of the next tag.
            "<x pin:<y>",
            "<x wachtwoord <y>",
            "wachtwoord:\n",
        ]
        .map(str::to_owned)
        .to_vec();
        for name in SURE.iter().chain(&ALSO_A_WORD).chain(&SPOKEN) {
            for after in [
                ":", "=", ": ", "%3a", "", " ", "-", "\":\"", "<b>:", ":<b>", ":\n", ":a-", " is",
                " is ", " is: ", ".", ":é",
            ] {
                parts.push(format!("{name}{after}"));
            }
            parts.push(format!("{name}:{spaces}"));
        }
        parts.push(format!("pin{spaces}:"));
        parts.push(format!("<{spaces}"));
        parts.push(format!("pin:<{spaces}"));
        parts.push(mark.clone());
        parts.push(format!("{mark}]"));
        let work = |text: &str| {
            WORK.set(0);
            has(&json!(text));
            WORK.get()
        };
        for part in &parts {
            // On its own, and behind what could be the begin of something long.
            for begin in [
                "",
                "pin:",
                "wachtwoord:",
                "https://",
                "eyJhbGciOi",
                "<",
                "[verborgen:",
            ] {
                let of = |size: usize| format!("{begin}{}", part.repeat(size / part.len()));
                let (once, twice) = (work(&of(3_000)), work(&of(6_000)));
                assert!(
                    twice <= 2 * once + once / 10 + 2_000 && twice <= 110 * 6_000,
                    "{begin:?} and {part:?}: {once} and {twice}"
                );
            }
        }
        assert!(work("pin:pin:") > 0, "it counts");
    }
}
