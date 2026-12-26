//! The scenes of the demo: the same invented data in another state, so every screen of the app can be looked at as it
//! is with nothing in it, with everything wrong, with far too much, and with files. `docs/DESIGN.md` says which scene
//! shows which state. A scene is chosen when the demo starts (`EbMcp::demo_scene`); without one the demo is as it was.
//!
//! In a scene the demo also answers what it otherwise refuses (the 1Password list, the token, what Koppelen would
//! write, a file), with invented answers, or in `trouble` with the words the app shows when it goes wrong. Still
//! nothing is read, stored or sent. No name, address or number here is of a real company.

use crate::demo::Demo;
use crate::types::*;

const MINUTE: u64 = 60_000;

/// Which state of things the demo shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DemoScene {
    /// EB MCP was just installed: no account, no change, no request, no client.
    Empty,
    /// Every account is signed in and nothing waits.
    Quiet,
    /// What can go wrong, goes wrong: the server, the sessions, the sign-ins, the clients, every button.
    Trouble,
    /// Very long names and very many of everything.
    Long,
    /// Changes that send a file along: a PDF, an image, one without a preview, one that changed, one that is gone.
    Files,
}

/// An invented bill, as small as a PDF can be: one page with four lines.
const PDF: &str = "%PDF-1.4
1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj
2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj
3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 420]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj
4 0 obj<</Length 262>>stream
BT /F1 22 Tf 48 350 Td (Verpakkingen Noord) Tj /F1 12 Tf 0 -34 Td (Factuur VN-2026-0457, 11 november 2026) Tj 0 -40 Td (Dozen en zakken          258,36) Tj 0 -20 Td (BTW 21%                   54,26) Tj 0 -26 Td (Totaal                   312,62) Tj 0 -60 Td (Voorbeeld, geen echte factuur) Tj ET
endstream endobj
5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj
trailer<</Root 1 0 R>>
%%EOF";
const RECEIPT: &[u8] = include_bytes!("../data/demo-bon.png");

fn failed<T>(message: &str) -> Result<T, crate::EbError> {
    Err(crate::EbError::Failed {
        message: message.into(),
    })
}

/// What a button gives in `trouble`.
const NO_ANSWER: &str = "e-Boekhouden gaf geen antwoord. Er is niets gewijzigd. Probeer het over een paar minuten opnieuw.";

impl DemoScene {
    /// Changes the demo into this scene. `now` is the clock it counts back from.
    pub(crate) fn set(self, demo: &mut Demo, now: u64) {
        match self {
            Self::Empty => empty(demo),
            Self::Quiet => quiet(demo, now),
            Self::Trouble => trouble(demo, now),
            Self::Long => long(demo, now),
            Self::Files => files(demo),
        }
    }

    pub(crate) fn startup_notice(self) -> Option<String> {
        (self == Self::Trouble).then(|| {
            "Je lijst met accounts (accounts.json) was beschadigd. EB MCP heeft hem bewaard als accounts.broken-1798290000000.json in ~/Library/Application Support/dev.sherin.ebmcp en begint met een lege lijst. Voeg je accounts opnieuw toe.".into()
        })
    }

    /// Whether a change works in this scene.
    pub(crate) fn change(self) -> Result<(), crate::EbError> {
        if self == Self::Trouble {
            return failed(NO_ANSWER);
        }
        Ok(())
    }

    /// Whether what is saved on this computer works.
    pub(crate) fn save(self, what: &str) -> Result<(), crate::EbError> {
        if self == Self::Trouble {
            return failed(&format!(
                "{what} lukte niet: er is geen ruimte meer op de schijf. Er is niets veranderd."
            ));
        }
        Ok(())
    }

    /// Emptying Verzoeken where nothing can be saved: gone here and still in the file, in the words of `Service::log_clear`.
    pub(crate) fn log_clear(self, demo: &Demo) -> Result<(), crate::EbError> {
        if self == Self::Trouble {
            demo.log_cleared
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return failed(
                "De verzoeken zijn hier weg, maar staan nog op deze computer: er is geen ruimte meer op de schijf. EB MCP probeert het vanzelf opnieuw. Zie je ze na een herstart weer, maak ze dan nog eens leeg.",
            );
        }
        Ok(())
    }

