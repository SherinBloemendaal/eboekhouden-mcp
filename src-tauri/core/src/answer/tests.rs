//! Every operation with every kind of answer that is not what is written down for it. And that nothing goes to e-Boekhouden without being in the list.

use super::*;

/// What is asked and what is answered, for each shape: when it is done, and when it surely is not.
struct Example {
    sent: Value,
    many: Option<u64>,
    done: Vec<Value>,
    no: Vec<Value>,
    /// The fields without which it still is a good answer.
    may_miss: &'static [&'static str],
    /// The answer is the record itself: it has fields that are not known here.
    is_record: bool,
}

fn example(shape: Shape) -> Example {
    let of = |sent: Value, done: &[Value], no: &[Value], may_miss| Example {
        sent,
        many: None,
        done: done.to_vec(),
        no: no.to_vec(),
        may_miss,
        is_record: false,
    };
    let record = |done: &[Value], no: &[Value]| Example {
        is_record: true,
        ..of(json!({"id": 5, "naam": "Tol"}), done, no, &["naam"])
    };
    let (yes, no) = (json!(true), [json!(false)]);
    match shape {
        Shape::Made(["project.id", _]) => {
            record(&[json!({"project": {"id": 14}}), json!({"id": 14})], &[])
        }
        Shape::Made([name, ..]) => record(&[json!({*name: 5, "naam": "Tol"})], &[]),
        Shape::Made([]) => unreachable!(),
        Shape::MadeOrYes => record(&[json!({"id": 5, "naam": "Tol"}), yes], &no),
        Shape::Saved => record(&[json!({"id": 5, "naam": "Tol"}), yes], &no),
        Shape::Yes => of(json!({}), &[yes], &no, &[]),
        Shape::Gone => of(Value::Null, &[yes, Value::Null], &no, &[]),
        Shape::Booked => of(json!({}), &[json!([4001, 4002])], &[], &[]),
        Shape::Processed => of(
            json!({"factuurIds": [12]}),
            &[json!({"verwerkt": 1, "errors": [], "invoicesWithDivergentGbid": 0})],
            &[
                json!({"verwerkt": 0, "errors": [], "invoicesWithDivergentGbid": 1}),
                json!({"verwerkt": 0, "errors": ["Dicht"]}),
                json!({"verwerkt": 0, "errors": [{"message": "Dicht"}]}),
            ],
            &["errors", "invoicesWithDivergentGbid"],
        ),
        Shape::Removed => of(
            json!([41]),
            &[json!({"removedIds": [41], "errorMessages": [], "notFoundIds": []})],
            &[
                json!({"removedIds": [], "errorMessages": ["Dicht"]}),
                json!({"removedIds": [], "notFoundIds": [41]}),
            ],
            &["errorMessages", "notFoundIds"],
        ),
        Shape::Mailed => of(
            json!({"aanEmail": "a@b.example", "ccEmail": null, "bccEmail": ""}),
            &[json!({"sendCount": 1, "errorCount": 0, "errorMessage": ""})],
            &[
                json!({"sendCount": 0, "errorCount": 1, "errorMessage": "SMTP"}),
                json!({"errorCount": 1, "errorMessage": "SMTP"}),
                json!({"sendCount": 0, "errorCount": 1}),
                json!({"sendCount": 0, "errorMessage": "SMTP"}),
            ],
            &["errorCount", "errorMessage"],
        ),
        Shape::Reminded => of(
            json!({"OpenPosten": [{"factuur": "F1", "relatieId": 1}, {"factuur": "F2", "relatieId": 2}, {"factuur": "F3", "relatieId": 2}]}),
            &[
                json!({"sendEmails": 2, "noEmail": 0}),
                json!({"sendEmails": 1, "noEmail": 1}),
                json!({"sendEmails": 0, "noEmail": 2}),
                json!({"sendEmails": 0, "noEmail": 3}),
            ],
            &[],
            &["noEmail"],
        ),
        Shape::WrittenOff => of(
            json!([{"factuurNummer": "F1"}, {"factuurNummer": "F2"}]),
            &[
                json!({"successIds": ["F1", "F2"], "errorIds": []}),
                json!({"successIds": ["F1", "F2"]}),
                json!({"successIds": ["F2"], "errorIds": [{"factuur": "F1", "errorMessage": "Dicht"}]}),
                json!({"successIds": [], "errorIds": [{"factuur": "F1", "errorMessage": "Dicht"}, {"factuur": "F2", "errorMessage": "Dicht"}]}),
            ],
            &[],
            &["errorIds"],
        ),
        Shape::Settled => of(
            json!({}),
            &[
                json!({"mutatieNummer1": 5001, "mutatieNummer2": 5002, "mutatieId1": 71, "mutatieId2": 72}),
            ],
            &[],
            &["mutatieId1", "mutatieId2"],
        ),
        Shape::PaymentFile => of(
            json!({"openPosten": [{"factuur": "F1", "relatieId": 7}, {"factuur": "F2", "relatieId": 8}]}),
            &[
                json!({"aditFileName": "a", "bankKoppel": "ING", "bunqId": 0, "bunqMonetaryId": 0, "fileId": 4411, "filename": "b.xml", "iban": "NL", "koppelId": 9, "succesCount": 2}),
            ],
            &[
                json!({"fileId": 0, "succesCount": 0, "errors": ["IBAN ontbreekt"]}),
                json!({"errors": "IBAN ontbreekt"}),
            ],
            &[
                "aditFileName",
                "bankKoppel",
                "bunqId",
                "bunqMonetaryId",
                "filename",
                "iban",
                "koppelId",
            ],
        ),
        Shape::DebitFile => of(Value::Null, &[json!("incasso.xml")], &[], &[]),
        Shape::Filed => of(
            json!({}),
            &[
                json!({"folderId": 77, "originalFileName": "bon.pdf", "overwritten": false, "saved": true, "scanned": false}),
            ],
            &[
                json!({"errorMessage": "Vol", "originalFileName": "bon.pdf", "overwritten": false, "saved": false, "scanned": false}),
                json!({"saved": false}),
            ],
            &["originalFileName", "overwritten", "scanned"],
        ),
        Shape::HandedOver => of(
            json!({}),
            &[json!({"fileId": 5, "customFileId": 6, "fileFormat": "CSV_SEMIL"})],
            &[
                json!({"fileId": 5, "customFileId": 0, "fileFormat": "MT940"}),
                json!({}),
                json!(true),
            ],
            &["fileFormat"],
        ),
        Shape::ReadIn => Example {
            many: Some(3),
            ..of(
                json!({}),
                &[
                    json!({"dubbel": 1, "mogelijkDubbel": 1, "aangemaakt": 2, "createdImports": [7, 8]}),
                    json!({"dubbel": 3, "mogelijkDubbel": 0, "aangemaakt": 0, "createdImports": []}),
                    json!({"dubbel": 3, "mogelijkDubbel": 0, "aangemaakt": 0}),
                ],
                &[],
                &["mogelijkDubbel"],
            )
        },
        Shape::Ruled => of(
            json!({"importIds": [7, 8, 9]}),
            &[json!({"countImport": 3, "countMutatie": 2, "countErrors": 1})],
            &[],
            &[],
        ),
        Shape::Invoiced => Example {
            many: Some(2),
            ..of(
                json!({}),
                &[
                    json!({"createdIds": [91, 92], "errorMessages": []}),
                    json!({"createdIds": [91], "errorMessages": ["Geen e-mailadres"]}),
                    json!({"createdIds": [91, 92]}),
                ],
                &[json!({"createdIds": [], "errorMessages": ["Dicht", "Dicht"]})],
                &[],
            )
        },
        Shape::Opened => Example {
            is_record: true,
            ..of(
                Value::Null,
                &[
                    json!({"id": 55, "eaPeriod": "2026K3"}),
                    json!({"id": 55, "eaPeriod": 20263}),
                ],
                &[Value::Null],
                &["id"],
            )
        },
        Shape::PayLink => of(
            Value::Null,
            &[json!({"startPaymentUrl": "https://betalen.example/5"})],
            &[
                json!({}),
                Value::Null,
                json!({"startPaymentUrl": "javascript:1"}),
            ],
            &[],
        ),
    }
}

