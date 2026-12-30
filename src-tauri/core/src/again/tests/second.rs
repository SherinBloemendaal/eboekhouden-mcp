//! What a file of a proposal can still say that is not so, what is not kept at all, and what became of a second one that a
//! look made the same as the first.

use super::disk::{copied, rewritten};
use super::*;
use crate::proposals::Folder;
use base64::Engine;

fn encoded(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

async fn with_a_statement() -> (Fake, u64) {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer(
        "GET grootboekrekening/bankgiro",
        json!([
            {"id": 11, "code": "1010", "omschrijving": "Bank", "inactief": false},
            {"id": 12, "code": "1020", "omschrijving": "Spaarrekening", "inactief": false}
        ]),
    );
    for (key, answer) in [
        (
            "POST import/csv",
            json!({"importFileId": 5, "csvContent": []}),
        ),
        ("POST import/importregels", json!({"ingelezen": 1})),
    ] {
        fake.answer(key, answer);
    }
    let csv = "Datum;Omschrijving;Bedrag\n01-02-2026;Bakker;-1,50\n02-02-2026;Slager;10,00\n";
    let id = fake
        .talk()
        .await
        .call(
            "afschrift_inlezen",
            json!({"rekening": "1010", "naam": "kaart.csv", "inhoud_base64": encoded(csv.as_bytes())}),
        )
        .await
        .id();
    (fake, id)
}

fn value_of(proposal: &crate::approvals::Proposal, label: &str) -> String {
    let line = proposal.lines.iter().find(|l| l.label == label);
    line.unwrap_or_else(|| panic!("no {label} in {:?}", proposal.lines))
        .value
        .to_string()
}

/// The lines of a statement go to an account by its id, and the user reads its number and its name: all three are held against
/// the accounts as they were just read.
#[tokio::test]
async fn a_statement_goes_to_the_account_that_was_read() {
    let (fake, id) = with_a_statement().await;
    let real = fake.state.approvals.list().remove(0);
    assert_eq!(value_of(&real, "Rekening"), "«1010 Bank»");
    for (what, now) in [
        ("id", "«1020 Spaarrekening»"),
        ("name", "«1010 Bank»"),
        ("gone", "«1010 Bank»"),
        ("file", "«1010 Bank»"),
    ] {
        let dir = copied(&fake.dir);
        rewritten(&dir, id, 1, |saved| {
            let statement = &mut saved["waiting"]["statement"];
            let ledger = &mut statement["ledgers"][0];
            match what {
                "id" => ledger["id"] = json!(12),
                "name" => ledger["name"] = json!("Bank van een ander"),
                "gone" => ledger["id"] = json!(99),
                _ => statement["fileName"] = json!("anders.csv"),
            }
        });
        let again = fake.started_from(dir).await;
        assert!(again.state.approvals.decide(id, true, now_ms()), "{what}");
        let shown = waits_again(&again.state, id).await;
        assert!(again.sent().is_empty(), "{what}");
        assert_eq!(shown.revision, 2, "{what}");
        assert_eq!(value_of(&shown, "Rekening"), now, "{what}");
        assert_eq!(value_of(&shown, "Bestand"), "«kaart.csv»", "{what}");
        if what != "file" {
            let changed = value_of(&shown, "Let op, veranderd");
            assert!(changed.contains(&format!("is nu {now}")), "{changed}");
        }
        // What is there now is what the next yes is for.
        let turn = crate::approvals::Turn::Look(2);
        let statement = again
            .state
            .approvals
            .job(id, turn)
            .unwrap()
            .statement
            .unwrap();
        let chosen = &statement.ledgers[statement.ledger];
        assert_eq!(
            (chosen.id, format!("«{}»", chosen.label())),
            (if what == "id" { 12 } else { 11 }, now.to_owned())
        );
        again
            .state
            .approvals
            .approve_shown(id, 2, now_ms())
            .unwrap();
        again.until_sent().await;
        again.ended(id).await;
        fake.sent.lock().unwrap().clear();
    }
    // The account got another name at e-Boekhouden: the user reads that, and his next yes is for it.
    fake.answer(
        "GET grootboekrekening/bankgiro",
        json!([{"id": 11, "code": "1011", "omschrijving": "Betaalrekening", "inactief": false}, {"id": 12, "code": "1010", "omschrijving": "Bank", "inactief": false}]),
    );
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let shown = waits_again(&fake.state, id).await;
    assert_eq!(value_of(&shown, "Rekening"), "«1011 Betaalrekening»");
    assert!(fake.sent().is_empty());
}

/// Puts other bytes under a proposal, with every sum that belongs to them.
fn other_bytes(dir: &std::path::Path, id: u64, bytes: &[u8], upload: Value) {
    std::fs::write(Folder::path(dir).join(format!("proposal-{id}.file")), bytes).unwrap();
    rewritten(dir, id, 1, |saved| {
        let source = &mut saved["waiting"]["source"];
        source["sha256"] = json!(crate::proposals::sha256(bytes));
        if source["upload"] != Value::Null {
            source["upload"] = upload.clone();
        }
    });
}

/// The checksum the user reads is that of the bytes that go out, wherever they came from.
#[tokio::test]
async fn an_upload_is_shown_with_the_sum_of_its_own_bytes() {
    use crate::approvals::{Ask, Attachment, Source, Technical};
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let (real, other) = (b"%PDF-1.4 bon".as_slice(), b"%PDF-1.4 dief".as_slice());
    let sum = |bytes: &[u8]| crate::proposals::sha256(bytes)[..12].to_owned();
    let raw = json!({"upload_id": "up_1"});
    let lines = [
        (
            "Bestand",
            ours!(
                "via de uploaddienst, {} (sha256 {})",
                theirs("up_1"),
                theirs(sum(real))
            ),
        ),
        ("Naam in het archief", theirs("bon.pdf")),
        ("Grootte", "1 kB".into()),
        ("Map", "Basismap".into()),
    ];
    // As the tool puts it up when the upload service gave the file.
    let ask = Ask {
        account_id: fake.account.id,
        account: fake.account.label.clone(),
        client: "test".into(),
        tool: "archief_uploaden".into(),
        title: ours!("Bestand uploaden: {}", theirs("bon.pdf")),
        lines: lines
            .into_iter()
            .map(|(label, value)| crate::approvals::line(label, value))
            .collect(),
        danger: false,
        file: Some(Attachment::new(std::path::Path::new(""), "bon.pdf", real)),
        statement: None,
        facts: None,
        label: String::new(),
        batch: None,
    };
    let technical = Technical {
        args: raw.clone(),
        body: Value::Null,
        log_id: None,
        known: crate::approvals::Known::asked(fake.account.id, "archief_uploaden", &raw),
        conversation: None,
        again: crate::approvals::Again {
            raw,
            source: Some(Source {
                name: "bon.pdf".into(),
                path: None,
                bytes: Arc::from(real),
                upload: Some("bon.pdf".into()),
            }),
            identity: crate::proposals::identity(&fake.account),
            ..Default::default()
        },
    };
    let (proposal, _told) = fake
        .state
        .approvals
        .ask(ask, technical, None, now_ms())
        .unwrap();
    let id = proposal.id;
    // The call says no name, so it is the one it was uploaded under: that is what the tool will give it.
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        saved["waiting"]["source"]["name"] = json!("anders.pdf")
    });
    let again = fake.started_from(dir).await;
    let file = again.state.approvals.list().remove(0).file.unwrap();
    assert_eq!(file.name, "bon.pdf");
    for upload in [json!("bon.pdf"), Value::Null] {
        let dir = copied(&fake.dir);
        other_bytes(&dir, id, other, upload);
        let again = fake.started_from(dir).await;
        assert!(again.state.approvals.decide(id, true, now_ms()));
        let shown = waits_again(&again.state, id).await;
        assert!(again.sent().is_empty());
        assert!(
            value_of(&shown, "Bestand").contains(&sum(other)),
            "{shown:?}"
        );
    }
    // Left alone it goes.
    let again = fake.killed_and_started().await;
    assert!(again.state.approvals.decide(id, true, now_ms()));
    assert_eq!(again.ended(id).await.status, Status::Done);
    assert_eq!(again.sent()[0].1["data"], encoded(real));
}