    pub(crate) fn op_items(self) -> Result<Vec<OpItem>, OpListError> {
        if self == Self::Trouble {
            return Err(OpListError::Missing);
        }
        if self == Self::Quiet {
            return Err(OpListError::Locked);
        }
        let item = |title: &str, vault: &str, username: &str, suggested: bool| OpItem {
            reference: format!("op://demo/{}", title.to_lowercase().replace(' ', "-")),
            title: title.into(),
            vault: vault.into(),
            username: username.into(),
            suggested,
        };
        let mut items = vec![
            item(
                "e-Boekhouden Korenbloem",
                "Administratie",
                "korenbloem",
                true,
            ),
            item("e-Boekhouden Van Dijk", "Klanten", "vandijk.fietsen", true),
            item("e-Boekhouden Atelier Zuid", "Klanten", "", true),
            item(
                "Drukkerij Papierwerk",
                "Klanten",
                "inkoop@example.nl",
                false,
            ),
            item("Kassa", "Winkel", "beheer", false),
            item("Webwinkel", "Winkel", "bestellingen@example.nl", false),
        ];
        if self == Self::Long {
            items.push(item(
                "e-Boekhouden van de Stichting Samenwerkende Muziekverenigingen Noordoost-Nergenshuizen en Omstreken",
                "Gedeelde kluis van het bestuur en de penningmeester",
                "penningmeester.samenwerkende.muziekverenigingen@voorbeeldadres-met-een-lange-naam.example",
                true,
            ));
            items.extend((1..=60).map(|n| {
                item(
                    &format!("Voorbeeldlogin {n}"),
                    "Klanten",
                    "naam@example.nl",
                    false,
                )
            }));
        }
        Ok(items)
    }

    /// An invented token that ends as the demo's server says it does.
    pub(crate) fn token(self) -> Result<String, crate::EbError> {
        self.save("Het token lezen")?;
        Ok("demo-geen-echt-token-0000000000000000000000d3m0".into())
    }

    pub(crate) fn preview(self, client: McpClient) -> Result<ConnectPreview, crate::EbError> {
        if self == Self::Trouble {
            return failed(
                "claude_desktop_config.json is geen geldige JSON (regel 14, teken 3): er ontbreekt een komma",
            );
        }
        let bridge = "/Applications/EB MCP.app/Contents/MacOS/eb-mcp-bridge";
        let url = "http://127.0.0.1:47821/mcp";
        let (path, entry_json, toml) = match client {
            McpClient::Claude => (
                "~/Library/Application Support/Claude/claude_desktop_config.json",
                format!("{{\"command\":\"{bridge}\",\"args\":[\"--url\",\"{url}\"]}}"),
                None,
            ),
            McpClient::ClaudeCode => (
                "~/.claude.json",
                format!(
                    "{{\"type\":\"http\",\"url\":\"{url}\",\"headers\":{{\"Authorization\":\"Bearer ••••••••••••d3m0\"}}}}"
                ),
                None,
            ),
            McpClient::Cursor => (
                "~/.cursor/mcp.json",
                format!(
                    "{{\"url\":\"{url}\",\"headers\":{{\"Authorization\":\"Bearer ••••••••••••d3m0\"}}}}"
                ),
                None,
            ),
            McpClient::Codex => (
                "~/.codex/config.toml",
                format!("{{\"command\":\"{bridge}\",\"args\":[\"--url\",\"{url}\"]}}"),
                Some(format!(
                    "[mcp_servers.e-boekhouden]\ncommand = \"{bridge}\"\nargs = [\"--url\", \"{url}\"]"
                )),
            ),
        };
        let empty = self == Self::Empty;
        let file = path.rsplit('/').next().unwrap_or(path);
        Ok(ConnectPreview {
            client,
            path: path.into(),
            exists: !empty,
            other_servers: if empty {
                Vec::new()
            } else {
                vec!["filesystem".into(), "agenda".into()]
            },
            replaces: client == McpClient::Claude && !empty,
            legacy: false,
            entry_json,
            toml,
            backup: format!("{file}.eb-mcp-backup"),
        })
    }

