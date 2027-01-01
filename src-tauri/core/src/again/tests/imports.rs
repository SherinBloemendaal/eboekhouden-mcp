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

const TWO_COFFEES: &str = "Datum;Tekst;Bedrag\n\
01-12-2026;Koffie;-5,00\n\
01-12-2026;Koffie;-5,00\n";

/// Two lines that say the same are two. When the second went by a file of its own it is known as the second, and not as the first once more.
#[tokio::test]
async fn of_lines_that_say_the_same_it_is_known_which_ones_went() {
    let open = open().await;
    let wanted = |name: &str, text: &str, dedupe: bool| {
        let mut wanted = open.wanted(name, text);
        wanted["columns"] = json!({"day": 0, "text": 1, "amount": 2, "start": 2});
        wanted["dedupe"] = json!(dedupe);
        wanted
    };
    let before = async |one: &Value| {
        let lines = open.lines(one, "").await["lines"].clone();
        let all = lines.as_array().unwrap().iter();
        all.map(|one| one["before"] == true).collect::<Vec<_>>()
    };
    let one = "Datum;Tekst;Bedrag\n01-12-2026;Koffie;-5,00\n";
    let first = open.good(open.made(&wanted("een.csv", one, true)).await);
    assert_eq!(open.says_yes(&first).await.0, "done");
    let both = open.good(open.made(&wanted("twee.csv", TWO_COFFEES, true)).await);
    assert_eq!(before(&both).await, [true, false]);
    let second = json!({"ticks": {"kind": "lines", "on": [], "off": [2]}, "dedupe": false});
    let second = open.good(open.change(&both, second).await);
    assert_eq!(open.says_yes(&second).await.0, "done");
    // A third file with both of them and one more that says the same: that one is new.
    let text = format!("{TWO_COFFEES}01-12-2026;Koffie;-5,00\n02-12-2026;Thee;-3,00\n");
    let third = open.good(open.made(&wanted("drie.csv", &text, true)).await);
    assert_eq!(before(&third).await, [true, true, false, false]);
    let off = open.change(&third, json!({"dedupe": false})).await;
    assert_eq!(off.refused(), is(409, "doubles_stay_out"));
}

/// A large file goes in parts. What is left of it was not read in, whatever column is taken for its text.
#[tokio::test]
async fn the_rest_of_a_file_that_went_in_part_was_not_read_in() {
    let open = open().await;
    let first = open.make("december.csv", FILE).await;
    let one = json!({"ticks": {"kind": "none"}});
    let one = open.good(open.change(&first, one).await);
    let one_line = json!({"ticks": {"kind": "lines", "on": [3], "off": []}});
    let one = open.good(open.change(&one, one_line).await);
    assert_eq!(one["counts"]["chosen"], 1);
    assert_eq!(open.says_yes(&one).await.0, "done");
    for text in [1, 2] {
        let mut wanted = open.wanted("december.csv", FILE);
        wanted["columns"]["text"] = json!(text);
        let rest = open.good(open.made(&wanted).await);
        let lines = open.lines(&rest, "").await["lines"].clone();
        let before = lines.as_array().unwrap().iter();
        let before = before.filter(|one| one["before"] == true);
        let before: Vec<Value> = before.map(|one| one["line"].clone()).collect();
        assert_eq!(before, [json!(3)], "column {text}");
        let warned = rest["warnings"][0]["text"].as_str().unwrap();
        assert!(warned.starts_with("1 van de 6 regels"), "{warned}");
        let id: u64 = rest["id"].as_str().unwrap().parse().unwrap();
        assert!(open.fake.state.approvals.refuse(id, now_ms()));
        // None of it went, so none of its lines are kept.
        let over = open.import(&rest["id"]).await;
        assert_eq!(over["counts"]["chosen"], 6);
        assert_eq!(open.lines(&over, "").await["lines"], json!([]));
    }
}

/// Which one of two that say the same went does not change with the line the file is chosen to start at.
#[tokio::test]
async fn where_a_file_starts_does_not_change_which_line_went() {
    let open = open().await;
    let mut wanted = open.wanted("twee.csv", TWO_COFFEES);
    wanted["columns"] = json!({"day": 0, "text": 1, "amount": 2, "start": 3});
    let second = open.good(open.made(&wanted).await);
    assert_eq!(second["counts"]["all"], 1);
    assert_eq!(open.says_yes(&second).await.0, "done");
    wanted["columns"]["start"] = json!(2);
    let both = open.good(open.made(&wanted).await);
    let lines = open.lines(&both, "").await["lines"].clone();
    let before = lines.as_array().unwrap().iter();
    let before: Vec<bool> = before.map(|one| one["before"] == true).collect();
    assert_eq!(before, [false, true]);
}

