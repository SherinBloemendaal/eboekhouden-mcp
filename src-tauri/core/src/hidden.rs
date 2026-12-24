//! What may not be written down with a proposal: a password, a token, a code. It is known by the name it stands under in a
//! record, a header or a url, or by what stands before it in a text. This finds what carries such a name; a secret in the
//! middle of a sentence without one is not to be told from any other word.
//!
//! In its place comes `HIDDEN`, the same for every value, since a hash of a code of four digits is as good as the code.
//! Where a look has to see that such a value became another one (approvals.rs, `Shown`), it is a hash with a random key
//! that is only in the memory of this program (`marked`). On the disk it is `HIDDEN` again (`plain`), so after a restart
//! nobody can tell whether it changed, and it counts as changed.

use std::sync::LazyLock;

use serde_json::Value;

/// What stands in the place of a value that is not kept.
pub const HIDDEN: &str = "[verborgen]";

/// How a mark begins (`marked`).
const MARK: &str = "[verborgen:";

/// Names that hold one of these are of a secret. Without the signs between the words, in small letters.
const PARTS: [&str; 22] = [
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "wachtwoord",
    "wachtzin",
    "token",
    "cookie",
    "secret",
    "geheim",
    "authorization",
    "credential",
    "sessionhash",
    "sessionkey",
    "sessionid",
    "sleutel",
    "apikey",
    "accesskey",
    "privatekey",
    "beveiligingscode",
    "pincode",
    "jwt",
];

/// Names that are too short to look for inside another one.
const WHOLE: [&str; 9] = [
    "pwd", "pw", "pass", "pin", "otp", "cvc", "cvv", "bearer", "sig",
];

/// The words of a sentence after which a code can stand without a `:` or a `=`.
const SPOKEN: [&str; 9] = [
    "wachtwoord",
    "password",
    "pincode",
    "pin",
    "beveiligingscode",
    "token",
    "sleutel",
    "apikey",
    "pwd",
];

fn is_secret(name: &str) -> bool {
    let name: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    WHOLE.contains(&name.as_str())
        || name.ends_with("pwd")
        || name.ends_with("signature")
        || PARTS.iter().any(|part| name.contains(part))
}

