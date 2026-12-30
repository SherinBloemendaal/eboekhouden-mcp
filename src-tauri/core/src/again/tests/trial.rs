//! A server to try Gideon and the phone against, by hand (docs/OWNER.md, "To try it"). It is the real one, with its socket, its yes and its stop, and a stand-in
//! in the place of e-Boekhouden: nothing leaves this computer, and it is in no release.

use super::beside::with_checker;
use super::socket::Open;
use super::yes::{NO, checker};
use super::*;
use crate::owner::switch::BOOKINGS;
use crate::yes::Checker;

/// Makes what is not there again, so that something always waits.
async fn something_waits(open: &Open) {
    let waits = |tool: &str| {
        let all = open.fake.state.approvals.list();
        all.iter().any(|one| one.tool == tool)
    };
    let talk = open.fake.talk().await;
    for (tool, call) in [("mutatie_toevoegen", booking()), ("factuur_mailen", mail())] {
        if !waits(tool) {
            talk.call(tool, call).await;
        }
    }
}

/// One word in the folder `do`, and what comes of it.
async fn does(open: &Open, word: &str) -> Result<&'static str, String> {
    let dir = &open.fake.dir;
    let lock = dir.join("stopped.lock");
    let failed = |why: std::io::Error| why.to_string();
    Ok(match word {
        "on" => {
            BOOKINGS.on_for_test(dir);
            "a yes to a booking is taken"
        }
        "off" => {
            BOOKINGS.off(dir)?;
            "a yes to a booking is not taken"
        }
        "cannot-write" => {
            let _ = std::fs::remove_file(&lock);
            std::fs::create_dir(&lock).map_err(failed)?;
            "a stop cannot be written down from here on: `kept` is false after one"
        }
        "can-write" => {
            std::fs::remove_dir(&lock).map_err(failed)?;
            "a stop can be written down again, and one that stands is within some seconds"
        }
        "damage" => {
            std::fs::write(dir.join("stopped.json"), "{").map_err(failed)?;
            "the stop is damaged: only the server ends it"
        }
        "go-on" => {
            crate::admin::resume(dir)?;
            "the stop is over, as with eb-mcp-server resume"
        }
        "more" => {
            something_waits(open).await;
            "something waits"
        }
        other => return Err(format!("{other:?} is no word it knows")),
    })
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "by hand: it runs until a file `end` stands in its folder `do`"]
async fn a_server_to_try_it_with() {
    let mut fake = Fake::new(Rights::ASK).await;
    // It runs for hours, and the token of the tests can be read by everybody. It reads no file of who runs it either.
    fake.token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let files = fake.dir.join("files");
    std::fs::create_dir(&files).unwrap();
    crate::tools::limit_files_to(Some(files));
    let fake = fake.serve(false).await;
    // The real gideon-yes, or one of the trial, when its path is given. Else each yes is good that has "good" for its signature.
    let program = std::env::var_os("EB_MCP_TRIAL_CHECKER").map(std::path::PathBuf::from);
    let checker = match program {
        Some(program) => Checker {
            program,
            wait: Duration::from_secs(5),
        },
        None => checker(&fake, NO),
    };
    let open = with_checker(fake, true, &checker).await;
    something_waits(&open).await;
    let words = open.fake.dir.join("do");
    std::fs::create_dir(&words).unwrap();
    println!("socket: {}", open.socket().display());
    println!("the file with its secret: {}", open.secret_file().display());
    println!("the folder for a word: {}", words.display());
    println!("words: on, off, cannot-write, can-write, damage, go-on, more, end");
    let mut round = 0u32;
    loop {
        for one in std::fs::read_dir(&words).unwrap().flatten() {
            let word = one.file_name().to_string_lossy().into_owned();
            let _ = std::fs::remove_file(one.path());
            if word == "end" {
                return;
            }
            match does(&open, &word).await {
                Ok(done) => println!("{word}: {done}"),
                Err(why) => println!("{word}: not done, {why}"),
            }
        }
        // What the server does each minute, a little sooner here.
        if round.is_multiple_of(10) {
            open.fake.state.every_minute();
        }
        round += 1;
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// So that whoever tries it with this finds what it says.
#[tokio::test]
async fn each_word_of_the_trial_does_what_it_says() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let checker = checker(&fake, NO);
    let open = with_checker(fake, false, &checker).await;
    let yes = async || {
        open.fake.state.every_minute();
        open.get("/status").await["yes"].clone()
    };
    for (word, field, is) in [
        ("on", "on", json!(true)),
        ("off", "on", json!(false)),
        ("cannot-write", "stopped", json!(false)),
    ] {
        does(&open, word).await.unwrap();
        assert_eq!(yes().await[field], is, "{word}");
    }
    assert_eq!(open.call("POST", "/stop").await.status, 500);
    assert_eq!(yes().await["kept"], false);
    does(&open, "can-write").await.unwrap();
    assert_eq!(yes().await["kept"], true);
    does(&open, "damage").await.unwrap();
    assert_eq!(yes().await["resumes"], "server");
    does(&open, "go-on").await.unwrap();
    assert_eq!(yes().await["stopped"], false);
    for _ in 0..2 {
        does(&open, "more").await.unwrap();
        assert_eq!(open.fake.state.approvals.count(), 2);
    }
    assert!(does(&open, "iets").await.is_err());
    assert!(open.fake.sent().is_empty());
}