/// A part of the lines without a day keeps no file from being shown: its owner can choose the columns.
#[tokio::test]
async fn a_file_of_which_a_part_has_no_day_is_shown() {
    let open = open().await;
    let text = "Datum;Tekst;Bedrag\n01-12-2026;Koffie;10\n;Thee;20\n;Taart;30\n";
    let found = read(&open, "deels.csv", text).await;
    assert_eq!(
        found["guessed"],
        json!({"day": null, "text": found["guessed"]["text"], "amount": null})
    );
    // A letter with a day in one line and a number in another is none.
    let letter = "Beste klant, hierbij het afschrift\nDatum, 01-12-2026\nAantal, 3\n";
    let given = file("brief.csv", letter);
    let none = open.send("POST", "/imports/read", &given).await;
    assert_eq!(none.refused(), is(400, "not_readable"));
}

/// Two columns can have one name: they are chosen by their place.
#[tokio::test]
async fn of_two_columns_with_one_name_the_chosen_one_is_taken() {
    let open = open().await;
    let text = "Datum;Tekst;Bedrag;Bedrag\n01-12-2026;Koffie;1,00;-5,00\n";
    let mut wanted = open.wanted("dubbel.csv", text);
    wanted["columns"] = json!({"day": 0, "text": 1, "amount": 3, "start": 2});
    let made = open.good(open.made(&wanted).await);
    assert_eq!(
        (&made["money_in"], &made["money_out"]),
        (&json!("0"), &json!("-500"))
    );
    assert_eq!(open.says_yes(&made).await.0, "done");
    assert_eq!(open.uploaded(), [["01-12-2026;\"Koffie\";-5,00"]]);
}

/// What the rules did is only said when e-Boekhouden says it.
#[tokio::test]
async fn a_number_that_is_not_said_is_not_0() {
    let open = open().await;
    open.fake.answer("POST import/verwerk", json!({}));
    let first = open.make("december.csv", FILE).await;
    open.says_yes(&first).await;
    let outcome = open.import(&first["id"]).await["outcome"].clone();
    let known = (&outcome["read_in"], &outcome["double"]);
    assert_eq!(known, (&json!(5), &json!(1)), "{outcome}");
    for name in ["booked", "open", "failed"] {
        assert_eq!(outcome[name], Value::Null, "{name}: {outcome}");
    }
}

/// After a history that was lost the numbers begin again. What the other one with this number read in was not read in by this one.
#[tokio::test]
async fn another_one_of_before_with_the_same_number_is_not_this_one() {
    let open = open().await;
    let first = open.make("december.csv", FILE).await;
    assert_eq!(first["warnings"], json!([]));
    let id: u64 = first["id"].as_str().unwrap().parse().unwrap();
    let state = &open.fake.state;
    let detail = state.approvals.get(id).unwrap();
    let statement = state.approvals.open_statement(id).unwrap();
    let lines = statement.chosen();
    let lines = lines.iter().map(|one| one.key());
    let place = 26852133;
    let other = (id, detail.record.proposal.asked_at - 1);
    state.imported.goes(place, other, "another", lines).unwrap();
    let now = open.import(&first["id"]).await;
    assert!(now["warnings"].to_string().contains("al eens ingelezen"));
    let off = open.change(&now, json!({"dedupe": false})).await;
    assert_eq!(off.refused(), is(409, "doubles_stay_out"));
}

/// The account of one that waits is gone at e-Boekhouden, and it comes to stand on the one where nobody knows what became of the same file.
#[tokio::test]
async fn an_account_that_goes_away_is_no_way_around_one_that_is_not_known() {
    let open = open().await;
    open.fake.answers.lock().unwrap().remove("HUB ImportFile");
    let waits = open.make("december.csv", FILE).await;
    let waits = open.good(open.change(&waits, json!({"ledger": "26852140"})).await);
    let unknown = open.make("december.csv", FILE).await;
    assert_eq!(open.says_yes(&unknown).await.0, "not_known");
    open.fake.answer(
        "GET grootboekrekening/bankgiro",
        json!([{"id": 26852133, "code": "1100", "omschrijving": "Betaalrekening", "inactief": false}]),
    );
    // It says by now that the same can have gone already, on the other account.
    let waits = open.import(&waits["id"]).await;
    assert_eq!(open.says_yes(&waits).await.0, "not_done");
    let now = open.import(&waits["id"]).await;
    assert_eq!(now["ledger"]["id"], "26852133");
    assert!(now["warnings"].to_string().contains("al eens ingelezen"));
    assert_eq!(
        open.hand_out(&now).await.refused(),
        is(409, "already_there")
    );
    let id: u64 = now["id"].as_str().unwrap().parse().unwrap();
    let other: u64 = unknown["id"].as_str().unwrap().parse().unwrap();
    let version = now["version"].as_u64().unwrap();
    let approvals = &open.fake.state.approvals;
    assert_eq!(
        approvals.approve_shown(id, version, now_ms()),
        Err(crate::approvals::NotApproved::SameFile(other))
    );
    assert_eq!(open.read_in(), 1);
    // Its owner looked, and then it can go.
    approvals.settle(other, now_ms()).unwrap();
    assert_eq!(open.hand_out(&now).await.status, 200);
}

