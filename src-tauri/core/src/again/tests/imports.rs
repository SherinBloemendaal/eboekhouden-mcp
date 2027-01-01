//! Reading a bank statement in from Gideon: the calls of `owner/imports.rs` over the real socket, with what reached the stand-in as the measure. Above all
//! that nothing is read in twice.

use base64::Engine;

use super::beside::with_checker;
use super::socket::{Answer, Open, example, is, same_shape};
use super::yes::{NO, checker, outcome};
use super::*;
use crate::approvals::Status;

const FILE: &str = "Boekdatum;Mededeling;Kaart;Mutatie\r\n\
02-12-2026;Studio Plataan · factuur 1042;4821;1.250,00\r\n\
03-12-2026;Papierhandel West;4821;-84,70\r\n\
04-12-2026;Parkeren Haven;7360;-16,50\r\n\
06-12-2026;Werkplaats Zuid · huur;4821;240,00\r\n\
07-12-2026;Borg fiets;7360;-50,00\r\n\
07-12-2026;Borg fiets retour;7360;50,00\r\n\
08-12-2026;Koffie aan de kade;4821;\r\n";
/// The quarter: two lines of the file above, and one of before.
const LONGER: &str = "Boekdatum;Mededeling;Kaart;Mutatie\n\
12-11-2026;Bloemen;4821;-12,00\n\
03-12-2026;Papierhandel West;4821;-84,70\n\
04-12-2026;Parkeren Haven;7360;-16,50\n";

const DRAWS: &str = "books/booking/2";

/// A server with two accounts a statement can be read in on, on which agents may do nothing.
async fn open() -> Open {
    let fake = Fake::new(Rights::OFF).await.serve(true).await;
    fake.answer(
        "GET grootboekrekening/bankgiro",
        json!([
            {"id": 26852133, "code": "1100", "omschrijving": "Betaalrekening", "inactief": false},
            {"id": 26852140, "code": "1120", "omschrijving": "Creditcard", "inactief": false}
        ]),
    );
    fake.answer(
        "POST importfile/uploadfile",
        json!({"fileId": 1, "fileFormat": "CSV_SEMIL", "customFileId": 2}),
    );
    fake.answer("GET importfile/csv/response", json!({
        "request": {"step": 0, "importfile": {"data": "QUJD", "name": "a.csv", "size": 3, "type": "text/csv"}, "fileGuid": "g", "sheet": 1, "startFromRow": 0},
        "response": {"requiredTargetColumns": ["Datum", "Omschrijving", "Bedrag"]}
    }));
    fake.answer(
        "POST hub/ImportFile/negotiate",
        json!({"negotiateVersion": 1, "connectionToken": "t"}),
    );
    fake.answer("HUB ImportFile", json!({"__double": 1}));
    fake.answer("POST import/verwerk", json!({"__booked": 1}));
    let checker = checker(&fake, NO);
    with_checker(fake, true, &checker).await
}

fn file(name: &str, text: &str) -> Value {
    let content = base64::engine::general_purpose::STANDARD.encode(text);
    json!({"name": name, "content": content})
}

/// The two of a version that every call names.
fn seen(one: &Value) -> Value {
    json!({"version": one["version"], "shown": one["shown"]})
}

fn with(one: &Value, more: Value) -> Value {
    let mut all = seen(one);
    all.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    all
}

impl Open {
    fn wanted(&self, name: &str, text: &str) -> Value {
        json!({
            "company": self.fake.account.id, "ledger": "26852133", "columns": {"day": 0, "text": 1, "amount": 3, "start": 2}, "dedupe": true,
            "file": file(name, text)
        })
    }

    async fn made(&self, wanted: &Value) -> Answer {
        self.send("POST", "/imports", wanted).await
    }

    async fn make(&self, name: &str, text: &str) -> Value {
        self.good(self.made(&self.wanted(name, text)).await)
    }

    fn good(&self, answer: Answer) -> Value {
        let body = answer.json();
        assert_eq!(answer.status, 200, "{body}");
        body["import"].clone()
    }

    async fn import(&self, id: &Value) -> Value {
        self.get(&format!("/imports/{}", id.as_str().unwrap()))
            .await["import"]
            .clone()
    }

