//! What e-Boekhouden answers to a change, read in one place and for each of them.
//!
//! There are three ways it can have ended ([`Came`]): it was done, it was surely refused, or nobody knows. The first two are said only for an answer of a shape that
//! is written down here for that very request ([`OPERATIONS`]): each field has the type it has to have, two spellings of one field say the same, the counts and the
//! lists agree, and each thing that was asked is accounted for once, by an id that was asked for. **Everything else is "not known".** Then a tool stops, says where to
//! look, and the next one who asks the same is warned. A request that is not in the list is never known.
//!
//! So no tool looks at such an answer itself: `EbMcp::change` and the jobs of the hub give a tool what is read here, or an error. [`Seen`] says where each shape
//! comes from. One that is only assumed can be wrong, and then a good change ends as "not known". That way round costs a look in e-Boekhouden, and the other way
//! round something happens twice.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::words::theirs;

/// How a request ended, by its answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Came {
    /// It was done. The answer, with each field that was read under the name it has here.
    Done(Value),
    /// e-Boekhouden surely did nothing of it, and this is what it says of that.
    Refused(String),
    /// Nobody knows. This is said of it.
    NotKnown(String),
}

/// Where the shape of an answer comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// From a real administration.
    Real,
    /// From the code of the web app of e-Boekhouden, that reads it so.
    WebApp,
    /// From nowhere: it is what such an answer most likely is.
    Assumed,
}

/// One request that changes something.
#[derive(Clone, Copy, Debug)]
pub struct Operation {
    /// The method and the path. `*` is any one part of it: an id.
    pub way: &'static str,
    pub shape: Shape,
    pub seen: Seen,
    /// What is done by it, after "of".
    pub what: &'static str,
}

/// How the answer to a request has to look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// The new record, with its number under one of these names (`project.id`: one deeper).
    Made(&'static [&'static str]),
    /// The new record, or `true`.
    MadeOrYes,
    /// `true`, or the record itself as it is now, under the number that was sent.
    Saved,
    /// `true` alone.
    Yes,
    /// `true`, or nothing at all.
    Gone,
    /// The numbers of the mutations that were booked.
    Booked,
    /// `factuur/bulkverwerk`: `{verwerkt, errors, invoicesWithDivergentGbid}`.
    Processed,
    /// `mutatie/bulk/delete`: `{removedIds, errorMessages, notFoundIds}`.
    Removed,
    /// One mail: `{sendCount, errorCount, errorMessage}`.
    Mailed,
    /// Reminders: `{sendEmails, noEmail}`. Done is here that it says it of everybody, and not that each got one.
    Reminded,
    /// `openpost/wegboeken`: `{successIds, errorIds}`. Done is here that it says it of each, and not that each was written off.
    WrittenOff,
    /// `openpost/verrekenen`: `{mutatieNummer1, mutatieNummer2, mutatieId1, mutatieId2}`.
    Settled,
    /// `openpost/export/betaalbestand`: `{fileId, succesCount, errors}`, with `filename`, `aditFileName`, `iban`, `bankKoppel`, `koppelId`, `bunqId` and `bunqMonetaryId`.
    PaymentFile,
    /// `incassobestand/create`: the name of the file.
    DebitFile,
    /// A file for the archive: `{folderId, saved, errorMessage, originalFileName, overwritten, scanned}`. One that is refused is a 200 as well.
    Filed,
    /// A statement that is handed over, and of which nothing is in the books by that: `{fileId, customFileId, fileFormat}`.
    HandedOver,
    /// The lines of a statement (the hub): `{dubbel, mogelijkDubbel, aangemaakt, createdImports}`.
    ReadIn,
    /// The rules over bank lines: `{countImport, countMutatie, countErrors}`.
    Ruled,
    /// The invoices of subscriptions (the hub): `{createdIds, errorMessages}`.
    Invoiced,
    /// An ICP-opgave that is opened, and made when it is not there. `null`: there is none.
    Opened,
    /// `{startPaymentUrl}`. Without it nothing was paid.
    PayLink,
}

const fn op(way: &'static str, shape: Shape, seen: Seen, what: &'static str) -> Operation {
    Operation {
        way,
        shape,
        seen,
        what,
    }
}

const ID: Shape = Shape::Made(&["id"]);

