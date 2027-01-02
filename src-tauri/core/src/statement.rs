//! A bank or card statement as a file with one line per row (csv), read by EB MCP itself before anything goes to
//! e-Boekhouden: which columns hold the date, the description and the amount, from which line it starts, and
//! which lines stay out. The user decides that on Akkoord (the sheet "Afschrift controleren"); an AI client may
//! only propose rules. What goes out is what `Statement::chosen` gives: nothing else of the file.
//!
//! e-Boekhouden's own upload screen knows "Starten vanaf regel" and no way to leave single lines out, which is
//! why the choice is made here.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use crate::approvals::{Line, line};
use crate::readable;
use crate::words::{Said, Words, figures, theirs};

/// Year, month, day.
pub type Date = (i32, u32, u32);

/// The line of a proposal with every line that goes along.
pub const ALONG: &str = "De regels die meegaan";
/// What a statement says of lines that were read in before.
pub const SEEN_BEFORE: &str = "Let op, al ingelezen";

/// The most lines a statement may have: more than a year of a busy account, and still quick to show.
pub const MAX_ROWS: usize = 20_000;
/// The most rules one can have.
const MAX_RULES: usize = 50;
/// The biggest file read. e-Boekhouden's own screens take 5 MB.
pub const MAX_BYTES: u64 = 5120 * 1024;

/// One record of the file with the line it starts on, counted as an editor counts them (1 is the first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raw {
    pub line: usize,
    pub cells: Vec<String>,
}

/// The file as records: no meaning given to any column yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub delimiter: char,
    /// The names of the columns: the first record when it is a header, else "Kolom 1", "Kolom 2".
    pub header: Vec<String>,
    /// The line of the header, when the file has one.
    pub header_line: Option<usize>,
    /// Every record with something in it, the header included.
    pub records: Vec<Raw>,
    /// Lines without anything on them, which are skipped without a word.
    pub empty: usize,
}

/// Text of a file: UTF-8, with or without a byte order mark, else read as Windows-1252, which is what Dutch
/// banks' older exports are.
pub fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&b| windows_1252(b)).collect(),
    }
}

fn windows_1252(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '\u{2013}', '\u{2014}', '˜', '™', 'š', '›',
        'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9f => HIGH[(byte - 0x80) as usize],
        other => other as char,
    }
}

/// The delimiter of a csv: the one of comma, semicolon and tab that the first line with text has most of,
/// outside quotes.
fn delimiter_of(text: &str) -> char {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let mut counts = [(',', 0usize), (';', 0), ('\t', 0)];
    let mut quoted = false;
    for c in first.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted {
            for (d, n) in &mut counts {
                if *d == c {
                    *n += 1;
                }
            }
        }
    }
    // A semicolon wins a tie with a comma: Dutch amounts carry commas of their own.
    let best = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
    [';', '\t', ',']
        .into_iter()
        .find(|d| counts.iter().any(|(c, n)| c == d && *n == best))
        .unwrap_or(',')
}

impl Table {
    /// A column by its name in the file.
    pub fn column(&self, name: &str) -> Result<usize, String> {
        self.header
            .iter()
            .position(|h| h.trim().eq_ignore_ascii_case(name.trim()))
            .ok_or_else(|| {
                format!(
                    "Het bestand heeft geen kolom {name}; de kolommen zijn: {}",
                    Words::join(self.header.iter().map(theirs), ", "),
                    name = theirs(name)
                )
            })
    }

    /// Reads a csv: quoted cells may hold the delimiter, a doubled quote and line breaks.
    pub fn parse(text: &str) -> Result<Self, String> {
        let delimiter = delimiter_of(text);
        let mut records: Vec<Raw> = Vec::new();
        let mut empty = 0;
        let (mut cells, mut cell) = (Vec::new(), String::new());
        let (mut quoted, mut line, mut start, mut any) = (false, 1usize, 1usize, false);
        let mut chars = text.chars().peekable();
        let mut end_record = |cells: &mut Vec<String>,
                              cell: &mut String,
                              start: usize,
                              any: bool,
                              empty: &mut usize| {
            cells.push(std::mem::take(cell));
            let record = std::mem::take(cells);
            if any && record.iter().any(|c| !c.trim().is_empty()) {
                records.push(Raw {
                    line: start,
                    cells: record,
                });
            } else {
                *empty += 1;
            }
        };
        while let Some(c) = chars.next() {
            match c {
                '"' if quoted && chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => {
                    quoted = !quoted;
                    any = true;
                }
                '\r' if !quoted => {}
                '\n' if !quoted => {
                    end_record(&mut cells, &mut cell, start, any, &mut empty);
                    line += 1;
                    start = line;
                    any = false;
                }
                '\n' => {
                    line += 1;
                    cell.push('\n');
                }
                c if c == delimiter && !quoted => {
                    cells.push(std::mem::take(&mut cell));
                    any = true;
                }
                c => {
                    cell.push(c);
                    any = true;
                }
            }
        }
        if quoted {
            return Err("Het bestand heeft een aanhalingsteken dat niet sluit; het is niet als csv te lezen".into());
        }
        if any || !cell.is_empty() || !cells.is_empty() {
            end_record(&mut cells, &mut cell, start, any, &mut empty);
        }
        if records.is_empty() {
            return Err("Het bestand heeft geen regels".into());
        }
        if records.len() > MAX_ROWS {
            return Err(format!(
                "Het bestand heeft meer dan {MAX_ROWS} regels; splits het in delen"
            ));
        }
        let width = records.iter().map(|r| r.cells.len()).max().unwrap_or(0);
        if width < 2 {
            return Err(
                "Het bestand heeft maar één kolom: het is geen csv met komma, puntkomma of tab"
                    .into(),
            );
        }
        // A header is a first record without any amount or date in it.
        let first = &records[0];
        let is_header = !first
            .cells
            .iter()
            .any(|c| amount(c).is_some() && !c.trim().is_empty() || date(c).is_some());
        let header = (0..width)
            .map(|i| {
                let name = first.cells.get(i).map(|c| c.trim()).unwrap_or("");
                if is_header && !name.is_empty() {
                    name.to_owned()
                } else {
                    format!("Kolom {}", i + 1)
                }
            })
            .collect();
        Ok(Self {
            delimiter,
            header,
            header_line: is_header.then_some(first.line),
            records,
            empty,
        })
    }

    pub fn delimiter_name(&self) -> &'static str {
        match self.delimiter {
            ';' => "puntkomma",
            '\t' => "tab",
            _ => "komma",
        }
    }
}

/// A date as banks write it: 2026-11-06, 06-11-2026, 06/11/2026, 6-11-2026 or 20261106, with a time behind it
/// or not. Day before month when the year is last.
pub fn date(text: &str) -> Option<Date> {
    let text = text.trim().trim_start_matches('\'');
    let day = text.split(['T', ' ']).next()?;
    let valid = |y: i32, m: u32, d: u32| {
        ((1900..=2200).contains(&y) && chrono::NaiveDate::from_ymd_opt(y, m, d).is_some())
            .then_some((y, m, d))
    };
    if day.len() == 8 && day.bytes().all(|b| b.is_ascii_digit()) {
        return valid(
            day[..4].parse().ok()?,
            day[4..6].parse().ok()?,
            day[6..].parse().ok()?,
        );
    }
    let parts: Vec<&str> = day.split(['-', '/', '.']).collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    if !parts
        .iter()
        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    if a.len() == 4 {
        valid(a.parse().ok()?, b.parse().ok()?, c.parse().ok()?)
    } else if c.len() == 4 {
        valid(c.parse().ok()?, b.parse().ok()?, a.parse().ok()?)
    } else {
        None
    }
}

pub fn iso((y, m, d): Date) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn dutch((y, m, d): Date) -> Words {
    figures(format!("{d:02}-{m:02}-{y:04}"))
}

/// An amount in cents, as banks write it: "-24,00", "2.000,04", "1,234.56", "12.5", "€ 3,10", "3,10-", "+5".
/// The last comma or point is the decimal mark when one or two digits follow it; the others group thousands.
/// What can be read in two ways is no amount: "1.000" is a thousand to one and a single euro to another, and
/// "12 50" is twelve fifty or two numbers. The reader of the finances in Gideon leaves out the same.
pub fn amount(text: &str) -> Option<i64> {
    let text = text.trim().trim_start_matches('\'');
    if joins_figures(text) {
        return None;
    }
    let mut text = text.replace(['€', ' ', '\u{a0}'], "");
    if text.is_empty() {
        return None;
    }
    let mut negative = false;
    if let Some(rest) = text.strip_suffix('-') {
        // A sign at both ends says nothing.
        if rest.starts_with(['-', '+']) {
            return None;
        }
        negative = true;
        text = rest.to_owned();
    } else if let Some(rest) = text.strip_prefix('-') {
        negative = true;
        text = rest.to_owned();
    } else if let Some(rest) = text.strip_prefix('+') {
        text = rest.to_owned();
    }
    if text.is_empty()
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b',' || b == b'.')
    {
        return None;
    }
    let mark = text.rfind([',', '.']);
    let (whole, cents) = match mark {
        Some(i) if (1..=2).contains(&(text.len() - i - 1)) => {
            let decimals = &text[i + 1..];
            let cents: i64 = decimals.parse().ok()?;
            (
                &text[..i],
                if decimals.len() == 1 {
                    cents * 10
                } else {
                    cents
                },
            )
        }
        // With three digits behind it, it groups thousands when the same mark is there before it too ("1.000.000").
        // Else it can be either. With more digits, or none, it is no amount.
        Some(i) if text.len() - i - 1 != 3 || !is_repeated(&text[..i], &text[i..=i]) => {
            return None;
        }
        _ => (text.as_str(), 0),
    };
    // The decimal mark is not also the mark between thousands: "12,345,6" is no amount.
    if let Some(i) = mark.filter(|i| text.len() - i - 1 != 3)
        && whole.contains(&text[i..=i])
    {
        return None;
    }
    let digits: String = whole.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 12 {
        return None;
    }
    // Groups of thousands are three digits wide; "1.2,50" is not an amount.
    if whole.contains([',', '.'])
        && !whole.split([',', '.']).enumerate().all(|(i, part)| {
            if i == 0 {
                (1..=3).contains(&part.len()) && !part.starts_with('0')
            } else {
                part.len() == 3
            }
        })
    {
        return None;
    }
    let value = digits.parse::<i64>().ok()? * 100 + cents;
    Some(if negative { -value } else { value })
}

/// Whether this mark, and no other, stands in the text as well.
fn is_repeated(text: &str, mark: &str) -> bool {
    text.contains(mark) && text.matches([',', '.']).all(|one| one == mark)
}

/// Whether it could be a thousand as well as a part of one: "1.000", "14,999". No amount, and money all the same.
fn in_two_ways(text: &str) -> bool {
    let text = text.trim_matches(|c: char| matches!(c, ' ' | '\u{a0}' | '€' | '+' | '-' | '\''));
    let figures = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    text.split_once([',', '.']).is_some_and(|(whole, rest)| {
        (1..=3).contains(&whole.len()) && figures(whole) && rest.len() == 3 && figures(rest)
    })
}