    async fn change(&self, one: &Value, to: Value) -> Answer {
        let path = format!("/imports/{}", one["id"].as_str().unwrap());
        self.send("PATCH", &path, &with(one, to)).await
    }

    async fn lines(&self, one: &Value, more: &str) -> Value {
        let (id, version, shown) = (&one["id"], &one["version"], &one["shown"]);
        let path = format!(
            "/imports/{}/lines?version={version}&shown={}{more}",
            id.as_str().unwrap(),
            shown.as_str().unwrap()
        );
        self.get(&path).await
    }

    async fn hand_out(&self, one: &Value) -> Answer {
        let path = format!("/imports/{}/hand-out", one["id"].as_str().unwrap());
        self.send("POST", &path, &seen(one)).await
    }

    /// The statement for a yes to this one as it is shown here.
    async fn statement(&self, one: &Value) -> Value {
        let shown = json!({"id": one["id"], "version": one["version"], "shown": one["shown"]});
        self.prepare(
            "/proposals",
            json!({"draws": [DRAWS], "proposals": [shown]}),
        )
        .await
    }

    async fn says_yes(&self, one: &Value) -> (String, Value) {
        let statement = self.statement(one).await;
        self.gives_yes(&statement).await
    }

    async fn gives_yes(&self, statement: &Value) -> (String, Value) {
        let body = self.confirm("/proposals", statement).await.json();
        (
            body["outcome"].as_str().unwrap().to_owned(),
            body["parts"][0]["why"].clone(),
        )
    }

    /// The lines of every file that went to e-Boekhouden, as it got them.
    fn uploaded(&self) -> Vec<Vec<String>> {
        let sent = self.fake.sent.lock().unwrap();
        let files = sent
            .iter()
            .filter(|(key, _)| key == "POST importfile/uploadfile");
        files
            .map(|(_, body)| {
                let csv = base64::engine::general_purpose::STANDARD
                    .decode(body["fileData"].as_str().unwrap());
                let csv = String::from_utf8(csv.unwrap()).unwrap();
                csv.lines().skip(1).map(str::to_owned).collect()
            })
            .collect()
    }

    /// How often lines were read in.
    fn read_in(&self) -> usize {
        let sent = self.fake.sent.lock().unwrap();
        sent.iter()
            .filter(|(key, _)| key == "HUB ImportFile")
            .count()
    }
}

