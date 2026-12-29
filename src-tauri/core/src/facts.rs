//! What a proposal is about as facts beside its words: amounts in whole cents, the relatie, the lines of a booking, the letter of a
//! mail. For an app of the owner that draws them; the words stay the whole of it.
//!
//! A tool hands them in before `approve` (`Run::facts`), made from its request and from what it read. They are part of what was
//! shown (`approvals::Shown`), so after a yes they are held against what the tool makes then, as the words are.
//!
//! Nothing here is worked out that cannot be said for sure: then it is `None`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// Whole cents. Written as text, so no program reads them as a float.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cents(pub i64);

impl Cents {
    /// From a number as e-Boekhouden or a request writes it. `None` when it has parts of a cent.
    pub fn of(value: &Value) -> Option<Self> {
        crate::cents::of(value).map(Self)
    }
}

impl Serialize for Cents {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Cents {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        text.parse().map(Self).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// Who or what it is about: "Houthandel De Eik".
    pub about: Option<String>,
    /// What would happen, shorter than the title: "Factuur ontvangen".
    pub what: Option<String>,
    pub total: Option<Cents>,
    pub booking: Option<Booking>,
    pub mail: Option<InvoiceMail>,
}

/// Two can have the same name, so the number belongs to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relation {
    pub id: u64,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    pub code: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Booking {
    /// `YYYY-MM-DD`.
    pub day: String,
    pub term_days: Option<u32>,
    pub relation: Option<Relation>,
    pub invoice: Option<String>,
    pub account: Ledger,
    pub text: Option<String>,
    /// The amounts of the lines have the btw in them.
    pub with_vat: bool,
    pub lines: Vec<BookingLine>,
    /// What a payment of invoices has instead of lines.
    pub payments: Vec<Payment>,
    pub vat: Option<Cents>,
    pub bank: Option<BankLine>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookingLine {
    pub ledger: Ledger,
    pub amount: Cents,
    /// The name of the btw code.
    pub vat: String,
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payment {
    pub relation: Relation,
    pub invoice: Option<String>,
    pub amount: Cents,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankLine {
    pub id: u64,
    pub day: Option<String>,
    /// Below zero for money that went out.
    pub amount: Cents,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceMail {
    pub invoice: Invoice,
    pub from: Address,
    pub to: Address,
    pub cc: Option<Address>,
    pub bcc: Option<Address>,
    pub subject: String,
    pub text: String,
    /// What stands beside the text: that an UBL goes along, the discounts on the invoice, where its links go, and what a mail program may not show.
    pub notes: Vec<crate::approvals::Line>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub name: Option<String>,
    pub address: String,
}

/// The invoice a mail takes along, as it is now: e-Boekhouden makes the pdf only while it sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invoice {
    pub number: String,
    pub day: Option<String>,
    pub term_days: Option<u32>,
    /// The prices have the btw in them.
    pub with_vat: bool,
    pub lines: Vec<InvoiceLine>,
    /// With btw, as e-Boekhouden gives it.
    pub total: Option<Cents>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceLine {
    pub text: String,
    /// As e-Boekhouden has it: "1.5". Not multiplied, since a discount can be in between.
    pub quantity: String,
    pub price: Option<Cents>,
    pub vat: String,
}

/// An invoice from what `EbMcp::whole_invoice` read. `row`: what the list of invoices has of it (`EbMcp::factuur_rijen`), when that was read.
pub fn invoice(whole: &Value, row: Option<&Value>) -> Invoice {
    let (factuur, regels) = (&whole["factuur"], &whole["regels"]);
    let with_vat = factuur["inEx"].as_str() == Some("IN");
    let text = |value: &Value| value.as_str().unwrap_or_default().trim().to_owned();
    let lines: Vec<InvoiceLine> = regels
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|regel| InvoiceLine {
            text: text(&regel["omschrijving"]),
            quantity: match &regel["aantal"] {
                Value::Number(number) => number.to_string().trim_end_matches(".0").to_owned(),
                other => text(other),
            },
            price: Cents::of(&regel[if with_vat { "prijsIncl" } else { "prijsExcl" }]),
            vat: vat_name(&text(&regel["btw"])),
        })
        .collect();
    Invoice {
        number: text(&factuur["nummer"]),
        day: crate::write::date_of(&factuur["datum"]).map(crate::tools::dashed),
        term_days: factuur["termijn"]
            .as_u64()
            .and_then(|days| u32::try_from(days).ok()),
        with_vat,
        total: total(factuur, regels, row),
        lines,
    }
}

/// What an invoice itself says it comes to. e-Boekhouden's own form writes 0 there, so a 0 says nothing.
pub fn total_of(factuur: &Value) -> Option<Cents> {
    Cents::of(&factuur["totaal"]).filter(|total| total.0 != 0)
}

/// What an invoice comes to: what it says itself, else what the list says. It is never worked out here, but for lines that come to nothing. A 0
/// in the list is one only when they do, or when there are none: beside lines that cost something, or that cannot be worked out, it is not known.
pub fn total(factuur: &Value, regels: &Value, row: Option<&Value>) -> Option<Cents> {
    if let Some(total) = total_of(factuur) {
        return Some(total);
    }
    let nothing = come_to_nothing(regels);
    match row.and_then(|row| Cents::of(&row["bedragIncl"])) {
        Some(Cents(0)) if regels.as_array().is_some_and(Vec::is_empty) => Some(Cents(0)),
        Some(Cents(0)) | None => (nothing == Some(true)).then_some(Cents(0)),
        Some(total) => Some(total),
    }
}

/// Whether the lines take each other away or cost nothing. `None`: there are none, or one of them cannot be read.
fn come_to_nothing(regels: &Value) -> Option<bool> {
    let rows = regels.as_array().filter(|rows| !rows.is_empty())?;
    let number = |regel: &Value, key: &str| regel[key].as_f64().unwrap_or(0.0);
    // The price with btw says nothing and the one without does: it costs something, and how much is not known.
    if rows.iter().any(|regel| {
        number(regel, "prijsIncl") == 0.0
            && number(regel, "prijsExcl") * number(regel, "aantal") != 0.0
    }) {
        return Some(false);
    }
    let one = |regel: &Value| -> Option<f64> {
        let price = regel["prijsIncl"].as_f64()?;
        let much = regel["aantal"].as_f64()? * price;
        if much == 0.0 {
            return Some(0.0);
        }
        Some(much * (1.0 - crate::listed::percentage(regel)? / 100.0))
    };
    let sum: Option<f64> = rows.iter().map(one).sum();
    sum.map(|sum| sum.abs() < 1e-6)
}

/// The btw codes by the name e-Boekhouden's screens give them; another one by its code.
fn vat_name(code: &str) -> String {
    match code {
        "HOOG_VERK_21" | "HOOG_INK_21" => "Btw hoog 21%",
        "LAAG_VERK_9" | "LAAG_INK_9" => "Btw laag 9%",
        "GEEN" => "Geen btw",
        other => other,
    }
    .to_owned()
}

/// The btw on lines whose amounts are without it, when whatever way e-Boekhouden rounds it gives the same: by line, by code, by
/// ledger or over the whole. What rounding each line leaves over, upwards together and downwards together, stays under half a cent
/// then. `lines`: the cents, the percentage. `None`: only e-Boekhouden can say it.
pub fn vat_on(lines: &[(i64, i64)]) -> Option<i64> {
    let (mut vat, mut up, mut down) = (0i64, 0i64, 0i64);
    for (cents, percentage) in lines {
        let hundredths = cents.checked_mul(*percentage)?;
        let rounded = hundredths.checked_add(50 * hundredths.signum())? / 100;
        let over = rounded * 100 - hundredths;
        if over > 0 {
            up += over
        } else {
            down -= over
        }
        vat = vat.checked_add(rounded)?;
    }
    (up < 49 && down < 49).then_some(vat)
}

/// The btw in lines whose amounts have it in them. e-Boekhouden rounds the amount without btw and the rest is btw: 100,00 with 21% was booked as
/// 82,64 and 17,36, and not as the 17,35 that 21% of 82,64 is (seen in bookings, 28 December 2026). Whether it does so by line or for more lines
/// together was not seen, so it is said only when that gives the same. `lines`: the cents, the percentage. `None`: only e-Boekhouden can say it.
pub fn vat_in(lines: &[(i64, i64)]) -> Option<i64> {
    // What is left over is counted in parts of a cent that both 1,09 and 1,21 divide.
    const PARTS: i64 = 100 * 109 * 121;
    let (mut vat, mut up, mut down) = (0i64, 0i64, 0i64);
    for (cents, percentage) in lines {
        let whole = 100 + percentage;
        if PARTS % whole != 0 {
            return None;
        }
        let hundred = cents.checked_mul(100)?;
        // Never just between two cents: 1,09 and 1,21 do not divide so.
        let without = hundred.checked_add(whole / 2 * hundred.signum())? / whole;
        let over = (without * whole - hundred) * (PARTS / whole);
        if over > 0 {
            up += over
        } else {
            down -= over
        }
        vat = vat.checked_add(cents - without)?;
    }
    let near_half = PARTS / 100 * 49;
    (up < near_half && down < near_half || lines.len() == 1).then_some(vat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_amount_is_text_of_whole_cents() {
        for (cents, text) in [(128_429, "128429"), (-4_500, "-4500"), (0, "0")] {
            assert_eq!(json!(Cents(cents)), json!(text));
            assert_eq!(
                serde_json::from_value::<Cents>(json!(text)).unwrap(),
                Cents(cents)
            );
        }
        assert!(serde_json::from_value::<Cents>(json!(128.4)).is_err());
        assert!(serde_json::from_value::<Cents>(json!("1284,29")).is_err());
        assert_eq!(Cents::of(&json!(12.345)), None);
    }

    #[test]
    fn the_btw_is_said_only_when_every_way_of_rounding_gives_it() {
        assert_eq!(vat_on(&[(101_140, 21), (5_000, 21)]), Some(22_289));
        assert_eq!(vat_on(&[]), Some(0));
        assert_eq!(vat_on(&[(5_000, 0)]), Some(0));
        // 3,50 with 21% is exactly half a cent.
        assert_eq!(vat_on(&[(350, 21)]), None);
        // By line it is 6,57, and by ledger with the first two together 6,58.
        assert_eq!(vat_on(&[(1_030, 21), (1_030, 21), (1_070, 21)]), None);
        // A credit note, the same amounts the other way.
        assert_eq!(vat_on(&[(-101_140, 21), (-5_000, 21)]), Some(-22_289));
        assert_eq!(vat_on(&[(i64::MAX, 21)]), None);
    }

    /// The first two as they stood in bookings of e-Boekhouden, the rest by the same rule. Nothing where the lines together can give
    /// another cent.
    #[test]
    fn the_btw_in_an_amount_is_what_is_left_of_it() {
        for (cents, percentage, vat) in [
            (10_000, 21, 1_736),
            (50_000, 21, 8_678),
            (101, 21, 18),
            // Nearly between two cents. One line by itself is sure all the same.
            (49, 21, 9),
            (170, 21, 30),
            (10_900, 9, 900),
            (5_000, 0, 0),
            (-10_000, 21, -1_736),
        ] {
            assert_eq!(vat_in(&[(cents, percentage)]), Some(vat), "{cents}");
        }
        assert_eq!(vat_in(&[]), Some(0));
        assert_eq!(
            vat_in(&[(12_100, 21), (10_900, 9), (5_000, 0)]),
            Some(3_000)
        );
        // 82,64 twice, and 165,29 together.
        assert_eq!(vat_in(&[(10_000, 21), (10_000, 21)]), None);
        assert_eq!(vat_in(&[(10_000, 6)]), None, "it is not known here");
        assert_eq!(vat_in(&[(i64::MAX, 21)]), None);
    }

    /// Every way the lines can be taken together gives what was said, with the btw in the amounts and without it.
    #[test]
    fn a_btw_that_was_said_holds_for_every_grouping() {
        // Lines of another percentage are never rounded as one amount, but what is left of them can be: so in parts all divide.
        const PARTS: i64 = 100 * 109 * 121;
        let near = |parts: i64| (parts + PARTS / 2 * parts.signum()) / PARTS;
        let on = |(cents, p): (i64, i64)| cents * p * (PARTS / 100);
        let without = |(cents, p): (i64, i64)| cents * 100 * (PARTS / (100 + p));
        let mut seed = 7u64;
        let mut next = |most: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % most
        };
        let (mut said_on, mut said_in) = (0, 0);
        for _ in 0..20_000 {
            let lines: Vec<(i64, i64)> = (0..1 + next(4))
                .map(|_| (next(40_000) as i64 - 10_000, [0, 9, 21][next(3) as usize]))
                .collect();
            let whole: i64 = lines.iter().map(|(cents, _)| cents).sum();
            let (on_them, in_them) = (vat_on(&lines), vat_in(&lines));
            said_on += usize::from(on_them.is_some());
            said_in += usize::from(in_them.is_some());
            for groups in 0..1u64 << lines.len() {
                let rounded = |of: &dyn Fn((i64, i64)) -> i64| -> i64 {
                    let sum = |which: u64| -> i64 {
                        let these = lines.iter().enumerate();
                        let these = these.filter(|(at, _)| groups >> at & 1 == which);
                        these.map(|(_, line)| of(*line)).sum()
                    };
                    near(sum(0)) + near(sum(1))
                };
                if let Some(vat) = on_them {
                    assert_eq!(rounded(&on), vat, "{lines:?} {groups:b}");
                }
                if let Some(vat) = in_them {
                    assert_eq!(whole - rounded(&without), vat, "{lines:?} {groups:b}");
                }
            }
        }
        assert!(said_on > 5_000 && said_in > 5_000, "{said_on} {said_in}");
    }

    #[test]
    fn an_invoice_is_what_e_boekhouden_gave() {
        let whole = json!({
            "factuur": {"nummer": "F00003", "inEx": "EX", "datum": {"day": 11, "month": 11, "year": 2026}, "termijn": 14, "totaal": 1.09},
            "regels": [
                {"aantal": 1, "btw": "LAAG_VERK_9", "omschrijving": "Advies", "prijsExcl": 1, "prijsIncl": 1.09},
                {"aantal": 1.5, "btw": "VERL_VERK", "omschrijving": "Uur", "prijsExcl": 0.4132, "prijsIncl": 0.5}
            ]
        });
        let made = invoice(&whole, None);
        assert_eq!(
            (made.day.as_deref(), made.term_days),
            (Some("2026-11-11"), Some(14))
        );
        assert_eq!(made.total, Some(Cents(109)));
        let lines: Vec<_> = made
            .lines
            .iter()
            .map(|l| (l.quantity.as_str(), l.price, l.vat.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                ("1", Some(Cents(100)), "Btw laag 9%"),
                ("1.5", None, "VERL_VERK")
            ]
        );
        let mut empty = whole;
        empty["factuur"]["totaal"] = json!(0);
        assert_eq!(invoice(&empty, None).total, None);
    }
}
