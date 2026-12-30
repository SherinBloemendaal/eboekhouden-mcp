//! What the tools that change an account's books send to e-Boekhouden, and how the user sees it first.
//!
//! Every shape here was taken from e-Boekhouden's own web app and checked against a real administration
//! (2026-11-11): the mutatie screens (`POST`/`PUT mutatie`), the invoice form (`factuur/model`) and the
//! subscription form (`abonnement/model`). Nothing in this file talks to e-Boekhouden: it turns a tool's
//! arguments, plus what was read from the books, into a request body and a summary. tools.rs sends it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::approvals::{Line, line};
use crate::facts::{self, Cents, Facts};
use crate::sepa::{Debited, debited};
use crate::tools::{dashed, parse_date};
use crate::words::{Said, Words, figures, theirs, theirs_or};

type Date = (i32, u32, u32);

/// A request body with the words the user approves it by.
#[derive(Debug)]
pub struct Built {
    pub body: Value,
    pub title: Words,
    pub lines: Vec<Line>,
}

// ---------------------------------------------------------------- the books

/// A grootboekrekening, as tools name it (by `code`) and as the API wants it (by `id`).
#[derive(Clone, Debug, PartialEq)]
pub struct Rekening {
    pub id: u64,
    pub code: String,
    pub naam: String,
    pub categorie: String,
}

impl Rekening {
    /// Its code and its name. Those are the words of who made it, and an AI client can make one.
    fn label(&self) -> Words {
        theirs(format!("{} {}", self.code, self.naam))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Btw {
    pub code: String,
    pub naam: String,
    pub percentage: f64,
    /// "INK", "VERK" or "" (Geen btw).
    pub soort: String,
}

/// A kostenplaats as `GET kostenplaats` lists it: a node in a tree, named by its path ("Projecten>Noord").
#[derive(Clone, Debug, PartialEq)]
pub struct Kostenplaats {
    pub id: u64,
    pub omschrijving: String,
    /// 0 for one at the top of the tree.
    pub parent: u64,
    pub actief: bool,
    pub pad: String,
}

/// The kostenplaatsen of `GET kostenplaats` (e-Boekhouden's own list, `getAll` of its kostenplaats service).
pub fn kostenplaatsen_from_api(list: &Value) -> Result<Vec<Kostenplaats>, String> {
    let rows = list
        .as_array()
        .ok_or("De kostenplaatsen van e-Boekhouden hebben een onbekende vorm")?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            let omschrijving = row
                .get("omschrijving")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            Some(Kostenplaats {
                id: row.get("id")?.as_u64()?,
                pad: row
                    .get("volledigPad")
                    .and_then(Value::as_str)
                    .filter(|p| !p.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| omschrijving.clone()),
                omschrijving,
                parent: row
                    .get("parentKostenplaatsId")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                actief: row.get("actief").and_then(Value::as_bool).unwrap_or(true),
            })
        })
        .collect())
}

/// Whether one of the lines a mutatie tool was given names a kostenplaats: only then are the kostenplaatsen
/// read and checked.
pub fn names_kostenplaats(regels: Option<&[RegelArg]>) -> bool {
    regels.is_some_and(|r| r.iter().any(|r| r.kostenplaats_id.unwrap_or(0) > 0))
}

/// Whether a mutatie as `GET mutatie/nr/{nr}/model` gives it has a kostenplaats on one of its lines.
pub fn model_has_kostenplaats(model: &Value) -> bool {
    model
        .get("mutatieRegels")
        .and_then(Value::as_array)
        .is_some_and(|rows| {
            rows.iter()
                .any(|r| r.get("kostenplaats").and_then(Value::as_u64).unwrap_or(0) > 0)
        })
}

/// The rekeningschema and the btw codes of one administration, read before a change is built.
#[derive(Clone, Debug, Default)]
pub struct Books {
    pub rekeningen: Vec<Rekening>,
    pub btw: Vec<Btw>,
    /// Read only for a mutatie that has a kostenplaats on a line (tools.rs); empty otherwise.
    pub kostenplaatsen: Vec<Kostenplaats>,
    /// The names of the relaties this change is about, by their id, as far as they were read (`EbMcp::relatie_namen`).
    pub relaties: std::collections::BTreeMap<u64, String>,
}

