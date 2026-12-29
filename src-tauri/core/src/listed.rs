//! What stands behind a number. A yes counts only for what was shown, so a proposal about several things names each of them
//! by what the user knows it by, and never only how many there are. When it cannot, nothing is proposed.

use serde_json::Value;

use crate::approvals::{Line, line};
use crate::statement::Date;
use crate::statement::euro;
use crate::tools::parse_date;
use crate::words::{self, Said, Words, theirs};
use crate::write::dutch;

/// A row of a list as e-Boekhouden gives it, in words: every column that says something, with its own name. All of it is its words: which
/// column holds what somebody typed is not known here.
pub fn cells(row: &Value, skip: &[&str]) -> Words {
    let Some(row) = row.as_object() else {
        return theirs(row.to_string());
    };
    let cells = row
        .iter()
        .filter(|(key, _)| !skip.contains(&key.as_str()))
        .filter_map(|(key, value)| {
            let money = ["bedrag", "prijs", "totaal", "tarief"]
                .iter()
                .any(|m| key.to_lowercase().contains(m));
            Some(match value {
                Value::Null => return None,
                Value::Bool(yes) => {
                    ours!("{} {}", words::field(key), if *yes { "ja" } else { "nee" })
                }
                Value::Number(_) if money => ours!("{} {}", words::field(key), amount(value)),
                Value::String(text) if text.trim().is_empty() => return None,
                Value::String(text) => match date(value) {
                    Some(day) => ours!("{} {}", words::field(key), dutch(day)),
                    None => ours!("{} {}", words::field(key), theirs(text.trim())),
                },
                other => ours!("{} {}", words::field(key), theirs(other.to_string())),
            })
        });
    Words::join(cells, ", ")
}

/// A subscription as the list has it (`abonnement/gridtable`), in the user's words: what it costs and when, and then its name and whose it
/// is. A column that is not known here stands behind them as it is.
pub fn subscription(row: &Value) -> Words {
    /// `nummer` is the name, and the list cuts it off here.
    const NAME: usize = 50;
    let text = |key: &str| {
        let text = row.get(key)?.as_str()?.trim();
        (!text.is_empty()).then_some(text)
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
    let mut words: Vec<Words> = Vec::new();
    let mut say = |key: &'static str, what: Option<Words>| {
        if let Some(what) = what {
            said.push(key);
            words.push(what);
        }
    };
    say(
        "bedragExcl",
        money("bedragExcl").map(|much| ours!("{} excl. btw", much)),
    );
    say(
        "bedragIncl",
        money("bedragIncl").map(|much| ours!("{} incl. btw", much)),
    );
    say(
        "per",
        text("per").map(|per| ours!("per {}", theirs(per.to_lowercase()))),
    );
    say(
        "startDatum",
        day("startDatum").map(|on| ours!("start {}", on)),
    );
    say(
        "expiratieDatum",
        day("expiratieDatum").map(|on| ours!("prolongatiedatum {}", on)),
    );
    say(
        "eindDatum",
        day("eindDatum").map(|on| ours!("einddatum {}", on)),
    );
    for (key, yes) in [
        ("geenFactuur", "LET OP: staat op geen factuur"),
        ("emailen", "e-mailen aan"),
        ("printen", "printen aan"),
        ("incasso", "incasso aan"),
    ] {
        say(key, is(key, true).then(|| yes.words()));
    }
    say(
        "relatie",
        text("relatie").map(|who| ours!("relatie {}", theirs(who))),
    );
    say(
        "nummer",
        text("nummer").map(|name| {
            let cut = name.chars().count() >= NAME;
            let cut = if cut {
                " (de lijst geeft hoogstens 50 tekens)"
            } else {
                ""
            };
            ours!("{}{}", theirs(name), cut)
        }),
    );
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
    Words::join(words, ", ")
}

/// An amount to the cent; one that is no whole number of cents as e-Boekhouden gives it, and never rounded in silence.
fn amount(value: &Value) -> Words {
    crate::cents::of(value).map_or_else(|| theirs(value.to_string()), euro)
}

/// A line of an invoice, a quote or a standaard factuur: how many of what, for how much.
pub fn item(item: &Value) -> Words {
    let price = [
        ("prijsExcl", " excl. btw"),
        ("prijsIncl", " incl. btw"),
        ("prijs", ""),
    ]
    .iter()
    .find_map(|(key, words)| {
        item.get(key)
            .filter(|price| price.is_number())
            .map(|price| ours!(" voor {} per stuk{}", amount(price), words))
    })
    .unwrap_or_default();
    let many = match &item["aantal"] {
        Value::Number(many) => many
            .as_f64()
            .map_or("onbekend".words(), crate::write::quantity),
        Value::String(many) => theirs(many),
        _ => "onbekend".words(),
    };
    let what = item.get("omschrijving").and_then(Value::as_str);
    let what = theirs(what.unwrap_or_default());
    ours!("{} x{}{}: {}", many, price, korting(item), what)
}