/// The whole road, in the shapes of the contract: read, put up, changed, asked, a yes, and what came of it. In a company where agents may do nothing.
#[tokio::test]
async fn a_file_of_the_owner_goes_as_it_was_chosen_and_signed() {
    let open = open().await;
    let read = self::read(&open, "december.csv", FILE).await;
    same_shape(&read, &example("import-file-read"), "");
    for (name, value) in example("import-file-read").as_object().unwrap() {
        if name != "before" && name != "sample" {
            assert_eq!(&read[name], value, "{name}");
        }
    }
    assert_eq!(read["sample"], example("import-file-read")["sample"]);
    let ledgers = open
        .get(&format!("/companies/{}/ledgers", open.fake.account.id))
        .await;
    assert_eq!(ledgers["ledgers"], example("import-ledgers")["ledgers"]);
    assert!(open.fake.sent().is_empty(), "nothing went anywhere");

    let first = open.make("december.csv", FILE).await;
    same_shape(&first, &example("import-import"), "");
    assert_eq!(
        (&first["edition"], &first["from"], &first["ways"]),
        (&json!(1), &json!("owner"), &json!(["gideon"]))
    );
    assert_eq!(
        first["counts"],
        json!({"all": 7, "chosen": 6, "left_out": 0, "unreadable": 1})
    );
    // Two of one day that cancel each other, by a rule. Each says which the other is.
    let pair = json!([{"test": {"kind": "pair"}, "on": true}]);
    let path = format!("/imports/{}/rules", first["id"].as_str().unwrap());
    let tried = open
        .send("POST", &path, &with(&first, json!({"rules": pair})))
        .await
        .json();
    assert_eq!(
        (&tried["left_out"], &tried["first"][0]["why"]),
        (&json!(2), &json!({"kind": "pair", "rule": 0, "line": 7}))
    );
    assert_eq!(
        open.import(&first["id"]).await["version"],
        first["version"],
        "that was a try"
    );
    let second = open.good(open.change(&first, json!({"rules": pair})).await);
    // Nobody was shown the one before, so it is no other edition.
    assert_eq!(
        (&second["version"], &second["edition"]),
        (&json!(2), &json!(1))
    );
    let theirs = example("import-import");
    for name in [
        "counts",
        "money_in",
        "money_out",
        "first_day",
        "last_day",
        "card",
        "columns",
        "chosen",
        "sample",
        "rules",
    ] {
        assert_eq!(second[name], theirs[name], "{name}");
    }
    let lines = open.lines(&second, "").await;
    assert_eq!(lines["lines"], example("import-lines")["lines"]);
    assert_eq!((&lines["next"], &lines["of"]), (&Value::Null, &json!(7)));
    assert_eq!(
        open.lines(&second, "&which=chosen&search=haven%20PARK")
            .await["of"],
        1
    );

    // Asked, and then another selection: what was shown before is over.
    let asked = open.good(open.hand_out(&second).await);
    assert_eq!(seen(&asked), seen(&second));
    let before = open.statement(&second).await;
    let signed = &before["about"]["import"];
    same_shape(signed, &example("yes-import")["about"]["import"], "");
    for name in [
        "lines",
        "money_in",
        "money_out",
        "left_out",
        "dedupe",
        "runs_rules",
        "for_good",
        "ledger",
        "file",
    ] {
        assert_eq!(
            signed[name],
            example("yes-import")["about"]["import"][name],
            "{name}"
        );
    }
    let third = open.good(
        open.change(
            &second,
            json!({"ticks": {"kind": "lines", "on": [], "off": [4]}}),
        )
        .await,
    );
    assert_eq!(
        (&third["version"], &third["edition"], &third["money_out"]),
        (&json!(3), &json!(2), &json!("-8470"))
    );
    assert_eq!(
        open.gives_yes(&before).await,
        ("not_done".into(), json!("changed"))
    );
    assert!(open.uploaded().is_empty());
    assert_eq!(
        open.change(&second, json!({"dedupe": false}))
            .await
            .refused(),
        is(409, "changed")
    );

    assert_eq!(open.says_yes(&third).await, ("done".into(), Value::Null));
    assert_eq!(
        open.uploaded(),
        [[
            "02-12-2026;\"Studio Plataan · factuur 1042\";1250,00",
            "03-12-2026;\"Papierhandel West\";-84,70",
            "06-12-2026;\"Werkplaats Zuid · huur\";240,00"
        ]]
    );
    let done = open.import(&first["id"]).await;
    same_shape(&done, &example("import-import-done"), "");
    assert_eq!(
        (&done["state"], &done["place"]),
        (&json!("done"), &json!("gideon"))
    );
    assert_eq!(
        done["outcome"],
        json!({"sent": 3, "read_in": 2, "double": 1, "maybe_double": 0, "booked": 1, "open": 1, "failed": 0})
    );
    let went = open.lines(&done, "").await;
    assert_eq!(went["of"], 3);
    assert_eq!(open.get("/imports").await["imports"], json!([]));
}

async fn read(open: &Open, name: &str, text: &str) -> Value {
    let answer = open.send("POST", "/imports/read", &file(name, text)).await;
    let body = answer.json();
    assert_eq!(answer.status, 200, "{body}");
    body["read"].clone()
}