/// Whether a "€" stands among the figures, or a blank does that is not the mark of a thousand.
fn joins_figures(text: &str) -> bool {
    let figure = |c: char| c.is_ascii_digit();
    let blank = |c: char| matches!(c, ' ' | '\u{a0}');
    let mut money = text.match_indices('€');
    if money.any(|(at, _)| text[..at].contains(figure) && text[at..].contains(figure)) {
        return true;
    }
    let parts = text.split(blank).filter(|part| !part.is_empty());
    let parts: Vec<&str> = parts.collect();
    parts.windows(2).any(|two| {
        let figures = two[1].chars().take_while(|c| figure(*c)).count();
        two[0].ends_with(figure) && figures > 0 && figures != 3
    })
}

/// Where a file says which way money went, and whether that is surely what the column is.
#[derive(Clone, Copy, Debug)]
struct Way {
    column: usize,
    sure: bool,
}

/// Which way money went, in the words of a bank that gives its amounts without a sign. True when it went off.
fn went_off(text: &str) -> Option<bool> {
    match text.trim().to_lowercase().as_str() {
        "af" | "debet" | "debit" | "dbit" | "d" | "db" | "dr" | "uit" | "-" => Some(true),
        "bij" | "credit" | "crdt" | "c" | "cr" | "in" | "+" => Some(false),
        _ => None,
    }
}

/// The name of a column with its letters and figures alone: "Af Bij" and "Af/Bij" are the same.
fn bare(name: &str) -> String {
    let name = name.chars().filter(|c| c.is_alphanumeric());
    name.flat_map(char::to_lowercase).collect()
}

/// Cents as "1.234,56" or "-24,00".
pub fn euro(cents: i64) -> Words {
    let (sign, cents) = (if cents < 0 { "-" } else { "" }, cents.unsigned_abs());
    let whole = (cents / 100).to_string();
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(c);
    }
    figures(format!("{sign}{grouped},{:02}", cents % 100))
}

/// Which columns of the file mean what, and where the lines begin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mapping {
    /// Indexes into `Table::header`.
    pub date: usize,
    pub description: usize,
    pub amount: usize,
    /// The first line that counts ("Starten vanaf regel").
    pub start: usize,
}

/// Which columns look like which, and where the lines begin. None where nothing in the file looks like it: then somebody has to say so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guess {
    pub date: Option<usize>,
    pub description: Option<usize>,
    pub amount: Option<usize>,
    pub start: usize,
}

impl Mapping {
    /// Checks it against a file before it is taken over.
    pub fn fits(&self, table: &Table) -> Result<(), String> {
        let width = table.header.len();
        if self.date >= width || self.description >= width || self.amount >= width {
            return Err("Die kolom staat niet in het bestand".into());
        }
        if self.date == self.amount
            || self.date == self.description
            || self.amount == self.description
        {
            return Err("Datum, omschrijving en bedrag moeten elk een eigen kolom hebben".into());
        }
        let last = table.records.last().map_or(1, |r| r.line);
        if self.start == 0 || self.start > last {
            return Err(format!(
                "Starten vanaf regel moet tussen 1 en {last} liggen"
            ));
        }
        Ok(())
    }

    /// The best guess from the names of the columns and what stands in them.
    pub fn guess(table: &Table) -> Result<Self, String> {
        Guess::of(table).whole()
    }
}

impl Guess {
    /// With a column for each. An error says which one is not found.
    pub fn whole(self) -> Result<Mapping, String> {
        let missing = |what| format!("EB MCP vindt in dit bestand geen kolom met een {what}");
        Ok(Mapping {
            date: self.date.ok_or_else(|| missing("datum"))?,
            amount: self.amount.ok_or_else(|| missing("bedrag"))?,
            description: self.description.ok_or_else(|| missing("omschrijving"))?,
            start: self.start,
        })
    }

    pub fn of(table: &Table) -> Self {
        let start = match table.header_line {
            Some(header) => table
                .records
                .iter()
                .map(|r| r.line)
                .find(|&l| l > header)
                .unwrap_or(header + 1),
            None => table.records[0].line,
        };
        let data: Vec<&Raw> = table.records.iter().filter(|r| r.line >= start).collect();
        let share = |column: usize, is: &dyn Fn(&str) -> bool| -> f64 {
            if data.is_empty() {
                return 0.0;
            }
            data.iter()
                .filter(|r| r.cells.get(column).is_some_and(|c| is(c)))
                .count() as f64
                / data.len() as f64
        };
        let name = |column: usize| table.header[column].to_lowercase();
        let columns = 0..table.header.len();
        let pick = |score: &dyn Fn(usize) -> f64| -> Option<usize> {
            columns
                .clone()
                .map(|c| (c, score(c)))
                .filter(|(_, s)| *s > 0.0)
                .fold(None, |best: Option<(usize, f64)>, (c, s)| match best {
                    Some((_, b)) if b >= s => best,
                    _ => Some((c, s)),
                })
                .map(|(c, _)| c)
        };
        let date_column = pick(&|c| {
            let share = share(c, &|t| date(t).is_some());
            if share < 0.8 {
                return 0.0;
            }
            let n = name(c);
            share
                + if n.contains("transactie") { 0.3 } else { 0.0 }
                + if n.contains("datum") || n.contains("date") {
                    0.2
                } else {
                    0.0
                }
        });
        let amount_column = pick(&|c| {
            if Some(c) == date_column {
                return 0.0;
            }
            // A column of whole numbers without a mark is more likely a number than money.
            // One that can be read in two ways is left out later, and tells what the column is all the same.
            let money = share(c, &|t| {
                amount(t).is_some() && t.contains([',', '.']) || in_two_ways(t)
            });
            let n = name(c);
            // What was on the account after a line is never what the line is about: then somebody has to choose.
            if money < 0.8 || n.contains("saldo") || n.contains("balance") {
                return 0.0;
            }
            money
                + if n.contains("eur") { 0.4 } else { 0.0 }
                + if n.contains("bedrag") || n.contains("amount") {
                    0.2
                } else {
                    0.0
                }
                - if n.contains("koers") || n.contains("rate") {
                    0.6
                } else {
                    0.0
                }
        });
        let description_column = pick(&|c| {
            if Some(c) == date_column || Some(c) == amount_column {
                return 0.0;
            }
            let n = name(c);
            let named =
                n.contains("omschrijving") || n.contains("description") || n.contains("mededeling");
            let text = share(c, &|t| {
                !t.trim().is_empty() && amount(t).is_none() && date(t).is_none()
            });
            let length = data
                .iter()
                .filter_map(|r| r.cells.get(c))
                .map(|t| t.trim().chars().count())
                .sum::<usize>() as f64
                / data.len().max(1) as f64;
            if text < 0.5 {
                return 0.0;
            }
            text + (length / 100.0).min(0.5) + if named { 1.0 } else { 0.0 }
        });
        Self {
            date: date_column,
            description: description_column,
            amount: amount_column,
            start,
        }
    }
}

/// Who put a rule there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum By {
    /// The AI client, as a proposal.
    Client,
    User,
}

/// What a rule looks at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Test {
    /// The description holds this text, whatever the case.
    Contains { text: String },
    /// A column holds exactly this value (a card number, a name), whatever the case.
    Column { column: usize, value: String },
    /// Dated on or before this day (already booked up to here).
    Until { date: Date },
    /// Dated on or after this day.
    From { date: Date },
    /// Exactly this amount, in cents.
    Amount { cents: i64 },
    /// Money coming in.
    Incoming,
    /// Money going out.
    Outgoing,
    /// Two lines of the same day that cancel each other: one in, one out, the same amount.
    Cancelling,
}

/// One rule that leaves lines out. Off: it is kept, but does nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    #[serde(flatten)]
    pub test: Test,
    pub on: bool,
    pub by: By,
    /// Why, in the proposer's words ("al geboekt"); shown under the rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl Rule {
    /// The rule in the words of the sheet.
    pub fn label(&self, header: &[String]) -> String {
        match &self.test {
            Test::Contains { text } => format!("Omschrijving bevat {text}"),
            Test::Column { column, value } => format!(
                "{} is {value}",
                header.get(*column).map(String::as_str).unwrap_or("Kolom")
            ),
            Test::Until { date } => format!("Datum t/m {}", dutch(*date)),
            Test::From { date } => format!("Datum vanaf {}", dutch(*date)),
            Test::Amount { cents } => format!("Bedrag is {}", euro(*cents)),
            Test::Incoming => "Bedrag bij".to_owned(),
            Test::Outgoing => "Bedrag af".to_owned(),
            Test::Cancelling => "Valt weg tegen een regel van dezelfde dag".to_owned(),
        }
    }
}

/// Why a line does not go along.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Out {
    /// Before "Starten vanaf regel", the header included.
    BeforeStart,
    /// No date or amount to read in the chosen columns: it cannot be read in, whatever the user ticks.
    Unreadable { what: String },
    /// A rule; its place in `Statement::rules`.
    Rule { rule: usize },
    /// The user unticked it.
    User,
}

/// One line of the file as the sheet shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub line: usize,
    pub cells: Vec<String>,
    /// ISO.
    pub date: Option<String>,
    pub description: String,
    pub cents: Option<i64>,
    /// Goes to e-Boekhouden.
    pub included: bool,
    pub out: Option<Out>,
    /// The rule that would leave it out, when the user ticked it all the same.
    pub overruled: Option<usize>,
    /// The line it cancels, when there is a rule that looks for those.
    #[serde(skip)]
    pub pair: Option<usize>,
    /// It was read in on this account before, by what it says.
    #[serde(skip)]
    pub before: bool,
    /// Which one it is of the lines here that say the same. 0 is one that cannot be read.
    #[serde(skip)]
    pub nth: u32,
}

/// What the sheet shows at its foot and the proposal in its lines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    /// Lines from the start line on that can be read.
    pub lines: usize,
    pub included: usize,
    pub skipped: usize,
    pub unreadable: usize,
    /// The sum of what goes along, in cents.
    pub cents: i64,
    /// The same in two: what comes in, and what goes out, which is below zero.
    #[serde(skip)]
    pub incoming: i64,
    #[serde(skip)]
    pub outgoing: i64,
    /// ISO, of every line from the first that counts on that has a day.
    #[serde(skip)]
    pub all_first: Option<String>,
    #[serde(skip)]
    pub all_last: Option<String>,
    /// ISO, of what goes along.
    pub first: Option<String>,
    pub last: Option<String>,
    /// Lines each rule leaves out, by its place in `rules`.
    pub per_rule: Vec<usize>,
}

/// Makes a period wide enough for this day, in ISO.
fn spans(first: &mut Option<String>, last: &mut Option<String>, day: Option<&str>) {
    let Some(day) = day else { return };
    if first.as_deref().is_none_or(|first| day < first) {
        *first = Some(day.to_owned());
    }
    if last.as_deref().is_none_or(|last| day > last) {
        *last = Some(day.to_owned());
    }
}

/// Who put a file up to be read in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Giver {
    /// An AI client proposes it, and may do that as far as the account lets it.
    #[default]
    Client,
    /// The owner gave it in Gideon. What an account lets AI clients do says nothing of that.
    Owner,
}