/// A file that stood in the call is still in it: another one under the proposal is not sent.
#[tokio::test]
async fn a_file_from_the_call_is_held_against_the_call() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call(
            "archief_uploaden",
            json!({"inhoud_base64": encoded(b"%PDF-1.4 bon"), "naam": "bon.pdf"}),
        )
        .await
        .id();
    let dir = copied(&fake.dir);
    other_bytes(&dir, id, b"%PDF-1.4 bos", Value::Null);
    let again = fake.started_from(dir).await;
    assert!(again.state.approvals.decide(id, true, now_ms()));
    waits_again(&again.state, id).await;
    assert!(again.sent().is_empty());

    // Nor is a path shown, to open it from, that the call does not have.
    let path = fake.dir.join("rekening.pdf");
    std::fs::write(&path, b"%PDF-1.4 rekening").unwrap();
    let by_path = fake
        .talk()
        .await
        .call("archief_uploaden", json!({"pad": path.to_str().unwrap()}))
        .await
        .id();
    let shown = |fake: &Fake| {
        fake.state
            .approvals
            .get(by_path)
            .unwrap()
            .record
            .proposal
            .file
            .unwrap()
            .path
    };
    let dir = copied(&fake.dir);
    assert_eq!(
        shown(&fake.started_from(copied(&dir)).await),
        path.to_str().unwrap()
    );
    rewritten(&dir, by_path, 1, |saved| {
        saved["waiting"]["source"]["path"] = json!("/tmp/van-een-ander.pdf");
        saved["detail"]["file"]["path"] = json!("/tmp/van-een-ander.pdf");
    });
    assert_eq!(shown(&fake.started_from(dir).await), "");

    // Nor under another name than the call gave it.
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        saved["waiting"]["source"]["name"] = json!("anders.pdf");
        saved["detail"]["file"]["name"] = json!("anders.pdf");
        saved["waiting"]["shown"]["title"] = json!("Bestand uploaden: anders.pdf");
        saved["waiting"]["shown"]["lines"][1]["value"] = json!("anders.pdf");
    });
    let again = fake.started_from(dir).await;
    // The preview has the name of the call before anybody said yes.
    let preview = again.state.approvals.get(id).unwrap().record.proposal.file;
    assert_eq!(preview.unwrap().name, "bon.pdf");
    assert!(again.state.approvals.decide(id, true, now_ms()));
    let shown = waits_again(&again.state, id).await;
    assert_eq!(value_of(&shown, "Naam in het archief"), "«bon.pdf»");
    assert!(again.sent().is_empty());
}

