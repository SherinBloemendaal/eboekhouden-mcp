//! The question an AI client puts to the user (Akkoord via de client), in as many parts as it takes to show all of
//! the proposal. A yes counts only for what was shown, so nothing is ever cut: what does not fit in one question
//! goes in the next one, and what does not fit in `PARTS` of them is not asked at all.

use crate::approvals::{Line, Proposal, Put, moment};
use crate::readable;

/// How long one question is at most, in characters: a client shows it in one card.
pub const LENGTH: usize = 2500;

/// How many questions one proposal may take.
pub const PARTS: usize = 5;

/// Why a proposal cannot be asked, and what can be done, in words the AI client and the user read.
pub fn too_long(tool: &str) -> String {
    // e-Boekhouden does these for everything at once, so there is no smaller part to ask for.
    let instead = match tool {
        "importregels_verwerken" => {
            "Dit gaat altijd over alle onverwerkte bankregels tegelijk, dus kleinere delen kunnen niet. Keur het goed in het venster van de EB MCP-app, of doe het in e-Boekhouden zelf; of boek eerst losse bankregels met mutatie_toevoegen, dan blijven er minder over."
        }
        "afschrijvingen_boeken" => {
            "Dit gaat altijd over alle afschrijvingen die klaarstaan, dus kleinere delen kunnen niet. Keur het goed in het venster van de EB MCP-app, of doe het in e-Boekhouden zelf."
        }
        "abonnementen_factureren" => {
            "Dit gaat altijd over alle abonnementen in de periode. Kies een kortere periode (venster) als dat kan. Anders: keur het goed in het venster van de EB MCP-app, of doe het in e-Boekhouden zelf."
        }
        "incassobestand_maken" => {
            "Dit gaat altijd over alle facturen die klaarstaan voor incasso, dus kleinere delen kunnen niet. Keur het goed in het venster van de EB MCP-app, of doe het in e-Boekhouden zelf."
        }
        _ => {
            "Vraag het in kleinere delen: minder facturen, regels of tekst tegelijk. Kan dat niet, keur het dan goed in het venster van de EB MCP-app, of doe het in e-Boekhouden zelf."
        }
    };
    format!(
        "Dit is te veel om helemaal te laten zien in hoogstens {PARTS} vragen, en een akkoord telt alleen voor wat is getoond. Er is niets gewijzigd. {instead}"
    )
}

/// The questions for a proposal as it is now, in their order, with how often it was put before. The yes to the last one, after a yes to each before it, is the
/// yes to the proposal. `None` when it does not fit.
pub fn parts(proposal: &Proposal, put: Put, now: u64) -> Option<Vec<String>> {
    let lines: Vec<Line> = proposal.lines.iter().map(short_label).collect();
    let age = if now.saturating_sub(proposal.asked_at) >= 60_000 {
        format!(
            ", gevraagd op {} ({} geleden)",
            moment(proposal.asked_at),
            readable::ago(proposal.asked_at, now)
        )
    } else {
        String::new()
    };
    let danger = if proposal.danger {
        "\nLet op: dit verwijdert iets, verlaat e-Boekhouden of grijpt diep in, en is niet terug te draaien."
    } else {
        ""
    };
    let again = if put.times > 1 {
        format!("\nGesteld: voor de {}e keer", put.times)
    } else {
        String::new()
    };
    let elsewhere = if put.elsewhere {
        "\nLet op: deze vraag komt uit een ander gesprek dan het gesprek dat de wijziging aanvroeg."
    } else {
        ""
    };
    let about = format!(
        "Account: {}\nVoorstel: {}, versie {}{age}{again}{elsewhere}{danger}",
        proposal.account, proposal.id, proposal.revision
    );
    let whole = format!(
        "EB MCP vraagt je akkoord voor een wijziging in e-Boekhouden.\n\n{}\n{about}{}",
        proposal.title,
        lines
            .iter()
            .map(|l| format!("\n{}: {}", l.label, readable::below(&l.value)))
            .collect::<String>()
    );
    if length(&whole) <= LENGTH {
        return Some(vec![whole]);
    }

    // Every part says which proposal it is of and what a yes to it does. A long title is a line like any other.
    let titled = length(&proposal.title) <= 200;
    let head = |n: usize, of: usize| {
        let yes = if n == of {
            "Dit is het laatste deel: met ja hierop, na een ja op elk deel ervoor, gaat het hele voorstel door."
        } else {
            "Dit is niet alles. Met ja zie je het volgende deel; er gebeurt nog niets."
        };
        let title = if titled {
            format!("{}\n", proposal.title)
        } else {
            String::new()
        };
        format!(
            "DEEL {n} VAN {of}. {yes}\n\nEB MCP vraagt je akkoord voor een wijziging in e-Boekhouden.\n\n{title}{about}"
        )
    };
    // The longest a head can be, so the room is the same whatever the number of parts turns out to be.
    let room = LENGTH.checked_sub(length(&head(9, 10)).max(length(&head(9, 9))))?;
    let title = (!titled).then(|| Line {
        label: "Wijziging".into(),
        value: proposal.title.clone(),
    });
    let mut bodies = vec![String::new()];
    for line in title.iter().chain(&lines) {
        let mut label = line.label.clone();
        let mut open = false;
        for one in line.value.split('\n') {
            let mut rest = one;
            loop {
                let body = bodies.last_mut()?;
                let start = if open {
                    "\n  | ".to_owned()
                } else {
                    format!("\n{label}: ")
                };
                let left = room.saturating_sub(length(body) + length(&start));
                if length(rest) <= left {
                    body.push_str(&start);
                    body.push_str(rest);
                    open = true;
                    break;
                }
                // It goes whole in the next part when it can be whole there, and only a text longer than a part is
                // cut, between two words.
                let next = format!("\n{} (vervolg): ", line.label);
                let fits_next = length(rest) + length(&next) <= room;
                if !fits_next && let Some(at) = readable::cut_at(rest, left) {
                    body.push_str(&start);
                    body.push_str(&rest[..at]);
                    rest = rest[at..].trim_start();
                    label = format!("{} (vervolg)", line.label);
                } else if body.is_empty() {
                    // Something that may not be cut and is longer than a whole part.
                    return None;
                } else if open {
                    label = format!("{} (vervolg)", line.label);
                }
                open = false;
                if bodies.len() == PARTS {
                    return None;
                }
                bodies.push(String::new());
            }
        }
    }
    let of = bodies.len();
    Some(
        bodies
            .iter()
            .enumerate()
            .map(|(at, body)| format!("{}{body}", head(at + 1, of)))
            .collect(),
    )
}