#[tokio::test]
async fn the_same_file_waits_once_whatever_it_is_called_and_wherever_it_is_put() {
    let open = open().await;
    let first = open.make("december.csv", FILE).await;
    let again = open.made(&open.wanted("Afschrift (1).csv", FILE)).await;
    assert_eq!(again.refused(), is(409, "already_there"));
    assert_eq!(again.json()["import"]["id"], first["id"]);
    // Two at one moment: one of them is first.
    let quarter = open.wanted("kwartaal.csv", LONGER);
    let (one, two) = tokio::join!(open.made(&quarter), open.made(&quarter));
    let mut all = [one.status, two.status];
    all.sort_unstable();
    assert_eq!(all, [200, 409]);
    // On another account it is another one, and does not come over while the first is there.
    let mut elsewhere = open.wanted("december.csv", FILE);
    elsewhere["ledger"] = json!("26852140");
    let second = open.good(open.made(&elsewhere).await);
    let over = open.change(&second, json!({"ledger": "26852133"})).await;
    assert_eq!(over.refused(), is(409, "already_there"));
    assert_eq!(over.json()["import"]["id"], first["id"]);
    assert_eq!(
        open.import(&second["id"]).await["version"],
        second["version"]
    );
    let path = format!(
        "/proposals/{}?version={}&shown={}",
        first["id"].as_str().unwrap(),
        first["version"],
        first["shown"].as_str().unwrap()
    );
    assert_eq!(open.call("DELETE", &path).await.status, 200);
    let over = open.good(open.change(&second, json!({"ledger": "26852133"})).await);
    assert_eq!(over["ledger"]["code"], "1100");
    // One that was refused is still there to be seen, and waits nowhere.
    let refused = open.import(&first["id"]).await;
    assert_eq!(
        (&refused["state"], &refused["place"]),
        (&json!("refused"), &json!("gideon"))
    );
}

/// A statement over a longer time has lines of one that was read in.
#[tokio::test]
async fn what_was_read_in_before_is_said_of_each_line_and_is_never_read_in_without_leaving_out_doubles()
 {
    let open = open().await;
    let first = open.make("december.csv", FILE).await;
    assert_eq!(open.says_yes(&first).await.0, "done");
    for (name, text, before) in [("december.csv", FILE, 6), ("kwartaal.csv", LONGER, 2)] {
        let mut wanted = open.wanted(name, text);
        wanted["dedupe"] = json!(false);
        assert_eq!(
            open.made(&wanted).await.refused(),
            is(409, "doubles_stay_out"),
            "{name}"
        );
        let again = open.make(name, text).await;
        let warned = again["warnings"][0]["text"].as_str().unwrap();
        assert!(warned.contains("al eens ingelezen"), "{warned}");
        let lines = open.lines(&again, "").await;
        let all = lines["lines"].as_array().unwrap();
        assert_eq!(
            all.iter().filter(|one| one["before"] == true).count(),
            before,
            "{name}"
        );
        let off = json!({"dedupe": false});
        assert_eq!(
            open.change(&again, off.clone()).await.refused(),
            is(409, "doubles_stay_out")
        );
        // Without those lines it can go off, and then none of them can come along.
        let known = all
            .iter()
            .filter(|one| one["before"] == true)
            .map(|one| one["line"].clone());
        let known: Vec<Value> = known.collect();
        let without = json!({"ticks": {"kind": "lines", "on": [], "off": known}, "dedupe": false});
        if name == "kwartaal.csv" {
            let without = open.good(open.change(&again, without).await);
            assert_eq!(without["counts"]["chosen"], 1);
            let back = json!({"ticks": {"kind": "lines", "on": [3], "off": []}});
            assert_eq!(
                open.change(&without, back).await.refused(),
                is(409, "doubles_stay_out")
            );
        }
        // The statement says it too, whoever did not see it on the page.
        let now = open.import(&again["id"]).await;
        let signed = open.statement(&now).await;
        let warnings = signed["about"]["import"]["warnings"].as_array().unwrap();
        assert!(
            warnings
                .iter()
                .any(|one| one["text"].as_str().unwrap().contains("al eens ingelezen"))
        );
    }
    let before = read(&open, "x.csv", FILE).await["before"].clone();
    let states: Vec<&str> = before
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["waiting", "done"]);
}