/// Every request that changes something at e-Boekhouden, with the shape of its answer.
#[rustfmt::skip]
pub const OPERATIONS: &[Operation] = &[
    // Mutaties and the archive.
    op("POST mutatie", Shape::Made(&["mutNr"]), Seen::Real, "de mutatie is geboekt"),
    op("PUT mutatie", Shape::Saved, Seen::Real, "de mutatie is gewijzigd"),
    op("POST mutatie/bulk/delete", Shape::Removed, Seen::WebApp, "de mutatie is verwijderd"),
    op("POST folder/upload", Shape::Filed, Seen::Real, "het bestand is opgeslagen"),
    op("DELETE folder/*", Shape::Gone, Seen::Assumed, "het bestand is verwijderd"),
    op("POST folderkoppel/koppel/item", Shape::Saved, Seen::Real, "het bestand is gekoppeld"),
    op("DELETE folderkoppel/*", Shape::Gone, Seen::Assumed, "het bestand is ontkoppeld"),
    // Invoices.
    op("POST factuur/model", Shape::MadeOrYes, Seen::Assumed, "de factuur is gemaakt"),
    op("PUT factuur/model", Shape::Saved, Seen::Real, "de factuur is gewijzigd"),
    op("DELETE factuur/normaal/*", Shape::Gone, Seen::Assumed, "de factuur is verwijderd"),
    op("POST factuur/bulkverwerk", Shape::Processed, Seen::WebApp, "de factuur is verwerkt"),
    op("POST factuur/mail", Shape::Mailed, Seen::WebApp, "de mail is verstuurd"),
    op("POST peppol/send", Shape::Yes, Seen::Assumed, "de factuur via Peppol is verstuurd"),
    op("GET incassobestand/create", Shape::DebitFile, Seen::WebApp, "het incassobestand is gemaakt"),
    op("POST abonnement/model", Shape::MadeOrYes, Seen::Assumed, "het abonnement is gemaakt"),
    op("PUT abonnement/model", Shape::Saved, Seen::Assumed, "het abonnement is gewijzigd"),
    op("DELETE abonnement/*", Shape::Gone, Seen::Assumed, "het abonnement is verwijderd"),
    op("HUB factuur/abonnementenfactureren/create", Shape::Invoiced, Seen::Real, "de facturen zijn gemaakt"),
    op("POST standaardfactuur/model", Shape::MadeOrYes, Seen::Assumed, "de standaardfactuur is gemaakt"),
    op("PUT standaardfactuur/model", Shape::Saved, Seen::Assumed, "de standaardfactuur is gewijzigd"),
    op("DELETE standaardfactuur/*", Shape::Gone, Seen::Assumed, "de standaardfactuur is verwijderd"),
    // Quotes.
    op("POST offerte", ID, Seen::Assumed, "de offerte is gemaakt"),
    op("PUT offerte", Shape::Saved, Seen::Assumed, "de offerte is gewijzigd"),
    op("DELETE offerte/*", Shape::Gone, Seen::Assumed, "de offerte is verwijderd"),
    op("POST offerteregel", Shape::MadeOrYes, Seen::Assumed, "de offerteregel is opgeslagen"),
    op("DELETE offerteregel/*", Shape::Gone, Seen::Assumed, "de offerteregel is verwijderd"),
    op("POST offerte/verstuur/*/*", Shape::Mailed, Seen::WebApp, "de mail is verstuurd"),
    op("POST offertevoortgang", Shape::MadeOrYes, Seen::Assumed, "de voortgang is opgeslagen"),
    op("PUT offertevoortgang", Shape::Saved, Seen::Assumed, "de voortgang is gewijzigd"),
    op("DELETE offertevoortgang/*", Shape::Gone, Seen::Assumed, "de voortgang is verwijderd"),
    op("POST offerteagenda", Shape::MadeOrYes, Seen::Assumed, "de afspraak is opgeslagen"),
    op("PUT offerteagenda", Shape::Saved, Seen::Assumed, "de afspraak is gewijzigd"),
    op("DELETE offerteagenda/*", Shape::Gone, Seen::Assumed, "de afspraak is verwijderd"),
    // Templates.
    op("POST emailsjabloonab", Shape::MadeOrYes, Seen::Assumed, "het e-mailsjabloon is gemaakt"),
    op("PUT emailsjabloonab", Shape::Saved, Seen::Assumed, "het e-mailsjabloon is gewijzigd"),
    op("DELETE emailsjabloonab/*", Shape::Gone, Seen::Assumed, "het e-mailsjabloon is verwijderd"),
    op("POST factuursjabloon", Shape::MadeOrYes, Seen::Assumed, "het sjabloon is gemaakt"),
    op("PUT factuursjabloon", Shape::Saved, Seen::Assumed, "het sjabloon is gewijzigd"),
    op("DELETE factuursjabloon/*", Shape::Gone, Seen::Assumed, "het sjabloon is verwijderd"),
    op("POST offertesjabloon", Shape::MadeOrYes, Seen::Assumed, "het sjabloon is gemaakt"),
    op("PUT offertesjabloon", Shape::Saved, Seen::Assumed, "het sjabloon is gewijzigd"),
    op("DELETE offertesjabloon/*", Shape::Gone, Seen::Assumed, "het sjabloon is verwijderd"),
    op("POST aanmaansjabloon", Shape::MadeOrYes, Seen::Assumed, "het sjabloon is gemaakt"),
    op("PUT aanmaansjabloon", Shape::Saved, Seen::Assumed, "het sjabloon is gewijzigd"),
    op("DELETE aanmaansjabloon/*", Shape::Gone, Seen::Assumed, "het sjabloon is verwijderd"),
    op("EDITOR api/session/end/*", Shape::Gone, Seen::Assumed, "de opmaak is opgeslagen"),
    // Relaties.
    op("POST relatie/model", Shape::MadeOrYes, Seen::Real, "de relatie is gemaakt"),
    op("PUT relatie/model", Shape::Saved, Seen::Assumed, "de relatie is gewijzigd"),
    op("DELETE relatie/*", Shape::Gone, Seen::Assumed, "de relatie is verwijderd"),
    // Products and services.
    op("POST artikel", Shape::MadeOrYes, Seen::Assumed, "het product is gemaakt"),
    op("PUT artikel", Shape::Saved, Seen::Assumed, "het product is gewijzigd"),
    op("DELETE artikel/*", Shape::Gone, Seen::Assumed, "het product is verwijderd"),
    op("POST eenheid", Shape::MadeOrYes, Seen::Assumed, "de eenheid is gemaakt"),
    op("PUT eenheid", Shape::Saved, Seen::Assumed, "de eenheid is gewijzigd"),
    op("DELETE eenheid/*", Shape::Gone, Seen::Assumed, "de eenheid is verwijderd"),
    op("POST artikelgroep", Shape::MadeOrYes, Seen::Assumed, "de groep is gemaakt"),
    op("PUT artikelgroep", Shape::Saved, Seen::Assumed, "de groep is gewijzigd"),
    op("DELETE artikelgroep/*", Shape::Gone, Seen::Assumed, "de groep is verwijderd"),
    // The rekeningschema.
    op("POST grootboekrekening", Shape::MadeOrYes, Seen::Assumed, "de grootboekrekening is gemaakt"),
    op("PUT grootboekrekening", Shape::Saved, Seen::Assumed, "de grootboekrekening is gewijzigd"),
    op("DELETE grootboekrekening/*", Shape::Gone, Seen::Assumed, "de grootboekrekening is verwijderd"),
    op("POST rekeninggroep", Shape::MadeOrYes, Seen::Assumed, "de rekeninggroep is gemaakt"),
    op("PUT rekeninggroep", Shape::Saved, Seen::Assumed, "de rekeninggroep is gewijzigd"),
    op("DELETE rekeninggroep/*", Shape::Gone, Seen::Assumed, "de rekeninggroep is verwijderd"),
    op("POST kostenplaats", Shape::MadeOrYes, Seen::Assumed, "de kostenplaats is gemaakt"),
    op("PUT kostenplaats", Shape::Saved, Seen::Assumed, "de kostenplaats is gewijzigd"),
    op("DELETE kostenplaats/*", Shape::Gone, Seen::Assumed, "de kostenplaats is verwijderd"),
    // Bank lines and their rules.
    op("POST importfile/uploadfile", Shape::HandedOver, Seen::Real, "het bestand is aangenomen"),
    op("HUB ImportFile/import", Shape::ReadIn, Seen::Real, "de regels zijn ingelezen"),
    op("POST import/verwerk", Shape::Ruled, Seen::Real, "de importregels hebben iets geboekt"),
    op("PUT import/opmerking", Shape::Saved, Seen::Assumed, "de opmerking is opgeslagen"),
    op("POST importregel", Shape::MadeOrYes, Seen::WebApp, "de importregel is gemaakt"),
    op("PUT importregel", Shape::Saved, Seen::Assumed, "de importregel is gewijzigd"),
    op("DELETE importregel/*", Shape::Gone, Seen::Assumed, "de importregel is verwijderd"),
    // Vaste activa and the beginbalans.
    op("POST vasteactiva", Shape::MadeOrYes, Seen::Assumed, "het vaste actief is gemaakt"),
    op("PUT vasteactiva", Shape::Saved, Seen::Assumed, "het vaste actief is gewijzigd"),
    op("DELETE vasteactiva/*", Shape::Gone, Seen::Assumed, "het vaste actief is verwijderd"),
    op("POST vasteactiva/boeken", Shape::Yes, Seen::Assumed, "de afschrijvingen zijn geboekt"),
    op("PUT beginbalans/beginbalans", Shape::Saved, Seen::Assumed, "de beginbalans is opgeslagen"),
    // Open posten.
    op("POST OpenPost/aanmaning", Shape::Reminded, Seen::WebApp, "de herinneringen zijn verstuurd"),
    op("POST openpost/wegboeken", Shape::WrittenOff, Seen::WebApp, "de open posten zijn afgeboekt"),
    op("POST openpost/verrekenen", Shape::Settled, Seen::WebApp, "de verrekening is geboekt"),
    op("POST openpost/export/betaalbestand", Shape::PaymentFile, Seen::Real, "het betaalbestand is gemaakt"),
    // Messages and the accountant.
    op("POST bericht", Shape::MadeOrYes, Seen::Assumed, "het bericht is verstuurd"),
    op("POST bericht/markread", Shape::Saved, Seen::Assumed, "de berichten zijn als gelezen gemerkt"),
    op("POST bericht/archive", Shape::Saved, Seen::Assumed, "de berichten zijn gearchiveerd"),
    op("POST controleopdracht", Shape::MadeOrYes, Seen::Assumed, "de controleopdracht is verstuurd"),
    op("PUT controleopdracht/accountant/opmerking", Shape::Saved, Seen::Assumed, "de beoordeling is opgeslagen"),
    // Hours.
    op("POST uur", Shape::MadeOrYes, Seen::Assumed, "de urenregel is gemaakt"),
    op("PUT uur", Shape::Saved, Seen::Assumed, "de urenregel is gewijzigd"),
    op("DELETE uur/*", Shape::Gone, Seen::Assumed, "de urenregel is verwijderd"),
    op("POST project", Shape::Made(&["project.id", "id"]), Seen::Assumed, "het project is gemaakt"),
    op("PUT project", Shape::Saved, Seen::Assumed, "het project is gewijzigd"),
    op("DELETE project/*", Shape::Gone, Seen::Assumed, "het project is verwijderd"),
    op("POST activiteit", Shape::MadeOrYes, Seen::Assumed, "de activiteit is gemaakt"),
    op("PUT activiteit", Shape::Saved, Seen::Assumed, "de activiteit is gewijzigd"),
    op("DELETE activiteit/*", Shape::Gone, Seen::Assumed, "de activiteit is verwijderd"),
    op("POST uur/factureren", Shape::Yes, Seen::Assumed, "de uren zijn gefactureerd"),
    op("POST uur/bestaand/factureren", Shape::Yes, Seen::Assumed, "de uren zijn op de factuur gezet"),
    op("PUT factuurSetting", Shape::Saved, Seen::Assumed, "de factuurinstellingen zijn opgeslagen"),
    // The administration itself.
    op("PUT administratie/mijngegevens", Shape::Saved, Seen::WebApp, "de bedrijfsgegevens zijn opgeslagen"),
    op("PUT skillsource/relatie/mijngegevens/factuuradres", Shape::Saved, Seen::Assumed, "het factuuradres is opgeslagen"),
    // Btw. Nothing here files (tools/btw_aangifte.rs).
    op("POST btw-aangifte/verwerk", Shape::Booked, Seen::Assumed, "de btw-aangifte is verwerkt"),
    op("POST suppletie/verwerk", Shape::Booked, Seen::Assumed, "de suppletie is verwerkt"),
    op("POST btw-aangifte/correcties/toggleignore", Shape::Yes, Seen::Assumed, "het negeren is gewijzigd"),
    op("GET icpopgave/*/*/*", Shape::Opened, Seen::WebApp, "de ICP-opgave is geopend"),
    op("PUT icpopgave", Shape::Saved, Seen::Assumed, "de ICP-opgave is gewijzigd"),
    op("POST icpopgave/regels", Shape::MadeOrYes, Seen::Assumed, "de ICP-regel is gemaakt"),
    op("PUT icpopgave/regels", Shape::Saved, Seen::Assumed, "de ICP-regel is gewijzigd"),
    op("DELETE icpopgave/regels/*", Shape::Gone, Seen::Assumed, "de ICP-regel is verwijderd"),
    op(
        "GET aangifte/pay/*",
        Shape::PayLink,
        Seen::WebApp,
        "de betaallink is gemaakt",
    ),
];