/// A line by what it says: its day, its text and its amount. Two that are the same in all of those have the same key.
pub type Key = u64;

/// What was read in on an account before (`imported.rs`), held against one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadBefore {
    /// Of each line that says the same which ones were: the first in its file is 1.
    pub lines: BTreeMap<Key, BTreeSet<u32>>,
    /// Of this very file the numbers of the lines that were, whatever columns were taken of it then.
    pub of_this_file: BTreeSet<usize>,
}

/// A statement that waits on Akkoord: the file, how it is read and what stays out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    pub file_name: String,
    /// Of the bytes of the file: by this the same one is known again, whatever it is called.
    pub bytes: usize,
    pub sha256: String,
    pub giver: Giver,
    /// What the owner knows a version by: it goes up with the first change after what there is to say yes to was given out.
    pub edition: u32,
    /// Somebody was shown this edition to say yes to.
    pub given_out: bool,
    /// What was read in on this account before. Not kept with it: it is looked up anew.
    pub known: Arc<ReadBefore>,
    pub table: Arc<Table>,
    pub mapping: Mapping,
    pub rules: Vec<Rule>,
    /// What the user ticked or unticked by hand, by line: this goes above any rule.
    pub overrides: BTreeMap<usize, bool>,
    /// Let e-Boekhouden leave out what it has already ("ontdubbelen").
    pub dedupe: bool,
    /// The accounts e-Boekhouden offers for a statement, and the one it is read in on (an index into them).
    pub ledgers: Vec<Ledger>,
    pub ledger: usize,
    worked: Worked,
}

/// The lines as they were worked out last, with all they were worked out from: the same once more is not worked out again. A file can have
/// 20,000 of them, and the queue is held while somebody asks how one stands.
#[derive(Debug, Default)]
struct Worked(Mutex<Option<(WorkedFrom, Arc<Vec<Row>>)>>);

#[derive(Clone, Debug)]
struct WorkedFrom {
    table: Arc<Table>,
    mapping: Mapping,
    rules: Vec<Rule>,
    overrides: BTreeMap<usize, bool>,
    known: Arc<ReadBefore>,
}

impl WorkedFrom {
    fn of(statement: &Statement) -> Self {
        Self {
            table: statement.table.clone(),
            mapping: statement.mapping.clone(),
            rules: statement.rules.clone(),
            overrides: statement.overrides.clone(),
            known: statement.known.clone(),
        }
    }

    fn is(&self, statement: &Statement) -> bool {
        Arc::ptr_eq(&self.table, &statement.table)
            && Arc::ptr_eq(&self.known, &statement.known)
            && self.mapping == statement.mapping
            && self.rules == statement.rules
            && self.overrides == statement.overrides
    }
}

impl Clone for Worked {
    fn clone(&self) -> Self {
        let last = self.0.lock().unwrap_or_else(|e| e.into_inner());
        Self(Mutex::new(last.clone()))
    }
}

/// It says nothing that the rest of the statement does not say.
impl PartialEq for Worked {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Worked {}

/// A grootboekrekening a statement can be read in on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ledger {
    pub id: u64,
    pub code: String,
    pub name: String,
}

impl Ledger {
    pub fn label(&self) -> String {
        format!("{} {}", self.code, self.name)
    }
}

/// What a proposal says of its statement without the lines: enough for the queue to know there is a sheet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub file_name: String,
    pub lines: usize,
    pub included: usize,
    #[serde(default)]
    pub skipped: usize,
    #[serde(default)]
    pub unreadable: usize,
    #[serde(default)]
    pub edition: u32,
    #[serde(default)]
    pub giver: Giver,
}

/// A statement as it was when it stopped waiting, with the lines that went along. What the history keeps of it, and what Gideon shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub file_name: String,
    pub bytes: usize,
    pub sha256: String,
    pub giver: Giver,
    pub edition: u32,
    /// The file has the names of its columns.
    pub named: bool,
    pub header: Vec<String>,
    pub mapping: Mapping,
    pub dedupe: bool,
    pub ledgers: Vec<Ledger>,
    pub ledger: usize,
    /// The column with the number of a card, and what stands in it.
    pub card: Option<(usize, Vec<String>)>,
    /// Each with how many lines it left out.
    pub rules: Vec<(Rule, usize)>,
    pub lines: Vec<SheetLine>,
    /// All, chosen, left out, not to be read.
    pub counts: [usize; 4],
    pub incoming: i64,
    pub outgoing: i64,
    pub first: Option<String>,
    pub last: Option<String>,
}

impl Sheet {
    pub fn account(&self) -> Option<&Ledger> {
        self.ledgers.get(self.ledger)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetLine {
    pub line: usize,
    /// ISO.
    pub date: String,
    pub text: String,
    pub cents: i64,
    pub card: Option<String>,
    pub before: bool,
}

/// A rule as the sheet lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleView {
    #[serde(flatten)]
    pub rule: Rule,
    pub label: String,
    /// The lines it leaves out now.
    pub count: usize,
}

/// Everything the sheet "Afschrift controleren" shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub file_name: String,
    pub header: Vec<String>,
    pub delimiter: String,
    pub empty: usize,
    pub mapping: Mapping,
    pub rules: Vec<RuleView>,
    pub dedupe: bool,
    pub ledgers: Vec<Ledger>,
    pub ledger: usize,
    pub rows: Vec<Row>,
    pub totals: Totals,
    /// Which version of its proposal this is (`Proposal::revision`): a yes on the sheet names it.
    pub revision: u64,
}

/// What the user changes on the sheet.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Edit {
    Mapping {
        mapping: Mapping,
    },
    Ledger {
        index: usize,
    },
    Dedupe {
        on: bool,
    },
    AddRule {
        test: Test,
    },
    ToggleRule {
        index: usize,
        on: bool,
    },
    RemoveRule {
        index: usize,
    },
    /// Ticks or unticks these lines by hand.
    Tick {
        lines: Vec<usize>,
        included: bool,
    },
    /// Forgets every tick made by hand: the rules decide again.
    ClearTicks,
    /// All the rules there are to be, in their order. One that is there already stays of who made it.
    Rules {
        rules: Vec<(Test, bool)>,
    },
    /// Unticks every line.
    TickNone,
}

/// A rule as an AI client proposes it with `afschrift_inlezen`, and as it gets the sheet back when the user
/// sends the proposal back. Exactly one of the tests is given.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct SkipArg {
    /// Sla regels over waarvan de omschrijving deze tekst bevat (hoofdletters maken niet uit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub omschrijving_bevat: Option<String>,
    /// Sla regels over met een datum tot en met deze dag, JJJJ-MM-DD (bijvoorbeeld omdat het tot daar al geboekt is).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datum_tot_en_met: Option<String>,
    /// Sla regels over met een datum vanaf deze dag, JJJJ-MM-DD.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datum_vanaf: Option<String>,
    /// Sla regels over waarvan deze kolom (de naam uit de kopregel van het bestand) precies `waarde` bevat, bijvoorbeeld één kaart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kolom: Option<String>,
    /// De waarde bij `kolom`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waarde: Option<String>,
    /// Sla regels over met precies dit bedrag in euro (negatief is af).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bedrag: Option<f64>,
    /// Sla alle regels over in één richting: "bij" of "af".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub richting: Option<String>,
    /// true: sla twee regels van dezelfde dag over die tegen elkaar wegvallen (hetzelfde bedrag bij en af).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wegvallend: Option<bool>,
    /// Waarom, in een paar woorden; de gebruiker ziet dit bij de regel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reden: Option<String>,
}

