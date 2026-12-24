//! A sign-in as it really goes (signin.rs), against a login page of the test. A few wrong passwords in a row close the account of the
//! owner at e-Boekhouden, so it is counted how often one is sent.

use std::sync::atomic::AtomicUsize;

use tokio::sync::Semaphore;

use super::*;
use crate::signin::{By, Step};
use crate::state::{NotStarted, SignedIn};

struct Login {
    state: Arc<AppState>,
    id: Uuid,
    /// How often a password was sent.
    sent: Arc<AtomicUsize>,
    /// How often the API was asked whether the session is good.
    checked: Arc<AtomicUsize>,
    /// The answer to a password, and to that check, waits for one of these.
    form: Arc<Semaphore>,
    check: Arc<Semaphore>,
    /// Whether the API takes the session.
    accepts: Arc<std::sync::atomic::AtomicBool>,
    dir: std::path::PathBuf,
}

impl Drop for Login {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Quiet;

impl crate::signin::SigninView for Quiet {
    fn step(&self, _: &crate::signin::SigninEvent) {}
}

/// Gives the same password for every account: only sign-ins of these tests read it.
struct Password;

impl crate::secrets::SecretStore for Password {
    fn get(&self, _: &str) -> Result<Option<String>, String> {
        Ok(Some("made up".into()))
    }

