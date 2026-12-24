//! The two programs as they really start: `eb-mcp-server` (`server::run`) and the app (`Service::start`), each in a process of its
//! own, since what they set holds for a whole process. The process is this test program once more, asked for one
//! of the two tests below that serve and never end.

use super::disk::{copied, rewritten};
use super::*;
use crate::proposals::Folder;

const DATA: &str = "EB_MCP_DATA";
const LISTEN: &str = "EB_MCP_LISTEN";

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Runtime::new().unwrap()
}

#[test]
#[ignore = "serves for both_programs_take_up_what_was_kept"]
fn serves_as_the_server() {
    let (config, accounts) = crate::server::Config::from_env().unwrap();
    runtime()
        .block_on(crate::server::run(config, accounts))
        .unwrap();
}

#[test]
#[ignore = "serves for both_programs_take_up_what_was_kept"]
fn serves_as_the_app() {
    struct NoWindow;
    impl crate::signin::SigninView for NoWindow {
        fn step(&self, _: &crate::signin::SigninEvent) {}
    }
    impl crate::service::Shell for NoWindow {
        fn approvals_arrived(&self, _: &[crate::approvals::Proposal]) {}
    }
    let listen: std::net::SocketAddr = std::env::var(LISTEN).unwrap().parse().unwrap();
    let config = crate::service::Config {
        dir: std::env::var(DATA).unwrap().into(),
        downloads: None,
        port: listen.port(),
    };
    let runtime = runtime();
    let _service =
        crate::service::Service::start(config, Arc::new(NoWindow), runtime.handle().clone())
            .unwrap();
    runtime.block_on(std::future::pending::<()>());
}