/// The lines of one of several invoices or subscriptions, in one.
pub fn items(regels: &Value) -> Words {
    match regels.as_array() {
        None => "onbekend".words(),
        Some(none) if none.is_empty() => "geen".words(),
        Some(regels) => Words::join(regels.iter().map(item), "; "),
    }
}

/// The lines of the one thing a proposal is about, each on its own, as many as fit beside the rest in a question (`fit`: `question::fits`). What does
/// not fit is said with its place: it goes along as well, and it is part of what the yes is for.
pub fn lines(regels: &Value, fit: impl Fn(&[Line]) -> bool) -> Vec<Line> {
    let all = match regels.as_array() {
        Some(regels) if !regels.is_empty() => regels,
        _ => return vec![line("Regels", items(regels))],
    };
    let of = all.len();
    let mut lines: Vec<Line> = all
        .iter()
        .enumerate()
        .map(|(at, regel)| line(ours!("Regel {}", at + 1), item(regel)))
        .collect();
    if fit(&lines) {
        return lines;
    }
    let rest = |shown: usize| {
        line(
            "Let op",
            ours!(
                "hier staan {} van de {} regels, voor meer is geen plaats: regel {} t/m {} niet. Die gaan wel mee, en je akkoord geldt voor alle regels zoals ze nu in e-Boekhouden staan. Bekijk ze daar als je twijfelt",
                shown,
                of,
                shown + 1,
                of
            ),
        )
    };
    // The most that fit, by halves: `shown` of them do, or none.
    let (mut shown, mut too_many) = (0, of);
    while shown + 1 < too_many {
        let half = shown + (too_many - shown) / 2;
        match fit(&[&lines[..half], &[rest(half)]].concat()) {
            true => shown = half,
            false => too_many = half,
        }
    }
    lines.truncate(shown);
    lines.push(rest(shown));
    lines
}

/// Whether the discount on a line is a part of it, and no amount.
pub fn in_percent(item: &Value) -> bool {
    match &item["kortingIsPerc"] {
        Value::Bool(is) => *is,
        Value::Number(is) => is.as_u64() != Some(0),
        Value::String(is) => !matches!(is.trim(), "0" | "false"),
        _ => true,
    }
}

/// The discount on a line, as it goes along: ", korting 10%".
pub fn korting(item: &Value) -> Words {
    discount(item).map_or_else(Words::default, |much| ours!(", korting {}", much))
}

/// The discounts on the lines of an invoice, for a mail of one: its lines stand beside the words there (`facts::Invoice`), without their
/// discount, and do not come to the total then. Lines with the same one are said together.
pub fn discounts(regels: &Value) -> Vec<Line> {
    let rows = regels.as_array().map_or(&[][..], Vec::as_slice);
    let mut same: Vec<(Words, Vec<usize>)> = Vec::new();
    for (at, item) in rows.iter().enumerate() {
        let Some(much) = discount(item) else { continue };
        match same.iter_mut().find(|(other, _)| **other == *much) {
            Some((_, places)) => places.push(at + 1),
            None => same.push((much, vec![at + 1])),
        }
    }
    let said = |(much, places): (Words, Vec<usize>)| {
        // Never with a comma: an answer turns a label around there (`Words::from_the_inside_out`).
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for at in &places {
            match runs.last_mut() {
                Some((_, last)) if *last + 1 == *at => *last = *at,
                _ => runs.push((*at, *at)),
            }
        }
        let run = |(first, last): (usize, usize)| match last - first {
            0 => ours!("{}", first),
            1 => ours!("{} en {}", first, last),
            _ => ours!("{} t/m {}", first, last),
        };
        let which = Words::join(runs.into_iter().map(run).collect::<Vec<_>>(), " en ");
        let at = ours!("regel{} {}", if places.len() > 1 { "s" } else { "" }, which);
        line(ours!("Korting op {}", at), much)
    };
    same.into_iter().map(said).collect()
}

pub fn has_discount(item: &Value) -> bool {
    discount(item).is_some()
}

/// The discount on a line in percent, 0 when there is none. `None` when it is an amount or no number.
pub fn percentage(item: &Value) -> Option<f64> {
    if !has_discount(item) {
        return Some(0.0);
    }
    let much = match &item["korting"] {
        Value::Number(much) => much.as_f64(),
        Value::String(text) => text.trim().replace(',', ".").parse().ok(),
        _ => None,
    };
    much.filter(|_| in_percent(item))
}

