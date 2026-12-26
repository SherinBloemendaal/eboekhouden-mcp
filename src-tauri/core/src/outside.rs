//! Which tools reach outside the administration, and why: `openWorldHint` of each. A program between an AI client and this server, such as
//! hando, asks the owner for a heavier yes by it. So it is never lighter than what the tool does, and each tool says it: `true` or `false`.
//!
//! **Outside** is everybody but the users of the administration: a customer, a bank, the Belastingdienst, an accountant, a register, and
//! e-Boekhouden itself as the company that sends its own bills. An accountant can have a sign-in of their own and see the books by it: that is
//! no reason, but what is sent to them is. That a tool talks to e-Boekhouden is not outside: all of them do.
//!
//! **A tool reaches outside** when somebody there gets or sees something by it, or can, without another yes of the owner:
//!
//! - now: a mail, a file for the bank, a question to a register;
//! - later, by itself: a subscription can be set to make its invoices and mail them on their day. What changes the words, the amounts or the
//!   address of those is read by a customer, and nobody is asked again.
//!
//! When it depends on what is given, or when it is not known what e-Boekhouden does with it, it reaches outside. The rest stays within: a
//! booking, a ledger account, an invoice that is made and not sent. A test holds the tools to these lists (tools.rs): one that changes something
//! stands in one of the two, so nobody calls it light without a reason.

/// The tools that reach outside, each with the reason.
pub const REACHES: &[(&str, &str)] = &[
    // Now.
    ("factuur_mailen", "mails an invoice to a customer"),
    ("facturen_mailen", "mails invoices to customers"),
    ("offerte_mailen", "mails a quotation to a customer"),
    ("aanmaning_versturen", "mails a reminder to a customer"),
    ("peppol_versturen", "sends an invoice over Peppol"),
    (
        "betaalbestand_maken",
        "makes a file with payments for the bank, and can send it there",
    ),
    (
        "incassobestand_maken",
        "makes a file for the bank that takes money from customers",
    ),
    ("bericht_versturen", "sends a message to the accountant"),
    (
        "controleopdracht_aanvragen",
        "asks the accountant to check the books",
    ),
    (
        "controleopdracht_beoordelen",
        "gives a customer the judgement of their accountant",
    ),
    (
        "btwaangifte_betaallink",
        "makes a link with which a tax return is paid",
    ),
    (
        "inloggen",
        "begins a session at e-Boekhouden, which can send a mail about it",
    ),
    ("kvk_zoeken", "asks the register of the KVK"),
    ("kvk_adres", "asks the register of the KVK"),
    (
        "get",
        "can ask any path that reads, also those that ask the KVK, look up an address or check a vat number",
    ),
    // Carries out whatever waits.
    (
        "akkoord_geven",
        "carries out a change that waits, whichever it is",
    ),
    (
        "akkoord_opnieuw_vragen",
        "carries out a change that waits once the user says yes, also one that sends",
    ),
    // Later, by itself: the subscriptions, and what their invoices are made of.
    (
        "abonnement_toevoegen",
        "can be set to make and mail its invoices by itself",
    ),
    (
        "abonnement_wijzigen",
        "can be set to make and mail its invoices by itself, and changes what they say",
    ),
    (
        "abonnementen_factureren",
        "makes the invoices of all subscriptions that are due, also of those that mail theirs",
    ),
    (
        "artikel_wijzigen",
        "can change the text and the price in every subscription with that product",
    ),
    (
        "eenheid_wijzigen",
        "its name stands on the invoices that a subscription mails",
    ),
    (
        "eenheid_verwijderen",
        "its name stands on the invoices that a subscription mails, and what comes in its place is not known",
    ),
    (
        "artikel_verwijderen",
        "can stand on a line of a subscription, and what becomes of that line is not known",
    ),
    (
        "relatie_verwijderen",
        "can have a subscription that mails its invoices, and what becomes of that is not known",
    ),
    (
        "relatie_wijzigen",
        "its address and its name are those of the invoices that a subscription mails",
    ),
    (
        "bedrijfsgegevens_wijzigen",
        "name, address and bank account stand on what customers get, and e-Boekhouden knows its own customer by them",
    ),
    (
        "sjabloon_wijzigen",
        "the layout of what customers get, with the bank account they pay to",
    ),
    (
        "sjabloon_verwijderen",
        "the layout of what customers get, and what comes in its place is not known",
    ),
    (
        "emailsjabloon_wijzigen",
        "the text of the mail with which a subscription sends its invoices",
    ),
    (
        "emailsjabloon_verwijderen",
        "the text of the mail with which a subscription sends its invoices, and what comes in its place is not known",
    ),
    (
        "factuuradres_wijzigen",
        "where e-Boekhouden mails its own bills from then on",
    ),
    // Not known what e-Boekhouden does with it.
    (
        "factuur_wijzigen",
        "gives back the marks for mail, post and Peppol that somebody set on the invoice, and what they do is not known",
    ),
    (
        "factuur_verwerken",
        "processes an invoice that can have a mark for mail, post or Peppol, and what that does is not known",
    ),
    (
        "uren_factureren",
        "can make invoices that are set ready for mail, for post or to take the money, as the settings say",
    ),
    (
        "uren_bij_factuur",
        "adds to an invoice that can have a mark for mail, post or Peppol, and what that does is not known",
    ),
    (
        "uren_factuurinstellingen_wijzigen",
        "says whether those invoices are set ready for mail, for post or to take the money",
    ),
    (
        "bericht",
        "opening a message can mark it as read, and whether its sender sees that is not known",
    ),
    (
        "bericht_gelezen",
        "marks a message as read, and whether its sender sees that is not known",
    ),
    (
        "bericht_archiveren",
        "moves a message out of the inbox, and whether its sender sees that is not known",
    ),
];