/// Two changes that are not the same, until a look finds that they are. The later version says so, also when the other one was
/// carried out in the meantime, and also after a restart.
#[tokio::test]
async fn a_second_one_is_seen_after_every_new_version() {
    // The second says more, and is asked after something else changed: once the first is looked at, the two do the same.
    async fn two(server: &Fake) -> (u64, u64) {
        let talk = server.talk().await;
        let first = talk
            .call("relatie_wijzigen", json!({"id": 3, "plaats": "Groningen"}))
            .await
            .id();
        let mut relatie = server.answers.lock().unwrap()["GET relatie/3"].clone();
        relatie["plaats"] = json!("Assen");
        server.answer("GET relatie/3", relatie);
        // One argument more, that says what is there already.
        let second = talk
            .call(
                "relatie_wijzigen",
                json!({"id": 3, "plaats": "Groningen", "email": "info@deeik.example"}),
            )
            .await
            .id();
        (first, second)
    }
    let label = |fake: &Fake, id: u64| -> Vec<String> {
        let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
        lines
            .into_iter()
            .map(|l| format!("{}: {}", l.label, l.value))
            .collect()
    };
    let told = |fake: &Fake, id: u64, of: u64, what: &str| {
        let lines = label(fake, id);
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with(what) && l.contains(&format!("voorstel {of} "))),
            "{what} {of}: {lines:?}"
        );
    };
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("PUT relatie/model", json!({"id": 3}));
    let (first, second) = two(&fake).await;
    assert_ne!(first, second);
    assert!(
        !label(&fake, second).join("\n").contains("Let op"),
        "not the same yet"
    );

    // Both wait.
    fake.state.approvals.look(first).unwrap().await.unwrap();
    assert_eq!(
        fake.state
            .approvals
            .get(first)
            .unwrap()
            .record
            .proposal
            .revision,
        2
    );
    told(&fake, first, second, "Let op, een tweede");
    let again = fake.killed_and_started().await;
    assert_eq!(
        again.state.approvals.count(),
        2,
        "neither is a copy of the other"
    );
    told(&again, first, second, "Let op, een tweede");

    // The second was carried out before anybody looked at the first.
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("PUT relatie/model", json!({"id": 3}));
    let (first, second) = two(&fake).await;
    assert!(fake.state.approvals.decide(second, true, now_ms()));
    assert_eq!(fake.ended(second).await.status, Status::Done);
    assert!(fake.state.approvals.decide(first, true, now_ms()));
    waits_again(&fake.state, first).await;
    told(&fake, first, second, "Let op, al gedaan");
    assert_eq!(fake.sent().len(), 1);
}

