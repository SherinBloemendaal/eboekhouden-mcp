//! The cards in the chat (kaart.rs): four tools that only read, each tied to the one page that draws what they give. How something is
//! approved, booked or mailed is nothing of theirs.

use super::*;
use crate::kaart::{self, Place};
use crate::owner::{past, shapes};

/// The tools of this part that only read.
#[cfg(test)]
pub(super) const READS: &[&str] = &[
    "voorstel_tonen",
    "factuur_tonen",
    "mutatie_tonen",
    "bankregels_tonen",
];
#[cfg(test)]
pub(super) const WRITES: &[&str] = &[];
#[cfg(test)]
pub(super) const DESTRUCTIVE: &[&str] = &[];

/// The most proposals that are asked for by number at once.
const MOST_ASKED: usize = 40;

/// How long a card waits for the last bookings of the relatie. They go beside the proposal, and it is shown without them as well.
const PAST_WAIT: Duration = Duration::from_secs(8);

/// What hando says with each call to a server with pages: whether the client behind it shows them. No client can say it through hando.
const SHOWS_CARDS: &str = "io.github.sherinbloemendaal.hando/shows-cards";
/// How hando calls itself. One that does not say that word yet leaves it open which app calls.
const GATEWAY: &str = "hando";

/// Whether an app draws the cards of this server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cards {
    Shown,
    /// A gateway says so for all its apps together, and this one may be another.
    Perhaps,
    None,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VoorstelTonenArgs {
    /// Het nummer van het voorstel, uit het antwoord van de tool die het maakte of uit akkoord_status.
    pub voorstel_id: Option<u64>,
    /// In plaats van voorstel_id: de nummers van een paar voorstellen die bij elkaar horen (hoogstens 40), samen in één kaart. Zonder nummers komt alles wat nu wacht in één kaart.
    #[serde(default)]
    pub voorstel_ids: Vec<u64>,
}

impl EbMcp {
    /// Whether the app on the other side shows MCP Apps. It decides when a question comes and what the words say, and never whether something is
    /// approved.
    pub(super) fn cards(context: &RequestContext<RoleServer>) -> Cards {
        match context.meta.get(SHOWS_CARDS).and_then(Value::as_bool) {
            Some(true) => return Cards::Shown,
            Some(false) => return Cards::None,
            None => {}
        }
        let info = context.peer.peer_info();
        let kinds = info
            .as_ref()
            .and_then(|info| info.capabilities.extensions.as_ref())
            .and_then(|all| all.get(kaart::EXTENSION))
            .and_then(|settings| settings.get("mimeTypes"))
            .and_then(Value::as_array);
        if !kinds.is_some_and(|kinds| kinds.iter().any(|kind| kind == kaart::MIME)) {
            return Cards::None;
        }
        // One connection for all its apps: that it shows them is said of all together.
        match client_name(context).eq_ignore_ascii_case(GATEWAY) {
            true => Cards::Perhaps,
            false => Cards::Shown,
        }
    }

    pub(super) fn shows_cards(context: &RequestContext<RoleServer>) -> bool {
        Self::cards(context) != Cards::None
    }

    fn place(&self) -> Place<'_> {
        Place {
            prefix: self.state.tool_prefix(),
            approves_in: match (self.state.headless(), self.state.asks_owner()) {
                (false, _) => Some("EB MCP"),
                (true, true) => Some("Gideon"),
                (true, false) => None,
            },
        }
    }

    /// The answer of a card: the card for the page, and words for the model. An app that shows no pages gets the card as text.
    fn card(
        context: &RequestContext<RoleServer>,
        card: Value,
        short: String,
        names: Value,
    ) -> CallToolResult {
        let words = match Self::cards(context) {
            Cards::Shown => format!(
                "{short} De gebruiker ziet de kaart in de chat: herhaal niet wat erin staat."
            ),
            Cards::Perhaps => format!(
                "{short} Toont je app kaarten in de chat, dan ziet de gebruiker de kaart: herhaal dan niet wat erin staat. Toont je app geen kaarten, zoals Codex, laat de gebruiker dan zelf zien wat hieronder staat.\n\n{}",
                kaart::as_text(&card)
            ),
            Cards::None => kaart::as_text(&card),
        };
        let mut answer = CallToolResult::success(vec![ContentBlock::text(words)]);
        answer.structured_content = Some(names);
        let mut meta = rmcp::model::MetaObject(Default::default());
        meta.insert(kaart::META.to_owned(), card);
        answer.meta = Some(meta);
        answer
    }

    /// The same for one that read e-Boekhouden: its line in the request log has the words, and not the whole card.
    fn card_of(
        &self,
        run: Run,
        context: &RequestContext<RoleServer>,
        card: Value,
        short: String,
        names: Value,
    ) -> CallToolResult {
        self.state.log.finish_mcp(
            run.id,
            Outcome::Ok,
            Some(&json!({"kaart": short, "over": names})),
            None,
        );
        let _ = self.state.events.send(AppEvent::LogChanged);
        Self::card(context, card, short, names)
    }
}