    fn set(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn delete(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

impl Login {
    /// `good`: whether the password is the right one.
    async fn new(good: bool) -> Self {
        use axum::routing::{get, post};
        crate::creds::use_server(crate::creds::ServerCredentials {
            environment: Default::default(),
            passwords: Box::new(Password),
        });
        let (sent, checked) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (form, check) = (Arc::new(Semaphore::new(0)), Arc::new(Semaphore::new(0)));
        const PAGE: &str = "<title>Inloggen</title><input name=\"txtFormCheck\" value=\"1\">";
        let submit = {
            let (sent, form) = (sent.clone(), form.clone());
            move || {
                let (sent, form) = (sent.clone(), form.clone());
                async move {
                    sent.fetch_add(1, Ordering::SeqCst);
                    form.acquire().await.unwrap().forget();
                    let cookie = if good {
                        "auth-token=jwt; path=/"
                    } else {
                        "X=; path=/"
                    };
                    let page = match good {
                        true => "<title>Inloggen</title>".to_owned(),
                        false => format!(
                            "{PAGE}<script>alert(\"Gebruikersnaam en/of wachtwoord is onjuist.\")</script>"
                        ),
                    };
                    (
                        [("content-type", "text/html"), ("set-cookie", cookie)],
                        page,
                    )
                }
            }
        };
        let accepts = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let auth = {
            let (checked, check, accepts) = (checked.clone(), check.clone(), accepts.clone());
            move || {
                let (checked, check, accepts) = (checked.clone(), check.clone(), accepts.clone());
                async move {
                    checked.fetch_add(1, Ordering::SeqCst);
                    check.acquire().await.unwrap().forget();
                    let valid = accepts.load(Ordering::SeqCst);
                    axum::Json(json!({"valid": valid, "administratieBedrijf": "Studio Noord B.V."}))
                }
            }
        };
        let page = || async { ([("content-type", "text/html")], PAGE) };
        let app = axum::Router::new()
            .route("/bh/inloggen.asp", get(page).post(submit))
            .route("/v1/api/auth", post(auth));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1/api/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let dir = std::env::temp_dir().join(format!("ebmcp-login-{}", Uuid::new_v4()));
        let accounts = crate::accounts::AccountStore::open(&dir).unwrap();
        let id = accounts.add(input(Rights::ASK)).unwrap().id;
        let state = Arc::new(AppState::new(
            accounts,
            crate::ebapi::EbClient::new(&base).unhurried(),
            Arc::<crate::state::testing::FakeJar>::default(),
        ));
        state.approvals.open_in(&dir).unwrap();
        let weak = Arc::downgrade(&state);
        state.on_sign_in(move |id| {
            let state = weak.upgrade().unwrap();
            let signins = state.signins.clone();
            tokio::spawn(crate::signin::sign_in(
                Arc::new(Quiet),
                state,
                signins,
                id,
                By::Itself,
            ));
        });
        Self {
            state,
            id,
            sent,
            checked,
            form,
            check,
            accepts,
            dir,
        }
    }

    async fn until(&self, what: impl Fn(&Self) -> bool) {
        for _ in 0..500 {
            if what(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("it did not happen: {:?}", self.state.signed_in(self.id));
    }

    fn sent(&self) -> usize {
        self.sent.load(Ordering::SeqCst)
    }

    async fn over(&self) {
        self.until(|s| s.state.signed_in(s.id) != SignedIn::Busy)
            .await;
    }

    /// One try of the owner, that has begun.
    async fn goes(&self) {
        let before = self.state.signins.traces().len();
        self.state.sign_in_for_owner(self.id).unwrap();
        self.until(|s| s.state.signins.traces().len() > before)
            .await;
    }
}

/// Signing out while the password is on its way does not hide that e-Boekhouden refused it: no second one goes within the minute.
#[tokio::test]
async fn stopping_a_try_does_not_make_room_for_the_next() {
    let login = Login::new(false).await;
    let (state, id) = (&login.state, login.id);
    for round in 0..5 {
        let began = state.sign_in_for_owner(id);
        if round > 0 {
            assert!(matches!(began, Err(NotStarted::TooSoon(_))), "{began:?}");
            continue;
        }
        login.until(|s| s.sent() == 1).await;
        state.sign_out_for_owner(id);
        login.form.add_permits(1);
        login.over().await;
        assert_eq!(
            state.signed_in(id),
            SignedIn::No,
            "that is what he asked for"
        );
    }
    assert_eq!(login.sent(), 1);
    // Nor by an agent, nor by EB MCP itself.
    assert!(matches!(
        state.start_sign_in(id),
        Err(NotStarted::TooSoon(_))
    ));
    state.signins.long_ago_for_test(id);
    state.sign_in_for_owner(id).unwrap();
    login.until(|s| s.sent() == 2).await;
}

/// He signs out while the last check runs. The session that comes of it is not taken in.
#[tokio::test]
async fn who_signs_out_stays_signed_out() {
    let login = Login::new(true).await;
    let (state, id) = (&login.state, login.id);
    login.form.add_permits(1);
    login.goes().await;
    login.until(|s| s.checked.load(Ordering::SeqCst) == 1).await;
    state.sign_out_for_owner(id);
    login.check.add_permits(1);
    login.over().await;
    assert_eq!(state.signed_in(id), SignedIn::No);
    assert!(state.sessions().is_empty());
    // It was no failure, so he can go on at once. Then it works, and the name of the administration is kept.
    login.form.add_permits(1);
    login.check.add_permits(1);
    login.goes().await;
    login.over().await;
    assert_eq!(state.signed_in(id), SignedIn::Yes);
    let kept = crate::accounts::AccountStore::open(&login.dir).unwrap();
    let name = kept.get(id).unwrap().administration;
    assert_eq!(name.as_deref(), Some("Studio Noord B.V."));
}

/// The same when that check goes wrong: he signed out, and nothing failed for him. When it may be tried again does count.
#[tokio::test]
async fn who_signs_out_is_not_told_of_a_failure() {
    let login = Login::new(true).await;
    let (state, id) = (&login.state, login.id);
    login.accepts.store(false, Ordering::SeqCst);
    login.form.add_permits(1);
    login.goes().await;
    login.until(|s| s.checked.load(Ordering::SeqCst) == 1).await;
    state.sign_out_for_owner(id);
    login.check.add_permits(1);
    login.over().await;
    assert_eq!(state.signed_in(id), SignedIn::No);
    assert!(matches!(
        state.sign_in_for_owner(id),
        Err(NotStarted::TooSoon(_))
    ));
}

/// One try failed after another caller had looked whether one may go. That one hears how it ended, and sends nothing.
#[tokio::test]
async fn one_that_looked_too_early_does_not_go_either() {
    let login = Login::new(false).await;
    let (state, id) = (&login.state, login.id);
    login.form.add_permits(9);
    login.goes().await;
    login.over().await;
    let go = |by| {
        let signins = state.signins.clone();
        crate::signin::sign_in(Arc::new(Quiet), state.clone(), signins, id, by)
    };
    let hears = state.signins.end_of(id, Duration::from_secs(5));
    go(By::Itself).await;
    assert_eq!(login.sent(), 1);
    let heard = hears.await.unwrap().step;
    assert!(matches!(heard, Step::Failed | Step::Unknown), "{heard:?}");
    // The user himself, in a window, sees how it stands and may.
    go(By::Window).await;
    assert_eq!(login.sent(), 2);
}

/// The session was over, and signing in again failed: that is what there is to say, and not only that it is over.
#[tokio::test]
async fn a_failure_after_an_expired_session_is_told() {
    let login = Login::new(false).await;
    let (state, id) = (&login.state, login.id);
    state.jar_put("oud", vec![("auth-token".into(), "oud".into())]);
    state.add_session(id, "Studio Noord", "oud");
    state.expire_for_test(id);
    assert_eq!(state.signed_in(id), SignedIn::Expired);
    login.form.add_permits(1);
    login.goes().await;
    login.over().await;
    let SignedIn::Failed(said) = state.signed_in(id) else {
        panic!("{:?}", state.signed_in(id));
    };
    assert!(said.contains("e-Boekhouden"), "{said}");
    state.sign_out_for_owner(id);
    assert_eq!(state.signed_in(id), SignedIn::No);
    assert!(matches!(
        state.sign_in_for_owner(id),
        Err(NotStarted::TooSoon(_))
    ));
    // Other sign-in details are another matter.
    state.signins.forget_failed(id);
    state.sign_in_for_owner(id).unwrap();
}

/// An agent hears that it has to wait, and sends no password meanwhile.
#[tokio::test]
async fn an_agent_waits_as_well() {
    let login = Login::new(false).await;
    let mut fake = Fake::new(Rights::ASK).await;
    fake.state = login.state.clone();
    let fake = fake.serve(false).await;
    let talk = fake.talk().await;
    login.form.add_permits(9);
    let first = talk.call("inloggen", json!({})).await;
    assert!(
        first.error && first.text.contains("is mislukt"),
        "{}",
        first.text
    );
    for _ in 0..3 {
        let again = talk.call("inloggen", json!({})).await;
        assert!(
            again.error && again.text.contains("net mislukt"),
            "{}",
            again.text
        );
    }
    assert_eq!(login.sent(), 1);
}
