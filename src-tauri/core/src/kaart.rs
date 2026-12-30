//! Cards in the chat: a proposal, an invoice, a booking or a list of bank lines, drawn as what it is by an app that shows MCP Apps (the
//! extension `io.modelcontextprotocol/ui`).
//!
//! One page draws them all (`kaart/kaart.html`). It gets blocks of words (`kaart/FORM.md`) and makes nothing itself: every word and every
//! amount in it comes from here, amounts out of whole cents. What a proposal says comes from the same JSON that Gideon gets
//! (`owner::shapes`), so both say the same.
//!
//! A card only shows. Its button puts one fixed sentence of this file in the chat, and that is no yes: the question comes after it, as it
//! always does. What somebody else wrote stands inside the sheet, or beside a label of ours, and never in that sentence.

use std::borrow::Cow;

use serde_json::{Value, json};

use crate::readable;
use crate::statement::euro;

/// The extension an app names when it can show the page.
pub const EXTENSION: &str = "io.modelcontextprotocol/ui";
pub const MIME: &str = "text/html;profile=mcp-app";
pub const URI: &str = "ui://eb-mcp/kaart.html";
/// Where the answer of a tool has the card: under `_meta`, the part that is not for a model.
pub const META: &str = "eb-mcp/kaart";

/// The most bytes a card has, and its text beside it for an app without pages. An app refuses an answer of more than 262,144, and what is
/// around the two comes on top.
const MOST: usize = 120_000;

const MOST_TEXT: usize = 60_000;

/// The most rows of one table or list, and the most cards in one.
const ROWS: usize = 150;
const CARDS: usize = 40;

/// The page as it is written, with two places in its policy open for the hashes of its script and its style.
const SOURCE: &str = include_str!("kaart/kaart.html");

/// What stands between the first `<name>` and `</name>` of the page.
fn inside<'a>(page: &'a str, name: &str) -> &'a str {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    page.find(&open)
        .and_then(|start| {
            let from = start + open.len();
            page[from..].find(&close).map(|end| &page[from..from + end])
        })
        .unwrap_or_default()
}

/// The hash a Content Security Policy names a piece of script or style by.
fn csp_hash(text: &str) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    base64::engine::general_purpose::STANDARD.encode(Sha256::digest(text.as_bytes()))
}

/// The page as an app gets it: one file that loads nothing, and runs only the script and the style its own policy names.
pub fn page() -> &'static str {
    static PAGE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        SOURCE
            .replace("__SCRIPT_HASH__", &csp_hash(inside(SOURCE, "script")))
            .replace("__STYLE_HASH__", &csp_hash(inside(SOURCE, "style")))
    });
    &PAGE
}

fn meta(value: Value) -> rmcp::model::MetaObject {
    match value {
        Value::Object(map) => rmcp::model::MetaObject(map),
        _ => rmcp::model::MetaObject(Default::default()),
    }
}

/// A tool that shows a card. The page may call it as well, to read the same again.
pub fn tool_meta() -> rmcp::model::MetaObject {
    meta(json!({"ui": {"resourceUri": URI, "visibility": ["model", "app"]}}))
}

/// What goes with the page. No `csp` is named, so the app has to keep it from loading or reaching anything at all.
pub fn page_meta() -> rmcp::model::MetaObject {
    meta(json!({"ui": {"prefersBorder": true}}))
}

/// A prefix that something between the app and this server puts before the names of its tools: letters, digits, `_` and `-`, at most 40.
pub fn tool_prefix(text: &str) -> Result<String, String> {
    let prefix = text.trim();
    let fits = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    if prefix.len() <= 40 && prefix.bytes().all(fits) {
        return Ok(prefix.to_owned());
    }
    Err("Wat voor de namen van de tools staat (EB_MCP_TOOL_PREFIX) heeft alleen letters, cijfers, _ en -, en is hoogstens 40 tekens.".into())
}

/// Where a card is shown: what the app calls the tools of this server, and where a change is approved.
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    pub prefix: &'a str,
    /// "EB MCP" or "Gideon", when that is the only place.
    pub approves_in: Option<&'a str>,
}

// ---------------------------------------------------------------------------------------------- words

/// "€ 1.284,29", from whole cents as the shapes write them: "128429". With a true minus.
fn money(cents: &Value) -> Option<String> {
    let cents = cents.as_str()?.parse::<i64>().ok()?;
    Some(amount(cents))
}

fn amount(cents: i64) -> String {
    format!("€ {}", euro(cents).as_str().replace('-', "\u{2212}"))
}

const MONTHS: [&str; 12] = [
    "januari",
    "februari",
    "maart",
    "april",
    "mei",
    "juni",
    "juli",
    "augustus",
    "september",
    "oktober",
    "november",
    "december",
];

/// "17 december 2026", of `YYYY-MM-DD`. Anything else as it is.
fn day(text: &str) -> String {
    let date = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok();
    date.map_or_else(|| text.to_owned(), |date| written(date, true))
}

fn written(date: chrono::NaiveDate, year: bool) -> String {
    use chrono::Datelike;
    let month = MONTHS[date.month0() as usize];
    match year {
        true => format!("{} {month} {}", date.day(), date.year()),
        false => format!("{} {month}", date.day()),
    }
}

/// "30 december 13:31", on the clock of this computer.
fn moment(text: &str) -> Option<String> {
    let at = chrono::DateTime::parse_from_rfc3339(text)
        .ok()?
        .with_timezone(&chrono::Local);
    Some(format!(
        "{} {}",
        written(at.date_naive(), false),
        at.format("%H:%M")
    ))
}

/// "maandag 21 december".
fn weekday(date: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    const DAYS: [&str; 7] = [
        "Maandag",
        "Dinsdag",
        "Woensdag",
        "Donderdag",
        "Vrijdag",
        "Zaterdag",
        "Zondag",
    ];
    let name = DAYS[date.weekday().num_days_from_monday() as usize];
    format!("{name} {}", written(date, false))
}

/// "7010 Inkoop materialen".
fn ledger(one: &Value) -> String {
    let part = |name: &str| one[name].as_str().unwrap_or_default().trim();
    format!("{} {}", part("code"), part("name"))
        .trim()
        .to_owned()
}

/// "21%" of "BTW hoog 21%", and any other name whole: one that is shifted, or of another country, has a percentage in its name as well.
fn vat(name: &str) -> String {
    let small = name.to_lowercase();
    let plain = ["btw hoog ", "btw laag "]
        .iter()
        .find_map(|kind| small.strip_prefix(kind));
    match plain.and_then(|rest| rest.strip_suffix('%')) {
        Some(rate) if !rate.is_empty() && rate.bytes().all(|b| b.is_ascii_digit()) => {
            format!("{rate}%")
        }
        _ if small == "geen btw" || small == "geen" => "geen".into(),
        _ => name.to_owned(),
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} kB", bytes.div_ceil(1024)),
        _ => format!(
            "{},{} MB",
            bytes / 1_048_576,
            bytes % 1_048_576 * 10 / 1_048_576
        ),
    }
}

fn fact(label: &str, value: impl Into<String>) -> Value {
    json!({"label": label, "waarde": value.into()})
}

fn cell(text: impl Into<String>) -> Value {
    json!({"tekst": text.into()})
}

fn note(text: impl Into<String>, read: bool) -> Value {
    json!({"tekst": text.into(), "lezen": read})
}