/// The request this is, when it is one that is known here.
pub fn operation(method: &str, path: &str) -> Option<&'static Operation> {
    let parts: Vec<&str> = path.split('/').collect();
    let fits = |one: &&Operation| {
        let (way, of) = one.way.split_once(' ').unwrap_or_default();
        let of: Vec<&str> = of.split('/').collect();
        let same = |(want, got): (&&str, &&str)| *want == "*" && !got.is_empty() || want == got;
        way == method && of.len() == parts.len() && of.iter().zip(&parts).all(same)
    };
    // One that is written out goes before one with an id: `POST bericht/archive` is no message with that id.
    let all = || OPERATIONS.iter().filter(fits);
    all()
        .find(|one| !one.way.contains('*'))
        .or_else(|| all().next())
}

/// Reads the answer to a change. `sent`: its body, by which it is known what was asked. `many`: how many things that were, for a request that does not say so.
/// `answer`: `None` when it came without a body.
pub fn read(
    method: &str,
    path: &str,
    sent: Option<&Value>,
    many: Option<u64>,
    answer: Option<&Value>,
) -> Came {
    let Some(operation) = operation(method, path) else {
        log::error!("the answer to {method} of a path that is not in the list was not read");
        return Came::NotKnown(
            "EB MCP kent het antwoord van e-Boekhouden op deze wijziging niet, dus of zij is gedaan is niet zeker".into(),
        );
    };
    let asked = Asked {
        sent: sent.unwrap_or(&Value::Null),
        many,
    };
    let answer = answer.filter(|answer| !answer.is_null());
    let read = operation.shape.read(&asked, answer);
    read.unwrap_or_else(|Odd| match operation.shape {
        // Nothing is in the books by this one, so that is certain whatever it says.
        Shape::HandedOver => Came::Refused(
            "e-Boekhouden nam het bestand aan, en gaf geen antwoord dat EB MCP kent".into(),
        ),
        _ => Came::NotKnown(format!(
            "e-Boekhouden zei niet duidelijk of {}",
            operation.what
        )),
    })
}