#[tool_router(router = kaarten_router, vis = "pub(super)")]
impl EbMcp {
    #[tool(
        description = "Een voorstel dat op akkoord wacht (of wachtte) in de chat laten zien als kaart: een boeking als boeking met zijn regels en totalen, een factuurmail als mail met de factuur eronder, een andere wijziging als nette lijst, met de waarschuwingen, wat er intussen veranderde en de laatste boekingen van dezelfde relatie. Roep dit aan direct nadat een tool met status wacht en een voorstel_id antwoordde, en als de gebruiker een voorstel wil zien. Bij een paar voorstellen die bij elkaar horen één keer, met voorstel_ids. Leest alleen: er wordt niets goedgekeurd, geboekt of verstuurd. Bij een opdracht tot uitvoeren in een actief gesprek met kaart_eerst roep je meteen daarna per voorstel akkoord_opnieuw_vragen aan met voorstel_id en versie, zonder eerst zelf om akkoord te vragen. Bij alleen bekijken, op de achtergrond en bij Codex of Copilot laat je het voorstel wachten voor de gebruiker.",
        annotations(title = "Voorstel tonen", read_only_hint = true, open_world_hint = false),
        meta = kaart::tool_meta()
    )]
    async fn voorstel_tonen(
        &self,
        Parameters(args): Parameters<VoorstelTonenArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let refused = |text: String| Ok(CallToolResult::error(vec![ContentBlock::text(text)]));
        let mut ids: Vec<u64> = args
            .voorstel_id
            .into_iter()
            .chain(args.voorstel_ids.iter().copied())
            .collect();
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| seen.insert(*id));
        if ids.len() > MOST_ASKED {
            return refused(format!("Hoogstens {MOST_ASKED} voorstellen in één kaart."));
        }
        let all_that_waits = ids.is_empty();
        let mut more = 0;
        if all_that_waits {
            let (mut open, _) = self.state.approvals.open_and_unsettled();
            // What the owner put up himself is not for an AI client.
            open.retain(|one| !one.record.proposal.is_of_the_owner());
            ids = open.iter().map(|one| one.record.proposal.id).collect();
            more = ids.len().saturating_sub(MOST_ASKED);
            ids.truncate(MOST_ASKED);
            if ids.is_empty() {
                let place = self.place();
                let card = kaart::with_again(kaart::niets(), &place, "voorstel_tonen", json!({}));
                let names = json!({"voorstellen": []});
                return Ok(Self::card(
                    &context,
                    card,
                    kaart::NOTHING_WAITS.into(),
                    names,
                ));
            }
        }
        if let [id] = ids[..]
            && !all_that_waits
        {
            // What is only so for one: what was booked before. It is read once for each proposal, without signing in.
            let unknown = self.state.approvals.whole(id).is_some_and(|whole| {
                whole.record.status == crate::approvals::Status::Waiting
                    && self.state.pasts.of(&whole).is_null()
            });
            if unknown {
                let _ = tokio::time::timeout(
                    PAST_WAIT,
                    past::read(&self.state, id, &client_name(&context)),
                )
                .await;
            }
        }
        let ways = shapes::Ways::of(&self.state);
        let mut all = Vec::new();
        let mut waiting = Vec::new();
        let here = conversation(&context);
        let approvals = &self.state.approvals;
        for id in &ids {
            match self.state.approvals.whole(*id) {
                // Held against what was read, and not only at the door: the owner can have put it up since.
                Some(whole) if !whole.record.proposal.is_of_the_owner() => {
                    let version = whole.record.proposal.revision;
                    let mut data = shapes::proposal(&self.state, &ways, &whole);
                    if data["state"] == "waiting" && approvals.was_declined(*id, version) {
                        data["declined_here"] = json!(true);
                    }
                    if !all_that_waits && data["state"] == "waiting" {
                        waiting.push((all.len(), *id, version, ways.by_client(&whole)));
                    }
                    all.push(data);
                }
                _ => return refused(self.no_such(*id)),
            }
        }
        let place = self.place();
        const TOOL: &str = "voorstel_tonen";
        let names: Vec<Value> = all
            .iter()
            .zip(&ids)
            .map(|(one, id)| json!({"voorstel_id": id, "versie": one["version"], "status": one["state"]}))
            .collect();
        let (card, mut short) = match &all[..] {
            [one] if !all_that_waits => {
                let card = kaart::voorstel(one, &place);
                let card = kaart::with_again(card, &place, TOOL, json!({"voorstel_id": ids[0]}));
                (
                    card,
                    format!(
                        "Voorstel {} (versie {}) wordt getoond.",
                        ids[0], one["version"]
                    ),
                )
            }
            all => {
                let card = kaart::voorstellen(all, more, &place);
                let again = if all_that_waits {
                    json!({})
                } else {
                    json!({"voorstel_ids": ids})
                };
                (
                    kaart::with_again(card, &place, TOOL, again),
                    format!("{} voorstellen worden getoond.", all.len()),
                )
            }
        };
        // Only record cards that made it into the answer. A large list may contain placeholders.
        let mut next = Vec::new();
        for (index, id, version, eligible) in waiting {
            if all.len() > 1 && card["kaarten"][index]["kaart"]["gezien"].is_null() {
                short.push_str(&format!(" Toon voorstel {id} eerst apart met voorstel_tonen, het paste niet in deze kaart."));
                continue;
            }
            approvals.card_shown(id, version, here.as_deref());
            if eligible
                && can_ask(&context)
                && approvals.for_press(id, here.as_deref()) == Some(true)
            {
                next.push(format!("voorstel_id {id}, versie {version}"));
            }
        }
        if !next.is_empty() {
            short.push_str(&format!(" Alleen bij een opdracht tot uitvoeren in een actief gesprek, roep meteen akkoord_opnieuw_vragen aan voor {}. Doe dat per voorstel apart en na elkaar, zonder eerst in de chat om akkoord te vragen. Bij alleen bekijken, op de achtergrond, in Codex of Copilot blijft het voorstel wachten voor de gebruiker.", next.join(" en ")));
        }
        Ok(Self::card(
            &context,
            card,
            short,
            json!({"voorstellen": names}),
        ))
    }

    #[tool(
        description = "Een verkoopfactuur die al in e-Boekhouden staat in de chat laten zien als factuur, op id (uit facturen): voor wie, datum, regels, btw en totaal. Roep dit aan als de gebruiker een factuur wil zien, of net nadat er een is gemaakt of gewijzigd. De kaart is getekend uit de gegevens; de pdf met de eigen opmaak geeft factuur_pdf. Leest alleen.",
        annotations(title = "Factuur tonen", read_only_hint = true, open_world_hint = false),
        meta = kaart::tool_meta()
    )]
    async fn factuur_tonen(
        &self,
        Parameters(args): Parameters<IdArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        const TOOL: &str = "factuur_tonen";
        let run = match self.begin(&context, TOOL, &args, args.account.as_deref()) {
            Ok(run) => run,
            Err(answer) => return Ok(answer),
        };
        let whole = match self.whole_invoice(&run, args.id).await {
            Ok(whole) => whole,
            Err(message) => return Ok(self.fail(run, message)),
        };
        let row = self.factuur_rij(&run, &whole["factuur"], args.id).await;
        let invoice = facts::invoice(&whole, row.as_ref());
        let to = relatie_naam(&whole["relatie"]);
        let from = run.account.administration.clone();
        let company = run.account.label.clone();
        // Only when e-Boekhouden says it either way: a field that is not there says nothing.
        let processed = whole["factuur"]
            .get("verwerkt")
            .map(|on| !on.is_null() && *on != json!(false) && *on != json!(""));
        let card = kaart::factuur(
            &company,
            &shapes::told(&invoice),
            to.as_deref(),
            from.as_deref(),
            processed,
        );
        let place = self.place();
        let again = json!({"id": args.id, "account": run.account.id});
        let card = kaart::with_again(card, &place, TOOL, again);
        let short = format!("Factuur met id {} wordt getoond.", args.id);
        Ok(self.card_of(run, &context, card, short, json!({"factuur_id": args.id})))
    }

    #[tool(
        description = "Een boeking die al in e-Boekhouden staat in de chat laten zien als boeking, op mutatienummer: relatie, factuur, regels met grootboekrekening en btw, en het totaal. Roep dit aan als de gebruiker een mutatie wil zien, of net nadat er een is geboekt. Leest alleen.",
        annotations(title = "Mutatie tonen", read_only_hint = true, open_world_hint = false),
        meta = kaart::tool_meta()
    )]
    async fn mutatie_tonen(
        &self,
        Parameters(args): Parameters<MutatieArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        const TOOL: &str = "mutatie_tonen";
        let run = match self.begin(&context, TOOL, &args, args.account.as_deref()) {
            Ok(run) => run,
            Err(answer) => return Ok(answer),
        };
        let read = async {
            let path = format!("mutatie/nr/{}/model", args.nr);
            let model = self.fetch(&run, &path, Vec::new()).await?;
            let mut books = self.books(&run).await?;
            let ids = write::relaties_van(None, None, Some(&model));
            // One that is gone by now has its number, and stops nothing.
            books.relaties = self.relatie_namen(&run, &ids, &ids).await?;
            if write::model_has_kostenplaats(&model) {
                books.kostenplaatsen = self.mutatie_kostenplaatsen(&run, false, true).await?;
            }
            write::booked(&model, &books)?.ok_or_else(|| {
                format!("Mutatie {} heeft een bedrag met delen van een cent, en dat zou deze kaart afronden. Lees haar met de tool mutatie.", args.nr)
            })
        };
        let (facts, lines) = match read.await {
            Ok(booked) => booked,
            Err(message) => return Ok(self.fail(run, message)),
        };
        let mut facts = shapes::told(&facts);
        facts["words"] = lines
            .iter()
            .map(|line| json!({"label": line.label, "value": line.value}))
            .collect();
        let card = kaart::mutatie(&run.account.label, args.nr, &facts);
        let place = self.place();
        let again = json!({"nr": args.nr, "account": run.account.id});
        let card = kaart::with_again(card, &place, TOOL, again);
        let short = format!("Mutatie {} wordt getoond.", args.nr);
        Ok(self.card_of(run, &context, card, short, json!({"mutatie": args.nr})))
    }

    #[tool(
        description = "De bankregels die nog verwerkt moeten worden in de chat laten zien als lijst per dag, met bij elke regel het bedrag en hoe het ermee staat: nog te verwerken, of welk voorstel erop wacht. Te filteren zoals bankregels. Roep dit aan als de gebruiker de bankregels wil zien of doorlopen. Leest alleen.",
        annotations(title = "Bankregels tonen", read_only_hint = true, open_world_hint = false),
        meta = kaart::tool_meta()
    )]
    async fn bankregels_tonen(
        &self,
        Parameters(args): Parameters<BankregelsArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        const TOOL: &str = "bankregels_tonen";
        let run = match self.begin(&context, TOOL, &args, args.account.as_deref()) {
            Ok(run) => run,
            Err(answer) => return Ok(answer),
        };
        let query = match bankregels_query(&args) {
            Ok(query) => query,
            Err(message) => return Ok(self.refuse(run, message)),
        };
        let page = match self.fetch(&run, "import/gridtable", query).await {
            Ok(page) => named_rows(page),
            Err(message) => return Ok(self.fail(run, message)),
        };
        // Which of them a proposal waits for.
        let (open, _) = self.state.approvals.open_and_unsettled();
        let waits: std::collections::HashMap<u64, u64> = open
            .iter()
            .filter(|one| one.record.proposal.account_id == run.account.id)
            .filter_map(|one| {
                Some((
                    one.facts.as_ref()?.booking.as_ref()?.bank.as_ref()?.id,
                    one.record.proposal.id,
                ))
            })
            .collect();
        let rows = page["data"].as_array().map_or(&[][..], Vec::as_slice);
        let text = |row: &Value, name: &str| {
            row[name]
                .as_str()
                .map(str::trim)
                .unwrap_or_default()
                .to_owned()
        };
        let lines: Vec<kaart::BankLine> = rows
            .iter()
            .filter_map(|row| {
                let id = row["id"].as_u64()?;
                let day = write::date_of(&row["mutDatum"]);
                Some(kaart::BankLine {
                    id,
                    day: day.and_then(|(y, m, d)| chrono::NaiveDate::from_ymd_opt(y, m, d)),
                    cents: crate::cents::of(&row["mutBedrag"]),
                    text: text(row, "mutOmschrijving"),
                    remark: text(row, "opmerking"),
                    failed: text(row, "verwerkFailureReason"),
                    proposal: waits.get(&id).copied(),
                })
            })
            .collect();
        let accounts: std::collections::BTreeSet<String> = rows
            .iter()
            .map(|row| text(row, "rekening"))
            .filter(|one| !one.is_empty())
            .collect();
        let account = accounts.first().filter(|_| accounts.len() == 1);
        let card = kaart::bankregels(
            &run.account.label,
            &lines,
            page["rowCount"].as_u64(),
            account.map(String::as_str),
            [&args.van, &args.tot, &args.omschrijving]
                .iter()
                .any(|one| one.is_some())
                || args.offset.is_some_and(|offset| offset > 0),
        );
        let place = self.place();
        let mut again = serde_json::to_value(&args).unwrap_or_default();
        if let Some(again) = again.as_object_mut() {
            again.retain(|_, value| !value.is_null());
            again.insert("account".into(), json!(run.account.id));
        }
        let card = kaart::with_again(card, &place, TOOL, again);
        let short = format!("{} bankregels worden getoond.", lines.len());
        let ids: Vec<u64> = lines.iter().map(|line| line.id).collect();
        Ok(self.card_of(run, &context, card, short, json!({"bankregel_ids": ids})))
    }
}