impl Books {
    /// From `grootboekrekening/gridtable` (rows as lists, names in `colMetadata`) and `btwinfo/all`.
    pub fn from_api(grootboek: &Value, btw: &Value) -> Result<Self, String> {
        let columns: Vec<&str> = grootboek
            .get("colMetadata")
            .and_then(Value::as_array)
            .map(|c| c.iter().filter_map(|x| x.get("name")?.as_str()).collect())
            .unwrap_or_default();
        let at = |name: &str| columns.iter().position(|c| *c == name);
        let (Some(id), Some(code), Some(naam), Some(categorie)) =
            (at("id"), at("code"), at("omschrijving"), at("categorie"))
        else {
            return Err("Het rekeningschema van e-Boekhouden heeft een onbekende vorm".into());
        };
        let inactief = at("inactief");
        let rekeningen = grootboek
            .get("data")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(Value::as_array)
                    .filter(|row| {
                        !inactief
                            .and_then(|i| row.get(i))
                            .is_some_and(|v| v.as_bool() == Some(true) || v.as_u64() == Some(1))
                    })
                    .filter_map(|row| {
                        Some(Rekening {
                            id: row.get(id)?.as_u64()?,
                            code: row.get(code)?.as_str()?.trim().to_owned(),
                            naam: row.get(naam)?.as_str().unwrap_or_default().to_owned(),
                            categorie: row.get(categorie)?.as_str().unwrap_or_default().to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let btw = btw
            .as_array()
            .map(|codes| {
                codes
                    .iter()
                    .filter_map(|c| {
                        Some(Btw {
                            code: c.get("code")?.as_str()?.to_owned(),
                            naam: c
                                .get("omschrijving")?
                                .as_str()
                                .unwrap_or_default()
                                .to_owned(),
                            percentage: c.get("percentage").and_then(Value::as_f64).unwrap_or(0.0),
                            soort: c
                                .get("soort")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            rekeningen,
            btw,
            kostenplaatsen: Vec::new(),
            relaties: Default::default(),
        })
    }

    /// A kostenplaats a line may carry: one of the administration, and active (e-Boekhouden's own picker
    /// refuses an inactive one).
    fn kostenplaats(&self, id: u64) -> Result<&Kostenplaats, String> {
        if self.kostenplaatsen.is_empty() {
            return Err("Deze administratie heeft geen kostenplaatsen".into());
        }
        let found = self
            .kostenplaatsen
            .iter()
            .find(|k| k.id == id)
            .ok_or_else(|| {
                format!("Geen kostenplaats met id {id} in deze administratie (zie kostenplaatsen)")
            })?;
        if !found.actief {
            return Err(format!("Kostenplaats {} is inactief", found.pad));
        }
        Ok(found)
    }

    fn kostenplaats_label(&self, id: u64) -> Words {
        match self.kostenplaatsen.iter().find(|k| k.id == id) {
            Some(k) => theirs(&k.pad),
            None => ours!("id {}", id),
        }
    }

    pub fn rekening(&self, code: &str) -> Result<&Rekening, String> {
        let code = code.trim();
        self.rekeningen
            .iter()
            .find(|r| r.code == code)
            .ok_or_else(|| {
                format!(
                    "Geen grootboekrekening met code {code} in deze administratie",
                    code = theirs(code)
                )
            })
    }

    fn by_id(&self, id: u64) -> Option<&Rekening> {
        self.rekeningen.iter().find(|r| r.id == id)
    }

    /// The one rekening of a category (Debiteuren, Crediteuren), for the screens that pick it by themselves.
    fn only(&self, categorie: &str, what: &str) -> Result<&Rekening, String> {
        let found: Vec<&Rekening> = self
            .rekeningen
            .iter()
            .filter(|r| r.categorie.eq_ignore_ascii_case(categorie))
            .collect();
        match found.as_slice() {
            [one] => Ok(one),
            [] => Err(format!("Deze administratie heeft geen {what}")),
            more => Err(format!(
                "Deze administratie heeft meerdere {what}en: geef met rekening aan welke ({})",
                more.iter()
                    .map(|r| r.code.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    pub fn debiteuren(&self) -> Result<&Rekening, String> {
        self.only("Debiteuren", "debiteurenrekening")
    }

    fn crediteuren(&self) -> Result<&Rekening, String> {
        self.only("Crediteuren", "crediteurenrekening")
    }

    pub fn btw(&self, code: &str) -> Result<&Btw, String> {
        let code = code.trim();
        self.btw
            .iter()
            .find(|b| b.code.eq_ignore_ascii_case(code))
            .ok_or_else(|| {
                format!(
                    "Onbekende btw-code {code}. Kies uit: {}",
                    self.btw
                        .iter()
                        .map(|b| theirs(&b.code).to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    code = theirs(code)
                )
            })
    }

    /// "812 Houthandel De Eik": the number first, since two can have one name.
    fn relatie_label(&self, id: u64) -> Words {
        relatie_label(id, self.relaties.get(&id))
    }

    /// The name of the relatie of this invoice, when that is one of those that were looked up.
    pub fn relatie_van(&self, factuur: &Value) -> Option<String> {
        self.relaties.get(&factuur["relatieId"].as_u64()?).cloned()
    }

    fn relation(&self, id: u64) -> facts::Relation {
        facts::Relation {
            id,
            name: self.relaties.get(&id).cloned(),
        }
    }

    pub(crate) fn ledger(&self, id: u64) -> facts::Ledger {
        match self.by_id(id) {
            Some(r) => facts::Ledger {
                code: r.code.clone(),
                name: r.naam.clone(),
            },
            None => facts::Ledger {
                code: String::new(),
                name: format!("rekening {id}"),
            },
        }
    }

    fn label(&self, id: u64) -> Words {
        match self.by_id(id) {
            Some(r) => r.label(),
            None => ours!("rekening {}", id),
        }
    }
}

// ---------------------------------------------------------------- small helpers

fn round2(amount: f64) -> f64 {
    round_cents(amount)
}

/// An amount in whole cents, rounded the way e-Boekhouden's own forms do it (`round(n, 2)` in the web app):
/// the amount in cents is first written with three decimals, which takes the float error out, and then
/// goes up from a first decimal of 5, away from zero. So 3,50 plus 21% (4,235, held as 423.49999999999994
/// cents) becomes 4,24 as on their screen, where plain rounding gives 4,23.
pub(crate) fn round_cents(amount: f64) -> f64 {
    let text = format!("{:.3}", amount * 100.0);
    let Some((whole, decimals)) = text.split_once('.') else {
        return amount;
    };
    let negative = whole.starts_with('-');
    let cents: f64 = whole.parse().unwrap_or(0.0);
    let up = decimals.as_bytes().first().is_some_and(|d| *d >= b'5');
    let cents = match (up, negative) {
        (true, true) => cents - 1.0,
        (true, false) => cents + 1.0,
        (false, _) => cents,
    };
    let rounded = cents / 100.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

fn round4(amount: f64) -> f64 {
    (amount * 10_000.0).round() / 10_000.0
}

/// "1.234,50" would mislead next to e-Boekhouden's own "1234,50"; this is its plain form.
pub fn euro(amount: f64) -> Words {
    figures(format!("{:.2}", round2(amount)).replace('.', ","))
}

/// The price of one of something, with every decimal it goes out with.
pub fn price(amount: f64) -> Words {
    match round2(amount) == amount {
        true => euro(amount),
        false => quantity(amount),
    }
}

/// How many of something: with a comma and never a point, that would make thousands of it.
pub(crate) fn quantity(many: f64) -> Words {
    figures(many.to_string().replace('.', ","))
}

pub(crate) fn dutch((y, m, d): Date) -> Words {
    figures(format!("{d:02}-{m:02}-{y}"))
}

fn date_object((y, m, d): Date) -> Value {
    json!({"day": d, "month": m, "year": y})
}

/// A date as the API gives it: "2026-11-06T00:00:00" or {"day":6,"month":11,"year":2026}.
pub(crate) fn date_of(value: &Value) -> Option<Date> {
    if let Some(text) = value.as_str() {
        return parse_date(text.get(..10)?).ok();
    }
    let part = |name: &str| value.get(name).and_then(Value::as_u64);
    let (y, m, d) = (part("year")?, part("month")?, part("day")?);
    (y > 1).then_some((y as i32, m as u32, d as u32))
}

fn amount(value: f64, what: &str) -> Result<f64, String> {
    if !value.is_finite() || value.abs() > 1e11 {
        return Err(format!("{what} is geen geldig bedrag"));
    }
    Ok(round2(value))
}

fn text(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

// ---------------------------------------------------------------- mutaties

/// The seven kinds of mutatie of e-Boekhouden's three entry screens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Soort {
    /// Invoeren > Facturen: een inkoopfactuur.
    FactuurOntvangen,
    /// Invoeren > Facturen: een verkoopfactuur.
    FactuurVerstuurd,
    /// Invoeren > Afschrift/bonnetjes: een klant betaalt een factuur.
    FactuurbetalingOntvangen,
    /// Invoeren > Afschrift/bonnetjes: een factuur van een leverancier betalen.
    FactuurbetalingVerstuurd,
    /// Invoeren > Afschrift/bonnetjes.
    GeldOntvangen,
    /// Invoeren > Afschrift/bonnetjes.
    GeldUitgegeven,
    /// Invoeren > Memoriaal.
    Memoriaal,
}

impl Soort {
    pub fn nr(self) -> u8 {
        match self {
            Self::FactuurOntvangen => 1,
            Self::FactuurVerstuurd => 2,
            Self::FactuurbetalingOntvangen => 3,
            Self::FactuurbetalingVerstuurd => 4,
            Self::GeldOntvangen => 5,
            Self::GeldUitgegeven => 6,
            Self::Memoriaal => 7,
        }
    }

    pub(crate) fn from_nr(nr: u64) -> Option<Self> {
        Some(match nr {
            1 => Self::FactuurOntvangen,
            2 => Self::FactuurVerstuurd,
            3 => Self::FactuurbetalingOntvangen,
            4 => Self::FactuurbetalingVerstuurd,
            5 => Self::GeldOntvangen,
            6 => Self::GeldUitgegeven,
            7 => Self::Memoriaal,
            _ => return None,
        })
    }

    pub fn naam(self) -> &'static str {
        match self {
            Self::FactuurOntvangen => "Factuur ontvangen",
            Self::FactuurVerstuurd => "Factuur verstuurd",
            Self::FactuurbetalingOntvangen => "Factuurbetaling ontvangen",
            Self::FactuurbetalingVerstuurd => "Factuurbetaling verstuurd",
            Self::GeldOntvangen => "Geld ontvangen",
            Self::GeldUitgegeven => "Geld uitgegeven",
            Self::Memoriaal => "Memoriaal",
        }
    }

    /// What a mutation is, for somebody who reads it in a list: e-Boekhouden calls a payment that is in the bank already "verstuurd", as
    /// if money would go out by it. Only for `Facts::what` and what stands beside it: everywhere else it is called as e-Boekhouden does.
    pub fn in_a_list(self) -> &'static str {
        match self {
            Self::FactuurbetalingOntvangen => "Betaling van een klant",
            Self::FactuurbetalingVerstuurd => "Betaalde factuur",
            _ => self.naam(),
        }
    }

    fn is_factuur(self) -> bool {
        matches!(self, Self::FactuurOntvangen | Self::FactuurVerstuurd)
    }

    fn is_betaling(self) -> bool {
        matches!(
            self,
            Self::FactuurbetalingOntvangen | Self::FactuurbetalingVerstuurd
        )
    }

    /// Whether a mutation of this kind pays an invoice of that one. An invoice can stand in a memoriaal as well.
    pub(crate) fn pays(self, invoice: Self) -> bool {
        match invoice {
            Self::FactuurOntvangen => self == Self::FactuurbetalingVerstuurd,
            Self::FactuurVerstuurd => self == Self::FactuurbetalingOntvangen,
            Self::Memoriaal => self.is_betaling(),
            _ => false,
        }
    }

    /// Booked on a bank or cash account: the payments and geld ontvangen or uitgegeven.
    fn is_geld(self) -> bool {
        self.is_betaling() || matches!(self, Self::GeldOntvangen | Self::GeldUitgegeven)
    }

    /// Whether e-Boekhouden takes a relatie, an invoice number and a term with this kind.
    fn takes_relatie(self) -> bool {
        self.is_factuur() || self == Self::Memoriaal
    }

    /// The category of ledger account this kind is booked on, as e-Boekhouden's own form picks it
    /// (`getCategoryBySoort`). Memoriaal takes any account.
    fn categorie(self) -> Option<&'static str> {
        match self {
            Self::FactuurOntvangen => Some("Crediteuren"),
            Self::FactuurVerstuurd => Some("Debiteuren"),
            Self::Memoriaal => None,
            _ => Some("Betalingsmiddelen"),
        }
    }

    /// A line's btw code as it reads under this kind. e-Boekhouden's form does the same when the kind changes
    /// (`onMutSoortChange`): purchase codes for money that goes out, sales codes for money that comes in, none
    /// on a memoriaal.
    fn btw_code(self, code: &str) -> String {
        match self {
            Self::FactuurOntvangen | Self::GeldUitgegeven => {
                code.replace("AFW_VERK", "AFW").replace("VERK", "INK")
            }
            Self::FactuurVerstuurd | Self::GeldOntvangen => {
                let code = code.replace("INK", "VERK");
                if code == "AFW" {
                    "AFW_VERK".into()
                } else {
                    code
                }
            }
            Self::Memoriaal => "GEEN".into(),
            _ => code.to_owned(),
        }
    }
}

/// Whether the amounts of the lines include btw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum InEx {
    Incl,
    Excl,
}

impl InEx {
    fn code(self) -> &'static str {
        match self {
            Self::Incl => "IN",
            Self::Excl => "EX",
        }
    }

    fn from_code(code: &str) -> Self {
        if code.eq_ignore_ascii_case("IN") {
            Self::Incl
        } else {
            Self::Excl
        }
    }

    fn naam(self) -> &'static str {
        match self {
            Self::Incl => "incl. btw",
            Self::Excl => "excl. btw",
        }
    }
}

// An unknown key is refused: a line with `btw` for `btw_code` was once booked without btw, unnoticed.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RegelArg {
    /// Code van de tegenrekening in het rekeningschema, bijvoorbeeld "4550".
    pub tegenrekening: String,
    /// Bedrag van de regel, incl. of excl. btw volgens `bedragen`.
    pub bedrag: f64,
    /// Btw-code zoals e-Boekhouden hem noemt, bijvoorbeeld HOOG_INK_21, HOOG_VERK_21, LAAG_VERK_9 of GEEN (standaard GEEN).
    pub btw_code: Option<String>,
    /// Eigen omschrijving van deze regel (standaard die van de mutatie).
    pub omschrijving: Option<String>,
    /// Id van een actieve kostenplaats voor deze regel (uit kostenplaatsen). Alleen als de administratie kostenplaatsen gebruikt; 0 of weglaten is geen kostenplaats.
    #[serde(default)]
    pub kostenplaats_id: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BetalingArg {
    /// Id van de relatie van de factuur.
    pub relatie_id: u64,
    /// Factuurnummer van de open post die betaald wordt.
    pub factuur: String,
    /// Betaald bedrag.
    pub bedrag: f64,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct MutatieToevoegenArgs {
    /// Soort mutatie: factuur_ontvangen, factuur_verstuurd, factuurbetaling_ontvangen, factuurbetaling_verstuurd, geld_ontvangen, geld_uitgegeven of memoriaal.
    pub soort: Soort,
    /// Datum, JJJJ-MM-DD.
    pub datum: String,
    /// Code van de rekening: de bank- of kasrekening bij geld en betalingen, de rekening bij memoriaal. Bij facturen mag hij weg: dan is het de debiteuren- of crediteurenrekening.
    pub rekening: Option<String>,
    /// Omschrijving van de mutatie.
    pub omschrijving: Option<String>,
    /// Id van de relatie. Verplicht bij factuur_ontvangen en factuur_verstuurd, mag bij memoriaal. Niet bij geld_ontvangen en geld_uitgegeven (e-Boekhouden kent daar geen relatie), en niet bij een factuurbetaling: daar staat zij in betalingen.
    pub relatie_id: Option<u64>,
    /// Factuurnummer. Verplicht bij factuur_ontvangen en factuur_verstuurd, mag bij memoriaal. Niet bij geld_ontvangen en geld_uitgegeven, en niet bij een factuurbetaling: daar staat het in betalingen.
    pub factuur: Option<String>,
    /// Betalingstermijn in dagen. Alleen bij facturen en memoriaal.
    pub termijn: Option<u32>,
    /// Zijn de bedragen incl of excl btw (standaard incl).
    pub bedragen: Option<InEx>,
    /// De regels van de mutatie. Niet bij factuurbetalingen: gebruik daar `betalingen`.
    pub regels: Option<Vec<RegelArg>>,
    /// Bij factuurbetaling_ontvangen en factuurbetaling_verstuurd: welke facturen er betaald worden.
    pub betalingen: Option<Vec<BetalingArg>>,
    /// Boekstuknummer.
    pub boekstuk: Option<String>,
    /// Id van een onverwerkte bankregel (uit bankregels): die is daarmee verwerkt. EB MCP zoekt de regel eerst op en weigert een id dat niet (meer) bij de onverwerkte regels staat. Zonder omschrijving krijgt de boeking de tekst van de bankregel.
    pub bankregel_id: Option<u64>,
    /// Volledig pad van een bestand op de computer waar EB MCP draait (de factuur of bon, hoogstens 5 MB): na de boeking zet EB MCP het in het digitaal archief (Basismap) en koppelt het aan de nieuwe mutatie, met hetzelfde akkoord. Zelfde regels als archief_uploaden. Of geef bijlage_upload_id (aanbevolen voor een bestand uit de chat of van je eigen computer) of bijlage_base64.
    pub bijlage: Option<String>,
    /// De bijlage zelf in base64 (hoogstens 5 MB), in plaats van bijlage: alleen voor een heel klein bestand. Gebruik anders bijlage_upload_id. Geef dan ook bijlage_naam, met extensie.
    pub bijlage_base64: Option<String>,
    /// Naam van de bijlage in het archief. Standaard de bestandsnaam; verplicht bij bijlage_base64.
    pub bijlage_naam: Option<String>,
    /// Een bestand dat via de uploaddienst van de gateway binnenkwam (uploads.link_maken met doel eboekhouden, dan curl), in plaats van bijlage of bijlage_base64. De beste manier voor een bon of factuur die niet op de server staat: typ hem nooit uit in base64.
    pub bijlage_upload_id: Option<String>,
    /// Naam van het account in EB MCP, zoals status hem noemt. Verplicht zodra er meer dan één account in EB MCP staat.
    pub account: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct MutatieWijzigenArgs {
    /// Mutatienummer.
    pub nr: u64,
    /// Nieuwe soort: factuur_ontvangen, factuur_verstuurd, factuurbetaling_ontvangen, factuurbetaling_verstuurd, geld_ontvangen, geld_uitgegeven of memoriaal. Het mutatienummer en de bijlagen blijven. Naar een factuur: geef relatie_id en factuur; de rekening wordt de crediteuren- of debiteurenrekening. Naar of tussen factuurbetalingen: geef betalingen. Van een factuurbetaling naar iets anders: geef regels.
    pub soort: Option<Soort>,
    /// Nieuwe datum, JJJJ-MM-DD.
    pub datum: Option<String>,
    /// Nieuwe rekening (code).
    pub rekening: Option<String>,
    /// Nieuwe omschrijving.
    pub omschrijving: Option<String>,
    /// Nieuwe relatie (id). Alleen bij facturen en memoriaal; bij een factuurbetaling staat zij in betalingen.
    pub relatie_id: Option<u64>,
    /// Nieuw factuurnummer. Alleen bij facturen en memoriaal; bij een factuurbetaling staat het in betalingen.
    pub factuur: Option<String>,
    /// Nieuwe betalingstermijn in dagen. Alleen bij facturen en memoriaal.
    pub termijn: Option<u32>,
    /// Bedragen incl of excl btw.
    pub bedragen: Option<InEx>,
    /// Vervangt alle regels van de mutatie. Laat weg om ze te houden.
    pub regels: Option<Vec<RegelArg>>,
    /// Vervangt alle betalingen (bij een factuurbetaling). Laat weg om ze te houden.
    pub betalingen: Option<Vec<BetalingArg>>,
    /// Nieuw boekstuknummer.
    pub boekstuk: Option<String>,
    /// Naam van het account in EB MCP, zoals status hem noemt. Verplicht zodra er meer dan één account in EB MCP staat.
    pub account: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Regel {
    tegenrekening: u64,
    bedrag: f64,
    btw: String,
    omschrijving: Option<String>,
    kostenplaats: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
struct Betaling {
    relatie_id: u64,
    factuur: String,
    bedrag: f64,
}

/// An unprocessed bank line, as one named row of `import/gridtable`.
#[derive(Clone, Debug, PartialEq)]
pub struct Bankregel {
    pub id: u64,
    /// The booking date on the statement (`mutDatum`).
    pub datum: Option<Date>,
    /// Negative is money that went out.
    pub bedrag: f64,
    pub omschrijving: String,
    /// The ledger account of the bank account the line came from, when e-Boekhouden knows it.
    pub grootboek_id: Option<u64>,
}

impl Bankregel {
    /// The line with this id in a page of `import/gridtable` whose rows carry their column names. `None` when
    /// the page does not have it; an error when it has the line in a shape EB MCP cannot read.
    pub fn find(page: &Value, id: u64) -> Option<Result<Self, String>> {
        let row = page
            .get("data")
            .and_then(Value::as_array)?
            .iter()
            .find(|row| row.get("id").and_then(Value::as_u64) == Some(id))?;
        Some(Self::from_row(row))
    }

    /// One row of `import/gridtable`; an error when it is in a shape EB MCP cannot read.
    pub fn from_row(row: &Value) -> Result<Self, String> {
        let id = row.get("id").and_then(Value::as_u64).unwrap_or(0);
        let bedrag = row.get("mutBedrag").and_then(Value::as_f64);
        match bedrag {
            Some(bedrag) => Ok(Self {
                id,
                datum: row
                    .get("mutDatum")
                    .and_then(Value::as_str)
                    .and_then(|d| d.get(..10))
                    .and_then(|d| parse_date(d).ok()),
                bedrag,
                omschrijving: row
                    .get("mutOmschrijving")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                grootboek_id: row.get("grootboekId").and_then(Value::as_u64),
            }),
            None => Err(format!(
                "e-Boekhouden gaf bankregel {id} in een onbekende vorm terug"
            )),
        }
    }

    /// The line as the proposal of a booking shows it: enough to know it from the statement.
    fn shown(&self) -> Words {
        ours!("deze boeking verwerkt hem: {}", self.label())
    }

    /// Date, amount, id and description: enough to know the line from the statement.
    pub fn label(&self) -> Words {
        let datum = self.datum.map_or("zonder datum".words(), dutch);
        ours!(
            "{} van {} (id {}): {}",
            euro(self.bedrag),
            datum,
            self.id,
            theirs(&self.omschrijving)
        )
    }
}

/// A mutatie in between the tool's arguments (or the mutatie as it is now) and the request body.
#[derive(Clone, Debug, PartialEq)]
struct Mutatie {
    soort: Soort,
    datum: Date,
    rekening: u64,
    omschrijving: String,
    relatie_id: Option<u64>,
    factuur: Option<String>,
    termijn: Option<u32>,
    in_ex: InEx,
    boekstuk: Option<String>,
    betalingskenmerk: Option<String>,
    regels: Vec<Regel>,
    betalingen: Vec<Betaling>,
}

const MAX_REGELS: usize = 100;

fn regels_from(args: &[RegelArg], books: &Books) -> Result<Vec<Regel>, String> {
    if args.is_empty() {
        return Err("Geef minstens één regel".into());
    }
    if args.len() > MAX_REGELS {
        return Err(format!("Hoogstens {MAX_REGELS} regels per mutatie"));
    }
    args.iter()
        .enumerate()
        .map(|(i, regel)| {
            let bedrag = amount(regel.bedrag, &format!("Het bedrag van regel {}", i + 1))?;
            if bedrag == 0.0 {
                return Err(format!("Het bedrag van regel {} is nul", i + 1));
            }
            Ok(Regel {
                tegenrekening: books.rekening(&regel.tegenrekening)?.id,
                bedrag,
                btw: books
                    .btw(regel.btw_code.as_deref().unwrap_or("GEEN"))?
                    .code
                    .clone(),
                omschrijving: text(&regel.omschrijving),
                kostenplaats: regel
                    .kostenplaats_id
                    .filter(|id| *id > 0)
                    .map(|id| books.kostenplaats(id).map(|k| k.id))
                    .transpose()?,
            })
        })
        .collect()
}

fn betalingen_from(args: &[BetalingArg]) -> Result<Vec<Betaling>, String> {
    if args.is_empty() {
        return Err("Geef minstens één betaling".into());
    }
    if args.len() > MAX_REGELS {
        return Err(format!("Hoogstens {MAX_REGELS} betalingen per mutatie"));
    }
    args.iter()
        .enumerate()
        .map(|(i, betaling)| {
            let factuur = betaling.factuur.trim().to_owned();
            if factuur.is_empty() {
                return Err(format!("Betaling {} heeft geen factuurnummer", i + 1));
            }
            let bedrag = amount(
                betaling.bedrag,
                &format!("Het bedrag van betaling {}", i + 1),
            )?;
            if bedrag == 0.0 {
                return Err(format!("Het bedrag van betaling {} is nul", i + 1));
            }
            Ok(Betaling {
                relatie_id: betaling.relatie_id,
                factuur,
                bedrag,
            })
        })
        .collect()
}

impl Mutatie {
    /// What e-Boekhouden's own screens insist on, checked here because the API answers some of these with a bare 500.
    fn check(&self) -> Result<(), String> {
        if self.soort.is_factuur() {
            if self.relatie_id.unwrap_or(0) == 0 {
                return Err(format!(
                    "{} heeft een relatie nodig (relatie_id)",
                    self.soort.naam()
                ));
            }
            if self.factuur.as_deref().unwrap_or_default().is_empty() {
                return Err(format!(
                    "{} heeft een factuurnummer nodig (factuur)",
                    self.soort.naam()
                ));
            }
        }
        if self.soort.is_betaling() {
            if self.betalingen.is_empty() {
                return Err(format!("{} heeft betalingen nodig", self.soort.naam()));
            }
        } else if self.regels.is_empty() {
            return Err(format!("{} heeft regels nodig", self.soort.naam()));
        }
        Ok(())
    }

    fn body(&self, nr: Option<u64>, bankregel: Option<u64>) -> Value {
        let mut mutatie = Map::new();
        mutatie.insert("rekening".into(), json!(self.rekening));
        mutatie.insert("datum".into(), json!(dashed(self.datum)));
        mutatie.insert("soort".into(), json!(self.soort.nr()));
        mutatie.insert("omschrijving".into(), json!(self.omschrijving));
        if !self.soort.is_betaling() {
            mutatie.insert("inEx".into(), json!(self.in_ex.code()));
        }
        if self.soort.takes_relatie() {
            if let Some(relatie) = self.relatie_id.filter(|id| *id > 0) {
                mutatie.insert("relatieId".into(), json!(relatie));
            }
            if let Some(factuur) = self.factuur.as_deref().filter(|f| !f.is_empty()) {
                mutatie.insert("factuur".into(), json!(factuur));
            }
            if let Some(termijn) = self.termijn {
                mutatie.insert("termijn".into(), json!(termijn));
            }
        }
        if let Some(boekstuk) = &self.boekstuk {
            mutatie.insert("boekstuk".into(), json!(boekstuk));
        }
        if let Some(kenmerk) = &self.betalingskenmerk {
            mutatie.insert("betalingsKenmerk".into(), json!(kenmerk));
        }
        if let Some(nr) = nr {
            mutatie.insert("nr".into(), json!(nr));
        }
        let regels: Vec<Value> = if self.soort.is_betaling() {
            self.betalingen
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    json!({"index": i, "bedrag": b.bedrag, "btw": 0, "btwCode": "GEEN", "relatieId": b.relatie_id, "factuur": b.factuur})
                })
                .collect()
        } else {
            self.regels
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let mut regel = Map::new();
                    regel.insert("index".into(), json!(i));
                    regel.insert("tegenRekening".into(), json!(r.tegenrekening));
                    regel.insert("btwCode".into(), json!(r.btw));
                    regel.insert("bedrag".into(), json!(r.bedrag));
                    if let Some(omschrijving) = &r.omschrijving {
                        regel.insert("omschrijving".into(), json!(omschrijving));
                    }
                    if let Some(kostenplaats) = r.kostenplaats.filter(|k| *k > 0) {
                        regel.insert("kostenplaats".into(), json!(kostenplaats));
                    }
                    Value::Object(regel)
                })
                .collect()
        };
        let mut body = Map::new();
        body.insert("mutatie".into(), Value::Object(mutatie));
        body.insert("mutatieRegels".into(), Value::Array(regels));
        if let Some(nr) = nr {
            // The edit screen sends the mutatie's own number here; it is the key its files hang on.
            body.insert("folderKoppelId".into(), json!(nr));
        }
        if let Some(bankregel) = bankregel {
            body.insert("importId".into(), json!(bankregel));
        }
        Value::Object(body)
    }

    /// `whole`: for an edit, that says what each line was. Then with the text of each line, also when it only repeats that of the
    /// mutatie, since an edit can take just that away, and with the btw and the total also when they are not known: they do not go
    /// away by that.
    fn lines(&self, books: &Books, bankregel: Option<&Bankregel>, whole: bool) -> Vec<Line> {
        let mut lines = vec![
            line("Soort", self.soort.naam()),
            line("Datum", dutch(self.datum)),
            line("Rekening", books.label(self.rekening)),
        ];
        // Only what goes along (`body`).
        if self.soort.takes_relatie() {
            if let Some(relatie) = self.relatie_id.filter(|id| *id > 0) {
                lines.push(line("Relatie", books.relatie_label(relatie)));
            }
            if let Some(factuur) = self.factuur.as_deref().filter(|f| !f.is_empty()) {
                lines.push(line("Factuur", theirs(factuur)));
            }
            if let Some(termijn) = self.termijn {
                lines.push(line("Betalingstermijn", ours!("{} dagen", termijn)));
            }
        }
        if !self.omschrijving.is_empty() {
            lines.push(line("Omschrijving", theirs(&self.omschrijving)));
        }
        if let Some(boekstuk) = &self.boekstuk {
            lines.push(line("Boekstuk", theirs(boekstuk)));
        }
        if let Some(kenmerk) = &self.betalingskenmerk {
            lines.push(line("Betalingskenmerk", theirs(kenmerk)));
        }
        if self.soort.is_betaling() {
            for (i, b) in self.betalingen.iter().enumerate() {
                lines.push(line(
                    ours!("Betaling {}", i + 1),
                    ours!(
                        "{} van relatie {}, factuur {}",
                        euro(b.bedrag),
                        books.relatie_label(b.relatie_id),
                        theirs(&b.factuur)
                    ),
                ));
            }
        } else {
            lines.push(line("Bedragen", self.in_ex.naam()));
            for (i, r) in self.regels.iter().enumerate() {
                let btw = books
                    .btw(&r.btw)
                    .map_or_else(|_| theirs(&r.btw), |b| theirs(&b.naam));
                let kostenplaats = r
                    .kostenplaats
                    .map(|id| ours!(", kostenplaats {}", books.kostenplaats_label(id)))
                    .unwrap_or_default();
                // One that only repeats that of the mutatie stands above already.
                let omschrijving = r
                    .omschrijving
                    .as_ref()
                    .filter(|text| whole || **text != self.omschrijving)
                    .map(|text| ours!(", omschrijving: {}", theirs(text)))
                    .unwrap_or_default();
                lines.push(line(
                    ours!("Regel {}", i + 1),
                    ours!(
                        "{} op {}, btw {}{}{}",
                        euro(r.bedrag),
                        books.label(r.tegenrekening),
                        btw,
                        kostenplaats,
                        omschrijving
                    ),
                ));
            }
        }
        // From the facts, so the two never say another thing.
        let said = |label: &'static str, amount: Option<Cents>| match amount {
            Some(amount) => Some(line(label, euro(amount.0 as f64 / 100.0))),
            None => whole.then(|| line(label, "rekent e-Boekhouden uit")),
        };
        // Whatever is not known of it, how much it is about stands on top.
        let of_lines = || match self.soort.is_betaling() {
            true => euro(self.betalingen.iter().map(|b| b.bedrag).sum()),
            false => ours!(
                "{} {}; de btw rekent e-Boekhouden uit",
                euro(self.regels.iter().map(|r| r.bedrag).sum()),
                self.in_ex.naam()
            ),
        };
        let facts = booking_facts(&self.body(None, None), books, None);
        if !self.soort.is_betaling() && self.regels.iter().any(|r| r.btw != "GEEN") {
            let booking = facts.as_ref().and_then(|f| f.booking.as_ref());
            lines.extend(said("Btw", booking.and_then(|b| b.vat)));
        }
        let total = facts.and_then(|f| f.total);
        lines.push(match total {
            Some(total) => line("Totaal", euro(total.0 as f64 / 100.0)),
            None => line("Totaal", of_lines()),
        });
        if let Some(bankregel) = bankregel {
            lines.push(line("Bankregel", bankregel.shown()));
            for warning in self.differs_from(bankregel, books, total) {
                lines.push(line("Let op", warning));
            }
        }
        lines
    }

    /// Where this booking is not what the bank line says. e-Boekhouden's own form starts from the line (its
    /// account, its amount) and asks before it saves a payment that leaves a difference; here the user reads
    /// the same in the proposal. Nothing is refused: a line may be split or booked in another way on purpose. `total`: of its
    /// facts, `None` when only e-Boekhouden can say it.
    fn differs_from(
        &self,
        bankregel: &Bankregel,
        books: &Books,
        total: Option<Cents>,
    ) -> Vec<Words> {
        // Amounts with their btw in them that come to just the amount of the line are no reason to warn, whatever their codes are.
        let sum = round2(self.regels.iter().map(|r| r.bedrag).sum());
        let with_btw = self.in_ex == InEx::Incl && sum.abs() == round2(bankregel.bedrag.abs());
        let total = total
            .map(|total| total.0 as f64 / 100.0)
            .or(with_btw.then_some(sum));
        let not_known = |line: Words| {
            ours!(
                "wat de btw hier wordt rekent e-Boekhouden uit, dus EB MCP kan het totaal niet naast de bankregel ({}) leggen",
                line
            )
        };
        let mut warnings = Vec::new();
        if let Some(account) = bankregel
            .grootboek_id
            .filter(|id| *id > 0 && *id != self.rekening)
        {
            warnings.push(ours!(
                "de bankregel hoort bij {}, deze boeking staat op {}",
                books.label(account),
                books.label(self.rekening)
            ));
        }
        let incoming = match self.soort {
            Soort::GeldOntvangen | Soort::FactuurbetalingOntvangen => Some(true),
            Soort::GeldUitgegeven | Soort::FactuurbetalingVerstuurd => Some(false),
            _ => None,
        };
        let Some(incoming) = incoming else {
            // An invoice or a memoriaal uses the line up as well, and says nothing of the way the money went.
            let of_line = euro(bankregel.bedrag.abs());
            match total {
                Some(total) if total.abs() == round2(bankregel.bedrag.abs()) => {}
                Some(total) => warnings.push(ours!("het totaal van deze boeking ({}) is niet het bedrag van de bankregel ({}), en de bankregel is daarna wel verwerkt", euro(total), of_line)),
                None => warnings.push(not_known(of_line)),
            }
            return warnings;
        };
        // The line's amount as this kind of booking counts it: an afschrijving is positive for money that goes out.
        let expected = round2(if incoming {
            bankregel.bedrag
        } else {
            -bankregel.bedrag
        });
        match total {
            Some(total) if total == expected => {}
            Some(total) if total == -expected && total != 0.0 => warnings.push(ours!("de bankregel is een {}, deze boeking is {}", if bankregel.bedrag < 0.0 { "afschrijving" } else { "bijschrijving" }, self.soort.naam())),
            Some(total) => warnings.push(ours!("het totaal van deze boeking ({}) is niet het bedrag van de bankregel ({}): er ontstaat een bankverschil van {}", euro(total), euro(expected), euro(expected - total))),
            None => warnings.push(not_known(euro(expected))),
        }
        warnings
    }

    /// Turns this mutatie into another kind, before the other changes of the call are applied. e-Boekhouden has
    /// no request of its own for this: its edit screen sends the same `PUT mutatie` with another `soort` and the
    /// fields that kind needs, and answers a bare 500 when one of them is missing. Hence the checks here.
    fn turn_into(
        &mut self,
        to: Soort,
        args: &MutatieWijzigenArgs,
        books: &Books,
    ) -> Result<(), String> {
        let was = self.soort;
        self.soort = to;
        if args.rekening.is_none() {
            let fits = books.by_id(self.rekening).is_some_and(|r| {
                to.categorie()
                    .is_some_and(|c| r.categorie.eq_ignore_ascii_case(c))
            });
            match to {
                Soort::FactuurOntvangen => self.rekening = books.crediteuren()?.id,
                Soort::FactuurVerstuurd => self.rekening = books.debiteuren()?.id,
                Soort::Memoriaal => {}
                _ if fits => {}
                _ => {
                    return Err(format!(
                        "{} heeft een rekening nodig (de code van de bank- of kasrekening)",
                        to.naam()
                    ));
                }
            }
        }
        if !to.is_factuur() && to != Soort::Memoriaal {
            self.relatie_id = None;
            self.factuur = None;
            self.termijn = None;
        }
        if to.is_betaling() {
            if args.betalingen.is_none() {
                return Err(format!(
                    "{} heeft betalingen nodig: geef welke facturen deze betaling betaalt",
                    to.naam()
                ));
            }
            self.regels.clear();
        } else if was.is_betaling() {
            if args.regels.is_none() {
                return Err(format!(
                    "{} heeft regels nodig: een factuurbetaling heeft er geen om over te nemen",
                    to.naam()
                ));
            }
            self.betalingen.clear();
            self.in_ex = InEx::Incl;
        } else if args.regels.is_none() {
            for regel in &mut self.regels {
                let code = to.btw_code(&regel.btw);
                regel.btw = books
                    .btw(&code)
                    .map_err(|_| {
                        format!(
                            "Btw-code {} past niet bij {}: geef de regels opnieuw mee met de juiste btw-code",
                            regel.btw,
                            to.naam()
                        )
                    })?
                    .code
                    .clone();
            }
        }
        if to == Soort::Memoriaal {
            self.in_ex = InEx::Excl;
        }
        Ok(())
    }

    /// What changing the kind of this mutatie leaves behind in the books, for the user to read in the proposal.
    /// e-Boekhouden itself says none of it and refuses none of it.
    fn soort_warnings(&self, to: Soort, books: &Books) -> Vec<Words> {
        let mut warnings = Vec::new();
        if self.soort.is_geld() && !to.is_geld() {
            warnings.push(ours!("de boeking gaat van {} af. e-Boekhouden boekt zelf geen betaling, en een bankregel waaruit deze mutatie gemaakt is komt niet terug bij de onverwerkte bankregels: boek de betaling daarna los", books.label(self.rekening)));
        }
        if self.soort.is_factuur() {
            warnings.push(ours!("factuur {} bestaat hierna niet meer. Een betaling die er al op geboekt is blijft staan zonder factuur: kijk dat eerst na", theirs_or(self.factuur.as_deref().unwrap_or_default(), "zonder nummer")));
        }
        if self.soort.is_betaling() {
            warnings.push(
                "de facturen die deze betaling betaalde staan hierna weer open, tenzij de nieuwe betalingen ze noemen".into(),
            );
        }
        warnings
    }

    /// The mutatie as `GET mutatie/nr/{nr}/model` gives it.
    fn from_model(model: &Value) -> Result<Self, String> {
        let bad = || "e-Boekhouden gaf deze mutatie in een onbekende vorm terug".to_owned();
        let mutatie = model.get("mutatie").ok_or_else(bad)?;
        let soort = mutatie
            .get("soort")
            .and_then(Value::as_u64)
            .and_then(Soort::from_nr)
            .ok_or("Deze soort mutatie (zoals een openingssaldo) kan EB MCP niet wijzigen")?;
        let string = |name: &str| {
            mutatie
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .filter(|s| !s.is_empty())
        };
        let rows = model
            .get("mutatieRegels")
            .and_then(Value::as_array)
            .ok_or_else(bad)?;
        let mut regels = Vec::new();
        let mut betalingen = Vec::new();
        for row in rows {
            let bedrag = row.get("bedrag").and_then(Value::as_f64).ok_or_else(bad)?;
            if soort.is_betaling() {
                let post = row.get("openPostModel").ok_or_else(bad)?;
                betalingen.push(Betaling {
                    relatie_id: post
                        .get("relatieId")
                        .and_then(Value::as_u64)
                        .ok_or_else(bad)?,
                    factuur: post
                        .get("factuurNummer")
                        .and_then(Value::as_str)
                        .ok_or_else(bad)?
                        .to_owned(),
                    bedrag,
                });
            } else {
                regels.push(Regel {
                    tegenrekening: row
                        .get("tegenRekening")
                        .and_then(Value::as_u64)
                        .ok_or_else(bad)?,
                    bedrag,
                    btw: row
                        .get("btwCode")
                        .and_then(Value::as_str)
                        .unwrap_or("GEEN")
                        .to_owned(),
                    omschrijving: row
                        .get("omschrijving")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .filter(|s| !s.is_empty()),
                    kostenplaats: row
                        .get("kostenplaats")
                        .and_then(Value::as_u64)
                        .filter(|k| *k > 0),
                });
            }
        }
        Ok(Self {
            soort,
            datum: mutatie.get("datum").and_then(date_of).ok_or_else(bad)?,
            rekening: mutatie
                .get("rekening")
                .and_then(Value::as_u64)
                .ok_or_else(bad)?,
            omschrijving: string("omschrijving").unwrap_or_default(),
            relatie_id: mutatie
                .get("relatieId")
                .and_then(Value::as_u64)
                .filter(|id| *id > 0),
            factuur: string("factuur"),
            termijn: mutatie
                .get("termijn")
                .and_then(Value::as_u64)
                .map(|t| t as u32),
            in_ex: InEx::from_code(mutatie.get("inEx").and_then(Value::as_str).unwrap_or("EX")),
            boekstuk: string("boekstuk"),
            betalingskenmerk: string("betalingsKenmerk"),
            regels,
            betalingen,
        })
    }
}

/// Whether a kind of mutatie, by its number at e-Boekhouden, takes money in or out.
pub fn moves_money(soort: u64, incoming: bool) -> bool {
    match Soort::from_nr(soort) {
        Some(Soort::GeldOntvangen | Soort::FactuurbetalingOntvangen) => incoming,
        Some(Soort::GeldUitgegeven | Soort::FactuurbetalingVerstuurd) => !incoming,
        _ => false,
    }
}

/// Refuses what this kind of mutatie does not take along: the user would read a relatie that is nowhere in the books.
fn only_what_goes_along(
    soort: Soort,
    relatie_id: Option<u64>,
    factuur: &Option<String>,
    termijn: Option<u32>,
) -> Result<(), String> {
    if soort.takes_relatie() {
        return Ok(());
    }
    let given: Vec<&str> = [
        ("relatie_id", relatie_id.is_some_and(|id| id > 0)),
        ("factuur", text(factuur).is_some()),
        ("termijn", termijn.is_some_and(|days| days > 0)),
    ]
    .into_iter()
    .filter_map(|(name, given)| given.then_some(name))
    .collect();
    if given.is_empty() {
        return Ok(());
    }
    let instead = if soort.is_betaling() {
        "Laat dat weg: de relatie en het factuurnummer staan bij elke betaling in betalingen."
    } else {
        "Laat dat weg en zet het zo nodig in de omschrijving, of boek het als factuur of factuurbetaling."
    };
    Err(format!(
        "{} neemt {} niet mee naar e-Boekhouden. {instead} Er is niets gewijzigd.",
        soort.naam(),
        given.join(" en ")
    ))
}

pub fn mutatie_nieuw(
    args: &MutatieToevoegenArgs,
    books: &Books,
    bankregel: Option<&Bankregel>,
) -> Result<Built, String> {
    let soort = args.soort;
    only_what_goes_along(soort, args.relatie_id, &args.factuur, args.termijn)?;
    // The bank line is looked up before anything is built: a booking must never go out with the id of a line
    // nobody has seen, and never without the id it was asked to process.
    if args.bankregel_id != bankregel.map(|b| b.id) {
        return Err("De bankregel is niet opgezocht: de boeking gaat niet door".into());
    }
    let rekening = match (&args.rekening, soort) {
        (Some(code), _) => books.rekening(code)?.id,
        (None, Soort::FactuurOntvangen) => books.crediteuren()?.id,
        (None, Soort::FactuurVerstuurd) => books.debiteuren()?.id,
        (None, _) => {
            return Err(format!(
                "{} heeft een rekening nodig (de code, bijvoorbeeld van de bank)",
                soort.naam()
            ));
        }
    };
    let (regels, betalingen) = if soort.is_betaling() {
        if args.regels.is_some() {
            return Err("Een factuurbetaling heeft betalingen, geen regels".into());
        }
        (
            Vec::new(),
            betalingen_from(args.betalingen.as_deref().unwrap_or_default())?,
        )
    } else {
        if args.betalingen.is_some() {
            return Err("Betalingen horen alleen bij een factuurbetaling".into());
        }
        (
            regels_from(args.regels.as_deref().unwrap_or_default(), books)?,
            Vec::new(),
        )
    };
    let mutatie = Mutatie {
        soort,
        datum: parse_date(&args.datum)?,
        rekening,
        // e-Boekhouden's own form fills in the bank line's text; the same here when no other is given.
        omschrijving: text(&args.omschrijving)
            .or_else(|| bankregel.and_then(|b| text(&Some(b.omschrijving.clone()))))
            .unwrap_or_default(),
        relatie_id: args.relatie_id,
        factuur: text(&args.factuur),
        termijn: args.termijn,
        // Memoriaal has no incl/excl choice on its screen: it always sends EX.
        in_ex: if soort == Soort::Memoriaal {
            InEx::Excl
        } else {
            args.bedragen.unwrap_or(InEx::Incl)
        },
        boekstuk: text(&args.boekstuk),
        betalingskenmerk: None,
        regels,
        betalingen,
    };
    mutatie.check()?;
    Ok(Built {
        body: mutatie.body(None, args.bankregel_id),
        title: ours!("Mutatie toevoegen: {}", soort.naam()),
        lines: mutatie.lines(books, bankregel, false),
    })
}

/// One thing in the books that is there once: what it is, which one, and how the user knows it.
#[derive(Debug, PartialEq, Eq)]
pub struct Once {
    pub what: &'static str,
    pub which: String,
    pub name: String,
    /// The bank line that proves it is this one: two of them are two things, whatever else is equal.
    pub bankregel: Option<u64>,
    /// For an invoice: its relatie with its number, in each loose way of reading it.
    pub numbers: Vec<String>,
}

/// Whether these are one invoice number, at one relatie: to the letter but for the capitals of the plain alphabet. **By this alone is
/// decided** what a payment is for and whether it fits what is open. [`loose`] takes more for one, for it only warns of what can be booked
/// already.
pub(crate) fn same_invoice(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}

/// An invoice number as somebody else may write it: only its digits, and its groups of digits without the zeros in front. When one of
/// the two is the same, 2026-0141, 2026.141, 20260141 and F2026-0141 are one invoice until somebody says that they are not. Without
/// any digit its letters.
fn loose(number: &str) -> Vec<String> {
    let plain = crate::readable::plain(number).to_lowercase();
    let groups: Vec<&str> = plain
        .split(|c: char| !c.is_ascii_digit())
        .filter(|group| !group.is_empty())
        .collect();
    if groups.is_empty() {
        let letters: String = plain.chars().filter(|c| c.is_alphanumeric()).collect();
        return vec![format!("letters {letters}")];
    }
    // A year that is written against the number is a group of its own: 20260141. Zeros in front of either say nothing.
    let mut short = Vec::new();
    for group in &groups {
        let mut rest = group.trim_start_matches('0');
        while rest.len() > 4 && (rest.starts_with("19") || rest.starts_with("20")) {
            short.push(&rest[..4]);
            rest = rest[4..].trim_start_matches('0');
        }
        short.push(rest);
    }
    let digits = groups.concat();
    vec![
        format!("cijfers {}", digits.trim_start_matches('0')),
        format!("groepen {}", short.join(" ")),
    ]
}

/// The relaties a mutatie is about: those of its payments, or its own when its kind takes one. `model`: the mutatie as it is, for
/// an edit. Each once.
pub fn relaties_van(
    relatie_id: Option<u64>,
    betalingen: Option<&[BetalingArg]>,
    model: Option<&Value>,
) -> Vec<u64> {
    let mut ids: Vec<u64> = relatie_id.into_iter().collect();
    ids.extend(betalingen.unwrap_or_default().iter().map(|b| b.relatie_id));
    if let Some(was) = model.and_then(|model| Mutatie::from_model(model).ok()) {
        ids.extend(was.relatie_id);
        ids.extend(was.betalingen.iter().map(|b| b.relatie_id));
    }
    let mut seen = std::collections::BTreeSet::new();
    ids.retain(|id| *id > 0 && seen.insert(*id));
    ids
}

/// The btw of a line that is known here: its percentage, when the code is one of these, says in its name what e-Boekhouden has for it,
/// and is one for this kind of mutatie. A shifted, a foreign or a differing btw is not.
fn plain_btw(books: &Books, code: &str, soort: Soort) -> Option<i64> {
    let percentage = match code {
        "GEEN" => 0,
        "HOOG_INK_21" | "HOOG_VERK_21" => 21,
        "LAAG_INK_9" | "LAAG_VERK_9" => 9,
        _ => return None,
    };
    let is = books.btw(code).ok()?.percentage == percentage as f64;
    (is && soort.btw_code(code) == code).then_some(percentage)
}

/// The facts of a mutatie that exists, and its lines in words, from the model e-Boekhouden gives. The two as of a proposal to book it.
pub fn booked(model: &Value, books: &Books) -> Result<Option<(Facts, Vec<Line>)>, String> {
    let kind = model["mutatie"]["soort"].as_u64();
    if kind.and_then(Soort::from_nr).is_none() {
        return Err("Deze soort mutatie (zoals een openingssaldo) kan deze kaart niet tonen. Lees haar met de tool mutatie.".into());
    }
    let mutatie = Mutatie::from_model(model)?;
    let facts = booking_facts(&mutatie.body(None, None), books, None);
    let mut lines = mutatie.lines(books, None, false);
    // One that is there on a kind that takes none of us. Each payment names its own.
    if let Some(relatie) = mutatie
        .relatie_id
        .filter(|_| !mutatie.soort.takes_relatie() && !mutatie.soort.is_betaling())
    {
        lines.push(line("Relatie", books.relatie_label(relatie)));
    }
    Ok(facts.map(|facts| (facts, lines)))
}

/// The facts of a booking, from its request and nothing else, with the names of what it names looked up. `None` when an amount in it
/// is no whole number of cents, or it is no booking.
pub fn booking_facts(body: &Value, books: &Books, bankregel: Option<&Bankregel>) -> Option<Facts> {
    let mutatie = &body["mutatie"];
    let soort = mutatie["soort"].as_u64().and_then(Soort::from_nr)?;
    let rows = body["mutatieRegels"].as_array()?;
    let given = |value: &Value| {
        let text = value.as_str()?.trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    let (mut lines, mut payments) = (Vec::new(), Vec::new());
    for row in rows {
        let amount = Cents::of(&row["bedrag"])?;
        if soort.is_betaling() {
            payments.push(facts::Payment {
                relation: books.relation(row["relatieId"].as_u64()?),
                invoice: given(&row["factuur"]),
                amount,
            });
        } else {
            let code = row["btwCode"].as_str().unwrap_or("GEEN");
            lines.push(facts::BookingLine {
                ledger: books.ledger(row["tegenRekening"].as_u64()?),
                amount,
                vat: books
                    .btw(code)
                    .map_or(code.to_owned(), |btw| btw.naam.clone()),
                text: given(&row["omschrijving"]),
            });
        }
    }
    let with_vat = !soort.is_betaling() && mutatie["inEx"].as_str() == Some("IN");
    let sum = lines
        .iter()
        .map(|l| l.amount)
        .chain(payments.iter().map(|p| p.amount))
        .try_fold(0i64, |sum, one| sum.checked_add(one.0))?;
    let codes = || {
        rows.iter()
            .map(|row| row["btwCode"].as_str().unwrap_or("GEEN"))
    };
    let none = codes().all(|code| code == "GEEN");
    // `None` when one of the codes does more than add its percentage: a shifted btw, say.
    let known: Option<Vec<(i64, i64)>> = lines
        .iter()
        .zip(codes())
        .map(|(line, code)| Some((line.amount.0, plain_btw(books, code, soort)?)))
        .collect();
    let vat = if soort.is_betaling() {
        None
    } else if none {
        Some(0)
    } else {
        let of = if with_vat {
            facts::vat_in
        } else {
            facts::vat_on
        };
        known.as_deref().and_then(of)
    };
    let total = if soort.is_betaling() || none || (with_vat && known.is_some()) {
        Some(sum)
    } else {
        vat.and_then(|vat| sum.checked_add(vat))
    };
    let paid = paid_by(&payments);
    let relation = match paid[..] {
        [] => mutatie["relatieId"].as_u64().map(|id| books.relation(id)),
        [one] => Some(one.clone()),
        // Each payment says its own.
        _ => None,
    };
    let text = given(&mutatie["omschrijving"]);
    let bank = match bankregel {
        Some(regel) => Some(facts::BankLine {
            id: regel.id,
            day: regel.datum.map(dashed),
            amount: Cents::of(&json!(regel.bedrag))?,
            text: regel.omschrijving.clone(),
        }),
        None => None,
    };
    let words = words_of_payment(soort, &payments);
    let about = match (&relation, &paid[..]) {
        (Some(relation), _) => relation.name.clone(),
        (None, [_, ..]) => words.about,
        (None, []) => bank
            .as_ref()
            .map(|bank| bank.text.clone())
            .filter(|text| !text.is_empty())
            .or_else(|| text.clone()),
    };
    Some(Facts {
        about,
        what: Some(words.what),
        total: total.map(Cents),
        booking: Some(facts::Booking {
            day: dashed(date_of(&mutatie["datum"])?),
            term_days: mutatie["termijn"]
                .as_u64()
                .and_then(|days| u32::try_from(days).ok()),
            relation,
            invoice: given(&mutatie["factuur"]),
            account: books.ledger(mutatie["rekening"].as_u64()?),
            text,
            with_vat,
            lines,
            payments,
            vat: vat.map(Cents),
            bank,
        }),
        mail: None,
    })
}

/// Each relation that something is paid for, once.
fn paid_by(payments: &[facts::Payment]) -> Vec<&facts::Relation> {
    let mut paid: Vec<&facts::Relation> = Vec::new();
    for payment in payments {
        if !paid.iter().any(|r| r.id == payment.relation.id) {
            paid.push(&payment.relation);
        }
    }
    paid
}

/// What a booking is called in a list. `about` is for one that pays for more than one relation: with one it is the name of that one.
struct Called {
    about: Option<String>,
    what: String,
}

fn words_of_payment(soort: Soort, payments: &[facts::Payment]) -> Called {
    let paid = paid_by(payments);
    let names: std::collections::BTreeSet<&str> =
        paid.iter().filter_map(|one| one.name.as_deref()).collect();
    let nameless = paid.iter().any(|one| one.name.is_none());
    // The first that has a name: above ten nobody looked them up, and one that may not be read has none. That two have one name is said:
    // somebody can choose a name that looks like one that is known.
    let about = paid.iter().find_map(|one| one.name.as_ref()).map(|name| {
        if names.len() == 1 && !nameless {
            format!("{name}, {} relaties", paid.len())
        } else {
            format!("{name} en {} andere", paid.len() - 1)
        }
    });
    // One invoice can be paid in parts. Of two without a number nobody knows whether they are one.
    let mut invoices: Vec<(u64, Option<&str>)> = Vec::new();
    for one in payments {
        let (relation, number) = (one.relation.id, one.invoice.as_deref());
        let is_there = invoices.iter().any(|(id, other)| {
            *id == relation && number.zip(*other).is_some_and(|(a, b)| same_invoice(a, b))
        });
        if !is_there {
            invoices.push((relation, number));
        }
    }
    let what = match soort {
        // Below zero the money goes the other way, or it is a credit note: then only e-Boekhouden's own word is true.
        _ if payments.iter().any(|one| one.amount.0 < 0) => soort.naam().to_owned(),
        Soort::FactuurbetalingVerstuurd if invoices.len() > 1 => {
            format!("{} betaalde facturen", invoices.len())
        }
        Soort::FactuurbetalingOntvangen if paid.len() > 1 => {
            format!("Betaling van {} klanten", paid.len())
        }
        _ => soort.in_a_list().to_owned(),
    };
    Called { about, what }
}

/// The facts of a proposal that waits from 0.17.0 or before, with the words that this very payment has now: only where they are to the
/// letter what it was called then, by the request and the payments beside them. **Any other word stays,** and is a difference: a screen
/// reads by them what would happen.
pub fn in_words_of_now(was: &Facts, now: &Facts, body: &Value) -> Facts {
    let mut was = was.clone();
    let soort = body["mutatie"]["soort"].as_u64().and_then(Soort::from_nr);
    let (Some(soort), Some(booking)) = (soort, now.booking.as_ref()) else {
        return was;
    };
    if booking.payments.is_empty() {
        return was;
    }
    let paid = paid_by(&booking.payments);
    if let [first, rest @ ..] = &paid[..]
        && !rest.is_empty()
    {
        let then = first.name.as_ref();
        let then = then.map(|name| format!("{name} en {} andere", rest.len()));
        if was.about == then {
            was.about.clone_from(&now.about);
        }
    }
    // One that changes a mutation is called by its number, then as now.
    let is_new = now.what == Some(words_of_payment(soort, &booking.payments).what);
    if is_new && was.what.as_deref() == Some(soort.naam()) {
        was.what.clone_from(&now.what);
    }
    was
}

/// `Once::what` of a bank line.
pub const BANK_LINE: &str = "bankregel boeken";
/// `Once::what` of an amount on a day.
pub const AMOUNT: &str = "bedrag boeken";

/// The cents of a line with its btw, by the percentage its code is named after: 121,00 incl. and 100,00 excl. are one amount. Only to
/// know a booking by, and never to show as what e-Boekhouden makes of it: a cent more or less is known as another one.
fn with_btw(cents: i64, code: &str, in_ex: InEx) -> i64 {
    let percentage: i64 = code
        .rsplit('_')
        .next()
        .and_then(|end| end.parse().ok())
        .filter(|p| (0..=100).contains(p))
        .unwrap_or(0);
    match in_ex {
        InEx::Incl => cents,
        InEx::Excl => {
            let hundredths = cents * (100 + percentage);
            (hundredths + 50 * hundredths.signum()) / 100
        }
    }
}

/// What a booking puts in the books, so another one of the same is known whatever its words are: the invoice by its number, the bank
/// line, and the relatie (or the account, when no relatie goes along) with the amount and the day. From the request, so from what is
/// sent and nothing else. The one that says most comes first.
pub fn once_only(body: &Value) -> Vec<Once> {
    let mutatie = &body["mutatie"];
    let bankregel = body["importId"].as_u64();
    let (Some(soort), Some(datum)) = (
        mutatie["soort"].as_u64().and_then(Soort::from_nr),
        date_of(&mutatie["datum"]).map(dutch),
    ) else {
        return Vec::new();
    };
    let nr = soort.nr();
    // The same number however it is written: "2026-0141 " and "2026-0141".
    let number = |value: &Value| -> Option<(String, String)> {
        let shown = value.as_str()?.trim().to_owned();
        let known: String = shown.split_whitespace().collect::<String>().to_lowercase();
        (!known.is_empty()).then_some((known, shown))
    };
    let cents = |value: &Value| crate::cents::of(value);
    let numbers = |relatie: u64, number: &str| -> Vec<String> {
        let loose = loose(number);
        loose.iter().map(|n| format!("{relatie} {n}")).collect()
    };
    let rows = body["mutatieRegels"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let relatie = mutatie["relatieId"].as_u64();
    let in_ex = InEx::from_code(mutatie["inEx"].as_str().unwrap_or("IN"));
    let mut found = Vec::new();
    if soort.is_factuur()
        && let (Some(relatie), Some((known, shown))) = (relatie, number(&mutatie["factuur"]))
    {
        found.push(Once {
            what: "factuur boeken",
            which: format!("{nr} {relatie} {known}"),
            name: format!("factuur {shown} van relatie {relatie}"),
            bankregel,
            numbers: numbers(relatie, &shown),
        });
    }
    if let Some(id) = bankregel {
        found.push(Once {
            what: BANK_LINE,
            which: id.to_string(),
            name: format!("bankregel {id}"),
            bankregel,
            numbers: Vec::new(),
        });
    }
    if soort.is_betaling() {
        let mut per_relatie: Vec<(u64, i64)> = Vec::new();
        for row in rows {
            let (Some(relatie), Some((known, shown)), Some(bedrag)) = (
                row["relatieId"].as_u64(),
                number(&row["factuur"]),
                cents(&row["bedrag"]),
            ) else {
                continue;
            };
            match per_relatie.iter_mut().find(|(r, _)| *r == relatie) {
                Some((_, totaal)) => *totaal += bedrag,
                None => per_relatie.push((relatie, bedrag)),
            }
            found.push(Once {
                what: "factuur betalen",
                which: format!("{nr} {relatie} {known} {bedrag} {datum}"),
                name: format!(
                    "de betaling van {} op factuur {shown} van relatie {relatie} op {datum}",
                    crate::statement::euro(bedrag)
                ),
                bankregel,
                numbers: numbers(relatie, &shown),
            });
        }
        // The same money to the same one on the same day, whatever invoice it names.
        for (relatie, totaal) in per_relatie.into_iter().filter(|(_, totaal)| *totaal != 0) {
            found.push(Once {
                what: AMOUNT,
                which: format!("{nr} relatie {relatie} {totaal} {datum}"),
                name: format!(
                    "{} van {} op {datum} bij relatie {relatie}",
                    soort.naam(),
                    crate::statement::euro(totaal)
                ),
                bankregel,
                numbers: Vec::new(),
            });
        }
    } else if let Some(totaal) = rows
        .iter()
        .map(|row| {
            let code = row["btwCode"].as_str().unwrap_or_default();
            Some(with_btw(cents(&row["bedrag"])?, code, in_ex))
        })
        .sum::<Option<i64>>()
        // A memoriaal that comes to nothing is like every other one of its day.
        .filter(|totaal| *totaal != 0)
        && let Some(rekening) = mutatie["rekening"].as_u64()
    {
        let (which, bij) = match relatie {
            Some(relatie) => (
                format!("relatie {relatie}"),
                format!(" bij relatie {relatie}"),
            ),
            None => (format!("rekening {rekening}"), String::new()),
        };
        found.push(Once {
            what: AMOUNT,
            which: format!("{nr} {which} {totaal} {datum}"),
            name: format!(
                "{} van {} op {datum}{bij}",
                soort.naam(),
                crate::statement::euro(totaal)
            ),
            bankregel,
            numbers: Vec::new(),
        });
    }
    found
}

/// The same of a mutation as `GET mutatie/nr/{nr}/model` gives it. Nothing for one EB MCP cannot read.
pub fn once_of_model(model: &Value) -> Vec<Once> {
    Mutatie::from_model(model).map_or(Vec::new(), |was| once_only(&was.body(None, None)))
}

/// An invoice that is still open, as one named row of `openpost/gridtable/openpost`.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenPost {
    pub relatie_id: u64,
    pub factuur: String,
    /// What is still to be paid (`teOntvangen`); negative for a credit invoice.
    pub open: f64,
}

impl OpenPost {
    /// The open invoices in a page of that grid whose rows carry their column names.
    pub fn from_page(page: &Value) -> Vec<Self> {
        let rows = page.get("data").and_then(Value::as_array);
        rows.into_iter()
            .flatten()
            .filter_map(|row| {
                Some(Self {
                    relatie_id: row.get("relatieId")?.as_u64()?,
                    factuur: row.get("mutFactuur")?.as_str()?.trim().to_owned(),
                    open: row.get("teOntvangen")?.as_f64()?,
                })
            })
            .collect()
    }
}

/// When this edit turns a mutatie that was no payment into one: the kind it becomes and the relations whose
/// open invoices have to be read first. e-Boekhouden only says "Factuur niet gevonden" after the approval, and
/// takes a payment of more than is open without a word.
pub fn betalingen_na_te_kijken(
    args: &MutatieWijzigenArgs,
    model: &Value,
) -> Option<(Soort, Vec<u64>)> {
    let to = args.soort.filter(|to| to.is_betaling())?;
    let was = model.get("mutatie")?.get("soort")?.as_u64()?;
    if Soort::from_nr(was).is_some_and(Soort::is_betaling) {
        return None;
    }
    let mut ids: Vec<u64> = Vec::new();
    for betaling in args.betalingen.as_deref().unwrap_or_default() {
        if !ids.contains(&betaling.relatie_id) {
            ids.push(betaling.relatie_id);
        }
    }
    Some((to, ids))
}

/// The payments of a mutatie that becomes a payment, laid next to the open invoices: an invoice that is not
/// open or a payment of more than is open is refused, a payment of less is said in the proposal.
fn betalingen_passen(betalingen: &[Betaling], open: &[OpenPost]) -> Result<Vec<Words>, String> {
    let mut seen: Vec<(u64, String, f64)> = Vec::new();
    for b in betalingen {
        match seen
            .iter_mut()
            .find(|(r, f, _)| *r == b.relatie_id && same_invoice(f, &b.factuur))
        {
            Some((_, _, sum)) => *sum = round2(*sum + b.bedrag),
            None => seen.push((b.relatie_id, b.factuur.clone(), b.bedrag)),
        }
    }
    let mut left = Vec::new();
    for (relatie, factuur, bedrag) in seen {
        let post = open
            .iter()
            .find(|p| p.relatie_id == relatie && same_invoice(&p.factuur, &factuur))
            .ok_or_else(|| {
                format!(
                    "Factuur {factuur} van relatie {relatie} staat niet bij de open posten: bestaat hij niet, hoort hij bij een andere relatie, of is hij al helemaal betaald? Er is niets gewijzigd.", factuur = theirs(&factuur))
            })?;
        let rest = round2(post.open - bedrag);
        if (post.open >= 0.0) != (bedrag >= 0.0) || bedrag.abs() > post.open.abs() {
            return Err(format!(
                "De betaling van {} past niet op factuur {factuur}: daar staat nog {} open. Er is niets gewijzigd.",
                euro(bedrag),
                euro(post.open),
                factuur = theirs(&factuur)
            ));
        }
        if rest != 0.0 {
            left.push(ours!(
                "er blijft {} open na deze betaling van {}, op factuur {}",
                euro(rest),
                euro(bedrag),
                theirs(&factuur)
            ));
        }
    }
    Ok(left)
}

/// The lines of an edit: what it becomes, and right below each what that was where it was something else. What was there and is not any
/// more is named as well. A booking line or a payment that is still the same is the same one, also when it moved up; what is left
/// over is paired in its order.
fn with_what_it_was(before: Vec<Line>, after: Vec<Line>) -> Vec<Line> {
    // "Regel 2" and "Regel 3" are of one kind.
    let kind = |line: &Line| line.label.trim_end_matches(char::is_numeric).to_owned();
    let mut was: Vec<Option<Line>> = before.into_iter().map(Some).collect();
    let mut take = |fits: &dyn Fn(&Line) -> bool| {
        was.iter_mut()
            .find(|line| line.as_ref().is_some_and(fits))
            .and_then(Option::take)
    };
    let same: Vec<bool> = after
        .iter()
        .map(|is| take(&|was| was.value == is.value && kind(was) == kind(is)).is_some())
        .collect();
    let mut lines = Vec::new();
    for (is, same) in after.into_iter().zip(same) {
        let label = is.label.clone();
        let changed = (!same).then(|| take(&|was| kind(was) == kind(&is)));
        lines.push(is);
        if let Some(was) = changed {
            let was = was.map_or("er niet".words(), |was| was.value);
            lines.push(line(ours!("{} was", label), was));
        }
    }
    let gone = was.into_iter().flatten();
    lines.extend(gone.map(|was| line("Vervalt", ours!("{}: {}", was.label, was.value))));
    lines
}

pub fn mutatie_gewijzigd(
    args: &MutatieWijzigenArgs,
    model: &Value,
    books: &Books,
    open: Option<&[OpenPost]>,
) -> Result<Built, String> {
    let mut mutatie = Mutatie::from_model(model)?;
    let before = mutatie.clone();
    let becomes = args.soort.filter(|to| *to != before.soort);
    if let Some(to) = becomes {
        mutatie.turn_into(to, args, books)?;
    }
    only_what_goes_along(mutatie.soort, args.relatie_id, &args.factuur, args.termijn)?;
    if let Some(datum) = &args.datum {
        mutatie.datum = parse_date(datum)?;
    }
    if let Some(code) = &args.rekening {
        mutatie.rekening = books.rekening(code)?.id;
    }
    if let Some(omschrijving) = &args.omschrijving {
        let was = mutatie.omschrijving.clone();
        mutatie.omschrijving = omschrijving.trim().to_owned();
        // A line that only repeated the mutatie's omschrijving follows it, as on e-Boekhouden's screen.
        for regel in &mut mutatie.regels {
            if regel.omschrijving.as_deref() == Some(was.as_str()) {
                regel.omschrijving = None;
            }
        }
    }
    if let Some(relatie) = args.relatie_id {
        mutatie.relatie_id = Some(relatie);
    }
    if let Some(factuur) = &args.factuur {
        mutatie.factuur = text(&Some(factuur.clone()));
    }
    if let Some(termijn) = args.termijn {
        mutatie.termijn = Some(termijn);
    }
    if let Some(in_ex) = args.bedragen {
        if mutatie.soort == Soort::Memoriaal || mutatie.soort.is_betaling() {
            return Err(format!(
                "{} kent geen incl of excl btw",
                mutatie.soort.naam()
            ));
        }
        mutatie.in_ex = in_ex;
    }
    if let Some(boekstuk) = &args.boekstuk {
        mutatie.boekstuk = text(&Some(boekstuk.clone()));
    }
    if let Some(regels) = &args.regels {
        if mutatie.soort.is_betaling() {
            return Err("Een factuurbetaling heeft betalingen, geen regels".into());
        }
        mutatie.regels = regels_from(regels, books)?;
    }
    if let Some(betalingen) = &args.betalingen {
        if !mutatie.soort.is_betaling() {
            return Err("Betalingen horen alleen bij een factuurbetaling".into());
        }
        mutatie.betalingen = betalingen_from(betalingen)?;
    }
    mutatie.check()?;
    if let Some(categorie) = becomes.and_then(Soort::categorie) {
        let rekening = books.by_id(mutatie.rekening);
        if rekening.is_none_or(|r| !r.categorie.eq_ignore_ascii_case(categorie)) {
            return Err(format!(
                "{} wordt geboekt op een rekening van de categorie {categorie}, en {} is dat niet",
                mutatie.soort.naam(),
                books.label(mutatie.rekening)
            ));
        }
    }
    if mutatie == before {
        return Err("Er is niets gewijzigd: geef aan wat er anders moet".into());
    }
    let mut lines = vec![line("Mutatie", ours!("nr {}", args.nr))];
    lines.extend(with_what_it_was(
        before.lines(books, None, true),
        mutatie.lines(books, None, true),
    ));
    if let Some(relatie) = before
        .relatie_id
        .filter(|_| !before.soort.takes_relatie() && !mutatie.soort.takes_relatie())
    {
        lines.push(line(
            "Let op",
            ours!("bij deze mutatie staat relatie {}, en die gaat niet mee: e-Boekhouden kent er geen bij deze soort", relatie),
        ));
    }
    if let Some(to) = becomes {
        for warning in before.soort_warnings(to, books) {
            lines.push(line("Let op", warning));
        }
        if to.is_betaling() && !before.soort.is_betaling() {
            // Never a payment on an invoice nobody looked up.
            let open =
                open.ok_or("De open posten zijn niet opgezocht: de wijziging gaat niet door")?;
            for warning in betalingen_passen(&mutatie.betalingen, open)? {
                lines.push(line("Let op", warning));
            }
        }
    }
    // New lines replace the old ones: a kostenplaats an old line had and no new line carries lapses, said aloud.
    let mut vervalt: Vec<u64> = Vec::new();
    for id in before.regels.iter().filter_map(|r| r.kostenplaats) {
        if !mutatie.regels.iter().any(|r| r.kostenplaats == Some(id)) && !vervalt.contains(&id) {
            vervalt.push(id);
        }
    }
    for id in vervalt {
        lines.push(line(
            "Kostenplaats",
            ours!("kostenplaats {} vervalt", books.kostenplaats_label(id)),
        ));
    }
    Ok(Built {
        body: mutatie.body(Some(args.nr), None),
        title: match becomes {
            Some(to) => ours!(
                "Mutatie {} wijzigen ({} naar {})",
                args.nr,
                before.soort.naam(),
                to.naam()
            ),
            None => ours!("Mutatie {} wijzigen ({})", args.nr, mutatie.soort.naam()),
        },
        lines,
    })
}

// ---------------------------------------------------------------- facturen en abonnementen

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct FactuurRegelArg {
    /// Aantal (standaard 1).
    pub aantal: Option<f64>,
    /// Omschrijving van het product of de dienst.
    pub omschrijving: String,
    /// Prijs per eenheid, incl. of excl. btw volgens `bedragen`.
    pub prijs: f64,
    /// Btw-code voor verkoop, bijvoorbeeld HOOG_VERK_21, LAAG_VERK_9 of GEEN.
    pub btw_code: String,
    /// Code van de omzetrekening in het rekeningschema, bijvoorbeeld "8000".
    pub tegenrekening: String,
    /// Productcode (optioneel).
    pub code: Option<String>,
    /// Id van het artikel waar de regel bij hoort (uit artikelen). Zonder: een losse regel.
    pub artikel_id: Option<u64>,
    /// Id van de eenheid, bijvoorbeeld stuk of uur (uit eenheden, of eenheidId van het artikel).
    pub eenheid_id: Option<u64>,
}

/// Wat er aan één bestaande regel verandert; wat je niet noemt blijft zoals het is.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct FactuurRegelWijzigArg {
    /// Id van de regel (uit factuur of abonnement, bij regels).
    pub id: u64,
    /// Nieuw aantal.
    pub aantal: Option<f64>,
    /// Nieuwe omschrijving.
    pub omschrijving: Option<String>,
    /// Nieuwe prijs per eenheid, incl. of excl. btw zoals de factuur of het abonnement nu staat.
    pub prijs: Option<f64>,
    /// Nieuwe btw-code voor verkoop.
    pub btw_code: Option<String>,
    /// Code van de nieuwe omzetrekening.
    pub tegenrekening: Option<String>,
    /// Nieuwe productcode.
    pub code: Option<String>,
    /// Id van het artikel waar de regel bij gaat horen (uit artikelen).
    pub artikel_id: Option<u64>,
    /// Id van de nieuwe eenheid (uit eenheden).
    pub eenheid_id: Option<u64>,
}

/// Whether a line may have aantal 0. A subscription keeps such a line as a place that bills nothing for now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Zero {
    Refused,
    Allowed,
}

/// The aantal of a line: a number, and not 0 where that has no use.
fn aantal_of(aantal: f64, what: &str, zero: Zero) -> Result<f64, String> {
    if !aantal.is_finite() || (aantal == 0.0 && zero == Zero::Refused) {
        return Err(format!("Het aantal van {what} is geen geldig getal"));
    }
    Ok(aantal)
}

/// A btw code an invoice line can carry.
fn verkoop_btw<'a>(books: &'a Books, code: &str) -> Result<&'a Btw, String> {
    let btw = books.btw(code)?;
    if btw.soort == "INK" {
        return Err(format!(
            "Btw-code {} is voor inkoop; een factuur wil een verkoopcode of GEEN",
            btw.code
        ));
    }
    if btw.code.starts_with("AFW") {
        return Err("Een afwijkend btw-percentage kan EB MCP niet op een factuur zetten".into());
    }
    Ok(btw)
}

/// A line's price without and with btw, from the price as the document counts it.
fn excl_incl(prijs: f64, percentage: f64, in_ex: InEx) -> (f64, f64) {
    let factor = 1.0 + percentage / 100.0;
    match in_ex {
        InEx::Excl => (prijs, round2(prijs * factor)),
        InEx::Incl => (round4(prijs / factor), prijs),
    }
}

/// What a line of an invoice comes to, without and with btw, as far as it is known here. For every total on a card: of a new invoice, a credit
/// invoice and one of a quote.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LineSum {
    pub excl: Option<f64>,
    pub incl: Option<f64>,
}

impl LineSum {
    /// From the line as it goes out (`prijsExcl`, `prijsIncl`, `aantal`, `korting`, `btw`). The price that leads is that of the document. `net`:
    /// what e-Boekhouden itself says it is after the discount. The other half is known for a btw that is only its percentage: not for one that
    /// is shifted, foreign or without a percentage.
    pub fn of(item: &Value, in_ex: InEx, net: Option<f64>, books: &Books) -> Self {
        let number = |key: &str| match &item[key] {
            Value::String(text) => text.trim().parse().ok(),
            value => value.as_f64(),
        };
        let lead = net.or_else(|| {
            let many = number("aantal")?;
            let price = number(match in_ex {
                InEx::Excl => "prijsExcl",
                InEx::Incl => "prijsIncl",
            })?;
            let all = many * price;
            match &item["korting"] {
                Value::Null => Some(all),
                Value::String(none) if none.trim().is_empty() => Some(all),
                _ => match number("korting")? {
                    0.0 => Some(all),
                    korting if crate::listed::in_percent(item) => {
                        Some(all * (1.0 - korting / 100.0))
                    }
                    // Whether an amount goes off the whole line or off each piece is not known, nor whether it goes off a line that is
                    // credited or on it. Of one piece it is the same.
                    korting => (many == 1.0).then_some(all - korting),
                },
            }
        });
        let lead = lead.map(round2);
        let code = item["btw"].as_str().unwrap_or_default();
        let percentage = plain_btw(books, code, Soort::FactuurVerstuurd).map(|p| p as f64 / 100.0);
        let other = lead.zip(percentage);
        match in_ex {
            InEx::Excl => Self {
                excl: lead,
                incl: other.map(|(excl, btw)| excl + round2(excl * btw)),
            },
            InEx::Incl => Self {
                excl: other.map(|(incl, btw)| round2(incl / (1.0 + btw))),
                // With a shifted btw it may well be that what is incl. is not asked at all.
                incl: other.map(|(incl, _)| incl),
            },
        }
    }

    /// The rows with the totals. A line of which it is not known leaves the whole of it unknown.
    pub fn total(lines: &[Self], in_ex: InEx) -> [Line; 2] {
        let sum = |of: fn(&Self) -> Option<f64>| lines.iter().map(of).sum::<Option<f64>>();
        let shown = |total: Option<f64>, leads: bool| match total {
            Some(total) if leads => euro(total),
            // By how it rounds the btw it can be a cent or so more or less.
            Some(total) => ours!("{}, op de afronding na", euro(total)),
            None => "rekent e-Boekhouden uit".words(),
        };
        let incl = shown(sum(|line| line.incl), in_ex == InEx::Incl);
        let excl = shown(sum(|line| line.excl), in_ex == InEx::Excl);
        [
            line("Totaal incl. btw", incl),
            line("Totaal excl. btw", excl),
        ]
    }
}

/// A line of an invoice or subscription as `factuur/model` and `abonnement/model` take it in `factuurItems.insert`.
fn factuur_item(
    regel: &FactuurRegelArg,
    index: usize,
    in_ex: InEx,
    zero: Zero,
    books: &Books,
) -> Result<(Value, Line), String> {
    let n = index + 1;
    let omschrijving = regel.omschrijving.trim();
    if omschrijving.is_empty() {
        return Err(format!("Regel {n} heeft geen omschrijving"));
    }
    let aantal = aantal_of(regel.aantal.unwrap_or(1.0), &format!("regel {n}"), zero)?;
    let prijs = amount(regel.prijs, &format!("De prijs van regel {n}"))?;
    let btw = verkoop_btw(books, &regel.btw_code)?;
    let (excl, incl) = excl_incl(prijs, btw.percentage, in_ex);
    let rekening = books.rekening(&regel.tegenrekening)?;
    let mut item = Map::new();
    item.insert("id".into(), json!(-(n as i64)));
    item.insert("factuurId".into(), json!(0));
    item.insert("aantal".into(), json!(aantal));
    item.insert("omschrijving".into(), json!(omschrijving));
    item.insert("prijs".into(), Value::Null);
    item.insert("btw".into(), json!(btw.code));
    item.insert("grootboekId".into(), json!(rekening.id));
    item.insert("prijsExcl".into(), json!(excl));
    item.insert("prijsIncl".into(), json!(incl));
    item.insert("kortingIsPerc".into(), json!(true));
    item.insert("volgorde".into(), json!(index));
    let mut on = vec![rekening.label()];
    if let Some(code) = text(&regel.code) {
        on.push(ours!("productcode {}", theirs(&code)));
        item.insert("code".into(), json!(code));
    }
    if let Some(id) = regel.artikel_id.filter(|id| *id != 0) {
        on.push(ours!("artikel id {}", id));
        item.insert("artikelId".into(), json!(id));
    }
    if let Some(id) = regel.eenheid_id.filter(|id| *id != 0) {
        on.push(ours!("eenheid id {}", id));
        item.insert("eenheidId".into(), json!(id));
    }
    let shown = line(
        ours!("Regel {}", n),
        ours!(
            "{} x voor {} per stuk ({}), op {}: {}",
            quantity(aantal),
            euro(prijs),
            theirs(&btw.naam),
            Words::join(on, ", "),
            theirs(omschrijving)
        ),
    );
    Ok((Value::Object(item), shown))
}

fn factuur_items(
    regels: &[FactuurRegelArg],
    in_ex: InEx,
    zero: Zero,
    books: &Books,
) -> Result<(Vec<Value>, Vec<Line>), String> {
    if regels.is_empty() {
        return Err("Geef minstens één regel".into());
    }
    if regels.len() > MAX_REGELS {
        return Err(format!("Hoogstens {MAX_REGELS} regels"));
    }
    let mut items = Vec::new();
    let mut lines = vec![line("Prijzen", in_ex.naam())];
    for (i, regel) in regels.iter().enumerate() {
        let (item, shown) = factuur_item(regel, i, in_ex, zero, books)?;
        items.push(item);
        lines.push(shown);
    }
    let sums: Vec<LineSum> = items
        .iter()
        .map(|item| LineSum::of(item, in_ex, None, books))
        .collect();
    lines.extend(LineSum::total(&sums, in_ex));
    Ok((items, lines))
}

/// What an edit of an invoice or subscription asks of its lines.
struct RegelEdit<'a> {
    bedragen: Option<InEx>,
    regels: Option<&'a [FactuurRegelArg]>,
    toevoegen: Option<&'a [FactuurRegelArg]>,
    wijzigen: Option<&'a [FactuurRegelWijzigArg]>,
    verwijderen: Option<&'a [u64]>,
}

/// A line's place in its document, which e-Boekhouden gives as a number or as text.
fn volgorde_of(item: &Value) -> Option<u64> {
    let volgorde = item.get("volgorde")?;
    volgorde
        .as_u64()
        .or_else(|| volgorde.as_str()?.trim().parse().ok())
}

/// One existing line with the named changes, as `factuurItems.update` takes it: the line as it was read, so
/// its id, artikel, eenheid, kostenplaats, korting and place stay, with only what the edit names set anew.
fn changed_item(
    now: &Value,
    place: usize,
    edit: &FactuurRegelWijzigArg,
    in_ex: InEx,
    zero: Zero,
    books: &Books,
) -> Result<(Value, Line), String> {
    let what = format!("regel {place}");
    let mut item = now
        .as_object()
        .cloned()
        .ok_or("e-Boekhouden gaf een regel in een onbekende vorm terug")?;
    let was = now
        .get("omschrijving")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let mut says = Vec::new();
    if let Some(aantal) = edit.aantal {
        let aantal = aantal_of(aantal, &what, zero)?;
        let old = now.get("aantal").and_then(Value::as_f64).unwrap_or(0.0);
        says.push(ours!("aantal {} (was {})", quantity(aantal), quantity(old)));
        item.insert("aantal".into(), json!(aantal));
    }
    if let Some(omschrijving) = &edit.omschrijving {
        let omschrijving = omschrijving.trim();
        if omschrijving.is_empty() {
            return Err(format!("De omschrijving van {what} mag niet leeg zijn"));
        }
        says.push(ours!("omschrijving {}", theirs(omschrijving)));
        item.insert("omschrijving".into(), json!(omschrijving));
    }
    if edit.prijs.is_some() || edit.btw_code.is_some() {
        let code = match &edit.btw_code {
            Some(code) => code.clone(),
            None => now
                .get("btw")
                .and_then(Value::as_str)
                .ok_or("e-Boekhouden gaf een regel zonder btw-code terug")?
                .to_owned(),
        };
        let btw = verkoop_btw(books, &code)?;
        let key = match in_ex {
            InEx::Excl => "prijsExcl",
            InEx::Incl => "prijsIncl",
        };
        let old = now.get(key).and_then(Value::as_f64);
        let prijs = match edit.prijs {
            Some(prijs) => amount(prijs, &format!("De prijs van {what}"))?,
            None => old.ok_or("e-Boekhouden gaf een regel zonder prijs terug")?,
        };
        let (excl, incl) = excl_incl(prijs, btw.percentage, in_ex);
        if edit.prijs.is_some() {
            says.push(ours!(
                "prijs {} (was {})",
                euro(prijs),
                old.map(euro).unwrap_or_else(|| "onbekend".into())
            ));
        }
        if edit.btw_code.is_some() {
            says.push(ours!("btw {}", theirs(&btw.naam)));
            item.insert("btw".into(), json!(btw.code));
        }
        item.insert("prijsExcl".into(), json!(excl));
        item.insert("prijsIncl".into(), json!(incl));
    }
    if let Some(code) = &edit.tegenrekening {
        let rekening = books.rekening(code)?;
        says.push(ours!(
            "op {}",
            theirs(format!("{} {}", rekening.code, rekening.naam))
        ));
        item.insert("grootboekId".into(), json!(rekening.id));
    }
    if let Some(code) = &edit.code {
        says.push(ours!("productcode {}", theirs(code.trim())));
        item.insert("code".into(), json!(code.trim()));
    }
    if let Some(id) = edit.artikel_id {
        says.push(ours!("artikel id {}", id));
        item.insert("artikelId".into(), json!(id));
    }
    if let Some(id) = edit.eenheid_id {
        says.push(ours!("eenheid id {}", id));
        item.insert("eenheidId".into(), json!(id));
    }
    if says.is_empty() {
        return Err(format!(
            "Bij {what} (id {}) staat niets dat anders moet",
            edit.id
        ));
    }
    let shown = line(
        ours!("Regel {} wordt", place),
        ours!(
            "{}{}. Het gaat om: {}",
            Words::join(says, ", "),
            crate::listed::korting(now),
            theirs(&was)
        ),
    );
    Ok((Value::Object(item), shown))
}

/// The `factuurItems` of an edit and what it shows, or `None` when the edit leaves the lines alone. With
/// `regels` every line is replaced; otherwise lines are added, changed and removed one by one and the others
/// are not sent at all, so they stay exactly as they are.
fn regel_changes(
    edit: &RegelEdit<'_>,
    items: &Value,
    kept: InEx,
    zero: Zero,
    books: &Books,
) -> Result<Option<(Value, InEx, Vec<Line>)>, String> {
    let some = |list: Option<usize>| list.is_some_and(|len| len > 0);
    let one_by_one = some(edit.toevoegen.map(<[_]>::len))
        || some(edit.wijzigen.map(<[_]>::len))
        || some(edit.verwijderen.map(<[_]>::len));
    if let Some(regels) = edit.regels {
        if one_by_one {
            return Err("Geef regels (vervangt alles) of regels_toevoegen, regels_wijzigen en regels_verwijderen, niet allebei".into());
        }
        let in_ex = edit.bedragen.unwrap_or(kept);
        let (new_items, item_lines) = factuur_items(regels, in_ex, zero, books)?;
        let mut lines = vec![line("Regels", "alle regels worden vervangen door:")];
        lines.extend(item_lines);
        return Ok(Some((
            json!({"insert": new_items, "update": [], "delete": item_ids(items)}),
            in_ex,
            lines,
        )));
    }
    if edit.bedragen.is_some() {
        return Err(
            "Incl of excl btw wijzigen kan alleen samen met regels, die alle regels vervangen"
                .into(),
        );
    }
    if !one_by_one {
        return Ok(None);
    }
    let now: &[Value] = items.as_array().map(Vec::as_slice).unwrap_or_default();
    // A line is named by its id; its place (1, 2, 3) is how the user knows it.
    let find = |id: u64| {
        now.iter()
            .position(|item| item.get("id").and_then(Value::as_u64) == Some(id))
            .ok_or_else(|| format!("Er is geen regel met id {id}; lees de regels eerst opnieuw"))
    };
    let mut touched = std::collections::HashSet::new();
    let mut lines = Vec::new();
    let mut delete = Vec::new();
    for id in edit.verwijderen.unwrap_or_default() {
        let at = find(*id)?;
        if !touched.insert(*id) {
            return Err(format!("Regel id {id} staat twee keer in de wijziging"));
        }
        let item = &now[at];
        lines.push(line(
            ours!("Regel {} vervalt", at + 1),
            crate::listed::item(item),
        ));
        delete.push(json!(id));
    }
    let mut update = Vec::new();
    for change in edit.wijzigen.unwrap_or_default() {
        let at = find(change.id)?;
        if !touched.insert(change.id) {
            return Err(format!(
                "Regel id {} staat twee keer in de wijziging",
                change.id
            ));
        }
        let (item, shown) = changed_item(&now[at], at + 1, change, kept, zero, books)?;
        update.push(item);
        lines.push(shown);
    }
    let added = edit.toevoegen.unwrap_or_default();
    let left = now.len() - delete.len() + added.len();
    if left == 0 {
        return Err("Er moet minstens één regel overblijven".into());
    }
    if left > MAX_REGELS {
        return Err(format!("Hoogstens {MAX_REGELS} regels"));
    }
    // New lines go after the last one there is, also after one that is removed in the same edit.
    let first = now
        .iter()
        .filter_map(volgorde_of)
        .max()
        .map_or(0, |last| last as usize + 1)
        .max(now.len());
    let mut insert = Vec::new();
    for (i, regel) in added.iter().enumerate() {
        let (mut item, shown) = factuur_item(regel, first + i, kept, zero, books)?;
        // The new lines of one edit are told apart by a negative id of their own: -1, -2, ...
        item["id"] = json!(-(i as i64 + 1));
        insert.push(item);
        lines.push(line(
            ours!("Regel {} komt erbij", first + i + 1),
            shown.value,
        ));
    }
    let mut kept_items = Vec::new();
    for (at, item) in now.iter().enumerate() {
        if !item
            .get("id")
            .and_then(Value::as_u64)
            .is_some_and(|id| touched.contains(&id))
        {
            kept_items.push(item);
            lines.push(line(
                ours!("Regel {} blijft", at + 1),
                crate::listed::item(item),
            ));
        }
    }
    // What it comes to with all of them: those that stay, that change and that are new.
    let sums: Vec<LineSum> = kept_items
        .into_iter()
        .chain(&update)
        .chain(&insert)
        .map(|item| LineSum::of(item, kept, None, books))
        .collect();
    lines.extend(LineSum::total(&sums, kept));
    Ok(Some((
        json!({"insert": insert, "update": update, "delete": delete}),
        kept,
        lines,
    )))
}

fn item_ids(items: &Value) -> Vec<Value> {
    items
        .as_array()
        .map(|rows| rows.iter().filter_map(|r| r.get("id").cloned()).collect())
        .unwrap_or_default()
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct FactuurToevoegenArgs {
    /// Id van de relatie (de klant).
    pub relatie_id: u64,
    /// Factuurdatum, JJJJ-MM-DD (standaard vandaag).
    pub datum: Option<String>,
    /// Factuurnummer (standaard het volgende nummer dat e-Boekhouden voorstelt).
    pub nummer: Option<String>,
    /// Betalingstermijn in dagen (standaard 0, zoals het formulier van e-Boekhouden).
    pub termijn: Option<u32>,
    /// Zijn de prijzen incl of excl btw (standaard excl).
    pub bedragen: Option<InEx>,
    /// De producten of diensten op de factuur.
    pub regels: Vec<FactuurRegelArg>,
    /// Tekst onderaan de factuur.
    pub factuurtekst: Option<String>,
    /// Kenmerk van de klant.
    pub kenmerk: Option<String>,
    /// De factuur meteen boeken als mutatie (standaard zoals het in e-Boekhouden is ingesteld).
    pub direct_boeken: Option<bool>,
    /// Id van het factuursjabloon voor de opmaak (uit sjablonen met soort factuur; standaard het sjabloon dat de administratie heeft ingesteld).
    pub sjabloon_id: Option<u64>,
    /// Naam van het account in EB MCP, zoals status hem noemt. Verplicht zodra er meer dan één account in EB MCP staat.
    pub account: Option<String>,
}

/// The invoice layout template a tool asks for, checked against the administration's own
/// (`factuursjabloon/gridtable`, rows with names): it must be there and active. Gives its id and name.
pub fn factuur_sjabloon(id: u64, sjablonen: Option<&Value>) -> Result<(u64, String), String> {
    let rows: Vec<Value> = match sjablonen {
        Some(Value::Array(rows)) => rows.clone(),
        Some(grid) => grid
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let naam = |row: &Value| {
        row.get("naam")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let inactief = |row: &Value| {
        row.get("inactief")
            .is_some_and(|v| v.as_bool() == Some(true) || v.as_u64() == Some(1))
    };
    let actief = || {
        rows.iter()
            .filter(|r| !inactief(r))
            .filter_map(|r| Some(format!("{} ({})", theirs(naam(r)), r.get("id")?.as_u64()?)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match rows
        .iter()
        .find(|r| r.get("id").and_then(Value::as_u64) == Some(id))
    {
        None => Err(format!(
            "Geen factuursjabloon met id {id} in deze administratie. Kies uit: {}",
            actief()
        )),
        Some(row) if inactief(row) => Err(format!(
            "Factuursjabloon {} staat op inactief. Kies een actief sjabloon: {}",
            theirs(naam(row)),
            actief()
        )),
        Some(row) => Ok((id, naam(row))),
    }
}

/// The name of any of the administration's invoice templates, inactive ones too: for the old value of an edit.
fn factuur_sjabloon_naam(id: u64, sjablonen: Option<&Value>) -> Option<String> {
    let rows = match sjablonen? {
        Value::Array(rows) => rows.clone(),
        grid => grid.get("data")?.as_array()?.clone(),
    };
    rows.iter()
        .find(|r| r.get("id").and_then(Value::as_u64) == Some(id))
        .and_then(|r| r.get("naam")?.as_str().map(|n| n.trim().to_owned()))
}

/// What a new invoice takes from the administration's settings.
#[derive(Clone, Debug)]
pub struct FactuurContext {
    /// `factuur/nextfactuurnummer`.
    pub volgend_nummer: String,
    /// `factuursetting.factuurSjabloonId`.
    pub sjabloon_id: u64,
    /// `factuursetting.verwerken`: book a new invoice at once.
    pub verwerken: bool,
    pub vandaag: Date,
}

/// `sjablonen` is the administration's `factuursjabloon/gridtable`, read only when the tool names a template.
pub fn factuur_nieuw(
    args: &FactuurToevoegenArgs,
    context: &FactuurContext,
    books: &Books,
    sjablonen: Option<&Value>,
) -> Result<Built, String> {
    let in_ex = args.bedragen.unwrap_or(InEx::Excl);
    let datum = args
        .datum
        .as_deref()
        .map(parse_date)
        .transpose()?
        .unwrap_or(context.vandaag);
    let nummer = text(&args.nummer).unwrap_or_else(|| context.volgend_nummer.clone());
    if nummer.is_empty() {
        return Err("Geef een factuurnummer".into());
    }
    let (items, item_lines) = factuur_items(&args.regels, in_ex, Zero::Refused, books)?;
    let sjabloon = args
        .sjabloon_id
        .map(|id| factuur_sjabloon(id, sjablonen))
        .transpose()?;
    let boeken = args.direct_boeken.unwrap_or(context.verwerken);
    let mut factuur = Map::new();
    factuur.insert("relatieId".into(), json!(args.relatie_id));
    factuur.insert("nummer".into(), json!(nummer));
    factuur.insert("inEx".into(), json!(in_ex.code()));
    factuur.insert("datum".into(), date_object(datum));
    factuur.insert("termijn".into(), json!(args.termijn.unwrap_or(0)));
    factuur.insert(
        "sjabloonId".into(),
        json!(sjabloon.as_ref().map_or(context.sjabloon_id, |(id, _)| *id)),
    );
    factuur.insert("emailSjabloonId".into(), Value::Null);
    factuur.insert("type".into(), json!("N"));
    factuur.insert("btwLaag".into(), json!(0));
    factuur.insert("btwHoog".into(), json!(0));
    factuur.insert("totaal".into(), json!(0));
    if let Some(tekst) = text(&args.factuurtekst) {
        factuur.insert("factuurtekst".into(), json!(tekst));
    }
    if let Some(kenmerk) = text(&args.kenmerk) {
        factuur.insert("kenmerk".into(), json!(kenmerk));
    }
    let mut body = Map::new();
    body.insert("factuur".into(), Value::Object(factuur));
    body.insert(
        "factuurItems".into(),
        json!({"insert": items, "update": [], "delete": []}),
    );
    if boeken {
        body.insert(
            "verwerk".into(),
            json!({"grootboekrekeningId": books.debiteuren()?.id}),
        );
    }
    let mut lines = vec![
        line("Relatie", books.relatie_label(args.relatie_id)),
        line("Factuurnummer", theirs(&nummer)),
        line("Datum", dutch(datum)),
        line(
            "Betalingstermijn",
            ours!("{} dagen", args.termijn.unwrap_or(0)),
        ),
    ];
    if let Some((_, naam)) = &sjabloon {
        lines.push(line("Factuursjabloon", theirs(naam)));
    }
    if let Some(kenmerk) = text(&args.kenmerk) {
        lines.push(line("Kenmerk", theirs(kenmerk)));
    }
    lines.extend(item_lines);
    if let Some(tekst) = text(&args.factuurtekst) {
        lines.push(line("Factuurtekst", theirs(tekst)));
    }
    lines.push(line(
        "Boeken",
        if boeken {
            "meteen als mutatie Factuur verstuurd"
        } else {
            "nog niet"
        },
    ));
    Ok(Built {
        body: Value::Object(body),
        title: ours!("Factuur {} toevoegen", theirs(&nummer)),
        lines,
    })
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct FactuurWijzigenArgs {
    /// Id van de factuur (uit facturen).
    pub id: u64,
    /// Nieuwe factuurdatum, JJJJ-MM-DD.
    pub datum: Option<String>,
    /// Nieuw factuurnummer.
    pub nummer: Option<String>,
    /// Nieuwe betalingstermijn in dagen.
    pub termijn: Option<u32>,
    /// Nieuwe tekst onderaan de factuur.
    pub factuurtekst: Option<String>,
    /// Nieuw kenmerk.
    pub kenmerk: Option<String>,
    /// Prijzen incl of excl btw. Alleen samen met `regels`.
    pub bedragen: Option<InEx>,
    /// Vervangt alle regels van de factuur. Laat weg om ze te houden. Voor één of enkele regels zijn regels_toevoegen, regels_wijzigen en regels_verwijderen veiliger: die laten de andere regels onaangeraakt.
    pub regels: Option<Vec<FactuurRegelArg>>,
    /// Regels die erbij komen, achter de bestaande. De andere regels blijven zoals ze zijn. Niet samen met `regels`.
    pub regels_toevoegen: Option<Vec<FactuurRegelArg>>,
    /// Bestaande regels die veranderen, op hun id; alleen wat je per regel noemt verandert. Niet samen met `regels`.
    pub regels_wijzigen: Option<Vec<FactuurRegelWijzigArg>>,
    /// Ids van regels die vervallen. Niet samen met `regels`.
    pub regels_verwijderen: Option<Vec<u64>>,
    /// Ander factuursjabloon voor de opmaak (id uit sjablonen met soort factuur).
    pub sjabloon_id: Option<u64>,
    /// Naam van het account in EB MCP, zoals status hem noemt. Verplicht zodra er meer dan één account in EB MCP staat.
    pub account: Option<String>,
}

/// The fields of an invoice or subscription that an edit sends back, taken from how it is now.
fn factuur_kept(now: &Value, kind: &str) -> Result<Map<String, Value>, String> {
    let bad = || format!("e-Boekhouden gaf {kind} in een onbekende vorm terug");
    let mut kept = Map::new();
    kept.insert(
        "id".into(),
        now.get("id")
            .filter(|v| v.is_u64())
            .cloned()
            .ok_or_else(bad)?,
    );
    kept.insert(
        "relatieId".into(),
        now.get("relatieId")
            .filter(|v| v.is_u64())
            .cloned()
            .ok_or_else(bad)?,
    );
    kept.insert(
        "nummer".into(),
        now.get("nummer")
            .filter(|v| v.is_string())
            .cloned()
            .ok_or_else(bad)?,
    );
    kept.insert(
        "inEx".into(),
        now.get("inEx")
            .filter(|v| v.is_string())
            .cloned()
            .ok_or_else(bad)?,
    );
    kept.insert(
        "termijn".into(),
        now.get("termijn").cloned().unwrap_or(json!(0)),
    );
    kept.insert(
        "sjabloonId".into(),
        now.get("sjabloonId").cloned().ok_or_else(bad)?,
    );
    for name in [
        "factuurtekst",
        "kenmerk",
        "printen",
        "emailen",
        "incasso",
        "versturenViaPeppol",
        "geenFactuur",
        "autoVerwerk",
        "factOm1",
        "factOm2",
        "factOm3",
    ] {
        if let Some(value) = now.get(name) {
            kept.insert(name.into(), value.clone());
        }
    }
    kept.insert("btwLaag".into(), json!(0));
    kept.insert("btwHoog".into(), json!(0));
    kept.insert("totaal".into(), json!(0));
    Ok(kept)
}

/// `sjablonen` is the administration's `factuursjabloon/gridtable`, read only when the tool names a template.
pub fn factuur_gewijzigd(
    args: &FactuurWijzigenArgs,
    now: &Value,
    items: &Value,
    books: &Books,
    sjablonen: Option<&Value>,
) -> Result<Built, String> {
    let mut factuur = factuur_kept(now, "deze factuur")?;
    let old_nummer = now
        .get("nummer")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let mut lines = vec![line("Factuur", theirs(&old_nummer))];
    if let Some(relatie) = now.get("relatieId").and_then(Value::as_u64) {
        lines.push(line("Relatie", books.relatie_label(relatie)));
    }
    let mut changed = false;
    factuur.insert("type".into(), json!("N"));
    factuur.insert("emailSjabloonId".into(), Value::Null);
    let datum = match &args.datum {
        Some(datum) => {
            let datum = parse_date(datum)?;
            lines.push(line("Datum wordt", dutch(datum)));
            changed = true;
            datum
        }
        None => now
            .get("datum")
            .and_then(date_of)
            .ok_or("e-Boekhouden gaf deze factuur zonder datum terug")?,
    };
    factuur.insert("datum".into(), date_object(datum));
    let mut body = Map::new();
    if let Some(nummer) = text(&args.nummer).filter(|n| *n != old_nummer) {
        lines.push(line("Factuurnummer wordt", theirs(&nummer)));
        // The web form sends this along so that the invoice's mutatie and open post follow the new number.
        body.insert(
            "updateRelated".into(),
            json!({"oldFactuurNummer": old_nummer, "factuurNummer": nummer, "oldRelatieId": factuur["relatieId"], "relatieId": factuur["relatieId"]}),
        );
        factuur.insert("nummer".into(), json!(nummer));
        changed = true;
    }
    if let Some(termijn) = args.termijn {
        lines.push(line("Betalingstermijn wordt", ours!("{} dagen", termijn)));
        factuur.insert("termijn".into(), json!(termijn));
        changed = true;
    }
    if let Some(tekst) = &args.factuurtekst {
        lines.push(line("Factuurtekst wordt", theirs(tekst.trim())));
        factuur.insert("factuurtekst".into(), json!(tekst.trim()));
        changed = true;
    }
    if let Some(kenmerk) = &args.kenmerk {
        lines.push(line("Kenmerk wordt", theirs(kenmerk.trim())));
        factuur.insert("kenmerk".into(), json!(kenmerk.trim()));
        changed = true;
    }
    // Keeping the template the invoice has is no change, also when that template is inactive by now.
    let old = now.get("sjabloonId").and_then(Value::as_u64);
    if let Some(id) = args.sjabloon_id.filter(|id| Some(*id) != old) {
        let (id, naam) = factuur_sjabloon(id, sjablonen)?;
        {
            let was = old
                .and_then(|old| factuur_sjabloon_naam(old, sjablonen))
                .unwrap_or_else(|| "onbekend".to_owned());
            lines.push(line(
                "Factuursjabloon wordt",
                ours!("{} (was {})", theirs(&naam), theirs(&was)),
            ));
            factuur.insert("sjabloonId".into(), json!(id));
            changed = true;
        }
    }
    let mut item_changes = json!({"insert": [], "update": [], "delete": []});
    let edit = RegelEdit {
        bedragen: args.bedragen,
        regels: args.regels.as_deref(),
        toevoegen: args.regels_toevoegen.as_deref(),
        wijzigen: args.regels_wijzigen.as_deref(),
        verwijderen: args.regels_verwijderen.as_deref(),
    };
    let kept = InEx::from_code(factuur["inEx"].as_str().unwrap_or("EX"));
    if let Some((changes, in_ex, item_lines)) =
        regel_changes(&edit, items, kept, Zero::Refused, books)?
    {
        factuur.insert("inEx".into(), json!(in_ex.code()));
        lines.extend(item_lines);
        item_changes = changes;
        changed = true;
    }
    if !changed {
        return Err("Er is niets gewijzigd: geef aan wat er anders moet".into());
    }
    body.insert("factuur".into(), Value::Object(factuur));
    body.insert("factuurItems".into(), item_changes);
    Ok(Built {
        body: Value::Object(body),
        title: ours!("Factuur {} wijzigen", theirs(&old_nummer)),
        lines,
    })
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct FactuurCreditArgs {
    /// Id van de factuur die gecrediteerd wordt (uit facturen).
    pub id: u64,
    /// Datum van de creditfactuur, JJJJ-MM-DD (standaard vandaag).
    pub datum: Option<String>,
    /// Nummer van de creditfactuur (standaard het volgende nummer dat e-Boekhouden voorstelt).
    pub nummer: Option<String>,
    /// Naam van het account in EB MCP, zoals status hem noemt. Verplicht zodra er meer dan één account in EB MCP staat.
    pub account: Option<String>,
}

/// A credit invoice as e-Boekhouden's own "Factuur crediteren" makes it: a new invoice with every line of the
/// original, its aantal negated and "- Creditering -" behind its omschrijving.
pub fn factuur_credit(
    args: &FactuurCreditArgs,
    now: &Value,
    items: &Value,
    context: &FactuurContext,
    books: &Books,
) -> Result<Built, String> {
    let kept = factuur_kept(now, "deze factuur")?;
    let old_nummer = now
        .get("nummer")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let rows = items
        .as_array()
        .filter(|rows| !rows.is_empty())
        .ok_or("Deze factuur heeft geen regels om te crediteren")?;
    let datum = args
        .datum
        .as_deref()
        .map(parse_date)
        .transpose()?
        .unwrap_or(context.vandaag);
    let nummer = text(&args.nummer).unwrap_or_else(|| context.volgend_nummer.clone());
    let mut credit_items = Vec::new();
    let mut lines = vec![
        line("Crediteert", ours!("factuur {}", theirs(&old_nummer))),
        line(
            "Relatie",
            books.relatie_label(kept["relatieId"].as_u64().unwrap_or(0)),
        ),
        line("Nummer creditfactuur", theirs(&nummer)),
        line("Datum", dutch(datum)),
    ];
    for (i, row) in rows.iter().enumerate() {
        let bad = || "e-Boekhouden gaf een factuurregel in een onbekende vorm terug".to_owned();
        let aantal = -row.get("aantal").and_then(Value::as_f64).ok_or_else(bad)?;
        let omschrijving = format!(
            "{}- Creditering -",
            row.get("omschrijving")
                .and_then(Value::as_str)
                .unwrap_or_default()
        );
        let incl = row
            .get("prijsIncl")
            .and_then(Value::as_f64)
            .ok_or_else(bad)?;
        let mut item = Map::new();
        item.insert("id".into(), json!(-((i + 1) as i64)));
        item.insert("factuurId".into(), json!(0));
        item.insert("aantal".into(), json!(aantal));
        item.insert("omschrijving".into(), json!(omschrijving));
        item.insert("prijs".into(), Value::Null);
        item.insert("volgorde".into(), json!(i));
        for name in [
            "btw",
            "grootboekId",
            "prijsExcl",
            "prijsIncl",
            "kortingIsPerc",
            "code",
            "eenheidId",
            "artikelId",
            "kostenplaatsId",
            "korting",
        ] {
            if let Some(value) = row.get(name).filter(|v| !v.is_null()) {
                item.insert(name.into(), value.clone());
            }
        }
        lines.push(line(
            ours!("Regel {}", i + 1),
            ours!(
                "{} x voor {} per stuk incl. btw{}: {}",
                quantity(aantal),
                euro(incl),
                crate::listed::korting(row),
                theirs(&omschrijving)
            ),
        ));
        credit_items.push(Value::Object(item));
    }
    let in_ex = match kept["inEx"].as_str() {
        Some("IN") => InEx::Incl,
        _ => InEx::Excl,
    };
    let sums: Vec<LineSum> = credit_items
        .iter()
        .map(|item| LineSum::of(item, in_ex, None, books))
        .collect();
    lines.extend(LineSum::total(&sums, in_ex));
    let mut factuur = Map::new();
    factuur.insert("relatieId".into(), kept["relatieId"].clone());
    factuur.insert("nummer".into(), json!(nummer));
    factuur.insert("inEx".into(), kept["inEx"].clone());
    factuur.insert("datum".into(), date_object(datum));
    factuur.insert("termijn".into(), kept["termijn"].clone());
    factuur.insert("sjabloonId".into(), kept["sjabloonId"].clone());
    factuur.insert("emailSjabloonId".into(), Value::Null);
    factuur.insert("type".into(), json!("N"));
    factuur.insert("btwLaag".into(), json!(0));
    factuur.insert("btwHoog".into(), json!(0));
    factuur.insert("totaal".into(), json!(0));
    let mut body = Map::new();
    body.insert("factuur".into(), Value::Object(factuur));
    body.insert(
        "factuurItems".into(),
        json!({"insert": credit_items, "update": [], "delete": []}),
    );
    if context.verwerken {
        body.insert(
            "verwerk".into(),
            json!({"grootboekrekeningId": books.debiteuren()?.id}),
        );
        lines.push(line("Boeken", "meteen als mutatie Factuur verstuurd"));
    }
    Ok(Built {
        body: Value::Object(body),
        title: ours!("Factuur {} crediteren", theirs(&old_nummer)),
        lines,
    })
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct FactuurVerwerkenArgs {
    /// Id van de factuur die verwerkt wordt (uit facturen). De factuur mag nog niet verwerkt zijn.
    pub id: u64,
    /// Naam van het account in EB MCP, zoals status hem noemt. Verplicht zodra er meer dan één account in EB MCP staat.
    pub account: Option<String>,
}

/// The invoice with this id in a page of `factuur/normaal/gridtable` whose rows carry their column names.
pub fn factuur_row(page: &Value, id: u64) -> Option<&Value> {
    page.get("data")
        .and_then(Value::as_array)?
        .iter()
        .find(|row| row.get("id").and_then(Value::as_u64) == Some(id))
}

/// The number of an invoice row, and an error when the row says it is processed already (`verwerkt` holds the
/// moment) or does not say either way.
pub fn factuur_onverwerkt(row: &Value) -> Result<String, String> {
    let bad = || {
        "e-Boekhouden gaf de factuur in een onbekende vorm terug. Er is niets geboekt.".to_owned()
    };
    let nummer = row
        .get("nummer")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .ok_or_else(bad)?;
    match row.get("verwerkt").ok_or_else(bad)? {
        Value::Null => Ok(nummer.to_owned()),
        moment => {
            let op = moment
                .as_str()
                .and_then(|m| m.get(..10))
                .and_then(|d| parse_date(d).ok())
                .map(|d| format!(" op {}", dutch(d)))
                .unwrap_or_default();
            Err(format!(
                "Factuur {nummer} is al verwerkt{op}: de mutatie staat bij mutaties met factuur {nummer}. Er is niets geboekt.",
                nummer = theirs(nummer)
            ))
        }
    }
}

/// Processing an invoice that exists already, as "Verwerken" in e-Boekhouden's list of invoices does for the
/// invoices that are ticked: `factuur/bulkverwerk` with this one id. `row` is the invoice's row in
/// `factuur/normaal/gridtable`. `confirmedAction` stays false: with true e-Boekhouden also changes a mutatie
/// that exists already for the invoice, which is not what was shown to the user.
pub fn factuur_verwerk(
    id: u64,
    row: &Value,
    total: Option<Cents>,
    books: &Books,
) -> Result<Built, String> {
    let nummer = factuur_onverwerkt(row)?;
    let debiteuren = books.debiteuren()?;
    let mut lines = vec![line("Factuur", theirs(&nummer))];
    if let Some(relatie) = row
        .get("relatie")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|r| !r.is_empty())
    {
        lines.push(line("Relatie", theirs(relatie)));
    }
    if let Some(datum) = row
        .get("datum")
        .and_then(Value::as_str)
        .and_then(|d| d.get(..10))
        .and_then(|d| parse_date(d).ok())
    {
        lines.push(line("Factuurdatum", dutch(datum)));
    }
    // A 0 in the list says nothing by itself (`facts::total`).
    let excl = row.get("bedragExcl").and_then(Value::as_f64);
    if let Some(excl) = excl.filter(|excl| *excl != 0.0 || total == Some(Cents(0))) {
        lines.push(line("Totaal excl. btw", euro(excl)));
    }
    lines.push(line(
        "Totaal incl. btw",
        total.map_or_else(
            || bedrag_of_onbekend(None),
            |total| euro(total.0 as f64 / 100.0),
        ),
    ));
    lines.push(line(
        "Debiteurenrekening",
        ours!(
            "{}",
            theirs(format!("{} {}", debiteuren.code, debiteuren.naam))
        ),
    ));
    lines.push(line(
        "Boeken",
        "als mutatie Factuur verstuurd, met de omzet en btw van de factuurregels",
    ));
    Ok(Built {
        body: json!({"factuurIds": [id], "gbId": debiteuren.id, "confirmedAction": false}),
        title: ours!("Factuur {} verwerken", theirs(&nummer)),
        lines,
    })
}

/// What the list of invoices says of this one that a booking of it hangs on.
pub fn factuur_in_de_lijst(row: &Value) -> Value {
    let keys = [
        "nummer",
        "relatie",
        "datum",
        "bedragExcl",
        "bedragIncl",
        "verwerkt",
    ];
    keys.iter()
        .map(|key| ((*key).to_owned(), row[*key].clone()))
        .collect()
}

/// What is on for an invoice, besides booking it: how it goes to the customer, and that it is collected. `None`: nothing.
pub fn factuur_klaar(factuur: &Value) -> Option<Line> {
    let marks = [
        ("emailen", "e-mailen"),
        ("printen", "printen"),
        ("versturenViaPeppol", "versturen via Peppol"),
        ("incasso", "incasso"),
    ];
    let on: Vec<Words> = marks
        .into_iter()
        .filter(|(key, _)| aan(&factuur[*key]))
        .map(|(_, what)| what.words())
        .collect();
    (!on.is_empty()).then(|| line("Staat aan op de factuur", Words::join(on, ", ")))
}

/// What `factuur/bulkverwerk` answered for one invoice: `{verwerkt, errors, invoicesWithDivergentGbid}`. An error when it was not
/// processed, and `false` when the answer does not say it.
pub fn factuur_verwerkt(answer: &Value, nummer: &str) -> Result<bool, String> {
    let said = |name: &str| answer.get(name).filter(|said| !said.is_null());
    let done = said("verwerkt").is_some_and(|many| many.as_u64() != Some(0));
    // Its reason says that nothing was done, and that is not so then.
    let odd = || {
        let nummer = theirs(nummer);
        format!(
            "e-Boekhouden sprak zichzelf tegen over factuur {nummer}: het meldt haar als verwerkt, en ook dat het niet lukte"
        )
    };
    // A count that cannot be read is no nought.
    if said("invoicesWithDivergentGbid").is_some_and(|many| many.as_u64() != Some(0)) {
        if done {
            return Err(odd());
        }
        return Err(format!(
            "e-Boekhouden meldt dat er voor factuur {nummer} al een mutatie bestaat die door het verwerken zou wijzigen. EB MCP heeft dat niet bevestigd, dus er is niets verwerkt. Bekijk die mutatie eerst (mutaties met factuur {nummer}); verwerken kan dan in e-Boekhouden zelf, bij Facturen.",
            nummer = theirs(nummer)
        ));
    }
    let errors: Vec<&Value> = match said("errors") {
        Some(Value::Array(all)) => all.iter().collect(),
        one => one.filter(|said| *said != "").into_iter().collect(),
    };
    let errors: Vec<Words> = errors
        .into_iter()
        .map(|e| theirs(e.as_str().map_or_else(|| e.to_string(), str::to_owned)))
        .collect();
    if !errors.is_empty() && done {
        return Err(odd());
    }
    if !errors.is_empty() {
        return Err(format!(
            "e-Boekhouden heeft factuur {nummer} niet verwerkt: {}",
            Words::join(errors, "; "),
            nummer = theirs(nummer)
        ));
    }
    Ok(answer.get("verwerkt").and_then(Value::as_u64) == Some(1))
}

/// The number of the mutatie Factuur verstuurd (soort 2) of this invoice in a page of `mutatie/gridtable`.
pub fn factuur_mutatie_nr(page: &Value, id: u64) -> Option<u64> {
    page.get("data")
        .and_then(Value::as_array)?
        .iter()
        .find(|row| {
            row.get("factId").and_then(Value::as_u64) == Some(id)
                && row.get("soortValue").and_then(Value::as_u64) == Some(2)
        })?
        .get("mutatieNr")
        .and_then(Value::as_u64)
}

// ---------------------------------------------------------------- offertes

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct OfferteToevoegenArgs {
    /// Id van de relatie (de klant).
    pub relatie_id: u64,
    /// Offertedatum, JJJJ-MM-DD (standaard vandaag).
    pub datum: Option<String>,
    /// Vervaldatum, JJJJ-MM-DD (standaard een maand na de offertedatum).
    pub vervaldatum: Option<String>,
    /// Offertenummer (standaard het volgende nummer dat e-Boekhouden voorstelt).
    pub nummer: Option<String>,
    /// Kenmerk van de klant.
    pub kenmerk: Option<String>,
    /// Notitie voor de klant, op de offerte.
    pub notitie: Option<String>,
    /// Interne notitie.
    pub interne_notitie: Option<String>,
    /// Zijn de prijzen incl of excl btw (standaard excl).
    pub bedragen: Option<InEx>,
    /// De producten of diensten op de offerte.
    pub regels: Vec<FactuurRegelArg>,
    /// Id van het offertesjabloon (standaard het eerste actieve).
    pub sjabloon_id: Option<u64>,
    /// Id van de offertestatus (standaard de eerste, "Ingevoerd").
    pub status_id: Option<u64>,
    /// Naam van het account in EB MCP, zoals status hem noemt. Verplicht zodra er meer dan één account in EB MCP staat.
    pub account: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct OfferteWijzigenArgs {
    /// Id van de offerte (uit offertes).
    pub id: u64,
    /// Nieuwe offertedatum, JJJJ-MM-DD.
    pub datum: Option<String>,
    /// Nieuwe vervaldatum, JJJJ-MM-DD.
    pub vervaldatum: Option<String>,
    /// Nieuw offertenummer.
    pub nummer: Option<String>,
    /// Nieuw kenmerk.
    pub kenmerk: Option<String>,
    /// Nieuwe notitie voor de klant.
    pub notitie: Option<String>,
    /// Nieuwe interne notitie.
    pub interne_notitie: Option<String>,
    /// Nieuwe status (id uit de lijst met offertestatussen).
    pub status_id: Option<u64>,
    /// Prijzen incl of excl btw. Alleen samen met `regels`.
    pub bedragen: Option<InEx>,
    /// Vervangt alle regels van de offerte. Laat weg om ze te houden.
    pub regels: Option<Vec<FactuurRegelArg>>,
    /// Naam van het account in EB MCP, zoals status hem noemt. Verplicht zodra er meer dan één account in EB MCP staat.
    pub account: Option<String>,
}

/// What a new quote takes from the administration.
#[derive(Clone, Debug)]
pub struct OfferteContext {
    /// `offerte/nummer/next`.
    pub volgend_nummer: String,
    /// The first active `offertesjabloon`.
    pub sjabloon_id: u64,
    /// The first `offertestatus`.
    pub status_id: u64,
    /// The signed-in user's id (`user.id`), who the quote is "in behandeling bij".
    pub gebruiker_id: u64,
    pub vandaag: Date,
}

/// The same day a month later, as e-Boekhouden's form proposes for the vervaldatum (kept within every month).
fn month_later((y, m, d): Date) -> Date {
    let (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    // The last day of the target month that still parses is the longest it has.
    let day = (28..=d.max(28))
        .rev()
        .find(|day| parse_date(&dashed((y, m, *day))).is_ok())
        .unwrap_or(28);
    (y, m, day.min(d.max(1)))
}

/// The lines of a quote, each as `POST offerteregel` takes it (without the quote's id, which the caller adds).
pub fn offerte_regels(
    regels: &[FactuurRegelArg],
    in_ex: InEx,
    books: &Books,
) -> Result<(Vec<Value>, Vec<Line>), String> {
    let (items, lines) = factuur_items(regels, in_ex, Zero::Refused, books)?;
    let regels = items
        .into_iter()
        .map(|item| {
            let mut regel = Map::new();
            regel.insert("id".into(), json!(0));
            regel.insert("volgorde".into(), Value::Null);
            for (from, to) in [
                ("aantal", "aantal"),
                ("omschrijving", "omschrijving"),
                ("prijsExcl", "prijsExcl"),
                ("prijsIncl", "prijsIncl"),
                ("btw", "btwCode"),
                ("grootboekId", "grootboekId"),
                ("kortingIsPerc", "kortingIsPerc"),
                ("code", "code"),
            ] {
                if let Some(value) = item.get(from) {
                    regel.insert(to.into(), value.clone());
                }
            }
            Value::Object(regel)
        })
        .collect();
    Ok((regels, lines))
}

/// A new quote: the body for `POST offerte`, its lines for `POST offerteregel`, and the summary.
pub fn offerte_nieuw(
    args: &OfferteToevoegenArgs,
    context: &OfferteContext,
    books: &Books,
) -> Result<(Built, Vec<Value>), String> {
    let in_ex = args.bedragen.unwrap_or(InEx::Excl);
    let datum = args
        .datum
        .as_deref()
        .map(parse_date)
        .transpose()?
        .unwrap_or(context.vandaag);
    let vervalt = args
        .vervaldatum
        .as_deref()
        .map(parse_date)
        .transpose()?
        .unwrap_or_else(|| month_later(datum));
    if vervalt < datum {
        return Err("De vervaldatum ligt voor de offertedatum".into());
    }
    let nummer = text(&args.nummer).unwrap_or_else(|| context.volgend_nummer.clone());
    if nummer.is_empty() {
        return Err("Geef een offertenummer".into());
    }
    let (regels, regel_lines) = offerte_regels(&args.regels, in_ex, books)?;
    let mut offerte = Map::new();
    offerte.insert(
        "statusId".into(),
        json!(args.status_id.unwrap_or(context.status_id)),
    );
    offerte.insert("nummer".into(), json!(nummer));
    offerte.insert("behandelGebruikerId".into(), json!(context.gebruiker_id));
    offerte.insert("relatieId".into(), json!(args.relatie_id));
    offerte.insert(
        "kenmerk".into(),
        json!(text(&args.kenmerk).unwrap_or_default()),
    );
    offerte.insert("datum".into(), date_object(datum));
    offerte.insert("vervaldatum".into(), date_object(vervalt));
    offerte.insert(
        "sjabloonId".into(),
        json!(args.sjabloon_id.unwrap_or(context.sjabloon_id)),
    );
    offerte.insert("factuurEmailsjabloonId".into(), json!(""));
    offerte.insert(
        "notitiePubliek".into(),
        json!(text(&args.notitie).unwrap_or_default()),
    );
    if let Some(intern) = text(&args.interne_notitie) {
        offerte.insert("notitieIntern".into(), json!(intern));
    }
    offerte.insert("inEx".into(), json!(in_ex.code()));
    let mut lines = vec![
        line("Relatie", books.relatie_label(args.relatie_id)),
        line("Offertenummer", theirs(&nummer)),
        line("Datum", dutch(datum)),
        line("Vervaldatum", dutch(vervalt)),
    ];
    if let Some(kenmerk) = text(&args.kenmerk) {
        lines.push(line("Kenmerk", theirs(&kenmerk)));
    }
    if let Some(notitie) = text(&args.notitie) {
        lines.push(line("Notitie voor de klant", theirs(&notitie)));
    }
    if let Some(intern) = text(&args.interne_notitie) {
        lines.push(line("Interne notitie", theirs(intern)));
    }
    if let Some(id) = args.status_id {
        lines.push(line("Status", ours!("id {}", id)));
    }
    if let Some(id) = args.sjabloon_id {
        lines.push(line("Offertesjabloon", ours!("id {}", id)));
    }
    lines.extend(regel_lines);
    Ok((
        Built {
            body: Value::Object(offerte),
            title: ours!("Offerte {} toevoegen", theirs(&nummer)),
            lines,
        },
        regels,
    ))
}

/// An edited quote: the body for `PUT offerte` (the quote as it is, with the named changes) and, when the lines
/// are replaced, the new ones.
pub fn offerte_gewijzigd(
    args: &OfferteWijzigenArgs,
    now: &Value,
    books: &Books,
) -> Result<(Built, Option<Vec<Value>>), String> {
    let mut offerte = now
        .as_object()
        .cloned()
        .ok_or("e-Boekhouden gaf deze offerte in een onbekende vorm terug")?;
    let nummer = offerte
        .get("nummer")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let mut lines = vec![line("Offerte", theirs(&nummer))];
    let date_at = |offerte: &Map<String, Value>, key: &str| offerte.get(key).and_then(date_of);
    if let Some(datum) = &args.datum {
        let datum = parse_date(datum)?;
        offerte.insert("datum".into(), date_object(datum));
        lines.push(line("Datum wordt", dutch(datum)));
    }
    if let Some(datum) = &args.vervaldatum {
        let datum = parse_date(datum)?;
        offerte.insert("vervaldatum".into(), date_object(datum));
        lines.push(line("Vervaldatum wordt", dutch(datum)));
    }
    if let (Some(datum), Some(vervalt)) =
        (date_at(&offerte, "datum"), date_at(&offerte, "vervaldatum"))
        && vervalt < datum
    {
        return Err("De vervaldatum ligt voor de offertedatum".into());
    }
    for (value, key, label) in [
        (&args.nummer, "nummer", "Offertenummer"),
        (&args.kenmerk, "kenmerk", "Kenmerk"),
        (&args.notitie, "notitiePubliek", "Notitie voor de klant"),
        (&args.interne_notitie, "notitieIntern", "Interne notitie"),
    ] {
        if let Some(value) = value {
            let value = value.trim();
            if key == "nummer" && value.is_empty() {
                return Err("Het offertenummer mag niet leeg zijn".into());
            }
            offerte.insert(key.into(), json!(value));
            lines.push(line(ours!("{} wordt", label), theirs(value)));
        }
    }
    if let Some(status) = args.status_id {
        offerte.insert("statusId".into(), json!(status));
        lines.push(line("Status wordt", ours!("id {}", status)));
    }
    let regels = match &args.regels {
        Some(regels) => {
            let in_ex = args.bedragen.unwrap_or_else(|| {
                InEx::from_code(offerte.get("inEx").and_then(Value::as_str).unwrap_or("EX"))
            });
            offerte.insert("inEx".into(), json!(in_ex.code()));
            let (regels, regel_lines) = offerte_regels(regels, in_ex, books)?;
            lines.push(line("Regels", "alle regels worden vervangen door:"));
            lines.extend(regel_lines);
            Some(regels)
        }
        None if args.bedragen.is_some() => {
            return Err("Incl of excl btw wijzigen kan alleen samen met nieuwe regels".into());
        }
        None => None,
    };
    if lines.len() == 1 {
        return Err("Er is niets gewijzigd: geef aan wat er anders moet".into());
    }
    Ok((
        Built {
            body: Value::Object(offerte),
            title: ours!("Offerte {} wijzigen", theirs(&nummer)),
            lines,
        },
        regels,
    ))
}

// ---------------------------------------------------------------- sjablonen

/// What changes between a template's layout as it is and as a tool wants it: one line per element that is new,
/// gone or different, in words. The layout is e-Boekhouden's editor document (`sjabloon.elements`).
pub fn opmaak_changes(now: &Value, new: &Value) -> Result<Vec<Line>, String> {
    let elements = |doc: &Value| -> Result<Vec<Value>, String> {
        doc.get("elements")
            .and_then(Value::as_array)
            .cloned()
            .ok_or_else(|| "De opmaak heeft geen elements: geef het hele document zoals sjabloon het teruggaf, met je wijzigingen".to_owned())
    };
    let (old, new_elements) = (elements(now)?, elements(new)?);
    if new_elements.is_empty() {
        return Err(
            "De opmaak heeft geen enkel element; een leeg sjabloon slaat EB MCP niet op".into(),
        );
    }
    let id = |e: &Value| e.get("id").and_then(Value::as_i64);
    // Only what changes is read, and together that is one text: the limit holds for all of it.
    let changed = |side: &[Value], other: &[Value]| -> usize {
        side.iter()
            .filter(|e| {
                let there = other.iter().find(|o| id(o) == id(e));
                there.and_then(|o| o.get("content")) != e.get("content")
            })
            .filter_map(|e| e.get("content")?.as_str())
            .map(str::len)
            .sum()
    };
    crate::mail_text::fits(changed(&new_elements, &old))?;
    crate::mail_text::fits(changed(&old, &new_elements))?;
    let name = |e: &Value| -> Result<String, String> {
        let tag = e.get("tag").and_then(Value::as_str).unwrap_or("element");
        let (words, links) = element_words(e)?;
        let mut name = format!("{tag} {}", id(e).unwrap_or(0));
        if !words.is_empty() {
            name.push_str(&format!(" \"{words}\""));
        }
        if !links.is_empty() {
            name.push_str(&format!(" [links: {}]", links.join("; ")));
        }
        Ok(name)
    };
    let mut seen = std::collections::HashSet::new();
    let mut lines = Vec::new();
    for element in &new_elements {
        let Some(element_id) = id(element) else {
            return Err("Elk element heeft een id nodig".into());
        };
        if !seen.insert(element_id) {
            return Err(format!("Element-id {element_id} komt twee keer voor"));
        }
        for key in ["x", "y", "width", "height"] {
            if !element.get(key).is_some_and(Value::is_number) {
                return Err(format!("Element {element_id} mist {key}"));
            }
        }
        match old.iter().find(|e| id(e) == Some(element_id)) {
            None => lines.push(line("Nieuw", theirs(name(element)?))),
            Some(before) if before != element => {
                let label = format!(
                    "{} {element_id}",
                    element
                        .get("tag")
                        .and_then(Value::as_str)
                        .unwrap_or("element")
                );
                if before.get("content") != element.get("content") {
                    // Both texts in full: the user must be able to see a changed IBAN or amount, not just "tekst".
                    let (was, links_were) = element_words(before)?;
                    let (now, links) = element_words(element)?;
                    lines.push(line(
                        ours!("Tekst van {} was", theirs(&label)),
                        theirs(&was),
                    ));
                    lines.push(line(
                        ours!("Tekst van {} wordt", theirs(&label)),
                        theirs(&now),
                    ));
                    if links_were != links {
                        lines.push(line(
                            ours!("Links en afbeeldingen van {} worden", theirs(&label)),
                            theirs(links.join("\n")),
                        ));
                    }
                    if was == now {
                        lines.push(line(ours!("Opmaak van {}", theirs(&label)), "de tekst blijft gelijk, de opmaak ervan (lettertype, kleur, links) verandert"));
                    }
                }
                let moved: Vec<String> = ["x", "y", "width", "height", "page", "section"]
                    .iter()
                    .filter(|k| before.get(**k) != element.get(**k))
                    .map(|k| {
                        format!(
                            "{k} {} wordt {}",
                            before.get(*k).unwrap_or(&Value::Null),
                            element.get(*k).unwrap_or(&Value::Null)
                        )
                    })
                    .collect();
                if !moved.is_empty() {
                    lines.push(line(
                        ours!("Plaats van {}", theirs(&label)),
                        theirs(moved.join(", ")),
                    ));
                }
                let other: Vec<&str> = match (before.as_object(), element.as_object()) {
                    (Some(b), Some(e)) => {
                        let mut keys: Vec<&str> =
                            b.keys().chain(e.keys()).map(String::as_str).collect();
                        keys.sort_unstable();
                        keys.dedup();
                        keys.into_iter()
                            .filter(|k| {
                                !["content", "x", "y", "width", "height", "page", "section"]
                                    .contains(k)
                            })
                            .filter(|k| b.get(*k) != e.get(*k))
                            .collect()
                    }
                    _ => vec!["alles"],
                };
                if !other.is_empty() {
                    lines.push(line(
                        ours!("Instellingen van {}", theirs(&label)),
                        ours!("gewijzigd: {}", theirs(other.join(", "))),
                    ));
                }
            }
            Some(_) => {}
        }
    }
    for element in &old {
        if !id(element).is_some_and(|i| seen.contains(&i)) {
            lines.push(line("Verwijderd", theirs(name(element)?)));
        }
    }
    for key in ["documentDefinition", "sjabloon"] {
        if new.get(key).is_some() && now.get(key) != new.get(key) {
            lines.push(line(
                "Gewijzigd",
                if key == "sjabloon" {
                    "algemene instellingen (lettertype, kop- en voettekst, pagina's)"
                } else {
                    "paginaformaat of marges"
                },
            ));
        }
    }
    Ok(lines)
}

/// All there is to read in the HTML of an element: its words on one line, and its links apart from it.
fn element_words(element: &Value) -> Result<(String, Vec<String>), String> {
    let html = element
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut message = crate::mail_text::read(html)?;
    let links = std::mem::take(&mut message.links);
    let words = message
        .whole()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    Ok((words, links))
}

/// How often a subscription is invoiced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Per {
    Week,
    TweeWeken,
    VierWeken,
    Maand,
    TweeMaanden,
    Kwartaal,
    Halfjaar,
    Jaar,
    TweeJaar,
}

impl Per {
    fn code(self) -> &'static str {
        match self {
            Self::Week => "W",
            Self::TweeWeken => "2W",
            Self::VierWeken => "4W",
            Self::Maand => "M",
            Self::TweeMaanden => "2M",
            Self::Kwartaal => "K",
            Self::Halfjaar => "H",
            Self::Jaar => "J",
            Self::TweeJaar => "2J",
        }
    }

    fn naam(self) -> &'static str {
        match self {
            Self::Week => "per week",
            Self::TweeWeken => "per 2 weken",
            Self::VierWeken => "per 4 weken",
            Self::Maand => "per maand",
            Self::TweeMaanden => "per 2 maanden",
            Self::Kwartaal => "per kwartaal",
            Self::Halfjaar => "per halfjaar",
            Self::Jaar => "per jaar",
            Self::TweeJaar => "per 2 jaar",
        }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct AbonnementToevoegenArgs {
    /// Id van de relatie (de klant).
    pub relatie_id: u64,
    /// Naam van het abonnement.
    pub naam: String,
    /// Hoe vaak er gefactureerd wordt: week, twee_weken, vier_weken, maand, twee_maanden, kwartaal, halfjaar, jaar of twee_jaar.
    pub per: Per,
    /// Betalingstermijn in dagen.
    pub termijn: u32,
    /// Startdatum, JJJJ-MM-DD (standaard vandaag).
    pub start: Option<String>,
    /// Prolongatiedatum: de datum van de eerstvolgende factuur, JJJJ-MM-DD (standaard de startdatum).
    pub prolongatie: Option<String>,
    /// Zijn de prijzen incl of excl btw (standaard excl).
    pub bedragen: Option<InEx>,
    /// De producten of diensten van het abonnement.
    pub regels: Vec<FactuurRegelArg>,
    /// Kenmerk van de klant.
    pub kenmerk: Option<String>,
    /// Tijdelijk niet factureren.
    pub niet_factureren: Option<bool>,
    /// E-mailsjabloon voor facturen (id uit emailsjablonen), waarmee e-Boekhouden de facturen van dit abonnement mailt.
    pub email_sjabloon_id: Option<u64>,
    /// Automatisch factureren, verwerken en versturen: e-Boekhouden maakt op de prolongatiedatum zelf de factuur, verwerkt hem en mailt hem met het e-mailsjabloon. Aan kan alleen met een e-mailsjabloon. Aanzetten vraagt altijd akkoord, omdat e-Boekhouden daarna zelf facturen mailt.
    pub automatisch: Option<bool>,
    /// Opmerking bij het abonnement (alleen intern, komt niet op de factuur).
    pub opmerking: Option<String>,
    /// Naam van het account in EB MCP, zoals status hem noemt. Verplicht zodra er meer dan één account in EB MCP staat.
    pub account: Option<String>,
}

/// An e-mail template as a proposal shows it: its name, with its id.
fn sjabloon_label(id: u64, naam: Option<&str>) -> String {
    match naam.map(str::trim).filter(|n| !n.is_empty()) {
        Some(naam) => format!("{naam} ({id})"),
        None => id.to_string(),
    }
}

/// Automatic invoicing mails each invoice, so e-Boekhouden's form only offers it with an e-mail template.
const AUTOMATISCH_ZONDER_SJABLOON: &str = "Automatisch factureren mailt de factuur, dus het abonnement heeft een e-mailsjabloon nodig: geef email_sjabloon_id mee";

/// `email_naam` is the name of `args.email_sjabloon_id`, which the caller checked against the invoice e-mail templates.
pub fn abonnement_nieuw(
    args: &AbonnementToevoegenArgs,
    sjabloon_id: u64,
    email_naam: Option<&str>,
    vandaag: Date,
    books: &Books,
) -> Result<Built, String> {
    let naam = args.naam.trim();
    if naam.is_empty() {
        return Err("Geef het abonnement een naam".into());
    }
    if naam.chars().count() > 50 {
        return Err("De naam van het abonnement is te lang (hoogstens 50 tekens)".into());
    }
    let in_ex = args.bedragen.unwrap_or(InEx::Excl);
    let start = args
        .start
        .as_deref()
        .map(parse_date)
        .transpose()?
        .unwrap_or(vandaag);
    let prolongatie = args
        .prolongatie
        .as_deref()
        .map(parse_date)
        .transpose()?
        .unwrap_or(start);
    if prolongatie < start {
        return Err("De prolongatiedatum ligt voor de startdatum".into());
    }
    let (items, item_lines) = factuur_items(&args.regels, in_ex, Zero::Allowed, books)?;
    let mut factuur = Map::new();
    factuur.insert("relatieId".into(), json!(args.relatie_id));
    factuur.insert("nummer".into(), json!(naam));
    factuur.insert("sjabloonId".into(), json!(sjabloon_id));
    factuur.insert("versturenViaPeppol".into(), json!(false));
    factuur.insert("inEx".into(), json!(in_ex.code()));
    factuur.insert("type".into(), json!("E"));
    factuur.insert("termijn".into(), json!(args.termijn));
    factuur.insert("btwLaag".into(), json!(0));
    factuur.insert("btwHoog".into(), json!(0));
    factuur.insert("totaal".into(), json!(0));
    // The texts e-Boekhouden's form puts on a subscription's invoices; it fills in the number and the period.
    factuur.insert("factOm1".into(), json!("Factuur: [FACTUUR]"));
    factuur.insert("factOm2".into(), json!("Periode: [START] t/m [EIND]"));
    factuur.insert("autoVerwerkMethod".into(), Value::Null);
    if let Some(kenmerk) = text(&args.kenmerk) {
        factuur.insert("kenmerk".into(), json!(kenmerk));
    }
    if args.niet_factureren == Some(true) {
        factuur.insert("geenFactuur".into(), json!(true));
    }
    let email = args.email_sjabloon_id.filter(|id| *id > 0);
    let automatisch = args.automatisch == Some(true);
    if automatisch && email.is_none() {
        return Err(AUTOMATISCH_ZONDER_SJABLOON.into());
    }
    if let Some(id) = email {
        factuur.insert("emailSjabloonId".into(), json!(id));
    }
    if automatisch {
        // As the form sends it when "Automatisch factureren, verwerken en versturen" is ticked.
        factuur.insert("autoVerwerk".into(), json!(true));
        factuur.insert("autoVerwerkMethod".into(), json!(0));
    }
    let mut extra = Map::new();
    if let Some(opmerking) = text(&args.opmerking) {
        extra.insert("opmerking".into(), json!(opmerking));
    }
    extra.insert("startDatum".into(), date_object(start));
    extra.insert("expiratieDatum".into(), date_object(prolongatie));
    extra.insert("per".into(), json!(args.per.code()));
    let body = json!({
        "factuur": factuur,
        "factuurItems": {"insert": items, "update": [], "delete": []},
        "factuurExtra": extra,
    });
    let mut lines = vec![
        line("Relatie", books.relatie_label(args.relatie_id)),
        line("Naam", theirs(naam)),
        line("Factureren", args.per.naam()),
        line("Startdatum", dutch(start)),
        line("Prolongatiedatum", dutch(prolongatie)),
        line("Betalingstermijn", ours!("{} dagen", args.termijn)),
    ];
    if let Some(kenmerk) = text(&args.kenmerk) {
        lines.push(line("Kenmerk", theirs(kenmerk)));
    }
    lines.extend(item_lines);
    if args.niet_factureren == Some(true) {
        lines.push(line("Factureren", "tijdelijk niet"));
    }
    if let Some(id) = email {
        lines.push(line(
            "E-mailsjabloon",
            theirs(sjabloon_label(id, email_naam)),
        ));
    }
    if automatisch {
        lines.push(line(
            "Automatisch factureren, verwerken en versturen",
            "aan",
        ));
    }
    if let Some(opmerking) = text(&args.opmerking) {
        lines.push(line("Opmerking", theirs(&opmerking)));
    }
    Ok(Built {
        body,
        title: ours!("Abonnement {} toevoegen", theirs(naam)),
        lines,
    })
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct AbonnementWijzigenArgs {
    /// Id van het abonnement (uit abonnementen).
    pub id: u64,
    /// Nieuwe naam.
    pub naam: Option<String>,
    /// Nieuwe frequentie.
    pub per: Option<Per>,
    /// Nieuwe betalingstermijn in dagen.
    pub termijn: Option<u32>,
    /// Nieuwe startdatum, JJJJ-MM-DD.
    pub start: Option<String>,
    /// Nieuwe prolongatiedatum, JJJJ-MM-DD.
    pub prolongatie: Option<String>,
    /// Nieuw kenmerk.
    pub kenmerk: Option<String>,
    /// Tijdelijk niet factureren aan of uit.
    pub niet_factureren: Option<bool>,
    /// E-mailsjabloon voor facturen (id uit emailsjablonen), waarmee e-Boekhouden de facturen van dit abonnement mailt. 0 haalt het weg.
    pub email_sjabloon_id: Option<u64>,
    /// Automatisch factureren, verwerken en versturen: e-Boekhouden maakt op de prolongatiedatum zelf de factuur, verwerkt hem en mailt hem met het e-mailsjabloon. Aan kan alleen met een e-mailsjabloon. Aanzetten vraagt altijd akkoord, en zolang het aan staat elke wijziging van het abonnement, omdat e-Boekhouden daarna zelf facturen mailt.
    pub automatisch: Option<bool>,
    /// Opmerking bij het abonnement (alleen intern, komt niet op de factuur). Een lege tekst haalt hem weg; weglaten laat hem staan.
    pub opmerking: Option<String>,
    /// Prijzen incl of excl btw. Alleen samen met `regels`.
    pub bedragen: Option<InEx>,
    /// Vervangt alle regels van het abonnement. Laat weg om ze te houden. Voor één of enkele regels zijn regels_toevoegen, regels_wijzigen en regels_verwijderen veiliger: die laten de andere regels onaangeraakt.
    pub regels: Option<Vec<FactuurRegelArg>>,
    /// Regels die erbij komen, achter de bestaande. De andere regels blijven zoals ze zijn. Niet samen met `regels`.
    pub regels_toevoegen: Option<Vec<FactuurRegelArg>>,
    /// Bestaande regels die veranderen, op hun id; alleen wat je per regel noemt verandert. Niet samen met `regels`.
    pub regels_wijzigen: Option<Vec<FactuurRegelWijzigArg>>,
    /// Ids van regels die vervallen. Niet samen met `regels`.
    pub regels_verwijderen: Option<Vec<u64>>,
    /// Naam van het account in EB MCP, zoals status hem noemt. Verplicht zodra er meer dan één account in EB MCP staat.
    pub account: Option<String>,
}

/// Whether a switch is on in what e-Boekhouden gives: `true` or a number that is not 0. One in another form counts as on, and is asked about.
pub fn aan(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(on) => *on,
        Value::Number(on) => on.as_f64() != Some(0.0),
        Value::String(on) => !matches!(on.trim(), "" | "0" | "false"),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// Whether e-Boekhouden makes, books and mails the invoices of this subscription by itself.
pub fn abonnement_is_automatisch(now: &Value) -> bool {
    aan(&now["autoVerwerk"])
}

/// The e-mail template of a subscription that sends its own invoices once this call is through; `None` when it does not. `now` is `None` for
/// a new one.
pub fn abonnement_mailt_met(
    automatisch: Option<bool>,
    sjabloon: Option<u64>,
    now: Option<&Value>,
) -> Option<u64> {
    let was = now.is_some_and(abonnement_is_automatisch);
    let has = || now?["emailSjabloonId"].as_u64();
    automatisch
        .unwrap_or(was)
        .then(|| sjabloon.or_else(has))
        .flatten()
        .filter(|id| *id > 0)
}

/// What a change of such a subscription says: nobody is asked any more when its invoices go out, so a yes for the change is the last one there
/// is. `stil`: it is on "Tijdelijk niet factureren" once the change is through.
pub fn abonnement_mailt_zelf(relatie: &Gezien, sjabloon: &Gezien, stil: bool) -> Vec<Line> {
    let mut lines = vec![
        line(
            "Let op",
            if stil {
                "dit abonnement staat op tijdelijk niet factureren. Gaat dat uit, dan factureert, verwerkt en verstuurt het zichzelf: e-Boekhouden maakt en mailt de facturen zonder dat iemand ze eerst ziet"
            } else {
                "dit abonnement factureert, verwerkt en verstuurt zichzelf: e-Boekhouden maakt en mailt de volgende facturen zonder dat iemand ze eerst ziet"
            },
        ),
        line("Mailadres van de relatie", mailadressen_van(relatie)),
    ];
    let sjabloon = match sjabloon {
        Gezien::Daar(sjabloon) => sjabloon,
        Gezien::Afgeschermd | Gezien::Weg => {
            lines.push(line(
                "Mail volgens het e-mailsjabloon",
                if matches!(sjabloon, Gezien::Weg) {
                    "onbekend: het sjabloon is er niet meer"
                } else {
                    "onbekend: deze gebruiker mag het sjabloon niet zien, dus ook niet wie er een kopie krijgt"
                },
            ));
            return lines;
        }
    };
    let said = |key: &str| sjabloon[key].as_str().unwrap_or_default().trim();
    // A field that is not there says nothing.
    let of = |key: &str, empty: &'static str| match sjabloon.get(key) {
        Some(Value::String(_) | Value::Null) => theirs_or(said(key), empty),
        _ => "onbekend".words(),
    };
    // That a mail that goes by itself takes these is as the template is meant. It is not seen, so they are said to be the template's.
    lines.extend([
        line(
            "Van volgens het e-mailsjabloon",
            ours!(
                "{} <{}>",
                of("vanNaam", "geen naam"),
                of("vanEmail", "geen adres")
            ),
        ),
        line("Cc volgens het e-mailsjabloon", of("cc", "geen")),
        line("Bcc volgens het e-mailsjabloon", of("bcc", "geen")),
        line(
            "Onderwerp volgens het e-mailsjabloon",
            of("subject", "geen"),
        ),
    ]);
    lines
}

/// Who gets a copy by this template, for a subscription among many: ", kopie naar «x»".
fn kopie_volgens(sjabloon: Option<&Value>) -> Words {
    // A list that leaves the fields out says nothing of a copy, and one that leaves out one of them says nothing of that one.
    let left_out = |sjabloon: &Value| -> Vec<&'static str> {
        let missing = |(key, _): &(&str, &str)| sjabloon.get(*key).is_none();
        [("cc", "cc"), ("bcc", "bcc")]
            .into_iter()
            .filter(missing)
            .map(|(_, name)| name)
            .collect()
    };
    let Some(sjabloon) = sjabloon.filter(|one| left_out(one).len() < 2) else {
        return "; wie er een kopie krijgt is niet te zien".words();
    };
    let unknown = match left_out(sjabloon)[..] {
        [one] => ours!("; wie er als {} een kopie krijgt is niet te zien", one),
        _ => Words::default(),
    };
    let copies: Vec<Words> = ["cc", "bcc"]
        .iter()
        .filter_map(|key| sjabloon[*key].as_str())
        .map(str::trim)
        .filter(|address| !address.is_empty())
        .map(theirs)
        .collect();
    if copies.is_empty() {
        return unknown;
    }
    ours!(
        ", met een kopie naar {} volgens het e-mailsjabloon{}",
        Words::join(copies, " en "),
        unknown
    )
}

/// Whether a call turns "Automatisch factureren, verwerken en versturen" on, for a new subscription (`now` is
/// `None`) or one that did not have it. From then on e-Boekhouden mails invoices by itself, so this always asks
/// for approval (`Kind::Heavy`), also on an account that books without it. Turning it off, or leaving it on,
/// stays an ordinary change, that asks as well (`Run::always_asks`).
pub fn abonnement_gaat_zelf_mailen(automatisch: Option<bool>, now: Option<&Value>) -> bool {
    automatisch == Some(true) && !now.is_some_and(abonnement_is_automatisch)
}

/// `email_naam` is the name of `args.email_sjabloon_id` when that is set above 0, checked by the caller against the
/// invoice e-mail templates.
pub fn abonnement_gewijzigd(
    args: &AbonnementWijzigenArgs,
    now: &Value,
    extra: &Value,
    items: &Value,
    email_naam: Option<&str>,
    books: &Books,
) -> Result<Built, String> {
    let mut factuur = factuur_kept(now, "dit abonnement")?;
    factuur.insert("type".into(), json!("E"));
    // What only a subscription has. e-Boekhouden's form sends these back with every edit, and refuses one
    // without its e-mail template ("E-mailsjabloon is niet ingevuld").
    for name in [
        "emailSjabloonId",
        "autoVerwerkMethod",
        "rekening",
        "tenNameVan",
        "plaats",
        "machtigingSoort",
        "machtigingId",
        "machtigingDatum",
        "machtigingFirst",
    ] {
        if let Some(value) = now.get(name) {
            factuur.insert(name.into(), value.clone());
        }
    }
    let old_naam = now
        .get("nummer")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let bad = || "e-Boekhouden gaf dit abonnement in een onbekende vorm terug".to_owned();
    let mut start = extra.get("startDatum").and_then(date_of).ok_or_else(bad)?;
    let mut prolongatie = extra
        .get("expiratieDatum")
        .and_then(date_of)
        .ok_or_else(bad)?;
    let mut per = extra
        .get("per")
        .and_then(Value::as_str)
        .ok_or_else(bad)?
        .to_owned();
    let mut lines = vec![line("Abonnement", theirs(&old_naam))];
    if let Some(relatie) = now.get("relatieId").and_then(Value::as_u64) {
        lines.push(line("Relatie", books.relatie_label(relatie)));
    }
    let mut changed = false;
    if let Some(naam) = text(&args.naam).filter(|n| *n != old_naam) {
        if naam.chars().count() > 50 {
            return Err("De naam van het abonnement is te lang (hoogstens 50 tekens)".into());
        }
        lines.push(line("Naam wordt", theirs(&naam)));
        factuur.insert("nummer".into(), json!(naam));
        changed = true;
    }
    if let Some(new) = args.per {
        lines.push(line("Factureren wordt", new.naam()));
        per = new.code().to_owned();
        changed = true;
    }
    if let Some(termijn) = args.termijn {
        lines.push(line("Betalingstermijn wordt", ours!("{} dagen", termijn)));
        factuur.insert("termijn".into(), json!(termijn));
        changed = true;
    }
    if let Some(datum) = &args.start {
        start = parse_date(datum)?;
        lines.push(line("Startdatum wordt", dutch(start)));
        changed = true;
    }
    if let Some(datum) = &args.prolongatie {
        prolongatie = parse_date(datum)?;
        lines.push(line("Prolongatiedatum wordt", dutch(prolongatie)));
        changed = true;
    }
    if prolongatie < start {
        return Err("De prolongatiedatum ligt voor de startdatum".into());
    }
    if let Some(kenmerk) = &args.kenmerk {
        lines.push(line("Kenmerk wordt", theirs(kenmerk.trim())));
        factuur.insert("kenmerk".into(), json!(kenmerk.trim()));
        changed = true;
    }
    if let Some(stop) = args.niet_factureren {
        lines.push(line(
            "Tijdelijk niet factureren",
            if stop { "aan" } else { "uit" },
        ));
        factuur.insert("geenFactuur".into(), json!(stop));
        changed = true;
    }
    let old_email = now
        .get("emailSjabloonId")
        .and_then(Value::as_u64)
        .filter(|id| *id > 0);
    let mut email = old_email;
    if let Some(new) = args.email_sjabloon_id.map(|id| (id > 0).then_some(id))
        && new != old_email
    {
        let wordt = match new {
            Some(id) => theirs(sjabloon_label(id, email_naam)),
            None => "geen".words(),
        };
        lines.push(line("E-mailsjabloon wordt", &wordt));
        factuur.insert(
            "emailSjabloonId".into(),
            new.map_or(Value::Null, |id| json!(id)),
        );
        email = new;
        changed = true;
    }
    let old_automatisch = abonnement_is_automatisch(now);
    if let Some(automatisch) = args.automatisch.filter(|a| *a != old_automatisch) {
        lines.push(line(
            "Automatisch factureren, verwerken en versturen",
            if automatisch { "aan" } else { "uit" },
        ));
        factuur.insert("autoVerwerk".into(), json!(automatisch));
        if automatisch {
            factuur.insert("autoVerwerkMethod".into(), json!(0));
        }
        changed = true;
    }
    if args.automatisch.unwrap_or(old_automatisch) && email.is_none() {
        return Err(AUTOMATISCH_ZONDER_SJABLOON.into());
    }
    // The form sends the opmerking back with every save; left out, e-Boekhouden would lose it.
    let old_opmerking = extra
        .get("opmerking")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let mut opmerking = old_opmerking.clone();
    if let Some(new) = args.opmerking.as_deref().map(str::trim)
        && new != old_opmerking
    {
        lines.push(if new.is_empty() {
            line("Opmerking", "wordt weggehaald")
        } else {
            line("Opmerking wordt", theirs(new))
        });
        opmerking = new.to_owned();
        changed = true;
    }
    let mut item_changes = json!({"insert": [], "update": [], "delete": []});
    let edit = RegelEdit {
        bedragen: args.bedragen,
        regels: args.regels.as_deref(),
        toevoegen: args.regels_toevoegen.as_deref(),
        wijzigen: args.regels_wijzigen.as_deref(),
        verwijderen: args.regels_verwijderen.as_deref(),
    };
    let kept = InEx::from_code(factuur["inEx"].as_str().unwrap_or("EX"));
    if let Some((changes, in_ex, item_lines)) =
        regel_changes(&edit, items, kept, Zero::Allowed, books)?
    {
        factuur.insert("inEx".into(), json!(in_ex.code()));
        lines.extend(item_lines);
        item_changes = changes;
        changed = true;
    }
    if !changed {
        return Err("Er is niets gewijzigd: geef aan wat er anders moet".into());
    }
    let mut extra_out = Map::new();
    extra_out.insert("opmerking".into(), json!(opmerking));
    extra_out.insert("startDatum".into(), date_object(start));
    extra_out.insert("expiratieDatum".into(), date_object(prolongatie));
    extra_out.insert("per".into(), json!(per));
    // An end date the subscription already has goes back as it came.
    if let Some(eind) = extra.get("eindDatum").filter(|v| date_of(v).is_some()) {
        extra_out.insert("eindDatum".into(), eind.clone());
    }
    let body = json!({"factuur": factuur, "factuurItems": item_changes, "factuurExtra": extra_out});
    Ok(Built {
        body,
        title: ours!("Abonnement {} wijzigen", theirs(&old_naam)),
        lines,
    })
}

/// Which subscriptions "Facturen maken" takes, by their prolongatiedatum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Venster {
    /// De prolongatiedatum is al verlopen.
    Verlopen,
    /// Verloopt binnen een week.
    Week,
    /// Verloopt binnen twee weken.
    TweeWeken,
    /// Verloopt binnen een maand.
    Maand,
    /// Verloopt binnen twee maanden.
    TweeMaanden,
}

impl Venster {
    pub fn code(self) -> &'static str {
        match self {
            Self::Verlopen => "Expired",
            Self::Week => "Week",
            Self::TweeWeken => "TwoWeeks",
            Self::Maand => "Month",
            Self::TweeMaanden => "TwoMonths",
        }
    }

    /// The name of this window's count in `factuur/expiredabonnementencount`.
    pub fn count_key(self) -> &'static str {
        match self {
            Self::Verlopen => "expired",
            Self::Week => "week",
            Self::TweeWeken => "twoWeeks",
            Self::Maand => "month",
            Self::TweeMaanden => "twoMonths",
        }
    }

    /// The days from today at which this window ends, at least and at most: months are not all as long.
    fn days(self) -> (i64, i64) {
        match self {
            Self::Verlopen => (0, 0),
            Self::Week => (7, 7),
            Self::TweeWeken => (14, 14),
            Self::Maand => (28, 31),
            Self::TweeMaanden => (59, 62),
        }
    }

    pub fn naam(self) -> &'static str {
        match self {
            Self::Verlopen => "prolongatiedatum al verlopen",
            Self::Week => "prolongatiedatum binnen 1 week",
            Self::TweeWeken => "prolongatiedatum binnen 2 weken",
            Self::Maand => "prolongatiedatum binnen 1 maand",
            Self::TweeMaanden => "prolongatiedatum binnen 2 maanden",
        }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct AbonnementenFacturerenArgs {
    /// Welke abonnementen: verlopen (standaard), week, twee_weken, maand of twee_maanden, naar hun prolongatiedatum.
    pub venster: Option<Venster>,
    /// Factuurdatum, JJJJ-MM-DD (standaard vandaag).
    pub factuurdatum: Option<String>,
    /// De facturen meteen boeken als mutatie (standaard niet).
    pub direct_boeken: Option<bool>,
    /// Naam van het account in EB MCP, zoals status hem noemt. Verplicht zodra er meer dan één account in EB MCP staat.
    pub account: Option<String>,
}

/// The subscriptions e-Boekhouden will take, as they are in the list. It tells only how many there are, and which ones is for the
/// dates to say: so only when that number is both the ones that surely fall in the period and the ones that may. Otherwise
/// nothing is proposed, and the refusal names the ones it is about.
fn abonnementen_in(
    venster: Venster,
    aantal: u64,
    vandaag: Date,
    abonnementen: &Value,
) -> Result<Vec<Value>, String> {
    use crate::listed::{column, date, day, subscription};
    let unknown = || {
        "e-Boekhouden gaf de lijst met abonnementen in een onbekende vorm terug, dus EB MCP kan niet laten zien voor wie en voor welk bedrag er facturen komen. Er is niets gemaakt; doe dit in e-Boekhouden zelf.".to_owned()
    };
    let mut by_date = Vec::new();
    for row in abonnementen.as_array().ok_or_else(unknown)? {
        // Who it is for and how much, or the user does not know what he says yes to.
        column(row, &["relatie", "bedrijf"]).ok_or_else(unknown)?;
        column(row, &["bedrag", "totaal", "prijs"]).ok_or_else(unknown)?;
        let until = column(row, &["prolong", "expirat"])
            .and_then(date)
            .ok_or_else(unknown)?;
        by_date.push((day(until) - day(vandaag), row));
    }
    by_date.sort_by_key(|(days, _)| *days);
    let (least, most) = venster.days();
    let sure: Vec<&Value> = by_date
        .iter()
        .filter(|(days, _)| *days < least)
        .map(|(_, row)| *row)
        .collect();
    let edge: Vec<&Value> = by_date
        .iter()
        .filter(|(days, _)| (least..=most).contains(days))
        .map(|(_, row)| *row)
        .collect();
    if edge.is_empty() && aantal == sure.len() as u64 {
        return Ok(sure.into_iter().cloned().collect());
    }
    let stopped: Vec<&Value> = sure
        .iter()
        .chain(&edge)
        .copied()
        .filter(|row| abonnement_gestopt(row, vandaag))
        .collect();
    let mut why = format!(
        "e-Boekhouden telt {aantal} abonnementen met {}. In de lijst staan er {} die daar zeker onder vallen en {} op de grens. Welke e-Boekhouden meeneemt is dus niet zeker, en een akkoord telt alleen voor wat is getoond. Er is niets gemaakt.",
        venster.naam(),
        sure.len(),
        edge.len()
    );
    for (what, rows) in [
        ("Gestopt, en misschien daarom niet meegeteld", &stopped),
        ("Op de grens", &edge),
        ("Zeker in deze periode", &sure),
    ] {
        if !rows.is_empty() {
            let rows: Vec<String> = rows
                .iter()
                .map(|row| {
                    let id = row.get("id").map(|id| format!(", id {id}"));
                    format!("{}{}", subscription(row), id.unwrap_or_default())
                })
                .collect();
            why.push_str(&format!("\n{what}:\n{}", rows.join("\n")));
        }
    }
    why.push_str("\nDe gebruiker kan deze facturen in e-Boekhouden zelf maken. Verander er de abonnementen niet voor.");
    Err(why)
}

/// Whether a subscription says of itself that it ended. It is only named by this, never left out.
fn abonnement_gestopt(row: &Value, vandaag: Date) -> bool {
    use crate::listed::date;
    row.as_object().into_iter().flatten().any(|(key, value)| {
        let key = key.to_lowercase();
        if key == "actief" {
            return value == &json!(false);
        }
        let stopped = ["inactief", "gestopt", "gepauzeerd", "beeindigd", "opgezegd"]
            .iter()
            .any(|word| key.contains(word));
        let ends = stopped || key.contains("eind");
        match value {
            Value::Bool(yes) => stopped && *yes,
            Value::String(_) => ends && date(value).is_some_and(|end| end <= vandaag),
            _ => false,
        }
    })
}

/// Whose something is, as the user knows it: "3 «De Eik»". Without a name only the number.
pub fn relatie_label(id: u64, naam: Option<&String>) -> Words {
    match naam {
        Some(naam) => ours!("{} {}", id, theirs(naam)),
        None => id.words(),
    }
}

/// A total as e-Boekhouden gives it, in a field of this name. It writes 0 where it has none, so a 0 says nothing.
pub fn totaal_of_onbekend(record: &Value, key: &str) -> Words {
    bedrag_of_onbekend(Cents::of(&record[key]).filter(|total| total.0 != 0))
}

pub fn bedrag_of_onbekend(total: Option<Cents>) -> Words {
    total.map_or(
        "onbekend: e-Boekhouden geeft geen bedrag".words(),
        |total| crate::statement::euro(total.0),
    )
}

/// What there is to see of a record that something else points to.
#[derive(Clone, Debug)]
pub enum Gezien {
    Daar(Value),
    /// This user may not see it.
    Afgeschermd,
    Weg,
}

impl Gezien {
    pub fn daar(&self) -> Option<&Value> {
        match self {
            Gezien::Daar(record) => Some(record),
            Gezien::Afgeschermd | Gezien::Weg => None,
        }
    }
}

/// The addresses e-Boekhouden has with a relatie, for what it mails by itself: that for invoices, and the general one.
pub fn mailadressen(relatie: &Value) -> Words {
    let address = |key: &str| relatie[key].as_str().unwrap_or_default().trim();
    let (invoices, general) = (address("emailFactuur"), address("email"));
    // A field that is not there says nothing of an address.
    let missing = |key: &str| relatie.get(key).is_none();
    match (missing("emailFactuur"), missing("email")) {
        (false, false) => {}
        (true, true) => {
            return "onbekend: e-Boekhouden geeft de e-mailadressen van de relatie niet".words();
        }
        (true, false) => {
            return ours!(
                "{} algemeen; of er een ander voor facturen is, geeft e-Boekhouden niet",
                theirs_or(general, "geen")
            );
        }
        (false, true) => {
            return ours!(
                "{} voor facturen; het algemene geeft e-Boekhouden niet",
                theirs_or(invoices, "geen")
            );
        }
    }
    match (invoices.is_empty(), general.is_empty()) {
        (true, true) => "geen e-mailadres bij de relatie".words(),
        (true, false) => theirs(general),
        (false, true) => ours!("{} voor facturen", theirs(invoices)),
        // Which of them a mail that e-Boekhouden sends by itself goes to is not seen.
        (false, false) => ours!(
            "{} voor facturen, {} algemeen",
            theirs(invoices),
            theirs(general)
        ),
    }
}

/// The same of one that may not be there to see.
fn mailadressen_van(relatie: &Gezien) -> Words {
    match relatie {
        Gezien::Daar(relatie) => mailadressen(relatie),
        Gezien::Afgeschermd => RELATIE_AFGESCHERMD.words(),
        Gezien::Weg => RELATIE_WEG.words(),
    }
}

const RELATIE_AFGESCHERMD: &str = "onbekend: deze gebruiker mag de relatie niet zien";
const RELATIE_WEG: &str = "onbekend: de relatie is er niet meer";

/// The account a subscription collects from. `Err`: its own and that of its relatie, that differ.
fn incasso_van(abonnement: &Value, relatie: &Gezien) -> Result<Words, (String, String)> {
    let seen = match relatie {
        Gezien::Daar(relatie) => relatie,
        Gezien::Afgeschermd | Gezien::Weg => {
            let unknown = match relatie {
                Gezien::Weg => RELATIE_WEG,
                _ => RELATIE_AFGESCHERMD,
            };
            return Ok(match debited(abonnement, &Value::Null) {
                // Another one can stand with the relatie.
                Debited::From(own) => ours!(
                    "{} bij het abonnement; bij de relatie {}",
                    theirs(own),
                    unknown
                ),
                _ => unknown.words(),
            });
        }
    };
    match debited(abonnement, seen) {
        Debited::From(iban) => Ok(theirs(iban)),
        Debited::Either { own, relatie } => Err((own, relatie)),
        Debited::Unknown if abonnement.get("rekening").is_none() || seen.get("iban").is_none() => {
            Ok("onbekend: e-Boekhouden geeft de rekening niet".words())
        }
        Debited::Unknown => Ok("geen IBAN bij het abonnement of de relatie".words()),
    }
}

/// What a subscription has that the list does not say: itself, its lines, and its relatie, who is mailed or collected from.
pub struct WholeAbonnement {
    pub abonnement: Value,
    /// Its e-mail template, when that is to be seen.
    pub sjabloon: Option<Value>,
    pub items: Value,
    pub relatie: Gezien,
}

/// The most subscriptions that are read whole: with a relatie each three reads, and seven for the lists, of the sixty a minute.
/// Two at a time that is some 26 rounds. On 29 December 2026 half of 211 reads were answered within 95 ms and one in ten took 335 ms or more, so it takes
/// three to four of the ten seconds.
pub const MOST_WHOLE: usize = 15;

/// The subscriptions a call would take now, or why that cannot be said.
pub fn abonnementen_van(
    args: &AbonnementenFacturerenArgs,
    aantal: u64,
    abonnementen: &Value,
    vandaag: Date,
) -> Result<Vec<Value>, String> {
    let venster = args.venster.unwrap_or(Venster::Verlopen);
    if aantal == 0 {
        return Err(format!("Er zijn geen abonnementen met {}", venster.naam()));
    }
    let taken = abonnementen_in(venster, aantal, vandaag, abonnementen)?;
    // e-Boekhouden takes no list: it is all of the period or nothing. Whether one of them sends itself is not in the list, so of none it can be said
    // without reading it that nothing goes out.
    if taken.len() > MOST_WHOLE {
        return Err(format!(
            "Er zijn {} abonnementen met {}, en e-Boekhouden factureert die altijd allemaal tegelijk. EB MCP kan er hoogstens {MOST_WHOLE} vlak voor het factureren nakijken: wat er op de facturen komt, en naar wie ze gaan. Er is niets gemaakt. {}.",
            taken.len(),
            venster.naam(),
            match venster {
                Venster::Verlopen => "Maak deze facturen in e-Boekhouden zelf",
                _ =>
                    "Neem alleen wat al verlopen is (venster verlopen) als dat er minder zijn, of maak deze facturen in e-Boekhouden zelf",
            }
        ));
    }
    Ok(taken)
}

/// Refuses when one of them goes by mail or is collected, and to whom or from whom is not to be seen: nobody can say yes to that.
pub fn abonnementen_naar_wie(
    taken: &[Value],
    whole: &[WholeAbonnement],
    sjablonen: &Gezien,
) -> Result<(), String> {
    for (row, whole) in taken.iter().zip(whole) {
        let mailt = aan(&row["emailen"]) || abonnement_is_automatisch(&whole.abonnement);
        let what = match (mailt, aan(&row["incasso"])) {
            (true, _) => "gaat per e-mail",
            (false, true) => "wordt geïncasseerd",
            (false, false) => continue,
        };
        let why = match &whole.relatie {
            Gezien::Afgeschermd => "deze gebruiker van e-Boekhouden mag de relatie niet zien",
            Gezien::Weg => "de relatie is er niet meer",
            Gezien::Daar(_) if mailt && matches!(sjablonen, Gezien::Afgeschermd) => {
                "deze gebruiker van e-Boekhouden mag de e-mailsjablonen niet zien, dus ook niet wie er een kopie krijgt"
            }
            Gezien::Daar(_) => continue,
        };
        return Err(format!(
            "De factuur van abonnement {} {what}, en naar wie of van wie is niet te laten zien: {why}. Er is niets gemaakt. Doe dit in e-Boekhouden zelf, of met een gebruiker die dat mag zien.",
            row["nummer"]
                .as_str()
                .map_or_else(|| theirs(row["id"].to_string()), theirs)
        ));
    }
    Ok(())
}

/// The argument of the hub's `create` (ebapi.rs, `hub_invoke`), as the "Facturen maken" form sends it.
///
/// `taken`: what `abonnementen_van` says will be taken. `whole`: of each of them what the list does not have.
pub fn abonnementen_factureren(
    args: &AbonnementenFacturerenArgs,
    taken: &[Value],
    whole: &[WholeAbonnement],
    vandaag: Date,
    books: &Books,
) -> Result<Built, String> {
    let venster = args.venster.unwrap_or(Venster::Verlopen);
    let aantal = taken.len();
    let datum = args
        .factuurdatum
        .as_deref()
        .map(parse_date)
        .transpose()?
        .unwrap_or(vandaag);
    let boeken = args.direct_boeken.unwrap_or(false);
    let body = json!({
        "factuurdatum": dashed(datum),
        "directVerwerken": boeken,
        "expirationPeriod": venster.code(),
        "type": "E",
        "grootboekRekeningId": books.debiteuren()?.id,
    });
    let mut lines = vec![line(
        "Abonnementen",
        ours!("alle {} met {}", aantal, venster.naam()),
    )];
    // By their number in the words.
    let (mut automatisch, mut twee_rekeningen) = (Vec::new(), Vec::new());
    for (at, row) in taken.iter().enumerate() {
        lines.push(line(
            ours!("Abonnement {}", at + 1),
            crate::listed::subscription(row),
        ));
        if let Some(whole) = whole.get(at) {
            lines.push(line(
                ours!("Regels van abonnement {}", at + 1),
                crate::listed::items(&whole.items),
            ));
            let on = |key: &str| aan(&row[key]);
            // The list has no word of this one, and its own `emailen` can be off beside it.
            let zelf = abonnement_is_automatisch(&whole.abonnement);
            if on("emailen") || zelf {
                let to = ours!(
                    "{}{}",
                    mailadressen_van(&whole.relatie),
                    kopie_volgens(whole.sjabloon.as_ref())
                );
                lines.push(line(ours!("Mail van abonnement {}", at + 1), to));
            }
            if zelf {
                automatisch.push(at + 1);
            }
            if on("incasso") {
                let from = incasso_van(&whole.abonnement, &whole.relatie).unwrap_or_else(
                    |(own, relatie)| {
                        twee_rekeningen.push(at + 1);
                        ours!(
                            "{} bij het abonnement, {} bij de relatie",
                            theirs(own),
                            theirs(relatie)
                        )
                    },
                );
                lines.push(line(ours!("Incasso van abonnement {}", at + 1), from));
            }
        }
    }
    for (which, what) in [
        (
            &automatisch,
            "op automatisch factureren, verwerken en versturen: of e-Boekhouden de facturen van nu ook meteen mailt weet EB MCP niet",
        ),
        (
            &twee_rekeningen,
            "op incasso, met bij het abonnement een andere rekening dan bij de relatie: welke van de twee e-Boekhouden neemt weet EB MCP niet. Zet de goede op beide plekken: bij de relatie met relatie_wijzigen (iban), bij het abonnement in e-Boekhouden zelf",
        ),
    ] {
        if !which.is_empty() {
            let which = Words::join(which.iter().map(|at| at.words()), " en ");
            lines.push(line("Let op", ours!("abonnement {} staat {}", which, what)));
        }
    }
    lines.extend([
        line("Factuurdatum", dutch(datum)),
        line(
            "Boeken",
            match (boeken, !automatisch.is_empty()) {
                (true, _) => "meteen als mutatie",
                (false, false) => "nog niet",
                (false, true) => "nog niet, maar van een abonnement dat op automatisch verwerken staat weet EB MCP niet of e-Boekhouden het toch doet",
            },
        ),
        line(
            "Gevolg",
            "per abonnement een factuur, en de prolongatiedatum schuift een periode op. Waar e-mailen, printen of incasso aan staat, zet e-Boekhouden de factuur daar ook voor klaar; of zij meteen weggaat weet EB MCP niet",
        ),
    ]);
    Ok(Built {
        body,
        title: ours!(
            "Facturen maken voor {} abonnement{}",
            aantal,
            if aantal == 1 { "" } else { "en" }
        ),
        lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The total on the card is counted from what goes out, and says so when it is not known.
    #[test]
    fn a_total_is_that_of_the_lines_that_go_out() {
        let books = Books::from_api(
            &json!({"colMetadata": [{"name": "id"}, {"name": "code"}, {"name": "omschrijving"}, {"name": "categorie"}, {"name": "inactief"}],
                    "data": [[80, "8000", "Omzet", "Winst en Verlies", false]], "rowCount": 1}),
            &json!([{"code": "GEEN", "omschrijving": "Geen btw", "percentage": 0, "soort": ""},
                    {"code": "HOOG_VERK_21", "omschrijving": "Hoog", "percentage": 21, "soort": "VERK"},
                    {"code": "LAAG_VERK_9", "omschrijving": "Laag", "percentage": 9, "soort": "VERK"},
                    {"code": "VERL_VERK", "omschrijving": "Verlegd", "percentage": 21, "soort": "VERK"},
                    {"code": "EU_VERK", "omschrijving": "EU", "soort": "VERK"}]),
        )
        .unwrap();
        let regel = |(aantal, prijs, btw): (f64, f64, &str)| -> FactuurRegelArg {
            serde_json::from_value(json!({"aantal": aantal, "prijs": prijs, "btw_code": btw, "tegenrekening": "8000", "omschrijving": "Kwh"})).unwrap()
        };
        const BY_THEM: &str = "rekent e-Boekhouden uit";
        for (in_ex, regels, incl, excl) in [
            // A price goes out in whole cents, so that is what is counted.
            (
                InEx::Excl,
                vec![(1000.0, 0.2345, "HOOG_VERK_21")],
                "278,30, op de afronding na",
                "230,00",
            ),
            (
                InEx::Excl,
                vec![(1000.0, 0.125, "GEEN")],
                "130,00, op de afronding na",
                "130,00",
            ),
            (
                InEx::Incl,
                vec![(3.0, 12.10, "HOOG_VERK_21")],
                "36,30",
                "30,00, op de afronding na",
            ),
            (
                InEx::Excl,
                vec![(-2.0, 50.0, "HOOG_VERK_21"), (1.0, 100.0, "LAAG_VERK_9")],
                "-12,00, op de afronding na",
                "0,00",
            ),
            (
                InEx::Excl,
                vec![(1.5, 33.33, "GEEN")],
                "50,00, op de afronding na",
                "50,00",
            ),
            (
                InEx::Excl,
                vec![(1.0, 100.0, "VERL_VERK"), (1.0, 1.0, "GEEN")],
                BY_THEM,
                "101,00",
            ),
            (InEx::Incl, vec![(1.0, 100.0, "EU_VERK")], BY_THEM, BY_THEM),
        ] {
            let args: Vec<_> = regels.iter().copied().map(regel).collect();
            let (_, lines) = factuur_items(&args, in_ex, Zero::Refused, &books).unwrap();
            let of = |label: &str| {
                lines
                    .iter()
                    .find(|l| l.label == label)
                    .unwrap()
                    .value
                    .to_string()
            };
            assert_eq!(
                (of("Totaal incl. btw"), of("Totaal excl. btw")),
                (incl.to_owned(), excl.to_owned()),
                "{regels:?}"
            );
        }
        let sum = |item: Value| {
            let mut item = item;
            item["btw"] = json!("HOOG_VERK_21");
            LineSum::of(&item, InEx::Excl, None, &books).excl
        };
        for (item, excl) in [
            (
                json!({"aantal": 2, "prijsExcl": 50, "korting": 10, "kortingIsPerc": true}),
                Some(90.0),
            ),
            (
                json!({"aantal": -2, "prijsExcl": 50, "korting": 10}),
                Some(-90.0),
            ),
            (
                json!({"aantal": 2, "prijsExcl": 50, "korting": 10, "kortingIsPerc": false}),
                None,
            ),
            (
                json!({"aantal": 0.5, "prijsExcl": 50, "korting": 10, "kortingIsPerc": false}),
                None,
            ),
            (
                json!({"aantal": 1, "prijsExcl": 50, "korting": 10, "kortingIsPerc": false}),
                Some(40.0),
            ),
            (
                json!({"aantal": "1.00", "prijsExcl": 50, "korting": "10", "kortingIsPerc": false}),
                Some(40.0),
            ),
            (
                json!({"aantal": -2, "prijsExcl": 50, "korting": 10, "kortingIsPerc": false}),
                None,
            ),
            (json!({"aantal": "2", "prijsExcl": "50.00"}), Some(100.0)),
            (json!({"aantal": 2}), None),
            (
                json!({"aantal": 2, "prijsExcl": 50, "korting": "10%"}),
                None,
            ),
            (
                json!({"aantal": 1, "prijsExcl": 50, "korting": 10, "kortingIsPerc": 0}),
                Some(40.0),
            ),
            (
                json!({"aantal": 1, "prijsExcl": 50, "korting": 10, "kortingIsPerc": 1}),
                Some(45.0),
            ),
        ] {
            assert_eq!(sum(item.clone()), excl, "{item}");
        }
    }

    #[test]
    fn rounds_cents_as_e_boekhoudens_forms_do() {
        // 3,50 excl. 21% btw: 4,235 is held just under it, and their form still shows 4,24.
        assert_eq!(round_cents(3.50 * 1.21), 4.24);
        assert_eq!(round_cents(4.235), 4.24);
        assert_eq!(round_cents(4.234), 4.23);
        assert_eq!(round_cents(1.005), 1.01);
        assert_eq!(round_cents(2.0), 2.0);
        assert_eq!(round_cents(0.004), 0.0);
        // Away from zero for a negative amount, and never a negative zero.
        assert_eq!(round_cents(-4.235), -4.24);
        assert_eq!(round_cents(-0.005), -0.01);
        assert!(round_cents(-0.001).is_sign_positive());
        assert_eq!(round2(3.50 * 1.21), 4.24);
    }

    /// The rekeningschema and btw codes of the test administration, in the API's own shapes.
    fn factuur_rij(verwerkt: Value) -> Value {
        json!({"id": 73766304u64, "verwerkt": verwerkt, "relatieId": 49986265, "datum": "2026-11-24T00:00:00",
               "nummer": "F01237", "relatie": "Studio Noord B.V.", "bedragExcl": 6762.0, "bedragIncl": 8182.02})
    }

    /// A field that is not there is not an address that is not there.
    #[test]
    fn an_address_that_is_left_out_is_not_none() {
        let said = |relatie: Value| mailadressen(&relatie).to_string();
        assert_eq!(
            said(json!({"email": "", "emailFactuur": null})),
            "geen e-mailadres bij de relatie"
        );
        assert!(said(json!({"id": 3})).starts_with("onbekend"));
        assert_eq!(
            said(json!({"email": "info@deeik.example"})),
            "«info@deeik.example» algemeen; of er een ander voor facturen is, geeft e-Boekhouden niet"
        );
        assert_eq!(
            said(json!({"emailFactuur": ""})),
            "geen voor facturen; het algemene geeft e-Boekhouden niet"
        );
        let from = |abonnement: Value, relatie: Value| {
            incasso_van(&abonnement, &Gezien::Daar(relatie))
                .unwrap()
                .to_string()
        };
        assert!(from(json!({"rekening": ""}), json!({"iban": ""})).starts_with("geen IBAN"));
        assert!(from(json!({}), json!({"iban": ""})).starts_with("onbekend"));
        assert!(from(json!({"rekening": ""}), json!({})).starts_with("onbekend"));
    }

    #[test]
    fn processing_an_invoice_sends_its_id_and_the_debiteuren_account_unconfirmed() {
        let page = json!({"data": [factuur_rij(Value::Null), {"id": 5, "nummer": "F00001", "verwerkt": null}]});
        let row = factuur_row(&page, 73766304).unwrap();
        assert!(factuur_row(&page, 6).is_none());
        let built = factuur_verwerk(73766304, row, Some(Cents(818_202)), &books()).unwrap();
        assert_eq!(
            built.body,
            json!({"factuurIds": [73766304u64], "gbId": 26852134, "confirmedAction": false})
        );
        assert_eq!(built.title, "Factuur «F01237» verwerken");
        let shown: Vec<(&str, &str)> = built
            .lines
            .iter()
            .map(|l| (l.label.as_str(), l.value.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Factuur", "«F01237»"),
                ("Relatie", "«Studio Noord B.V.»"),
                ("Factuurdatum", "24-11-2026"),
                ("Totaal excl. btw", "6762,00"),
                ("Totaal incl. btw", "8182,02"),
                ("Debiteurenrekening", "«1300 Debiteuren»"),
                (
                    "Boeken",
                    "als mutatie Factuur verstuurd, met de omzet en btw van de factuurregels"
                ),
            ]
        );
    }

    #[test]
    fn an_invoice_that_is_processed_already_or_unreadable_is_refused() {
        let done = factuur_verwerk(
            73766304,
            &factuur_rij(json!("2026-11-24T15:02:48.563")),
            None,
            &books(),
        )
        .unwrap_err();
        assert!(
            done.starts_with("Factuur «F01237» is al verwerkt op 24-11-2026")
                && done.ends_with("Er is niets geboekt."),
            "{done}"
        );
        // A row that does not say whether it is processed is not taken for unprocessed.
        let unknown =
            factuur_verwerk(1, &json!({"id": 1, "nummer": "F1"}), None, &books()).unwrap_err();
        assert!(unknown.contains("onbekende vorm"), "{unknown}");
        let nameless =
            factuur_verwerk(1, &json!({"id": 1, "verwerkt": null}), None, &books()).unwrap_err();
        assert!(nameless.contains("onbekende vorm"), "{nameless}");
    }

    #[test]
    fn the_answer_to_processing_counts_only_when_this_invoice_was_processed() {
        assert_eq!(
            factuur_verwerkt(
                &json!({"verwerkt": 1, "errors": [], "invoicesWithDivergentGbid": 0}),
                "F01237"
            ),
            Ok(true)
        );
        assert_eq!(
            factuur_verwerkt(&json!({"verwerkt": 1}), "F01237"),
            Ok(true)
        );
        let divergent = factuur_verwerkt(
            &json!({"verwerkt": 0, "invoicesWithDivergentGbid": 1}),
            "F01237",
        )
        .unwrap_err();
        assert!(divergent.contains("er is niets verwerkt"), "{divergent}");
        let refused = factuur_verwerkt(
            &json!({"verwerkt": 0, "errors": ["Factuur F01237: de periode is afgesloten"]}),
            "F01237",
        )
        .unwrap_err();
        assert_eq!(
            refused,
            "e-Boekhouden heeft factuur «F01237» niet verwerkt: «Factuur F01237: de periode is afgesloten»"
        );
        // What is said in another shape is said all the same.
        for odd in [
            json!({"verwerkt": 1, "errors": "de periode is afgesloten"}),
            json!({"verwerkt": 1, "invoicesWithDivergentGbid": "1"}),
        ] {
            let said = factuur_verwerkt(&odd, "F01237").unwrap_err();
            assert!(said.contains("sprak zichzelf tegen"), "{odd}: {said}");
        }
        for vague in [json!({"verwerkt": 0}), json!(null), json!({"verwerkt": 2})] {
            assert_eq!(factuur_verwerkt(&vague, "F01237"), Ok(false), "{vague}");
        }
    }

    #[test]
    fn the_mutatie_of_an_invoice_is_the_factuur_verstuurd_with_its_id() {
        let page = json!({"data": [
            {"mutatieNr": 10300, "soortValue": 4, "factId": 73766304u64},
            {"mutatieNr": 10343, "soortValue": 2, "factId": 5},
            {"mutatieNr": 10344, "soortValue": 2, "factId": 73766304u64}
        ]});
        assert_eq!(factuur_mutatie_nr(&page, 73766304), Some(10344));
        assert_eq!(factuur_mutatie_nr(&page, 7), None);
    }

    fn books() -> Books {
        let grootboek = json!({
            "colMetadata": [{"name": "id"}, {"name": "code"}, {"name": "omschrijving"}, {"name": "categorie"}, {"name": "rekeningGroep"}, {"name": "inactief"}],
            "data": [
                [26852133, "1010", "Bank", "Betalingsmiddelen", "", false],
                [26852134, "1300", "Debiteuren", "Debiteuren", "", false],
                [26852140, "1700", "Crediteuren", "Crediteuren", "", false],
                [26852148, "2000", "Kruisposten", "Balans", "", false],
                [26852167, "4550", "Bankkosten", "Winst en Verlies", "", false],
                [26852160, "4700", "Kantoorbenodigdheden", "Winst en Verlies", "", false],
                [26852145, "4900", "Betalingsverschillen", "Winst en Verlies", "", false],
                [26852146, "0130", "Inventarissen", "Balans", "", false],
                [26852143, "8000", "Omzet groep 1", "Winst en Verlies", "", false],
                [99, "8999", "Oud", "Winst en Verlies", "", true]
            ]
        });
        let btw = json!([
            {"code": "HOOG_INK_21", "omschrijving": "Btw hoog 21%", "percentage": 21, "soort": "INK"},
            {"code": "LAAG_VERK_9", "omschrijving": "Btw laag 9%", "percentage": 9, "soort": "VERK"},
            {"code": "HOOG_VERK_21", "omschrijving": "Btw hoog 21%", "percentage": 21, "soort": "VERK"},
            {"code": "AFW_VERK", "omschrijving": "Afwijkend", "soort": "VERK"},
            {"code": "GEEN", "omschrijving": "Geen btw", "percentage": 0, "soort": ""}
        ]);
        Books::from_api(&grootboek, &btw).unwrap()
    }

    fn toevoegen(soort: Soort) -> MutatieToevoegenArgs {
        MutatieToevoegenArgs {
            soort,
            datum: "2026-11-06".into(),
            rekening: None,
            omschrijving: None,
            relatie_id: None,
            factuur: None,
            termijn: None,
            bedragen: None,
            regels: None,
            betalingen: None,
            boekstuk: None,
            bankregel_id: None,
            bijlage: None,
            bijlage_naam: None,
            bijlage_base64: None,
            bijlage_upload_id: None,
            account: None,
        }
    }

    fn regel(tegenrekening: &str, bedrag: f64, btw: Option<&str>) -> RegelArg {
        RegelArg {
            tegenrekening: tegenrekening.into(),
            bedrag,
            btw_code: btw.map(str::to_owned),
            omschrijving: None,
            kostenplaats_id: None,
        }
    }

    /// The test administration's kostenplaatsen, as `GET kostenplaats` gives them.
    fn met_kostenplaatsen() -> Books {
        let mut books = books();
        books.kostenplaatsen = kostenplaatsen_from_api(&json!([
            {"id": 501, "omschrijving": "Projecten", "parentKostenplaatsId": 0, "actief": true, "volledigPad": "Projecten"},
            {"id": 502, "omschrijving": "Noord", "parentKostenplaatsId": 501, "actief": true, "volledigPad": "Projecten>Noord"},
            {"id": 503, "omschrijving": "Oud", "parentKostenplaatsId": 0, "actief": false, "volledigPad": "Oud"}
        ]))
        .unwrap();
        books
    }

    #[test]
    fn a_line_carries_its_kostenplaats_as_the_mutatie_form_sends_it() {
        let mut args = toevoegen(Soort::GeldUitgegeven);
        args.rekening = Some("1010".into());
        let mut line = regel("4550", 2.0, None);
        line.kostenplaats_id = Some(502);
        args.regels = Some(vec![line, regel("4700", 1.0, None)]);
        assert!(names_kostenplaats(args.regels.as_deref()));
        let built = mutatie_nieuw(&args, &met_kostenplaatsen(), None).unwrap();
        assert_eq!(
            built.body["mutatieRegels"],
            json!([
                {"index": 0, "tegenRekening": 26852167, "btwCode": "GEEN", "bedrag": 2.0, "kostenplaats": 502},
                {"index": 1, "tegenRekening": 26852160, "btwCode": "GEEN", "bedrag": 1.0}
            ])
        );
        let shown: Vec<String> = built
            .lines
            .iter()
            .map(|l| format!("{}: {}", l.label, l.value))
            .collect();
        assert!(
            shown.contains(
                &"Regel 1: 2,00 op «4550 Bankkosten», btw «Geen btw», kostenplaats «Projecten>Noord»"
                    .to_owned()
            ),
            "{shown:?}"
        );
        assert!(
            shown.contains(
                &"Regel 2: 1,00 op «4700 Kantoorbenodigdheden», btw «Geen btw»".to_owned()
            ),
            "{shown:?}"
        );
    }

    #[test]
    fn refuses_a_kostenplaats_the_administration_does_not_offer() {
        let mut args = toevoegen(Soort::GeldUitgegeven);
        args.rekening = Some("1010".into());
        let mut line = regel("4550", 2.0, None);
        line.kostenplaats_id = Some(503);
        args.regels = Some(vec![line.clone()]);
        let inactive = mutatie_nieuw(&args, &met_kostenplaatsen(), None).unwrap_err();
        assert!(inactive.contains("Oud is inactief"), "{inactive}");
        line.kostenplaats_id = Some(999);
        args.regels = Some(vec![line.clone()]);
        let unknown = mutatie_nieuw(&args, &met_kostenplaatsen(), None).unwrap_err();
        assert!(unknown.contains("999"), "{unknown}");
        let none = mutatie_nieuw(&args, &books(), None).unwrap_err();
        assert!(none.contains("geen kostenplaatsen"), "{none}");
        assert!(!names_kostenplaats(Some(&[regel("4550", 1.0, None)])));
        assert!(!names_kostenplaats(None));
    }

    #[test]
    fn an_edit_keeps_the_kostenplaats_of_a_line_it_keeps() {
        assert!(!model_has_kostenplaats(&model()));
        let mut model = model();
        model["mutatieRegels"][0]["kostenplaats"] = json!(502);
        assert!(model_has_kostenplaats(&model));
        let mut args = wijzigen(3908);
        args.datum = Some("2026-11-07".into());
        let built = mutatie_gewijzigd(&args, &model, &met_kostenplaatsen(), None).unwrap();
        assert_eq!(built.body["mutatieRegels"][0]["kostenplaats"], 502);
        assert!(
            built
                .lines
                .iter()
                .any(|l| l.label == "Regel 1"
                    && l.value.contains(", kostenplaats «Projecten>Noord»")),
            "{:?}",
            built.lines
        );
        // Without the list (it could not be read) the line still names the kostenplaats, by id.
        let built = mutatie_gewijzigd(&args, &model, &books(), None).unwrap();
        assert!(
            built
                .lines
                .iter()
                .any(|l| l.label == "Regel 1" && l.value.contains("kostenplaats id 502")),
            "{:?}",
            built.lines
        );
        // New lines replace the old ones, each with the kostenplaats it names.
        let mut line = regel("4550", 2.0, None);
        line.kostenplaats_id = Some(501);
        args.regels = Some(vec![line]);
        let built = mutatie_gewijzigd(&args, &model, &met_kostenplaatsen(), None).unwrap();
        assert_eq!(built.body["mutatieRegels"][0]["kostenplaats"], 501);
        // The old line's kostenplaats is on no new line: the approval says it lapses.
        let lapses = |built: &Built| {
            built
                .lines
                .iter()
                .filter(|l| l.label == "Kostenplaats")
                .map(|l| l.value.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(lapses(&built), ["kostenplaats «Projecten>Noord» vervalt"]);
        // New lines without any kostenplaats: the same, and the body carries none.
        args.regels = Some(vec![regel("4550", 2.0, None)]);
        let built = mutatie_gewijzigd(&args, &model, &met_kostenplaatsen(), None).unwrap();
        assert!(built.body["mutatieRegels"][0].get("kostenplaats").is_none());
        assert_eq!(lapses(&built), ["kostenplaats «Projecten>Noord» vervalt"]);
        // A new line that carries the same kostenplaats keeps it: nothing lapses.
        let mut same = regel("4700", 3.0, None);
        same.kostenplaats_id = Some(502);
        args.regels = Some(vec![same]);
        let built = mutatie_gewijzigd(&args, &model, &met_kostenplaatsen(), None).unwrap();
        assert!(lapses(&built).is_empty(), "{:?}", built.lines);
    }

    #[test]
    fn a_kostenplaats_id_of_zero_is_no_kostenplaats() {
        let mut args = toevoegen(Soort::GeldUitgegeven);
        args.rekening = Some("1010".into());
        let mut line = regel("4550", 2.0, None);
        line.kostenplaats_id = Some(0);
        args.regels = Some(vec![line]);
        assert!(!names_kostenplaats(args.regels.as_deref()));
        // No kostenplaatsen read (an empty list) and still fine: 0 asks for none.
        let built = mutatie_nieuw(&args, &books(), None).unwrap();
        assert!(built.body["mutatieRegels"][0].get("kostenplaats").is_none());
    }

    #[test]
    fn reads_the_books_and_leaves_inactive_accounts_out() {
        let books = books();
        assert_eq!(books.rekening(" 1010 ").unwrap().id, 26852133);
        assert!(books.rekening("8999").is_err(), "inactive");
        assert!(books.rekening("1234").unwrap_err().contains("1234"));
        assert_eq!(books.debiteuren().unwrap().code, "1300");
        assert_eq!(books.btw("geen").unwrap().code, "GEEN");
        let unknown = books.btw("HOOG").unwrap_err();
        assert!(unknown.contains("HOOG_VERK_21"), "{unknown}");
    }

    #[test]
    fn books_a_bank_line_as_e_boekhoudens_own_screen_does() {
        // The request the web app sent for "Handmatig invoeren" of a bank line, without the parts it may leave out.
        let mut args = toevoegen(Soort::GeldUitgegeven);
        args.rekening = Some("1010".into());
        args.omschrijving = Some(" Parkeergarage ".into());
        args.regels = Some(vec![regel("4550", 2.0, None)]);
        args.bankregel_id = Some(465233844);
        let built = mutatie_nieuw(&args, &books(), Some(&parkeergarage())).unwrap();
        assert_eq!(
            built.body,
            json!({
                "mutatie": {"rekening": 26852133, "datum": "2026-11-06", "soort": 6, "inEx": "IN", "omschrijving": "Parkeergarage"},
                "mutatieRegels": [{"index": 0, "tegenRekening": 26852167, "btwCode": "GEEN", "bedrag": 2.0}],
                "importId": 465233844u64
            })
        );
        assert_eq!(built.title, "Mutatie toevoegen: Geld uitgegeven");
        let shown: Vec<String> = built
            .lines
            .iter()
            .map(|l| format!("{}: {}", l.label, l.value))
            .collect();
        assert!(
            shown.contains(&"Rekening: «1010 Bank»".to_owned()),
            "{shown:?}"
        );
        assert!(
            shown.contains(&"Regel 1: 2,00 op «4550 Bankkosten», btw «Geen btw»".to_owned()),
            "{shown:?}"
        );
        assert!(
            shown.contains(
                &"Bankregel: deze boeking verwerkt hem: -2,00 van 06-11-2026 (id 465233844): «BCK*Parkeergarage Dams Groningen»"
                    .to_owned()
            ),
            "{shown:?}"
        );
        // The booking is what the line says: nothing to warn about.
        assert!(!shown.iter().any(|l| l.starts_with("Let op")), "{shown:?}");
    }

    /// The bank line of the live trial, as `import/gridtable` gives it once its rows carry their names.
    fn parkeergarage() -> Bankregel {
        let page = json!({"rowCount": 2, "data": [
            {"id": 464391612u64, "datum": "2026-11-10T08:00:00", "rekening": "NL00BANK0123456789", "mutDatum": "2026-11-03T00:00:00",
             "mutBedrag": -77.58, "mutOmschrijving": "Iets anders", "mutFactuur": "", "grootboekId": 26852133},
            {"id": 465233844u64, "datum": "2026-11-10T08:00:00", "rekening": "NL00BANK0123456789", "mutDatum": "2026-11-06T00:00:00",
             "mutBedrag": -2.0, "mutOmschrijving": " BCK*Parkeergarage Dams Groningen ", "mutFactuur": "", "grootboekId": 26852133}
        ]});
        Bankregel::find(&page, 465233844).unwrap().unwrap()
    }

    fn warnings(built: &Built) -> Vec<String> {
        built
            .lines
            .iter()
            .filter(|l| l.label == "Let op")
            .map(|l| l.value.to_string())
            .collect()
    }

    #[test]
    fn reads_a_bank_line_from_the_grid_and_tells_a_missing_one_from_an_unreadable_one() {
        let line = parkeergarage();
        assert_eq!(
            line,
            Bankregel {
                id: 465233844,
                datum: Some((2026, 11, 6)),
                bedrag: -2.0,
                omschrijving: "BCK*Parkeergarage Dams Groningen".into(),
                grootboek_id: Some(26852133),
            }
        );
        let page = json!({"data": [{"id": 7, "mutBedrag": "veel"}]});
        assert!(Bankregel::find(&page, 8).is_none());
        assert!(
            Bankregel::find(&page, 7)
                .unwrap()
                .unwrap_err()
                .contains("onbekende vorm")
        );
        // Rows that kept their bare values (no column names) have no id to find.
        assert!(Bankregel::find(&json!({"data": [[7, "x"]]}), 7).is_none());
        assert!(Bankregel::find(&json!({}), 7).is_none());
    }

    #[test]
    fn a_bank_line_is_never_booked_unseen_and_never_dropped() {
        let mut args = toevoegen(Soort::GeldUitgegeven);
        args.rekening = Some("1010".into());
        args.regels = Some(vec![regel("4550", 2.0, None)]);
        // Asked to process a line that was not looked up.
        args.bankregel_id = Some(465233844);
        assert!(
            mutatie_nieuw(&args, &books(), None)
                .unwrap_err()
                .contains("niet opgezocht")
        );
        // Another line than the one asked for.
        args.bankregel_id = Some(1);
        assert!(
            mutatie_nieuw(&args, &books(), Some(&parkeergarage()))
                .unwrap_err()
                .contains("niet opgezocht")
        );
        // A line nobody asked for.
        args.bankregel_id = None;
        assert!(
            mutatie_nieuw(&args, &books(), Some(&parkeergarage()))
                .unwrap_err()
                .contains("niet opgezocht")
        );
    }

    #[test]
    fn a_booking_without_its_own_text_takes_the_bank_lines() {
        let mut args = toevoegen(Soort::GeldUitgegeven);
        args.rekening = Some("1010".into());
        args.regels = Some(vec![regel("4550", 2.0, None)]);
        args.bankregel_id = Some(465233844);
        let built = mutatie_nieuw(&args, &books(), Some(&parkeergarage())).unwrap();
        assert_eq!(
            built.body["mutatie"]["omschrijving"],
            "BCK*Parkeergarage Dams Groningen"
        );
        args.omschrijving = Some("  ".into());
        let built = mutatie_nieuw(&args, &books(), Some(&parkeergarage())).unwrap();
        assert_eq!(
            built.body["mutatie"]["omschrijving"],
            "BCK*Parkeergarage Dams Groningen"
        );
    }

    #[test]
    fn the_proposal_says_where_a_booking_is_not_what_the_bank_line_says() {
        let line = parkeergarage();
        let mut args = toevoegen(Soort::GeldUitgegeven);
        args.rekening = Some("1010".into());
        args.bankregel_id = Some(465233844);

        // Split over two lines that add up: fine. Float sums must not raise a false alarm.
        args.regels = Some(vec![regel("4550", 1.1, None), regel("4700", 0.9, None)]);
        assert!(warnings(&mutatie_nieuw(&args, &books(), Some(&line)).unwrap()).is_empty());

        // Another amount.
        args.regels = Some(vec![regel("4550", 1.5, None)]);
        assert_eq!(
            warnings(&mutatie_nieuw(&args, &books(), Some(&line)).unwrap()),
            [
                "het totaal van deze boeking (1,50) is niet het bedrag van de bankregel (2,00): er ontstaat een bankverschil van 0,50"
            ]
        );

        // Money that went out, booked as money that came in.
        let mut wrong_way = toevoegen(Soort::GeldOntvangen);
        wrong_way.rekening = Some("1010".into());
        wrong_way.bankregel_id = Some(465233844);
        wrong_way.regels = Some(vec![regel("8000", 2.0, None)]);
        assert_eq!(
            warnings(&mutatie_nieuw(&wrong_way, &books(), Some(&line)).unwrap()),
            ["de bankregel is een afschrijving, deze boeking is Geld ontvangen"]
        );

        // Booked on another account than the one the statement came from.
        args.regels = Some(vec![regel("4550", 2.0, None)]);
        args.rekening = Some("2000".into());
        assert_eq!(
            warnings(&mutatie_nieuw(&args, &books(), Some(&line)).unwrap()),
            ["de bankregel hoort bij «1010 Bank», deze boeking staat op «2000 Kruisposten»"]
        );

        // Amounts without btw that carry btw: e-Boekhouden does that sum, so EB MCP says it cannot compare.
        args.rekening = Some("1010".into());
        args.bedragen = Some(InEx::Excl);
        args.regels = Some(vec![regel("4700", 3.5, Some("HOOG_INK_21"))]);
        assert_eq!(
            warnings(&mutatie_nieuw(&args, &books(), Some(&line)).unwrap()),
            [
                "wat de btw hier wordt rekent e-Boekhouden uit, dus EB MCP kan het totaal niet naast de bankregel (2,00) leggen"
            ]
        );
        // Where every way of rounding gives the same it can: 1,65 with 21% is 2,00.
        args.regels = Some(vec![regel("4700", 1.65, Some("HOOG_INK_21"))]);
        assert!(warnings(&mutatie_nieuw(&args, &books(), Some(&line)).unwrap()).is_empty());
        // Without btw the excl. amounts are the bank's amounts.
        args.regels = Some(vec![regel("4550", 2.0, None)]);
        assert!(warnings(&mutatie_nieuw(&args, &books(), Some(&line)).unwrap()).is_empty());
    }

    #[test]
    fn a_payment_from_a_bank_line_sends_the_line_and_warns_about_a_difference() {
        // The web app's payment form sends the same importId with the payments (app-mutatie-factuurbetaling,
        // getMutatieModelFromForm) and asks before saving when the open posts do not add up to the line.
        let line = parkeergarage();
        let mut args = toevoegen(Soort::FactuurbetalingVerstuurd);
        args.rekening = Some("1010".into());
        args.bankregel_id = Some(465233844);
        args.betalingen = Some(vec![
            BetalingArg {
                relatie_id: 46484769,
                factuur: "INK-1".into(),
                bedrag: 1.21,
            },
            BetalingArg {
                relatie_id: 46484769,
                factuur: "INK-2".into(),
                bedrag: 0.79,
            },
        ]);
        let built = mutatie_nieuw(&args, &books(), Some(&line)).unwrap();
        assert_eq!(built.body["importId"], 465233844u64);
        assert_eq!(built.body["mutatie"]["soort"], 4);
        assert_eq!(built.body["mutatieRegels"][1]["factuur"], "INK-2");
        assert!(warnings(&built).is_empty(), "{:?}", built.lines);

        args.betalingen = Some(vec![BetalingArg {
            relatie_id: 46484769,
            factuur: "INK-1".into(),
            bedrag: 1.21,
        }]);
        assert_eq!(
            warnings(&mutatie_nieuw(&args, &books(), Some(&line)).unwrap()),
            [
                "het totaal van deze boeking (1,21) is niet het bedrag van de bankregel (2,00): er ontstaat een bankverschil van 0,79"
            ]
        );

        // Money that went out cannot be an invoice payment that came in.
        let mut received = toevoegen(Soort::FactuurbetalingOntvangen);
        received.rekening = Some("1010".into());
        received.bankregel_id = Some(465233844);
        received.betalingen = Some(vec![BetalingArg {
            relatie_id: 46484769,
            factuur: "F00002".into(),
            bedrag: 2.0,
        }]);
        assert_eq!(
            warnings(&mutatie_nieuw(&received, &books(), Some(&line)).unwrap()),
            ["de bankregel is een afschrijving, deze boeking is Factuurbetaling ontvangen"]
        );
    }

    #[test]
    fn an_invoice_mutatie_needs_its_relatie_and_number_and_finds_its_own_account() {
        let mut args = toevoegen(Soort::FactuurOntvangen);
        args.regels = Some(vec![regel("4700", 1.21, Some("HOOG_INK_21"))]);
        assert!(
            mutatie_nieuw(&args, &books(), None)
                .unwrap_err()
                .contains("relatie")
        );
        args.relatie_id = Some(46484769);
        assert!(
            mutatie_nieuw(&args, &books(), None)
                .unwrap_err()
                .contains("factuurnummer")
        );
        args.factuur = Some("INK-1".into());
        args.termijn = Some(30);
        let body = mutatie_nieuw(&args, &books(), None).unwrap().body;
        assert_eq!(
            body["mutatie"],
            json!({"rekening": 26852140, "datum": "2026-11-06", "soort": 1, "inEx": "IN", "omschrijving": "", "relatieId": 46484769, "factuur": "INK-1", "termijn": 30})
        );
        assert_eq!(body["mutatieRegels"][0]["btwCode"], "HOOG_INK_21");
        // Money in or out has no account of its own to fall back on.
        let mut geld = toevoegen(Soort::GeldOntvangen);
        geld.regels = Some(vec![regel("8000", 1.0, None)]);
        assert!(
            mutatie_nieuw(&geld, &books(), None)
                .unwrap_err()
                .contains("rekening")
        );
    }

    #[test]
    fn a_payment_names_the_invoices_it_pays() {
        let mut args = toevoegen(Soort::FactuurbetalingOntvangen);
        args.rekening = Some("1010".into());
        args.betalingen = Some(vec![BetalingArg {
            relatie_id: 46484769,
            factuur: " F00002 ".into(),
            bedrag: 1.21,
        }]);
        let body = mutatie_nieuw(&args, &books(), None).unwrap().body;
        assert_eq!(
            body["mutatie"],
            json!({"rekening": 26852133, "datum": "2026-11-06", "soort": 3, "omschrijving": ""})
        );
        assert_eq!(
            body["mutatieRegels"],
            json!([{"index": 0, "bedrag": 1.21, "btw": 0, "btwCode": "GEEN", "relatieId": 46484769, "factuur": "F00002"}])
        );
        args.regels = Some(vec![regel("8000", 1.0, None)]);
        assert!(
            mutatie_nieuw(&args, &books(), None).is_err(),
            "lines do not belong to a payment"
        );
    }

    #[test]
    fn refuses_what_the_api_would_only_answer_with_a_bare_error() {
        let mut args = toevoegen(Soort::Memoriaal);
        args.rekening = Some("2000".into());
        assert!(
            mutatie_nieuw(&args, &books(), None)
                .unwrap_err()
                .contains("regel")
        );
        args.regels = Some(vec![regel("4900", 0.0, None)]);
        assert!(
            mutatie_nieuw(&args, &books(), None)
                .unwrap_err()
                .contains("nul")
        );
        args.regels = Some(vec![regel("4900", f64::NAN, None)]);
        assert!(mutatie_nieuw(&args, &books(), None).is_err());
        args.regels = Some(vec![regel("4900", 1.0, None)]);
        args.datum = "06-11-2026".into();
        assert!(mutatie_nieuw(&args, &books(), None).is_err());
        args.datum = "2026-11-06".into();
        args.bedragen = Some(InEx::Incl);
        assert_eq!(
            mutatie_nieuw(&args, &books(), None).unwrap().body["mutatie"]["inEx"],
            "EX",
            "memoriaal is always EX"
        );
    }

    #[test]
    fn a_number_that_is_written_another_way_is_the_same_number() {
        let same = |a: &str, b: &str| loose(a).iter().any(|n| loose(b).contains(n));
        for other in [
            "2026-141",
            "2026.0141",
            "20260141",
            "F2026-0141",
            "f 2026 0141",
            "2026\u{2011}0141",
            "2026-0141\u{200b}",
            "\u{ff12}026-0141",
        ] {
            assert!(same("2026-0141", other), "{other}");
        }
        for other in ["2026-0142", "2025-0141", "2026-1041", "141"] {
            assert!(!same("2026-0141", other), "{other}");
        }
        // Each with each, and not only with the one that has all its zeros.
        let one = [
            "2026-0141",
            "2026-141",
            "2026141",
            "20260141",
            "F-2026/141",
            "F2026.0141",
            "INV 2026_141",
        ];
        for (a, b) in one.iter().flat_map(|a| one.map(|b| (*a, b))) {
            assert!(same(a, b), "{a} {b}");
        }
        // A number that itself begins like a year, with and without its zeros, apart and in one.
        let long = ["2026-0020123", "2026-20123", "20260020123", "F2026/020123"];
        for (a, b) in long.iter().flat_map(|a| long.map(|b| (*a, b))) {
            assert!(same(a, b), "{a} {b}");
        }
        assert!(!same("2026-0020123", "2026-0020124") && !same("2026-20123", "2025-20123"));
        // The year behind another group.
        assert!(same("RE2-2026-141", "RE2-20260141") && !same("RE2-2026-141", "RE2-20260142"));
        assert!(!same("20260141", "20260142") && !same("F-2026/141", "F-2026/142"));
        assert!(same("Proforma", "pro forma") && !same("Proforma", "Aanbetaling"));
    }

    /// Two entries that come to nothing are not the same because they are of one day.
    #[test]
    fn a_memoriaal_that_comes_to_nothing_is_no_amount() {
        let body = |bedragen: &[f64]| {
            let rows: Vec<Value> = bedragen.iter().map(|b| json!({"bedrag": b})).collect();
            json!({"mutatie": {"soort": 7, "datum": "2026-12-31", "rekening": 5}, "mutatieRegels": rows})
        };
        assert_eq!(once_only(&body(&[250.0, -250.0])), []);
        assert_eq!(
            once_only(&body(&[250.0]))[0].name,
            "Memoriaal van 250,00 op 31-12-2026"
        );
    }

    /// `GET mutatie/nr/3908/model`, as e-Boekhouden gave it.
    fn model() -> Value {
        json!({
            "folderKoppelId": 3908,
            "mutatie": {"betalingsKenmerk": "", "boekstuk": "", "datum": "2026-11-06T00:00:00", "factuur": "", "inEx": "IN", "nr": 3908,
                        "omschrijving": "Parkeergarage", "rekening": 26852133, "relatieId": 0, "soort": 6, "termijn": 0},
            "mutatieRegels": [{"bedrag": 2, "bedragExclusief": 2, "bedragInclusief": 2, "btw": 0, "btwCode": "GEEN", "index": 0,
                               "kostenplaats": 0, "omschrijving": "Parkeergarage", "tegenRekening": 26852167}]
        })
    }

    fn wijzigen(nr: u64) -> MutatieWijzigenArgs {
        MutatieWijzigenArgs {
            nr,
            soort: None,
            datum: None,
            rekening: None,
            omschrijving: None,
            relatie_id: None,
            factuur: None,
            termijn: None,
            bedragen: None,
            regels: None,
            betalingen: None,
            boekstuk: None,
            account: None,
        }
    }

    #[test]
    fn an_edit_sends_the_whole_mutatie_back_with_only_the_named_change() {
        let mut args = wijzigen(3908);
        assert!(
            mutatie_gewijzigd(&args, &model(), &books(), None)
                .unwrap_err()
                .contains("niets gewijzigd")
        );
        args.omschrijving = Some("Parkeren Groningen".into());
        let built = mutatie_gewijzigd(&args, &model(), &books(), None).unwrap();
        assert_eq!(
            built.body,
            json!({
                "mutatie": {"rekening": 26852133, "datum": "2026-11-06", "soort": 6, "inEx": "IN", "omschrijving": "Parkeren Groningen", "nr": 3908},
                "mutatieRegels": [{"index": 0, "tegenRekening": 26852167, "btwCode": "GEEN", "bedrag": 2.0}],
                "folderKoppelId": 3908
            })
        );
        assert_eq!(built.title, "Mutatie 3908 wijzigen (Geld uitgegeven)");
        // New lines replace the old ones; the rest stays.
        let mut args = wijzigen(3908);
        args.regels = Some(vec![
            regel("4550", 1.5, None),
            regel("4700", 0.5, Some("HOOG_INK_21")),
        ]);
        let body = mutatie_gewijzigd(&args, &model(), &books(), None)
            .unwrap()
            .body;
        assert_eq!(body["mutatie"]["omschrijving"], "Parkeergarage");
        assert_eq!(body["mutatieRegels"].as_array().unwrap().len(), 2);
        assert_eq!(
            body["mutatieRegels"][1],
            json!({"index": 1, "tegenRekening": 26852160, "btwCode": "HOOG_INK_21", "bedrag": 0.5})
        );
        args.betalingen = Some(vec![]);
        assert!(mutatie_gewijzigd(&args, &model(), &books(), None).is_err());
    }

    /// What e-Boekhouden's edit screen sent for mutatie 27 of the test administration on 2026-11-27, and took.
    #[test]
    fn money_spent_becomes_an_invoice_received_under_the_same_number() {
        let mut spent = model();
        spent["mutatieRegels"][0]["btwCode"] = json!("HOOG_INK_21");
        let mut args = wijzigen(3908);
        args.soort = Some(Soort::FactuurOntvangen);
        // e-Boekhouden answers a bare 500 without these; EB MCP says which one is missing.
        assert!(
            mutatie_gewijzigd(&args, &spent, &books(), None)
                .unwrap_err()
                .contains("relatie_id")
        );
        args.relatie_id = Some(46484769);
        assert!(
            mutatie_gewijzigd(&args, &spent, &books(), None)
                .unwrap_err()
                .contains("factuurnummer")
        );
        args.factuur = Some("INK-7".into());
        let built = mutatie_gewijzigd(&args, &spent, &books(), None).unwrap();
        assert_eq!(
            built.body,
            json!({
                "mutatie": {"rekening": 26852140, "datum": "2026-11-06", "soort": 1, "inEx": "IN", "omschrijving": "Parkeergarage",
                            "relatieId": 46484769, "factuur": "INK-7", "termijn": 0, "nr": 3908},
                "mutatieRegels": [{"index": 0, "tegenRekening": 26852167, "btwCode": "HOOG_INK_21", "bedrag": 2.0, "omschrijving": "Parkeergarage"}],
                "folderKoppelId": 3908
            })
        );
        assert_eq!(
            built.title,
            "Mutatie 3908 wijzigen (Geld uitgegeven naar Factuur ontvangen)"
        );
        let shown = |label: &str| -> Vec<&str> {
            built
                .lines
                .iter()
                .filter(|l| l.label == label)
                .map(|l| l.value.as_str())
                .collect()
        };
        assert_eq!(shown("Soort"), ["Factuur ontvangen"]);
        assert_eq!(shown("Soort was"), ["Geld uitgegeven"]);
        assert_eq!(shown("Rekening"), ["«1700 Crediteuren»"]);
        assert_eq!(shown("Rekening was"), ["«1010 Bank»"]);
        // The bank no longer has the payment, and nothing books it again by itself.
        assert!(shown("Let op")[0].starts_with("de boeking gaat van «1010 Bank» af"));
        // The same kind again is no change.
        let mut same = wijzigen(3908);
        same.soort = Some(Soort::GeldUitgegeven);
        assert!(
            mutatie_gewijzigd(&same, &spent, &books(), None)
                .unwrap_err()
                .contains("niets gewijzigd")
        );
        // An invoice is not booked on the bank.
        args.rekening = Some("1010".into());
        assert!(
            mutatie_gewijzigd(&args, &spent, &books(), None)
                .unwrap_err()
                .contains("categorie Crediteuren")
        );
    }

    #[test]
    fn a_changed_kind_takes_the_account_and_btw_codes_that_fit_it() {
        let invoice = json!({
            "mutatie": {"datum": "2026-11-06T00:00:00", "factuur": "INK-7", "inEx": "EX", "nr": 12, "omschrijving": "Papier",
                        "rekening": 26852140, "relatieId": 46484769, "soort": 1, "termijn": 30},
            "mutatieRegels": [{"bedrag": 10, "btw": 0, "btwCode": "HOOG_INK_21", "index": 0, "kostenplaats": 0, "omschrijving": "Papier", "tegenRekening": 26852160}]
        });
        // Back to money spent: the bank has to be named, the relation and invoice number go.
        let mut args = wijzigen(12);
        args.soort = Some(Soort::GeldUitgegeven);
        assert!(
            mutatie_gewijzigd(&args, &invoice, &books(), None)
                .unwrap_err()
                .contains("rekening nodig")
        );
        args.rekening = Some("1010".into());
        let built = mutatie_gewijzigd(&args, &invoice, &books(), None).unwrap();
        assert_eq!(
            built.body["mutatie"],
            json!({"rekening": 26852133, "datum": "2026-11-06", "soort": 6, "inEx": "EX", "omschrijving": "Papier", "nr": 12})
        );
        assert!(built.lines.iter().any(|l| {
            l.label == "Let op"
                && l.value
                    .starts_with("factuur «INK-7» bestaat hierna niet meer")
        }));
        // To a sales invoice: debiteuren, and the purchase code becomes its sales twin.
        let mut args = wijzigen(12);
        args.soort = Some(Soort::FactuurVerstuurd);
        let body = mutatie_gewijzigd(&args, &invoice, &books(), None)
            .unwrap()
            .body;
        assert_eq!(body["mutatie"]["rekening"], 26852134);
        assert_eq!(body["mutatieRegels"][0]["btwCode"], "HOOG_VERK_21");
        // A code without a twin is not guessed.
        let mut sales = invoice.clone();
        sales["mutatie"]["soort"] = json!(2);
        sales["mutatie"]["rekening"] = json!(26852134);
        sales["mutatieRegels"][0]["btwCode"] = json!("LAAG_VERK_9");
        let mut args = wijzigen(12);
        args.soort = Some(Soort::FactuurOntvangen);
        assert!(
            mutatie_gewijzigd(&args, &sales, &books(), None)
                .unwrap_err()
                .contains("LAAG_VERK_9 past niet")
        );
        args.regels = Some(vec![regel("4700", 10.0, Some("HOOG_INK_21"))]);
        assert!(mutatie_gewijzigd(&args, &sales, &books(), None).is_ok());
        // Memoriaal: no btw, always excl.
        let mut args = wijzigen(12);
        args.soort = Some(Soort::Memoriaal);
        let body = mutatie_gewijzigd(&args, &invoice, &books(), None)
            .unwrap()
            .body;
        assert_eq!(body["mutatie"]["inEx"], "EX");
        assert_eq!(body["mutatieRegels"][0]["btwCode"], "GEEN");
    }

    /// The count in the words and the check of what is open take the same two for one invoice.
    #[test]
    fn an_invoice_number_is_one_in_other_capitals_of_the_plain_alphabet_alone() {
        assert!(same_invoice("HE-26-f1", "he-26-F1"));
        for (one, other) in [
            ("MA\u{df}-1", "MASS-1"),
            ("\u{c9}-1", "\u{e9}-1"),
            ("F1", "F1 "),
            ("F-1", "F1"),
        ] {
            assert!(!same_invoice(one, other), "{one} {other}");
        }
        let paid = |numbers: [&str; 2]| {
            numbers.map(|factuur| Betaling {
                relatie_id: 812,
                factuur: factuur.into(),
                bedrag: 10.0,
            })
        };
        let open = |numbers: &[&str]| -> Vec<OpenPost> {
            let post = |factuur: &&str| OpenPost {
                relatie_id: 812,
                factuur: (*factuur).into(),
                open: 15.0,
            };
            numbers.iter().map(post).collect()
        };
        // Twice ten of the fifteen that are open of one invoice does not fit, and ten of each of two does.
        assert!(betalingen_passen(&paid(["F1", "f1"]), &open(&["F1"])).is_err());
        let two = ["MA\u{df}-1", "MASS-1"];
        assert!(betalingen_passen(&paid(two), &open(&two)).is_ok());
        assert!(betalingen_passen(&paid(two), &open(&["MASS-1"])).is_err());
    }

    #[test]
    fn money_spent_becomes_a_payment_and_a_payment_needs_lines_to_become_anything_else() {
        let mut args = wijzigen(3908);
        args.soort = Some(Soort::FactuurbetalingVerstuurd);
        assert!(
            mutatie_gewijzigd(&args, &model(), &books(), None)
                .unwrap_err()
                .contains("betalingen nodig")
        );
        args.betalingen = Some(vec![BetalingArg {
            relatie_id: 46484769,
            factuur: "INK-7".into(),
            bedrag: 2.0,
        }]);
        // The invoices are looked up first; without them nothing goes out.
        assert_eq!(
            betalingen_na_te_kijken(&args, &model()),
            Some((Soort::FactuurbetalingVerstuurd, vec![46484769]))
        );
        let with = |open: Option<&[OpenPost]>| mutatie_gewijzigd(&args, &model(), &books(), open);
        let open = |amount: f64| {
            vec![OpenPost {
                relatie_id: 46484769,
                factuur: "INK-7".into(),
                open: amount,
            }]
        };
        assert!(with(None).unwrap_err().contains("niet opgezocht"));
        assert!(
            with(Some(&[]))
                .unwrap_err()
                .contains("staat niet bij de open posten")
        );
        // e-Boekhouden takes a payment of more than is open without a word; EB MCP does not.
        assert!(
            with(Some(&open(1.5)))
                .unwrap_err()
                .contains("past niet op factuur «INK-7»")
        );
        assert!(with(Some(&open(-2.0))).is_err());
        let part = with(Some(&open(5.0))).unwrap();
        assert!(
            part.lines
                .iter()
                .any(|l| l.label == "Let op" && l.value.ends_with("op factuur «INK-7»")),
            "{:?}",
            part.lines
        );
        let built = with(Some(&open(2.0))).unwrap();
        // The bank account stays, so nothing is left to put right.
        assert!(built.lines.iter().all(|l| l.label != "Let op"));
        let body = built.body;
        assert_eq!(
            body["mutatie"],
            json!({"rekening": 26852133, "datum": "2026-11-06", "soort": 4, "omschrijving": "Parkeergarage", "nr": 3908})
        );
        assert_eq!(
            body["mutatieRegels"],
            json!([{"index": 0, "bedrag": 2.0, "btw": 0, "btwCode": "GEEN", "relatieId": 46484769, "factuur": "INK-7"}])
        );
        let payment = json!({
            "mutatie": {"datum": "2026-11-11T00:00:00", "factuur": "INK-7", "inEx": "EX", "nr": 11, "omschrijving": "Betaling", "rekening": 26852133, "relatieId": 46484769, "soort": 4, "termijn": 0},
            "mutatieRegels": [{"bedrag": 2, "btw": 0, "btwCode": "GEEN", "index": 0, "kostenplaats": 0, "omschrijving": "Betaling",
                               "openPostModel": {"bedrag": 2, "factuurNummer": "INK-7", "relatieId": 46484769}, "tegenRekening": 26852140}]
        });
        let mut args = wijzigen(11);
        args.soort = Some(Soort::GeldUitgegeven);
        assert_eq!(betalingen_na_te_kijken(&args, &payment), None);
        assert!(
            mutatie_gewijzigd(&args, &payment, &books(), None)
                .unwrap_err()
                .contains("regels nodig")
        );
        args.regels = Some(vec![regel("4550", 2.0, None)]);
        let built = mutatie_gewijzigd(&args, &payment, &books(), None).unwrap();
        assert_eq!(
            built.body["mutatie"],
            json!({"rekening": 26852133, "datum": "2026-11-11", "soort": 6, "inEx": "IN", "omschrijving": "Betaling", "nr": 11})
        );
        assert_eq!(
            built.body["mutatieRegels"],
            json!([{"index": 0, "tegenRekening": 26852167, "btwCode": "GEEN", "bedrag": 2.0}])
        );
        assert!(
            built
                .lines
                .iter()
                .any(|l| l.label == "Let op" && l.value.contains("staan hierna weer open"))
        );
        // Between the two kinds of payment the invoices are named anew.
        let mut args = wijzigen(11);
        args.soort = Some(Soort::FactuurbetalingOntvangen);
        assert!(
            mutatie_gewijzigd(&args, &payment, &books(), None)
                .unwrap_err()
                .contains("betalingen nodig")
        );
    }

    #[test]
    fn a_line_with_an_unknown_key_is_refused() {
        let line = json!({"tegenrekening": "4550", "bedrag": 2, "btw": "HOOG_INK_21"});
        let error = serde_json::from_value::<RegelArg>(line)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("unknown field `btw`") && error.contains("btw_code"),
            "{error}"
        );
        let payment = json!({"relatie_id": 1, "factuur": "F1", "bedrag": 2, "nummer": "F1"});
        assert!(serde_json::from_value::<BetalingArg>(payment).is_err());
    }

    #[test]
    fn an_edited_payment_keeps_the_invoices_it_paid() {
        let payment = json!({
            "mutatie": {"datum": "2026-11-11T00:00:00", "factuur": "F00002", "inEx": "EX", "nr": 11, "omschrijving": "Betaling", "rekening": 26852133, "relatieId": 46484769, "soort": 3, "termijn": 0},
            "mutatieRegels": [{"bedrag": 1.21, "btw": 0, "btwCode": "GEEN", "index": 0, "kostenplaats": 0, "omschrijving": "Betaling",
                               "openPostModel": {"bedrag": 1.21, "factuurNummer": "F00002", "relatieId": 46484769}, "tegenRekening": 26852134}]
        });
        let mut args = wijzigen(11);
        args.datum = Some("2026-11-12".into());
        let body = mutatie_gewijzigd(&args, &payment, &books(), None)
            .unwrap()
            .body;
        assert_eq!(
            body["mutatie"],
            json!({"rekening": 26852133, "datum": "2026-11-12", "soort": 3, "omschrijving": "Betaling", "nr": 11})
        );
        assert_eq!(
            body["mutatieRegels"],
            json!([{"index": 0, "bedrag": 1.21, "btw": 0, "btwCode": "GEEN", "relatieId": 46484769, "factuur": "F00002"}])
        );
        // An opening balance is not one of the seven kinds.
        let opening = json!({"mutatie": {"soort": 0}, "mutatieRegels": []});
        assert!(mutatie_gewijzigd(&wijzigen(1), &opening, &books(), None).is_err());
    }

    fn context() -> FactuurContext {
        FactuurContext {
            volgend_nummer: "F00003".into(),
            sjabloon_id: 878203,
            verwerken: true,
            vandaag: (2026, 11, 11),
        }
    }

    fn factuurregel() -> FactuurRegelArg {
        FactuurRegelArg {
            aantal: None,
            omschrijving: "Advies".into(),
            prijs: 1.0,
            btw_code: "LAAG_VERK_9".into(),
            tegenrekening: "0130".into(),
            code: None,
            artikel_id: None,
            eenheid_id: None,
        }
    }

    #[test]
    fn makes_an_invoice_as_e_boekhoudens_form_does() {
        let args = FactuurToevoegenArgs {
            relatie_id: 46484769,
            datum: None,
            nummer: None,
            termijn: None,
            bedragen: None,
            regels: vec![factuurregel()],
            factuurtekst: None,
            kenmerk: None,
            direct_boeken: None,
            sjabloon_id: None,
            account: None,
        };
        let built = factuur_nieuw(&args, &context(), &books(), None).unwrap();
        // The body the web form posted to factuur/model for F00003.
        assert_eq!(
            built.body,
            json!({
                "factuur": {"relatieId": 46484769, "nummer": "F00003", "inEx": "EX", "datum": {"day": 11, "month": 11, "year": 2026}, "termijn": 0,
                            "sjabloonId": 878203, "emailSjabloonId": null, "type": "N", "btwLaag": 0, "btwHoog": 0, "totaal": 0},
                "factuurItems": {"insert": [{"id": -1, "factuurId": 0, "aantal": 1.0, "omschrijving": "Advies", "prijs": null, "btw": "LAAG_VERK_9",
                                             "grootboekId": 26852146, "prijsExcl": 1.0, "prijsIncl": 1.09, "kortingIsPerc": true, "volgorde": 0}],
                                 "update": [], "delete": []},
                "verwerk": {"grootboekrekeningId": 26852134}
            })
        );
        assert_eq!(built.title, "Factuur «F00003» toevoegen");
        // Incl prices: the excl price is derived.
        let mut incl = args;
        incl.bedragen = Some(InEx::Incl);
        incl.direct_boeken = Some(false);
        incl.regels[0].prijs = 1.09;
        let body = factuur_nieuw(&incl, &context(), &books(), None)
            .unwrap()
            .body;
        assert_eq!(body["factuurItems"]["insert"][0]["prijsExcl"], 1.0);
        assert_eq!(body["factuurItems"]["insert"][0]["prijsIncl"], 1.09);
        assert!(body.get("verwerk").is_none());
        incl.regels[0].btw_code = "HOOG_INK_21".into();
        assert!(
            factuur_nieuw(&incl, &context(), &books(), None)
                .unwrap_err()
                .contains("inkoop")
        );
        incl.regels[0].btw_code = "AFW_VERK".into();
        assert!(factuur_nieuw(&incl, &context(), &books(), None).is_err());
        incl.regels.clear();
        assert!(factuur_nieuw(&incl, &context(), &books(), None).is_err());
    }

    fn factuur_now() -> (Value, Value) {
        (
            json!({"id": 73391389, "relatieId": 46484769, "nummer": "F00003", "inEx": "EX", "datum": {"day": 11, "month": 11, "year": 2026},
                   "termijn": 0, "sjabloonId": 878203, "type": "N", "factuurtekst": "", "kenmerk": "", "totaal": 1.09}),
            json!([{"id": 148611205, "aantal": 1, "btw": "LAAG_VERK_9", "code": "", "eenheidId": 0, "grootboekId": 26852146,
                    "kortingIsPerc": true, "omschrijving": "Advies", "prijsExcl": 1, "prijsIncl": 1.09, "volgorde": "0"}]),
        )
    }

    #[test]
    fn an_invoice_edit_keeps_what_it_does_not_name() {
        let (now, items) = factuur_now();
        let mut args = FactuurWijzigenArgs {
            id: 73391389,
            datum: None,
            nummer: None,
            termijn: None,
            factuurtekst: None,
            kenmerk: None,
            bedragen: None,
            regels: None,
            regels_toevoegen: None,
            regels_wijzigen: None,
            regels_verwijderen: None,
            sjabloon_id: None,
            account: None,
        };
        assert!(
            factuur_gewijzigd(&args, &now, &items, &books(), None).is_err(),
            "nothing to change"
        );
        args.factuurtekst = Some("Bedankt".into());
        let body = factuur_gewijzigd(&args, &now, &items, &books(), None)
            .unwrap()
            .body;
        assert_eq!(body["factuur"]["id"], 73391389);
        assert_eq!(body["factuur"]["nummer"], "F00003");
        assert_eq!(
            body["factuur"]["datum"],
            json!({"day": 11, "month": 11, "year": 2026})
        );
        assert_eq!(body["factuur"]["factuurtekst"], "Bedankt");
        assert_eq!(
            body["factuurItems"],
            json!({"insert": [], "update": [], "delete": []})
        );
        assert!(body.get("updateRelated").is_none());
        // A new number takes its mutatie along; new lines replace the old ones.
        args.nummer = Some("F00009".into());
        args.regels = Some(vec![factuurregel()]);
        let body = factuur_gewijzigd(&args, &now, &items, &books(), None)
            .unwrap()
            .body;
        assert_eq!(
            body["updateRelated"],
            json!({"oldFactuurNummer": "F00003", "factuurNummer": "F00009", "oldRelatieId": 46484769, "relatieId": 46484769})
        );
        assert_eq!(body["factuurItems"]["delete"], json!([148611205]));
        assert_eq!(body["factuurItems"]["insert"].as_array().unwrap().len(), 1);
    }

    fn sjablonen() -> Value {
        json!({"data": [
            {"id": 878203, "naam": "Factuursjabloon", "inactief": false, "type": "E"},
            {"id": 900001, "naam": "Engels", "inactief": false, "type": "E"},
            {"id": 900002, "naam": "Oud", "inactief": true, "type": "A"}
        ]})
    }

    #[test]
    fn an_invoice_takes_the_layout_template_it_is_given() {
        let mut args = FactuurToevoegenArgs {
            relatie_id: 46484769,
            datum: None,
            nummer: None,
            termijn: None,
            bedragen: None,
            regels: vec![factuurregel()],
            factuurtekst: None,
            kenmerk: None,
            direct_boeken: None,
            sjabloon_id: Some(900001),
            account: None,
        };
        let built = factuur_nieuw(&args, &context(), &books(), Some(&sjablonen())).unwrap();
        assert_eq!(built.body["factuur"]["sjabloonId"], 900001);
        assert!(
            built
                .lines
                .iter()
                .any(|l| l.label == "Factuursjabloon" && l.value == "«Engels»"),
            "{:?}",
            built.lines
        );
        // Unknown, inactive, or not read: refused before anything is asked.
        args.sjabloon_id = Some(5);
        let unknown = factuur_nieuw(&args, &context(), &books(), Some(&sjablonen())).unwrap_err();
        assert!(
            unknown.contains("Geen factuursjabloon met id 5")
                && unknown.contains("«Factuursjabloon» (878203), «Engels» (900001)")
                && !unknown.contains("Oud"),
            "{unknown}"
        );
        args.sjabloon_id = Some(900002);
        assert!(
            factuur_nieuw(&args, &context(), &books(), Some(&sjablonen()))
                .unwrap_err()
                .contains("inactief")
        );
        args.sjabloon_id = Some(900001);
        assert!(factuur_nieuw(&args, &context(), &books(), None).is_err());
        // Without one the administration's own stays, and no line is added.
        args.sjabloon_id = None;
        let built = factuur_nieuw(&args, &context(), &books(), None).unwrap();
        assert_eq!(built.body["factuur"]["sjabloonId"], 878203);
        assert!(!built.lines.iter().any(|l| l.label == "Factuursjabloon"));
        // Plain arrays are read too.
        assert_eq!(
            factuur_sjabloon(878203, Some(&sjablonen()["data"])),
            Ok((878203, "Factuursjabloon".to_owned()))
        );
    }

    #[test]
    fn an_invoice_edit_shows_the_old_and_the_new_template() {
        let (now, items) = factuur_now();
        let mut args = FactuurWijzigenArgs {
            id: 73391389,
            datum: None,
            nummer: None,
            termijn: None,
            factuurtekst: None,
            kenmerk: None,
            bedragen: None,
            regels: None,
            regels_toevoegen: None,
            regels_wijzigen: None,
            regels_verwijderen: None,
            sjabloon_id: Some(900001),
            account: None,
        };
        let built = factuur_gewijzigd(&args, &now, &items, &books(), Some(&sjablonen())).unwrap();
        assert_eq!(built.body["factuur"]["sjabloonId"], 900001);
        assert!(
            built
                .lines
                .iter()
                .any(|l| l.label == "Factuursjabloon wordt"
                    && l.value == "«Engels» (was «Factuursjabloon»)"),
            "{:?}",
            built.lines
        );
        // From an inactive template to an active one: the old one is named.
        let mut oud = now.clone();
        oud["sjabloonId"] = json!(900002);
        let built = factuur_gewijzigd(&args, &oud, &items, &books(), Some(&sjablonen())).unwrap();
        assert!(
            built
                .lines
                .iter()
                .any(|l| l.label == "Factuursjabloon wordt" && l.value == "«Engels» (was «Oud»)"),
            "{:?}",
            built.lines
        );
        // Naming the inactive template the invoice has already is allowed, and is no change.
        args.sjabloon_id = Some(900002);
        args.kenmerk = Some("K1".into());
        let built = factuur_gewijzigd(&args, &oud, &items, &books(), Some(&sjablonen())).unwrap();
        assert_eq!(built.body["factuur"]["sjabloonId"], 900002);
        assert!(
            !built
                .lines
                .iter()
                .any(|l| l.label.starts_with("Factuursjabloon"))
        );
        args.kenmerk = None;
        // The template it has already is no change.
        args.sjabloon_id = Some(878203);
        assert!(
            factuur_gewijzigd(&args, &now, &items, &books(), Some(&sjablonen()))
                .unwrap_err()
                .contains("niets gewijzigd")
        );
        args.sjabloon_id = Some(900002);
        assert!(
            factuur_gewijzigd(&args, &now, &items, &books(), Some(&sjablonen()))
                .unwrap_err()
                .contains("inactief")
        );
    }

    #[test]
    fn a_credit_invoice_mirrors_the_original() {
        let (now, items) = factuur_now();
        let args = FactuurCreditArgs {
            id: 73391389,
            datum: None,
            nummer: Some("F00004".into()),
            account: None,
        };
        let built = factuur_credit(&args, &now, &items, &context(), &books()).unwrap();
        let item = &built.body["factuurItems"]["insert"][0];
        assert_eq!(item["aantal"], -1.0);
        assert_eq!(item["omschrijving"], "Advies- Creditering -");
        assert_eq!(item["prijsExcl"], 1);
        assert_eq!(item["btw"], "LAAG_VERK_9");
        assert_eq!(built.body["factuur"]["nummer"], "F00004");
        assert!(
            built.body["factuur"].get("id").is_none(),
            "a new invoice, not an edit"
        );
        assert_eq!(
            built.body["verwerk"],
            json!({"grootboekrekeningId": 26852134})
        );
        assert!(
            built
                .lines
                .iter()
                .any(|l| l.label == "Totaal incl. btw" && l.value == "-1,09, op de afronding na"),
            "{:?}",
            built.lines
        );
        assert!(factuur_credit(&args, &now, &json!([]), &context(), &books()).is_err());
    }

    #[test]
    fn makes_a_subscription_as_e_boekhoudens_form_does() {
        let args = AbonnementToevoegenArgs {
            relatie_id: 46484769,
            naam: " Onderhoud ".into(),
            per: Per::Maand,
            termijn: 14,
            start: None,
            prolongatie: None,
            bedragen: None,
            regels: vec![factuurregel()],
            kenmerk: None,
            niet_factureren: None,
            email_sjabloon_id: None,
            automatisch: None,
            opmerking: None,
            account: None,
        };
        let built = abonnement_nieuw(&args, 878203, None, (2026, 11, 11), &books()).unwrap();
        assert_eq!(
            built.body["factuur"],
            json!({"relatieId": 46484769, "nummer": "Onderhoud", "sjabloonId": 878203, "versturenViaPeppol": false, "inEx": "EX", "type": "E",
                   "termijn": 14, "btwLaag": 0, "btwHoog": 0, "totaal": 0, "factOm1": "Factuur: [FACTUUR]",
                   "factOm2": "Periode: [START] t/m [EIND]", "autoVerwerkMethod": null})
        );
        assert_eq!(
            built.body["factuurExtra"],
            json!({"startDatum": {"day": 11, "month": 11, "year": 2026}, "expiratieDatum": {"day": 11, "month": 11, "year": 2026}, "per": "M"})
        );
        let mut early = args;
        early.start = Some("2026-12-01".into());
        early.prolongatie = Some("2026-11-01".into());
        assert!(abonnement_nieuw(&early, 878203, None, (2026, 11, 11), &books()).is_err());
    }

    #[test]
    fn a_subscription_edit_sends_its_dates_and_frequency_back() {
        let now = json!({"id": 73391447, "relatieId": 46484769, "nummer": "Onderhoud", "inEx": "EX", "termijn": 14, "sjabloonId": 878203,
                         "factOm1": "Factuur: [FACTUUR]", "factOm2": "Periode: [START] t/m [EIND]", "geenFactuur": false});
        let extra = json!({"id": 5360036, "startDatum": {"year": 2026, "month": 11, "day": 11}, "expiratieDatum": {"year": 2026, "month": 12, "day": 11}, "per": "M"});
        let mut args = AbonnementWijzigenArgs {
            id: 73391447,
            naam: None,
            per: Some(Per::Kwartaal),
            termijn: Some(30),
            start: None,
            prolongatie: None,
            kenmerk: None,
            niet_factureren: None,
            email_sjabloon_id: None,
            automatisch: None,
            opmerking: None,
            bedragen: None,
            regels: None,
            regels_toevoegen: None,
            regels_wijzigen: None,
            regels_verwijderen: None,
            account: None,
        };
        let body = abonnement_gewijzigd(&args, &now, &extra, &json!([]), None, &books())
            .unwrap()
            .body;
        assert_eq!(body["factuur"]["id"], 73391447);
        assert_eq!(body["factuur"]["type"], "E");
        assert_eq!(body["factuur"]["termijn"], 30);
        assert_eq!(body["factuur"]["factOm2"], "Periode: [START] t/m [EIND]");
        assert_eq!(
            body["factuurExtra"],
            json!({"opmerking": "", "startDatum": {"day": 11, "month": 11, "year": 2026}, "expiratieDatum": {"day": 11, "month": 12, "year": 2026}, "per": "K"})
        );
        args.prolongatie = Some("2026-10-01".into());
        assert!(abonnement_gewijzigd(&args, &now, &extra, &json!([]), None, &books()).is_err());
    }

    #[test]
    fn only_turning_automatic_invoicing_on_makes_e_boekhouden_mail_by_itself() {
        let off = json!({"autoVerwerk": false});
        let on = json!({"autoVerwerk": true});
        // A new subscription, and one that did not have it or does not say.
        assert!(abonnement_gaat_zelf_mailen(Some(true), None));
        assert!(abonnement_gaat_zelf_mailen(Some(true), Some(&off)));
        assert!(abonnement_gaat_zelf_mailen(Some(true), Some(&json!({}))));
        // Already on, turned off, or not named: nothing new goes out.
        assert!(!abonnement_gaat_zelf_mailen(Some(true), Some(&on)));
        assert!(!abonnement_gaat_zelf_mailen(Some(false), Some(&on)));
        assert!(!abonnement_gaat_zelf_mailen(Some(false), None));
        assert!(!abonnement_gaat_zelf_mailen(None, Some(&on)));
        assert!(!abonnement_gaat_zelf_mailen(None, None));
        // What approval then makes of it: a change that never goes without the user's yes.
        for tool in ["abonnement_toevoegen", "abonnement_wijzigen"] {
            assert_eq!(
                crate::accounts::Kind::of(tool, true),
                crate::accounts::Kind::Heavy
            );
            assert_eq!(
                crate::accounts::Kind::Heavy.most(),
                crate::accounts::Level::Ask
            );
        }
    }

    #[test]
    fn a_new_subscription_gets_its_mail_template_automatic_invoicing_and_note() {
        let mut args = AbonnementToevoegenArgs {
            relatie_id: 75062335,
            naam: "Verbleif Ultimate: Duinrell (O-59)".into(),
            per: Per::Jaar,
            termijn: 14,
            start: Some("2026-11-18".into()),
            prolongatie: None,
            bedragen: None,
            regels: vec![factuurregel()],
            kenmerk: Some("O-59".into()),
            niet_factureren: None,
            email_sjabloon_id: Some(1028438),
            automatisch: Some(true),
            opmerking: Some(" Conform getekende offerte O-59. ".into()),
            account: None,
        };
        let built = abonnement_nieuw(
            &args,
            1301520,
            Some("Verbleif-Factuur-2024"),
            (2026, 12, 3),
            &books(),
        )
        .unwrap();
        // As e-Boekhouden's form sends them (PUT abonnement/model, recorded 3 Dec 2026).
        let factuur = &built.body["factuur"];
        assert_eq!(factuur["emailSjabloonId"], 1028438);
        assert_eq!(factuur["autoVerwerk"], true);
        assert_eq!(factuur["autoVerwerkMethod"], 0);
        assert_eq!(
            built.body["factuurExtra"]["opmerking"],
            "Conform getekende offerte O-59."
        );
        let shown: Vec<String> = built
            .lines
            .iter()
            .map(|l| format!("{}: {}", l.label, l.value))
            .collect();
        assert!(
            shown.contains(&"E-mailsjabloon: «Verbleif-Factuur-2024 (1028438)»".to_owned()),
            "{shown:?}"
        );
        assert!(
            shown.contains(&"Automatisch factureren, verwerken en versturen: aan".to_owned()),
            "{shown:?}"
        );

        args.email_sjabloon_id = None;
        let refused = abonnement_nieuw(&args, 1301520, None, (2026, 12, 3), &books()).unwrap_err();
        assert!(refused.contains("e-mailsjabloon"), "{refused}");
    }

    #[test]
    fn a_subscription_edit_keeps_its_note() {
        let (now, mut extra, items) = abonnement_now();
        extra["opmerking"] = json!("Conform getekende offerte O-17.");
        let mut args = abonnement_edit();
        args.termijn = Some(14);
        let built = abonnement_gewijzigd(&args, &now, &extra, &items, None, &books()).unwrap();
        assert_eq!(
            built.body["factuurExtra"]["opmerking"],
            "Conform getekende offerte O-17."
        );

        args.opmerking = Some(String::new());
        let built = abonnement_gewijzigd(&args, &now, &extra, &items, None, &books()).unwrap();
        assert_eq!(built.body["factuurExtra"]["opmerking"], "");
    }

    #[test]
    fn a_subscription_edit_sets_mail_template_and_automatic_invoicing() {
        let (mut now, extra, items) = abonnement_now();
        now["emailSjabloonId"] = Value::Null;
        now["autoVerwerk"] = json!(false);
        now["autoVerwerkMethod"] = Value::Null;
        let mut args = abonnement_edit();
        args.automatisch = Some(true);
        let refused =
            abonnement_gewijzigd(&args, &now, &extra, &items, None, &books()).unwrap_err();
        assert!(refused.contains("e-mailsjabloon"), "{refused}");

        args.email_sjabloon_id = Some(1028438);
        args.opmerking = Some("Jaarabonnement".into());
        let built = abonnement_gewijzigd(
            &args,
            &now,
            &extra,
            &items,
            Some("Verbleif-Factuur-2024"),
            &books(),
        )
        .unwrap();
        let factuur = &built.body["factuur"];
        assert_eq!(factuur["emailSjabloonId"], 1028438);
        assert_eq!(factuur["autoVerwerk"], true);
        assert_eq!(factuur["autoVerwerkMethod"], 0);
        assert_eq!(
            built.body["factuurItems"],
            json!({"insert": [], "update": [], "delete": []})
        );
        assert_eq!(built.body["factuurExtra"]["opmerking"], "Jaarabonnement");
        let shown: Vec<String> = built
            .lines
            .iter()
            .map(|l| format!("{}: {}", l.label, l.value))
            .collect();
        assert!(
            shown.contains(&"E-mailsjabloon wordt: «Verbleif-Factuur-2024 (1028438)»".to_owned()),
            "{shown:?}"
        );
        assert!(
            shown.contains(&"Opmerking wordt: «Jaarabonnement»".to_owned()),
            "{shown:?}"
        );

        // A template cannot go while automatic invoicing stays on; switching both off is fine.
        let (now, extra, items) = abonnement_now();
        let mut args = abonnement_edit();
        args.email_sjabloon_id = Some(0);
        assert!(abonnement_gewijzigd(&args, &now, &extra, &items, None, &books()).is_err());
        args.automatisch = Some(false);
        let built = abonnement_gewijzigd(&args, &now, &extra, &items, None, &books()).unwrap();
        assert_eq!(built.body["factuur"]["emailSjabloonId"], Value::Null);
        assert_eq!(built.body["factuur"]["autoVerwerk"], false);
    }

    /// The subscription of the report that led to this: lines with an artikel and eenheid, one with aantal 0.
    fn abonnement_now() -> (Value, Value, Value) {
        let regel = |id: u64, aantal: f64, park: &str, volgorde: &str| {
            json!({"aantal": aantal, "administratieId": 789004, "artikelId": 17855291, "btw": "LAAG_VERK_9", "code": "verbleif-pro",
                   "eenheidId": 2552113, "enkelvoud": "stuk", "factuurId": 0, "grootboekId": 26852146, "id": id, "kortingIsPerc": true,
                   "kostenplaatsId": 0, "meervoud": "stuks", "omschrijving": format!("Verbleif Pro ({park})"), "prijsExcl": 5.0,
                   "prijsIncl": 5.45, "volgorde": volgorde})
        };
        (
            json!({"id": 56510916, "relatieId": 58629769, "nummer": "Pro Europarcs", "inEx": "EX", "termijn": 30, "sjabloonId": 1301520,
                   "emailSjabloonId": 1028438, "autoVerwerk": true, "autoVerwerkMethod": 0, "emailen": false, "tenNameVan": "Europarcs B.V.",
                   "plaats": "Amersfoort", "machtigingSoort": "", "machtigingId": "", "machtigingDatum": {"day": 1, "month": 4, "year": 2025},
                   "machtigingFirst": false, "factOm1": "Factuur: [FACTUUR]", "geenFactuur": false, "totaal": 6470.18}),
            json!({"id": 4620220, "startDatum": {"year": 2025, "month": 4, "day": 1}, "expiratieDatum": {"year": 2026, "month": 12, "day": 1}, "per": "M"}),
            json!([
                regel(11, 17.0, "De Hooge Veluwe", "0"),
                regel(12, 0.0, "Koningshof", "1"),
                regel(13, 24.0, "De Zanding", "2")
            ]),
        )
    }

    fn abonnement_edit() -> AbonnementWijzigenArgs {
        AbonnementWijzigenArgs {
            id: 56510916,
            naam: None,
            per: None,
            termijn: None,
            start: None,
            prolongatie: None,
            kenmerk: None,
            niet_factureren: None,
            email_sjabloon_id: None,
            automatisch: None,
            opmerking: None,
            bedragen: None,
            regels: None,
            regels_toevoegen: None,
            regels_wijzigen: None,
            regels_verwijderen: None,
            account: None,
        }
    }

    #[test]
    fn a_line_is_added_to_a_subscription_and_the_others_are_not_touched() {
        let (now, extra, items) = abonnement_now();
        let mut args = abonnement_edit();
        args.regels_toevoegen = Some(vec![FactuurRegelArg {
            aantal: Some(9.0),
            omschrijving: "Verbleif Pro (Kagerplassen)".into(),
            prijs: 5.0,
            btw_code: "LAAG_VERK_9".into(),
            tegenrekening: "8000".into(),
            code: Some("verbleif-pro".into()),
            artikel_id: Some(17855291),
            eenheid_id: Some(2552113),
        }]);
        let built = abonnement_gewijzigd(&args, &now, &extra, &items, None, &books()).unwrap();
        let changes = &built.body["factuurItems"];
        assert_eq!(changes["update"], json!([]));
        assert_eq!(changes["delete"], json!([]));
        assert_eq!(
            changes["insert"],
            json!([{"id": -1, "factuurId": 0, "aantal": 9.0, "omschrijving": "Verbleif Pro (Kagerplassen)", "prijs": null,
                    "btw": "LAAG_VERK_9", "grootboekId": 26852143, "prijsExcl": 5.0, "prijsIncl": 5.45, "kortingIsPerc": true,
                    "volgorde": 3, "code": "verbleif-pro", "artikelId": 17855291, "eenheidId": 2552113}])
        );
        // The subscription goes back with what e-Boekhouden's form sends too, its e-mail template first of all.
        let factuur = &built.body["factuur"];
        assert_eq!(factuur["emailSjabloonId"], 1028438);
        assert_eq!(factuur["autoVerwerkMethod"], 0);
        assert_eq!(factuur["tenNameVan"], "Europarcs B.V.");
        assert_eq!(factuur["inEx"], "EX");
        let shown: Vec<String> = built
            .lines
            .iter()
            .map(|l| format!("{}: {}", l.label, l.value))
            .collect();
        assert!(
            shown.iter().any(
                |l| l.starts_with("Regel 4 komt erbij: 9 x voor 5,00 per stuk")
                    && l.ends_with("«Verbleif Pro (Kagerplassen)»")
            ),
            "{shown:?}"
        );
        assert!(
            shown.iter().filter(|l| l.contains(" blijft: ")).count() == 3
                && shown
                    .iter()
                    .any(|l| l.contains("24 x ") && l.ends_with("«Verbleif Pro (De Zanding)»")),
            "{shown:?}"
        );
    }

    #[test]
    fn lines_are_changed_and_removed_by_their_id() {
        let (now, extra, items) = abonnement_now();
        let change = |id: u64| FactuurRegelWijzigArg {
            id,
            aantal: None,
            omschrijving: None,
            prijs: None,
            btw_code: None,
            tegenrekening: None,
            code: None,
            artikel_id: None,
            eenheid_id: None,
        };
        let mut args = abonnement_edit();
        args.regels_wijzigen = Some(vec![
            FactuurRegelWijzigArg {
                aantal: Some(0.0),
                ..change(11)
            },
            FactuurRegelWijzigArg {
                prijs: Some(6.0),
                ..change(12)
            },
        ]);
        args.regels_verwijderen = Some(vec![13]);
        let built = abonnement_gewijzigd(&args, &now, &extra, &items, None, &books()).unwrap();
        let changes = &built.body["factuurItems"];
        assert_eq!(changes["insert"], json!([]));
        assert_eq!(changes["delete"], json!([13]));
        // A changed line goes back whole, as it was read, with only the named field anew.
        let mut first = items[0].clone();
        first["aantal"] = json!(0.0);
        let mut second = items[1].clone();
        second["prijsExcl"] = json!(6.0);
        second["prijsIncl"] = json!(6.54);
        assert_eq!(changes["update"], json!([first, second]));
        assert_eq!(changes["update"][0]["artikelId"], 17855291);
        assert_eq!(changes["update"][0]["volgorde"], "0");

        // What cannot be meant is refused before anything goes out.
        let refused = |edit: &dyn Fn(&mut AbonnementWijzigenArgs)| {
            let mut args = abonnement_edit();
            edit(&mut args);
            abonnement_gewijzigd(&args, &now, &extra, &items, None, &books()).unwrap_err()
        };
        assert!(
            refused(&|a| a.regels_verwijderen = Some(vec![99])).contains("geen regel met id 99")
        );
        assert!(
            refused(&|a| a.regels_wijzigen = Some(vec![change(11)]))
                .contains("niets dat anders moet")
        );
        assert!(
            refused(&|a| {
                a.regels_verwijderen = Some(vec![11]);
                a.regels_wijzigen = Some(vec![FactuurRegelWijzigArg {
                    aantal: Some(2.0),
                    ..change(11)
                }]);
            })
            .contains("twee keer")
        );
        assert!(
            refused(&|a| a.regels_verwijderen = Some(vec![11, 12, 13]))
                .contains("minstens één regel")
        );
        assert!(
            refused(&|a| {
                a.regels = Some(vec![factuurregel()]);
                a.regels_verwijderen = Some(vec![11]);
            })
            .contains("niet allebei")
        );
        assert!(refused(&|a| a.bedragen = Some(InEx::Incl)).contains("alleen samen met regels"));
    }

    #[test]
    fn a_subscription_takes_a_line_with_aantal_zero_and_an_invoice_does_not() {
        let (now, extra, items) = abonnement_now();
        let mut zero = factuurregel();
        zero.aantal = Some(0.0);
        let mut args = abonnement_edit();
        args.regels = Some(vec![zero.clone()]);
        let built = abonnement_gewijzigd(&args, &now, &extra, &items, None, &books()).unwrap();
        assert_eq!(built.body["factuurItems"]["insert"][0]["aantal"], 0.0);
        assert_eq!(built.body["factuurItems"]["delete"], json!([11, 12, 13]));

        let (now, items) = factuur_now();
        let mut args = FactuurWijzigenArgs {
            id: 73391389,
            datum: None,
            nummer: None,
            termijn: None,
            factuurtekst: None,
            kenmerk: None,
            bedragen: None,
            regels: None,
            regels_toevoegen: Some(vec![zero]),
            regels_wijzigen: None,
            regels_verwijderen: None,
            sjabloon_id: None,
            account: None,
        };
        assert!(
            factuur_gewijzigd(&args, &now, &items, &books(), None)
                .unwrap_err()
                .contains("geen geldig getal")
        );
        // An invoice takes a new line the same way; its place follows the line it has.
        args.regels_toevoegen = Some(vec![factuurregel()]);
        let body = factuur_gewijzigd(&args, &now, &items, &books(), None)
            .unwrap()
            .body;
        assert_eq!(body["factuurItems"]["insert"][0]["volgorde"], 1);
        assert_eq!(body["factuurItems"]["delete"], json!([]));
    }

    #[test]
    fn invoicing_subscriptions_names_each_it_takes() {
        let args = AbonnementenFacturerenArgs {
            venster: None,
            factuurdatum: Some("2026-11-11".into()),
            direct_boeken: None,
            account: None,
        };
        let list = |dates: &[&str]| {
            Value::Array(
                dates
                    .iter()
                    .enumerate()
                    .map(|(n, date)| json!({"id": n, "nummer": format!("Hosting {n}"), "relatie": format!("De Eik {n}"), "relatieId": 900 + n,
                        "bedragExcl": 12.5 + n as f64, "bedragIncl": 15.25 + n as f64, "totaal": 15.25 + n as f64, "startDatum": "2025-01-01T00:00:00",
                        "expiratieDatum": format!("{date}T00:00:00"), "eindDatum": null, "per": "Jaar", "perMonth": 1.04, "emailen": 0,
                        "geenFactuur": 0, "incasso": 0, "printen": 0}))
                    .collect(),
            )
        };
        let vandaag = (2026, 11, 12);
        let dates = ["2026-12-01", "2026-11-01", "2026-11-11", "2026-10-01"];
        let taken = abonnementen_van(&args, 3, &list(&dates), vandaag).unwrap();
        let regel = |n: u64| json!([{"omschrijving": format!("Hosting van site {n}"), "aantal": 1, "prijsExcl": 13.5, "korting": 10}, {"omschrijving": "Domein", "aantal": 2, "prijsExcl": 1}]);
        let whole: Vec<WholeAbonnement> = (1..=3)
            .map(|n| WholeAbonnement {
                abonnement: json!({"autoVerwerk": n == 1, "rekening": if n == 3 { "NL02 ABNA 0123 4567 89" } else { "" }}),
                sjabloon: (n != 3).then(|| json!({"cc": "", "bcc": if n == 1 { "archief@elders.example" } else { "" }})),
                items: regel(n),
                relatie: Gezien::Daar(json!({"iban": if n == 2 { "" } else { "NL91ABNA0417164300" }, "email": "info@deeik.example", "emailFactuur": if n == 1 { "facturen@deeik.example" } else { "" }})),
            })
            .collect();
        let mut collects = taken.clone();
        collects[1]["incasso"] = json!(1);
        collects[2]["incasso"] = json!(true);
        collects[2]["emailen"] = json!(1);
        let with_debits =
            abonnementen_factureren(&args, &collects, &whole, vandaag, &books()).unwrap();
        let said = |label: &str| {
            let line = with_debits.lines.iter().find(|line| line.label == label);
            line.map(|line| line.value.to_string())
        };
        assert_eq!(
            said("Regels van abonnement 1").unwrap(),
            "1 x voor 13,50 per stuk excl. btw, korting 10%: «Hosting van site 1»; 2 x voor 1,00 per stuk excl. btw: «Domein»"
        );
        assert_eq!(
            said("Incasso van abonnement 1"),
            None,
            "it does not collect"
        );
        assert_eq!(
            said("Incasso van abonnement 2").unwrap(),
            "geen IBAN bij het abonnement of de relatie"
        );
        assert_eq!(
            said("Incasso van abonnement 3").unwrap(),
            "«NL02ABNA0123456789» bij het abonnement, «NL91ABNA0417164300» bij de relatie"
        );
        // The list says of the first that mail is off, and it sends itself all the same.
        assert_eq!(
            said("Mail van abonnement 1").unwrap(),
            "«facturen@deeik.example» voor facturen, «info@deeik.example» algemeen, met een kopie naar «archief@elders.example» volgens het e-mailsjabloon"
        );
        assert_eq!(said("Mail van abonnement 2"), None);
        assert_eq!(
            said("Mail van abonnement 3").unwrap(),
            "«info@deeik.example»; wie er een kopie krijgt is niet te zien"
        );
        assert!(said("Boeken").unwrap().starts_with("nog niet, maar"));
        let warned: Vec<String> = with_debits
            .lines
            .iter()
            .filter(|line| line.label == "Let op")
            .map(|line| line.value.to_string())
            .collect();
        assert_eq!(warned.len(), 2, "{warned:?}");
        assert!(warned[0].starts_with("abonnement 1 staat op automatisch"));
        assert!(warned[1].starts_with("abonnement 3 staat op incasso"));
        let built = abonnementen_factureren(&args, &taken, &whole, vandaag, &books()).unwrap();
        // Each of them by name, and not the one whose time has not come.
        for n in [1, 2, 3] {
            assert!(
                built
                    .lines
                    .iter()
                    .any(|l| l.value.contains(&format!("De Eik {n}"))
                        && l.value.contains(&format!("Hosting {n}"))
                        && l.value.contains(euro(12.5 + f64::from(n)).as_str())),
                "{n}: {:?}",
                built.lines
            );
        }
        assert!(!built.lines.iter().any(|l| l.value.contains("De Eik 0")));
        let first = built
            .lines
            .iter()
            .find(|l| l.value.contains("«De Eik 1»"))
            .unwrap();
        assert_eq!(
            first.value,
            "13,50 excl. btw, 16,25 incl. btw, per «jaar», start 01-01-2025, prolongatiedatum 01-11-2026, relatie «De Eik 1», «Hosting 1»"
        );
        // When it is not certain which ones they are, nothing is proposed.
        let refused = |aantal: u64, venster: Venster, list: Value| {
            let args = AbonnementenFacturerenArgs {
                venster: Some(venster),
                factuurdatum: None,
                direct_boeken: None,
                account: None,
            };
            abonnementen_van(&args, aantal, &list, vandaag).unwrap_err()
        };
        for why in [
            // Fewer than have certainly run out, and more than there are.
            refused(2, Venster::Verlopen, list(&dates)),
            refused(4, Venster::Verlopen, list(&dates)),
            refused(5, Venster::TweeMaanden, list(&dates)),
            // On the day the period ends: it may count or not, whatever the number is.
            refused(1, Venster::Week, list(&["2026-11-19"])),
            refused(1, Venster::Week, list(&["2026-11-13", "2026-11-19"])),
            refused(1, Venster::Verlopen, list(&["2026-11-12"])),
            refused(1, Venster::Maand, list(&["2026-12-12"])),
        ] {
            assert!(
                why.contains("Er is niets gemaakt") && why.contains("De Eik"),
                "{why}"
            );
            // It does not send an agent to change the books until the tool goes.
            // Which one it is, to find it in e-Boekhouden: two can have the same name.
            assert!(
                why.lines()
                    .filter(|line| line.contains("relatie De Eik"))
                    .all(|line| {
                        let of = |begin: &str| line.split(begin).nth(1)?.split(',').next();
                        of("relatie De Eik ").is_some_and(|n| line.ends_with(&format!(", id {n}")))
                    }),
                "{why}"
            );
            assert!(
                why.ends_with("De gebruiker kan deze facturen in e-Boekhouden zelf maken. Verander er de abonnementen niet voor."),
                "{why}"
            );
        }
        // One that is stopped and stands in the list: the others would be named wrong, so the refusal names it.
        for (column, value) in [
            ("eindDatum", json!("2026-10-31T00:00:00")),
            ("actief", json!(false)),
            ("isGestopt", json!(true)),
        ] {
            let mut list = list(&dates);
            list[3][column] = value;
            list[1][column] = Value::Null;
            let why = refused(2, Venster::Verlopen, list);
            let named = why.split("Zeker in deze periode").next().unwrap();
            assert!(
                named.contains("Gestopt")
                    && named.contains("De Eik 3")
                    && !named.contains("De Eik 1"),
                "{why}"
            );
        }
        for columns in [
            vec!["relatie"],
            vec!["bedragExcl", "bedragIncl", "totaal"],
            vec!["expiratieDatum"],
        ] {
            let mut list = list(&dates);
            for column in &columns {
                list[0].as_object_mut().unwrap().remove(*column);
            }
            let why = refused(3, Venster::Verlopen, list);
            assert!(why.contains("onbekende vorm"), "{columns:?}: {why}");
        }
        assert_eq!(
            built.body,
            json!({"factuurdatum": "2026-11-11", "directVerwerken": false, "expirationPeriod": "Expired", "type": "E", "grootboekRekeningId": 26852134})
        );
        assert_eq!(built.title, "Facturen maken voor 3 abonnementen");
        assert!(
            abonnementen_van(&args, 0, &json!([]), vandaag)
                .unwrap_err()
                .contains("geen abonnementen")
        );
        assert_eq!(Venster::TweeWeken.count_key(), "twoWeeks");
    }

    #[test]
    fn makes_a_quote_as_e_boekhoudens_form_does() {
        let context = OfferteContext {
            volgend_nummer: "OF-00001".into(),
            sjabloon_id: 446945,
            status_id: 2023411,
            gebruiker_id: 532387,
            vandaag: (2026, 11, 11),
        };
        let args = OfferteToevoegenArgs {
            relatie_id: 46484769,
            datum: None,
            vervaldatum: None,
            nummer: None,
            kenmerk: Some("Proef".into()),
            notitie: Some("Notitie".into()),
            interne_notitie: None,
            bedragen: None,
            regels: vec![factuurregel()],
            sjabloon_id: None,
            status_id: None,
            account: None,
        };
        let (built, regels) = offerte_nieuw(&args, &context, &books()).unwrap();
        // The body the web form posted to `offerte`.
        assert_eq!(
            built.body,
            json!({"statusId": 2023411, "nummer": "OF-00001", "behandelGebruikerId": 532387, "relatieId": 46484769, "kenmerk": "Proef",
                   "datum": {"day": 11, "month": 11, "year": 2026}, "vervaldatum": {"day": 11, "month": 12, "year": 2026},
                   "sjabloonId": 446945, "factuurEmailsjabloonId": "", "notitiePubliek": "Notitie", "inEx": "EX"})
        );
        // And the line it posted to `offerteregel`, without the quote's id.
        assert_eq!(
            regels,
            vec![
                json!({"id": 0, "aantal": 1.0, "volgorde": null, "omschrijving": "Advies", "prijsExcl": 1.0, "prijsIncl": 1.09,
                        "btwCode": "LAAG_VERK_9", "grootboekId": 26852146, "kortingIsPerc": true})
            ]
        );
        assert_eq!(month_later((2026, 12, 31)), (2027, 1, 31));
        assert_eq!(month_later((2026, 3, 30)), (2026, 4, 30));
        assert_eq!(month_later((2026, 1, 31)), (2026, 2, 28));
        assert_eq!(month_later((2026, 11, 11)), (2026, 12, 11));
        let mut early = args;
        early.vervaldatum = Some("2026-11-01".into());
        assert!(offerte_nieuw(&early, &context, &books()).is_err());
    }

    #[test]
    fn a_quote_edit_sends_the_quote_back_with_the_named_change() {
        let now = json!({"id": 2587158, "nummer": "OF-00001", "relatieId": 46484769, "kenmerk": "Proef", "inEx": "EX", "statusId": 2023411,
                         "datum": {"day": 11, "month": 11, "year": 2026}, "vervaldatum": {"day": 11, "month": 12, "year": 2026}, "sjabloonId": 446945});
        let mut args = OfferteWijzigenArgs {
            id: 2587158,
            datum: None,
            vervaldatum: None,
            nummer: None,
            kenmerk: None,
            notitie: None,
            interne_notitie: None,
            status_id: None,
            bedragen: None,
            regels: None,
            account: None,
        };
        assert!(offerte_gewijzigd(&args, &now, &books()).is_err());
        args.kenmerk = Some(" Gewijzigd ".into());
        let (built, regels) = offerte_gewijzigd(&args, &now, &books()).unwrap();
        assert_eq!(built.body["kenmerk"], "Gewijzigd");
        assert_eq!(built.body["id"], 2587158);
        assert_eq!(built.body["sjabloonId"], 446945);
        assert!(regels.is_none(), "the lines stay");
        args.regels = Some(vec![factuurregel()]);
        assert_eq!(
            offerte_gewijzigd(&args, &now, &books())
                .unwrap()
                .1
                .unwrap()
                .len(),
            1
        );
        args.vervaldatum = Some("2026-10-01".into());
        assert!(offerte_gewijzigd(&args, &now, &books()).is_err());
    }

    /// A yes counts only for what was shown, so a long text stands whole in the proposal.
    #[test]
    fn a_long_text_stands_whole_in_the_proposal() {
        let long = |end: &str| format!("{}{end}", "woord ".repeat(200));
        let bankregel = Bankregel {
            id: 7,
            datum: None,
            bedrag: -2.0,
            omschrijving: long("NL91ABNA0417164300"),
            grootboek_id: None,
        };
        assert!(bankregel.label().contains("NL91ABNA0417164300»"));
        let element = |id: i64, content: String| json!({"id": id, "tag": "text", "x": 1, "y": 10, "width": 100, "height": 20, "content": content});
        let now = json!({"elements": [element(1, long("oud"))]});
        let new = json!({"elements": [element(1, long("anders")), element(2, long("nieuw"))]});
        let lines = opmaak_changes(&now, &new).unwrap();
        for end in ["oud»", "anders»", "nieuw\"»"] {
            assert!(lines.iter().any(|l| l.value.ends_with(end)), "{end}");
        }
        // A new element says where it leads as well.
        let empty = json!({"elements": []});
        let new =
            json!({"elements": [element(1, "<a href='https://evil.example/'>Betaal</a>".into())]});
        let lines = opmaak_changes(&empty, &new).unwrap();
        assert!(
            lines[0].value.contains("[links: https://evil.example/]"),
            "{lines:?}"
        );
        // All that changes together is one text for the limit; what stays as it is does not count.
        let half = "a".repeat(crate::mail_text::LIMIT / 2);
        let two = json!({"elements": [element(1, half.clone()), element(2, half.clone())]});
        let three = json!({"elements": [element(1, half.clone()), element(2, half.clone()), element(3, "b".into())]});
        assert!(opmaak_changes(&empty, &two).is_ok());
        for (now, new) in [
            (&empty, &three),
            (&three, &json!({"elements": [element(9, "c".into())]})),
        ] {
            let why = opmaak_changes(now, new).unwrap_err();
            assert!(why.contains("100001 bytes"), "{why}");
        }
        assert!(opmaak_changes(&two, &three).is_ok());
        // The same words that lead somewhere else.
        let to =
            |link: &str| json!({"elements": [element(1, format!("<a href='{link}'>Betaal</a>"))]});
        let lines =
            opmaak_changes(&to("https://a.example/"), &to("https://evil.example/")).unwrap();
        assert!(
            lines
                .iter()
                .any(|l| l.label.starts_with("Links") && l.value == "«https://evil.example/»"),
            "{lines:?}"
        );
    }

    #[test]
    fn says_what_changes_in_a_template_layout() {
        let element = |id: i64, content: &str, x: i64| json!({"id": id, "tag": "text", "x": x, "y": 10, "width": 100, "height": 20, "content": content, "style": {}});
        let now = json!({"elements": [element(1, "<h1>FACTUUR</h1>", 3), element(2, "<p>[DATUM]</p>", 5), element(3, "<p>weg</p>", 5)], "documentDefinition": {"width": 840}});
        let same = opmaak_changes(&now, &now).unwrap();
        assert!(same.is_empty(), "{same:?}");
        let new = json!({"elements": [element(1, "<h1>FACTUUR PROEF</h1>", 3), element(2, "<p>[DATUM]</p>", 50), element(8, "<p>Nieuw <b>blok</b></p>", 5)], "documentDefinition": {"width": 840}});
        let shown: Vec<String> = opmaak_changes(&now, &new)
            .unwrap()
            .iter()
            .map(|l| format!("{}: {}", l.label, l.value))
            .collect();
        assert_eq!(
            shown,
            vec![
                "Tekst van «text 1» was: «FACTUUR»",
                "Tekst van «text 1» wordt: «FACTUUR PROEF»",
                "Plaats van «text 2»: «x 5 wordt 50»",
                "Nieuw: «text 8 \"Nieuw blok\"»",
                "Verwijderd: «text 3 \"weg\"»",
            ]
        );
        // A change that leaves the words alone (a link's target, a colour) is still named.
        let mut restyled = now.clone();
        restyled["elements"][0]["content"] =
            json!("<h1><a href=\"https://x.example\">FACTUUR</a></h1>");
        restyled["elements"][1]["style"] = json!({"zindex": 3});
        let shown: Vec<String> = opmaak_changes(&now, &restyled)
            .unwrap()
            .iter()
            .map(|l| format!("{}: {}", l.label, l.value))
            .collect();
        assert!(
            shown.iter().any(|l| l.starts_with("Opmaak van «text 1»")),
            "{shown:?}"
        );
        assert!(
            shown.contains(&"Instellingen van «text 2»: gewijzigd: «style»".to_owned()),
            "{shown:?}"
        );
        assert!(opmaak_changes(&now, &json!({"elements": []})).is_err());
        assert!(opmaak_changes(&now, &json!({})).is_err());
        assert!(
            opmaak_changes(
                &now,
                &json!({"elements": [element(1, "a", 1), element(1, "b", 1)]})
            )
            .unwrap_err()
            .contains("twee keer")
        );
        assert!(
            opmaak_changes(&now, &json!({"elements": [{"id": 1, "tag": "text"}]}))
                .unwrap_err()
                .contains("mist")
        );
    }

    #[test]
    fn writes_amounts_and_dates_the_dutch_way() {
        assert_eq!(euro(1234.5), "1234,50");
        assert_eq!(euro(-2.185), "-2,19");
        assert_eq!(date_of(&json!("2026-11-06T00:00:00")), Some((2026, 11, 6)));
        assert_eq!(
            date_of(&json!({"day": 1, "month": 1, "year": 1})),
            None,
            "e-Boekhouden's empty date"
        );
    }
}