/// The tools that change something and stay within, by the reason.
pub const STAYS: &[(&str, &[&str])] = &[
    (
        "books, or changes what is booked, and nothing more: a reminder or a payment is another tool",
        &[
            "mutatie_toevoegen",
            "mutatie_wijzigen",
            "mutatie_verwijderen",
            "openpost_afboeken",
            "openposten_verrekenen",
            "beginbalans_wijzigen",
            "vastactief_toevoegen",
            "vastactief_wijzigen",
            "vastactief_verwijderen",
            "afschrijvingen_boeken",
        ],
    ),
    (
        "a line of the bank, or a rule that books those",
        &[
            "afschrift_inlezen",
            "bankregel_opmerking_wijzigen",
            "importregel_toevoegen",
            "importregel_wijzigen",
            "importregel_verwijderen",
            "importregels_verwerken",
        ],
    ),
    (
        "a code, a name or a group that is on nothing a customer gets",
        &[
            "grootboekrekening_toevoegen",
            "grootboekrekening_wijzigen",
            "grootboekrekening_verwijderen",
            "rekeninggroep_toevoegen",
            "rekeninggroep_wijzigen",
            "rekeninggroep_verwijderen",
            "kostenplaats_toevoegen",
            "kostenplaats_wijzigen",
            "kostenplaats_verwijderen",
            "artikelgroep_toevoegen",
            "artikelgroep_wijzigen",
            "artikelgroep_verwijderen",
        ],
    ),
    (
        "a file in the archive of the administration, that hangs on no mail",
        &[
            "archief_uploaden",
            "archief_koppelen",
            "archief_ontkoppelen",
            "archief_verwijderen",
        ],
    ),
    (
        "new, and used by nothing before somebody picks it in another change",
        &[
            "relatie_toevoegen",
            "artikel_toevoegen",
            "eenheid_toevoegen",
            "sjabloon_toevoegen",
            "emailsjabloon_toevoegen",
            "standaardfactuur_toevoegen",
        ],
    ),
    (
        "what a new invoice can begin with, and no subscription refers to it",
        &["standaardfactuur_wijzigen", "standaardfactuur_verwijderen"],
    ),
    (
        "makes an invoice without a mark for mail, post, Peppol or direct debit",
        &[
            "factuur_toevoegen",
            "factuur_crediteren",
            "offerte_factureren",
        ],
    ),
    (
        "takes something away, and nothing goes out in its place",
        &["factuur_verwijderen", "abonnement_verwijderen"],
    ),
    (
        "a quotation and what is written down about it: mailing it is another tool",
        &[
            "offerte_toevoegen",
            "offerte_wijzigen",
            "offerte_verwijderen",
            "offerte_voortgang_toevoegen",
            "offerte_voortgang_wijzigen",
            "offerte_voortgang_verwijderen",
            "offerte_agenda_toevoegen",
            "offerte_agenda_wijzigen",
            "offerte_agenda_verwijderen",
        ],
    ),
    (
        "hours and what they are written on: they get on an invoice by another tool",
        &[
            "uur_toevoegen",
            "uur_wijzigen",
            "uur_verwijderen",
            "project_toevoegen",
            "project_wijzigen",
            "project_verwijderen",
            "activiteit_toevoegen",
            "activiteit_wijzigen",
            "activiteit_verwijderen",
        ],
    ),
    (
        "books or prepares a tax return, and no tool can file one (`refuse_filing`)",
        &[
            "btwaangifte_verwerken",
            "btwaangifte_verschil_negeren",
            "suppletie_verwerken",
            "icp_opgave_openen",
            "icp_opgave_wijzigen",
            "icp_regel_toevoegen",
            "icp_regel_wijzigen",
            "icp_regel_verwijderen",
        ],
    ),
    (
        "takes a proposal back that waits here, and asks e-Boekhouden nothing",
        &["akkoord_intrekken"],
    ),
];

/// Whether a tool reaches outside.
pub fn reaches(tool: &str) -> bool {
    REACHES.iter().any(|(name, _)| *name == tool)
}