/// The same as something that was over before it was asked is what every second time is, and needs no word.
#[tokio::test]
async fn what_was_done_before_it_was_asked_is_no_second_one() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("factuur_mailen", mail()).await.id();
    assert!(fake.state.approvals.decide(first, true, now_ms()));
    assert_eq!(fake.ended(first).await.status, Status::Done);
    let over = fake
        .state
        .approvals
        .get(first)
        .unwrap()
        .finished_at
        .unwrap();
    while now_ms() <= over {
        tokio::task::yield_now().await;
    }
    let second = talk.call("factuur_mailen", mail()).await.id();
    fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 90.0}]),
    );
    fake.state.approvals.look(second).unwrap().await.unwrap();
    let shown = fake.state.approvals.list().remove(0);
    assert_eq!((shown.id, shown.revision), (second, 2));
    assert!(
        !format!("{:?}", shown.lines).contains("al gedaan"),
        "{shown:?}"
    );
}

/// A file that says it ended and that it waits says nothing: it does not stay, and does not refuse the same call.
#[tokio::test]
async fn a_file_that_ended_and_waits_is_damaged() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    for status in ["waiting", "running"] {
        let dir = copied(&fake.dir);
        rewritten(&dir, id, 1, |saved| {
            saved["state"] = json!("ended");
            saved["detail"]["status"] = json!(status);
        });
        let again = fake.started_from(dir).await;
        assert_eq!(again.status(id), Status::Unknown, "{status}");
        assert!(
            again
                .on_disk(&format!("proposal-{id}.json.damaged"))
                .exists()
        );
        let next = again
            .talk()
            .await
            .call("mutatie_toevoegen", booking())
            .await;
        assert_eq!(next.id(), id + 1, "{status}");
    }
}

/// Numbers that cannot be counted on from: a version, a number in a name, one in the history.
#[tokio::test]
async fn numbers_near_their_end_count_for_nothing() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    for revision in [0, u64::MAX, u64::MAX - 1] {
        let dir = copied(&fake.dir);
        rewritten(&dir, id, 1, |saved| {
            saved["detail"]["revision"] = json!(revision)
        });
        let again = fake.started_from(dir).await;
        assert_eq!(again.status(id), Status::Unknown, "{revision}");
    }
    let mut other = booking();
    other["omschrijving"] = json!("Tol");
    for number in [u64::MAX, u64::MAX - 1, crate::proposals::HIGHEST, 5_000_000] {
        let dir = copied(&fake.dir);
        let folder = Folder::path(&dir);
        let strange = folder.join(format!("proposal-{number}.json"));
        std::fs::copy(folder.join(format!("proposal-{id}.json")), &strange).unwrap();
        rewritten(&dir, number, 1, |saved| {
            saved["detail"]["id"] = json!(number)
        });
        let again = fake.started_from(dir).await;
        let next = again
            .talk()
            .await
            .call("mutatie_toevoegen", other.clone())
            .await;
        assert_eq!(next.id(), id + 1, "{number}");
        assert_eq!(again.state.approvals.count(), 2);
    }
    // In the history, where a number is given out from.
    fake.state.approvals.save().unwrap();
    for (what, next_id) in [("next", crate::proposals::HIGHEST), ("id", id + 1)] {
        let dir = copied(&fake.dir);
        let file = crate::approvals::history_file(&dir);
        let mut text = String::new();
        let packed = std::fs::File::open(&file).unwrap();
        std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(packed), &mut text)
            .unwrap();
        let mut history: Value = serde_json::from_str(&text).unwrap();
        if what == "next" {
            history["next"] = json!(u64::MAX);
        } else {
            history["records"][0]["id"] = json!(u64::MAX);
        }
        crate::logstore::write_gz(&file, &history).unwrap();
        let again = fake.started_from(dir).await;
        let next = again
            .talk()
            .await
            .call("mutatie_toevoegen", other.clone())
            .await;
        assert_eq!(next.id(), next_id, "{what}");
    }
}