    pub(crate) fn file(self, demo: &Demo, id: u64) -> Result<FilePreview, crate::EbError> {
        let file = demo
            .queue
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.file.clone());
        let Some(file) = file else {
            return failed("Dit voorstel wacht niet meer of heeft geen bestand.");
        };
        let data = match file.kind.as_deref() {
            Some("application/pdf") => PDF.as_bytes().to_vec(),
            Some(_) => RECEIPT.to_vec(),
            None => Vec::new(),
        };
        Ok(FilePreview {
            changed: file.name.starts_with("gewijzigd") || file.name.starts_with("weg"),
            name: file.name,
            kind: file.kind,
            size: file.size,
            data,
        })
    }

    /// Opening the file, in the words of `Service::approval_file_path`: the one that is gone says so, the others are not
    /// really there.
    pub(crate) fn file_path(self, demo: &Demo, id: u64) -> Result<String, crate::EbError> {
        self.file(demo, id)?;
        let file = demo
            .queue
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.file.as_ref());
        match file {
            Some(file) if file.name.starts_with("weg") => {
                failed(&format!("{} staat niet meer op {}.", file.name, file.path))
            }
            _ => Err(crate::EbError::NotInDemo),
        }
    }
}

fn empty(demo: &mut Demo) {
    *demo.accounts_mut() = Vec::new();
    demo.log.clear();
    demo.records.clear();
    demo.queue.clear();
    for client in &mut demo.clients {
        client.state = LinkState::NotLinked;
    }
    demo.stats = Stats {
        mcp: 0,
        eb: 0,
        errors: 0,
        bytes_in: 0,
        bytes_out: 0,
        avg_ms: 0,
        p95_ms: 0,
        hours: Vec::new(),
        endpoints: Vec::new(),
        tools: Vec::new(),
        clients: Vec::new(),
        accounts: Vec::new(),
        statuses: Vec::new(),
        ..demo.stats.clone()
    };
}

fn quiet(demo: &mut Demo, now: u64) {
    demo.settings.keep_signed_in = true;
    demo.settings.wait_for_approval = true;
    for view in demo.accounts_mut() {
        view.session.get_or_insert_with(|| SessionView {
            account_id: view.account.id.clone(),
            label: view.account.label.clone(),
            administration: view.account.administration.clone(),
            started_at: now - 9 * MINUTE,
            last_used_at: now - 9 * MINUTE,
            expired: false,
        });
    }
    demo.queue.clear();
    demo.records
        .retain(|detail| detail.record.status != ApprovalStatus::Waiting);
    // Nor in Verzoeken: a call that waits goes, with the calls it made.
    let waiting: Vec<u64> = demo
        .log
        .iter()
        .filter_map(|entry| match entry {
            LogEntry::Mcp { call } if call.outcome == Outcome::Waiting => Some(call.id),
            _ => None,
        })
        .collect();
    demo.log.retain(|entry| match entry {
        LogEntry::Mcp { call } => !waiting.contains(&call.id),
        LogEntry::Eb { call } => !call.parent.is_some_and(|parent| waiting.contains(&parent)),
    });
    demo.recount(now);
    // An hour of work, minute by minute, and a week of it.
    let minute = now / MINUTE;
    demo.stats.minutes = (0..60)
        .filter(|n| n % 7 != 3)
        .map(|n| StatsBucket {
            at: minute - 59 + n,
            eb: ((n * 13) % 23) as u32,
            mcp: ((n * 5) % 7) as u32,
            errors: u32::from(n % 19 == 4),
        })
        .collect();
    let hour = now / (60 * MINUTE);
    demo.stats.hours = (0..24 * 7)
        .filter(|n| (hour - n) % 24 > 6 && (hour - n) % 24 < 18)
        .map(|n| StatsBucket {
            at: hour - n,
            eb: ((n * 37) % 90) as u32 + 8,
            mcp: ((n * 11) % 30) as u32 + 2,
            errors: u32::from(n % 9 == 0) * 2,
        })
        .collect();
    demo.stats.hours.reverse();
    demo.stats.hours_from = Some(hour - 24 * 7);
}