/// A good answer to this request, for a stand-in that takes whatever comes. `None` when no answer is.
pub(crate) fn good(method: &str, path: &str, sent: &Value) -> Option<Value> {
    let shape = operation(method, path)?.shape;
    let ids = |all: &Value| all.as_array().map_or(0, Vec::len);
    Some(match shape {
        Shape::Removed => json!({"removedIds": sent, "errorMessages": [], "notFoundIds": []}),
        Shape::Reminded => {
            let of = sent["OpenPosten"].as_array().into_iter().flatten();
            let of: BTreeSet<u64> = of.filter_map(|post| post["relatieId"].as_u64()).collect();
            json!({"sendEmails": of.len(), "noEmail": 0})
        }
        Shape::WrittenOff => {
            let of = sent.as_array().into_iter().flatten();
            let of: Vec<&Value> = of.map(|post| &post["factuurNummer"]).collect();
            json!({"successIds": of, "errorIds": []})
        }
        Shape::PaymentFile => json!({"fileId": 4411, "succesCount": ids(&sent["openPosten"])}),
        Shape::Ruled => {
            json!({"countImport": ids(&sent["importIds"]), "countMutatie": 0, "countErrors": 0})
        }
        // The record under the number that was sent, or without a number `true`.
        Shape::Saved => json!(true),
        shape => example(shape).done.first()?.clone(),
    })
}

