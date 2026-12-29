//! The files e-Boekhouden makes for the bank, held against what the user said yes to. The program that makes them gets no list and gives none
//! back, so what is in the file is the only word of what will be moved.

use roxmltree::Node;
use serde_json::{Value, json};

use crate::words::theirs;

/// What moves at one IBAN by a file, in whole cents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Payment {
    pub iban: String,
    pub cents: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// pain.001: from the own account to others.
    Pay,
    /// pain.008, a direct debit: from others to the own account.
    Collect,
}

/// How a file calls what is in it, and how the user hears of it.
struct Names {
    order: &'static str,
    own: &'static str,
    one: &'static str,
    other: &'static str,
    moves: &'static str,
    side: &'static str,
    towards: &'static str,
    what: &'static str,
    a_what: &'static str,
}

impl Order {
    fn names(self) -> Names {
        match self {
            Order::Pay => Names {
                order: "CstmrCdtTrfInitn",
                own: "DbtrAcct",
                one: "CdtTrfTxInf",
                other: "CdtrAcct",
                moves: "er wordt betaald van",
                side: "van",
                towards: "naar",
                what: "de betaling",
                a_what: "een betaling",
            },
            Order::Collect => Names {
                order: "CstmrDrctDbtInitn",
                own: "CdtrAcct",
                one: "DrctDbtTxInf",
                other: "DbtrAcct",
                moves: "er wordt geïncasseerd op",
                side: "op",
                towards: "van",
                what: "de incasso",
                a_what: "een incasso",
            },
        }
    }
}

/// An IBAN as e-Boekhouden's own form cleans it: no spaces or dots, capitals.
pub fn iban_schoon(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .flat_map(char::to_uppercase)
        .collect()
}

/// The account something is collected from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Debited {
    From(String),
    /// The invoice or the subscription has one of its own, that of its mandate, and its relatie another. Which one e-Boekhouden takes is not known.
    Either {
        own: String,
        relatie: String,
    },
    Unknown,
}

/// `record`: the invoice or the subscription.
pub fn debited(record: &Value, relatie: &Value) -> Debited {
    let iban = |of: &Value, key: &str| iban_schoon(of[key].as_str().unwrap_or_default());
    let (own, relatie) = (iban(record, "rekening"), iban(relatie, "iban"));
    match (own.is_empty(), relatie.is_empty()) {
        (true, true) => Debited::Unknown,
        (true, false) => Debited::From(relatie),
        (false, false) if own != relatie => Debited::Either { own, relatie },
        (false, _) => Debited::From(own),
    }
}

/// The elements with this name right in it.
fn within<'a, 'x>(node: Node<'a, 'x>, name: &'static str) -> Vec<Node<'a, 'x>> {
    node.children()
        .filter(|n| n.is_element() && n.tag_name().name() == name)
        .collect()
}

/// The only one, or none.
fn only<'a, 'x>(node: Node<'a, 'x>, name: &'static str) -> Option<Node<'a, 'x>> {
    match within(node, name).as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// What an element says, when it holds nothing but text.
fn said(node: Node<'_, '_>) -> Option<String> {
    node.children()
        .all(|n| n.is_text())
        .then(|| node.children().filter_map(|n| n.text()).collect())
}

/// The days a direct debit file asks the bank to collect on that are not this one (`2026-12-30`). None when it cannot be read or a batch names no day.
pub fn other_days(bytes: &[u8], day: &str) -> Option<Vec<String>> {
    let text = String::from_utf8_lossy(bytes);
    let xml = roxmltree::Document::parse(text.trim_start_matches('\u{feff}')).ok()?;
    let all = |name: &'static str| {
        xml.descendants()
            .filter(move |n| n.tag_name().name() == name)
    };
    // Each batch has its own, and one. Nowhere else is there any. Behind the day a zone can stand, that says nothing here.
    let of = |batch| {
        let day = said(only(batch, "ReqdColltnDt")?)?;
        Some(day.trim().chars().take(10).collect::<String>())
    };
    let mut days: Vec<String> = all("PmtInf").map(of).collect::<Option<_>>()?;
    if days.is_empty() || days.len() != all("ReqdColltnDt").count() {
        return None;
    }
    days.retain(|one| one != day);
    days.dedup();
    Some(days)
}