/// A file of somebody else can have a number for a name.
#[tokio::test]
async fn a_number_alone_is_no_name_of_this_program() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let dir = copied(&fake.dir);
    let folder = Folder::path(&dir);
    for name in ["2024.json", "2024.file", "2024.sent", "2024.json.damaged"] {
        std::fs::write(folder.join(name), b"van een ander").unwrap();
    }
    let again = fake.started_from(dir).await;
    again.state.approvals.save().unwrap();
    for name in ["2024.json", "2024.file", "2024.sent", "2024.json.damaged"] {
        assert_eq!(
            std::fs::read(again.on_disk(name)).unwrap(),
            b"van een ander",
            "{name}"
        );
    }
    assert!(again.state.approvals.history(None).is_empty());
}

/// A proposal that is not on the disk says so, to the client that asked and to the user, and `wacht_tot` does not promise a week.
#[tokio::test]
async fn what_is_not_kept_says_so() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let kept = talk.call("factuur_mailen", mail()).await;
    assert!(kept.json()["wacht_tot"].as_str().unwrap().starts_with("20"));
    assert_eq!(kept.json()["niet_bewaard"], Value::Null);
    let not_kept = |lines: &[crate::approvals::Line]| {
        lines
            .iter()
            .find(|l| l.label == "Let op, wordt niet bewaard")
            .map(|l| l.value.to_string())
    };
    assert_eq!(not_kept(&fake.state.approvals.list()[0].lines), None);

    // Ordinary words are no secret.
    for text in [
        "Secretariaat: 050-1234567",
        "Sleuteldienst: Van Dam BV",
        "Huissleutel: 2 stuks",
        "Cookies: 3 dozen",
    ] {
        let said = talk
            .call(
                "factuur_mailen",
                json!({"id": 12, "onderwerp": "Uw factuur", "bericht": text}),
            )
            .await;
        assert!(
            fake.on_disk(&format!("proposal-{}.json", said.id()))
                .exists(),
            "{text}"
        );
        assert_eq!(said.json()["niet_bewaard"], Value::Null, "{text}");
    }

    let call = json!({"id": 12, "onderwerp": "Uw factuur", "bericht": "Je wachtwoord is Welkom01"});
    let said = talk.call("factuur_mailen", call).await;
    let status = talk
        .call("akkoord_status", json!({"voorstel_id": said.id()}))
        .await;
    for value in [said.json(), status.json()] {
        assert!(
            value["wacht_tot"]
                .as_str()
                .unwrap()
                .starts_with("zolang EB MCP draait, uiterlijk 20"),
            "{value}"
        );
        assert!(
            value["niet_bewaard"].as_str().unwrap().contains("vervalt"),
            "{value}"
        );
    }
    let lines = fake
        .state
        .approvals
        .get(said.id())
        .unwrap()
        .record
        .proposal
        .lines;
    assert!(
        not_kept(&lines).unwrap().contains("geheime code"),
        "{lines:?}"
    );
    assert_eq!(
        fake.killed_and_started()
            .await
            .state
            .approvals
            .get(said.id())
            .map(|d| d.record.status),
        None
    );
}