/// What was asked.
struct Asked<'a> {
    sent: &'a Value,
    many: Option<u64>,
}

/// The answer has no shape that is written down.
#[derive(Debug)]
struct Odd;

type Read<T> = Result<T, Odd>;

/// The names by which e-Boekhouden says in one answer or another that something went wrong, or how much it did. In an answer that is the record itself each of
/// them has to say nothing of that kind.
const TROUBLE: &[&str] = &[
    "errorcount",
    "errormessage",
    "errormessages",
    "errors",
    "errorids",
    "error",
    "counterrors",
    "notfoundids",
    "melding",
];
const WENT_WELL: &[&str] = &["succes", "success", "saved"];

/// The fields of an answer by their name in small letters, for e-Boekhouden does not hold to one way of writing them. `null` says nothing, and is not there.
struct Fields(BTreeMap<String, Value>);

impl Fields {
    /// None of an answer that is no object, or in which two spellings of one name say something else.
    fn of(answer: Option<&Value>) -> Read<Self> {
        let mut all: BTreeMap<String, Value> = BTreeMap::new();
        for (name, said) in answer.and_then(Value::as_object).ok_or(Odd)? {
            let name = name.to_ascii_lowercase();
            if all.get(&name).is_some_and(|before| before != said) {
                return Err(Odd);
            }
            all.insert(name, said.clone());
        }
        all.retain(|_, said| !said.is_null());
        Ok(Self(all))
    }

    fn take(&mut self, name: &str) -> Option<Value> {
        self.0.remove(&name.to_ascii_lowercase())
    }

    /// A count: a whole number that is not below nought. `None` when it is not there.
    fn count(&mut self, name: &str) -> Read<Option<u64>> {
        self.take(name).map(|n| n.as_u64().ok_or(Odd)).transpose()
    }

    /// The number of a record. Nought is none.
    fn number(&mut self, name: &str) -> Read<Option<u64>> {
        Ok(self.count(name)?.filter(|n| *n > 0))
    }

    /// A text. An empty one says nothing.
    fn text(&mut self, name: &str) -> Read<Option<String>> {
        let text = self.take(name).map(|said| match said {
            Value::String(text) => Ok(text.trim().to_owned()),
            _ => Err(Odd),
        });
        Ok(text.transpose()?.filter(|text| !text.is_empty()))
    }

    fn flag(&mut self, name: &str) -> Read<Option<bool>> {
        self.take(name).map(|b| b.as_bool().ok_or(Odd)).transpose()
    }

    fn list(&mut self, name: &str) -> Read<Option<Vec<Value>>> {
        let list = self.take(name).map(|said| match said {
            Value::Array(all) => Ok(all),
            _ => Err(Odd),
        });
        list.transpose()
    }

