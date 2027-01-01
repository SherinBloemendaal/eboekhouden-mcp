# EB MCP

A menu-bar app for macOS that signs in to e-Boekhouden and offers its internal API to AI clients (Claude, Cursor) as a local MCP server: read-only, unless you turn writing on for an account.

**The Windows app has stopped: 0.14.2 is the last version, and it gets no updates any more.** It stays at [its release](https://github.com/SherinBloemendaal/eboekhouden-mcp/releases/tag/v0.14.2).

- Product spec: `~/projects/eb-mcp-design` (`SPEC.md`).
- Roadmap and what is left: [docs/ROADMAP.md](docs/ROADMAP.md).

## How it works

- **Accounts** (`src-tauri/core/src/accounts.rs`): label, username or `op://` item, administration and which store holds the password. Never a password in the app's files. There is no default account: with more than one, every tool call must name its account, so an AI client never reads the wrong books.
- **Credentials** (`creds.rs`): 1Password through the `op` CLI (`op inject` fills in the username and password of every account that signs in at that moment in one start of `op`, since each start costs a second or two; a reference with a name `op inject` cannot take in a template is read field by field), or the system store (the Keychain, with Touch ID), read only at sign-in.
- **Sign-in as the browser does it** (`signin.rs`, `ebapi.rs`): EB MCP fetches e-Boekhouden's login page (`bh/inloggen.asp`) while the credentials are read, and posts its form with the username and password from 1Password or the Keychain. The answer sets the `auth-token` cookie that e-Boekhouden's API reads; EB MCP then checks the session with `POST auth`, as their app does at startup. Token and cookies stay in memory only. Two-step verification on this form is not built yet: the sign-in stops and its diagnosis names the page's fields. (0.1.9 to 0.1.11 used the `auth/login` of their new app, which answers 500 for ordinary accounts.)
- **API** (`ebapi.rs`): calls under `/v1/api/` with the session's cookies, 60 a minute and 2 at a time, and a growing pause after errors. Reads are GETs; a change is a POST, PUT or DELETE, never retried (a quote with lines, or a template with its layout, takes several).
- **MCP** (`mcp.rs`, `tools.rs`): Streamable HTTP on `http://127.0.0.1:47821/mcp`, behind a bearer token, loopback Host only and no browser `Origin`. 191 tools (a server has up to two more, for approving there): the 61 of `tools.rs` and 130 that live per part in `tools/*.rs`, each part on its own router. `inloggen` signs an account in the way the app's own button does (the credentials come from 1Password or the Keychain inside EB MCP and never reach the client), waits for the outcome and never retries. `mutatie_bijlagen` lists the archive files linked to a mutatie (by its number, `folder/gekoppeldgridtable`) and `bijlage_downloaden` saves one (`folder/{id}/download`, a receipt or invoice as PDF or image) on this computer, by default in Downloads/EB MCP/<administratie> (a folder the client names takes only a PDF, image, xml, txt, csv, xlsx or docx, since the archive decides the name and content and nothing asks approval), and answers with its path, size and type: both are reads, need no approval and send the file nowhere else. They are tools of their own because `get` leaves out every koppel and download path on purpose. `digitaal_archief` pages a folder itself: `folder/{id}/filelist` ignores offset and limit and gives the whole folder oldest first (926 files, about 200,000 characters, in a real one), so EB MCP sorts the files newest first, filters them on `zoek`, cuts a page by `offset` and `limit` and stops it at about 16,000 characters of files, and answers with `totaal`, `aantal` and `volgende_offset`. Per file it keeps id, naam, datum (to the second), grootte, gekoppeld and status (the mutatienummer it was booked under); subfolders come apart under `mappen`, and the prullenbak is left out. The generic `get` reads only the 300 plain paths in `data/get-paths.txt` (`scripts/gen_get_paths.py`), and refuses an action word in any segment: some of e-Boekhouden's GETs change things (paying a btw return, handing an administration over), and those stay out.
- **Cards in the chat** (`kaart.rs`, `kaart/`): four tools that only read show something as what it is, in an app that shows MCP Apps (`io.modelcontextprotocol/ui`). `voorstel_tonen` a proposal, called right after a tool answered that one waits and when the user asks to see it, and several of one piece of work in one card; `factuur_tonen` an invoice that exists, `mutatie_tonen` a booking and `bankregels_tonen` the bank lines that are not processed yet, when the user asks to see them. An app without pages gets the same as text. One page draws them all and makes no word or amount itself ([core/src/kaart/FORM.md](src-tauri/core/src/kaart/FORM.md)); what a proposal says comes from the same data Gideon gets. The page loads nothing, reaches nothing and runs only its own script. The page only displays the result, including the status when the card was made. It ignores action fields on older cards. With `account card <naam> on` the agent shows the proposals together, then calls `akkoord_opnieuw_vragen` with the number and version shown for each one in turn. Only the user's answer to that question counts. Background work leaves proposals in Gideon. In an app that shows no cards the question comes at once, as without it, and so it does for a change that is too long for a question. `akkoord_status` says of such a proposal that nobody saw it (`nog_niet_gezien`) until its card was given (after a restart it says so again), and Gideon has it under Wachtend from the start. Behind a gateway EB MCP hears of all apps together whether they show cards, unless the gateway says it with each call, as hando does (`_meta`, `io.github.sherinbloemendaal.hando/shows-cards`). A hando without that word (before 0.16) leaves it open: the agent then gets the text beside the card, and shows that text in an app without cards.
- **Arguments as clients send them** (`lenient.rs`): a field that may be left out names one plain type in every tool's schema (`"type": "string"`, not `["string", "null"]`, which Claude read as untyped), and before a tool reads its arguments a number sent for a text field becomes that text and a plain number sent as text becomes that number. So an account code like 1810 works whether it arrives as `1810` or `"1810"`.
- **Writing** (`write.rs`, `approvals.rs`, `hub.rs`): off for every account until the user turns it on (Accounts, per account), with a level per kind of change: boeken en wijzigen (adding and changing, which can be put right), verwijderen (deleting, which cannot), versturen (mail, Peppol, the incassobestand, a message or assignment to the accountant) and ingrijpend (crediting, invoicing or booking in bulk, writing off, settling two open posten against each other, the beginbalans, company details, processing a btw-aangifte, turning on automatic invoicing of a subscription, and a change that moves where money or mail goes). Each is off, with approval, or without; versturen and ingrijpend never go without approval. Of boeken en wijzigen two things ask as well when it is without: a change of a subscription that sends its own invoices, and the text of a mail template, since customers get those later with nobody asked. **Before you turn versturen on:** a mail goes to one address per field. Where e-Boekhouden has two in one field, for a relatie or in an e-mailsjabloon ("a@x.nl; b@x.nl"), nothing is sent until the call names the one address itself (`aan`, `cc`, `bcc`) or the field in e-Boekhouden has one. Three presets set all four at once: Alleen lezen, Alles met akkoord, and Vrij boeken (adding and changing at once, the rest with approval). A tool whose kind is off refuses and says which kind; `status` names the four levels per account. An account file from before 0.6.0 held one setting, which is read as the matching preset. With approval a tool's change goes into a queue (the Akkoord page; an upload, also the `bijlage` of a new mutatie, shows its file there, an image or a PDF as a preview of the bytes that will go out, not of the file as it is on disk by then; Openen hands only a PDF or an image to its own app, anything else is only shown in its folder) and goes to e-Boekhouden only after Goedkeuren, one by one or all the listed ones together. After Goedkeuren EB MCP first looks at the change anew (`again.rs`, [docs/APPROVAL.md](docs/APPROVAL.md)): it runs the tool again up to the point where it was put up, and sends it only when that builds exactly what was shown, for a mail with the invoice itself. When something is different by then, nothing goes out and the proposal goes on waiting as its next version, which says what differs. The tool's call answers at once that the change waits, with its `voorstel_id`; the change runs in the background after Goedkeuren, and the `akkoord_status` tool tells the client what came of it. The user can let the call wait for the answer instead (Instellingen, Wacht op akkoord in de aanroep, off by default; at most 1, 2, 5 or 10 minutes, through `eb-mcp-bridge` at most 50 seconds, since Claude Desktop gives up on a call after about a minute): it then answers with the outcome, with progress notifications every 15 seconds for a client that asks for them, and says that the change waits when the user took longer. A client that gives up on such a call has no `voorstel_id`, so the very same call (tool, account and arguments) gets no second proposal as long as the first one waits: it is told which proposal that is and how long it waits. A client that means a second, equal change says so with `ook_naast_voorstel` and that number, and the user reads that there are two. A change that went to e-Boekhouden without a clear answer ends as Onbekend, whatever the tool, and the client is told where to look and not to call again. The bridge sends each request on its own and passes events on as they come, so a call that waits holds up nothing else, and it answers a request itself when the connection to EB MCP ends before the answer came. A client can take its own waiting request back with `akkoord_intrekken` (wrong amount, asked twice, no longer needed): it leaves the queue, nothing goes to e-Boekhouden, and the history shows it as Ingetrokken with the client's name and reason. Once approved, a change is no longer the client's to stop. What waits shows as a badge in the sidebar, a banner, a toast, a count next to the menu-bar icon and a system notification with each change and its account (Instellingen, Melding bij een nieuw voorstel; a click opens the proposal). It waits a week, also when EB MCP stops and starts meanwhile: each proposal has a file of its own (`proposals.rs`, the folder `proposals`, for its user only). A change that was on its way when EB MCP stopped comes back as Onbekend and is never sent again. Every proposal, also a change made without approval, stays in a history with its request body and outcome (`approvals.json.gz`, exportable as `eb-mcp-akkoord-*.jsonl.gz`); crediting, invoicing subscriptions, mailing an invoice and changing where an e-mail template sends its mail always ask, and deleting asks unless the user set verwijderen to go without. On Akkoord the user can also send a proposal back to the AI client with a remark instead of approving or refusing it (Terug naar de client): nothing goes to e-Boekhouden, the history shows it as Teruggestuurd, and the client gets the remark as the answer to its call or through `akkoord_status`. `afschrift_inlezen` reads a bank or card statement from a csv on this computer the way Digitaal afschrift uploaden does (`statement.rs`, `tools/afschrift.rs`): EB MCP reads the file itself, the proposal opens a sheet (Afschrift controleren) with every line and a tick, the columns, the start line, the account, ontdubbelen and rules that leave lines out (on the description, a date, a column such as one card, an amount, in or out, or two lines of a day that cancel each other); the client may only propose rules, the user decides, and a tick goes above a rule. Only the ticked lines go to e-Boekhouden, as a csv of EB MCP's own through `importfile/uploadfile`, the hub `ImportFile` and `import/verwerk`, always with approval. The tools book and edit mutaties of all seven kinds (an edit can also change the kind, as e-Boekhouden's edit screen does with the same `PUT mutatie`: the number and the linked files stay, and the proposal says what stays behind, since e-Boekhouden books no payment by itself, does not give a bank line back and does not refuse an invoice that is already paid), upload files to the digitaal archief and link them to a mutatie (or bring the file along with a new mutatie: `mutatie_toevoegen` with `bijlage` books, uploads and links under one approval), make, edit, credit, delete and e-mail invoices (and fetch one as a PDF into Downloads), process an invoice that exists but was not booked yet (`factuur_verwerken`: the one call of Verwerken in e-Boekhouden's list of invoices, never confirming a change to a mutatie that exists already), make, edit and delete subscriptions and e-mail templates, and delete a mutatie or an archive file. An edit of an invoice or subscription can add, change and remove single lines by their id (`regels_toevoegen`, `regels_wijzigen`, `regels_verwijderen`): the other lines are not sent, so they keep their id, artikel, eenheid and place; `regels` still replaces them all. A subscription line may have aantal 0. Deleting a mutatie says that a correcting entry is the better bookkeeping, and deleting a file that is still linked comes with a warning; both follow the account's level for verwijderen. Relaties can be added, edited and deleted; a change of IBAN, BIC or an e-mail address always asks. Quotes can be made, edited, deleted and fetched as a PDF. Templates: e-mail and dunning templates as text, and the layout of invoice and quote templates through the API of e-Boekhouden's own template editor (`editor.e-boekhouden.nl`): a tool reads the layout document, and a changed one is saved after the user has seen what changes per element. Templates that are an uploaded RTF are left alone. The request shapes were taken from e-Boekhouden's own web app and checked against a test administration (2026-11-11); mailing an invoice is the one that was built from the web form's code and first sent after the release. "Facturen maken" for subscriptions runs on e-Boekhouden's SignalR hub over a WebSocket, as their page does.
- **The parts in `tools/`** (built from e-Boekhouden's public web app code; not yet tried against e-Boekhouden itself, see the notes per part before relying on one): Mijn gegevens (company details and invoice address, always with approval; e-Boekhouden's own invoices as PDF), uren (hours, projects, activities, overviews, invoices from hours, settings), producten en diensten and standaard facturen, grootboekrekeningen, rekeninggroepen and kostenplaatsen (also on a mutatie line), open posten (reminders and dunning, writing off, settling two against each other with `openposten_verrekenen`; postponing is not possible, their page makes no API call for it), berichten and controleopdrachten, automatische importregels, vaste activa and depreciation, the beginbalans, btw-aangifte, ICP and suppletie (reading, processing into the books, correcting), following up quotes (mail, invoice from a quote, progress, agenda), the incasso file, the payment file for crediteuren (`betaalbestand_maken`: e-Boekhouden writes the SEPA file from the open posten that are picked and notes the betaalopdracht on each invoice; EB MCP checks every relatie's IBAN first, saves the file, and with `naar_bank` hands it to ING through e-Boekhouden's own bank koppeling right after it is made, by loading the classic page the web app opens for that; signing at the bank stays with the user), Peppol, mailing and printing invoices in bulk, unlinking an archive file, and the list of e-mail template codes. **Never built:** filing or paying a btw return, an ICP or a suppletie, changing the incasso IBAN or the licence, cancelling. What EB MCP can do is look up the iDEAL link of a sent btw return (`btwaangifte_betaallink`) for the user to open themselves: asking e-Boekhouden for a new link starts a payment there and always needs approval, EB MCP never opens the link, and the link is masked in the request log, the approval history on disk and the exports. A test in `tools/btw_aangifte` fails when that module can reach a filing path. A change that waited for approval is checked again before it goes out where the facts can move meanwhile (the incasso list, hours to invoice, company details). Money is rounded to cents as e-Boekhouden's forms do (`write::round_cents`). An invoice mail is sent with the text e-Boekhouden itself fills in for that invoice (`factuur/maildata`), shown in the approval as it will be sent.
- **Sessions** (`state.rs`, `signin.rs`, `settings.rs`): Several AI clients share the one session an account has, and each account has its own rate limit (60 calls a minute, 2 at a time; a read waits up to 45 seconds for its turn, a change 75, before it answers that it is busy), so workers in different administrations do not hold one another up. When e-Boekhouden drops a session, the next call signs the account in again by itself, once per ten minutes and with every call that comes meanwhile waiting for that same sign-in; a read that hit the dropped session is asked again, a change never is. An account the user signed out stays signed out. `mutaties_met_regels` reads up to 25 mutaties with their lines in one call. a session lives in memory only. By default EB MCP forgets one that no AI client used for the idle time (15 minutes to 4 hours, Instellingen). With **Blijf ingelogd** on (off by default) there is no idle sign-out; instead EB MCP asks e-Boekhouden every five minutes whether each session still stands (`POST auth`, the check its own app makes at startup) and keeps cookies the answer renews. A session e-Boekhouden ended anyway shows as expired, and only that check lands in Verzoeken; EB MCP does not sign in again by itself, since that would put up a Touch ID or 1Password prompt out of nowhere. How long e-Boekhouden keeps a session that is asked after this way is not published and was not measured. **Alles inloggen** (Accounts) starts a sign-in for every account without a session; at most four talk to e-Boekhouden at once, the rest wait for their turn, and usernames and passwords are read one account at a time so 1Password or the system store asks one question at a time.
- **Bank lines** (`bankregels`, `mutatie_toevoegen`, `bankregel_opmerking_wijzigen`): `bankregels` lists the imported statement lines that are not booked yet. `mutatie_toevoegen` with `bankregel_id` books one, for every kind of mutatie, an invoice payment too: it sends the line's id as `importId` in the same `POST mutatie` as e-Boekhouden's own form, and the line leaves the unprocessed list. That request was captured from a real booking on 2026-11-11; the payment form sends the same field (read from the web app's code, not yet seen live). The tool reads the line first, refuses an id that is not among the unprocessed lines (so nothing is booked twice), shows the line in the proposal and says where the booking's account, direction or total differs from it. A mutatie booked without `bankregel_id` leaves the bank line open. `bankregel_opmerking_wijzigen` sets, changes or clears the comment on one unprocessed line (the speech bubble on the Importeren screen, for example "wacht op factuur"): it reads the line the same way, then `GET import/opmerking/{id}` and `PUT import/opmerking` with that same object and only `opmerking` changed, as e-Boekhouden's own screen does (checked on a real administration on 2026-11-24); `bankregels` shows the new text right after. Not built: writing several lines off to one account at once (`import/bulk/wegboeken`).
- **What e-Boekhouden answers** (`answer.rs`) is read in one place for each of the 111 requests that change something: done, surely refused, or not known. The first two only for an answer of the shape that is written down for that request, and everything else ends as Onbekend, with where to look. Nothing goes on after that. Of those shapes 11 were seen in a real administration, 12 were read in e-Boekhouden's web app, and 88 are assumed. Of nothing that mails, reminds or writes off a real answer was seen yet: the first one can end as Onbekend while it went well. When a row of mails stops so, the answer says which went, of which one it is not known, and which were not tried.
- **Request log and Dashboard** (`reqlog.rs`, `logstore.rs`): the last 1000 calls, MCP calls linked to the e-Boekhouden calls they caused, secrets masked, each with the app version that made it. Log and statistics are kept in `request-log.json.gz` in the app's config folder (user-only, written atomically), so they survive restarts and updates. A call goes after 14 days (Instellingen, Bewaren), or with Leegmaken; [docs/APPROVAL.md](docs/APPROVAL.md) says what the history of approvals keeps and for how long. The statistics are counted in total, per minute for a day and per hour for eight days; the Dashboard shows them for Vandaag, 7 dagen or Alles, with a chart per hour, per day, or of the last hour per minute. Verzoeken can export everything to one `eb-mcp-debug-*.jsonl.gz` in Downloads for debugging.
- **Koppelen** (`connect.rs`, `bridge/`): writes the entry into Claude Desktop's or Cursor's config after a confirm, with a backup and a read-back. Claude Desktop starts only stdio servers, so it gets `eb-mcp-bridge`, a small sidecar that forwards to the HTTP server. An MCP session may sit unused for a day (rmcp's own default is five minutes, after which the first call after a pause answered 404). When EB MCP no longer knows a session at all, after a restart for an update for one, the bridge starts a new one with the client's own `initialize` and sends the request again, so Claude Desktop does not have to be restarted.
- **Menu-bar icon** (`menubar.rs` says which, the app draws it): a template image that shows the state of the app, one picture per state: nobody signed in (an outlined bubble with a euro), signed in (filled), an AI client at work (three dots that light up in turn, for at least a second), signing in, a session that expired (an exclamation mark), an update that waits (a dot) and the MCP server not running (a slash). When several hold, the weightiest shows. The states differ in shape, never in colour, so the menu bar can tint the image. The count of changes that wait for approval stands next to it in every state, and the tooltip names the state. `scripts/build-icons.sh` renders the app icon from its SVGs.
- **Server without windows** (`server.rs`, `bin/eb-mcp-server.rs`, `server.Dockerfile`): the same tools, sign-in, approval queue and request log as the app, for a server behind an MCP gateway. It is no part of the app: it is the one program of the package in `src-tauri`, a folder that kept its name from the first app, which was made with Tauri. A tag publishes it twice: as an image on Docker Hub (`.github/workflows/docker.yml`, which names the variable and the two secrets it needs), and on the GitHub release as a program to run without Docker (`.github/workflows/release.yml`, the job `server`): `eb-mcp-server-aarch64-apple-darwin.tar.gz` for a Mac with Apple Silicon, signed with the app's Developer ID and notarized, and `eb-mcp-server-x86_64-unknown-linux-gnu.tar.gz` for Linux with glibc 2.36 or newer (Debian 12, Ubuntu 24.04). Each archive holds the one program, and `SHA256SUMS` on the release lists both; `eb-mcp-server --version` says which version it is. It is set up from the environment, which `server.rs` lists: the bearer token, the folder with `accounts.json`, and a username and password per account, since a server has no 1Password app or Keychain. How to install it, keep it running and manage its accounts is in [Run the server without Docker](#run-the-server-without-docker). On its own the program keeps its files in a folder of the user's own (`~/Library/Application Support/eb-mcp-server` on macOS, `~/.local/share/eb-mcp-server` on Linux) and takes requests of its own computer only (`127.0.0.1:47821`); the image sets `/data` and every address instead. Nobody sits at a server, so a change that needs approval is refused there. `EB_MCP_CHAT_APPROVAL=true` lets the AI client approve adding and changing with the user's yes from the chat (`akkoord_geven`); the server cannot check that the user said it, so deleting, sending and far-reaching changes stay refused. `EB_MCP_CLIENT_APPROVAL=wijzigen` lets the AI client put such a change to the user itself: the server sends the client a question with what the change does (MCP elicitation), keeps the call open, and sends the change to e-Boekhouden only after the answer "accept"; a no refuses the proposal, anything else leaves it waiting for a week (the call answers `wacht` with its number, `akkoord_status` tells the outcome later), and a client that shows no questions is refused as before. The yes is for the version in the question; when the change turns out different after it, the proposal waits and `akkoord_opnieuw_vragen` puts its question again, by its number. That tool takes no yes and is held by the right of the change itself; in hando it gets the level the changing tools have. `alles` does the same for deleting, sending and far-reaching changes. The answer is the client's, and a client can be set up to answer by itself, so this belongs behind a gateway that judges the answer (hando does: it does not count an answer faster than a person can read, and can ask for the code of the user's authenticator first). With it on, a call is answered as an event stream. A tool reads a file by path or saves one only inside the folder named by `EB_MCP_FILES`, and nowhere without it: a file then comes in the call or through the gateway's upload service (`upload.rs`).
- **Menu bar** (`macos/Sources/EBMCP/AppCommands.swift`): EB MCP, Archief (Account toevoegen, Alles inloggen, Alles uitloggen, Open e-Boekhouden), Wijzig, Weergave (the five pages on Cmd+1 to Cmd+5, the sidebar, full screen), Venster and Help. Every item does what a button in the app does.
- **Updates** (`macos/Sources/EBMCP/Updater.swift`): Sparkle, with signed releases from `.github/workflows/release.yml`.

## Run the server without Docker

`eb-mcp-server` is one program: the server, the service that keeps it running, and the commands for its accounts. It runs on a Mac with Apple Silicon and on Linux x86_64 (glibc 2.36 or newer).

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/SherinBloemendaal/eboekhouden-mcp/main/install.sh | bash
```

`install.sh` downloads the archive for this system from the latest release, checks it against the release's `SHA256SUMS` and puts the program in `~/.local/bin`. `EB_MCP_VERSION=0.9.1` picks a version, `EB_MCP_INSTALL_DIR` another folder. Run it again to update; it starts and restarts nothing.

### Settings

The server is set up from the environment (the names are in `core/src/server.rs`). A service manager starts it with next to no environment, so the settings go in a file you manage, one `NAME=value` per line, as the `env_file` of a Docker Compose service has it:

```sh
EB_MCP_TOKEN=<at least 32 characters, the bearer token the gateway sends>
EB_MCP_DATA=/Users/you/.eb-mcp/data
EB_MCP_LISTEN=127.0.0.1:47821
EB_MCP_CLIENT_APPROVAL=alles
```

Behind a gateway that renames the tools (hando makes `e_boekhouden__voorstel_tonen` of `voorstel_tonen`; `hando ls` shows it as "tools as e_boekhouden\_\_...") older cards need the prefix for their read-only refresh: `EB_MCP_TOOL_PREFIX=e_boekhouden__`, or `serve --tool-prefix e_boekhouden__`, which goes before it. Without it a card uses the names as they are here, which is right for an app that talks to EB MCP itself.

Keep the file for yourself (`chmod 600`): it holds the token. `eb-mcp-server serve --env-file <file>` reads it; what the environment of the process sets goes before the file.

### In the background

```sh
eb-mcp-server service on --env-file ~/.eb-mcp/server.env
eb-mcp-server service status
eb-mcp-server service off
```

- `service on` writes a launch agent on macOS (`~/Library/LaunchAgents/dev.sherin.ebmcp.server.plist`) or a systemd user unit on Linux (`~/.config/systemd/user/eb-mcp-server.service`) that runs `eb-mcp-server serve --env-file <file>` at login and again whenever it stops. The service's file holds no setting, only the path of the settings file. The settings are checked first, as the service will read them (the file only, not the environment of your terminal), and a service that could not start is not installed. It then waits until the server answers and says which version does.
- `service on` where the service runs already starts it again, so the program that gave the command takes over: this is how an update is finished. Without `--env-file` it keeps the settings file the service has. On macOS the old job is stopped and the new one is loaded only when launchd has really forgotten the old one (`core/src/background.rs`).
- `service status` says whether the service runs, which program and settings file it uses, its address, and which version answers there. It never shows the token. Its exit status is 0 only when the service runs and answers.
- The server's log lines go to `~/Library/Logs/eb-mcp-server.log` on macOS and to the journal on Linux (`journalctl --user -u eb-mcp-server`).
- On a Mac the service runs in your own session: it starts when you log in, so a Mac that must serve after a restart logs in by itself. On Linux the unit starts at boot only with lingering on (`loginctl enable-linger`).

`GET /health` on the server's address answers `{"name":"eb-mcp-server","version":"..."}` without a token: `curl http://127.0.0.1:47821/health`.

### For Gideon

```sh
eb-mcp-server service socket on --user _gideon
eb-mcp-server service socket status
eb-mcp-server service socket renew
eb-mcp-server service socket off
```

Gideon is an app of the owner that runs as a user of its own. This socket shows it what waits, with the file that goes along, and the history. Over it the owner can look in e-Boekhouden whether something is still so, refuse it, send it back with a remark, and say that he looked what became of a change with an unknown outcome. It is off until you turn it on. Approving there is off as well, and has a switch of its own (below), and so has taking a company away: as long as that is so a `confirm` of those answers `confirm_off`. A test of the phone and the end of a stop are always taken.

- The folder is `/usr/local/var/eb-mcp-owner`: of the user of the server, with the group of `_gideon`, mode 2750. `install-gideon` of hub-setup makes it, and then `socket on` asks for nothing more. When it is not there or not right, `socket on` prints the one command with which root makes it so. A server that runs opens the socket within two seconds.
- **Root makes that one folder and never touches anything in it.** Whoever runs as the user of the server can put a link in it, and root would follow that. `socket on` makes `run` in it itself, for the socket and the secret.
- **Stop** in Gideon keeps everything from leaving, whoever said yes to it and however, also in the chat. It always works, also while the owner cannot approve in Gideon, and a yes on the phone ends it. Where a yes cannot be checked (the program of Gideon is not there), and when EB MCP cannot read whether it was stopped, `eb-mcp-server resume` ends it.
- Only that one user can open it, and it needs a group of its own. The secret beside the socket is another one than the token of `/mcp`; `socket renew` replaces it at once.
- It keeps out other users of the computer, and not a program that runs as the user of the server, such as an agent that can run commands there. [docs/OWNER.md](docs/OWNER.md) says which ways such a program has.
- On a Mac and on Linux only. The app has no such socket.

### Approving in Gideon as well

```sh
eb-mcp-server yes on
eb-mcp-server yes status
eb-mcp-server yes off
```

With this on, the owner can approve what waits in Gideon, on the phone, **beside** the question in the chat. The first answer counts, wherever it is given: the other does nothing, and says what came of the first. It is off until you type it, and a server that runs follows it at once.

- When the yes comes from Gideon while the question is open in the chat, EB MCP takes the question back and the call says what came of it, and that the yes was given in Gideon. Whether the question goes from the screen is up to the client, and to a gateway in between.
- What is approved is what was shown: EB MCP looks at e-Boekhouden once more after the yes, as after every other one, and sends nothing that became something else.
- A proposal that is too long for a question in the chat waits for Gideon, where it can be read whole, once the app on the phone said that it shows bookings. Until then it is refused at once, with how to ask it in smaller parts. Turn it on only when the socket is on and the app shows them.
- It opens no more rights for agents, and no company can be taken away with it.
- It takes `gideon-yes` of hub-setup, the program of root that checks the yes, as `manage on` does.
- It holds against a mistake: what is booked is what stood on the phone. It is no guard against a program that runs as the user of the server.

### Reading a bank statement in from Gideon

With the socket on, the owner can give a csv of the bank or the card in Gideon, choose the columns and the lines, and say yes on the phone to exactly those (`yes on`). It goes by the same road as `afschrift_inlezen` of an agent, and what an agent proposes opens on the same page.

- What agents may do in a company says nothing of it: the owner gave it. And no agent can read it, take it back or ask for it.
- **No line is read in twice without a word.** EB MCP keeps of each account which lines it read in (`imported` in the data folder, as hashes). The same file waits once, lines that were read in before are marked, and for those e-Boekhouden always leaves out doubles. What came in another way, such as by the link of the bank, it does not know.
- When that file cannot be read nothing is read in on that account until somebody looked at it.

### Letting agents do more in Gideon

```sh
eb-mcp-server rights on
eb-mcp-server rights status
eb-mcp-server rights off
```

With this on, the owner can raise a right of a company in Gideon, with a yes on the phone. It is off until you type it, and apart from `yes on`: with such a yes agents can come to book or delete without a question, when the owner chooses that. What is mailed or reaches far always asks. Lowering a right needs no switch.

### Taking a company away in Gideon

```sh
eb-mcp-server manage on
eb-mcp-server manage status
eb-mcp-server manage off
```

With this on, the owner can take a company out of EB MCP in Gideon, with the password of Gideon. It is off until you type it, and it is for that one thing: it opens no booking and no more rights. A server that runs follows it at once.

- It takes `gideon-yes` of hub-setup, the program of root that checks the password. Without it `manage on` says what is wrong and stays off.
- What goes is what EB MCP has: the company in the list, its sign-in, what waits for approval, and its password. Everything at e-Boekhouden stays as it is, and so does the history of what was approved.
- A change that is still under way, or of which nobody knows how it ended, stops it. The second you let go of first, in Gideon or with `history settle`.
- A password in the settings of the server stays, since EB MCP does not write those. Gideon says so.
- It holds against a mistake, and against somebody at the page of Gideon who does not know the password. It is no guard against a program that runs as the user of the server.

### Only the yes of the owner

`serve --owner-approval` is built and stays off. With it a change that needs approval waits in Gideon, and only the yes of the owner there counts: a question in the client and a yes in the chat approve nothing. What an account allows without approval still goes by itself.

- It is in no setting, since a program of the server could write that: root gives it as an option of the service.
- The server does not start with it on ground that others can change, and says what is wrong. [docs/OWNER.md](docs/OWNER.md) has the list, and why it is not used now.

### Accounts and passwords

```sh
eb-mcp-server account list
eb-mcp-server account add "Test B.V." --username boekhouder@example.nl --change auto
eb-mcp-server account password "Test B.V."
eb-mcp-server account rights "Test B.V." --change auto --delete off --send ask --heavy ask
eb-mcp-server account card "Test B.V." on
eb-mcp-server account remove "Test B.V."
eb-mcp-server account import
```

- The commands work on `accounts.json` in the data folder, the file the app writes too. Each takes `--env-file`; without it they read the settings file of the service.
- A level is `off`, `ask` or `auto`. A new account is read-only unless levels are given. Sending and far-reaching changes never go on `auto`.
- `account card <naam> on` shows a change that asks as a card in the chat first, and asks immediately afterwards in a separate call; `off` asks at once. It is off for a new account, and it is no right: what asks stays the same. It needs `EB_MCP_CLIENT_APPROVAL`, since without that no app is asked anything. A version before 0.17 that writes the list takes it away, and then the question comes at once.
- A password is asked twice without showing it, or read as one line from the standard input (`printf '%s\n' "$PASSWORD" | eb-mcp-server account password "Test B.V."`). It is kept in the server's own store: on macOS the login Keychain (service `eb-mcp-server`), so no password sits in a file; on Linux `secrets.json` in the data folder, for its user only, since a server there has no such store. The release for macOS is signed with one Developer ID and identifier, so the Keychain hands the item to every version of the program without asking. Give the commands in the session of the user the service runs as, where that Keychain is unlocked.
- `EB_MCP_ACCOUNT_<id>_USERNAME` and `_PASSWORD` in the settings still work and go before the store. `account import` moves the ones the settings hold into the account list and the store, and names the variables to take out of the settings afterwards.
- A server that runs reads the list again within a minute, so a change counts without starting it again. That holds from version 0.11 on: an older one writes its own copy back, so update everything that uses the same data folder. A new password is read at each sign-in.

### How long contents are kept

A change in the history of approvals loses its names, amounts and texts 90 days after it was over, and a call leaves the request log after 14 days (`docs/APPROVAL.md`, "How long contents are kept"). Set `EB_MCP_HISTORY_DAYS` (30 or more) and `EB_MCP_REQUEST_DAYS` (1 or more) in the settings file for another number. The first time this version runs nothing goes for a week; the log line that begins with `vanaf` says from which day. **What goes does not come back**, so make a copy before that day if you want to keep it. The server does not clean up copies.

A server has no window, so what the app has buttons for is done from the command line, with the service off:

```sh
eb-mcp-server service off
eb-mcp-server history open          # changes with an unknown outcome that nobody looked at yet
eb-mcp-server history settle 12     # number 12 was looked at in e-Boekhouden
eb-mcp-server history clear         # empties the history; what waits or is unknown stays
eb-mcp-server requests clear        # empties the request log, which has the same texts
eb-mcp-server service on
```

### From the container to the program

The steps for a Mac that runs the image with `docker compose` from `~/.eb-mcp` (`compose.yaml`, `env` with `EB_MCP_TOKEN`, `data/` with `accounts.json`), on `127.0.0.1:47821`. Two servers cannot share a port, so the program is first tried on another port with a copy of the data, and the switch itself takes the server down for a few seconds. Do every step as the user who is logged in on the Mac, so the Keychain is open. Never print the token, a password or the contents of `env`.

1. **Copy what there is.**

   ```sh
   cp -Rp ~/.eb-mcp ~/.eb-mcp.backup-$(date +%Y%m%d-%H%M%S)
   ```

   It holds what AI clients did in the books. Remove it when all works; nothing else does.

2. **Put the program in place** and see that it is the new version.

   ```sh
   curl -fsSL https://raw.githubusercontent.com/SherinBloemendaal/eboekhouden-mcp/main/install.sh | bash
   ~/.local/bin/eb-mcp-server --version
   ```

3. **Make the program's settings file** next to the container's, which stays as it is for the way back. The container's `env` must not get these lines: `EB_MCP_DATA` would point the container at a folder it does not have.

   ```sh
   (umask 077; cp ~/.eb-mcp/env ~/.eb-mcp/server.env)
   printf '\nEB_MCP_DATA=%s\nEB_MCP_LISTEN=127.0.0.1:47821\nEB_MCP_CLIENT_APPROVAL=alles\n' "$HOME/.eb-mcp/data" >> ~/.eb-mcp/server.env
   chmod 600 ~/.eb-mcp/server.env
   ```

   Take over any other `EB_MCP_` setting the container gets from `compose.yaml` (`EB_MCP_HOSTS`, `EB_MCP_FILES`, `EB_MCP_KEEP_SIGNED_IN`), except `EB_MCP_DATA` and `EB_MCP_LISTEN`.

4. **Move the passwords to the Keychain.** The container has them as `EB_MCP_ACCOUNT_<id>_USERNAME` and `_PASSWORD` in its environment. Write those to a file only you can read, import them, and remove the file. `<service>` is the name `docker compose -f ~/.eb-mcp/compose.yaml ps --services` gives.

   ```sh
   (umask 077; docker compose -f ~/.eb-mcp/compose.yaml exec -T <service> env | grep '^EB_MCP_ACCOUNT_' > ~/.eb-mcp/accounts.env)
   EB_MCP_DATA="$HOME/.eb-mcp/data" ~/.local/bin/eb-mcp-server account import --env-file ~/.eb-mcp/accounts.env
   rm -P ~/.eb-mcp/accounts.env
   EB_MCP_DATA="$HOME/.eb-mcp/data" ~/.local/bin/eb-mcp-server account list
   ```

   `account import` names the accounts it moved, and `account list` must say `wachtwoord in de sleutelhanger` for every account. The import rewrites `accounts.json` (the username, and that the password is the server's own); the container keeps working with it, since its environment goes first. Rights are not changed.

5. **Try the program next to the container**, on another port and with a copy of the data, so the container's files are not written by two servers.

   ```sh
   cp -Rp ~/.eb-mcp/data ~/.eb-mcp/data-trial
   rm -rf ~/.eb-mcp/data-trial/proposals   # what waits is for one server to send
   EB_MCP_DATA="$HOME/.eb-mcp/data-trial" EB_MCP_LISTEN=127.0.0.1:47822 ~/.local/bin/eb-mcp-server serve --env-file ~/.eb-mcp/server.env &
   sleep 2
   curl -s http://127.0.0.1:47822/health
   kill %1
   rm -rf ~/.eb-mcp/data-trial
   ```

   The answer must be `{"name":"eb-mcp-server","version":"0.18.0"}` (or the version you installed), and the start line in the terminal must count your accounts and say `akkoord via de client alles`. Stop here when it does not.

6. **Switch.** Stop the container, keeping it for the way back, and turn the service on at the same port and data folder.

   ```sh
   docker compose -f ~/.eb-mcp/compose.yaml stop
   ~/.local/bin/eb-mcp-server service on --env-file ~/.eb-mcp/server.env
   ```

   `service on` must end with `eb-mcp-server 0.18.0 antwoordt op http://127.0.0.1:47821/mcp`. When it says that something else answers there, the container still holds the port.

7. **Check.**

   ```sh
   ~/.local/bin/eb-mcp-server service status
   curl -s http://127.0.0.1:47821/health
   ~/.local/bin/eb-mcp-server account list
   ```

   `service status` must say `draait` and the new version, and end with status 0. Then call the tool `status` through the gateway, and sign one account in with `inloggen`: that proves the token, the account list and a password from the Keychain.

8. **Only then remove the container**, so Docker does not start it again later and take the port: `docker compose -f ~/.eb-mcp/compose.yaml down`. The data folder is on the Mac itself and stays. The script `eb-mcp-account` that called `docker` is no longer needed: `eb-mcp-server account ...` does its work.

**The way back**, at any step before 8: `~/.local/bin/eb-mcp-server service off`, then `docker compose -f ~/.eb-mcp/compose.yaml start`, and check `docker compose -f ~/.eb-mcp/compose.yaml ps`. After step 8 it is `service off` and `docker compose -f ~/.eb-mcp/compose.yaml up -d`. When the account list itself went wrong, put `accounts.json` back from the copy of step 1 first. The passwords in the Keychain can stay: the container does not read them.

**Putting a copy of the data back.** What waits in it was waiting when the copy was made, and may have been carried out since; nothing in the folder says so. So before the server starts on it, with the service off, withdraw all that waits:

```sh
rm -f ~/.eb-mcp/data/proposals/proposal-*.json ~/.eb-mcp/data/proposals/proposal-*.file   # not the .sent files
```

At the start each of those has lapsed. Then look in e-Boekhouden what was changed since the copy was made, before an AI client asks anything again (`docs/APPROVAL.md`).

**An update later**: run `install.sh` again, then `eb-mcp-server service on`.

## Develop

```bash
macos/scripts/build-app.sh
```

[macos/README.md](macos/README.md) says what that needs, how to start the app and its demo, and how to test it. The MCP token lives in a file in the app's config folder that only the user can read: `token.json` in release builds, `dev-token.json` in debug builds. It is not in the Keychain, because the ad-hoc signed app would otherwise ask for the Keychain password at every start after each update, and the bridge reads the same file without a prompt. A release that finds a token from an older version in the Keychain moves it to the file once.

## Checks

Run them one at a time:

```bash
(cd src-tauri && cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace)
macos/scripts/build-rust.sh && (cd macos && swift test)
node --test 'scripts/*.test.mjs' && python3 -m unittest discover -s scripts
```

Agents never sign in to e-Boekhouden or enter passwords. Tests use mocked pages and answers; the real sign-in is tested by hand.

## Releases

A tag `v1.2.3` builds the app (universal, macOS 26 and later) and the server, and publishes a GitHub release with `appcast.xml`. The repository needs the variable `SPARKLE_PUBLIC_KEY` and the secret `SPARKLE_PRIVATE_KEY`, and for the signature of Apple the six secrets that `.github/workflows/release.yml` names.

Keep the private key in 1Password and never rotate it: installed apps trust only this one.

**The release v0.14.2 stays, with its files.** Every release carries the `latest.json` of the last Windows app unchanged, and that file points at the setup of v0.14.2. [.github/last-windows/README.md](.github/last-windows/README.md) says when both may go.