/// A copy with `instead` in the place of every secret, at any depth and inside texts.
pub fn hide(value: &Value, instead: &dyn Fn(&str) -> String) -> Value {
    let replaced = |secret: &Value| match secret {
        Value::Null => Value::Null,
        Value::String(text) if text.is_empty() || text == HIDDEN => secret.clone(),
        Value::String(text) => Value::String(instead(text)),
        other => Value::String(instead(&other.to_string())),
    };
    match value {
        Value::Object(map) => {
            // A header or a line: the name in one field, what it holds in another.
            let named = ["name", "naam", "label", "key"]
                .iter()
                .any(|key| map.get(*key).and_then(Value::as_str).is_some_and(is_secret));
            Value::Object(
                map.iter()
                    .map(|(key, value)| {
                        let secret =
                            is_secret(key) || named && ["value", "waarde"].contains(&key.as_str());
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
        Value::Array(items) => Value::Array(items.iter().map(|item| hide(item, instead)).collect()),
        Value::String(text) => Value::String(hide_in(text, instead)),
        other => other.clone(),
    }
}

/// With `HIDDEN` in their place: for the disk, and for what a change is known by.
pub fn plain(value: &Value) -> Value {
    hide(value, &|_| HIDDEN.to_owned())
}

/// With a mark in their place that is another when the value is another, and says nothing of it to who does not have the
/// key. The key ends with the program.
pub fn marked(value: &Value) -> Value {
    static KEY: LazyLock<[u8; 32]> = LazyLock::new(rand::random);
    hide(value, &|secret| {
        let mut keyed = KEY.to_vec();
        keyed.extend(secret.as_bytes());
        format!("{MARK}{}]", &crate::proposals::sha256(&keyed)[..24])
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
    // Most texts have none of the signs a secret stands behind.
    let bytes = text.as_bytes();
    for (at, byte) in bytes.iter().enumerate() {
        match byte {
            b'=' | b':' => found.extend(after_sign(text, at, 1)),
            b'%' if ["%3d", "%3a"].iter().any(|s| starts(text, at, s)) => {
                found.extend(after_sign(text, at, 3));
            }
            // A mark of this program, wherever it stands.
            b'[' if starts_exactly(text, at, MARK) => {
                found.extend(text[at..].find(']').map(|length| (at, at + length + 1)));
            }
            b'e' if starts_exactly(text, at, "eyJ") && !in_a_word(text, at) => {
                found.extend(web_token(text, at));
            }
            b'a'..=b'z' | b'A'..=b'Z' if !in_a_word(text, at) => found.extend(after_word(text, at)),
            _ => {}
        }
    }
    found.retain(|(from, to)| from < to && &text[*from..*to] != HIDDEN);
    found.sort_unstable();
    let mut apart: Vec<(usize, usize)> = Vec::new();
    for (from, to) in found {
        match apart.last_mut() {
            Some(last) if from < last.1 => last.1 = last.1.max(to),
            _ => apart.push((from, to)),
        }
    }
    apart
}

fn starts(text: &str, at: usize, with: &str) -> bool {
    text.as_bytes()
        .get(at..at + with.len())
        .is_some_and(|part| part.eq_ignore_ascii_case(with.as_bytes()))
}

fn starts_exactly(text: &str, at: usize, with: &str) -> bool {
    text.as_bytes()[at..].starts_with(with.as_bytes())
}

fn in_a_word(text: &str, at: usize) -> bool {
    text[..at]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
}

/// Past the white space, quotes and tags that can stand between a name and its value.
fn skip(text: &str, mut at: usize) -> usize {
    loop {
        let rest = &text[at..];
        if rest.starts_with(['"', '\'', '\\', ' ', '\t', '\u{a0}']) {
            at += rest.chars().next().map_or(0, char::len_utf8);
        } else if starts(text, at, "&nbsp;") || starts(text, at, "&quot;") {
            at += 6;
        } else if let Some(end) = tag(rest) {
            at += end;
        } else {
            return at;
        }
    }
}

/// How long the tag is that a text begins with. No tag that hides a value goes on for longer than this.
fn tag(text: &str) -> Option<usize> {
    let inside = text.strip_prefix('<')?;
    let end = inside.char_indices().take(300).find(|(_, c)| *c == '>')?.0;
    Some(end + 2)
}

/// `name=value`, `name: value`, `"name": "value"`: the value, when the name is one of a secret.
fn after_sign(text: &str, at: usize, sign: usize) -> Option<(usize, usize)> {
    const LONGEST: usize = 40;
    let mut before = text[..at].trim_end_matches(['"', '\'', '\\', ' ', '\u{a0}']);
    while before.ends_with('>') {
        before = before[..before.rfind('<')?].trim_end();
    }
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    let name = before
        .char_indices()
        .rev()
        .take(LONGEST + 1)
        .take_while(|(_, c)| part(*c))
        .last()
        .map(|(from, _)| &before[from..])?;
    // Longer is no name but the end of a file in base64.
    if name.chars().count() > LONGEST || !is_secret(name) {
        return None;
    }
    let after = at + sign;
    let in_url = !text[at..].starts_with(':');
    if text[after..].starts_with(['=', '/']) {
        return None;
    }
    let from = skip(text, after);
    let to = end(text, from, in_url);
    // "Authorization: Bearer abc": the word says how it is written, and the next one is the secret.
    let scheme = ["bearer", "basic", "digest", "token"]
        .iter()
        .any(|scheme| text[from..to].eq_ignore_ascii_case(scheme));
    if scheme {
        let next = skip(text, to);
        let last = end(text, next, false);
        return (next < last).then_some((next, last));
    }
    Some((from, to))
}

fn end(text: &str, from: usize, in_url: bool) -> usize {
    text[from..]
        .find(|c: char| {
            c.is_whitespace()
                || matches!(c, '"' | '\'' | '<' | '>')
                || in_url && matches!(c, '&' | ';' | '#')
        })
        .map_or(text.len(), |length| from + length)
}

/// What stands after a word on its own: `Bearer abc`, `wachtwoord is Welkom01`, and the password in `https://name:password@`.
fn after_word(text: &str, at: usize) -> Option<(usize, usize)> {
    let length = text[at..]
        .find(|c: char| !c.is_alphanumeric())
        .unwrap_or(text.len() - at);
    if length > 20 {
        return None;
    }
    let (word, after) = (text[at..at + length].to_lowercase(), at + length);
    if text[after..].starts_with("://") {
        let from = after + 3;
        let host = text[from..]
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\'' | '<' | '>'))
            .map_or(text.len(), |length| from + length);
        let at = text[from..host].rfind('@')? + from;
        let colon = text[from..at].find(':')? + from;
        return Some((colon + 1, at));
    }
    let from = skip(text, after);
    if from == after {
        return None;
    }
    let to = end(text, from, false);
    let value = &text[from..to];
    let coded = value.contains(|c: char| c.is_ascii_digit());
    match word.as_str() {
        "bearer" => Some((from, to)),
        "basic" if coded || value.ends_with('=') => Some((from, to)),
        word if SPOKEN.contains(&word) => {
            // "wachtwoord is Welkom01"
            let (from, to) = if value.eq_ignore_ascii_case("is") {
                let from = skip(text, to);
                (from, end(text, from, false))
            } else {
                (from, to)
            };
            let value = &text[from..to];
            (value.chars().count() >= 3 && value.contains(|c: char| c.is_ascii_digit()))
                .then_some((from, to))
        }
        _ => None,
    }
}

/// A JSON web token, known by how it is written: `eyJ..` and three parts with a dot between them.
fn web_token(text: &str, at: usize) -> Option<(usize, usize)> {
    let to = text[at..]
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .map_or(text.len(), |length| at + length);
    let parts: Vec<&str> = text[at..to].split('.').collect();
    (parts.len() >= 3 && parts[..2].iter().all(|part| part.len() >= 8)).then_some((at, to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        for value in [
            json!({"spin": 3, "pinnen": "ja", "opmerking": "pas", "wachtwoord": null, "token": ""}),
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
                "gebruik Bearer abcdef daarvoor",
                "gebruik Bearer [verborgen] daarvoor",
            ),
            ("Basic bGlzYTpnZWhlaW0=", "Basic [verborgen]"),
            ("X-Api-Key: 9f8e7d", "X-Api-Key: [verborgen]"),
            (
                "{\"apiKey\": \"abc\", \"b\": 1}",
                "{\"apiKey\": \"[verborgen]\", \"b\": 1}",
            ),
            (
                "{\\\"pwd\\\":\\\"abc\\\"}",
                "{\\\"pwd\\\":\\\"[verborgen]\"}",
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
            "eyJ is geen token",
            "12:30 uur, a=b",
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
}