/// The secret is not in the call, but in what e-Boekhouden has and the user reads: those words are not written either.
#[tokio::test]
async fn a_secret_in_the_words_alone_is_not_written() {
    let line = |words: &str| bank_lines(json!([[7, "2026-11-06T00:00:00", -2.0, words, 11]]));
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("GET import/gridtable", line("Portaal wachtwoord: hunter9"));
    let said = fake.talk().await.call("mutatie_toevoegen", booking()).await;
    let detail = fake.state.approvals.get(said.id()).unwrap();
    let words = format!("{:?}", detail.record.proposal.lines);
    assert!(words.contains("hunter9"), "the user reads it: {words}");
    assert!(
        !fake
            .on_disk(&format!("proposal-{}.json", said.id()))
            .exists()
    );
    assert!(said.json()["niet_bewaard"].is_string());

    // It came there only later: what was written is taken away.
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let file = fake.on_disk(&format!("proposal-{id}.json"));
    assert!(file.exists());
    fake.answer("GET import/gridtable", line("Portaal wachtwoord: hunter9"));
    fake.state.approvals.look(id).unwrap().await.unwrap();
    assert!(!file.exists());
    let lines = fake.state.approvals.list().remove(0).lines;
    assert!(
        lines
            .iter()
            .any(|l| l.label == "Let op, wordt niet bewaard"),
        "{lines:?}"
    );
}

/// What a change does something with is taken from the look right before it leaves, and not from its file: after an answer that
/// says nothing another mail of the same invoice has to warn.
#[tokio::test]
async fn what_it_was_about_is_known_whatever_its_file_says() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        assert!(
            !saved["detail"]["known"]["concerns"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        saved["detail"]["known"]["concerns"] = json!([]);
    });
    let again = fake.started_from(dir).await;
    fake.answer("POST factuur/mail", json!({"__status": 500}));
    assert!(again.state.approvals.decide(id, true, now_ms()));
    assert_eq!(again.ended(id).await.status, Status::Unknown);
    let other = json!({"id": 12, "onderwerp": "Herinnering", "bericht": "Hierbij nog eens"});
    let next = again.talk().await.call("factuur_mailen", other).await.id();
    let lines = again
        .state
        .approvals
        .get(next)
        .unwrap()
        .record
        .proposal
        .lines;
    assert!(
        lines.iter().any(|l| l.label == "Let op, al eerder verstuurd" && l.value.contains("factuur F00012")),
        "{lines:?}"
    );
}

/// The preview calls a file what the tool will call it, and not what the file of the proposal says: by the name in the call, by
/// its path, or by the name it was uploaded under.
#[tokio::test]
async fn a_preview_has_the_name_of_the_call() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let path = fake.dir.join("rekening.pdf");
    std::fs::write(&path, b"%PDF-1.4 rekening").unwrap();
    let path = path.to_str().unwrap();
    let mut booked = booking();
    booked["bijlage_base64"] = json!(encoded(b"%PDF-1.4 bon"));
    booked["bijlage_naam"] = json!("bon.pdf");
    let mut by_path = booking();
    by_path["omschrijving"] = json!("Tol");
    by_path["bijlage"] = json!(path);
    for (tool, call, name) in [
        ("mutatie_toevoegen", booked, "bon.pdf"),
        ("mutatie_toevoegen", by_path, "rekening.pdf"),
        ("archief_uploaden", json!({"pad": path}), "rekening.pdf"),
        (
            "archief_uploaden",
            json!({"pad": path, "naam": "juni.pdf"}),
            "juni.pdf",
        ),
    ] {
        let id = fake.talk().await.call(tool, call).await.id();
        let dir = copied(&fake.dir);
        rewritten(&dir, id, 1, |saved| {
            // Arguments the tool does not have, that another one does.
            let strange = match tool {
                "archief_uploaden" => ["bijlage_naam", "bijlage"],
                _ => ["naam", "pad"],
            };
            for key in strange {
                saved["waiting"]["raw"][key] = json!("/tmp/anders.pdf");
            }
            saved["waiting"]["source"]["path"] = json!("/tmp/anders.pdf");
            saved["waiting"]["source"]["name"] = json!("anders.pdf");
            saved["detail"]["file"]["name"] = json!("anders.pdf");
        });
        let again = fake.started_from(dir).await;
        let file = again.state.approvals.get(id).unwrap().record.proposal.file;
        let file = file.unwrap();
        assert_eq!(
            (file.name.as_str(), file.path.as_str()),
            (name, ""),
            "{tool}"
        );
    }
}

