//! What a change is allowed, what is shown of it, and what the history never forgets.

use super::*;

fn lines(fake: &Fake, id: u64) -> Vec<String> {
    let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
    lines
        .into_iter()
        .map(|l| format!("{}: {}", l.label, l.value))
        .collect()
}

/// A change that began where nothing is asked does not leave once the user set it to asking or off, also when it only waits for its
/// turn, which can be a minute. One with a yes goes on where it is asked.
#[tokio::test]
async fn a_right_is_looked_at_again_when_its_turn_has_come() {
    let fake = Fake::new(Rights::AUTO).await;
    let still = |had_yes: bool| {
        let (state, account) = (fake.state.clone(), fake.account.id);
        let still: crate::ebapi::Still = Arc::new(move || {
            let who = crate::proposals::identity(&state.accounts.get(account).unwrap());
            crate::tools::allowed_now(
                &state,
                account,
                &who,
                crate::accounts::Kind::Change,
                (had_yes, false),
            )
        });
        still
    };
    let post = |still| {
        crate::ebapi::leaving_if(
            still,
            fake.state.api_send(
                fake.account.id,
                "POST",
                "mutatie",
                &[],
                Some(&Value::Null),
                None,
                "test",
            ),
        )
    };
    assert!(post(still(false)).await.went);
    fake.rights(Rights::ASK);
    let held = post(still(false)).await;
    assert!(!held.went && held.error.unwrap().contains("akkoord vraagt"));
    assert!(post(still(true)).await.went, "it had a yes");
    fake.rights(Rights::OFF);
    assert!(!post(still(true)).await.went);
    assert_eq!(fake.sent().len(), 2);
}

/// What the user reads of a booking goes along with it, and what does not go along is refused.
#[tokio::test]
async fn a_relatie_that_does_not_go_along_is_refused() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    for (name, value) in [
        ("relatie_id", json!(812)),
        ("factuur", json!("2026-0141")),
        ("termijn", json!(14)),
    ] {
        let mut call = booking();
        call[name] = value;
        let said = talk.call("mutatie_toevoegen", call).await;
        assert!(said.error && said.text.contains(name), "{}", said.text);
    }
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 6, "datum": "2026-11-06T00:00:00", "rekening": 11, "omschrijving": "Parkeren", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 5}]
        }),
    );
    let edit = json!({"nr": 3908, "relatie_id": 812});
    let said = talk.call("mutatie_wijzigen", edit).await;
    assert!(
        said.error && said.text.contains("relatie_id"),
        "{}",
        said.text
    );
    assert_eq!(fake.state.approvals.count(), 0);
    let mut call = booking();
    call["regels"][0]["omschrijving"] = json!("Dagkaart");
    let id = talk.call("mutatie_toevoegen", call).await.id();
    let lines = lines(&fake, id);
    assert!(
        lines.contains(
            &"Regel 1: 2,00 op «4550 Bankkosten», btw «Geen btw», omschrijving: «Dagkaart»".into()
        ),
        "{lines:?}"
    );
}

/// An edit says what each thing was, and what goes.
#[tokio::test]
async fn an_edit_says_what_it_was() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 6, "datum": "2026-11-06T00:00:00", "rekening": 11, "relatieId": 812, "omschrijving": "Parkeren", "boekstuk": "B1", "inEx": "IN"},
            "mutatieRegels": [
                {"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 500},
                {"index": 1, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 3}
            ]
        }),
    );
    let id = fake
        .talk()
        .await
        .call(
            "mutatie_wijzigen",
            json!({"nr": 3908, "boekstuk": "", "regels": [{"tegenrekening": "4550", "bedrag": 100}]}),
        )
        .await
        .id();
    let lines = lines(&fake, id);
    for says in [
        "Regel 1: 100,00 op «4550 Bankkosten», btw «Geen btw»",
        "Regel 1 was: 500,00 op «4550 Bankkosten», btw «Geen btw»",
        "Vervalt: Regel 2: 3,00 op «4550 Bankkosten», btw «Geen btw»",
        "Vervalt: Boekstuk: «B1»",
        "Omschrijving: «Parkeren»",
        "Let op: bij deze mutatie staat relatie 812, en die gaat niet mee: e-Boekhouden kent er geen bij deze soort",
    ] {
        assert!(lines.contains(&says.to_owned()), "{says}: {lines:?}");
    }
}