/// Two that wait beside each other have the same lines, neither leaves out doubles, and both get a yes. The second is looked at once more right before it goes.
#[tokio::test]
async fn of_two_with_the_same_lines_the_second_does_not_go_on_the_yes_to_what_it_was() {
    let open = open().await;
    let wanted = |name: &str, text: &str| {
        let mut wanted = open.wanted(name, text);
        wanted["dedupe"] = json!(false);
        wanted
    };
    let first = open.good(open.made(&wanted("december.csv", FILE)).await);
    let second = open.good(open.made(&wanted("kwartaal.csv", LONGER)).await);
    let statements = (open.statement(&first).await, open.statement(&second).await);
    let (one, two) = tokio::join!(open.gives_yes(&statements.0), open.gives_yes(&statements.1));
    let mut all = [one.0.as_str(), two.0.as_str()];
    all.sort_unstable();
    assert_eq!(all, ["done", "not_done"]);
    assert_eq!((open.read_in(), open.uploaded().len()), (1, 1));
    // It waits as another edition, that says it and leaves the doubles out.
    let waits = open.get("/imports").await["imports"][0]["id"].clone();
    let waits = open.import(&waits).await;
    assert_eq!(
        (&waits["edition"], &waits["dedupe"]),
        (&json!(2), &json!(true))
    );
    assert!(waits["warnings"].to_string().contains("al eens ingelezen"));
    assert_eq!(open.says_yes(&waits).await.0, "done");
    assert_eq!(open.read_in(), 2);
}

/// No answer: nobody knows whether it was read in, so the same file is not taken until its owner looked.
#[tokio::test]
async fn what_nobody_knows_the_end_of_is_not_read_in_again_until_its_owner_looked() {
    let open = open().await;
    let answer = open
        .fake
        .answers
        .lock()
        .unwrap()
        .remove("HUB ImportFile")
        .unwrap();
    let first = open.make("december.csv", FILE).await;
    assert_eq!(open.says_yes(&first).await.0, "not_known");
    let unknown = open.import(&first["id"]).await;
    same_shape(&unknown, &example("import-import-unknown"), "");
    assert_eq!(
        (&unknown["state"], &unknown["outcome"]),
        (&json!("unknown"), &Value::Null)
    );
    assert_eq!(
        open.made(&open.wanted("december.csv", FILE))
            .await
            .refused(),
        is(409, "already_there")
    );
    assert_eq!(open.get("/imports").await["imports"][0]["state"], "unknown");

    // "Status controleren": four of the six stand at the lines of the bank. It stays what it is.
    let there = json!([
        [
            51,
            "2026-12-02T00:00:00",
            1250.0,
            "Studio Plataan · factuur 1042",
            26852133
        ],
        [
            52,
            "2026-12-03T00:00:00",
            -84.7,
            "Papierhandel West",
            26852133
        ],
        [53, "2026-12-04T00:00:00", -16.5, "Parkeren Haven", 26852133],
        [
            54,
            "2026-12-06T00:00:00",
            240.0,
            "Werkplaats Zuid · huur",
            26852133
        ],
        [55, "2026-12-07T00:00:00", -50.0, "Borg fiets", 26852140]
    ]);
    open.fake.answer("GET import/gridtable", bank_lines(there));
    let path = format!("/imports/{}/look", first["id"].as_str().unwrap());
    let looked = open.good(open.call("POST", &path).await);
    assert_eq!(
        (
            &looked["state"],
            &looked["found"]["there"],
            &looked["found"]["of"]
        ),
        (&json!("unknown"), &json!(4), &json!(6))
    );

    let settle = format!("/proposals/{}/settle", first["id"].as_str().unwrap());
    assert_eq!(open.call("POST", &settle).await.status, 200);
    assert_eq!(open.call("POST", &path).await.refused(), is(409, "ended"));
    open.fake.answer("HUB ImportFile", answer);
    // Its lines can be there, so they count as read in.
    let again = open.make("december.csv", FILE).await;
    assert!(again["warnings"].to_string().contains("al eens ingelezen"));
    let off = open.change(&again, json!({"dedupe": false})).await;
    assert_eq!(off.refused(), is(409, "doubles_stay_out"));
}

/// Nothing surely went, so those lines were not read in.
#[tokio::test]
async fn what_surely_did_not_go_counts_for_nothing() {
    let open = open().await;
    open.fake
        .answer("POST importfile/uploadfile", json!({"__status": 400}));
    let first = open.make("december.csv", FILE).await;
    assert_eq!(open.says_yes(&first).await.0, "not_done");
    assert_eq!(open.read_in(), 0);
    let again = open.make("december.csv", FILE).await;
    assert_eq!(again["warnings"], json!([]));
}