    /// A list of numbers of records: each there once.
    fn numbers(&mut self, name: &str) -> Read<Option<Vec<u64>>> {
        self.list(name)?.map(|all| numbers(&all)).transpose()
    }

    /// What went wrong, in words, each in one of the ways it is written.
    fn complaints(&mut self, name: &str) -> Read<Vec<String>> {
        let all = self.list(name)?.unwrap_or_default();
        all.iter().map(complaint).collect()
    }

    /// Nothing else is said, so nothing is passed over.
    fn nothing_else(self) -> Read<()> {
        self.0.is_empty().then_some(()).ok_or(Odd)
    }

    /// Of the record itself: nothing in it says that something went wrong.
    fn no_trouble(&self) -> Read<()> {
        let says_nothing = |said: &Value| match said {
            Value::String(text) => text.trim().is_empty(),
            Value::Array(all) => all.is_empty(),
            said => said.as_u64() == Some(0),
        };
        let fine = |(name, said): (&String, &Value)| {
            let name = name.as_str();
            (!TROUBLE.contains(&name) || says_nothing(said))
                && (!WENT_WELL.contains(&name) || *said == Value::Bool(true))
        };
        self.0.iter().all(fine).then_some(()).ok_or(Odd)
    }
}

fn numbers(all: &[Value]) -> Read<Vec<u64>> {
    let read = |one: &Value| one.as_u64().filter(|n| *n > 0).ok_or(Odd);
    let read: Vec<u64> = all.iter().map(read).collect::<Read<_>>()?;
    let each_once = read.iter().collect::<BTreeSet<_>>().len() == read.len();
    each_once.then_some(read).ok_or(Odd)
}

fn complaint(one: &Value) -> Read<String> {
    let text = match one {
        Value::String(text) => Some(text.as_str()),
        Value::Object(_) => ["message", "errorMessage"]
            .iter()
            .find_map(|name| one.get(name)?.as_str()),
        _ => None,
    };
    let text = text.map(str::trim).filter(|text| !text.is_empty());
    Ok(theirs(text.ok_or(Odd)?).to_string())
}

fn refused(why: impl std::fmt::Display) -> Read<Came> {
    Ok(Came::Refused(format!("e-Boekhouden weigert dit: {why}")))
}

/// `true` and `false`, for whatever is answered so.
fn yes_or_no(answer: Option<&Value>) -> Option<Came> {
    match answer {
        Some(Value::Bool(true)) => Some(Came::Done(json!(true))),
        Some(Value::Bool(false)) => Some(Came::Refused(
            "e-Boekhouden meldt dat dit niet gelukt is".into(),
        )),
        _ => None,
    }
}

/// The record itself, with a number under the first of these names that is there.
fn made(names: &[&str], answer: Option<&Value>) -> Read<Came> {
    let mut fields = Fields::of(answer)?;
    fields.no_trouble()?;
    for name in names {
        let number = match name.split_once('.') {
            Some((record, name)) => match fields.take(record) {
                Some(record) => {
                    let mut record = Fields::of(Some(&record))?;
                    record.no_trouble()?;
                    record.number(name)?
                }
                None => None,
            },
            None => fields.number(name)?,
        };
        if number.is_some() {
            return Ok(Came::Done(answer.cloned().unwrap_or_default()));
        }
    }
    Err(Odd)
}

/// The numbers that were sent under this name: of the record itself, or of the one that stands in it, for some requests have theirs one deeper
/// (`{"factuur": {"id": 12}}`).
fn sent_as<'a>(sent: &'a Value, name: &str) -> Vec<&'a Value> {
    if let Some(number) = sent.get(name).filter(|number| !number.is_null()) {
        return vec![number];
    }
    // A mutation is sent as `nr`, and comes back as `mutNr`.
    let mutation = sent["mutatie"].get("nr").filter(|_| name == "mutNr");
    let deeper = sent.as_object().into_iter().flat_map(|all| all.values());
    let deeper = deeper.filter_map(|record| record.as_object()?.get(name));
    let of = deeper.chain(mutation).filter(|number| !number.is_null());
    of.collect()
}

/// The record as it is now, under the number it was sent with. Another number is another record, and one there is nothing to hold it against can be.
fn own(asked: &Asked<'_>, answer: Option<&Value>) -> Read<Came> {
    let mut fields = Fields::of(answer)?;
    fields.no_trouble()?;
    let mut known = false;
    for name in ["id", "mutNr", "mutId"] {
        let Some(number) = fields.number(name)? else {
            continue;
        };
        for sent in sent_as(asked.sent, name) {
            (sent.as_u64() == Some(number)).then_some(()).ok_or(Odd)?;
            known = true;
        }
    }
    known.then_some(()).ok_or(Odd)?;
    Ok(Came::Done(answer.cloned().unwrap_or_default()))
}

/// How many times each of these texts is there, by an invoice number as it is compared everywhere.
fn times<'a>(all: impl Iterator<Item = &'a str>) -> BTreeMap<String, usize> {
    let mut times = BTreeMap::new();
    for one in all {
        *times.entry(one.trim().to_ascii_lowercase()).or_default() += 1;
    }
    times
}