fn way_of(operation: &Operation) -> (&str, String) {
    let (method, path) = operation.way.split_once(' ').unwrap();
    (method, path.replace('*', "7"))
}

fn read_by(operation: &Operation, of: &Example, answer: &Value) -> Came {
    let (method, path) = way_of(operation);
    // `null` in the examples stands for an answer without a body, and that is read as `null` is.
    let read = read(method, &path, Some(&of.sent), of.many, Some(answer));
    if answer.is_null() {
        assert_eq!(
            super::read(method, &path, Some(&of.sent), of.many, None),
            read
        );
    }
    read
}

#[test]
fn each_operation_knows_what_is_done_and_what_is_not() {
    for operation in OPERATIONS {
        let of = example(operation.shape);
        for answer in &of.done {
            let came = read_by(operation, &of, answer);
            assert!(
                matches!(came, Came::Done(_)),
                "{}: {answer} {came:?}",
                operation.way
            );
        }
        for answer in &of.no {
            let came = read_by(operation, &of, answer);
            assert!(
                matches!(came, Came::Refused(_)),
                "{}: {answer} {came:?}",
                operation.way
            );
        }
        assert!(!of.done.is_empty(), "{}", operation.way);
    }
}

/// Of each good answer that tells of something that was refused it is known that it is done in part, and of no other. A new field with such a word falls here.
#[test]
fn what_is_done_in_part_is_known_as_that() {
    let mut seen = BTreeSet::new();
    for operation in OPERATIONS {
        let of = example(operation.shape);
        for answer in &of.done {
            let Came::Done(done) = read_by(operation, &of, answer) else {
                panic!("{}: {answer}", operation.way);
            };
            let fields = done.as_object().into_iter().flatten();
            let told = fields.filter(|(name, value)| {
                let name = name.to_lowercase();
                let is_word = ["error", "fail", "notfound", "noemail"];
                is_word.iter().any(|word| name.contains(word))
                    && **value != json!(0)
                    && **value != json!([])
                    && **value != json!("")
                    && !value.is_null()
            });
            let told = told.count() > 0;
            assert_eq!(in_part(&done), told, "{}: {done}", operation.way);
            if told {
                seen.insert(operation.way);
            }
        }
    }
    let all = [
        "HUB factuur/abonnementenfactureren/create",
        "POST OpenPost/aanmaning",
        "POST import/verwerk",
        "POST openpost/wegboeken",
    ];
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), all);
}

/// What nothing says of a change: of other types, empty, or about something else. None of it is a yes, and it is a no only where that is written down.
#[test]
fn an_answer_of_no_known_shape_is_not_known() {
    let odd = [
        json!({}),
        json!([]),
        json!([null]),
        json!([1, 1]),
        json!([0]),
        json!(["1"]),
        json!(0),
        json!(1),
        json!(-1),
        json!(1.5),
        json!(""),
        json!(" "),
        json!("true"),
        json!("false"),
        json!({"iets": 1}),
        json!({"message": "x"}),
        json!("Geen facturen gevonden"),
        json!(".xml"),
        json!({"succes": true}),
        json!({"succes": false, "melding": "Dicht"}),
        json!({"errorCount": 1, "errorMessage": "SMTP"}),
        json!({"id": 0}),
        json!({"id": null}),
        json!({"id": "5"}),
        json!({"id": -5}),
        json!({"id": 6, "errorMessage": "x"}),
        json!({"id": 6, "ID": 7}),
        Value::Null,
        json!(true),
        json!(false),
    ];
    for operation in OPERATIONS {
        let of = example(operation.shape);
        for answer in &odd {
            let expected = (of.done.contains(answer), of.no.contains(answer));
            let came = read_by(operation, &of, answer);
            // Of these nothing is in the books or paid.
            let harmless = matches!(operation.shape, Shape::HandedOver | Shape::PayLink);
            match came {
                Came::Done(_) => assert!(expected.0, "{}: {answer}", operation.way),
                Came::Refused(_) => assert!(expected.1 || harmless, "{}: {answer}", operation.way),
                Came::NotKnown(_) => assert!(
                    !expected.0 && !expected.1 && !harmless,
                    "{}: {answer}",
                    operation.way
                ),
            }
        }
    }
}