impl Statement {
    /// A rule from a tool's arguments.
    pub fn rule_of(&self, arg: &SkipArg, by: By) -> Result<Rule, String> {
        let day = |text: &str| {
            date(text).ok_or_else(|| {
                format!(
                    "{text} is geen datum; schrijf JJJJ-MM-DD",
                    text = theirs(text)
                )
            })
        };
        let mut tests = Vec::new();
        if let Some(text) = arg.omschrijving_bevat.as_deref().map(str::trim) {
            if text.is_empty() {
                return Err("omschrijving_bevat mag niet leeg zijn".into());
            }
            tests.push(Test::Contains {
                text: text.to_owned(),
            });
        }
        if let Some(text) = &arg.datum_tot_en_met {
            tests.push(Test::Until { date: day(text)? });
        }
        if let Some(text) = &arg.datum_vanaf {
            tests.push(Test::From { date: day(text)? });
        }
        match (&arg.kolom, &arg.waarde) {
            (Some(kolom), Some(waarde)) => tests.push(Test::Column {
                column: self.column(kolom)?,
                value: waarde.trim().to_owned(),
            }),
            (None, None) => {}
            _ => return Err("kolom en waarde horen bij elkaar: geef ze allebei".into()),
        }
        if let Some(bedrag) = arg.bedrag {
            if !bedrag.is_finite() || bedrag.abs() > 1e10 {
                return Err("bedrag is geen geldig bedrag".into());
            }
            tests.push(Test::Amount {
                cents: (bedrag * 100.0).round() as i64,
            });
        }
        match arg
            .richting
            .as_deref()
            .map(|r| r.trim().to_lowercase())
            .as_deref()
        {
            Some("bij") => tests.push(Test::Incoming),
            Some("af") => tests.push(Test::Outgoing),
            Some(other) => {
                return Err(format!(
                    "richting is \"bij\" of \"af\", niet {other}",
                    other = theirs(other)
                ));
            }
            None => {}
        }
        if arg.wegvallend == Some(true) {
            tests.push(Test::Cancelling);
        }
        let mut tests = tests.into_iter();
        match (tests.next(), tests.next()) {
            (Some(test), None) => Ok(Rule {
                test,
                on: true,
                by,
                why: arg.reden.as_deref().map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned),
            }),
            (None, _) => Err("Een regel bij overslaan zegt niet waarop hij let: geef omschrijving_bevat, datum_tot_en_met, datum_vanaf, kolom met waarde, bedrag, richting of wegvallend".into()),
            _ => Err("Een regel bij overslaan let op één ding; maak er meer regels van".into()),
        }
    }

    /// A rule as a tool argument, for the client that gets its proposal back.
    fn arg_of(&self, rule: &Rule) -> SkipArg {
        let mut arg = SkipArg {
            reden: rule.why.clone(),
            ..SkipArg::default()
        };
        match &rule.test {
            Test::Contains { text } => arg.omschrijving_bevat = Some(text.clone()),
            Test::Column { column, value } => {
                arg.kolom = self.table.header.get(*column).cloned();
                arg.waarde = Some(value.clone());
            }
            Test::Until { date } => arg.datum_tot_en_met = Some(iso(*date)),
            Test::From { date } => arg.datum_vanaf = Some(iso(*date)),
            Test::Amount { cents } => arg.bedrag = Some(*cents as f64 / 100.0),
            Test::Incoming => arg.richting = Some("bij".into()),
            Test::Outgoing => arg.richting = Some("af".into()),
            Test::Cancelling => arg.wegvallend = Some(true),
        }
        arg
    }

    pub fn view(&self) -> View {
        let rows = self.rows();
        let totals = self.totals(&rows);
        View {
            file_name: self.file_name.clone(),
            header: self.table.header.clone(),
            delimiter: self.table.delimiter_name().to_owned(),
            empty: self.table.empty,
            mapping: self.mapping.clone(),
            rules: self
                .rules
                .iter()
                .enumerate()
                .map(|(i, rule)| RuleView {
                    rule: rule.clone(),
                    label: rule.label(&self.table.header),
                    count: totals.per_rule[i],
                })
                .collect(),
            dedupe: self.dedupe,
            ledgers: self.ledgers.clone(),
            ledger: self.ledger,
            rows: rows.to_vec(),
            totals,
            revision: 1,
        }
    }

    pub fn info(&self) -> Info {
        let totals = self.totals(&self.rows());
        Info {
            file_name: self.file_name.clone(),
            lines: totals.lines,
            included: totals.included,
            skipped: totals.skipped,
            unreadable: totals.unreadable,
            edition: self.edition,
            giver: self.giver,
        }
    }

    /// It is another version than the one somebody was shown to say yes to, if anybody was.
    pub fn is_another(&mut self) {
        if std::mem::take(&mut self.given_out) {
            self.edition += 1;
        }
    }

    /// All there is of it but the lines that stay out, as it is kept once it does not wait any more.
    pub fn sheet(&self) -> Sheet {
        let rows = self.rows();
        let totals = self.totals(&rows);
        let card = self.card();
        let cell = |row: &Row| {
            let (column, _) = card.as_ref()?;
            row.cells.get(*column).map(|cell| cell.trim().to_owned())
        };
        let lines = rows.iter().filter(|row| row.included).map(|row| SheetLine {
            line: row.line,
            date: row.date.clone().unwrap_or_default(),
            text: row.description.clone(),
            cents: row.cents.unwrap_or_default(),
            card: cell(row),
            before: row.before,
        });
        let rules = self.rules.iter().cloned().zip(totals.per_rule);
        Sheet {
            file_name: self.file_name.clone(),
            bytes: self.bytes,
            sha256: self.sha256.clone(),
            giver: self.giver,
            edition: self.edition,
            named: self.table.header_line.is_some(),
            header: self.table.header.clone(),
            mapping: self.mapping.clone(),
            dedupe: self.dedupe,
            ledgers: self.ledgers.clone(),
            ledger: self.ledger,
            card: card.clone(),
            rules: rules.collect(),
            lines: lines.collect(),
            counts: [
                totals.lines + totals.unreadable,
                totals.included,
                totals.skipped,
                totals.unreadable,
            ],
            incoming: totals.incoming,
            outgoing: totals.outgoing,
            first: totals.all_first,
            last: totals.all_last,
        }
    }

    /// The title of the proposal, which follows what the user ticks.
    pub fn title(&self) -> Words {
        ours!("Afschrift inlezen: {}", theirs(&self.file_name))
    }

    /// The proposal's lines: what the queue shows of the statement.
    pub fn lines(&self) -> Vec<Line> {
        let rows = self.rows();
        let totals = self.totals(&rows);
        let plural = |n: usize| if n == 1 { "regel" } else { "regels" };
        let mut lines = vec![
            line("Bestand", theirs(&self.file_name)),
            line(
                "Herkend als",
                ours!(
                    "csv met {}, {} {} met een datum en een bedrag",
                    self.table.delimiter_name(),
                    totals.lines,
                    plural(totals.lines)
                ),
            ),
            line(
                "Rekening",
                theirs(
                    self.ledgers
                        .get(self.ledger)
                        .map(Ledger::label)
                        .unwrap_or_default(),
                ),
            ),
        ];
        if let Some(way) = self.way() {
            lines.push(line(
                "Af of bij",
                if way.sure {
                    ours!("volgens de kolom {}", theirs(&self.table.header[way.column]))
                } else {
                    ours!(
                        "niet zeker uit de kolom {}: wat daar anders staat dan in het bedrag, blijft eruit",
                        theirs(&self.table.header[way.column])
                    )
                },
            ));
        }
        let period = match (&totals.first, &totals.last) {
            (Some(first), Some(last)) => ours!(
                ", {} t/m {}",
                date(first).map(dutch).unwrap_or_default(),
                date(last).map(dutch).unwrap_or_default()
            ),
            _ => Words::default(),
        };
        lines.push(line(
            "Gaat mee",
            ours!(
                "{}, {} {}{}",
                euro(totals.cents),
                totals.included,
                plural(totals.included),
                period
            ),
        ));
        if totals.skipped > 0 {
            let mut parts: Vec<Words> = self
                .rules
                .iter()
                .enumerate()
                .filter(|(i, rule)| rule.on && totals.per_rule[*i] > 0)
                .map(|(i, rule)| {
                    ours!(
                        "{} ({})",
                        theirs(rule.label(&self.table.header)),
                        totals.per_rule[i]
                    )
                })
                .collect();
            let by_hand = rows.iter().filter(|r| r.out == Some(Out::User)).count();
            if by_hand > 0 {
                parts.push(ours!("zelf uitgezet ({})", by_hand));
            }
            lines.push(line(
                "Overgeslagen",
                ours!(
                    "{} {}: {}",
                    totals.skipped,
                    plural(totals.skipped),
                    Words::join(parts, ", ")
                ),
            ));
        }
        if totals.unreadable > 0 {
            lines.push(line(
                "Niet te lezen",
                ours!(
                    "{} {} zonder datum of bedrag",
                    totals.unreadable,
                    plural(totals.unreadable)
                ),
            ));
        }
        lines.push(line(
            "Ontdubbelen",
            if self.dedupe {
                "aan: e-Boekhouden slaat over wat er al staat"
            } else {
                "uit"
            },
        ));
        let seen = Self::seen_before(&rows);
        if seen > 0 {
            lines.push(line(
                SEEN_BEFORE,
                ours!(
                    "{} van de {} regels in dit bestand {} al eens ingelezen op deze rekening",
                    seen,
                    totals.lines,
                    if seen == 1 { "is" } else { "zijn" }
                ),
            ));
        }
        if !self.dedupe {
            lines.push(line(
                "Let op, niet ontdubbelen",
                "wat er al staat, komt er nog een keer bij",
            ));
        }
        // Every one of them: a yes is to these lines and not to how many there are.
        let along: Vec<Words> = rows
            .iter()
            .filter(|row| row.included)
            .map(|row| {
                ours!(
                    "€ {} op {}: {}",
                    row.cents.map(euro).unwrap_or_default(),
                    row.date
                        .as_deref()
                        .and_then(date)
                        .map(dutch)
                        .unwrap_or_default(),
                    theirs(readable::on_one_line(&row.description))
                )
            })
            .collect();
        if !along.is_empty() {
            lines.push(line(ALONG, Words::join(along, "\n")));
        }
        lines
    }

    /// Takes over what this statement has from e-Boekhouden and from the call, as `made` has it from a moment ago. What the user
    /// left on the sheet stays. What the account it is read in on was called and is called, when that is another: an account
    /// is known by its id, since that is where the lines go.
    pub fn renew(&mut self, made: &Statement) -> Option<(Words, Words)> {
        let was = self.ledgers.get(self.ledger).cloned();
        let same = |l: &Ledger| was.as_ref().is_some_and(|was| was.id == l.id);
        self.ledger = made.ledgers.iter().position(same).unwrap_or(made.ledger);
        self.ledgers = made.ledgers.clone();
        self.file_name = made.file_name.clone();
        self.knows(made.known.clone());
        let now = self.ledgers.get(self.ledger).cloned();
        let label = |ledger: Option<Ledger>| ledger.map_or("(geen)".words(), |l| theirs(l.label()));
        (was != now).then(|| (label(was), label(now)))
    }

    /// One change from the sheet.
    pub fn apply(&mut self, edit: Edit) -> Result<(), String> {
        let gone = || "Die regel staat er niet meer".to_owned();
        match edit {
            Edit::Mapping { mapping } => {
                self.check(&mapping)?;
                self.mapping = mapping;
            }
            Edit::Ledger { index } => {
                if index >= self.ledgers.len() {
                    return Err("Die rekening staat niet in de lijst".into());
                }
                self.ledger = index;
            }
            Edit::Dedupe { on } => self.dedupe = on,
            Edit::AddRule { test } => {
                if self.rules.len() >= MAX_RULES {
                    return Err(format!("Hoogstens {MAX_RULES} regels"));
                }
                self.can_look_at(&test)?;
                if self.rules.iter().any(|r| r.test == test) {
                    return Err("Die regel staat er al".into());
                }
                self.rules.push(Rule {
                    test,
                    on: true,
                    by: By::User,
                    why: None,
                });
            }
            Edit::ToggleRule { index, on } => self.rules.get_mut(index).ok_or_else(gone)?.on = on,
            Edit::RemoveRule { index } => {
                if index >= self.rules.len() {
                    return Err(gone());
                }
                self.rules.remove(index);
            }
            Edit::Tick { lines, included } => {
                // As the rules alone have it: of a line that was unticked by hand the sheet does not say whether a rule leaves it out as well.
                let by_hand = std::mem::take(&mut self.overrides);
                let rows = self.rows();
                self.overrides = by_hand;
                let by_number: BTreeMap<usize, &Row> =
                    rows.iter().map(|row| (row.line, row)).collect();
                for line in lines {
                    // Only a line that can be read in can be ticked; its tick is kept only where it differs
                    // from what the rules say.
                    let Some(row) = by_number.get(&line) else {
                        continue;
                    };
                    if matches!(row.out, Some(Out::BeforeStart | Out::Unreadable { .. })) {
                        continue;
                    }
                    if row.out.is_none() != included {
                        self.overrides.insert(line, included);
                    } else if included || self.overrides.get(&line) == Some(&true) {
                        self.overrides.remove(&line);
                    }
                    // Unticked twice it stays unticked by hand, also when the rule that leaves it out as well goes away.
                }
            }
            Edit::ClearTicks => self.overrides.clear(),
            Edit::Rules { rules } => self.rules = self.ruled(rules)?,
            Edit::TickNone => {
                let lines = self.table.records.iter().map(|one| one.line).collect();
                self.apply(Edit::Tick {
                    lines,
                    included: false,
                })?;
            }
        }
        Ok(())
    }

    /// Whether a rule can look at this in this file.
    fn can_look_at(&self, test: &Test) -> Result<(), String> {
        match test {
            Test::Contains { text } if text.trim().is_empty() => {
                Err("Vul de tekst in waar de regel op let".into())
            }
            Test::Column { column, value }
                if *column >= self.table.header.len() || value.trim().is_empty() =>
            {
                Err("Kies een kolom en vul de waarde in".into())
            }
            Test::Until { date } | Test::From { date }
                if chrono::NaiveDate::from_ymd_opt(date.0, date.1, date.2).is_none() =>
            {
                Err("Dat is geen datum".into())
            }
            _ => Ok(()),
        }
    }

    /// These as the rules of this statement, in their order: one that is there already stays of who made it, with why.
    fn ruled(&self, rules: Vec<(Test, bool)>) -> Result<Vec<Rule>, String> {
        if rules.len() > MAX_RULES {
            return Err(format!("Hoogstens {MAX_RULES} regels"));
        }
        let mut all: Vec<Rule> = Vec::new();
        for (test, on) in rules {
            self.can_look_at(&test)?;
            if all.iter().any(|rule| rule.test == test) {
                return Err("Een regel staat er twee keer in".into());
            }
            let there = self.rules.iter().find(|rule| rule.test == test);
            all.push(Rule {
                on,
                by: there.map_or(By::User, |rule| rule.by),
                why: there.and_then(|rule| rule.why.clone()),
                test,
            });
        }
        Ok(all)
    }

    /// What these rules alone would leave out, without any tick.
    pub fn with_rules(&self, rules: Vec<(Test, bool)>) -> Result<Self, String> {
        Ok(Self {
            rules: self.ruled(rules)?,
            overrides: BTreeMap::new(),
            ..self.clone()
        })
    }

    /// The column with the number of a card, by what it is called, and what stands in it, each once and so many at most.
    pub fn card(&self) -> Option<(usize, Vec<String>)> {
        const MOST: usize = 50;
        let mapping = &self.mapping;
        let named = |c: &usize| {
            let name = self.table.header[*c].to_lowercase();
            let is = ["kaart", "card", "pas"];
            let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).collect();
            is.iter()
                .any(|is| words.iter().any(|word| word.starts_with(is)))
        };
        let free = |c: &usize| ![mapping.date, mapping.description, mapping.amount].contains(c);
        // A number, and not the name of who carries it.
        let numbers = |c: &usize| {
            let cells = self.lines_of(*c);
            !cells.is_empty()
                && cells
                    .iter()
                    .all(|cell| cell.chars().any(|c| c.is_ascii_digit()))
        };
        let column = (0..self.table.header.len())
            .filter(named)
            .filter(free)
            .find(numbers)?;
        let values = self.lines_of(column).into_iter().take(MOST).collect();
        Some((column, values))
    }

    /// What stands in a column from the first line that counts on, each once, in order.
    fn lines_of(&self, column: usize) -> BTreeSet<String> {
        let counts = self.table.records.iter();
        counts
            .filter(|raw| raw.line >= self.mapping.start)
            .filter_map(|raw| raw.cells.get(column))
            .map(|cell| cell.trim().to_owned())
            .filter(|cell| !cell.is_empty())
            .collect()
    }

    /// Takes over what was read in before. A double that e-Boekhouden would not leave out is none it may bring in: then it has to.
    pub fn knows(&mut self, known: Arc<ReadBefore>) {
        self.known = known;
        self.dedupe |= self.doubles();
    }

    /// How many lines that can be read were read in on this account before.
    pub fn seen_before(rows: &[Row]) -> usize {
        rows.iter().filter(|row| row.before).count()
    }

    /// Whether a line goes along that was read in before while e-Boekhouden does not leave it out.
    pub fn doubles(&self) -> bool {
        !self.dedupe && self.rows().iter().any(|row| row.included && row.before)
    }

    /// The account it is read in on now.
    pub fn account(&self) -> Option<&Ledger> {
        self.ledgers.get(self.ledger)
    }

    /// The sheet as it stands, in the words of the tool's own arguments: what an AI client gets when the user
    /// sends the proposal back, so it can make a new one from where the user left off.
    pub fn as_args(&self) -> serde_json::Value {
        let header = &self.table.header;
        let rows = self.rows();
        let lines_where = |want: bool| -> Vec<usize> {
            self.overrides
                .iter()
                .filter(|(_, on)| **on == want)
                .map(|(line, _)| *line)
                .collect()
        };
        serde_json::json!({
            "rekening": self.ledgers.get(self.ledger).map(|l| l.code.clone()),
            "kolommen": {
                "datum": header[self.mapping.date],
                "omschrijving": header[self.mapping.description],
                "bedrag": header[self.mapping.amount],
            },
            "start_regel": self.mapping.start,
            "ontdubbelen": self.dedupe,
            "overslaan": self.rules.iter().filter(|r| r.on).map(|r| self.arg_of(r)).collect::<Vec<_>>(),
            "uitgezette_regels_van_de_gebruiker": self.rules.iter().filter(|r| !r.on).map(|r| self.arg_of(r)).collect::<Vec<_>>(),
            "regels_zelf_uitgevinkt": lines_where(false),
            "regels_zelf_aangevinkt": lines_where(true),
            "gaat_mee": rows.iter().filter(|r| r.included).count(),
        })
    }
}

