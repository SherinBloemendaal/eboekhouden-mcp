//! The files e-Boekhouden makes for the bank, held against what the user said yes to. The program that makes them gets no list and gives none
//! back, so what is in the file is the only word of what will be moved.

use serde_json::json;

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
    use roxmltree::Node;
    use std::collections::BTreeMap;
    let onleesbaar = || "EB MCP kan het bestand niet lezen om het na te kijken".to_owned();
    // An IBAN and an amount are plain ASCII in any encoding of a name beside them.
    let text = String::from_utf8_lossy(bytes);
    let xml = roxmltree::Document::parse(text.trim_start_matches('\u{feff}'))
        .map_err(|_| onleesbaar())?;
    // Every element with this name directly in another one, whatever its namespace is called.
    fn within<'a, 'x>(node: Node<'a, 'x>, name: &'static str) -> Vec<Node<'a, 'x>> {
        node.children()
            .filter(|n| n.is_element() && n.tag_name().name() == name)
            .collect()
    }
    // The only one, or none.
    fn only<'a, 'x>(node: Node<'a, 'x>, name: &'static str) -> Option<Node<'a, 'x>> {
        match within(node, name).as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }
    // What an element says, when it holds nothing but text.
    fn said(node: Node<'_, '_>) -> Option<String> {
        node.children()
            .all(|n| n.is_text())
            .then(|| node.children().filter_map(|n| n.text()).collect())
    }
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
    // Nothing outside those places is a payment, a batch or an account: no account for the costs either.
    if read != count(as_is.one)
        || read != count(as_is.other)
        || read != count("InstdAmt")
        || batches.len() != count("PmtInf")
        || batches.len() != count(as_is.own)
        || batches.len() + read != count("IBAN")
    {
        return Err(onleesbaar());
    }
    if let Some(contract) = contract {
        // On the batch or on each order in it, and always the same.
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