impl Shape {
    fn read(self, asked: &Asked<'_>, answer: Option<&Value>) -> Read<Came> {
        let nothing = answer.is_none();
        match self {
            Self::Made(names) => made(names, answer),
            Self::MadeOrYes => match yes_or_no(answer) {
                Some(came) => Ok(came),
                None => made(&["id"], answer),
            },
            Self::Gone if nothing => Ok(Came::Done(Value::Null)),
            Self::Saved => match yes_or_no(answer) {
                Some(came) => Ok(came),
                None => own(asked, answer),
            },
            Self::Yes | Self::Gone => yes_or_no(answer).ok_or(Odd),
            Self::Booked => {
                let all = numbers(answer.and_then(Value::as_array).ok_or(Odd)?)?;
                (!all.is_empty()).then_some(()).ok_or(Odd)?;
                Ok(Came::Done(json!(all)))
            }
            Self::Processed => processed(asked, answer),
            Self::Removed => removed(asked, answer),
            Self::Mailed => mailed(asked, answer),
            Self::Reminded => reminded(asked, answer),
            Self::WrittenOff => written_off(asked, answer),
            Self::Settled => settled(answer),
            Self::PaymentFile => payment_file(asked, answer),
            Self::DebitFile => {
                let name = answer.and_then(Value::as_str).unwrap_or_default().trim();
                let is_file = name.len() > 4 && name.to_ascii_lowercase().ends_with(".xml");
                is_file.then_some(()).ok_or(Odd)?;
                Ok(Came::Done(json!(name)))
            }
            Self::Filed => filed(answer),
            Self::HandedOver => {
                let mut fields = Fields::of(answer)?;
                let file = fields.number("fileId")?;
                let own = fields.number("customFileId")?;
                let format = fields.text("fileFormat")?;
                fields.no_trouble()?;
                // Nothing is in the books by this, so that it was not taken is certain.
                let (Some(file), Some(own)) = (file, own) else {
                    return Ok(Came::Refused(format!(
                        "e-Boekhouden nam het bestand aan maar herkende het niet als csv ({})",
                        format.as_deref().map_or_else(
                            || "onbekend formaat".to_owned(),
                            |f| theirs(f).to_string()
                        )
                    )));
                };
                Ok(Came::Done(
                    json!({"fileId": file, "customFileId": own, "fileFormat": format}),
                ))
            }
            Self::ReadIn => read_in(asked, answer),
            Self::Ruled => ruled(asked, answer),
            Self::Invoiced => invoiced(asked, answer),
            Self::Opened => {
                if nothing {
                    return Ok(Came::Refused(
                        "e-Boekhouden heeft geen ICP-opgave over dit tijdvak".into(),
                    ));
                }
                let mut fields = Fields::of(answer)?;
                fields.no_trouble()?;
                fields.count("id")?;
                match fields.take("eaPeriod") {
                    Some(Value::String(period)) if !period.trim().is_empty() => {}
                    Some(Value::Number(period)) if period.as_u64().is_some_and(|n| n > 0) => {}
                    _ => return Err(Odd),
                }
                Ok(Came::Done(answer.cloned().unwrap_or_default()))
            }
            Self::PayLink => {
                let link = Fields::of(answer).and_then(|mut fields| {
                    fields.no_trouble()?;
                    fields.text("startPaymentUrl")
                });
                match link {
                    Ok(Some(link)) if ["https://", "http://"].iter().any(|way| link.starts_with(way)) => {
                        Ok(Came::Done(json!({"startPaymentUrl": link})))
                    }
                    // Whatever was begun, nothing is paid by it.
                    _ => Ok(Came::Refused(
                        "e-Boekhouden gaf geen betaallink terug. Er is niets betaald; probeer het later opnieuw of betaal vanuit e-Boekhouden zelf.".into(),
                    )),
                }
            }
        }
    }
}

/// Whether an answer that is done says of a part of what was asked that it was not. Each reader gives those under one of these names; a
/// field for what was refused, skipped or left out that has another name has to be added here.
pub fn in_part(done: &Value) -> bool {
    let some = |name: &str| done[name].as_array().is_some_and(|all| !all.is_empty());
    let count = |name: &str| done[name].as_u64().is_some_and(|many| many > 0);
    some("errorIds") || some("errorMessages") || count("countErrors") || count("noEmail")
}

fn processed(asked: &Asked<'_>, answer: Option<&Value>) -> Read<Came> {
    let many = asked.sent["factuurIds"].as_array().ok_or(Odd)?.len() as u64;
    let mut fields = Fields::of(answer)?;
    let done = fields.count("verwerkt")?.ok_or(Odd)?;
    let divergent = fields.count("invoicesWithDivergentGbid")?.unwrap_or(0);
    let errors = fields.complaints("errors")?;
    fields.nothing_else()?;
    match (done, divergent, errors.is_empty()) {
        (done, 0, true) if done == many => Ok(Came::Done(json!({"verwerkt": done}))),
        (0, divergent, true) if divergent == many => Ok(Came::Refused(
            "e-Boekhouden meldt dat er voor de factuur al een mutatie bestaat die door het verwerken zou wijzigen. EB MCP heeft dat niet bevestigd, dus er is niets verwerkt. Bekijk die mutatie eerst (mutaties met het factuurnummer); verwerken kan dan in e-Boekhouden zelf, bij Facturen".into(),
        )),
        (0, 0, false) => refused(errors.join("; ")),
        _ => Err(Odd),
    }
}

fn removed(asked: &Asked<'_>, answer: Option<&Value>) -> Read<Came> {
    let wanted = numbers(asked.sent.as_array().ok_or(Odd)?)?;
    let wanted: BTreeSet<u64> = wanted.into_iter().collect();
    let mut fields = Fields::of(answer)?;
    let gone: BTreeSet<u64> = fields
        .numbers("removedIds")?
        .ok_or(Odd)?
        .into_iter()
        .collect();
    let missing: BTreeSet<u64> = fields
        .numbers("notFoundIds")?
        .unwrap_or_default()
        .into_iter()
        .collect();
    let errors = fields.complaints("errorMessages")?;
    fields.nothing_else()?;
    match (gone.is_empty(), missing.is_empty(), errors.is_empty()) {
        (false, true, true) if gone == wanted => Ok(Came::Done(json!({"removedIds": gone}))),
        (true, true, false) => refused(errors.join("; ")),
        (true, false, _) if missing == wanted => refused("dit bestaat niet (meer)"),
        _ => Err(Odd),
    }
}