fn warning(title: &str, text: impl Into<String>, rows: Vec<Value>) -> Value {
    json!({"soort": "let_op", "titel": title, "tekst": text.into(), "rijen": rows})
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn text_of<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value[name]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

// ---------------------------------------------------------------------------------------------- what a card is made of

/// A card while it is made.
#[derive(Default)]
struct Card {
    title: String,
    head: Vec<Value>,
    sheet: Vec<Value>,
    notes: Vec<Value>,
    button: Value,
    said: Value,
}

impl Card {
    fn done(self) -> Value {
        json!({
            "vorm": 1, "titel": self.title, "kop": self.head, "vel": self.sheet, "noten": self.notes, "knop": self.button,
            "melding": self.said,
        })
    }
}

fn seen(card: &Value) -> String {
    crate::proposals::sha256(card.to_string().as_bytes())
}

/// How the page reads the same card again. `gezien` is a word over all that is shown, so that it can tell whether something changed.
pub fn with_again(mut card: Value, place: &Place, tool: &str, arguments: Value) -> Value {
    fit(&mut card);
    if card["gezien"].is_null() {
        card["gezien"] = json!(seen(&card));
    }
    card["opnieuw"] = json!({"tool": format!("{}{tool}", place.prefix), "argumenten": arguments});
    card
}

/// Makes everything in it readable as the windows do, and keeps it below what an app takes: long texts and lists are cut, and it says so.
fn fit(card: &mut Value) {
    fn walk(value: &mut Value, longest: usize, rows: usize, cut: &mut bool) {
        match value {
            Value::String(text) => {
                if let Some((at, _)) = text.char_indices().nth(longest) {
                    text.truncate(at);
                    text.push('…');
                    *cut = true;
                }
            }
            Value::Array(all) => {
                if all.len() > rows {
                    all.truncate(rows);
                    *cut = true;
                }
                all.iter_mut().for_each(|one| walk(one, longest, rows, cut));
            }
            // The sentence for the chat is ours, some 400 characters, and never cut.
            Value::Object(map) => map
                .iter_mut()
                .filter(|(name, _)| *name != "zin")
                .for_each(|(_, one)| walk(one, longest, rows, cut)),
            _ => {}
        }
    }
    fn clean(value: &mut Value) {
        match value {
            Value::String(text) => *text = readable::shown(text),
            Value::Array(all) => all.iter_mut().for_each(clean),
            Value::Object(map) => map.values_mut().for_each(clean),
            _ => {}
        }
    }
    let mut cut = false;
    // Before it is made readable, so that no time goes into what is left out.
    walk(card, 20_000, ROWS, &mut cut);
    clean(card);
    for (longest, rows) in [
        (20_000, ROWS),
        (4_000, ROWS),
        (1_000, 100),
        (300, 60),
        (100, 25),
        (40, 10),
    ] {
        walk(card, longest, rows, &mut cut);
        if card.to_string().len() < MOST {
            break;
        }
    }
    if cut && let Some(notes) = card["noten"].as_array_mut() {
        notes.insert(
            0,
            note(
                "Dit is niet alles: een deel is te lang voor deze kaart en staat er niet bij.",
                true,
            ),
        );
    }
}

// ---------------------------------------------------------------------------------------------- a proposal

/// What is done, in our words, by what the shapes say. Never what somebody else chose.
struct Doing {
    what: Cow<'static, str>,
    button: &'static str,
    after: &'static str,
}

/// Of a payment what e-Boekhouden calls it, and what is done: by the name it has in a list (`write::Soort::in_a_list`, and with how many in
/// `write::booking_facts`), and by the one of e-Boekhouden, that a proposal of before still has. A number is all it takes over.
fn payment(what: &str) -> Option<(&'static str, Cow<'static, str>)> {
    const PAID: &str = "Factuurbetaling verstuurd";
    const RECEIVED: &str = "Factuurbetaling ontvangen";
    let many = |start: &str, end: &str| {
        let number = what.strip_prefix(start)?.strip_suffix(end)?;
        number.parse::<u16>().ok().filter(|number| *number > 1)
    };
    match what {
        PAID | "Betaalde factuur" => Some((PAID, "Betaalde factuur boeken".into())),
        RECEIVED | "Betaling van een klant" => {
            Some((RECEIVED, "Betaling van een klant boeken".into()))
        }
        _ => many("", " betaalde facturen")
            .map(|number| (PAID, format!("{number} betaalde facturen boeken").into()))
            .or_else(|| {
                many("Betaling van ", " klanten").map(|number| {
                    let what = format!("Betaling van {number} klanten boeken");
                    (RECEIVED, what.into())
                })
            }),
    }
}

fn doing(one: &Value) -> Doing {
    let (what, button, after) = match (
        one["right"].as_str(),
        one["what"].as_str().unwrap_or_default(),
    ) {
        _ if one["mail"].is_object() => (
            "Factuur mailen".into(),
            "Versturen in de chat",
            "gaat de mail weg",
        ),
        (Some("send"), _) => (
            "Iets versturen vanuit e-Boekhouden".into(),
            "Versturen in de chat",
            "gaat het weg",
        ),
        (Some("remove"), _) => (
            "Iets verwijderen in e-Boekhouden".into(),
            "Verwijderen in de chat",
            "wordt het verwijderd",
        ),
        (Some("heavy"), _) => (
            "Een ingrijpende wijziging".into(),
            "Uitvoeren in de chat",
            "wordt het uitgevoerd",
        ),
        (_, what) if one["booking"].is_object() => {
            let ours = match what {
                "Factuur ontvangen" => "Inkoopfactuur boeken",
                "Factuur verstuurd" => "Verkoopfactuur boeken",
                "Geld ontvangen" => "Ontvangen geld boeken",
                "Geld uitgegeven" => "Uitgave boeken",
                "Memoriaal" => "Memoriaal boeken",
                other if other.starts_with("Mutatie ") => "Een boeking wijzigen",
                _ => "Boeken",
            };
            // Below zero it goes the other way, and only the name of e-Boekhouden is true of it.
            let goes_back = list(&one["booking"]["payments"]).iter().any(|paid| {
                paid["amount"]
                    .as_str()
                    .is_some_and(|amount| amount.starts_with('-'))
            });
            let what = match payment(what) {
                Some((soort, _)) if goes_back => format!("{soort} boeken").into(),
                Some((_, what)) => what,
                None => ours.into(),
            };
            (what, "Boeken in de chat", "wordt er geboekt")
        }
        _ => (
            "Een wijziging in e-Boekhouden".into(),
            "Uitvoeren in de chat",
            "wordt het uitgevoerd",
        ),
    };
    Doing {
        what,
        button,
        after,
    }
}

/// How it stands, behind its number.
fn standing(one: &Value) -> String {
    let version = one["version"].as_u64().filter(|version| *version > 1);
    let version = version.map_or_else(String::new, |version| format!(", versie {version}"));
    let ended = one["ended_at"]
        .as_str()
        .and_then(moment)
        .map_or_else(String::new, |at| format!(" op {at}"));
    let is = match one["state"].as_str().unwrap_or_default() {
        "waiting" => match one["expires_at"].as_str().and_then(moment) {
            Some(until) => format!("wacht op je akkoord, tot {until}"),
            None => "wacht op je akkoord".into(),
        },
        "running" => "goedgekeurd, EB MCP is ermee bezig".into(),
        "done" => format!("uitgevoerd{ended}"),
        "failed" => format!("mislukt{ended}"),
        "unknown" => "niet bekend of het is uitgevoerd".into(),
        "refused" => format!("geweigerd{ended}"),
        "lapsed" => format!("vervallen{ended}"),
        "withdrawn" => format!("ingetrokken door de AI-client{ended}"),
        "returned" => format!("teruggestuurd met een opmerking{ended}"),
        _ => "onbekend".into(),
    };
    format!("{}{version}, {is}", one["id"].as_str().unwrap_or_default())
}

/// Our own words of a line, which begin small there, as they begin a sentence.
fn sentence_of(text: &str) -> String {
    let mut all = text.chars();
    all.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(all).collect()
    })
}