/// By what a line is known again in another file: what it says, whatever its number or the name of its file.
pub fn key_of(day: Date, text: &str, cents: i64) -> Key {
    use sha2::{Digest, Sha256};
    let text = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let hash = Sha256::digest(format!("{} {cents} {text}", iso(day)).as_bytes());
    Key::from_be_bytes(std::array::from_fn(|at| hash[at]))
}

/// One line that goes to e-Boekhouden.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    pub line: usize,
    pub date: Date,
    pub description: String,
    pub cents: i64,
    /// As of its `Row`.
    pub nth: u32,
}

impl Chosen {
    /// By what it is known again: in another file by what it says with which one it is of those that say the same, and in this file by its number.
    pub fn key(&self) -> (Key, u32, usize) {
        let key = key_of(self.date, &self.description, self.cents);
        (key, self.nth, self.line)
    }
}

impl Statement {
    pub fn new(file_name: &str, bytes: &[u8]) -> Result<Self, String> {
        Self::with(file_name, bytes, Mapping::guess)
    }

    /// With columns of its own: a file can have a column that is not found by what stands in it.
    pub fn with(
        file_name: &str,
        bytes: &[u8],
        mapping: impl FnOnce(&Table) -> Result<Mapping, String>,
    ) -> Result<Self, String> {
        let table = Table::parse(&decode(bytes))?;
        let mapping = mapping(&table)?;
        Ok(Self {
            file_name: file_name.to_owned(),
            bytes: bytes.len(),
            sha256: crate::proposals::sha256(bytes),
            giver: Giver::Client,
            edition: 1,
            given_out: false,
            known: Arc::default(),
            table: Arc::new(table),
            mapping,
            rules: Vec::new(),
            overrides: BTreeMap::new(),
            dedupe: true,
            ledgers: Vec::new(),
            ledger: 0,
            worked: Worked::default(),
        })
    }

    /// The column that says which way the money went, for a bank that gives its amounts without a sign ("Af Bij" of ING). It is found
    /// by its name with at least one word of that kind in it, or by what stands in it when that is nothing else. Of the second it is
    /// only sure when every line has a word and both ways are among them: a column of codes can hold "AF" as well.
    /// Over the whole file, whatever is chosen: another start or another description turns no amount around.
    fn way(&self) -> Option<Way> {
        const NAMES: [&str; 13] = [
            "afbij",
            "bijaf",
            "afofbij",
            "bijofaf",
            "debetcredit",
            "creditdebet",
            "debitcredit",
            "creditdebit",
            "creditdebitindicator",
            "dc",
            "cd",
            "richting",
            "direction",
        ];
        const WORDS: [&str; 7] = ["af", "bij", "debet", "debit", "credit", "dbit", "crdt"];
        let free = |c: &usize| ![self.mapping.date, self.mapping.amount].contains(c);
        let header = self.table.header_line.unwrap_or(0);
        // Each stops at the first cell that settles it: a file can have many lines.
        let cells = |c: usize| {
            let counts = self.table.records.iter();
            let counts = counts.filter(|raw| raw.line > header);
            counts.map(move |raw| raw.cells.get(c).map_or("", |cell| cell.trim()))
        };
        let filled = |c: usize| cells(c).filter(|cell| !cell.is_empty());
        let named = |c: &usize| {
            NAMES.contains(&bare(&self.table.header[*c]).as_str())
                && filled(*c).any(|cell| went_off(cell).is_some())
        };
        let says = |c: &usize| {
            let is = |cell: &str| WORDS.contains(&cell.to_lowercase().as_str());
            filled(*c).next().is_some() && filled(*c).all(is)
        };
        let both = |c: usize| {
            [true, false]
                .iter()
                .all(|off| filled(c).any(|cell| went_off(cell) == Some(*off)))
        };
        let all = || (0..self.table.header.len()).filter(free);
        if let Some(column) = all().find(named) {
            return Some(Way { column, sure: true });
        }
        let column = all().find(says)?;
        let sure = both(column) && cells(column).all(|cell| !cell.is_empty());
        Some(Way { column, sure })
    }

    /// The amount with the sign that the file says elsewhere. What does not say which way it went is no amount: it would come in as the
    /// opposite of what it is.
    fn signed(&self, raw: &Raw, way: Option<Way>) -> Option<i64> {
        const OFF: [&str; 7] = [
            "af",
            "debet",
            "debit",
            "uitgaven",
            "bedragaf",
            "bedragdebet",
            "debetbedrag",
        ];
        const IN: [&str; 7] = [
            "bij",
            "credit",
            "inkomsten",
            "bedragbij",
            "bedragcredit",
            "creditbedrag",
            "creditamount",
        ];
        let cell = |i: usize| raw.cells.get(i).map(String::as_str).unwrap_or("");
        let cents = amount(cell(self.mapping.amount))?;
        if let Some(way) = way {
            return match went_off(cell(way.column)) {
                // Maybe it is no such column, and then the amount is as it stands. Nobody can see which of the two.
                Some(true) if !way.sure => (cents <= 0).then_some(cents),
                Some(true) => Some(-cents.abs()),
                // "Bij" with a minus says two things.
                Some(false) => (cents >= 0).then_some(cents),
                None if !way.sure => Some(cents),
                // A minus says it by itself.
                None => (cents < 0).then_some(cents),
            };
        }
        // A column for each of the two: in the one that it is not stands nothing, or 0,00.
        let name = bare(&self.table.header[self.mapping.amount]);
        match (OFF.contains(&name.as_str()), IN.contains(&name.as_str())) {
            (true, _) => (cents != 0).then_some(-cents.abs()),
            (_, true) => (cents != 0).then_some(cents),
            _ => Some(cents),
        }
    }

    /// The date, description and amount of a record in the chosen columns.
    fn read(&self, raw: &Raw, way: Option<Way>) -> (Option<Date>, String, Option<i64>) {
        let cell = |i: usize| raw.cells.get(i).map(String::as_str).unwrap_or("");
        let description = cell(self.mapping.description)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        (
            date(cell(self.mapping.date)),
            description,
            self.signed(raw, way),
        )
    }