fn trouble(demo: &mut Demo, now: u64) {
    demo.server_info.running = false;
    demo.server_info.error =
        Some("Poort 47821 is niet vrij: een ander programma gebruikt hem al".into());
    let event = |view: &AccountView, step, message: Option<&str>| SigninEvent {
        account_id: view.account.id.clone(),
        step,
        message: message.map(Into::into),
    };
    let accounts = demo.accounts_mut();
    // One of each: a session that ran out, a sign-in that failed, one that runs, one that waits for its turn and one
    // that ended nobody knows how.
    if let Some(session) = accounts[0].session.as_mut() {
        session.expired = true;
    }
    accounts[1].session = None;
    accounts[1].signin = Some(event(
        &accounts[1],
        SigninStep::Failed,
        Some("Gebruikersnaam en/of wachtwoord is onjuist."),
    ));
    accounts[2].session = None;
    accounts[2].signing_in = true;
    accounts[2].signin = Some(event(&accounts[2], SigninStep::Submit, None));
    accounts[3].signing_in = true;
    accounts[3].signin = Some(event(&accounts[3], SigninStep::Queued, None));
    let mut other = accounts[3].clone();
    other.account.id = "demo-atelier-zuid".into();
    other.account.label = "Atelier Zuid".into();
    other.account.username = "atelier.zuid".into();
    other.account.administration = None;
    other.account.rights = Rights {
        change: Level::Auto,
        delete: Level::Auto,
        send: Level::Ask,
        heavy: Level::Off,
    };
    other.signing_in = false;
    other.signin = Some(event(
        &other,
        SigninStep::Unknown,
        Some(
            "e-Boekhouden gaf na het inloggen geen token (status 200, pagina: Nieuwe voorwaarden)",
        ),
    ));
    accounts.push(other);
    let trace = |id: &str, label: &str, ago: u64, outcome: Option<&str>, lines: &[(u64, &str)]| {
        SigninTrace {
            account_id: id.into(),
            label: label.into(),
            started_at: now - ago * MINUTE,
            outcome: outcome.map(Into::into),
            lines: lines
                .iter()
                .map(|(ms, text)| TraceLine {
                    ms: *ms,
                    text: (*text).into(),
                })
                .collect(),
        }
    };
    *demo.traces_mut() = vec![
        trace(
            "demo-van-dijk",
            "Fietsenmaker Van Dijk",
            0,
            None,
            &[
                (0, "Inloggegevens gelezen uit 1Password"),
                (412, "Inlogpagina van e-Boekhouden geladen"),
            ],
        ),
        trace(
            "demo-noordlicht",
            "Studio Noordlicht",
            4,
            Some("Failed: Gebruikersnaam en/of wachtwoord is onjuist."),
            &[
                (0, "Inloggegevens gelezen uit de sleutelhanger"),
                (398, "Inlogpagina van e-Boekhouden geladen"),
                (941, "Gebruikersnaam en wachtwoord verstuurd"),
                (
                    1_260,
                    "Uitkomst: geweigerd: Gebruikersnaam en/of wachtwoord is onjuist.",
                ),
            ],
        ),
        trace(
            "demo-atelier-zuid",
            "Atelier Zuid",
            7,
            Some("Unknown: onbekende pagina"),
            &[
                (0, "Inloggegevens gelezen uit de sleutelhanger"),
                (377, "Inlogpagina van e-Boekhouden geladen"),
                (1_904, "Uitkomst: fout: onbekende pagina"),
            ],
        ),
        trace(
            "demo-korenbloem",
            "De Korenbloem",
            62,
            Some("Done"),
            &[
                (0, "Inloggegevens gelezen uit 1Password"),
                (3_020, "Administratie gekozen; ingelogd"),
            ],
        ),
        trace(
            "demo-groenrijk",
            "Groenrijk",
            80,
            Some("Cancelled"),
            &[(2_000, "Geannuleerd")],
        ),
    ];
    demo.clients[1].state = LinkState::Stale;
    demo.clients[2].state = LinkState::Broken;
    demo.clients[2].error =
        Some("mcp.json is geen geldige JSON (regel 14, teken 3): er ontbreekt een komma".into());
    let stats = &mut demo.stats;
    if let Some(endpoint) = stats.endpoints.first_mut() {
        endpoint.errors = endpoint.count;
        stats.errors += endpoint.count;
    }
    stats.statuses = vec![
        ("200", 14),
        ("404", 2),
        ("429", 3),
        ("500", 6),
        ("Geen antwoord", 1),
        ("Geweigerd", 2),
    ]
    .into_iter()
    .map(|(name, count)| NamedCount {
        name: name.into(),
        count,
        eb: count,
    })
    .collect();
    let minute = now / MINUTE;
    stats.minutes = (0..10)
        .map(|n| StatsBucket {
            at: minute - 9 + n,
            eb: 2,
            mcp: 1,
            // The five errors of the day, one a minute.
            errors: u32::from(n >= 5),
        })
        .collect();
    stats.started_at = now - 9 * 24 * 60 * MINUTE;
    // Every outcome a change can have that the plain demo leaves out.
    let mut more = Vec::new();
    for (id, status, decision, note, error) in [
        (
            26,
            ApprovalStatus::Running,
            Some(Decision::Approved),
            None,
            None,
        ),
        (
            27,
            ApprovalStatus::Done,
            Some(Decision::Approved),
            Some(
                "De mutatie is geboekt, maar de bijlage niet: e-Boekhouden weigerde het bestand. Voeg de bijlage zelf toe.",
            ),
            None,
        ),
        (
            28,
            ApprovalStatus::Lapsed,
            Some(Decision::Lapsed),
            None,
            None,
        ),
        (
            29,
            ApprovalStatus::Lapsed,
            Some(Decision::Approved),
            None,
            None,
        ),
        (
            30,
            ApprovalStatus::Withdrawn,
            Some(Decision::Withdrawn),
            None,
            Some(
                "Ingetrokken door Claude: de factuur was dubbel. Er is niets gewijzigd in e-Boekhouden.",
            ),
        ),
        (
            31,
            ApprovalStatus::Unknown,
            Some(Decision::Approved),
            None,
            None,
        ),
    ] {
        let Some(mut detail) = demo
            .records
            .iter()
            .find(|d| d.record.proposal.id == 34)
            .cloned()
        else {
            continue;
        };
        detail.record.proposal.id = id;
        detail.record.proposal.asked_at -= (40 - id) * 60 * MINUTE;
        detail.record.status = status;
        detail.record.decision = decision;
        detail.record.decided_at = Some(detail.record.proposal.asked_at + MINUTE);
        detail.record.note = note.map(Into::into);
        detail.record.error = error.map(Into::into);
        if status == ApprovalStatus::Unknown {
            detail.record.settled_at = Some(detail.record.proposal.asked_at + 90 * MINUTE);
        }
        more.push(detail);
    }
    more.append(&mut demo.records);
    more.sort_by_key(|detail| detail.record.proposal.id);
    demo.records = more;
}