/// Every field of every good answer once left out, once of each other type, once said twice in two ways, once one more or less; and beside it whatever speaks
/// against it. Then it is no yes any more. Nor does a no stay one when something beside it says that it was done.
#[test]
fn an_answer_with_one_thing_wrong_is_not_known() {
    let mut tried = 0;
    for operation in OPERATIONS {
        let of = example(operation.shape);
        let known = |answer: &Value| of.done.contains(answer) || of.no.contains(answer);
        for good in of.done.iter().filter(|one| one.is_object()) {
            let fields = good.as_object().unwrap();
            let mut never = |answer: Value, why: &str| {
                if known(&answer) {
                    return;
                }
                tried += 1;
                let came = read_by(operation, &of, &answer);
                let harmless = matches!(operation.shape, Shape::HandedOver | Shape::PayLink);
                match came {
                    Came::Done(_) => panic!("{} done, {why}: {answer}", operation.way),
                    Came::Refused(_) if !harmless => {
                        panic!("{} refused, {why}: {answer}", operation.way)
                    }
                    _ => {}
                }
            };
            for (name, said) in fields {
                let free = of.is_record
                    && !matches!(name.as_str(), "id" | "mutNr" | "eaPeriod" | "project");
                if free {
                    continue;
                }
                let with = |value: Value| {
                    let mut answer = good.clone();
                    answer[name] = value;
                    answer
                };
                if !of.may_miss.contains(&name.as_str()) {
                    let mut without = good.clone();
                    without.as_object_mut().unwrap().remove(name);
                    // Null is as if it is not there.
                    if !known(&without) {
                        never(with(Value::Null), "null");
                    }
                    never(without, "left out");
                }
                // In a payment file what the bank needs is read where it is used.
                let read_here =
                    operation.shape != Shape::PaymentFile || !of.may_miss.contains(&name.as_str());
                if !read_here {
                    continue;
                }
                let others = [
                    json!("0"),
                    json!("x"),
                    json!(-1),
                    json!(1.5),
                    json!(true),
                    json!({"x": 1}),
                    json!([null]),
                    json!(7),
                ];
                for other in others {
                    let kind = |v: &Value| std::mem::discriminant(v);
                    let same_kind = kind(&other) == kind(said)
                        && !(other.is_number() && other.as_u64().is_none())
                        && !other.is_object()
                        && !other.is_array();
                    // Another number of a record is another record, and a text is any text.
                    // The period of an ICP-opgave is a text or a number.
                    let period = name == "eaPeriod" && (other.is_string() || other == json!(7));
                    if !same_kind && !period {
                        never(with(other), "another type");
                    }
                }
                // The same name written otherwise, that says something else.
                let mut twice = good.clone();
                let capital = format!("{}{}", name[..1].to_uppercase(), &name[1..]);
                twice[&capital] = match said {
                    Value::Number(n) => json!(n.as_u64().unwrap() + 1),
                    _ => json!("iets anders"),
                };
                never(twice.clone(), "said twice");
                twice[&capital] = said.clone();
                let came = read_by(operation, &of, &twice);
                assert!(
                    matches!(came, Came::Done(_)),
                    "{}: {twice} {came:?}",
                    operation.way
                );
                // One more and one less.
                let counted = !matches!(
                    name.as_str(),
                    "id" | "mutNr"
                        | "eaPeriod"
                        | "folderId"
                        | "fileId"
                        | "customFileId"
                        | "mutatieNummer1"
                        | "mutatieNummer2"
                        | "mutatieId1"
                        | "mutatieId2"
                );
                if let (true, Some(count)) = (counted, said.as_u64()) {
                    never(with(json!(count + 5)), "too many");
                    // Fewer that may be double is as good, and a line that no rule fits is in neither count.
                    if count > 0
                        && operation.shape != Shape::Reminded
                        && !matches!(
                            name.as_str(),
                            "mogelijkDubbel" | "countMutatie" | "countErrors"
                        )
                    {
                        never(with(json!(count - 1)), "too few");
                    }
                }
                if let Value::Array(all) = said {
                    let mut more = all.clone();
                    more.push(json!(999));
                    never(with(json!(more)), "a foreign one");
                    if let Some(first) = all.first() {
                        let mut more = all.clone();
                        more.push(first.clone());
                        never(with(json!(more)), "one of them twice");
                        never(with(json!(all[1..].to_vec())), "one of them gone");
                    }
                }
            }
            for (name, wrong) in [
                ("errorCount", json!(1)),
                ("errorCount", json!("0")),
                ("errorMessage", json!("Dicht")),
                ("errorMessages", json!(["Dicht"])),
                ("errorMessages", json!("failed")),
                ("errors", json!([null])),
                ("errors", json!("Dicht")),
                ("errorIds", json!([5])),
                ("notFoundIds", json!([5])),
                ("succes", json!(false)),
                ("success", json!("false")),
                ("saved", json!("true")),
                ("saved", json!(false)),
                ("melding", json!("Dicht")),
            ] {
                // Of the invoices of subscriptions it says so of each that was not made.
                if operation.shape == Shape::Invoiced && wrong == json!(["Dicht"]) {
                    continue;
                }
                let mut beside = good.clone();
                beside[name] = wrong;
                never(beside, "trouble beside it");
            }
            if !of.is_record && !matches!(operation.shape, Shape::HandedOver | Shape::PayLink) {
                for name in ["iets", "sentCount", "createdIds", "count"] {
                    let mut beside = good.clone();
                    beside[name] = json!(1);
                    never(beside, "a field nobody knows");
                }
            }
        }
        for no in of.no.iter().filter(|one| one.is_object()) {
            for (name, done) in [
                ("verwerkt", json!(1)),
                ("removedIds", json!([41])),
                ("sendCount", json!(1)),
                ("folderId", json!(77)),
                ("saved", json!(true)),
                ("fileId", json!(4411)),
                ("succesCount", json!(1)),
                ("createdIds", json!([91])),
            ] {
                if matches!(operation.shape, Shape::HandedOver | Shape::PayLink) {
                    continue;
                }
                let mut beside = no.clone();
                beside[name] = done;
                let came = read_by(operation, &of, &beside);
                let same = beside == *no;
                let fine = same || matches!(came, Came::NotKnown(_)) || known(&beside);
                // A no with a part that went is what it is for the invoices of subscriptions, that say it of each.
                let each = operation.shape == Shape::Invoiced
                    && matches!(came, Came::NotKnown(_) | Came::Done(_));
                assert!(fine || each, "{}: {beside} {came:?}", operation.way);
            }
        }
    }
    assert!(tried > 1_000, "{tried}");
}