/// An invoice uses up a bank line as well: another amount is said.
#[tokio::test]
async fn an_invoice_on_a_bank_line_of_another_amount_says_so() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let invoice = |bedrag: f64| {
        json!({
            "soort": "factuur_ontvangen", "datum": "2026-11-06", "rekening": "1010", "relatie_id": 812, "factuur": format!("F{bedrag}"),
            "regels": [{"tegenrekening": "4550", "bedrag": bedrag}], "bankregel_id": 7
        })
    };
    let told = |id: u64| {
        lines(&fake, id)
            .iter()
            .any(|l| l.contains("is niet het bedrag van de bankregel (2,00)"))
    };
    let other = talk.call("mutatie_toevoegen", invoice(1.0)).await.id();
    assert!(told(other), "{:?}", lines(&fake, other));
    let same = talk.call("mutatie_toevoegen", invoice(2.0)).await.id();
    assert!(!told(same), "{:?}", lines(&fake, same));
}

/// An invoice of the same day and amount is no payment: the bank line was not booked by it.
#[tokio::test]
async fn an_invoice_did_not_use_up_the_bank_line() {
    let amount = json!(-2.0);
    let row = |nr: u64, soort: Value| json!({"mutatieNr": nr, "bedrag": 2.0, "soortValue": soort});
    let booked =
        |rows: &[Value]| super::super::booked(rows, "2026-11-06", &amount).map(|b| b.number);
    assert_eq!(booked(&[row(900, json!(1))]), None);
    assert_eq!(booked(&[row(900, json!(1)), row(901, json!(6))]), Some(901));
    assert_eq!(booked(&[row(902, json!(4))]), Some(902));
    assert_eq!(booked(&[row(903, json!(5))]), None, "money that came in");
    assert_eq!(booked(&[row(904, Value::Null)]), None, "nobody can say");
}

/// Of three lines the first one goes: it is named, and the two that stay are not called other ones. A text that only repeated that of
/// the mutatie and goes is shown too.
#[tokio::test]
async fn an_edit_names_the_line_that_goes() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let regel = |bedrag: u32, text: &str| json!({"tegenRekening": 45, "btwCode": "GEEN", "bedrag": bedrag, "omschrijving": text});
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 7, "datum": "2026-11-06T00:00:00", "rekening": 11, "termijn": 14, "omschrijving": "Tol", "betalingsKenmerk": "K9", "inEx": "EX"},
            "mutatieRegels": [regel(500, ""), regel(300, "Tol"), regel(200, "")]
        }),
    );
    let talk = fake.talk().await;
    let edit = |regels: Value| json!({"nr": 3908, "regels": regels});
    let id = talk
        .call(
            "mutatie_wijzigen",
            edit(json!([{"tegenrekening": "4550", "bedrag": 300, "omschrijving": "Tol"}, {"tegenrekening": "4550", "bedrag": 200}])),
        )
        .await
        .id();
    let told = lines(&fake, id);
    assert!(
        told.contains(&"Vervalt: Regel 1: 500,00 op «4550 Bankkosten», btw «Geen btw»".into()),
        "{told:?}"
    );
    let was: Vec<_> = told.iter().filter(|l| l.contains(" was: ")).collect();
    assert_eq!(was, ["Totaal was: 1000,00"], "{told:?}");
    assert!(told.contains(&"Betalingstermijn: 14 dagen".into()));
    assert!(told.contains(&"Betalingskenmerk: «K9»".into()));

    let id = talk
        .call(
            "mutatie_wijzigen",
            edit(json!([{"tegenrekening": "4550", "bedrag": 500}, {"tegenrekening": "4550", "bedrag": 300}, {"tegenrekening": "4550", "bedrag": 200}])),
        )
        .await
        .id();
    let told = lines(&fake, id);
    assert!(
        told.contains(
            &"Regel 2 was: 300,00 op «4550 Bankkosten», btw «Geen btw», omschrijving: «Tol»".into()
        ),
        "{told:?}"
    );
}

