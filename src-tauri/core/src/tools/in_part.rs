//! What is missing of a change that is done, in the words of the history (`Record::note`): e-Boekhouden did a part of what was asked and refused the rest. The
//! AI client reads the same in the answer of the tool.

use serde_json::{Value, json};

/// For what is in none of the words here: it is never left out that something is missing.
pub(super) const SOMETHING: &str = "Dit is gedaan, maar niet helemaal zoals het was gevraagd, of dat is niet zeker. Kijk in e-Boekhouden wat er staat voordat iemand het opnieuw probeert.";

/// Said with a file that is made and that nobody looked into (`missing_file`).
pub(super) const NOT_CHECKED: &str = "nagekeken";

/// What e-Boekhouden refused of open posts, of subscriptions that are invoiced and of the rules over bank lines (answer.rs, `in_part`).
pub(super) fn refused(data: &Value) -> Option<String> {
    let texts = |name: &str| -> Vec<&str> {
        let all = data[name].as_array().into_iter().flatten();
        all.filter_map(Value::as_str).collect()
    };
    let many = |name: &str| data[name].as_array().map_or(0, Vec::len);
    if data.get("afgeboekt").is_some() && many("fouten") > 0 {
        return Some(format!(
            "Afgeboekt: {}. Niet afgeboekt: {}.",
            many("afgeboekt"),
            texts("fouten").join("; ")
        ));
    }
    if data.get("createdIds").is_some() && many("errorMessages") > 0 {
        return Some(format!(
            "Facturen gemaakt: {}. Niet gemaakt: {}, want e-Boekhouden meldt: {}.",
            many("createdIds"),
            many("errorMessages"),
            texts("errorMessages").join("; ")
        ));
    }
    let failed = data["countErrors"].as_u64().filter(|many| *many > 0)?;
    Some(format!(
        "Door de importregels geboekt: {}. Niet gelukt: {failed}; die staan nog bij de onverwerkte bankregels.",
        data["countMutatie"].as_u64().unwrap_or(0)
    ))
}

/// A made file that could not be checked or saved. The server may still have sent a checked payment file to ING.
pub(super) fn missing_file(data: &Value) -> Option<String> {
    let checked = data.get(NOT_CHECKED) != Some(&json!(false));
    if checked && data.get("opgeslagen") != Some(&json!(false)) {
        return None;
    }
    let why = if checked {
        "EB MCP heeft het bestand nagekeken, maar niet opgeslagen."
    } else {
        "EB MCP kon het bestand niet ophalen en heeft niet kunnen nakijken wat erin staat. Controleer de rekeningen en bedragen voordat het naar de bank gaat."
    };
    let get = if data["gemaakt"] == true {
        "De facturen staan niet meer klaar voor incasso. Haal het bestaande bestand op in e-Boekhouden onder Facturen > Incassobestand > Oude incassobestanden."
    } else {
        "Haal het bestaande bestand op in e-Boekhouden onder Boekhouden > Invoeren > Importeren > Nieuwe gegevens > Betaal- of incassobestand selecteren."
    };
    let sent = if data["naar_bank"]["uitkomst"] == "verstuurd" && data["naar_bank"]["bank"] == "ING"
    {
        " Het bestand staat klaar in Mijn ING Zakelijk. Bied het niet opnieuw aan."
    } else {
        ""
    };
    Some(format!("{why}{sent} {get}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_local_copy_does_not_mean_ing_needs_another_file() {
        let note = missing_file(&json!({
            "opgeslagen": false,
            "naar_bank": {"uitkomst": "verstuurd", "bank": "ING"}
        }))
        .unwrap();
        assert!(
            note.contains("niet opgeslagen")
                && note.contains("Mijn ING Zakelijk")
                && note.contains("niet opnieuw"),
            "{note}"
        );
    }

    #[test]
    fn it_names_what_was_refused() {
        for (data, says) in [
            (
                json!({"afgeboekt": ["F1"], "fouten": ["factuur «F2»: «Periode is afgesloten»"]}),
                "Niet afgeboekt: factuur «F2»: «Periode is afgesloten».",
            ),
            (
                json!({"createdIds": [5], "errorMessages": ["«Geen btw-code»"]}),
                "Niet gemaakt: 1, want e-Boekhouden meldt: «Geen btw-code».",
            ),
            (
                json!({"countImport": 3, "countMutatie": 2, "countErrors": 1}),
                "geboekt: 2. Niet gelukt: 1;",
            ),
        ] {
            let said = refused(&data).unwrap();
            assert!(said.contains(says), "{said}");
        }
        for whole in [
            json!({"afgeboekt": ["F1"], "fouten": []}),
            json!({"createdIds": [5], "errorMessages": []}),
            json!({"countImport": 3, "countMutatie": 2, "countErrors": 0}),
            json!({"fouten": ["iets anders"]}),
            json!(true),
            Value::Null,
        ] {
            assert_eq!(refused(&whole), None, "{whole}");
            assert_eq!(missing_file(&whole), None, "{whole}");
        }
        assert!(missing_file(&json!({"gemaakt": true, "nagekeken": false})).is_some());
    }
}