/// What Astra found in what each tool read for itself, 30 December 2026.
#[test]
fn what_passed_before_is_not_known() {
    let two = json!([{"factuurNummer": "F1"}, {"factuurNummer": "F2"}]);
    let five: Vec<Value> = (1..=5)
        .map(|n| json!({"factuur": format!("F{n}"), "relatieId": n}))
        .collect();
    let five = json!({"OpenPosten": five});
    let mail = json!({"aanEmail": "a@b.example"});
    for (way, sent, many, answer) in [
        (
            "HUB ImportFile/import",
            json!({}),
            Some(1),
            json!({"aangemaakt": 1, "createdImports": [7, 8]}),
        ),
        (
            "HUB ImportFile/import",
            json!({}),
            Some(2),
            json!({"aangemaakt": 2, "createdImports": [7, 7]}),
        ),
        (
            "HUB ImportFile/import",
            json!({}),
            Some(2),
            json!({"aangemaakt": 2, "createdImports": [7, null]}),
        ),
        (
            "HUB ImportFile/import",
            json!({}),
            Some(2),
            json!({"aangemaakt": 1, "createdImports": [7]}),
        ),
        (
            "POST openpost/wegboeken",
            two.clone(),
            None,
            json!({"successIds": ["F1", null]}),
        ),
        (
            "POST openpost/wegboeken",
            two.clone(),
            None,
            json!({"errorIds": [{"factuur": "F1"}, {"factuur": "F9"}]}),
        ),
        (
            "POST openpost/wegboeken",
            two.clone(),
            None,
            json!({"successIds": [], "errorIds": [{"factuur": "F1"}, {"factuur": "F1"}]}),
        ),
        (
            "POST openpost/wegboeken",
            two.clone(),
            None,
            json!({"successIds": [7001, 7002], "errorIds": []}),
        ),
        (
            "POST openpost/wegboeken",
            json!([{"factuurNummer": "F1"}]),
            None,
            json!({"successIds": [], "errorIds": [{}]}),
        ),
        ("POST factuur/mail", mail.clone(), None, json!({})),
        ("POST factuur/mail", mail.clone(), None, Value::Null),
        (
            "POST factuur/mail",
            mail.clone(),
            None,
            json!({"sendCount": null}),
        ),
        (
            "POST factuur/mail",
            mail.clone(),
            None,
            json!({"sendCount": 2}),
        ),
        (
            "POST factuur/mail",
            mail.clone(),
            None,
            json!({"sendCount": 0, "errorCount": 0}),
        ),
        (
            "POST factuur/mail",
            mail.clone(),
            None,
            json!({"sendCount": 1, "sentCount": 2}),
        ),
        (
            "POST factuur/mail",
            mail.clone(),
            None,
            json!({"errorCount": "0"}),
        ),
        (
            "POST OpenPost/aanmaning",
            five.clone(),
            None,
            json!({"SendEmails": 1, "sendEmails": 0, "noEmail": 5}),
        ),
        (
            "POST OpenPost/aanmaning",
            five.clone(),
            None,
            json!({"sendEmails": 5, "successIds": [1], "noEmail": 0}),
        ),
        (
            "POST OpenPost/aanmaning",
            five.clone(),
            None,
            json!({"sendEmails": 0, "noEmail": 0, "sendCount": 1}),
        ),
        (
            "POST OpenPost/aanmaning",
            five,
            None,
            json!({"sendEmails": 0, "noEmail": 4}),
        ),
        (
            "POST factuur/bulkverwerk",
            json!({"factuurIds": [12]}),
            None,
            json!({"verwerkt": 1, "errorCount": 1}),
        ),
        (
            "POST factuur/bulkverwerk",
            json!({"factuurIds": [12]}),
            None,
            json!({"verwerkt": 0, "errors": [null]}),
        ),
        (
            "POST mutatie/bulk/delete",
            json!([41]),
            None,
            json!({"removedIds": [41], "errorMessages": "failed"}),
        ),
        (
            "POST mutatie/bulk/delete",
            json!([41]),
            None,
            json!({"removedIds": [42]}),
        ),
        (
            "POST folder/upload",
            json!({}),
            None,
            json!({"folderId": 77, "saved": "false"}),
        ),
        (
            "POST folder/upload",
            json!({}),
            None,
            json!({"folderId": 77, "saved": false, "errorMessage": "vol"}),
        ),
        (
            "POST openpost/export/betaalbestand",
            json!({"openPosten": [{"factuur": "F1", "relatieId": 7}, {"factuur": "F2", "relatieId": 8}]}),
            None,
            json!({"fileId": 5, "succesCount": 1}),
        ),
        // One mutatie is no settlement of two posts.
        (
            "POST openpost/verrekenen",
            json!({}),
            None,
            json!({"mutatieNummer1": 5001, "mutatieNummer2": 5001}),
        ),
        (
            "POST openpost/verrekenen",
            json!({}),
            None,
            json!({"mutatieNummer1": 5001, "mutatieNummer2": 5002, "mutatieId1": 71, "mutatieId2": 71}),
        ),
        // Of whom the invoices are does not stand in what was sent, so nobody can count the payments.
        (
            "POST openpost/export/betaalbestand",
            json!({"openPosten": [{"factuur": "F1"}, {"factuur": "F2"}]}),
            None,
            json!({"fileId": 5, "succesCount": 2}),
        ),
        (
            "PUT mutatie",
            json!({"mutatie": {"nr": 3908}}),
            None,
            json!({"mutNr": 3909, "mutId": 5}),
        ),
        // One that is not in the list at all.
        ("POST iets/nieuws", json!({}), None, json!(true)),
        ("PATCH mutatie", json!({}), None, json!({"mutNr": 5})),
    ] {
        let (method, path) = way.split_once(' ').unwrap();
        let came = read(method, path, Some(&sent), many, Some(&answer));
        assert!(
            matches!(came, Came::NotKnown(_)),
            "{way}: {answer} {came:?}"
        );
    }
    // Several invoices of one relatie can be one payment.
    let two = json!({"openPosten": [{"factuur": "F1", "relatieId": 7}, {"factuur": "F2", "relatieId": 7}]});
    let one = json!({"FileId": 5, "SuccesCount": 1});
    let came = read(
        "POST",
        "openpost/export/betaalbestand",
        Some(&two),
        None,
        Some(&one),
    );
    let Came::Done(file) = came else {
        panic!("{came:?}");
    };
    assert_eq!(file["fileId"], 5, "under the name the tool reads");
}