/// A label that is a text of its own goes to the value, which may be spread over parts.
fn short_label(line: &Line) -> Line {
    if length(&line.label) <= 150 {
        return line.clone();
    }
    Line {
        label: "Regel".into(),
        value: format!("{}: {}", line.label, line.value),
    }
}

fn length(text: &str) -> usize {
    text.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approvals::line;

    fn parts(proposal: &Proposal, now: u64) -> Option<Vec<String>> {
        super::parts(proposal, Put::default(), now)
    }

    /// The user reads how often he was asked before, and when it is another conversation that asks, in every part.
    #[test]
    fn says_how_often_it_was_put_and_from_where() {
        let short = proposal(vec![line("Aan", "info@deeik.example")]);
        let long = proposal(vec![line("Bericht", "woord ".repeat(900))]);
        let of = |proposal: &Proposal, times, elsewhere| {
            super::parts(proposal, Put { times, elsewhere }, 1).unwrap()
        };
        for proposal in [&short, &long] {
            for part in of(proposal, 1, false) {
                assert!(!part.contains("Gesteld:") && !part.contains("ander gesprek"));
            }
            for part in of(proposal, 3, false) {
                assert!(
                    part.contains("\nGesteld: voor de 3e keer") && !part.contains("ander gesprek")
                );
            }
            for part in of(proposal, 1, true) {
                assert!(
                    part.contains("\nLet op: deze vraag komt uit een ander gesprek"),
                    "{part}"
                );
            }
        }
        assert!(of(&long, 12, true).len() > 1);
    }

    fn proposal(lines: Vec<Line>) -> Proposal {
        serde_json::from_value(serde_json::json!({
            "id": 5, "accountId": uuid::Uuid::nil(), "account": "Studio Noord", "client": "Claude",
            "tool": "factuur_mailen", "title": "Mail", "danger": true, "askedAt": 0, "lines": lines, "revision": 3
        }))
        .unwrap()
    }

    /// The lines of all parts together, with what is only there to show them left out.
    fn put_together(parts: &[String]) -> String {
        parts
            .iter()
            .map(|p| p.split("niet terug te draaien.").nth(1).unwrap())
            .collect::<String>()
            .replace("\n  | ", "\n")
    }

    #[test]
    fn what_fits_is_one_question() {
        let one = parts(&proposal(vec![line("Aan", "info@deeik.example")]), 1).unwrap();
        assert_eq!(one.len(), 1);
        assert!(one[0].starts_with("EB MCP vraagt je akkoord"));
        assert!(one[0].ends_with("\nAan: info@deeik.example"));
        assert!(one[0].contains("Voorstel: 5, versie 3"));
    }

    /// Twenty invoices with an address and an IBAN each: every line is whole, in one of the parts.
    #[test]
    fn a_long_list_is_shown_whole_in_parts() {
        let lines: Vec<Line> = (0..20)
            .map(|n| {
                line(
                    &format!("Factuur F000{n:02}"),
                    format!("€ 1.2{n:02},00 naar Bakkerij Jansen en Zonen te Utrecht, NL91ABNA0417164300, administratie+{n}@jansen.example, vervalt op 01-10-2026, kenmerk 2026-{n:04}"),
                )
            })
            .collect();
        let asked = parts(&proposal(lines.clone()), 1).unwrap();
        assert!((2..=3).contains(&asked.len()), "{}", asked.len());
        for (at, part) in asked.iter().enumerate() {
            assert!(length(part) <= LENGTH);
            assert!(part.starts_with(&format!("DEEL {} VAN {}.", at + 1, asked.len())));
            let last = at + 1 == asked.len();
            assert_eq!(part.contains("het laatste deel"), last);
            assert_eq!(part.contains("er gebeurt nog niets"), !last);
            assert!(part.contains("Account: Studio Noord\nVoorstel: 5, versie 3"));
        }
        for l in &lines {
            let whole = format!("\n{}: {}", l.label, l.value);
            assert_eq!(
                asked.iter().filter(|p| p.contains(&whole)).count(),
                1,
                "{whole}"
            );
        }
    }

    /// A long mail is shown to its last word, and nothing in it that money or a click goes to is cut through.
    #[test]
    fn a_long_text_is_shown_to_its_last_word() {
        let mut text = String::new();
        for n in 0..260 {
            text.push_str(&format!("Dit is zin {n}. "));
            if n % 9 == 0 {
                text.push_str("Betaal € 1.284,29 op NL91 ABNA 0417 1643 00 via https://betaal.example/een/lang/adres?n=1 vandaag. ");
            }
        }
        let text = text.trim().to_owned();
        let asked = parts(
            &proposal(vec![
                line("Aan", "x"),
                line("Bericht", &text),
                line("Einde", "ja"),
            ]),
            1,
        )
        .unwrap();
        assert!((3..=PARTS).contains(&asked.len()));
        let all = put_together(&asked).replace("\nBericht (vervolg): ", " ");
        assert_eq!(all, format!("\nAan: x\nBericht: {text}\nEinde: ja"));
        let count = |what: &str| asked.iter().map(|p| p.matches(what).count()).sum::<usize>();
        for whole in [
            "€ 1.284,29",
            "NL91 ABNA 0417 1643 00",
            "https://betaal.example/een/lang/adres?n=1",
        ] {
            assert_eq!(count(whole), text.matches(whole).count(), "{whole}");
        }
    }

    /// Who has more lines in a value reads that they belong to it, also in the next part.
    #[test]
    fn a_further_line_has_its_mark_in_every_part() {
        let text: Vec<String> = (0..300)
            .map(|n| format!("Account: ander account {n}"))
            .collect();
        let asked = parts(&proposal(vec![line("Bericht", text.join("\n"))]), 1).unwrap();
        assert!(asked.len() > 1);
        for part in &asked {
            for one in part.lines().filter(|l| l.contains("ander account")) {
                assert!(
                    one.starts_with("  | ") || one.starts_with("Bericht"),
                    "{one}"
                );
            }
        }
    }

    /// Where there are no smaller parts to ask for, the refusal does not send anybody there.
    #[test]
    fn says_what_can_be_done_when_it_is_too_long() {
        for tool in [
            "importregels_verwerken",
            "afschrijvingen_boeken",
            "incassobestand_maken",
        ] {
            let why = too_long(tool);
            assert!(
                !why.contains("Vraag het in kleinere delen")
                    && why.contains("venster van de EB MCP-app")
                    && why.contains("e-Boekhouden zelf"),
                "{why}"
            );
        }
        assert!(too_long("facturen_mailen").contains("Vraag het in kleinere delen"));
    }

    #[test]
    fn what_does_not_fit_is_not_asked() {
        assert!(parts(&proposal(vec![line("Bericht", "woord ".repeat(2500))]), 1).is_none());
        // One address longer than a part cannot be whole anywhere.
        let link = format!("https://evil.example/{}", "x".repeat(3000));
        assert!(parts(&proposal(vec![line("Links", &link)]), 1).is_none());
        // A long title and a long label are shown like any other text.
        let mut long = proposal(vec![line(&"l".repeat(400), "waarde")]);
        long.title = "t".repeat(2400);
        let asked = parts(&long, 1).unwrap();
        let all: String = asked.concat();
        assert!(all.matches('t').count() >= 2400);
        assert!(all.contains(&"l".repeat(400)));
    }
}