    /// Every line with whether it goes along and why not.
    pub fn rows(&self) -> Arc<Vec<Row>> {
        let mut last = self.worked.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, rows)) = last.as_ref().filter(|(from, _)| from.is(self)) {
            return rows.clone();
        }
        let rows = Arc::new(self.work_out());
        *last = Some((WorkedFrom::of(self), rows.clone()));
        rows
    }

    fn work_out(&self) -> Vec<Row> {
        let way = self.way();
        let records = self.table.records.iter();
        let read: Vec<(Option<Date>, String, Option<i64>)> =
            records.map(|r| self.read(r, way)).collect();
        let live = |i: usize| {
            self.table.records[i].line >= self.mapping.start
                && read[i].0.is_some()
                && read[i].2.is_some()
        };
        // Lines that cancel each other: per day, each line in pairs off with one line out of the same amount.
        let mut cancelled: Vec<Option<usize>> = vec![None; read.len()];
        if self
            .rules
            .iter()
            .any(|r| r.on && r.test == Test::Cancelling)
        {
            let mut open: BTreeMap<(Date, i64), Vec<usize>> = BTreeMap::new();
            for i in (0..read.len()).filter(|&i| live(i)) {
                let (Some(day), Some(cents)) = (read[i].0, read[i].2) else {
                    continue;
                };
                if cents == 0 {
                    continue;
                }
                match open.get_mut(&(day, -cents)).and_then(Vec::pop) {
                    Some(other) => {
                        cancelled[i] = Some(self.table.records[other].line);
                        cancelled[other] = Some(self.table.records[i].line);
                    }
                    None => open.entry((day, cents)).or_default().push(i),
                }
            }
        }
        // Of lines that say the same those that were read in before: by which one it is, and one more of it is another. A file with fewer of them
        // than that has others in their place, for they are as many as were read in.
        // Counted over the whole file, wherever it is chosen to start: else the second would be the first of a file that starts there.
        let mut same: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
        for (i, one) in read.iter().enumerate() {
            if let (Some(day), text, Some(cents)) = one {
                same.entry(key_of(*day, text, *cents)).or_default().push(i);
            }
        }
        let mut before = vec![false; read.len()];
        let mut nth = vec![0_u32; read.len()];
        for (key, all) in same {
            for (at, i) in (1..).zip(&all) {
                nth[*i] = at;
            }
            let none = BTreeSet::new();
            let were = self.known.lines.get(&key).unwrap_or(&none);
            let mut elsewhere = were.iter().filter(|at| **at as usize > all.len()).count();
            for i in all {
                let number = self.table.records[i].line;
                let mut was = self.known.of_this_file.contains(&number) || were.contains(&nth[i]);
                if !was && elsewhere > 0 {
                    elsewhere -= 1;
                    was = true;
                }
                before[i] = was && live(i);
            }
        }
        self.table
            .records
            .iter()
            .enumerate()
            .map(|(i, raw)| {
                let (day, description, cents) = read[i].clone();
                let hit = self.rules.iter().position(|rule| {
                    rule.on
                        && match (&rule.test, day, cents) {
                            (Test::Contains { text }, ..) => {
                                !text.trim().is_empty()
                                    && description
                                        .to_lowercase()
                                        .contains(&text.trim().to_lowercase())
                            }
                            (Test::Column { column, value }, ..) => raw
                                .cells
                                .get(*column)
                                .is_some_and(|c| c.trim().eq_ignore_ascii_case(value.trim())),
                            (Test::Until { date }, Some(day), _) => day <= *date,
                            (Test::From { date }, Some(day), _) => day >= *date,
                            (Test::Amount { cents: want }, _, Some(cents)) => cents == *want,
                            (Test::Incoming, _, Some(cents)) => cents > 0,
                            (Test::Outgoing, _, Some(cents)) => cents < 0,
                            (Test::Cancelling, ..) => cancelled[i].is_some(),
                            _ => false,
                        }
                });
                let fixed = if raw.line < self.mapping.start {
                    Some(Out::BeforeStart)
                } else if day.is_none() {
                    Some(Out::Unreadable {
                        what: "geen datum".into(),
                    })
                } else if cents.is_none() {
                    Some(Out::Unreadable {
                        what: "geen bedrag".into(),
                    })
                } else {
                    None
                };
                let (out, overruled) = match (fixed, self.overrides.get(&raw.line), hit) {
                    (Some(fixed), ..) => (Some(fixed), None),
                    (None, Some(true), hit) => (None, hit),
                    (None, Some(false), _) => (Some(Out::User), None),
                    (None, None, Some(rule)) => (Some(Out::Rule { rule }), None),
                    (None, None, None) => (None, None),
                };
                Row {
                    line: raw.line,
                    cells: raw.cells.clone(),
                    date: day.map(iso),
                    description,
                    cents,
                    included: out.is_none(),
                    out,
                    overruled,
                    pair: cancelled[i],
                    before: before[i],
                    nth: nth[i],
                }
            })
            .collect()
    }

    pub fn totals(&self, rows: &[Row]) -> Totals {
        let mut totals = Totals {
            lines: 0,
            included: 0,
            skipped: 0,
            unreadable: 0,
            cents: 0,
            incoming: 0,
            outgoing: 0,
            all_first: None,
            all_last: None,
            first: None,
            last: None,
            per_rule: vec![0; self.rules.len()],
        };
        for row in rows {
            match &row.out {
                Some(Out::BeforeStart) => continue,
                Some(Out::Unreadable { .. }) => {
                    totals.unreadable += 1;
                    spans(
                        &mut totals.all_first,
                        &mut totals.all_last,
                        row.date.as_deref(),
                    );
                    continue;
                }
                Some(Out::Rule { rule }) => {
                    totals.per_rule[*rule] += 1;
                    totals.skipped += 1;
                }
                Some(Out::User) => totals.skipped += 1,
                None => {
                    totals.included += 1;
                    let cents = row.cents.unwrap_or(0);
                    totals.cents += cents;
                    totals.incoming += cents.max(0);
                    totals.outgoing += cents.min(0);
                    spans(&mut totals.first, &mut totals.last, row.date.as_deref());
                }
            }
            spans(
                &mut totals.all_first,
                &mut totals.all_last,
                row.date.as_deref(),
            );
            totals.lines += 1;
        }
        totals
    }

    /// The lines that go to e-Boekhouden, in the order of the file.
    pub fn chosen(&self) -> Vec<Chosen> {
        self.rows()
            .iter()
            .filter(|row| row.included)
            .filter_map(|row| {
                Some(Chosen {
                    line: row.line,
                    date: date(row.date.as_deref()?)?,
                    description: row.description.clone(),
                    cents: row.cents?,
                    nth: row.nth,
                })
            })
            .collect()
    }

    /// Checks a mapping against this file before it is taken over.
    pub fn check(&self, mapping: &Mapping) -> Result<(), String> {
        mapping.fits(&self.table)
    }

    /// The column with this name, as the file's header has it, whatever the case.
    pub fn column(&self, name: &str) -> Result<usize, String> {
        self.table.column(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: &str = "Accountnummer,Kaartnummer,Naam op kaart,Transactiedatum,Boekingsdatum,Omschrijving,Valuta,Bedrag,Koers,Bedrag in EUR\r\n\
'80000216660,1111,A. Tester,2026-10-27,2026-10-28,KOSTEN TE LATE BETALING,EUR,\"-24,00\",,\"-24,00\"\r\n\
'80000216660,1111,A. Tester,2026-10-26,2026-10-27,BETALING ONTVANGEN - DANK U,EUR,\"2.000,04\",1.0,\"2.000,04\"\r\n\
\r\n\
'80000216660,2222,B. Tester,2026-10-19,2026-10-20,CORRECTIE BETALING,EUR,\"-2.000,04\",,\"-2.000,04\"\r\n\
'80000216660,2222,B. Tester,2026-10-19,2026-10-20,BETALING ONTVANGEN - DANK U,EUR,\"2.000,04\",,\"2.000,04\"\r\n\
'80000216660,1111,A. Tester,2026-10-17,2026-10-18,\"CURSOR, AI POWERED IDE  SAN FRANCISCO\",USD,\"-52,75\",1.093037712,\"-48,26\"\r\n\
'80000216660,1111,A. Tester,2026-06-07,2026-06-08,LARAVEL FORGE NEW YORK,USD,\"-19,00\",1.090700344,\"-17,42\"\r\n";

    fn card() -> Statement {
        Statement::new("kaart.csv", CARD.as_bytes()).unwrap()
    }

    #[test]
    fn reads_amounts_and_dates_the_way_banks_write_them() {
        for (text, cents) in [
            ("-24,00", -2400),
            ("2.000,04", 200_004),
            ("1,234.56", 123_456),
            ("12.5", 1250),
            ("€ 3,10", 310),
            ("3,10-", -310),
            ("+5", 500),
            ("1.000.000", 100_000_000),
            ("1 250,00", 125_000),
            ("'-7,5", -750),
        ] {
            assert_eq!(amount(text), Some(cents), "{text}");
        }
        for text in [
            "",
            "abc",
            "1.093037712",
            "1.2,50",
            "12,345,6",
            "-",
            "1e3",
            "1.000",
            "14,999",
            "0.123",
            "1,234.567",
            "1.234,567",
            "12 50",
            "12€50",
            "12€€50",
            "12€,50",
            "-5-",
            "+12,50-",
            "0.123,45",
        ] {
            assert_eq!(amount(text), None, "{text}");
        }
        for (text, day) in [
            ("2026-11-06", (2026, 11, 6)),
            ("06-11-2026", (2026, 11, 6)),
            ("6/11/2026", (2026, 11, 6)),
            ("20261106", (2026, 11, 6)),
            ("2026-11-06T08:00:00", (2026, 11, 6)),
            ("06.11.2026 08:00", (2026, 11, 6)),
        ] {
            assert_eq!(date(text), Some(day), "{text}");
        }
        for text in [
            "",
            "2026-13-01",
            "31-02-2026",
            "06-11-26",
            "80000216660",
            "1.0",
        ] {
            assert_eq!(date(text), None, "{text}");
        }
        assert_eq!(euro(-941_237), "-9.412,37");
        assert_eq!(euro(5), "0,05");
        assert_eq!(euro(100_000_000), "1.000.000,00");
    }

    fn cents_of(file: &str) -> Vec<Option<i64>> {
        let statement = Statement::new("bank.csv", file.as_bytes()).unwrap();
        let rows = statement.rows();
        let counts = rows.iter().filter(|row| row.out != Some(Out::BeforeStart));
        counts.map(|row| row.cents).collect()
    }

    /// As ING gives it: every amount without a sign, and beside it whether it went off.
    #[test]
    fn money_that_went_off_is_below_zero_when_another_column_says_so() {
        let ing = "\"Datum\";\"Naam / Omschrijving\";\"Rekening\";\"Tegenrekening\";\"Code\";\"Af Bij\";\"Bedrag (EUR)\";\"Mutatiesoort\";\"Mededelingen\";\"Saldo na mutatie\"\n\
            \"20261202\";\"Papierhandel West\";\"NL00BANK0000000001\";\"\";\"BA\";\"Af\";\"84,70\";\"Betaalautomaat\";\"Pas 004\";\"1000,00\"\n\
            \"20261203\";\"Studio Plataan\";\"NL00BANK0000000001\";\"\";\"OV\";\"Bij\";\"1250,00\";\"Overschrijving\";\"Factuur 1042\";\"2250,00\"\n\
            \"20261204\";\"Borg\";\"NL00BANK0000000001\";\"\";\"OV\";\"\";\"50,00\";\"Overschrijving\";\"Onbekend\";\"2300,00\"\n";
        assert_eq!(cents_of(ing), [Some(-8470), Some(125_000), None]);
        let statement = Statement::new("ing.csv", ing.as_bytes()).unwrap();
        let said = statement.lines();
        let said = said.iter().find(|line| line.label == "Af of bij").unwrap();
        assert_eq!(said.value.to_string(), "volgens de kolom «Af Bij»");

        // By its name with a letter, and by its words without a name. A minus that is there already is not turned around.
        let knab = "Transactiedatum;CreditDebet;Bedrag;Omschrijving\n02-12-2026;D;5,00;Koffie\n03-12-2026;C;7,00;Retour\n04-12-2026;C;-1,00;Zo niet\n";
        assert_eq!(cents_of(knab), [Some(-500), Some(700), None]);
        let bare = "02-12-2026;Koffie op de kade;Af;5,00\n03-12-2026;Retour van de kade;Bij;7,00\n04-12-2026;Terras op de kade;Af;-1,00\n";
        assert_eq!(cents_of(bare), [Some(-500), Some(700), Some(-100)]);
        // A letter in a column of another name says nothing of it.
        let code =
            "Datum;Omschrijving;Code;Bedrag\n02-12-2026;Koffie;C;-5,00\n03-12-2026;Retour;D;7,00\n";
        assert_eq!(cents_of(code), [Some(-500), Some(700)]);
    }

    /// What the owner chooses turns no amount around.
    #[test]
    fn another_start_or_description_leaves_every_sign_as_it_is() {
        let file = "Datum;Omschrijving;Af Bij;Bedrag\n20261202;Koffie;Af;5,00\n20261203;Winkel;;10,00\n20261204;Lunch;;-8,00\n";
        let mut statement = Statement::new("bank.csv", file.as_bytes()).unwrap();
        let all = [Some(-500), None, Some(-800)];
        for (description, start) in [(1, 2), (2, 2), (1, 3), (2, 4)] {
            let mapping = Mapping {
                description,
                start,
                ..statement.mapping.clone()
            };
            statement.check(&mapping).unwrap();
            statement.mapping = mapping;
            let cents: Vec<_> = statement
                .rows()
                .iter()
                .skip(1)
                .map(|row| row.cents)
                .collect();
            assert_eq!(cents, all, "{description} {start}");
        }
    }

    /// "AF" can be a code. A line that says two things then stays out, and no amount is turned around.
    #[test]
    fn a_column_that_is_maybe_none_turns_nothing_around() {
        let file = "Datum;Omschrijving;Code;Bedrag\n20261202;Retour;AF;25,00\n20261203;Terugbetaling;;10,00\n20261204;Koffie;AF;-3,00\n";
        assert_eq!(cents_of(file), [None, Some(1000), Some(-300)]);
    }

    /// A column for each of the two ways: the one that is chosen says it, and the lines of the other stay out.
    #[test]
    fn a_column_of_what_went_off_is_below_zero() {
        let file = "Datum;Omschrijving;Debet;Credit\n02-12-2026;Koffie;5,00;0,00\n03-12-2026;Retour;0,00;7,00\n";
        assert_eq!(cents_of(file), [Some(-500), None]);
    }

    /// An amount in two ways tells which column it is, and what was left on the account is never taken for it.
    #[test]
    fn the_balance_is_never_guessed_to_be_the_amount() {
        let file = "Datum;Omschrijving;Bedrag;Saldo\n01-12-2026;Winkel;1.000;2500,00\n02-12-2026;Bakker;-5,00;2495,00\n";
        assert_eq!(cents_of(file), [None, Some(-500)]);
        let table = Table::parse("Datum;Omschrijving;Saldo\n01-12-2026;Winkel;2500,00\n").unwrap();
        assert_eq!(Guess::of(&table).amount, None);
    }

    /// What Gideon's own reader makes of the same (`contract/statement-import/reading.json` of gideon-app).
    #[test]
    fn reads_what_the_contract_says_as_it_says_it() {
        let all = include_str!("owner/contract/import-reading.json");
        let all: serde_json::Value = serde_json::from_str(all).unwrap();
        let each = |name: &str| all[name].as_array().unwrap().clone();
        for one in each("days") {
            let read = date(one[0].as_str().unwrap()).map(iso);
            assert_eq!(read.as_deref(), one[1].as_str(), "{one}");
        }
        for one in each("amounts") {
            let read = amount(one[0].as_str().unwrap()).map(|cents| cents.to_string());
            assert_eq!(read.as_deref(), one[1].as_str(), "{one}");
        }
        for one in each("bytes") {
            let hex = one["hex"].as_str().unwrap();
            let bytes = (0..hex.len()).step_by(2);
            let bytes = bytes.map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap());
            assert_eq!(decode(&bytes.collect::<Vec<u8>>()), one["text"], "{one}");
        }
        for one in each("files") {
            let table = Table::parse(one["text"].as_str().unwrap()).unwrap();
            let separator = match table.delimiter {
                ';' => "semicolon",
                '\t' => "tab",
                _ => "comma",
            };
            assert_eq!(one["separator"], separator, "{}", one["what"]);
            let lines = table.records.iter();
            let lines = lines.map(|raw| serde_json::json!({"line": raw.line, "cells": raw.cells}));
            assert_eq!(
                one["lines"],
                lines.collect::<serde_json::Value>(),
                "{}",
                one["what"]
            );
        }
    }

    #[test]
    fn reads_a_csv_with_quotes_empty_lines_and_its_own_delimiter() {
        let table = Table::parse(CARD).unwrap();
        assert_eq!(
            (table.delimiter, table.header_line, table.empty),
            (',', Some(1), 1)
        );
        assert_eq!(table.records.len(), 7);
        // The line numbers are those of the file: the empty line 4 is counted.
        assert_eq!(
            table.records.iter().map(|r| r.line).collect::<Vec<_>>(),
            [1, 2, 3, 5, 6, 7, 8]
        );
        assert_eq!(
            table.records[5].cells[5],
            "CURSOR, AI POWERED IDE  SAN FRANCISCO"
        );
        let semi = Table::parse("Datum;Naam;Bedrag\n01-02-2026;\"Regel met \"\"quote\"\" en\nbreuk\";1,50\n02-02-2026;B;-2,00").unwrap();
        assert_eq!((semi.delimiter, semi.records.len()), (';', 3));
        assert_eq!(semi.records[1].cells[1], "Regel met \"quote\" en\nbreuk");
        assert_eq!(
            semi.records[2].line, 4,
            "a break inside quotes counts as a line"
        );
        let bare = Table::parse("01-02-2026\tA\t1,50\n02-02-2026\tB\t2,50").unwrap();
        assert_eq!((bare.delimiter, bare.header_line), ('\t', None));
        assert_eq!(bare.header, ["Kolom 1", "Kolom 2", "Kolom 3"]);
        assert!(Table::parse("a\nb").unwrap_err().contains("één kolom"));
        assert!(Table::parse("\n\n").unwrap_err().contains("geen regels"));
        assert!(
            Table::parse("a;\"b\n1;2")
                .unwrap_err()
                .contains("aanhalingsteken")
        );
        assert_eq!(decode(b"\xef\xbb\xbfa;b"), "a;b");
        assert_eq!(decode(b"caf\xe9 \x80 5"), "café € 5");
    }

    #[test]
    fn guesses_the_columns_of_a_card_statement() {
        let statement = card();
        let m = &statement.mapping;
        assert_eq!(statement.table.header[m.date], "Transactiedatum");
        assert_eq!(statement.table.header[m.description], "Omschrijving");
        // Not "Bedrag" (in the currency of the purchase) and not "Koers".
        assert_eq!(statement.table.header[m.amount], "Bedrag in EUR");
        assert_eq!(m.start, 2);
        let rows = statement.rows();
        assert_eq!(rows.len(), 7);
        assert_eq!(rows[0].out, Some(Out::BeforeStart));
        assert_eq!(
            rows[5].description, "CURSOR, AI POWERED IDE SAN FRANCISCO",
            "runs of spaces become one"
        );
        assert_eq!(
            (rows[5].date.as_deref(), rows[5].cents),
            (Some("2026-10-17"), Some(-4826))
        );
        let totals = statement.totals(&rows);
        assert_eq!((totals.lines, totals.included, totals.skipped), (6, 6, 0));
        assert_eq!(
            totals.cents,
            -2400 + 200_004 - 200_004 + 200_004 - 4826 - 1742
        );
        assert_eq!(
            (totals.first.as_deref(), totals.last.as_deref()),
            (Some("2026-06-07"), Some("2026-10-27"))
        );
        assert!(
            Statement::new("x.csv", b"a;b\nc;d")
                .unwrap_err()
                .contains("geen kolom met een datum")
        );
    }

    #[test]
    fn rules_leave_lines_out_and_a_tick_goes_above_a_rule() {
        let mut statement = card();
        let rule = |test| Rule {
            test,
            on: true,
            by: By::Client,
            why: None,
        };
        statement.rules = vec![
            rule(Test::Until { date: (2026, 6, 7) }),
            rule(Test::Contains {
                text: "betaling ontvangen".into(),
            }),
            rule(Test::Contains {
                text: "CORRECTIE BETALING".into(),
            }),
        ];
        let rows = statement.rows();
        let out: Vec<Option<Out>> = rows.iter().map(|r| r.out.clone()).collect();
        assert_eq!(
            out,
            [
                Some(Out::BeforeStart),
                None,
                Some(Out::Rule { rule: 1 }),
                Some(Out::Rule { rule: 2 }),
                Some(Out::Rule { rule: 1 }),
                None,
                Some(Out::Rule { rule: 0 }),
            ]
        );
        let totals = statement.totals(&rows);
        assert_eq!(
            (totals.included, totals.skipped, totals.per_rule.clone()),
            (2, 4, vec![1, 2, 1])
        );
        assert_eq!(totals.cents, -2400 - 4826);
        // A rule that is off does nothing; a tick brings a line back and an untick takes one out.
        statement.rules[2].on = false;
        statement.overrides.insert(3, true);
        statement.overrides.insert(2, false);
        let rows = statement.rows();
        assert_eq!(rows[3].out, None, "the rule is off");
        assert_eq!((rows[2].included, rows[2].overruled), (true, Some(1)));
        assert_eq!(rows[1].out, Some(Out::User));
        // What goes out is exactly what is ticked.
        let chosen = statement.chosen();
        assert_eq!(chosen.iter().map(|c| c.line).collect::<Vec<_>>(), [3, 5, 7]);
        assert_eq!(
            chosen[2],
            Chosen {
                line: 7,
                date: (2026, 10, 17),
                description: "CURSOR, AI POWERED IDE SAN FRANCISCO".into(),
                cents: -4826,
                nth: 1,
            }
        );
        assert_eq!(
            statement.rules[0].label(&statement.table.header),
            "Datum t/m 07-06-2026"
        );
        assert_eq!(
            Rule {
                test: Test::Column {
                    column: 1,
                    value: "2222".into()
                },
                on: true,
                by: By::User,
                why: None
            }
            .label(&statement.table.header),
            "Kaartnummer is 2222"
        );
    }

    #[test]
    fn two_lines_of_a_day_that_cancel_each_other_go_out_as_a_pair() {
        let mut statement = card();
        statement.rules = vec![Rule {
            test: Test::Cancelling,
            on: true,
            by: By::User,
            why: None,
        }];
        let rows = statement.rows();
        // 19-10: -2.000,04 and +2.000,04. The +2.000,04 of 26-10 has no partner on its day.
        let out: Vec<usize> = rows
            .iter()
            .filter(|r| r.out == Some(Out::Rule { rule: 0 }))
            .map(|r| r.line)
            .collect();
        assert_eq!(out, [5, 6]);
        let column = Rule {
            test: Test::Column {
                column: 1,
                value: "2222".into(),
            },
            on: true,
            by: By::User,
            why: None,
        };
        statement.rules = vec![
            column,
            Rule {
                test: Test::Outgoing,
                on: true,
                by: By::User,
                why: None,
            },
        ];
        let rows = statement.rows();
        assert_eq!(
            rows.iter()
                .filter(|r| r.included)
                .map(|r| r.line)
                .collect::<Vec<_>>(),
            [3]
        );
    }

    #[test]
    fn a_line_without_a_date_or_amount_cannot_be_ticked_and_the_start_line_moves() {
        let mut statement = Statement::new(
            "bank.csv",
            b"Datum;Omschrijving;Bedrag\n01-02-2026;A;1,50\ntotaal;;\n02-02-2026;B;-2,00\n03-02-2026;C;n.v.t.\n04-02-2026;D;3,00\n05-02-2026;E;4,00\n06-02-2026;F;5,00\n07-02-2026;G;6,00\n08-02-2026;H;7,00\n09-02-2026;I;8,00\n10-02-2026;J;9,00\n11-02-2026;K;1,00\n12-02-2026;L;2,00",
        )
        .unwrap();
        statement.overrides.insert(3, true);
        let rows = statement.rows();
        assert_eq!(
            rows[2].out,
            Some(Out::Unreadable {
                what: "geen datum".into()
            })
        );
        assert_eq!(
            rows[4].out,
            Some(Out::Unreadable {
                what: "geen bedrag".into()
            })
        );
        assert_eq!(statement.totals(&rows).unreadable, 2);
        let mut later = statement.mapping.clone();
        later.start = 6;
        statement.check(&later).unwrap();
        statement.mapping = later;
        let rows = statement.rows();
        assert_eq!(
            rows.iter()
                .filter(|r| r.out == Some(Out::BeforeStart))
                .count(),
            5
        );
        assert_eq!(statement.totals(&rows).included, 9);
        let mut wrong = statement.mapping.clone();
        wrong.amount = wrong.date;
        assert!(statement.check(&wrong).unwrap_err().contains("eigen kolom"));
        wrong = statement.mapping.clone();
        wrong.start = 99;
        assert!(
            statement
                .check(&wrong)
                .unwrap_err()
                .contains("tussen 1 en 14")
        );
        assert_eq!(statement.column("bedrag"), Ok(2));
        assert!(
            statement
                .column("Saldo")
                .unwrap_err()
                .contains("«Datum», «Omschrijving», «Bedrag»")
        );
    }

    #[test]
    fn the_sheet_edits_the_statement_and_says_what_it_shows() {
        let mut statement = card();
        statement.ledgers = vec![
            Ledger {
                id: 11,
                code: "1010".into(),
                name: "Bank".into(),
            },
            Ledger {
                id: 18,
                code: "1820".into(),
                name: "Credit card".into(),
            },
        ];
        let proposed = [
            SkipArg {
                datum_tot_en_met: Some("2026-06-07".into()),
                reden: Some(" al geboekt ".into()),
                ..SkipArg::default()
            },
            SkipArg {
                omschrijving_bevat: Some("BETALING ONTVANGEN".into()),
                ..SkipArg::default()
            },
            SkipArg {
                kolom: Some("kaartnummer".into()),
                waarde: Some("2222".into()),
                ..SkipArg::default()
            },
        ];
        for arg in &proposed {
            let rule = statement.rule_of(arg, By::Client).unwrap();
            statement.rules.push(rule);
        }
        assert_eq!(statement.rules[0].why.as_deref(), Some("al geboekt"));
        for (arg, part) in [
            (SkipArg::default(), "zegt niet waarop hij let"),
            (
                SkipArg {
                    wegvallend: Some(true),
                    richting: Some("af".into()),
                    ..SkipArg::default()
                },
                "één ding",
            ),
            (
                SkipArg {
                    kolom: Some("Kaartnummer".into()),
                    ..SkipArg::default()
                },
                "horen bij elkaar",
            ),
            (
                SkipArg {
                    kolom: Some("Saldo".into()),
                    waarde: Some("1".into()),
                    ..SkipArg::default()
                },
                "geen kolom",
            ),
            (
                SkipArg {
                    datum_vanaf: Some("gisteren".into()),
                    ..SkipArg::default()
                },
                "geen datum",
            ),
            (
                SkipArg {
                    richting: Some("op".into()),
                    ..SkipArg::default()
                },
                "\"bij\" of \"af\"",
            ),
        ] {
            let error = statement.rule_of(&arg, By::Client).unwrap_err();
            assert!(error.contains(part), "{error}");
        }
        statement.apply(Edit::Ledger { index: 1 }).unwrap();
        assert!(statement.apply(Edit::Ledger { index: 2 }).is_err());
        statement
            .apply(Edit::AddRule {
                test: Test::Contains {
                    text: "kosten".into(),
                },
            })
            .unwrap();
        assert!(
            statement
                .apply(Edit::AddRule {
                    test: Test::Contains {
                        text: "kosten".into()
                    }
                })
                .unwrap_err()
                .contains("staat er al")
        );
        assert!(
            statement
                .apply(Edit::AddRule {
                    test: Test::Contains { text: " ".into() }
                })
                .is_err()
        );
        statement
            .apply(Edit::ToggleRule {
                index: 2,
                on: false,
            })
            .unwrap();
        // Line 3 is out by a rule: ticking it is kept. Line 7 is in: ticking it again keeps nothing.
        statement
            .apply(Edit::Tick {
                lines: vec![3, 7, 1, 99],
                included: true,
            })
            .unwrap();
        statement
            .apply(Edit::Tick {
                lines: vec![7],
                included: false,
            })
            .unwrap();
        assert_eq!(statement.overrides, BTreeMap::from([(3, true), (7, false)]));
        let view = statement.view();
        assert_eq!(
            view.rules
                .iter()
                .map(|r| (r.label.as_str(), r.count, r.rule.by))
                .collect::<Vec<_>>(),
            [
                ("Datum t/m 07-06-2026", 1, By::Client),
                ("Omschrijving bevat BETALING ONTVANGEN", 1, By::Client),
                ("Kaartnummer is 2222", 0, By::Client),
                ("Omschrijving bevat kosten", 1, By::User),
            ]
        );
        assert_eq!((view.totals.included, view.totals.skipped), (2, 4));
        assert_eq!(
            statement.info(),
            Info {
                file_name: "kaart.csv".into(),
                lines: 6,
                included: 2,
                skipped: 4,
                unreadable: 0,
                edition: 1,
                giver: Giver::Client,
            }
        );
        let lines: Vec<(String, String)> = statement
            .lines()
            .into_iter()
            .map(|l| (l.label.to_string(), l.value.to_string()))
            .collect();
        assert_eq!(lines[2], ("Rekening".into(), "«1820 Credit card»".into()));
        assert_eq!(
            lines[3],
            (
                "Gaat mee".into(),
                "0,00, 2 regels, 19-10-2026 t/m 26-10-2026".into()
            )
        );
        assert_eq!(
            lines[4].1,
            "4 regels: «Datum t/m 07-06-2026» (1), «Omschrijving bevat BETALING ONTVANGEN» (1), «Omschrijving bevat kosten» (1), zelf uitgezet (1)"
        );
        // Each line that goes along, and none that does not.
        let along = lines.last().unwrap();
        assert_eq!(along.0, "De regels die meegaan");
        assert_eq!(along.1.lines().count(), 2, "{}", along.1);
        assert!(
            along
                .1
                .starts_with("€ 2.000,04 op 26-10-2026: «BETALING ONTVANGEN")
                && along.1.contains("\n€ -2.000,04 op 19-10-2026: «CORRECTIE"),
            "{}",
            along.1
        );
        // Unticking what a rule leaves out anyway forgets the tick; a tick is cleared when it says what the rules say.
        statement
            .apply(Edit::Tick {
                lines: vec![3],
                included: false,
            })
            .unwrap();
        assert_eq!(statement.overrides, BTreeMap::from([(7, false)]));
        // Unticked by hand, and then a rule leaves it out as well: one tick brings it back.
        let mut both = statement.clone();
        let test = Test::Contains {
            text: "CORRECTIE".into(),
        };
        let line = both.rows().iter().find(|row| row.included).unwrap().line;
        let tick = |included| Edit::Tick {
            lines: vec![line],
            included,
        };
        both.apply(tick(false)).unwrap();
        both.apply(Edit::AddRule { test }).unwrap();
        both.apply(tick(true)).unwrap();
        let row = |sheet: &Statement| {
            let rows = sheet.rows();
            rows.iter().find(|row| row.line == line).unwrap().clone()
        };
        assert!(row(&both).included && row(&both).overruled.is_some());
        both.apply(tick(false)).unwrap();
        assert!(matches!(row(&both).out, Some(Out::Rule { .. })));
        // Unticked before the rule and once more after it: without the rule it stays out.
        let rule = both.rules.len() - 1;
        both.apply(Edit::ToggleRule {
            index: rule,
            on: false,
        })
        .unwrap();
        both.apply(tick(false)).unwrap();
        both.apply(Edit::ToggleRule {
            index: rule,
            on: true,
        })
        .unwrap();
        both.apply(tick(false)).unwrap();
        both.apply(Edit::RemoveRule { index: rule }).unwrap();
        assert!(matches!(row(&both).out, Some(Out::User)));
        let args = statement.as_args();
        assert_eq!(args["rekening"], "1820");
        assert_eq!(args["kolommen"]["bedrag"], "Bedrag in EUR");
        assert_eq!(
            args["overslaan"][0],
            serde_json::json!({"datum_tot_en_met": "2026-06-07", "reden": "al geboekt"})
        );
        assert_eq!(
            args["uitgezette_regels_van_de_gebruiker"][0],
            serde_json::json!({"kolom": "Kaartnummer", "waarde": "2222"})
        );
        assert_eq!(args["regels_zelf_uitgevinkt"], serde_json::json!([7]));
        statement.apply(Edit::RemoveRule { index: 3 }).unwrap();
        statement.apply(Edit::ClearTicks).unwrap();
        assert!(statement.apply(Edit::RemoveRule { index: 9 }).is_err());
        let wire: Edit = serde_json::from_value(
            serde_json::json!({"kind": "addRule", "test": {"kind": "until", "date": [2026, 6, 7]}}),
        )
        .unwrap();
        assert_eq!(
            wire,
            Edit::AddRule {
                test: Test::Until { date: (2026, 6, 7) }
            }
        );
    }
}