/// A record that is changed has its number at the top of the request or one deeper. An answer with another number is about another record, and with nothing to
/// hold it against nobody can say.
#[test]
fn a_changed_record_is_the_one_that_was_sent() {
    for (path, sent, name) in [
        (
            "mutatie",
            json!({"mutatie": {"nr": 5, "soort": 6}, "mutatieRegels": []}),
            "mutNr",
        ),
        (
            "factuur/model",
            json!({"factuur": {"id": 5}, "factuurItems": {"insert": [{"id": -1}]}}),
            "id",
        ),
        ("abonnement/model", json!({"abonnement": {"id": 5}}), "id"),
        (
            "standaardfactuur/model",
            json!({"factuur": {"id": 5}}),
            "id",
        ),
        ("relatie/model", json!({"relatie": {"id": 5}}), "id"),
        ("project", json!({"project": {"id": 5}}), "id"),
        // What stands in it beside its own number is something else.
        ("artikel", json!({"id": 5, "artikelgroep": {"id": 9}}), "id"),
    ] {
        let read = |sent: &Value, number: u64| {
            read(
                "PUT",
                path,
                Some(sent),
                None,
                Some(&json!({name: number, "naam": "Tol"})),
            )
        };
        assert!(matches!(read(&sent, 5), Came::Done(_)), "{path}");
        assert!(matches!(read(&sent, 8), Came::NotKnown(_)), "{path}");
        assert!(
            matches!(read(&json!({"naam": "Tol"}), 5), Came::NotKnown(_)),
            "{path}"
        );
    }
}

