//! Money as whole cents, made from the digits a number is written with. e-Boekhouden's JSON has amounts as
//! numbers (`128.4`), which reach this program as floats; the shortest text of such a float is what
//! e-Boekhouden wrote, and that text is read here. No amount is ever calculated as a float.

use serde_json::Value;

/// The whole cents of an amount in an answer: a number or a text with a point. `None` when it is no amount, or
/// one with parts of a cent: what cannot be said exactly is not said.
pub fn of(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => parse(&number.to_string()),
        Value::String(text) => parse(text.trim()),
        _ => None,
    }
}

fn parse(text: &str) -> Option<i64> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    // More decimals only when they say nothing: 12.500 is 12,50.
    let part = part.trim_end_matches('0');
    let plain = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || whole.len() > 15 || part.len() > 2 || !plain(whole) || !plain(part) {
        return None;
    }
    let cents = whole.parse::<i64>().ok()? * 100 + format!("{part:0<2}").parse::<i64>().ok()?;
    Some(if negative { -cents } else { cents })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_an_amount_from_its_digits() {
        for (value, cents) in [
            (json!(1284.29), Some(128_429)),
            (json!(0.1), Some(10)),
            (json!(-45), Some(-4_500)),
            (json!(1.0), Some(100)),
            (json!("12.500"), Some(1_250)),
            // 1.005 is no whole number of cents, and rounding it is a guess.
            (json!(1.005), None),
            (json!(1e30), None),
            (json!("1,50"), None),
            (json!(null), None),
        ] {
            assert_eq!(of(&value), cents, "{value}");
        }
    }
}