fn mailed(asked: &Asked<'_>, answer: Option<&Value>) -> Read<Came> {
    // One mail, and it is not known whether it counts that or the addresses it goes to.
    let filled = |name: &&&str| {
        let address = asked.sent.get(**name).and_then(Value::as_str);
        address.is_some_and(|address| !address.trim().is_empty())
    };
    let addresses = ["aanEmail", "ccEmail", "bccEmail"]
        .iter()
        .filter(filled)
        .count() as u64;
    let mut fields = Fields::of(answer)?;
    let sent = fields.count("sendCount")?;
    let failed = fields.count("errorCount")?;
    let why = fields.text("errorMessage")?;
    fields.nothing_else()?;
    match (sent, failed, why) {
        (Some(sent), None | Some(0), None) if sent > 0 && (sent == 1 || sent == addresses) => {
            Ok(Came::Done(json!({"sendCount": sent})))
        }
        // One error, of the one address there is.
        (None, Some(1), Some(why)) if addresses == 1 => Ok(Came::Refused(format!(
            "e-Boekhouden kon de mail niet versturen: {}",
            theirs(why)
        ))),
        (Some(0), Some(1..), None) => Ok(Came::Refused(
            "e-Boekhouden kon de mail niet versturen, en gaf geen uitleg".into(),
        )),
        (Some(0), _, Some(why)) => Ok(Came::Refused(format!(
            "e-Boekhouden kon de mail niet versturen: {}",
            theirs(why)
        ))),
        _ => Err(Odd),
    }
}

fn reminded(asked: &Asked<'_>, answer: Option<&Value>) -> Read<Came> {
    let posts = asked.sent["OpenPosten"].as_array().ok_or(Odd)?;
    let of: BTreeSet<u64> = posts
        .iter()
        .filter_map(|post| post["relatieId"].as_u64())
        .collect();
    let (relaties, invoices) = (of.len() as u64, posts.len() as u64);
    let mut fields = Fields::of(answer)?;
    let sent = fields.count("sendEmails")?.ok_or(Odd)?;
    let without = fields.count("noEmail")?.unwrap_or(0);
    fields.nothing_else()?;
    // It counts relaties or invoices, and it is not known which. Of one relatie the copies can be in it as well: they hide nobody. When they come to neither
    // somebody was left out without a word, or it counts something else. So that none went is certain only when it says why of each.
    let copy = asked.sent["KopieSturenNaar"].as_str();
    let copy = copy.is_some_and(|to| !to.trim().is_empty());
    let twice = |mails: u64| copy && relaties == 1 && without == 0 && sent == 2 * mails;
    let is_all = |many: u64| sent.checked_add(without) == Some(many) || twice(many);
    if !is_all(relaties) && !is_all(invoices) {
        // So that who reads the numbers can hold them against both.
        let of = match (relaties, invoices) {
            (1, 1) => "1 relatie met 1 factuur".to_owned(),
            (1, _) => format!("1 relatie met {invoices} facturen"),
            _ if relaties == invoices => format!("{relaties} relaties"),
            _ => format!("{relaties} relaties met {invoices} facturen"),
        };
        return Ok(Came::NotKnown(format!(
            "e-Boekhouden meldt {sent} verstuurd en {without} zonder e-mailadres, en het gaat om {of}"
        )));
    }
    Ok(Came::Done(json!({"sendEmails": sent, "noEmail": without})))
}

fn written_off(asked: &Asked<'_>, answer: Option<&Value>) -> Read<Came> {
    let posts = asked.sent.as_array().ok_or(Odd)?;
    let number = |post: &Value| post["factuurNummer"].as_str().map(str::to_owned);
    let wanted: Vec<String> = posts
        .iter()
        .map(|post| number(post).ok_or(Odd))
        .collect::<Read<_>>()?;
    let mut fields = Fields::of(answer)?;
    let done = fields.list("successIds")?.ok_or(Odd)?;
    let failed = fields.list("errorIds")?.unwrap_or_default();
    fields.nothing_else()?;
    let mut said: Vec<String> = Vec::new();
    for one in &done {
        said.push(one.as_str().ok_or(Odd)?.to_owned());
    }
    // A number shared by two customers identifies neither if only one write-off succeeded.
    let wanted = times(wanted.iter().map(String::as_str));
    let successes = times(said.iter().map(String::as_str));
    if successes
        .iter()
        .any(|(id, count)| wanted.get(id) != Some(count))
    {
        return Err(Odd);
    }
    let mut why = Vec::new();
    for one in &failed {
        let mut one = Fields::of(Some(one))?;
        let invoice = one.text("factuur")?.ok_or(Odd)?;
        let reason = one.text("errorMessage")?.unwrap_or_default();
        one.nothing_else()?;
        why.push(json!({"factuur": invoice, "errorMessage": reason}));
        said.push(invoice);
    }
    // Each that was asked, once, and nothing else. Two relaties can have the same number, and then it is there twice.
    (times(said.iter().map(String::as_str)) == wanted)
        .then_some(())
        .ok_or(Odd)?;
    Ok(Came::Done(json!({"successIds": done, "errorIds": why})))
}

fn settled(answer: Option<&Value>) -> Read<Came> {
    let mut fields = Fields::of(answer)?;
    let mut mutation = |name: &str| match fields.take(name) {
        // A number, or one that is written as a text.
        Some(Value::String(text)) => text.trim().parse().ok().filter(|n| *n > 0).ok_or(Odd),
        Some(number) => number.as_u64().filter(|n| *n > 0).ok_or(Odd),
        None => Err(Odd),
    };
    let first: u64 = mutation("mutatieNummer1")?;
    let second: u64 = mutation("mutatieNummer2")?;
    let ids = [fields.number("mutatieId1")?, fields.number("mutatieId2")?];
    fields.nothing_else()?;
    (first != second).then_some(()).ok_or(Odd)?;
    let mut all = json!({"mutatieNummer1": first, "mutatieNummer2": second});
    if let [Some(one), Some(two)] = ids {
        (one != two).then_some(()).ok_or(Odd)?;
        (all["mutatieId1"], all["mutatieId2"]) = (json!(one), json!(two));
    }
    Ok(Came::Done(all))
}