/// "10%" or "15,00". `None` when there is none. What is no number is said as e-Boekhouden has it.
fn discount(item: &Value) -> Option<Words> {
    let much = match &item["korting"] {
        Value::Null => return None,
        Value::Number(much) => much.as_f64(),
        Value::String(text) if text.trim().is_empty() => return None,
        Value::String(text) => text.trim().replace(',', ".").parse().ok(),
        _ => None,
    };
    match much {
        Some(0.0) => None,
        Some(much) if in_percent(item) => Some(ours!("{}%", crate::write::quantity(much))),
        // With every decimal it has: never rounded in silence.
        Some(much) => Some(crate::write::price(much)),
        None => Some(match &item["korting"] {
            Value::String(text) => theirs(text),
            other => theirs(other.to_string()),
        }),
    }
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
    fn says_each_discount_with_its_line() {
        let regels = json!([
            {"korting": 10}, {"korting": 0}, {"korting": 15, "kortingIsPerc": false}, {}, {"korting": "  "}, {"korting": "2.5", "kortingIsPerc": 1},
            {"korting": "op verzoek"}, {"korting": null}, {"korting": "0"}, {"korting": -5, "kortingIsPerc": "false"}, {"korting": true},
            {"korting": 10.0}, {"korting": "7,5"}, {"korting": 0.125, "kortingIsPerc": false}, {"korting": "10"},
        ]);
        let said: Vec<(String, String)> = discounts(&regels)
            .into_iter()
            .map(|line| (line.label.to_string(), line.value.to_string()))
            .collect();
        let is = [
            ("regels 1 en 12 en 15", "10%"),
            ("regel 3", "15,00"),
            ("regel 6", "2,5%"),
            ("regel 7", "«op verzoek»"),
            ("regel 10", "-5,00"),
            ("regel 11", "«true»"),
            ("regel 13", "7,5%"),
            ("regel 14", "0,125"),
        ];
        assert_eq!(
            said,
            is.map(|(at, much)| (format!("Korting op {at}"), much.to_owned()))
        );
        let ten = |places: &[usize]| -> String {
            let regels: Value = (1..=9)
                .map(|at| json!({"korting": if places.contains(&at) { 10 } else { 0 }}))
                .collect();
            let said = discounts(&regels);
            assert_eq!(said.len(), 1);
            said[0].label.to_string()
        };
        for (places, is) in [
            (&[1, 2][..], "regels 1 en 2"),
            (&[1, 2, 3], "regels 1 t/m 3"),
            (&[1, 2, 4], "regels 1 en 2 en 4"),
            (&[1, 3, 4, 5, 9], "regels 1 en 3 t/m 5 en 9"),
        ] {
            assert_eq!(ten(places), format!("Korting op {is}"));
        }
        for none in [json!([]), json!(null), json!({"korting": 10})] {
            assert!(discounts(&none).is_empty());
        }
    }

    #[test]
    fn says_every_column_of_a_row() {
        let row = json!({"id": 7, "naam": "Hosting", "bedrag": 12.5, "datum": "2026-11-06T00:00:00", "actief": true, "leeg": "", "niets": null});
        let words = cells(&row, &["id"]);
        for part in ["naam «Hosting»", "12,50", "datum 06-11-2026", "actief ja"] {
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
            "85,90 excl. btw, 103,94 incl. btw, per «jaar», start 28-05-2025, prolongatiedatum 28-05-2027, relatie «De Eik», «Hosting»"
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
            ("geenFactuur", json!(2), ", geenFactuur «2»"),
            ("eindDatum", json!("ooit"), ", eindDatum «ooit»"),
            ("totaal", json!(99.5), ", totaal 99,50"),
            ("korting", json!("10%"), ", korting «10%»"),
        ] {
            let said = with(key, value);
            assert!(said.contains(words), "{key}: {said}");
        }
        // The list gives no more of the name than this.
        let name = "n".repeat(50);
        assert!(with("nummer", json!(name)).ends_with(&format!(
            "relatie «De Eik», «{name}» (de lijst geeft hoogstens 50 tekens)"
        )));
        assert!(!with("nummer", json!("n".repeat(49))).contains("hoogstens"));
    }

    #[test]
    fn an_amount_is_exact() {
        for (korting, says) in [
            (
                json!({"korting": 10}),
                "2 x voor 50,00 per stuk excl. btw, korting 10%: «Kwh»",
            ),
            (
                json!({"korting": 2.5, "kortingIsPerc": false}),
                "2 x voor 50,00 per stuk excl. btw, korting 2,50: «Kwh»",
            ),
            (
                json!({"korting": 0}),
                "2 x voor 50,00 per stuk excl. btw: «Kwh»",
            ),
            (
                json!({"korting": "10%"}),
                "2 x voor 50,00 per stuk excl. btw, korting «10%»: «Kwh»",
            ),
        ] {
            let mut line = json!({"aantal": 2, "omschrijving": "Kwh", "prijsExcl": 50});
            line.as_object_mut()
                .unwrap()
                .extend(korting.as_object().unwrap().clone());
            assert_eq!(item(&line), says);
        }
        let of =
            |price: f64| item(&json!({"aantal": 1.0, "omschrijving": "Kwh", "prijsExcl": price}));
        assert_eq!(of(1234.5), "1 x voor 1.234,50 per stuk excl. btw: «Kwh»");
        assert_eq!(of(0.2345), "1 x voor «0.2345» per stuk excl. btw: «Kwh»");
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
