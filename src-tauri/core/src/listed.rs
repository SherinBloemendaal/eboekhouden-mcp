//! What stands behind a number. A yes counts only for what was shown, so a proposal about several things names each of them
//! by what the user knows it by, and never only how many there are. When it cannot, nothing is proposed.

use serde_json::Value;

use crate::statement::Date;
use crate::statement::euro;
use crate::tools::parse_date;
use crate::write::dutch;

/// A row of a list as e-Boekhouden gives it, in words: every column that says something, with its own name.
pub fn cells(row: &Value, skip: &[&str]) -> String {
    let Some(row) = row.as_object() else {
        return row.to_string();
    };
    row.iter()
        .filter(|(key, _)| !skip.contains(&key.as_str()))
        .filter_map(|(key, value)| {
            let money = ["bedrag", "prijs", "totaal", "tarief"]
                .iter()
                .any(|m| key.to_lowercase().contains(m));
            let words = match value {
                Value::Null => return None,
                Value::Bool(yes) => if *yes { "ja" } else { "nee" }.to_owned(),
                Value::Number(_) if money => amount(value),
                Value::String(text) if text.trim().is_empty() => return None,
                Value::String(text) => date(value).map_or_else(|| text.trim().to_owned(), dutch),
                other => other.to_string(),
            };
            Some(format!("{key} {words}"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A subscription as the list has it (`abonnement/gridtable`), in the user's words. A column that is not known here stands
/// behind them as it is.
pub fn subscription(row: &Value) -> String {
    /// `nummer` is the name, and the list cuts it off here.
    const NAME: usize = 50;
    let text = |key: &str| {
        let text = row.get(key)?.as_str()?.trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    let money = |key: &str| row.get(key).filter(|value| value.is_number()).map(amount);
    let day = |key: &str| row.get(key).and_then(date).map(dutch);
    let is = |key: &str, what: bool| {
        row.get(key).is_some_and(|value| {
            value.as_bool() == Some(what) || value.as_f64() == Some(f64::from(u8::from(what)))
        })
    };
    // Each with its columns: those are not said again below. One whose value is not understood is.
    let mut said: Vec<&str> = vec!["id", "relatieId", "perMonth"];
    let mut words: Vec<String> = Vec::new();
    let mut say = |key: &'static str, what: Option<String>| {
        if let Some(what) = what {
            said.push(key);
            words.push(what);
        }
    };
    say(
        "nummer",
        text("nummer").map(|name| {
            let cut = name.chars().count() >= NAME;
            let cut = if cut {
                " (de lijst geeft hoogstens 50 tekens)"
            } else {
                ""
            };
            format!("{name}{cut}")
        }),
    );
    say(
        "relatie",
        text("relatie").map(|who| format!("relatie {who}")),
    );
    say(
        "bedragExcl",
        money("bedragExcl").map(|much| format!("{much} excl. btw")),
    );
    say(
        "bedragIncl",
        money("bedragIncl").map(|much| format!("{much} incl. btw")),
    );
    say(
        "per",
        text("per").map(|per| format!("per {}", per.to_lowercase())),
    );
    say(
        "startDatum",
        day("startDatum").map(|on| format!("start {on}")),
    );
    say(
        "expiratieDatum",
        day("expiratieDatum").map(|on| format!("prolongatiedatum {on}")),
    );
    say(
        "eindDatum",
        day("eindDatum").map(|on| format!("einddatum {on}")),
    );
    for (key, yes) in [
        ("geenFactuur", "LET OP: staat op geen factuur"),
        ("emailen", "e-mailen aan"),
        ("printen", "printen aan"),
        ("incasso", "incasso aan"),
    ] {
        say(key, is(key, true).then(|| yes.to_owned()));
    }
    // Only when it says something else than the two amounts.
    if ["bedragExcl", "bedragIncl"]
        .iter()
        .any(|key| money(key).is_some() && money(key) == money("totaal"))
    {
        said.push("totaal");
    }
    // Off is the way most of them are.
    let switches = ["geenFactuur", "emailen", "printen", "incasso"];
    said.extend(switches.iter().filter(|key| is(key, false)));
    let rest = cells(row, &said);
    if !rest.is_empty() {
        words.push(rest);
    }
    words.join(", ")
}

/// An amount to the cent; one that is no whole number of cents as e-Boekhouden gives it, and never rounded in silence.
fn amount(value: &Value) -> String {
    crate::cents::of(value).map_or_else(|| value.to_string(), euro)
}

/// A line of an invoice, a quote or a standaard factuur: how many of what, for how much.
pub fn item(item: &Value) -> String {
    let price = [
        ("prijsExcl", " excl. btw"),
        ("prijsIncl", " incl. btw"),
        ("prijs", ""),
    ]
    .iter()
    .find_map(|(key, words)| {
        item.get(key)
            .filter(|price| price.is_number())
            .map(|price| format!(": {} per stuk{words}", amount(price)))
    })
    .unwrap_or_default();
    format!(
        "{} x {}{price}",
        item.get("aantal")
            .map_or("0".into(), Value::to_string)
            .trim_end_matches(".0"),
        item.get("omschrijving")
            .and_then(Value::as_str)
            .unwrap_or_default()
    )
}

/// Refuses when e-Boekhouden counts another number of them than EB MCP can name: what it does then is not what the
/// user would read.
pub fn all_named(what: &str, counted: u64, named: usize) -> Result<(), String> {
    if counted == named as u64 {
        return Ok(());
    }
    Err(format!(
        "e-Boekhouden telt {counted} {what} en EB MCP vindt er {named}. Welke het zijn is dus niet helemaal te laten zien, en een akkoord telt alleen voor wat is getoond. Er is niets gewijzigd; doe dit in e-Boekhouden zelf."
    ))
}

/// The value of the first column whose name has one of these words in it.
pub fn column<'a>(row: &'a Value, words: &[&str]) -> Option<&'a Value> {
    let row = row.as_object()?;
    words.iter().find_map(|word| {
        row.iter()
            .find(|(key, value)| {
                let key = key.to_lowercase();
                key.contains(word) && !key.ends_with("id") && !value.is_null()
            })
            .map(|(_, value)| value)
    })
}

/// A date as a list gives it: "2026-11-06T00:00:00".
pub fn date(value: &Value) -> Option<Date> {
    let text = value.as_str()?;
    let time = text.get(10..)?;
    (time.is_empty() || time.starts_with('T'))
        .then(|| parse_date(text.get(..10)?).ok())
        .flatten()
}

/// The number of a day, to count from one to another.
pub fn day((y, m, d): Date) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let year = y - era * 400;
    let month = (i64::from(m) + 9) % 12;
    era * 146_097 + year * 365 + year / 4 - year / 100 + (153 * month + 2) / 5 + i64::from(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn says_every_column_of_a_row() {
        let row = json!({"id": 7, "naam": "Hosting", "bedrag": 12.5, "datum": "2026-11-06T00:00:00", "actief": true, "leeg": "", "niets": null});
        let words = cells(&row, &["id"]);
        for part in ["naam Hosting", "12,50", "datum 06-11-2026", "actief ja"] {
            assert!(words.contains(part), "{part} in {words}");
        }
        assert!(!words.contains("leeg") && !words.contains("niets") && !words.contains('7'));
    }

    #[test]
    fn says_a_subscription_in_words() {
        let row = json!({"id": 71, "nummer": "Hosting", "relatie": "De Eik", "relatieId": 903, "bedragExcl": 85.9, "bedragIncl": 103.94,
            "totaal": 103.94, "startDatum": "2025-05-28T00:00:00", "expiratieDatum": "2027-05-28T00:00:00", "eindDatum": null,
            "per": "Jaar", "perMonth": 7.16, "emailen": 0, "geenFactuur": 0, "incasso": 0, "printen": 0});
        assert_eq!(
            subscription(&row),
            "Hosting, relatie De Eik, 85,90 excl. btw, 103,94 incl. btw, per jaar, start 28-05-2025, prolongatiedatum 28-05-2027"
        );
        let with = |key: &str, value: Value| {
            let mut row = row.clone();
            row[key] = value;
            subscription(&row)
        };
        for (key, value, words) in [
            (
                "eindDatum",
                json!("2027-01-31T00:00:00"),
                ", einddatum 31-01-2027",
            ),
            ("geenFactuur", json!(1), ", LET OP: staat op geen factuur"),
            (
                "geenFactuur",
                json!(true),
                ", LET OP: staat op geen factuur",
            ),
            ("emailen", json!(1), ", e-mailen aan"),
            ("printen", json!(1), ", printen aan"),
            ("incasso", json!(1), ", incasso aan"),
            // What is not understood, or not known here, as it is.
            ("geenFactuur", json!(2), ", geenFactuur 2"),
            ("eindDatum", json!("ooit"), ", eindDatum ooit"),
            ("totaal", json!(99.5), ", totaal 99,50"),
            ("korting", json!("10%"), ", korting 10%"),
        ] {
            let said = with(key, value);
            assert!(said.ends_with(words), "{key}: {said}");
        }
        // The list gives no more of the name than this.
        let name = "n".repeat(50);
        assert!(with("nummer", json!(name)).starts_with(&format!(
            "{name} (de lijst geeft hoogstens 50 tekens), relatie"
        )));
        assert!(!with("nummer", json!("n".repeat(49))).contains("hoogstens"));
    }

    #[test]
    fn an_amount_is_exact() {
        let of =
            |price: f64| item(&json!({"aantal": 1.0, "omschrijving": "Kwh", "prijsExcl": price}));
        assert_eq!(of(1234.5), "1 x Kwh: 1.234,50 per stuk excl. btw");
        assert_eq!(of(0.2345), "1 x Kwh: 0.2345 per stuk excl. btw");
    }

    #[test]
    fn counts_the_days_between_two_dates() {
        let between = |a: Date, b: Date| day(b) - day(a);
        assert_eq!(between((2026, 12, 23), (2027, 1, 6)), 14);
        assert_eq!(between((2028, 2, 28), (2028, 3, 1)), 2);
        assert_eq!(between((2026, 2, 28), (2026, 3, 1)), 1);
        assert_eq!(between((2026, 1, 1), (2027, 1, 1)), 365);
    }

    #[test]
    fn what_cannot_all_be_named_is_not_proposed() {
        assert!(all_named("bankregels", 3, 3).is_ok());
        let why = all_named("bankregels", 13, 1).unwrap_err();
        assert!(why.contains("13 bankregels") && why.contains("niets gewijzigd"));
    }
}