/// Each way is there once, and a written one goes before one with an id.
#[test]
fn each_operation_is_in_the_list_once() {
    let mut ways = BTreeSet::new();
    for one in OPERATIONS {
        assert!(ways.insert(one.way), "{} is there twice", one.way);
        let (method, path) = way_of(one);
        assert_eq!(operation(method, &path).unwrap().way, one.way);
    }
    assert!(operation("DELETE", "relatie/").is_none());
    assert!(operation("DELETE", "relatie/5/6").is_none());
}

/// The README says of how many the shape was seen. Whoever adds one that is, changes it there as well.
#[test]
fn the_readme_counts_them_honestly() {
    let readme = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    let readme = std::fs::read_to_string(readme).unwrap();
    let of = |seen: Seen| OPERATIONS.iter().filter(|one| one.seen == seen).count();
    for says in [
        format!("each of the {} requests", OPERATIONS.len()),
        format!("{} were seen in a real administration", of(Seen::Real)),
        format!("{} were read in e-Boekhouden's web app", of(Seen::WebApp)),
        format!("{} are assumed", of(Seen::Assumed)),
    ] {
        assert!(readme.contains(&says), "{says}");
    }
}

/// The source of every tool, without its tests.
fn sources() -> Vec<(String, String)> {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src.join("tools.rs")];
    let mut folders = vec![src.join("tools")];
    while let Some(folder) = folders.pop() {
        for one in std::fs::read_dir(folder).unwrap() {
            let path = one.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            match path.is_dir() {
                true => folders.push(path),
                false
                    if name.ends_with(".rs") && !matches!(name.as_str(), "tests.rs" | "e2e.rs") =>
                {
                    files.push(path)
                }
                false => {}
            }
        }
    }
    let read = |path: std::path::PathBuf| {
        let text = std::fs::read_to_string(&path).unwrap();
        let end = text
            .find("\n#[cfg(test)]\nmod tests {")
            .unwrap_or(text.len());
        let name = path.strip_prefix(&src).unwrap().display().to_string();
        (name, text[..end].to_owned())
    };
    files.into_iter().map(read).collect()
}