/// What cannot be looked up is not taken for nothing, and what cannot be written down does not go.
#[tokio::test]
async fn without_its_memory_nothing_is_read_in() {
    let open = open().await;
    open.fake.state.open_imported(&open.fake.dir);
    let first = open.make("december.csv", FILE).await;
    let statement = open.statement(&first).await;
    let folder = open.fake.dir.join("imported");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("{}-26852133.json", open.fake.account.id));
    std::fs::write(&file, "kapot").unwrap();
    assert_eq!(
        open.gives_yes(&statement).await,
        ("not_done".into(), json!("not_looked"))
    );
    assert_eq!(
        open.hand_out(&open.import(&first["id"]).await)
            .await
            .refused(),
        is(500, "internal")
    );
    assert_eq!(
        open.made(&open.wanted("kwartaal.csv", LONGER)).await.status,
        400
    );
    assert_eq!(
        (open.read_in(), std::fs::read_to_string(&file).unwrap()),
        (0, "kapot".to_owned())
    );
}

/// Agents may do nothing with what the owner gave, and what they may do is not about it.
#[tokio::test]
async fn an_agent_cannot_reach_what_the_owner_put_up() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let checker = checker(&fake, NO);
    let open = with_checker(fake, true, &checker).await;
    open.fake.answer(
        "GET grootboekrekening/bankgiro",
        json!([{"id": 26852133, "code": "1100", "omschrijving": "Betaalrekening", "inactief": false}]),
    );
    let first = open.make("december.csv", FILE).await;
    let id: u64 = first["id"].as_str().unwrap().parse().unwrap();
    let talk = open.fake.talk().await;
    for (tool, more) in [
        ("akkoord_status", json!({})),
        ("akkoord_intrekken", json!({})),
        ("akkoord_opnieuw_vragen", json!({})),
        ("voorstel_tonen", json!({})),
        ("akkoord_geven", json!({"antwoord_van_de_gebruiker": "ja"})),
    ] {
        let mut arguments = more;
        arguments["voorstel_id"] = json!(id);
        let said = talk.call(tool, arguments).await;
        assert!(said.error && said.questions.is_empty(), "{tool}");
        assert!(!said.text.contains("december"), "{tool}: {}", said.text);
    }
    let all = talk.call("akkoord_status", json!({})).await.text;
    assert!(!all.contains("december"), "{all}");
    // The same file, with rules of its own: it hears that it is there, and no more.
    let content = file("x", FILE)["content"].clone();
    let asked = json!({"naam": "a.csv", "inhoud_base64": content, "rekening": "1100", "overslaan": [{"richting": "af"}]});
    let said = talk.call("afschrift_inlezen", asked).await.text;
    assert!(said.contains("zelf in Gideon klaargezet"), "{said}");
    assert_eq!(open.fake.state.approvals.list().len(), 1);
    // Everything to read only, and there it still is. It goes back to nobody.
    let off = json!({"change": "off", "remove": "off", "send": "off", "heavy": "off"});
    assert_eq!(open.send("PATCH", &open.path(), &off).await.status, 200);
    let now = open.import(&first["id"]).await;
    assert_eq!(now["state"], "waiting");
    let back = with(&now, json!({"remark": "Anders."}));
    let path = format!("/proposals/{id}/return");
    assert_eq!(
        open.send("POST", &path, &back).await.refused(),
        is(403, "not_allowed")
    );
    assert_eq!(
        open.fake.state.approvals.get(id).unwrap().record.status,
        Status::Waiting
    );
}