/// The process goes when the test does, also when that fails.
struct Program(std::process::Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Each of the programs takes up what waits in its folder, says until when, ends it when that moment comes while it runs, and
/// cleans up as long as it runs. A second one does not get the folder.
#[tokio::test]
async fn both_programs_take_up_what_was_kept() {
    const DAY: u64 = 24 * 60 * 60 * 1000;
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let waits = talk.call("mutatie_toevoegen", booking()).await.id();
    let mut other = booking();
    other["omschrijving"] = json!("Tol");
    let ends = talk.call("mutatie_toevoegen", other).await.id();
    // Decided long ago, on both sides of the days that are chosen below.
    let mut long_ago = Vec::new();
    for days in [200, 150] {
        let mut one = booking();
        one["omschrijving"] = json!(format!("Veer {days}"));
        let id = talk.call("mutatie_toevoegen", one).await.id();
        assert!(
            fake.state
                .approvals
                .decide(id, false, now_ms() - days * DAY)
        );
        long_ago.push(id);
    }
    fake.state.approvals.save().unwrap();
    for program in ["serves_as_the_server", "serves_as_the_app"] {
        let dir = copied(&fake.dir);
        rewritten(&dir, ends, 1, |saved| {
            saved["detail"]["expiresAt"] = json!(now_ms() + 5_000);
        });
        rewritten(&dir, waits, 1, |saved| {
            saved["detail"]["account"] = json!("Andere BV");
        });
        // The clock has proved itself before; the app reads the days in its settings, the server in its environment.
        let clock = json!({"format": 1, "believed": now_ms(), "last": null, "proved": 0});
        std::fs::write(crate::clock::file(&dir), clock.to_string()).unwrap();
        std::fs::write(
            dir.join("settings.json"),
            r#"{"historyDays": 180, "requestDays": 5}"#,
        )
        .unwrap();
        let token =
            crate::secrets::load_or_create_token(crate::secrets::token_store(&dir).as_ref())
                .unwrap();
        let address = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap()
        };
        let start = || {
            std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    &format!("again::tests::starts::{program}"),
                    "--exact",
                    "--ignored",
                ])
                .env(DATA, &dir)
                .env(LISTEN, address.to_string())
                .env("EB_MCP_TOKEN", &token)
                .env("EB_MCP_HISTORY_DAYS", "180")
                .env("EB_MCP_CLIENT_APPROVAL", "alles")
                .env("EB_MCP_CHAT_APPROVAL", "ja")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        // The owner turned the socket on. The server opens it, and the app has windows.
        #[cfg(unix)]
        let (at, door) = crate::owner::door::tests::a_door();
        #[cfg(unix)]
        crate::owner::door::on(&dir, &door).unwrap();
        let running = Program(start());
        let url = format!("http://{address}{}", crate::mcp::PATH);
        let post = |session: Option<String>, body: Value| {
            let mut request = fake
                .http
                .post(&url)
                .bearer_auth(&token)
                .header("accept", "application/json, text/event-stream")
                .header("mcp-protocol-version", "2025-06-18")
                .json(&body);
            if let Some(session) = session {
                request = request.header("mcp-session-id", session);
            }
            request.send()
        };
        let until = tokio::time::Instant::now() + Duration::from_secs(30);
        let session = loop {
            let init = post(None, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}})).await;
            if let Ok(init) = init {
                break init.headers()["mcp-session-id"]
                    .to_str()
                    .unwrap()
                    .to_owned();
            }
            assert!(
                tokio::time::Instant::now() < until,
                "{program} does not answer"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let _ = post(
            Some(session.clone()),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        )
        .await;
        let call = async |tool: &str, arguments: Value| -> String {
            let answer = post(Some(session.clone()), json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}))
                .await
                .unwrap()
                .text()
                .await
                .unwrap();
            let said = messages(&answer)
                .into_iter()
                .find(|m| m["id"] == 2)
                .unwrap();
            said["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let status = async |id: u64| -> Value {
            let said = call("akkoord_status", json!({"voorstel_id": id})).await;
            serde_json::from_str(&said).unwrap()
        };
        let first = status(waits).await;
        assert_eq!(
            (&first["status"], &first["account"]),
            (&json!("wacht"), &json!("Studio Noord")),
            "{program}: {first}"
        );
        assert!(first["wacht_tot"].is_string());
        #[cfg(unix)]
        {
            let server = program == "serves_as_the_server";
            for _ in 0..100 {
                if door.listens().await == server {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert_eq!(door.is_open().await.is_ok(), server, "{program}");
            std::fs::remove_dir_all(&at).unwrap();
        }
        if program == "serves_as_the_server" {
            // The settings of the server count for what it took up: here the user is asked himself.
            let yes = json!({"voorstel_id": waits, "antwoord_van_de_gebruiker": "ja"});
            let said = call("akkoord_geven", yes).await;
            assert!(said.contains("alleen zijn antwoord daarop telt"), "{said}");
        }
        // Put there while it runs, so it is not the start that removes it.
        let old = Folder::path(&dir).join("proposal-900.json.damaged");
        std::fs::write(&old, b"x").unwrap();
        std::fs::File::options()
            .append(true)
            .open(&old)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_millis(8 * DAY))
            .unwrap();
        loop {
            let ended = status(ends).await;
            if ended["status"] == "vervallen" && !old.exists() {
                assert!(
                    ended["fout"].as_str().unwrap().contains("een week"),
                    "{ended}"
                );
                break;
            }
            assert!(tokio::time::Instant::now() < until, "{program}: {ended}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        loop {
            let [old, younger] = [status(long_ago[0]).await, status(long_ago[1]).await];
            assert!(
                younger["regels"].to_string().contains("Veer 150"),
                "{program}: {younger}"
            );
            if old["let_op"]
                .as_str()
                .is_some_and(|said| said.contains("is verwijderd"))
            {
                assert!(!old.to_string().contains("Veer"), "{program}: {old}");
                break;
            }
            assert!(tokio::time::Instant::now() < until, "{program}: {old}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // The app could not read one of the two, keeps that as long as it can, and says so.
        let said: Value = serde_json::from_str(&call("status", json!({})).await).unwrap();
        let kept = &said["bewaartijd"];
        let is_app = program == "serves_as_the_app";
        assert_eq!(kept["geschiedenis_dagen"], 180, "{kept}");
        assert_eq!(
            kept["verzoeken_dagen"],
            if is_app { 90 } else { 14 },
            "{kept}"
        );
        assert_eq!(kept["let_op"].is_string(), is_app, "{kept}");
        // A second one waits for the first to stop, and then does not start.
        let mut second = Program(start());
        let ended = loop {
            if let Some(ended) = second.0.try_wait().unwrap() {
                break ended;
            }
            assert!(
                tokio::time::Instant::now() < until,
                "a second {program} runs"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        assert!(!ended.success(), "{program}");
        assert_eq!(status(waits).await["status"], "wacht");
        drop(running);
        let state = started(&dir, &fake.base);
        assert_eq!(state.approvals.list().len(), 1, "{program}: it waits on");
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