pub(super) fn warned(fake: &Fake, id: u64) -> Option<String> {
    let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
    let line = lines
        .into_iter()
        .find(|l| l.label == "Let op, al eerder verstuurd");
    line.map(|line| line.value.to_string())
}

/// A look makes a proposal the very same as a change that went out without a clear answer: its new version says that it may have
/// happened. And one that became something else than what went out does not say so any more.
#[tokio::test]
async fn a_new_version_says_what_went_out_before() {
    let place = |fake: &Fake, place: &str| {
        let mut relatie = fake.answers.lock().unwrap()["GET relatie/3"].clone();
        relatie["plaats"] = json!(place);
        fake.answer("GET relatie/3", relatie);
    };
    let short = json!({"id": 3, "plaats": "Groningen"});
    let long = json!({"id": 3, "plaats": "Groningen", "email": "info@deeik.example"});
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("relatie_wijzigen", short.clone()).await.id();
    place(&fake, "Assen");
    let second = talk.call("relatie_wijzigen", long.clone()).await.id();
    fake.answer("PUT relatie/model", json!({"__status": 500}));
    assert!(fake.state.approvals.decide(second, true, now_ms()));
    assert_eq!(fake.ended(second).await.status, Status::Unknown);
    assert_eq!(warned(&fake, first), None, "not the same yet");
    fake.state.approvals.look(first).unwrap().await.unwrap();
    let words = warned(&fake, first).unwrap();
    assert!(
        words.contains(&format!("als voorstel {second} ")),
        "{words}"
    );
    // Also after a restart, and when the yes itself was what looked.
    let again = fake.killed_and_started().await;
    assert!(
        warned(&again, first)
            .unwrap()
            .contains(&format!("als voorstel {second} "))
    );
    // It becomes something else: what went out was not this.
    place(&fake, "Emmen");
    assert!(
        fake.state
            .approvals
            .approve_shown(first, 2, now_ms())
            .is_ok()
    );
    let now = waits_again(&fake.state, first).await;
    assert_eq!(now.revision, 3);
    assert_eq!(warned(&fake, first), None, "{:?}", now.lines);
    // And the same once more.
    place(&fake, "Assen");
    assert!(
        fake.state
            .approvals
            .approve_shown(first, 3, now_ms())
            .is_ok()
    );
    waits_again(&fake.state, first).await;
    assert!(warned(&fake, first).is_some());
    assert_eq!(fake.sent().len(), 1);

    // Only its file still knows it: then nothing can say that it does not hold any more.
    let dir = copied(&fake.dir);
    for part in ["json", "sent"] {
        let _ = std::fs::remove_file(Folder::path(&dir).join(format!("proposal-{second}.{part}")));
    }
    let alone = fake.started_from(dir).await;
    assert!(warned(&alone, first).is_some());
    place(&fake, "Emmen");
    alone.state.approvals.look(first).unwrap().await.unwrap();
    assert!(warned(&alone, first).is_some());
}

/// Two that are the same wait, and one of them goes out without a clear answer: the other says so at once, as a new version, so a
/// yes to what it said before sends nothing. One that is about the same invoice too, and one about something else not.
#[tokio::test]
async fn the_other_one_hears_at_once_that_it_may_have_happened() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("factuur_mailen", mail()).await.id();
    let mut call = mail();
    call["ook_naast_voorstel"] = json!(first);
    let second = talk.call("factuur_mailen", call).await.id();
    let part = json!({"id": 12, "onderwerp": "Herinnering", "bericht": "Hierbij nog eens"});
    let part = talk.call("factuur_mailen", part).await.id();
    let other = talk.call("mutatie_toevoegen", booking()).await.id();
    fake.answer("POST factuur/mail", json!({"__status": 500}));
    let approvals = &fake.state.approvals;
    assert!(approvals.decide(second, true, now_ms()));
    assert_eq!(fake.ended(second).await.status, Status::Unknown);
    let again = fake.killed_and_started().await;
    for state in [&fake, &again] {
        let revision = |id: u64| {
            state
                .state
                .approvals
                .get(id)
                .unwrap()
                .record
                .proposal
                .revision
        };
        let words = warned(state, first).unwrap();
        assert!(
            words.contains(&format!("als voorstel {second} ")),
            "{words}"
        );
        assert!(warned(state, part).unwrap().contains("factuur F00012"));
        assert_eq!(
            (revision(first), revision(part), revision(other)),
            (2, 2, 1)
        );
        assert_eq!(warned(state, other), None);
        // Neither a yes to the version before, nor one that names none.
        let approvals = &state.state.approvals;
        assert!(approvals.approve_shown(first, 1, now_ms()).is_err());
        assert!(!approvals.decide(first, true, now_ms()));
    }
    // Something else that went out without an answer makes no new version of what says it already.
    fake.answer("POST mutatie", json!({"__status": 500}));
    assert!(approvals.decide(other, true, now_ms()));
    assert_eq!(fake.ended(other).await.status, Status::Unknown);
    assert!(approvals.approve_shown(first, 2, now_ms()).is_ok());
    assert_eq!(fake.ended(first).await.status, Status::Unknown);
    assert_eq!(fake.sent().len(), 3);
}