/// Without the marks around what somebody else wrote.
fn bare(text: &str) -> String {
    text.replace(['\u{ab}', '\u{bb}'], "")
}

/// One proposal, as `owner::shapes::proposal` gives it.
pub fn voorstel(one: &Value, place: &Place) -> Value {
    let mut card = drawn(one, place);
    // What was booked before stands beside the proposal and can come later: it makes it no other one.
    let mut alone = one.clone();
    if let Some(alone) = alone.as_object_mut() {
        alone.insert("before".into(), Value::Null);
    }
    let mut alone = drawn(&alone, place);
    fit(&mut alone);
    card["gezien"] = json!(seen(&alone));
    card
}

fn drawn(one: &Value, place: &Place) -> Value {
    let doing = doing(one);
    let mut card = Card {
        title: format!("Voorstel {}", one["id"].as_str().unwrap_or_default()),
        ..Card::default()
    };
    card.head.push(fact(
        "Bedrijf",
        one["company"]["name"].as_str().unwrap_or_default(),
    ));
    card.head.push(fact("Voorstel", standing(one)));
    let for_good = one["for_good"] == true;
    let back = match for_good {
        true => "Dit is niet terug te draaien.",
        false => "Dit is later nog te wijzigen.",
    };
    // One that cannot be read any more, or whose contents went by their age: then nothing is said of what it does.
    let empty =
        !one["booking"].is_object() && !one["mail"].is_object() && list(&one["words"]).is_empty();
    match empty {
        true => card
            .sheet
            .push(json!({"soort": "tekst", "tekst": one["what"]})),
        false => card
            .head
            .push(fact("Wat", format!("{}. {back}", doing.what))),
    }
    stopped(one, &mut card);
    for warns in list(&one["warnings"]) {
        card.sheet.push(warning(
            "Let op",
            sentence_of(warns["text"].as_str().unwrap_or_default()),
            Vec::new(),
        ));
    }
    if one["mail"].is_object() {
        mail(&one["mail"], one, &mut card);
    } else if one["booking"].is_object() {
        booking(&one["booking"], one, &mut card);
    } else if !empty {
        let (about, what) = (text_of(one, "about"), text_of(one, "what"));
        let under: Vec<&str> = what
            .into_iter()
            .filter(|what| Some(bare(what)) != about.map(bare))
            .collect();
        card.sheet.push(json!({
            "soort": "boven", "titel": about.or(what), "onder": under, "rechts": money(&one["total"]),
        }));
    }
    words(one, &mut card);
    if let Some(paper) = one["paper"].as_object() {
        let (name, bytes) = (
            paper["name"].as_str().unwrap_or_default(),
            paper["bytes"].as_u64().unwrap_or(0),
        );
        let then = match one["booking"].is_object() {
            true => " Komt na de boeking in het digitaal archief.",
            false => " Gaat mee met dit voorstel.",
        };
        card.sheet
            .push(json!({"soort": "bestand", "tekst": format!("{name}, {}.{then}", size(bytes))}));
    }
    before(&one["before"], &one["booking"], &mut card);
    if one["mail"].is_object() {
        card.notes.push(note("De factuur is hier getekend uit de gegevens van e-Boekhouden. De ontvanger krijgt de pdf met jullie eigen opmaak.", false));
    }
    answer(one, &doing, place, &mut card);
    card.done()
}

/// What came of it since it was shown: at the top of the sheet, with what it was and what it is.
fn stopped(one: &Value, card: &mut Card) {
    let stopped = &one["stopped"];
    let Some(why) = stopped["why"].as_str() else {
        return;
    };
    let rows: Vec<Value> = list(&stopped["differs"])
        .iter()
        .map(|differs| {
            let value = |name: &str| match differs["amounts"] == true {
                true => money(&differs[name]),
                false => differs[name].as_str().map(str::to_owned),
            };
            let label = differs["label"].as_str().unwrap_or_default();
            match differs["text"].as_str() {
                Some(text) => fact(label, text),
                None => json!({"label": label, "was": value("was"), "waarde": value("now").unwrap_or_else(|| "er niet meer".into())}),
            }
        })
        .collect();
    let after = match stopped["after_yes"] == true {
        true => "Na je akkoord keek EB MCP het na, en er is niets gewijzigd of verstuurd. ",
        false => "",
    };
    let is_before = stopped["shows"] == "before";
    card.sheet.push(match why {
        "already_booked" => {
            let booked = &stopped["mutation"];
            let number = booked["number"].as_u64().map_or_else(String::new, |number| format!(" met mutatie {number}"));
            let on = text_of(booked, "day").map_or_else(String::new, |at| format!(" van {}", day(at)));
            let total = money(&booked["total"]).map_or_else(String::new, |total| format!(", {total}"));
            warning("Al geboekt", format!("{after}Deze bankregel is al geboekt{number}{on}{total}. Dit voorstel kan niet meer worden uitgevoerd."), rows)
        }
        "gone" => warning("Niet meer te boeken", format!("{after}De bankregel van dit voorstel staat niet meer bij de onverwerkte bankregels. Hieronder staat hoe het was."), rows),
        _ if is_before => warning("Niet opnieuw te maken", format!("{after}In e-Boekhouden is iets veranderd waardoor dit zo niet meer kan. Hieronder staat hoe het was."), rows),
        _ => warning("Intussen veranderd", format!("{after}In e-Boekhouden is dit nu anders dan wat je eerder zag. Hieronder staat hoe het nu is."), rows),
    });
}