#[tokio::test]
async fn nothing_is_asked_without_a_line_or_for_more_than_one_yes_can_show() {
    let open = open().await;
    let first = open.make("december.csv", FILE).await;
    let none = open.good(
        open.change(&first, json!({"ticks": {"kind": "none"}}))
            .await,
    );
    assert_eq!(none["counts"]["chosen"], 0);
    assert_eq!(
        open.hand_out(&none).await.refused(),
        is(409, "nothing_chosen")
    );
    let shown = json!({"id": none["id"], "version": none["version"], "shown": none["shown"]});
    let body = json!({"draws": [DRAWS], "proposals": [shown]});
    assert_eq!(
        open.send("POST", "/proposals/prepare", &body)
            .await
            .refused(),
        is(409, "nothing_chosen")
    );
    let back = open.good(
        open.change(&none, json!({"ticks": {"kind": "by_rules"}}))
            .await,
    );
    assert_eq!(back["counts"]["chosen"], 6);
    // An app of before, and one beside another.
    let shown = json!({"id": back["id"], "version": back["version"], "shown": back["shown"]});
    let old = json!({"draws": ["books/booking/1"], "proposals": [shown]});
    assert_eq!(
        open.send("POST", "/proposals/prepare", &old)
            .await
            .refused(),
        is(409, "app_too_old")
    );
    let other = open.make("kwartaal.csv", LONGER).await;
    let other = json!({"id": other["id"], "version": other["version"], "shown": other["shown"]});
    let two = json!({"draws": [DRAWS], "proposals": [shown, other]});
    assert_eq!(
        open.send("POST", "/proposals/prepare", &two)
            .await
            .refused(),
        is(403, "not_allowed")
    );

    let line = |at: usize| format!("02-12-2026;Regel {at} {};1;{at},00\n", "x".repeat(80));
    let many: String = (1..6000).map(line).collect();
    let many = open
        .make("jaar.csv", &format!("Datum;Tekst;Kaart;Bedrag\n{many}"))
        .await;
    let refused = open.hand_out(&many).await;
    assert_eq!(
        (refused.refused(), &refused.json()["reason"]),
        (is(403, "not_allowed"), &json!("too_large"))
    );
    let page = open.lines(&many, "&after=3000").await;
    assert_eq!(
        (
            page["lines"].as_array().unwrap().len(),
            &page["next"],
            &page["of"]
        ),
        (100, &json!(3100), &json!(5999))
    );
}

#[tokio::test]
async fn a_file_that_is_none_is_said_to_be_none() {
    let open = open().await;
    for (name, text, reason) in [
        ("afschrift.pdf", "%PDF-1.7", "no_csv"),
        ("leeg.csv", "", "no_csv"),
        ("brief.txt", "Beste klant,", "no_csv"),
        ("groot.csv", &"1;2\n".repeat(20_001), "too_large"),
    ] {
        let answer = open.send("POST", "/imports/read", &file(name, text)).await;
        assert_eq!(
            (answer.refused(), &answer.json()["reason"]),
            (is(400, "not_readable"), &json!(reason)),
            "{name}"
        );
    }
    let none = read(
        &open,
        "november.csv",
        "2026-11-03,Papierhandel West\n2026-11-05,Parkeren Haven\n",
    )
    .await;
    assert_eq!(
        (&none["guessed"]["amount"], &none["columns"][0]["name"]),
        (&Value::Null, &Value::Null)
    );
    let mut wanted = open.wanted("x.csv", FILE);
    wanted["columns"] = json!({"day": 1, "text": 0, "amount": 3, "start": 2});
    let answer = open.made(&wanted).await;
    assert_eq!(
        (answer.refused(), &answer.json()["reason"]),
        (is(400, "not_readable"), &json!("no_lines"))
    );
    // Nobody is signed in: that is said, and nobody signs in for it.
    open.fake.state.sign_out_for_owner(open.fake.account.id);
    let path = format!("/companies/{}/ledgers", open.fake.account.id);
    let answer = open.call("GET", &path).await;
    assert_eq!(
        (answer.refused(), &answer.json()["reason"]),
        (is(409, "not_looked"), &json!("signed_out"))
    );
}

/// A stop holds for this as for everything.
#[tokio::test]
async fn nothing_goes_after_a_stop() {
    let open = open().await;
    let first = open.make("december.csv", FILE).await;
    let statement = open.statement(&first).await;
    assert_eq!(open.call("POST", "/stop").await.status, 200);
    assert_eq!(
        open.confirm("/proposals", &statement).await.refused(),
        is(403, "stopped")
    );
    assert!(open.fake.sent().is_empty());
    let _ = outcome;
}