/// One of before 0.19.0 does not say which file it was. Until somebody looked what became of it, it can be this one.
#[tokio::test]
async fn one_of_an_older_version_that_is_not_known_holds_back_every_statement() {
    let open = open().await;
    open.fake.answers.lock().unwrap().remove("HUB ImportFile");
    let old = open.make("december.csv", FILE).await;
    assert_eq!(open.says_yes(&old).await.0, "not_known");
    let id: u64 = old["id"].as_str().unwrap().parse().unwrap();
    let approvals = &open.fake.state.approvals;
    approvals.as_before_the_sheets(id);
    let wanted = open.wanted("kwartaal.csv", LONGER);
    assert_eq!(open.made(&wanted).await.refused(), is(409, "already_there"));
    approvals.settle(id, now_ms()).unwrap();
    open.make("kwartaal.csv", LONGER).await;
}

/// Whole numbers can be amounts, and nothing in the file says so. Its owner does.
#[tokio::test]
async fn a_column_that_is_not_found_can_be_chosen() {
    let open = open().await;
    let text = "Datum;Tekst;Bedrag\n01-12-2026;Koffie;10\n02-12-2026;Thee;20\n";
    let found = read(&open, "heel.csv", text).await;
    assert_eq!(found["columns"]["amount"], Value::Null, "{found}");
    let mut wanted = open.wanted("heel.csv", text);
    wanted["columns"] = json!({"day": 0, "text": 1, "amount": 2, "start": 2});
    let made = open.good(open.made(&wanted).await);
    assert_eq!(made["money_in"], "3000");
    assert_eq!(open.says_yes(&made).await.0, "done");
}

/// A line that does not say on which account it stands is not held to be here, and gives no number when it is one of these.
#[tokio::test]
async fn a_line_of_the_bank_without_its_account_gives_no_number() {
    let open = open().await;
    open.fake.answers.lock().unwrap().remove("HUB ImportFile");
    let first = open.make("december.csv", FILE).await;
    assert_eq!(open.says_yes(&first).await.0, "not_known");
    let path = format!("/imports/{}/look", first["id"].as_str().unwrap());
    let day = "2026-12-03T00:00:00";
    let here = json!([1, day, -84.7, "Papierhandel West", 26852133]);
    let nowhere = json!([2, day, -84.7, "Papierhandel West", null]);
    let other = json!([3, day, -1.0, "Iets anders", null]);
    for (rows, there) in [
        (json!([here, other]), Some(1)),
        (json!([here, nowhere]), Some(1)),
        (json!([nowhere]), None),
    ] {
        open.fake
            .answer("GET import/gridtable", bank_lines(rows.clone()));
        let looked = open.call("POST", &path).await;
        match there {
            Some(there) => assert_eq!(open.good(looked)["found"]["there"], there, "{rows}"),
            None => assert_eq!(looked.refused(), is(409, "not_looked"), "{rows}"),
        }
    }
    // It says that there are more lines and gives none, or a line that cannot be read: that is no number either.
    let mut less = bank_lines(json!([]));
    less["rowCount"] = json!(3);
    for page in [
        less,
        bank_lines(json!([[
            1,
            "geen dag",
            -84.7,
            "Papierhandel West",
            26852133
        ]])),
    ] {
        open.fake.answer("GET import/gridtable", page.clone());
        let looked = open.call("POST", &path).await;
        assert_eq!(looked.refused(), is(409, "not_looked"), "{page}");
    }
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
    // Nor once the history does not have it any more.
    let id: u64 = first["id"].as_str().unwrap().parse().unwrap();
    open.fake.state.approvals.clear().unwrap();
    assert!(open.fake.state.approvals.get(id).is_none());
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
    let file = folder.join("26852133.json");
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
        500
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
    // Nor by the word for more of them, nor by asking for all that waits.
    let more = json!({"voorstel_ids": [id]});
    assert!(talk.call("voorstel_tonen", more).await.error);
    for tool in ["akkoord_status", "voorstel_tonen"] {
        let all = talk.call(tool, json!({})).await.text;
        assert!(!all.contains("december"), "{tool}: {all}");
    }
    // Nor one that is not there yet: it can be the owner's by the time the tool looks.
    for tool in ["akkoord_status", "akkoord_opnieuw_vragen", "voorstel_tonen"] {
        let next = talk.call(tool, json!({"voorstel_id": id + 1})).await;
        assert!(
            next.error && next.questions.is_empty(),
            "{tool}: {}",
            next.text
        );
    }
    // One that came up right after the call was looked at is the owner's as well.
    let approvals = &open.fake.state.approvals;
    assert_eq!(
        approvals.withdraw(id, "weg".into(), now_ms()),
        Err(crate::approvals::NotWithdrawn::Unknown)
    );
    let in_chat = crate::approvals::Place::Chat;
    assert_eq!(
        approvals.approve_in_chat(id, None, in_chat, "ja".into(), now_ms()),
        Err(crate::approvals::NotApproved::Gone)
    );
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
}