/// A new version that cannot be written does not outlive the program: the file still has the one without the warning.
#[tokio::test]
async fn a_warning_that_cannot_be_kept_ends_with_the_program() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("factuur_mailen", mail()).await.id();
    let mut call = mail();
    call["ook_naast_voorstel"] = json!(first);
    let second = talk.call("factuur_mailen", call).await.id();
    fake.answer("POST factuur/mail", json!({"__wait": true}));
    let approvals = &fake.state.approvals;
    assert!(approvals.decide(second, true, now_ms()));
    fake.until_sent().await;
    assert!(!approvals.unkept(first));
    approvals.disk_full_for_test(true);
    approvals.finish_unknown(second, &Value::Null, "kijk eerst".into(), now_ms());
    assert!(warned(&fake, first).is_some());
    assert!(approvals.unkept(first));
}

/// The same when EB MCP was killed while the one was on its way: the other waits as a new version after the start, once, and a yes
/// that was given before that sends nothing.
#[tokio::test]
async fn the_other_one_is_a_new_version_after_a_crash_as_well() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("factuur_mailen", mail()).await.id();
    let mut call = mail();
    call["ook_naast_voorstel"] = json!(first);
    let second = talk.call("factuur_mailen", call).await.id();
    let other = talk.call("mutatie_toevoegen", booking()).await.id();
    fake.answer("POST factuur/mail", json!({"__wait": true}));
    assert!(fake.state.approvals.decide(second, true, now_ms()));
    fake.until_sent().await;
    let again = fake.killed_and_started().await;
    let once_more = again.killed_and_started().await;
    for state in [&again, &once_more] {
        let approvals = &state.state.approvals;
        let revision = |id: u64| approvals.get(id).unwrap().record.proposal.revision;
        assert_eq!(
            approvals.get(second).unwrap().record.status,
            Status::Unknown
        );
        assert_eq!((revision(first), revision(other)), (2, 1));
        assert!(warned(state, first).is_some());
        assert!(!approvals.decide(first, true, now_ms()));
        assert!(approvals.approve_shown(first, 1, now_ms()).is_err());
    }
    assert_eq!(fake.sent().len(), 1);
}

/// What a change is about is taken from every look, and not only from the one that sends: its new version is held against what went
/// out by that.
#[tokio::test]
async fn a_look_says_what_a_change_is_about() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        saved["detail"]["known"]["concerns"] = json!([]);
    });
    let again = fake.started_from(dir).await;
    let other = json!({"id": 12, "onderwerp": "Herinnering", "bericht": "Hierbij nog eens"});
    let other = again.talk().await.call("factuur_mailen", other).await.id();
    fake.answer("POST factuur/mail", json!({"__status": 500}));
    assert!(again.state.approvals.decide(other, true, now_ms()));
    assert_eq!(again.ended(other).await.status, Status::Unknown);
    assert_eq!(
        warned(&again, id),
        None,
        "its file does not say that it is about this invoice"
    );
    fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 90.0}]),
    );
    again.state.approvals.look(id).unwrap().await.unwrap();
    assert!(warned(&again, id).unwrap().contains("factuur F00012"));
}