const LONG_NAME: &str = "Stichting Samenwerkende Muziekverenigingen Nergenshuizen e.o.";
const LONG_ADMINISTRATION: &str =
    "Stichting Samenwerkende Muziekverenigingen Noordoost-Nergenshuizen en Omstreken in liquidatie";
const LONG_MAIL: &str =
    "penningmeester.samenwerkende.muziekverenigingen@voorbeeldadres-met-een-lange-naam.example";

fn long(demo: &mut Demo, now: u64) {
    let accounts = demo.accounts_mut();
    accounts[0].account.label = LONG_NAME.into();
    accounts[0].account.username = LONG_MAIL.into();
    accounts[0].account.administration = Some(LONG_ADMINISTRATION.into());
    if let Some(session) = accounts[0].session.as_mut() {
        session.label = LONG_NAME.into();
        session.administration = Some(LONG_ADMINISTRATION.into());
        session.started_at = now - (31 * 60 + 47) * MINUTE;
    }
    accounts[1].account.label = "Ö".into();
    accounts[1].account.administration = Some("張記茶行".into());
    let base = accounts[2].clone();
    accounts.extend((1..=10).map(|n| {
        let mut view = base.clone();
        view.account.id = format!("demo-voorbeeld-{n}");
        view.account.label = format!("Voorbeeldbedrijf {n}");
        view.account.administration = Some(format!("Voorbeeldbedrijf {n} B.V."));
        view.account.username = format!("voorbeeld{n}");
        view
    }));
    let mut first = demo.queue[0].clone();
    first.account = LONG_NAME.into();
    first.client = "Een AI-client met een lange naam".into();
    first.title = "Factuur «2026-0000000318» mailen naar «Stichting Samenwerkende Muziekverenigingen Noordoost-Nergenshuizen en Omstreken in liquidatie: secretariaat»".into();
    first.lines = vec![
        ("Aan", format!("«{LONG_MAIL}»")),
        ("Let op, veranderd", "in e-Boekhouden is dit nu anders dan wat je eerder zag. Er is niets verstuurd.\ntotaal van de factuur: was 1.234.567.890,12, is nu 1.234.567.890,21".to_owned()),
        ("Een heel lang bijschrift dat niet past", "«Bakkerij Zonder Spaties».".repeat(12)),
        ("Bedrag", "-1.234.567.890,12".to_owned()),
        ("Naam", "«ใบแจ้งหนี้ 請求書 فاتورة 🧾»".to_owned()),
        ("Leeg", String::new()),
    ]
    .into_iter()
    .map(|(label, value)| ProposalLine { label: label.into(), value })
    .chain((1..=40).map(|n| ProposalLine {
        label: format!("Regel {n}"),
        value: format!("{},00 op «{} Inkopen grondstoffen», btw «BTW laag 9% inkopen»", n * 17, 7000 + n),
    }))
    .collect();
    let many = demo.queue[1].clone();
    demo.queue[0] = first.clone();
    demo.queue.extend((0..120).map(|n| {
        let mut proposal = many.clone();
        proposal.id = 100 + n;
        proposal.title = format!("Factuur «2026-{:04}» toevoegen", 400 + n);
        proposal
    }));
    if let Some(detail) = demo
        .records
        .iter_mut()
        .find(|d| d.record.proposal.id == first.id)
    {
        detail.record.proposal = first;
    }
    demo.stats.mcp = 1_234_567;
    demo.stats.eb = 98_765_432;
    demo.stats.errors = 1_000_001;
    demo.stats.bytes_in = 987_654_321_000;
    demo.stats.avg_ms = 64_250;
    demo.stats.p95_ms = 119_990;
    if let Some(client) = demo.stats.clients.first_mut() {
        client.name = "Een AI-client met een lange naam".into();
        client.count = 1_234_567;
    }
    if let Some(account) = demo.stats.accounts.first_mut() {
        account.name = LONG_NAME.into();
    }
    if let Some(endpoint) = demo.stats.endpoints.first_mut() {
        endpoint.path = "grootboekrekening/selectlist/actief/metsaldo/perperiode/gridtable".into();
        endpoint.count = 98_765_432;
    }
}