/// More for agents has a switch of its own: that a booking takes a yes says nothing of it, nor the other way round.
#[tokio::test]
async fn a_yes_to_more_rights_has_its_own_switch() {
    use crate::owner::switch::{BOOKINGS, RIGHTS, always_with};
    let fake = Fake::new(Rights::OFF).await.serve(true).await;
    let (sure, program) = (|_: &std::path::Path| Ok(()), checker(&fake, NO));
    let the_same = || crate::yes::Checker {
        program: program.program.clone(),
        wait: program.wait,
    };
    let apart = vec![
        BOOKINGS.apart_with(&fake.dir, the_same(), sure),
        RIGHTS.apart_with(&fake.dir, the_same(), sure),
        always_with(the_same(), sure),
    ];
    fake.state
        .open_yeses_for(&fake.dir, None, apart, crate::yes::LIFE);
    BOOKINGS.on_for_test(&fake.dir);
    let open = Open::new(fake).await;
    let more = json!({"draws": ["books/right/1"], "rights": {"change": "asks"}});
    let says = async |open: &Open| open.get("/status").await["yes"]["rights"].clone();
    assert_eq!(says(&open).await, false);
    let statement = open.prepare(&open.path(), more).await;
    assert_eq!(
        open.confirm(&open.path(), &statement).await.refused(),
        is(403, "confirm_off")
    );
    RIGHTS.on_for_test(&open.fake.dir);
    BOOKINGS.off(&open.fake.dir).unwrap();
    assert_eq!(says(&open).await, true);
    assert_eq!(
        outcome(&open.confirm(&open.path(), &statement).await).0,
        "done"
    );
    assert_eq!(open.company().await["rights"]["change"], "asks");
}

/// What the dashboard counts: what surely went out, and null as soon as one of them has an end that nobody knows.
#[tokio::test]
async fn what_went_out_by_mail_is_counted_and_is_null_when_it_is_not_known() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let checker = checker(&fake, NO);
    let open = with_checker(fake, true, &checker).await;
    let sent = async |since: &str, until: &str| {
        let all = open
            .get(&format!("/sent?since={since}&until={until}"))
            .await;
        (
            all["invoices_mailed"].clone(),
            all["reminders_sent"].clone(),
        )
    };
    // Before it began here nobody knows what went.
    let (ever, later) = ("2020-01-01T00:00:00Z", "2090-01-01T00:00:00Z");
    assert_eq!(sent(ever, later).await, (Value::Null, Value::Null));
    open.fake.state.approvals.nothing_was_lost();
    assert_eq!(sent(ever, later).await, (json!(0), json!(0)));
    let long_ago = ever;
    assert_eq!(sent(long_ago, later).await, (json!(0), json!(0)));
    let talk = open.fake.talk().await;
    let ends = async || {
        let id = talk.call("factuur_mailen", mail()).await.id();
        assert!(open.fake.state.approvals.decide(id, true, now_ms()));
        open.fake.ended(id).await.status
    };
    assert_eq!(ends().await, Status::Done);
    assert_eq!(sent(long_ago, later).await, (json!(1), json!(0)));
    assert_eq!(
        sent(long_ago, "2021-01-01T00:00:00Z").await,
        (json!(0), json!(0))
    );
    // Of the next one nobody knows whether it went, so nobody knows how many did. Of the reminders it says nothing.
    open.fake
        .answer("POST factuur/mail", json!({"__status": 500}));
    assert_eq!(ends().await, Status::Unknown);
    assert_eq!(sent(long_ago, later).await, (Value::Null, json!(0)));
    // After clearing nobody knows here how many that were. Of a time after it that is known.
    open.fake.state.approvals.clear().unwrap();
    assert_eq!(sent(long_ago, later).await, (Value::Null, Value::Null));
    let soon = "2089-01-01T00:00:00Z";
    assert_eq!(sent(soon, later).await, (json!(0), json!(0)));
    for wrong in ["/sent", "/sent?since=gisteren&until=nu"] {
        assert_eq!(
            open.call("GET", wrong).await.refused(),
            is(400, "bad_request")
        );
    }
}