/// Whether a SEPA file moves what was shown: from or to the own IBAN, at each other IBAN the same amount in all, in euro, and at no other one.
/// e-Boekhouden may take several invoices of one relatie together, so the amounts are compared per IBAN. A file that cannot be read is not one
/// that is right. `contract`: the id a direct debit goes by, that has to stand in it and no other.
///
/// The names in it are not compared: the bank pays to the IBAN, and e-Boekhouden writes a name its own way (shorter, without
/// accents), so another spelling says nothing of where the money goes.
pub fn holds(
    bytes: &[u8],
    order: Order,
    eigen: &str,
    contract: Option<&str>,
    payments: &[Payment],
) -> Result<(), String> {
    let as_is = order.names();
    use std::collections::BTreeMap;
    let onleesbaar = || "EB MCP kan het bestand niet lezen om het na te kijken".to_owned();
    // An IBAN and an amount are plain ASCII in any encoding of a name beside them.
    let text = String::from_utf8_lossy(bytes);
    let xml = roxmltree::Document::parse(text.trim_start_matches('\u{feff}'))
        .map_err(|_| onleesbaar())?;
    // Every element with this name directly in another one, whatever its namespace is called.
    // An account is one IBAN and nothing beside it.
    let account = |node: Node<'_, '_>, name: &'static str| -> Option<String> {
        let id = only(only(node, name)?, "Id")?;
        let one = only(id, "IBAN")?;
        (id.children().filter(Node::is_element).count() == 1)
            .then(|| said(one).map(|iban| iban_schoon(&iban)))
            .flatten()
    };
    let count = |name: &str| {
        xml.descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == name)
            .count()
    };
    // Holds one element and no other: no second amount beside the amount, no direct debit beside the payment order.
    let alone = |node: &Node<'_, '_>| node.children().filter(Node::is_element).count() == 1;
    let whole = Some(xml.root_element())
        .filter(alone)
        .and_then(|root| only(root, as_is.order))
        .ok_or_else(onleesbaar)?;
    let batches = within(whole, "PmtInf");
    if batches.is_empty() {
        return Err(onleesbaar());
    }
    let mut in_file: BTreeMap<String, i64> = BTreeMap::new();
    let mut read = 0;
    for batch in &batches {
        let from = account(*batch, as_is.own).ok_or_else(onleesbaar)?;
        if from != eigen {
            return Err(format!(
                "{} {from}, en niet {} {eigen}",
                as_is.moves, as_is.side
            ));
        }
        for one in within(*batch, as_is.one) {
            let to = account(one, as_is.other).ok_or_else(onleesbaar)?;
            let amount = match order {
                Order::Pay => only(one, "Amt")
                    .filter(alone)
                    .and_then(|amt| only(amt, "InstdAmt")),
                Order::Collect => only(one, "InstdAmt"),
            }
            .ok_or_else(onleesbaar)?;
            if amount.attribute("Ccy") != Some("EUR") {
                return Err("er staat een bedrag in dat niet in euro is".into());
            }
            let cents = said(amount)
                .and_then(|text| crate::cents::of(&json!(text.trim())))
                .ok_or_else(onleesbaar)?;
            // It would take away from another payment to the same IBAN, and the sum would still be right.
            if cents <= 0 {
                return Err(format!(
                    "er staat een bedrag van € {} {} {to} in",
                    crate::statement::euro(cents),
                    as_is.towards
                ));
            }
            let sum = in_file.entry(to).or_default();
            *sum = sum.checked_add(cents).ok_or_else(onleesbaar)?;
            read += 1;
        }
    }
    // What a mandate was before it changed is told beside a debit, with the account it was of. Nothing is collected from there.
    let before = xml
        .descendants()
        .filter(|n| order == Order::Collect && n.tag_name().name() == "IBAN")
        .filter(|n| {
            n.ancestors()
                .any(|over| over.tag_name().name() == "AmdmntInfDtls")
        })
        .count();
    // Nothing outside those places is a payment, a batch or an account: no account for the costs either.
    if read != count(as_is.one)
        || read != count(as_is.other)
        || read != count("InstdAmt")
        || batches.len() != count("PmtInf")
        || batches.len() != count(as_is.own)
        || batches.len() + read + before != count("IBAN")
    {
        return Err(onleesbaar());
    }
    if let Some(contract) = contract {
        // On the batch or on each order in it, of every batch, and always the same. Only there: what a mandate was before has one too.
        let has = |debit: &Node<'_, '_>| {
            let order = only(*debit, "DrctDbtTx");
            order.is_some_and(|order| only(order, "CdtrSchmeId").is_some())
        };
        let covered = |batch: &Node<'_, '_>| {
            only(*batch, "CdtrSchmeId").is_some() || within(*batch, as_is.one).iter().all(has)
        };
        if !batches.iter().all(covered) {
            return Err("niet bij elke incasso staat het incassocontract".into());
        }
        let ids: Vec<Option<String>> = xml
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "CdtrSchmeId")
            .map(|scheme| {
                let way = ["Id", "PrvtId", "Othr", "Id"];
                let id = way.iter().try_fold(scheme, |node, name| only(node, name))?;
                said(id).map(|id| iban_schoon(&id))
            })
            .collect();
        let is = Some(iban_schoon(contract));
        if ids.is_empty() || ids.iter().any(|id| id.is_none()) {
            return Err(onleesbaar());
        }
        if let Some(other) = ids.into_iter().find(|id| *id != is).flatten() {
            return Err(format!(
                "het incassocontract is {}, en niet {contract}",
                theirs(other)
            ));
        }
    }
    let mut asked: BTreeMap<String, i64> = BTreeMap::new();
    for one in payments {
        *asked.entry(one.iban.clone()).or_default() += one.cents;
    }
    let euro = crate::statement::euro;
    let mut wrong: Vec<String> = Vec::new();
    for (iban, cents) in &asked {
        match in_file.get(iban) {
            Some(found) if found == cents => {}
            Some(found) => wrong.push(format!(
                "{} {iban} gaat € {} in plaats van € {}",
                as_is.towards,
                euro(*found),
                euro(*cents)
            )),
            None => wrong.push(format!(
                "{} van € {} {} {iban} staat er niet in",
                as_is.what,
                euro(*cents),
                as_is.towards
            )),
        }
    }
    for (iban, cents) in &in_file {
        if !asked.contains_key(iban) {
            wrong.push(format!(
                "er staat {} van € {} {} {iban} in, die er niet hoort",
                as_is.a_what,
                euro(*cents),
                as_is.towards
            ));
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "NL20INGB0001234567";
    const EIK: &str = "NL91ABNA0417164300";
    const OOST: &str = "NL02ABNA0123456789";
    const CONTRACT: &str = "NL00ZZZ123456780000";

    fn debit(iban: &str, amount: &str, more: &str) -> String {
        format!(
            "<DrctDbtTxInf><InstdAmt Ccy=\"EUR\">{amount}</InstdAmt><DrctDbtTx><MndtRltdInf><MndtId>M1</MndtId>{more}</MndtRltdInf></DrctDbtTx><DbtrAcct><Id><IBAN>{iban}</IBAN></Id></DbtrAcct></DrctDbtTxInf>"
        )
    }

    fn batch(day: &str, debits: &str) -> String {
        format!(
            "<PmtInf><ReqdColltnDt>{day}</ReqdColltnDt><CdtrAcct><Id><IBAN>{OWN}</IBAN></Id></CdtrAcct><CdtrSchmeId><Id><PrvtId><Othr><Id>{CONTRACT}</Id></Othr></PrvtId></Id></CdtrSchmeId>{debits}</PmtInf>"
        )
    }

    fn file(batches: &str) -> String {
        format!("<Document><CstmrDrctDbtInitn><GrpHdr/>{batches}</CstmrDrctDbtInitn></Document>")
    }

    fn collects(file: &str, asked: &[(&str, i64)]) -> Result<(), String> {
        let asked: Vec<Payment> = asked
            .iter()
            .map(|(iban, cents)| Payment {
                iban: (*iban).to_owned(),
                cents: *cents,
            })
            .collect();
        holds(file.as_bytes(), Order::Collect, OWN, Some(CONTRACT), &asked)
    }

    #[test]
    fn a_direct_debit_is_right_however_it_is_put_together() {
        let day = "2026-12-30";
        let asked = [(EIK, 12_100), (OOST, 6_050)];
        // In two batches, as a first and a later debit are.
        let two = batch(day, &debit(EIK, "121.00", "")) + &batch(day, &debit(OOST, "60.50", ""));
        assert_eq!(collects(&file(&two), &asked), Ok(()));
        // Two invoices of one relatie as one.
        let one = batch(day, &(debit(EIK, "121.00", "") + &debit(OOST, "60.50", "")));
        let apart = [(EIK, 10_000), (EIK, 2_100), (OOST, 6_050)];
        assert_eq!(collects(&file(&one), &apart), Ok(()));
        // The mandate was of another account before. That one is told, and nothing is collected from it.
        let moved = "<AmdmntInd>true</AmdmntInd><AmdmntInfDtls><OrgnlDbtrAcct><Id><IBAN>NL39RABO0300065264</IBAN></Id></OrgnlDbtrAcct></AmdmntInfDtls>";
        let changed = batch(day, &debit(EIK, "121.00", moved));
        assert_eq!(collects(&file(&changed), &asked[..1]), Ok(()));
        let from_there = changed.replace(EIK, "NL39RABO0300065264");
        assert!(collects(&file(&from_there), &asked[..1]).is_err());
    }

    #[test]
    fn each_batch_has_the_contract() {
        let day = "2026-12-30";
        let asked = [(EIK, 12_100), (OOST, 6_050)];
        let scheme = format!(
            "<CdtrSchmeId><Id><PrvtId><Othr><Id>{CONTRACT}</Id></Othr></PrvtId></Id></CdtrSchmeId>"
        );
        let first = batch(day, &debit(EIK, "121.00", ""));
        let second = batch(day, &debit(OOST, "60.50", ""));
        let without = second.replace(&scheme, "");
        let said = collects(&file(&(first.clone() + &without)), &asked).unwrap_err();
        assert!(said.contains("niet bij elke incasso"), "{said}");
        // On the debit itself instead of on its batch.
        let there = without.replace("</MndtRltdInf>", &format!("</MndtRltdInf>{scheme}"));
        assert_eq!(collects(&file(&(first.clone() + &there)), &asked), Ok(()));
        // Somewhere it says nothing of who collects.
        let elsewhere = without.replace("<MndtId>", &format!("{scheme}<MndtId>"));
        let said = collects(&file(&(first + &elsewhere)), &asked).unwrap_err();
        assert!(said.contains("niet bij elke incasso"), "{said}");
    }

    #[test]
    fn a_direct_debit_of_anything_else_is_wrong() {
        let day = "2026-12-30";
        let right = debit(EIK, "121.00", "");
        let asked = [(EIK, 12_100)];
        for (debits, why) in [
            (right.replace("EUR", "USD"), "niet in euro"),
            // They come to the right sum together.
            (
                debit(EIK, "122.00", "") + &debit(EIK, "-1.00", ""),
                "een bedrag van € -1,00",
            ),
            (
                debit(EIK, "121.00", "<X><IBAN>NL1</IBAN></X>"),
                "niet lezen",
            ),
            (right.clone() + &debit(OOST, "0.01", ""), OOST),
        ] {
            let said = collects(&file(&batch(day, &debits)), &asked).unwrap_err();
            assert!(said.contains(why), "{why}: {said}");
        }
        assert_eq!(collects(&file(&batch(day, &right)), &asked), Ok(()));
    }

    #[test]
    fn says_on_which_other_days_it_collects() {
        let days = |batches: &str| other_days(file(batches).as_bytes(), "2026-12-30");
        let right = batch("2026-12-30", "");
        assert_eq!(days(&right), Some(vec![]));
        assert_eq!(
            days(&(right + &batch("2027-01-02", ""))),
            Some(vec!["2027-01-02".to_owned()])
        );
        assert_eq!(days("<PmtInf/>"), None);
        assert_eq!(days(&(batch("2026-12-30", "") + "<PmtInf/>")), None);
        // A zone behind the day is the same day.
        assert_eq!(days(&batch("2026-12-30+01:00", "")), Some(vec![]));
        assert_eq!(
            days(&batch("2026-12-31Z", "")),
            Some(vec!["2026-12-31".to_owned()])
        );
        // Two days in one batch and none in the other come to as many as there are batches.
        let day = "<ReqdColltnDt>2026-12-30</ReqdColltnDt>";
        let (two, none) = (
            batch("2026-12-30", "").replace(day, &day.repeat(2)),
            batch("2026-12-30", "").replace(day, ""),
        );
        assert_eq!(days(&(two + &none)), None);
        // Another day beside the batches is of none of them.
        let beside = batch("2026-12-30", "") + "<ReqdColltnDt>2027-01-02</ReqdColltnDt>";
        assert_eq!(days(&beside), None);
        assert_eq!(other_days(b"no file", "2026-12-30"), None);
    }

    #[test]
    fn the_account_of_a_debit_is_known_or_not() {
        let of = |own: &str, relatie: &str| {
            debited(&json!({"rekening": own}), &json!({"iban": relatie}))
        };
        assert_eq!(of("", EIK), Debited::From(EIK.into()));
        assert_eq!(of(EIK, ""), Debited::From(EIK.into()));
        assert_eq!(of("nl91 abna 0417 1643 00", EIK), Debited::From(EIK.into()));
        assert_eq!(
            of(OOST, EIK),
            Debited::Either {
                own: OOST.into(),
                relatie: EIK.into()
            }
        );
        assert_eq!(of(" ", ""), Debited::Unknown);
        // Of a mutatie it is the number of a ledger.
        assert_eq!(
            debited(&json!({"rekening": 1300}), &json!({"iban": EIK})),
            Debited::From(EIK.into())
        );
    }
}