/// The top of a booking, its lines or payments, and what they come to.
fn booking(booking: &Value, one: &Value, card: &mut Card) {
    let relation = text_of(&booking["relation"], "name");
    let bank = &booking["bank"];
    let title = relation
        .or_else(|| text_of(one, "about"))
        .or_else(|| text_of(booking, "text"))
        .unwrap_or("Boeking");
    let mut under = Vec::new();
    let on = text_of(booking, "day").map(day).unwrap_or_default();
    under.push(
        match (text_of(booking, "invoice"), booking["term_days"].as_u64()) {
            (Some(invoice), Some(days)) => {
                format!("Factuur {invoice} van {on}, betalen binnen {days} dagen")
            }
            (Some(invoice), None) => format!("Factuur {invoice} van {on}"),
            (None, Some(days)) => format!("Van {on}, betalen binnen {days} dagen"),
            (None, None) => format!("Van {on}"),
        },
    );
    // Two relaties can have one name. Each payment has its own.
    if list(&booking["payments"]).is_empty()
        && let Some(id) = text_of(&booking["relation"], "id")
    {
        under.push(format!("Relatie {id}"));
    }
    under.extend(
        text_of(one, "what")
            .filter(|what| what.starts_with("Mutatie "))
            .map(str::to_owned),
    );
    under.extend(
        text_of(booking, "text")
            .filter(|text| *text != title)
            .map(str::to_owned),
    );
    let total = money(&one["total"]);
    card.sheet
        .push(json!({"soort": "boven", "titel": title, "onder": under, "rechts": total}));
    if bank.is_object() {
        let at = text_of(bank, "day").map(day).unwrap_or_default();
        let mut rows = vec![fact("Van", at)];
        rows.extend(money(&bank["amount"]).map(|amount| fact("Bedrag", amount)));
        rows.push(fact(
            "Omschrijving",
            bank["text"].as_str().unwrap_or_default(),
        ));
        card.sheet
            .push(json!({"soort": "feiten", "titel": "Verwerkt deze bankregel", "rijen": rows}));
    }
    let account = ledger(&booking["account"]);
    let (lines, payments) = (list(&booking["lines"]), list(&booking["payments"]));
    let mut foot = Vec::new();
    let mut row = |label: String, amount: Option<String>, bold: bool, columns: usize| {
        if let Some(amount) = amount {
            let mut cells = vec![cell(label)];
            cells.extend((2..columns).map(|_| cell("")));
            cells.push(cell(amount));
            foot.push(json!({"cellen": cells, "vet": bold}));
        }
    };
    if payments.is_empty() {
        let (without, with) = sums(
            lines,
            booking["with_vat"] == true,
            &booking["vat"],
            &one["total"],
        );
        let has_vat = lines
            .iter()
            .any(|line| vat(line["vat"].as_str().unwrap_or_default()) != "geen");
        if has_vat {
            row("Excl. btw".into(), without, false, 3);
            row("Btw".into(), money(&booking["vat"]), false, 3);
        }
        row(format!("Totaal op {account}"), with, true, 3);
        if has_vat && booking["vat"].is_null() {
            card.notes.push(note("De btw rekent e-Boekhouden uit. Dat bedrag is hier niet zeker, en staat er daarom niet bij.", false));
        }
        let amount = if booking["with_vat"] == true {
            "Bedrag incl. btw"
        } else {
            "Bedrag"
        };
        let rows: Vec<Value> = lines
            .iter()
            .map(|line| {
                let mut first = cell(ledger(&line["ledger"]));
                first["klein"] = line["text"].clone();
                json!({"cellen": [first, cell(vat(line["vat"].as_str().unwrap_or_default())), cell(money(&line["amount"]).unwrap_or_default())]})
            })
            .collect();
        card.sheet.push(json!({
            "soort": "tabel",
            "kolommen": [{"naam": "Grootboek"}, {"naam": "Btw"}, {"naam": amount, "rechts": true}],
            "rijen": rows, "voet": foot,
        }));
    } else {
        row(format!("Totaal op {account}"), total, true, 2);
        let rows: Vec<Value> = payments
            .iter()
            .map(|payment| {
                let relation = &payment["relation"];
                let mut first = cell(text_of(relation, "name").unwrap_or("Onbekende relatie"));
                // Two relaties can have one name.
                let number =
                    text_of(relation, "id").map_or_else(String::new, |id| format!("Relatie {id}"));
                first["klein"] = json!(match text_of(payment, "invoice") {
                    Some(invoice) => format!("Factuur {invoice}, {}", number.to_lowercase()),
                    None => number,
                });
                json!({"cellen": [first, cell(money(&payment["amount"]).unwrap_or_default())]})
            })
            .collect();
        card.sheet.push(json!({
            "soort": "tabel", "kolommen": [{"naam": "Betaalt"}, {"naam": "Bedrag", "rechts": true}], "rijen": rows, "voet": foot,
        }));
    }
}

/// What the lines come to without and with btw, each only when it is known for certain.
fn sums(
    lines: &[Value],
    with_vat: bool,
    vat: &Value,
    total: &Value,
) -> (Option<String>, Option<String>) {
    let cents = |value: &Value| value.as_str().and_then(|cents| cents.parse::<i64>().ok());
    let sum = lines
        .iter()
        .try_fold(0i64, |sum, line| sum.checked_add(cents(&line["amount"])?));
    let without = match with_vat {
        true => cents(total)
            .zip(cents(vat))
            .and_then(|(total, vat)| total.checked_sub(vat)),
        false => sum,
    };
    (without.map(amount), money(total))
}