/// Whatever way a change goes to e-Boekhouden, and whatever its tool makes of a request that did not leave: when the right goes down
/// at the moment its turn comes nothing goes, and it is refused. Not failed, not unknown, and it does not wait on.
#[tokio::test]
async fn a_right_that_goes_down_at_its_turn_refuses() {
    let pay = |fake: &Fake| {
        fake.answer(
            "GET openpost/gridtable/openpost",
            grid(
                &[
                    "mutFactuur",
                    "relatieId",
                    "sBedrijf",
                    "bedrag",
                    "teOntvangen",
                    "sVervaldatum",
                ],
                json!([["F001", 7, "Bakkerij Jansen", 121.0, 121.0, "01-10-2026"]]),
            ),
        );
        fake.answer(
            "GET relatie/7",
            json!({"id": 7, "bedrijf": "Bakkerij Jansen", "iban": "NL91ABNA0417164300"}),
        );
        fake.answer("GET administratie/iban", json!("NL20INGB0001234567"));
    };
    let dir = std::env::temp_dir().join(format!("ebmcp-turn-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    for (tool, call) in [
        ("mutatie_toevoegen", booking()),
        ("factuur_mailen", mail()),
        (
            "betaalbestand_maken",
            json!({"posten": [{"factuur": "F001", "relatie_id": 7}], "map": dir.to_str().unwrap()}),
        ),
    ] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        pay(&fake);
        let id = fake.talk().await.call(tool, call).await.id();
        at_turn(&fake, Rights::OFF);
        assert_eq!(fake.state.approvals.approve_shown(id, 1, now_ms()), Ok(()));
        let ended = fake.ended(id).await;
        assert_eq!(ended.status, Status::Refused, "{tool}: {ended:?}");
        assert!(fake.sent().is_empty(), "{tool}: {:?}", fake.sent());
    }
    let _ = std::fs::remove_dir_all(&dir);

    // Up again right after it went down: what was held back is still not called unknown.
    let dir = std::env::temp_dir().join(format!("ebmcp-turn-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    pay(&fake);
    let call =
        json!({"posten": [{"factuur": "F001", "relatie_id": 7}], "map": dir.to_str().unwrap()});
    let id = fake
        .talk()
        .await
        .call("betaalbestand_maken", call)
        .await
        .id();
    at_turn(&fake, Rights::OFF);
    let (state, account) = (Arc::downgrade(&fake.state), fake.account.id);
    *fake.state.after_turn.lock().unwrap() = Some(Box::new(move || {
        let state = state.upgrade().unwrap();
        state
            .accounts
            .set_rights(account, |_| Ok(Rights::ASK))
            .unwrap();
    }));
    assert_eq!(fake.state.approvals.approve_shown(id, 1, now_ms()), Ok(()));
    let ended = fake.ended(id).await;
    assert_eq!(ended.status, Status::Refused, "{ended:?}");
    assert!(fake.sent().is_empty());
    let _ = std::fs::remove_dir_all(&dir);

    // Without a yes, "vragen" is enough.
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    at_turn(&fake, Rights::ASK);
    let said = fake.talk().await.call("mutatie_toevoegen", booking()).await;
    assert!(
        said.error && said.text.contains("akkoord vraagt"),
        "{}",
        said.text
    );
    assert!(fake.sent().is_empty());
    let record = fake.state.approvals.history(None).remove(0);
    assert_eq!(record.status, Status::Failed);
}

/// The rights become these at the moment the turn of the next change has come.
fn at_turn(fake: &Fake, rights: Rights) {
    let (state, id) = (Arc::downgrade(&fake.state), fake.account.id);
    *fake.state.at_turn.lock().unwrap() = Some(Box::new(move || {
        if let Some(state) = state.upgrade() {
            state.accounts.set_rights(id, |_| Ok(rights)).unwrap();
        }
    }));
}

/// The template editor and the hub are ways of their own, and ask the same right before they send.
#[tokio::test]
async fn the_editor_and_the_hub_ask_as_well() {
    let fake = Fake::new(Rights::ASK).await;
    let no: crate::ebapi::Still = Arc::new(|| Err("niet meer".into()));
    let account = fake.account.id;
    let edited = crate::ebapi::leaving_if(
        no.clone(),
        fake.state.api_editor(
            account,
            "POST",
            "sjabloon/abc",
            Some(&Value::Null),
            None,
            "test",
        ),
    );
    let hub = crate::ebapi::leaving_if(
        no,
        fake.state
            .api_hub(account, "abonnement", "Maak", &Value::Null, None, "test"),
    );
    for call in [edited.await, hub.await] {
        assert_eq!(call.error.as_deref(), Some("niet meer"));
        assert!(!call.went);
    }
    assert!(fake.asked.lock().unwrap().is_empty());
}

/// e-Boekhouden makes an incassobestand on a GET. When it dropped the session on that very request, EB MCP signs in for the next read, and
/// does not ask for the file a second time.
#[tokio::test]
async fn a_change_that_goes_as_a_get_is_sent_once() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    for (key, value) in [
        (
            "GET administratie/incassoinfo",
            json!({"iban": "NL00 VOOR 0000 0000 01", "incassoContractId": "NL00ZZZ000000000000"}),
        ),
        (
            "GET factuur/incassoinfo",
            json!({"aantal": 1, "bedrag": 121.0}),
        ),
        (
            "GET factuur/machtiginggrid",
            grid(
                &["nummer", "bedrijf", "bedrag", "machtigingMessage"],
                json!([["F00012", "Houthandel De Eik", 121.0, ""]]),
            ),
        ),
        (
            "GET factuur/normaal/gridtable",
            grid(&["id", "nummer"], json!([[12, "F00012"]])),
        ),
        (
            "GET relatie/3",
            json!({"id": 3, "bedrijf": "Houthandel De Eik", "iban": "NL91ABNA0417164300"}),
        ),
        ("GET incassobestand/create", json!({"__status": 401})),
    ] {
        fake.answer(key, value);
    }
    let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (count, state) = (started.clone(), Arc::downgrade(&fake.state));
    fake.state.on_sign_in(move |id| {
        count.fetch_add(1, Ordering::SeqCst);
        let state = state.upgrade().unwrap();
        state.add_session(id, "Studio Noord", "sessie");
        tokio::spawn(async move {
            tokio::task::yield_now().await;
            state.signins.end_for_test(crate::signin::SigninEvent {
                account_id: id,
                step: crate::signin::Step::Done,
                message: None,
            });
        });
    });
    let dir = std::env::temp_dir().join(format!("ebmcp-incasso-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let call = json!({"map": dir.to_str().unwrap()});
    let id = fake
        .talk()
        .await
        .call("incassobestand_maken", call)
        .await
        .id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let ended = fake.ended(id).await;
    let asked = fake.asked.lock().unwrap().clone();
    let made = asked.iter().filter(|a| *a == "GET incassobestand/create");
    assert_eq!(made.count(), 1, "{ended:?}");
    assert_ne!(ended.status, Status::Done);
    std::fs::remove_dir_all(&dir).unwrap();
}