/// Whoever adds a request that changes something has to say how its answer looks. So each is in the list, by what stands in the source; one whose path is made
/// elsewhere is named here with what it can be.
#[test]
fn every_change_of_a_tool_is_in_the_list() {
    /// How the path is written there, and what it is.
    const MADE: &[(&str, &[&str])] = &[
        ("MIJN_GEGEVENS", &["administratie/mijngegevens"]),
        (
            "FACTUURADRES",
            &["skillsource/relatie/mijngegevens/factuuradres"],
        ),
        ("actie.path()", &["bericht/markread", "bericht/archive"]),
        (
            "args.soort.path()",
            &["factuursjabloon", "offertesjabloon", "aanmaansjabloon"],
        ),
    ];
    let mut found = BTreeSet::new();
    for (file, text) in sources() {
        // The one that is asked before each request of the btw is a guard of its own, and passes on what it was given.
        for call in [".change(", ".change_query(", ".btwaangifte_send("] {
            for (at, _) in text.match_indices(call) {
                let given = arguments(&text[at + call.len()..]);
                let method = given[1].trim_matches('"');
                if method == given[1] {
                    // It passes on what it was given.
                    assert_eq!((method, given[2]), ("method", "path"), "{file}");
                    continue;
                }
                let made = given[2].trim_start_matches('&');
                let literal = made.strip_prefix("format!(").unwrap_or(made).trim();
                let literal = literal
                    .strip_prefix('"')
                    .and_then(|text| text.split('"').next());
                let paths: Vec<String> = match (literal, made) {
                    (Some(path), _) => vec![in_braces(path)],
                    // A template that is taken away.
                    (None, "path") if file == "tools.rs" => [
                        "factuursjabloon/7",
                        "offertesjabloon/7",
                        "aanmaansjabloon/7",
                    ]
                    .map(str::to_owned)
                    .to_vec(),
                    // `btwaangifte_open`, for the one thing it opens.
                    (None, "path") if file == "tools/btw_aangifte.rs" => {
                        vec!["icpopgave/2026/K/3".to_owned()]
                    }
                    (None, made) => {
                        let known = MADE.iter().find(|(as_written, _)| *as_written == made);
                        let known = known.unwrap_or_else(|| {
                            panic!(
                                "{file}: {method} {made} is made in a way this test does not know"
                            )
                        });
                        known.1.iter().map(|path| (*path).to_owned()).collect()
                    }
                };
                for path in paths {
                    let known = operation(method, &path);
                    let known = known
                        .unwrap_or_else(|| panic!("{file}: {method} {path} is not in the list"));
                    found.insert(known.way);
                }
            }
        }
    }
    // The jobs of the hub, and the one session of the editor that is saved.
    for (file, text) in sources() {
        for (at, _) in text.match_indices(".job(") {
            let given = arguments(&text[at + ".job(".len()..]);
            let path = format!(
                "{}/{}",
                given[1].trim_matches('"'),
                given[2].trim_matches('"')
            );
            let known = operation("HUB", &path);
            let known = known.unwrap_or_else(|| panic!("{file}: {path} is not in the list"));
            found.insert(known.way);
        }
        for (at, _) in text.match_indices(".api_editor(") {
            let given = arguments(&text[at + ".api_editor(".len()..]);
            if given[1] != "\"GET\"" {
                assert_eq!(
                    (file.as_str(), given[1], given[2]),
                    ("tools.rs", "\"POST\"", "&path")
                );
                found.insert(operation("EDITOR", "api/session/end/7").unwrap().way);
            }
        }
    }
    let all: BTreeSet<&str> = OPERATIONS.iter().map(|one| one.way).collect();
    assert_eq!(all, found, "one of the list is not used any more");
}

/// The arguments of a call, from right after its bracket.
fn arguments(text: &str) -> Vec<&str> {
    let (mut deep, mut quoted, mut from, mut all) = (0, false, 0, Vec::new());
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        match c {
            '"' if before != '\\' => quoted = !quoted,
            _ if quoted => {}
            '(' | '[' | '{' => deep += 1,
            ')' | ']' | '}' if deep > 0 => deep -= 1,
            ',' | ')' if deep == 0 => {
                all.push(text[from..at].trim());
                from = at + 1;
                if c == ')' {
                    break;
                }
            }
            _ => {}
        }
        before = c;
    }
    all
}

/// "relatie/7" of "relatie/{}".
fn in_braces(path: &str) -> String {
    let mut made = String::new();
    let mut inside = false;
    for c in path.chars() {
        match c {
            '{' => {
                inside = true;
                made.push('7');
            }
            '}' => inside = false,
            c if !inside => made.push(c),
            _ => {}
        }
    }
    made
}

/// There is one gate for what changes something, and whatever passes it is read here. Whoever makes another way past the reader is stopped by this.
#[test]
fn whatever_passes_the_gate_is_read() {
    let mut ways = BTreeSet::new();
    for (file, text) in sources() {
        for (at, _) in text.match_indices(".sending(") {
            // `approvals.sending` is the question of the gate itself.
            if text[..at].trim_end().ends_with("approvals") {
                continue;
            }
            let before = &text[..at];
            let name = before
                .rfind("async fn ")
                .map(|at| &before[at + 9..])
                .unwrap();
            let name = name.split(['(', '<']).next().unwrap();
            ways.insert(format!("{file} {name}"));
        }
    }
    let known = [
        // Hands over to the bank, and only the words of that page count as done (`naar_ing`).
        "tools/open_posten_acties.rs betaalbestand_maken",
        "tools.rs change_query",
        "tools.rs editor_end",
        "tools.rs job",
    ];
    let known: BTreeSet<String> = known.map(str::to_owned).into();
    assert_eq!(ways, known);
}

#[test]
fn the_same_number_at_two_customers_cannot_identify_one_success() {
    let posts =
        json!([{"relatieId": 7, "factuurNummer": "F1"}, {"relatieId": 8, "factuurNummer": "F1"}]);
    let outcome = |answer: Value| {
        read(
            "POST",
            "openpost/wegboeken",
            Some(&posts),
            None,
            Some(&answer),
        )
    };
    let mixed = json!({"successIds": ["F1"], "errorIds": [{"factuur": "F1"}]});
    assert!(matches!(outcome(mixed), Came::NotKnown(_)));
    assert!(matches!(
        outcome(json!({"successIds": ["F1", "F1"]})),
        Came::Done(_)
    ));
}