fn files(demo: &mut Demo) {
    let kinds: [(&str, Option<&str>, bool, u64); 5] = [
        (
            "factuur-VN-2026-0457.pdf",
            Some("application/pdf"),
            true,
            84_233,
        ),
        (
            "bon-molen-de-hoop.png",
            Some("image/png"),
            true,
            RECEIPT.len() as u64,
        ),
        ("factuur-VN-2026-0457.xml", None, false, 6_140),
        (
            "gewijzigd-factuur-VN-2026-0457.pdf",
            Some("application/pdf"),
            true,
            84_233,
        ),
        (
            "weg-factuur-VN-2026-0457.pdf",
            Some("application/pdf"),
            true,
            84_233,
        ),
    ];
    let base = demo.queue[0].clone();
    let detail = demo
        .records
        .iter()
        .find(|d| d.record.proposal.id == base.id);
    let detail = detail.expect("what waits has its record").clone();
    demo.queue.clear();
    demo.records
        .retain(|d| d.record.status != ApprovalStatus::Waiting);
    for (n, (name, kind, openable, size)) in kinds.into_iter().enumerate() {
        let mut proposal = base.clone();
        proposal.id = 51 + n as u64;
        proposal.tool = "archief_uploaden".into();
        proposal.title = format!("Bestand uploaden: «{name}»");
        proposal.lines = [
            ("Bestand", format!("«~/Documents/Voorbeeld/{name}»")),
            ("Naam in het archief", format!("«{name}»")),
            ("Grootte", format!("{} kB", size.div_ceil(1024))),
            ("Map", "Basismap".into()),
        ]
        .into_iter()
        .map(|(label, value)| ProposalLine {
            label: label.into(),
            value,
        })
        .collect();
        proposal.file = Some(Attachment {
            path: format!("~/Documents/Voorbeeld/{name}"),
            name: name.into(),
            size,
            kind: kind.map(Into::into),
            fingerprint: String::new(),
            openable,
        });
        let mut detail = detail.clone();
        detail.record.proposal = proposal.clone();
        demo.records.push(detail);
        demo.queue.push(proposal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;

    fn demo(scene: DemoScene) -> Demo {
        Demo::scene_at(scene, NOW)
    }

    #[test]
    fn empty_holds_nothing_and_quiet_waits_for_nothing() {
        let empty = demo(DemoScene::Empty);
        assert!(empty.accounts().is_empty() && empty.queue().is_empty());
        assert!(empty.history(None).is_empty() && empty.log_list().is_empty());
        assert_eq!(empty.stats.mcp + empty.stats.eb, 0);
        let quiet = demo(DemoScene::Quiet);
        assert!(quiet.accounts().iter().all(|a| a.session.is_some()));
        assert!(quiet.queue().is_empty() && !quiet.history(None).is_empty());
        let calls = quiet.log_list();
        assert!(calls.len() > 10);
        assert!(
            !calls
                .iter()
                .any(|e| matches!(e, LogEntry::Mcp { call } if call.outcome == Outcome::Waiting))
        );
    }

    #[test]
    fn an_account_can_be_added_where_there_is_none() {
        assert!(!demo(DemoScene::Empty).account("").account.label.is_empty());
    }

    #[test]
    fn trouble_shows_each_thing_that_goes_wrong_once() {
        let demo = demo(DemoScene::Trouble);
        assert!(!demo.server_info.running && demo.server_info.error.is_some());
        let steps: Vec<_> = demo
            .accounts()
            .iter()
            .filter_map(|a| a.signin.as_ref().map(|s| s.step))
            .collect();
        assert_eq!(
            steps,
            [
                SigninStep::Failed,
                SigninStep::Submit,
                SigninStep::Queued,
                SigninStep::Unknown
            ]
        );
        assert!(DemoScene::Trouble.change().is_err());
        assert!(!demo.log_list().is_empty());
        assert!(DemoScene::Trouble.log_clear(&demo).is_err() && demo.log_list().is_empty());
        assert_eq!(DemoScene::Trouble.op_items(), Err(OpListError::Missing));
        // Every status of a change is in the history.
        let history = demo.history(None);
        for status in [
            ApprovalStatus::Waiting,
            ApprovalStatus::Running,
            ApprovalStatus::Done,
            ApprovalStatus::Failed,
            ApprovalStatus::Unknown,
            ApprovalStatus::Refused,
            ApprovalStatus::Lapsed,
            ApprovalStatus::Withdrawn,
            ApprovalStatus::Returned,
        ] {
            assert!(history.iter().any(|r| r.status == status), "{status:?}");
        }
    }

    #[test]
    fn files_have_a_preview_or_a_reason() {
        let demo = demo(DemoScene::Files);
        let waiting = |r: &&ApprovalRecord| r.status == ApprovalStatus::Waiting;
        let history = demo.history(None);
        let mut ids: Vec<_> = history
            .iter()
            .filter(waiting)
            .map(|r| r.proposal.id)
            .collect();
        ids.sort_unstable();
        assert_eq!(
            ids,
            [51, 52, 53, 54, 55],
            "the history has what the queue has"
        );
        let file = |id| DemoScene::Files.file(&demo, id);
        assert!(file(51).unwrap().data.starts_with(b"%PDF"));
        assert!(file(52).unwrap().data.starts_with(b"\x89PNG"));
        assert!(!file(51).unwrap().changed);
        assert!(file(54).unwrap().changed && file(55).unwrap().changed);
        assert!(file(1).is_err());
        let open = |id| {
            DemoScene::Files
                .file_path(&demo, id)
                .unwrap_err()
                .to_string()
        };
        assert!(open(55).contains("staat niet meer op"), "{}", open(55));
    }

    #[test]
    fn no_scene_names_a_real_address() {
        for scene in [
            DemoScene::Empty,
            DemoScene::Quiet,
            DemoScene::Trouble,
            DemoScene::Long,
            DemoScene::Files,
        ] {
            let demo = demo(scene);
            let mut texts: Vec<String> = Vec::new();
            for account in demo.accounts() {
                texts.push(account.account.username);
            }
            for detail in &demo.records {
                texts.push(detail.record.proposal.title.clone());
                texts.push(detail.args_json.clone());
                texts.push(detail.body_json.clone());
                texts.extend(
                    detail
                        .record
                        .proposal
                        .lines
                        .iter()
                        .map(|line| line.value.clone()),
                );
            }
            for item in scene.op_items().unwrap_or_default() {
                texts.push(item.username);
            }
            let signs = |c: char| c.is_whitespace() || "«»<>\"',;:()".contains(c);
            for address in texts
                .iter()
                .flat_map(|t| t.split(signs))
                .filter(|w| w.contains('@'))
            {
                let invented = address.ends_with("example.nl") || address.ends_with(".example");
                assert!(invented, "{address}");
            }
        }
        assert!(DemoScene::Long.op_items().unwrap().len() > 60);
    }
}