fn payment_file(asked: &Asked<'_>, answer: Option<&Value>) -> Read<Came> {
    let posts = asked.sent["openPosten"].as_array().ok_or(Odd)?;
    let to: Option<BTreeSet<u64>> = posts
        .iter()
        .map(|post| post["relatieId"].as_u64())
        .collect();
    let to = to.ok_or(Odd)?;
    // It is not known whether it counts the invoices or the payments, and it can pay several invoices of one relatie at once (sepa.rs). What the file pays is
    // held against what was asked before anybody has it.
    let many = to.len().max(1) as u64..=posts.len() as u64;
    let mut fields = Fields::of(answer)?;
    let errors = match fields.0.get("errors") {
        Some(Value::String(_)) => fields
            .text("errors")?
            .map(|one| theirs(one).to_string())
            .into_iter()
            .collect(),
        _ => fields.complaints("errors")?,
    };
    let file = fields.number("fileId")?;
    let paid = [fields.count("succesCount")?, fields.count("successCount")?];
    let paid = match paid {
        [Some(one), Some(two)] if one != two => return Err(Odd),
        [one, two] => one.or(two).unwrap_or(0),
    };
    // What the bank needs is read where the file goes there (`ing_verzending`).
    for name in [
        "filename",
        "aditFileName",
        "iban",
        "bankKoppel",
        "koppelId",
        "bunqId",
        "bunqMonetaryId",
    ] {
        fields.take(name);
    }
    fields.nothing_else()?;
    match (file, errors.is_empty()) {
        (Some(file), true) if many.contains(&paid) => {
            let mut all = answer.cloned().unwrap_or_default();
            all["fileId"] = json!(file);
            Ok(Came::Done(all))
        }
        (None, false) if paid == 0 => Ok(Came::Refused(format!(
            "e-Boekhouden heeft geen betaalopdrachten geëxporteerd: {}",
            errors.join("; ")
        ))),
        _ => Err(Odd),
    }
}

fn filed(answer: Option<&Value>) -> Read<Came> {
    let mut fields = Fields::of(answer)?;
    let id = fields.number("folderId")?;
    let saved = fields.flag("saved")?;
    let why = fields.text("errorMessage")?;
    fields.text("originalFileName")?;
    fields.flag("overwritten")?;
    fields.flag("scanned")?;
    fields.nothing_else()?;
    match (id, saved, why) {
        (Some(id), Some(true), None) => Ok(Came::Done(json!({"folderId": id, "saved": true}))),
        (None, Some(false), Some(why)) => Ok(Came::Refused(format!(
            "e-Boekhouden weigert het bestand: {}",
            theirs(why)
        ))),
        (None, Some(false), None) => Ok(Came::Refused(
            "e-Boekhouden heeft het bestand niet opgeslagen".into(),
        )),
        _ => Err(Odd),
    }
}

fn read_in(asked: &Asked<'_>, answer: Option<&Value>) -> Read<Came> {
    let many = asked.many.ok_or(Odd)?;
    let mut fields = Fields::of(answer)?;
    let new = fields.count("aangemaakt")?.ok_or(Odd)?;
    let double = fields.count("dubbel")?.unwrap_or(0);
    let maybe = fields.count("mogelijkDubbel")?.unwrap_or(0);
    let lines = fields.numbers("createdImports")?.unwrap_or_default();
    fields.nothing_else()?;
    // Each line that went is a new one or was there already, and each new one has its number.
    let agrees = lines.len() as u64 == new && new.checked_add(double) == Some(many) && maybe <= new;
    agrees.then_some(()).ok_or(Odd)?;
    Ok(Came::Done(json!({
        "aangemaakt": new, "dubbel": double, "mogelijkDubbel": maybe, "createdImports": lines,
    })))
}

fn ruled(asked: &Asked<'_>, answer: Option<&Value>) -> Read<Came> {
    let mut fields = Fields::of(answer)?;
    let all = fields.count("countImport")?.ok_or(Odd)?;
    let booked = fields.count("countMutatie")?.ok_or(Odd)?;
    let failed = fields.count("countErrors")?.ok_or(Odd)?;
    fields.nothing_else()?;
    let wanted = asked.sent["importIds"]
        .as_array()
        .map(|all| all.len() as u64);
    let agrees = wanted.is_none_or(|wanted| wanted == all)
        && booked.checked_add(failed).is_some_and(|told| told <= all);
    agrees.then_some(()).ok_or(Odd)?;
    Ok(Came::Done(
        json!({"countImport": all, "countMutatie": booked, "countErrors": failed}),
    ))
}

fn invoiced(asked: &Asked<'_>, answer: Option<&Value>) -> Read<Came> {
    let many = asked.many.ok_or(Odd)?;
    let mut fields = Fields::of(answer)?;
    let made = fields.numbers("createdIds")?.ok_or(Odd)?;
    let errors = fields.complaints("errorMessages")?;
    fields.nothing_else()?;
    ((made.len() + errors.len()) as u64 == many)
        .then_some(())
        .ok_or(Odd)?;
    match made.is_empty() {
        true => refused(errors.join("; ")),
        false => Ok(Came::Done(
            json!({"createdIds": made, "errorMessages": errors}),
        )),
    }
}

#[cfg(test)]
pub(crate) mod tests;