/// A mail with its invoice: who it goes to in the rows of ours, the message and the invoice in the sheet.
fn mail(mail: &Value, one: &Value, card: &mut Card) {
    let address = |who: &Value| {
        let to = who["address"].as_str().unwrap_or_default();
        text_of(who, "name").map_or_else(|| to.to_owned(), |name| format!("{to} ({name})"))
    };
    for (label, name) in [("Van", "from"), ("Aan", "to"), ("Cc", "cc"), ("Bcc", "bcc")] {
        if mail[name].is_object() {
            card.head.push(fact(label, address(&mail[name])));
        }
    }
    let mut subject = fact("Onderwerp", mail["subject"].as_str().unwrap_or_default());
    subject["vet"] = json!(true);
    card.head.push(subject);
    card.sheet
        .push(json!({"soort": "brief", "tekst": mail["text"]}));
    // The file has its own place, below.
    let notes: Vec<Value> = list(&mail["notes"])
        .iter()
        .filter(|one| one["label"] != FILE)
        .map(|one| {
            fact(
                one["label"].as_str().unwrap_or_default(),
                one["value"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    if !notes.is_empty() {
        card.sheet
            .push(json!({"soort": "feiten", "titel": "In deze mail", "rijen": notes}));
    }
    // In the words of the tool: they say whether an UBL goes along.
    let files = list(&one["words"])
        .iter()
        .filter(|line| line["label"] == FILE);
    card.sheet.extend(files.map(|line| json!({"soort": "bestand", "tekst": sentence_of(&bare(line["value"].as_str().unwrap_or_default()))})));
    let (paper, adds_up) = paper(
        &mail["invoice"],
        text_of(one, "about"),
        text_of(&mail["from"], "name"),
    );
    card.sheet.push(paper);
    card.notes.extend((!adds_up).then(does_not_add_up));
    card.notes.push(note(
        "Dit verstuurt een echte e-mail en is niet terug te draaien.",
        true,
    ));
}

/// The label of what goes along with a mail.
const FILE: &str = "Bijlage";

fn does_not_add_up() -> Value {
    note(
        "Aantal keer prijs komt hier niet uit op het totaal, bijvoorbeeld door een korting. In de pdf staat het precies.",
        true,
    )
}

/// An invoice as a sheet of paper, from `facts::Invoice`, and whether its lines come to its total as far as can be told here.
fn paper(invoice: &Value, to: Option<&str>, from: Option<&str>) -> (Value, bool) {
    let cents = |value: &Value| value.as_str().and_then(|cents| cents.parse::<i64>().ok());
    let with_vat = invoice["with_vat"] == true;
    let mut facts = Vec::new();
    facts.extend(to.map(|to| fact("Voor", to)));
    if let Some(on) = text_of(invoice, "day") {
        facts.push(fact("Datum", day(on)));
        let date = chrono::NaiveDate::parse_from_str(on, "%Y-%m-%d").ok();
        let last = date.zip(invoice["term_days"].as_u64());
        let last = last.and_then(|(date, days)| date.checked_add_days(chrono::Days::new(days)));
        facts.extend(last.map(|last| fact("Betalen voor", written(last, true))));
    }
    // A discount can be in between, and a part of a cent: only what is whole and comes to the total is said.
    let lines = list(&invoice["lines"]);
    let of: Vec<Option<i64>> = lines
        .iter()
        .map(|line| times(line["quantity"].as_str()?, cents(&line["price"])?))
        .collect();
    let sum: Option<i64> = of
        .iter()
        .try_fold(0i64, |sum, one| sum.checked_add((*one)?));
    let names: Vec<String> = lines
        .iter()
        .map(|line| vat(line["vat"].as_str().unwrap_or_default()))
        .collect();
    let total = cents(&invoice["total"]);
    // Each rate that is known by its name. The btw is what `vat_on` is sure of, whatever way e-Boekhouden rounds.
    let rates: Option<Vec<(i64, i64)>> = of
        .iter()
        .zip(&names)
        .map(|(of, name)| {
            let rate = match name.as_str() {
                "geen" => 0,
                name => name.strip_suffix('%')?.parse().ok()?,
            };
            Some(((*of)?, rate))
        })
        .collect();
    let with_btw = |sum: i64| sum.checked_add(crate::facts::vat_on(rates.as_deref()?)?);
    let comes_to = match with_vat {
        true => sum,
        false => sum.and_then(with_btw),
    };
    let holds = comes_to.is_some() && comes_to == total;
    let mut sums = Vec::new();
    if let (true, false, Some(sum), Some(total)) = (holds, with_vat, sum, total) {
        sums.push(fact("Excl. btw", amount(sum)));
        if total != sum {
            let one_rate = names.iter().all(|name| *name == names[0]);
            let label = if one_rate {
                format!("Btw {}", names[0])
            } else {
                "Btw".to_owned()
            };
            sums.push(fact(&label, amount(total - sum)));
        }
    }
    sums.extend(
        total.map(|total| json!({"label": "Totaal", "waarde": amount(total), "vet": true})),
    );
    let rows: Vec<Value> = lines
        .iter()
        .zip(of.iter().zip(&names))
        .map(|(line, (of, name))| {
            let of = of.filter(|_| holds).map(amount).unwrap_or_default();
            json!({"cellen": [
                cell(line["text"].as_str().unwrap_or_default()),
                cell(line["quantity"].as_str().unwrap_or_default().replace('.', ",")),
                cell(money(&line["price"]).unwrap_or_default()),
                cell(name.as_str()),
                cell(of),
            ]})
        })
        .collect();
    let price = if with_vat { "Prijs incl. btw" } else { "Prijs" };
    let mut columns = json!([
        {"naam": "Omschrijving"}, {"naam": "Aantal", "rechts": true}, {"naam": price, "rechts": true}, {"naam": "Btw", "rechts": true},
        {"naam": "Bedrag", "rechts": true}
    ]);
    let mut rows = json!(rows);
    if !holds {
        // Not known: then there is no such column at all.
        columns.as_array_mut().map(Vec::pop);
        for row in rows.as_array_mut().into_iter().flatten() {
            row["cellen"].as_array_mut().map(Vec::pop);
        }
    }
    let number = text_of(invoice, "number").map_or_else(
        || "Factuur zonder nummer".to_owned(),
        |number| format!("Factuur {number}"),
    );
    let paper = json!({
        "soort": "papier", "titel": number, "van": from, "feiten": facts,
        "tabel": {"kolommen": columns, "rijen": rows}, "som": sums, "onder": [],
    });
    (paper, comes_to.is_none() || total.is_none() || holds)
}

/// A quantity as e-Boekhouden has it ("1.5") times whole cents, when that is a whole number of cents.
fn times(quantity: &str, cents: i64) -> Option<i64> {
    let (minus, digits) = quantity
        .strip_prefix('-')
        .map_or((1, quantity), |rest| (-1, rest));
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty()
        || part.len() > 6
        || !whole
            .bytes()
            .chain(part.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let scale = 10i64.checked_pow(u32::try_from(part.len()).ok()?)?;
    let quantity: i64 = format!("{whole}{part}").parse().ok()?;
    let product = quantity.checked_mul(cents)?;
    (product % scale == 0).then(|| minus * product / scale)
}

/// What a line of the words is when the card shows all of it: as the tool writes it (`Mutatie::lines` in write.rs, `factuur_mailen`).
/// `None` for a line of which the card has nothing of its own.
fn told_above(label: &str, one: &Value) -> Option<Vec<String>> {
    let cents = |value: &Value| {
        let cents = value.as_str()?.parse::<i64>().ok()?;
        Some(euro(cents).to_string())
    };
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let dutch = |value: &Value| {
        let date = chrono::NaiveDate::parse_from_str(value.as_str()?, "%Y-%m-%d").ok()?;
        Some(date.format("%d-%m-%Y").to_string())
    };
    let who = |who: &Value| format!("{} {}", text(&who["id"]), text(&who["name"]));
    let nth = |name: &str| {
        let number = label.strip_prefix(name)?.strip_prefix(' ')?;
        number.parse::<usize>().ok()?.checked_sub(1)
    };
    let mail = &one["mail"];
    if mail.is_object() {
        let whole = |who: &Value| format!("{} <{}>", text(&who["name"]), text(&who["address"]));
        let to = |name: &str| vec![text(&mail[name]["address"]), whole(&mail[name])];
        let noted = list(&mail["notes"])
            .iter()
            .any(|note| note["label"] == label);
        // As `listed::item` says it. With a discount it says more than the sheet, and then it stands below.
        if let Some(at) = nth("Regel") {
            let (invoice, vat) = (&mail["invoice"], " excl. btw");
            let line = &invoice["lines"][at];
            let same = invoice["with_vat"] == false && line.is_object();
            return same.then(|| {
                let many = text(&line["quantity"]).replace('.', ",");
                let price = cents(&line["price"])?;
                Some(vec![format!(
                    "{many} x voor {price} per stuk{vat}: {}",
                    text(&line["text"])
                )])
            })?;
        }
        return match label {
            // It stands with the mail (`mail`).
            FILE => Some(
                list(&one["words"])
                    .iter()
                    .filter(|line| line["label"] == FILE)
                    .map(|line| text(&line["value"]))
                    .collect(),
            ),
            "Van" => Some(to("from")),
            "Aan" => Some(to("to")),
            "Cc" => Some(to("cc")),
            "Bcc" => Some(to("bcc")),
            "Onderwerp" => Some(vec![text(&mail["subject"])]),
            "Bericht" | "Tekst" => Some(vec![text(&mail["text"])]),
            "Gevolg" => Some(vec![
                "dit verstuurt echte e-mail en is niet terug te draaien".into(),
            ]),
            "Totaal van de factuur" => Some(vec![cents(&mail["invoice"]["total"])?]),
            _ if noted => {
                let notes = list(&mail["notes"])
                    .iter()
                    .filter(|note| note["label"] == label);
                Some(notes.map(|note| text(&note["value"])).collect())
            }
            _ => None,
        };
    }
    let booking = &one["booking"];
    if !booking.is_object() {
        return None;
    }
    if let Some(at) = nth("Regel") {
        let line = &booking["lines"][at];
        let start = format!(
            "{} op {}, btw {}",
            cents(&line["amount"])?,
            ledger(&line["ledger"]),
            text(&line["vat"])
        );
        let of_line = text_of(line, "text").map(|text| format!("{start}, omschrijving: {text}"));
        // The card shows the text of a line, so a line that leaves it out says less.
        return Some([Some(start), of_line].into_iter().flatten().collect());
    }
    if let Some(at) = nth("Betaling") {
        let paid = &booking["payments"][at];
        return Some(vec![format!(
            "{} van relatie {}, factuur {}",
            cents(&paid["amount"])?,
            who(&paid["relation"]),
            text(&paid["invoice"])
        )]);
    }
    let bank = &booking["bank"];
    let edits = text(&one["what"]).starts_with("Mutatie ");
    Some(vec![match label {
        // What is done says it, but not of one that is changed.
        "Soort" if !edits => {
            let what = text(&one["what"]);
            payment(&what).map_or(what, |(soort, _)| soort.to_owned())
        }
        "Datum" => dutch(&booking["day"])?,
        "Rekening" => ledger(&booking["account"]),
        "Relatie" if list(&booking["payments"]).is_empty() => who(&booking["relation"]),
        "Factuur" => text(&booking["invoice"]),
        "Betalingstermijn" => format!("{} dagen", booking["term_days"].as_u64()?),
        "Omschrijving" => text(&booking["text"]),
        "Bedragen" => (if booking["with_vat"] == true {
            "incl. btw"
        } else {
            "excl. btw"
        })
        .into(),
        "Btw" => cents(&booking["vat"]).unwrap_or_else(|| "rekent e-Boekhouden uit".into()),
        "Totaal" => cents(&one["total"])?,
        // Its name and size stand there, with what happens to it.
        "Bijlage" => {
            let name = one["paper"]["name"].as_str()?;
            let said = list(&one["words"])
                .iter()
                .find(|line| line["label"] == label);
            said.map(|line| text(&line["value"]))
                .filter(|said| bare(said).starts_with(name))?
        }
        "Bankregel" => format!(
            "deze boeking verwerkt hem: {} van {} (id {}): {}",
            cents(&bank["amount"])?,
            dutch(&bank["day"])?,
            text(&bank["id"]),
            text(&bank["text"])
        ),
        _ => return None,
    }])
}

/// The lines of the proposal that the card does not show already: all of them when no more is known than words. A line goes only when the card
/// has the whole of it, so whatever a tool adds to one is there. "IBAN was" and "IBAN wordt" are one row.
fn words(one: &Value, card: &mut Card) {
    let lines = list(&one["words"]);
    let label = |line: &Value| line["label"].as_str().unwrap_or_default().to_owned();
    // The marks and quotes, how an amount is grouped and where a line breaks are no difference.
    let plain = |text: &str| {
        let text = bare(text).replace(['.', '"'], "");
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let is_above = |line: &Value| {
        let value = plain(line["value"].as_str().unwrap_or_default());
        told_above(&label(line), one).is_some_and(|told| {
            told.iter()
                .any(|told| plain(told) == value || plain(&readable::safe(told)) == value)
        })
    };
    let was = |name: &str| {
        let is = format!("{name} was");
        lines
            .iter()
            .find(|line| label(line) == is)
            .map(|line| line["value"].clone())
    };
    let warned: Vec<&Value> = list(&one["warnings"])
        .iter()
        .map(|warns| &warns["text"])
        .collect();
    let mut rows = Vec::new();
    for line in lines {
        let name = label(line);
        let base = name.strip_suffix(" wordt").unwrap_or(&name);
        if let Some(of) = name.strip_suffix(" was") {
            // With the one it belongs to, when that is there.
            let paired = lines
                .iter()
                .any(|line| label(line) == of || label(line) == format!("{of} wordt"));
            if paired {
                continue;
            }
        }
        let was = was(base);
        // A warning stands above already, with the same words.
        if is_above(line) && was.is_none() || warned.contains(&&line["value"]) {
            continue;
        }
        let shown = if was.is_some() { base } else { &name };
        rows.push(json!({"label": shown, "waarde": line["value"], "was": was}));
    }
    if rows.is_empty() {
        return;
    }
    let structured = one["booking"].is_object() || one["mail"].is_object();
    let title = structured.then_some("Verder");
    card.sheet
        .push(json!({"soort": "feiten", "titel": title, "rijen": rows}));
}

/// The last bookings of the same relatie, and whether this one goes to the same ledger.
fn before(before: &Value, booking: &Value, card: &mut Card) {
    if before["new"] == true {
        card.notes
            .push(note("Voor deze relatie is nog nooit iets geboekt.", false));
    }
    let last = list(&before["last"]);
    let Some(first) = last.first() else {
        return;
    };
    let mine: Vec<String> = list(&booking["lines"])
        .iter()
        .map(|line| ledger(&line["ledger"]))
        .collect();
    let theirs: Vec<String> = list(&first["ledgers"]).iter().map(ledger).collect();
    if let Some(same) = theirs.iter().find(|one| mine.contains(one)) {
        card.notes.push(note(
            format!("De vorige keer boekte je deze relatie ook op {same}."),
            false,
        ));
    } else if !mine.is_empty() && !theirs.is_empty() {
        card.notes.push(note(
            format!(
                "De vorige keer boekte je deze relatie op {}.",
                theirs.join(" en ")
            ),
            true,
        ));
    }
    let rows: Vec<Value> = last
        .iter()
        .map(|one| {
            let on: Vec<String> = list(&one["ledgers"]).iter().map(ledger).collect();
            let number = one["mutation"]
                .as_u64()
                .map_or_else(String::new, |number| format!(", mutatie {number}"));
            json!({
                "links": format!("{}{number}", text_of(one, "day").map(day).unwrap_or_default()),
                "onder": on.join(", "),
                "rechts": money(&one["total"]).unwrap_or_default(),
            })
        })
        .collect();
    card.sheet.push(
        json!({"soort": "eerder", "titel": "Eerder geboekt voor deze relatie", "rijen": rows}),
    );
}

/// The button to the chat with its sentence, or what there is to say in its place.
fn answer(one: &Value, doing: &Doing, place: &Place, card: &mut Card) {
    let said = one["said"]
        .as_str()
        .map_or_else(String::new, |said| format!(" {said}"));
    if one["state"] != "waiting" {
        let (text, bad) = match one["state"].as_str().unwrap_or_default() {
            "running" => ("EB MCP voert dit nu uit.", false),
            "done" => ("Dit is uitgevoerd.", false),
            "failed" => ("Dit is mislukt.", true),
            "unknown" => (
                "Van dit voorstel is niet bekend of het is uitgevoerd. Kijk eerst in e-Boekhouden.",
                true,
            ),
            _ => (
                "Dit voorstel wacht niet meer. Er is niets gewijzigd.",
                false,
            ),
        };
        // What is said of an unknown one has all of it, and where to look.
        let text = if one["state"] == "unknown" && !said.is_empty() {
            ""
        } else {
            text
        };
        card.said = json!({"tekst": format!("{text}{said}").trim(), "fout": bad});
        return;
    }
    let ways: Vec<&str> = list(&one["ways"])
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let sentence = one["id"]
        .as_str()
        .zip(one["version"].as_u64())
        .and_then(|(id, version)| sentence(place.prefix, id, version, &ways));
    if let Some(sentence) = sentence {
        card.button = json!({
            "tekst": doing.button,
            "onder": format!("Je krijgt één vraag met alle gegevens. Pas na je ja {}.", doing.after),
            "zin": sentence,
        });
        return;
    }
    let text = match place.approves_in {
        Some(there) if !one["stopped"].is_object() || one["stopped"]["shows"] == "now" => {
            format!("Je keurt dit goed in {there}.")
        }
        _ if one["stopped"].is_object() => {
            "Dit voorstel kan zo niet worden uitgevoerd. Vraag je AI-client om het in te trekken."
                .into()
        }
        _ => "Dit kan nu niet vanuit de chat worden goedgekeurd.".into(),
    };
    card.said = json!({"tekst": text, "fout": false});
}

/// What the button puts in the chat. It lands there as words of the user, so it holds nothing anybody else wrote, and it is no yes.
fn sentence(prefix: &str, id: &str, version: u64, ways: &[&str]) -> Option<String> {
    let is_number = (1..=19).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit());
    if !is_number || tool_prefix(prefix).ok()? != prefix {
        return None;
    }
    let pressed = format!("Ik drukte in de kaart op de knop bij voorstel {id}, versie {version}.");
    let no_yes = "Dit bericht is geen akkoord";
    if ways.contains(&"client") {
        return Some(format!(
            "{pressed} Roep nu één keer {prefix}akkoord_opnieuw_vragen aan met voorstel_id {id}, zodat EB MCP mij de vraag hier stelt. {no_yes}: alleen mijn antwoord op die vraag is dat. Is het intussen al uitgevoerd of veranderd, stop dan en zeg het me. Doe verder niets met dit voorstel."
        ));
    }
    ways.contains(&"chat").then(|| {
        format!(
            "{pressed} Haal het op met {prefix}akkoord_status en voorstel_id {id}, laat me hier zien wat het doet en vraag of het goed is. {no_yes}: roep {prefix}akkoord_geven pas aan na mijn ja op die vraag. Is het intussen al uitgevoerd of veranderd, stop dan en zeg het me. Doe verder niets met dit voorstel."
        )
    })
}

/// For a row of a list. The card in it has the whole of it.
fn short(text: &str) -> String {
    match text.char_indices().nth(160) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// What is done, in a few words: ours where the card knows the kind, and else those of the tool.
fn did(one: &Value) -> String {
    let what = text_of(one, "what").map(bare);
    let ours = one["mail"].is_object()
        || one["booking"].is_object()
            && !what
                .as_deref()
                .is_some_and(|what| what.starts_with("Mutatie "));
    match what {
        Some(what) if !ours => what,
        _ => doing(one).what.to_lowercase(),
    }
}

/// Several proposals: one card with a row for each, that opens the card of that one. `more`: how many there are besides.
pub fn voorstellen(all: &[Value], more: usize, place: &Place) -> Value {
    let cards: Vec<Value> = all
        .iter()
        .take(CARDS)
        .map(|one| {
            let mut card = voorstel(one, place);
            fit(&mut card);
            let stand = match (one["state"].as_str(), one["stopped"].is_object()) {
                (Some("waiting"), true) => "Wacht, let op",
                (Some("waiting"), false) if !list(&one["warnings"]).is_empty() => "Wacht, let op",
                (Some("waiting"), false) => "Wacht op je akkoord",
                (Some("running"), _) => "Bezig",
                (Some("done"), _) => "Uitgevoerd",
                (Some("failed"), _) => "Mislukt",
                (Some("unknown"), _) => "Niet bekend",
                _ => "Wacht niet meer",
            };
            json!({
                "kop": short(one["about"].as_str().unwrap_or_default()),
                "onder": format!("Voorstel {}, {}", one["id"].as_str().unwrap_or_default(), short(&did(one))),
                "rechts": money(&one["total"]), "stand": stand, "kaart": card,
            })
        })
        .collect();
    let mut names: Vec<&str> = all
        .iter()
        .filter_map(|one| one["company"]["name"].as_str())
        .collect();
    names.dedup();
    let waiting = all.iter().filter(|one| one["state"] == "waiting").count();
    let mut card = Card {
        title: "Voorstellen".into(),
        ..Card::default()
    };
    card.head.push(fact(
        "Bedrijf",
        if names.len() == 1 {
            names[0].to_owned()
        } else {
            "Meer dan een".into()
        },
    ));
    let shown = cards.len();
    let left = more + all.len() - shown;
    card.head.push(fact(
        "Voorstellen",
        match left {
            0 => format!("{shown}, waarvan {waiting} op je akkoord wachten"),
            left => format!("{shown} van {}", shown + left),
        },
    ));
    // Of one kind and in one direction: else the sum would hide something.
    let totals: Option<Vec<i64>> = all
        .iter()
        .map(|one| one["total"].as_str()?.parse().ok())
        .collect();
    let one_kind = all
        .iter()
        .all(|one| doing(one).what == doing(&all[0]).what && one["company"] == all[0]["company"]);
    if let Some(totals) =
        totals.filter(|totals| one_kind && left == 0 && totals.iter().all(|total| *total > 0))
    {
        let sum = totals
            .iter()
            .try_fold(0i64, |sum, one| sum.checked_add(*one));
        card.head.extend(sum.map(|sum| fact("Samen", amount(sum))));
    }
    card.notes.push(note(
        "Open een voorstel om te zien wat het doet. Elk voorstel heeft een eigen akkoord.",
        false,
    ));
    if left > 0 {
        card.notes.push(note(
            format!("Nog {left} voorstellen staan er niet bij."),
            true,
        ));
    }
    let mut done = card.done();
    // Each card by itself fits, and all together have to as well: the last ones lose what they show, and can be asked for alone.
    let mut room = MOST - 10_000;
    done["kaarten"] = cards
        .into_iter()
        .map(|mut one| {
            let long = one.to_string().len();
            if long > room {
                one["kaart"] = json!({"vorm": 1, "noten": [note("Dit voorstel past niet meer in deze lijst. Vraag je AI-client om het los te tonen.", true)]});
            }
            room = room.saturating_sub(one.to_string().len());
            one
        })
        .collect();
    done
}

/// Nothing waits. A card as well, so that a page that looks again sees that what it showed is over.
pub fn niets() -> Value {
    let card = Card {
        title: "Voorstellen".into(),
        sheet: vec![json!({"soort": "tekst", "tekst": NOTHING_WAITS, "zacht": true})],
        ..Card::default()
    };
    card.done()
}

pub const NOTHING_WAITS: &str = "Er wacht niets op akkoord.";

// ---------------------------------------------------------------------------------------------- what is in the books

/// An invoice that exists. `invoice`: `facts::Invoice` as the shapes tell it.
pub fn factuur(
    company: &str,
    invoice: &Value,
    to: Option<&str>,
    from: Option<&str>,
    processed: Option<bool>,
) -> Value {
    let mut card = Card {
        title: "Factuur".into(),
        ..Card::default()
    };
    card.head.push(fact("Bedrijf", company));
    card.head.extend(processed.map(|processed| {
        let is = if processed {
            "Verwerkt in de boekhouding"
        } else {
            "Nog niet verwerkt in de boekhouding"
        };
        fact("Stand", is)
    }));
    let (paper, adds_up) = paper(invoice, to, from);
    card.sheet.push(paper);
    card.notes.extend((!adds_up).then(does_not_add_up));
    card.notes.push(note("De factuur is hier getekend uit de gegevens van e-Boekhouden. De pdf heeft jullie eigen opmaak.", false));
    card.done()
}

/// A booking that exists. `booking`, `total`, `what`: `Facts` as the shapes tell them, with `words` as a proposal has them: what is in those
/// alone is shown as well, such as the kostenplaats of a line.
pub fn mutatie(company: &str, number: u64, facts: &Value) -> Value {
    let mut card = Card {
        title: format!("Mutatie {number}"),
        ..Card::default()
    };
    card.head.push(fact("Bedrijf", company));
    card.head
        .push(fact("Mutatie", format!("{number}, geboekt")));
    // Nothing is agreed to here, so it is called as e-Boekhouden does, where its owner can look it up.
    let what = facts["what"].as_str().unwrap_or_default();
    let soort = payment(what).map_or(what, |(soort, _)| soort);
    card.head.push(fact("Soort", soort));
    booking(&facts["booking"], facts, &mut card);
    words(facts, &mut card);
    // What e-Boekhouden made of it stands in its own screens: this is worked out from the lines.
    for one in &mut card.notes {
        if one["tekst"]
            .as_str()
            .is_some_and(|text| text.starts_with("De btw rekent"))
        {
            *one = note(
                "De btw van deze boeking is hier niet zeker, en staat er daarom niet bij.",
                false,
            );
        }
    }
    card.done()
}

/// One bank line that is not processed yet, as the list of e-Boekhouden has it.
pub struct BankLine {
    pub id: u64,
    pub day: Option<chrono::NaiveDate>,
    pub cents: Option<i64>,
    pub text: String,
    /// What somebody noted with it, and why processing it failed.
    pub remark: String,
    pub failed: String,
    /// The proposal that would book it.
    pub proposal: Option<u64>,
}

/// `total`: how many there are at e-Boekhouden with the same question. `asked`: it was for a part of them, by day, text or place.
pub fn bankregels(
    company: &str,
    lines: &[BankLine],
    total: Option<u64>,
    account: Option<&str>,
    asked: bool,
) -> Value {
    let mut card = Card {
        title: "Bankregels".into(),
        ..Card::default()
    };
    card.head.push(fact("Bedrijf", company));
    let shown = lines.len().min(ROWS);
    let many = match total.filter(|total| *total > shown as u64) {
        Some(total) => format!("{shown} van {total}, nog niet verwerkt"),
        None => format!("{shown}, nog niet verwerkt"),
    };
    card.head.push(fact("Bankregels", many));
    card.head
        .extend(account.map(|account| fact("Rekening", account)));
    let mut days: Vec<(Option<chrono::NaiveDate>, Vec<Value>)> = Vec::new();
    let mut sorted: Vec<&BankLine> = lines.iter().take(ROWS).collect();
    sorted.sort_by_key(|one| std::cmp::Reverse(one.day));
    for line in sorted {
        let state = match line.proposal {
            Some(id) => format!("Voorstel {id} wacht"),
            None if !line.failed.is_empty() => "Verwerken mislukt".into(),
            None => "Nog te verwerken".into(),
        };
        let mut under = Vec::new();
        under.extend((!line.remark.is_empty()).then(|| format!("Opmerking: {}", line.remark)));
        under.extend((!line.failed.is_empty()).then(|| line.failed.clone()));
        let row = json!({
            "naam": line.text, "onder": under.join(". "), "bedrag": line.cents.map(amount), "bij": line.cents.is_some_and(|cents| cents > 0),
            "stand": state,
        });
        match days.last_mut().filter(|(day, _)| *day == line.day) {
            Some((_, rows)) => rows.push(row),
            None => days.push((line.day, vec![row])),
        }
    }
    if days.is_empty() {
        card.sheet.push(json!({"soort": "tekst", "tekst": if asked { "Geen bankregels gevonden bij deze vraag. Er kunnen er meer zijn." } else { "Er zijn geen bankregels die nog verwerkt moeten worden." }, "zacht": true}));
    } else {
        let days: Vec<Value> = days
            .into_iter()
            .map(|(day, rows)| json!({"dag": day.map_or_else(|| "Zonder datum".to_owned(), weekday), "regels": rows}))
            .collect();
        card.sheet.push(json!({"soort": "dagen", "dagen": days}));
    }
    card.done()
}

// ---------------------------------------------------------------------------------------------- without a page

/// The card as text, for an app that shows no pages.
pub fn as_text(card: &Value) -> String {
    let mut text = all_as_text(card);
    if json!(text).to_string().len() > MOST_TEXT {
        // In JSON a character is at most twice its bytes here: the text has no character that is written by its number.
        let mut end = MOST_TEXT / 2;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n\nDit is niet alles: de rest past niet in dit antwoord.");
    }
    text
}

/// What somebody else wrote can have more lines: each further one has a mark, so that none reads as a row of the card.
fn lines_of(value: &Value) -> String {
    readable::below(value.as_str().unwrap_or_default())
}

fn all_as_text(card: &Value) -> String {
    let mut out: Vec<String> = Vec::new();
    let text = lines_of;
    fn facts(rows: &Value, out: &mut Vec<String>) {
        for row in list(rows) {
            let was = text_of(row, "was").map_or_else(String::new, |was| {
                format!(" (was {})", readable::below(was))
            });
            out.push(format!(
                "{}: {}{was}",
                lines_of(&row["label"]),
                lines_of(&row["waarde"])
            ));
        }
    }
    fn table(table: &Value, out: &mut Vec<String>) {
        for row in list(&table["rijen"]).iter().chain(list(&table["voet"])) {
            let cells = list(&row["cellen"]).iter().map(|cell| {
                let small = text_of(cell, "klein").map_or_else(String::new, |small| {
                    format!(" ({})", readable::below(small))
                });
                format!("{}{small}", lines_of(&cell["tekst"]))
            });
            out.push(format!(
                "- {}",
                cells
                    .filter(|cell| !cell.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    facts(&card["kop"], &mut out);
    // Before what can be cut: that it cannot be done, or how it ended.
    out.extend(text_of(&card["melding"], "tekst").map(readable::below));
    for block in list(&card["vel"]) {
        out.push(String::new());
        let title = text(&block["titel"]);
        match block["soort"].as_str().unwrap_or_default() {
            "boven" => {
                out.push(
                    [title, text(&block["rechts"])]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                out.extend(list(&block["onder"]).iter().map(text));
            }
            "tabel" => table(block, &mut out),
            "feiten" => {
                out.extend(Some(title).filter(|title| !title.is_empty()));
                facts(&block["rijen"], &mut out);
            }
            "let_op" => {
                out.push(format!("{title}: {}", text(&block["tekst"])));
                facts(&block["rijen"], &mut out);
            }
            "papier" => {
                out.push(title);
                facts(&block["feiten"], &mut out);
                table(&block["tabel"], &mut out);
                facts(&block["som"], &mut out);
            }
            "dagen" => {
                for day in list(&block["dagen"]) {
                    out.push(text(&day["dag"]));
                    out.extend(list(&day["regels"]).iter().map(|row| {
                        let parts =
                            ["naam", "bedrag", "stand", "onder"].map(|name| text(&row[name]));
                        format!(
                            "- {}",
                            parts
                                .into_iter()
                                .filter(|part| !part.is_empty())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }));
                }
            }
            "eerder" => {
                out.push(title);
                out.extend(list(&block["rijen"]).iter().map(|row| {
                    format!(
                        "- {}: {}, {}",
                        text(&row["links"]),
                        text(&row["rechts"]),
                        text(&row["onder"])
                    )
                }));
            }
            _ => out.push(text(&block["tekst"])),
        }
    }
    for row in list(&card["kaarten"]) {
        let parts = ["kop", "onder", "rechts", "stand"].map(|name| text(&row[name]));
        out.push(format!(
            "- {}",
            parts
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    out.push(String::new());
    out.extend(list(&card["noten"]).iter().map(|one| text(&one["tekst"])));
    out.join("\n").trim().to_owned()
}

#[cfg(test)]
mod tests;
