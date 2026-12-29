# Every state of the Mac app, and where it is drawn

Made by reading the Swift code of every screen on 26 December 2026. A state is something the app itself shows in another way: another part, another sentence, another
colour, another button. The same state with another name, number or date is not one of its own. States that stand in one frame are in one row, with a `;` between them.

Canvas "EB MCP" in Doop. "Held beside the app" and what is not the same on purpose: see `docs/DESIGN.md`.

## Window, bars and messages

| Frame | States |
|---|---|
| Every main screen, such as "Akkoord, wachtrij: gewoon voorstel" | The MCP server runs; the count of what waits in the sidebar |
| "Accounts: verlopen, mislukt, ..." and three others with "server uit" | The MCP server is off, with its reason |
| "Alle balken boven een scherm en de meldingen van macOS" | Bar: EB MCP is quitting; bar: the server is off; bar: the list of accounts was damaged; bar: the first week of keeping; bar: an update signed the accounts out, all of them; the only one there is; some of them; bar: something waits; bar: export saved; bar: export failed; bar: answers given or skipped; bar: an answer failed; bar: clearing failed; message at the top right; "en N meer" under the messages; notification of macOS for one change; notification of macOS for more |
| "Alle vragen van de Mac-app" | Quitting while something runs or waits; an update while a call runs; the restart for an update fails; EB MCP cannot start; clearing Geschiedenis; clearing Verzoeken; keeping shorter; a new token; unlinking; linking failed; a new token failed; unlinking failed |
| "Vragen, meldingen en kleine standen die nergens anders staan" | Reading the token failed; copying the settings failed (both only in the demo now: the core always has the token); an update while nobody is signed in; bar: Toon in Finder failed; keeping Verzoeken shorter; linking failed after the file was written |
| "De menu's van de Mac-app die van EB MCP zelf zijn" | The menus of EB MCP itself |
| "Over EB MCP, het venster van macOS" | Over EB MCP |

## Dashboard

| Frame | States |
|---|---|
| "Alle lege schermen en filters zonder resultaat" | Nothing was ever counted |
| "Dashboard: vandaag" | Today, by the hour |
| "Dashboard: een endpoint faalt vaak, tellen begon later, server uit" | An endpoint that fails often; counting began later than the period; the tile of errors in red |
| "Dashboard: 7 dagen, tot onderaan, met Statuscodes" | Seven days, by the day; the table of endpoints; Statuscodes |
| "Dashboard in het kleinste venster" | The cards below each other |
| "Dashboard, de overige standen" | The last hour, with the brake; a bar that is pointed at; a period without calls; Alles |
| "Vragen, meldingen en kleine standen die nergens anders staan" | Nothing was counted per period yet |

## Accounts and signing in

| Frame | States |
|---|---|
| "Accounts: lijst" | Signed in; not signed in; Boekt met akkoord; Boekt zelf; Beperkt met akkoord; no right to book, without a chip |
| "Accounts: verlopen, mislukt, bezig, in de rij en onbekend; server uit" | Session ended; sign-in failed; signing in; waiting for its turn; an account without an administration yet; a sign-in that did not start, as a bar |
| "Accounts: leeg" | No accounts |
| "Vragen, meldingen en kleine standen die nergens anders staan" | Verwijdert zelf; the diagnosis copied |
| "Bijgewerkt: na een update zijn alle accounts uitgelogd" | The banner after an update, above accounts that are all signed out |
| "Accounts in het kleinste venster" | The password below the administration, the right below the name |
| "Accounts, de overige standen van de lijst en het formulier" | Never signed in; stays signed in; Boekt en verwijdert zelf; the card Sessies with Blijf ingelogd on; Alles inloggen runs; Alles inloggen off; the menu of a row; the password shown; a reference typed by hand; a reference that was typed by hand before; Vrij boeken chosen; the head with an ended session; the head before the first sign-in, with its explanation; saving; removing |
| "Account verwijderen: vraag, en als het niet lukt" | The question; removing failed |
| "Account bewerken: 1Password, ingelogd" | An item of 1Password chosen; Alles met akkoord chosen; the head while signed in, with what a change means for the session |
| "Account bewerken: sleutelhanger, eigen instelling, verwijdert zelf" | The keychain with a password that is kept; a setting of one's own; the warning of removing without a yes; the head while signed out |
| "Account toevoegen: leeg formulier, en opslaan lukt niet" | The empty form; Alleen lezen chosen; saving failed |
| "Kiezen uit 1Password: lijst, ..." | The list in two groups; nothing found; 1Password asks for permission; locked; the program of 1Password is missing |
| "Inloggen: bezig" | Signing in |
| "Inloggen: wacht op zijn beurt" | Waiting until another sign-in is done |
| "Inloggen: code gevraagd, met fout" | The code asked; a code that is not right |
| "Inloggen: gelukt" | Signed in |
| "Inloggen: mislukt, met details open" | Failed; the diagnosis open |
| "Inloggen: onbekende uitkomst" | The outcome is not known |
| "Inloggen en kiezen uit 1Password, de overige standen" | The code is being sent; failed at the code; cancelled somewhere else; the diagnosis before there is one; no login in 1Password at all; none that belongs to e-Boekhouden; another error of 1Password |

## Akkoord: the queue

| Frame | States |
|---|---|
| "Akkoord, wachtrij: gewoon voorstel" | A plain change |
| "Akkoord, wachtrij: veranderd en niet terug te draaien" | A change that cannot be undone; the warning that something changed since |
| "Akkoord, wachtrij: afschrift inlezen" | A statement |
| "Akkoord, wachtrij: bestand gewijzigd sinds het voorstel" | A file with its preview; the file changed since; a chosen row while the list has the focus |
| "Akkoord, bestand bij een voorstel: ..." | The preview loads; an image; no preview of this kind; the preview fails; the file is gone after Openen; the change waits no longer |
| "Akkoord, wachtrij: terugsturen naar de AI-client" | The box Terug naar, Goedkeuren and Alles goedkeuren off |
| Not drawn, pictured as `approvals-remark-low` | The same in the smallest window, after the proposal became another version while the remark was written |
| "Akkoord, wachtrij: niets wacht" | Nothing waits |
| "Akkoord in het kleinste venster: voorstel, en terugsturen" | The answers below each other; the box in a small window |
| "Akkoord in het kleinste venster met drie meldingen" | The low box, its buttons in sight |
| "Akkoord, wachtrij, de overige standen" | The account is not signed in, in the list; the same in the change; exporting; Alles weigeren runs; approving; refusing; sending back |
| "Alles goedkeuren: met een waarschuwing en iets dat niet terug kan; en een gewone" | Mixed, with a warning; accounts that are not signed in; changes that came in meanwhile; a plain batch |
| "Akkoord, wachtrij, de overige standen" (Alles goedkeuren) | Only a warning; more than eight, while it runs; all of them cannot be undone |

## Akkoord: the statement sheet

| Frame | States |
|---|---|
| "Afschrift controleren: regels" | The lines, one left out by a rule of the AI client |
| "Afschrift controleren in het kleinste venster" | The narrow sheet; the box Terug naar in it |
| "Afschrift controleren: terugsturen naar de AI-client, ..." | The box Terug naar in the wide sheet, Inlezen off |
| Not drawn, pictured as `approvals-changed` and `approvals-changing` | The proposal became another version while the sheet was open: the line above the answers, and those dim at first |
| Not drawn, pictured as `approvals-remark` | The same with a remark in the box, that says it itself |
| "Afschrift controleren, Regel toevoegen: ..." | A new rule, empty; with a text; by date; by column; by amount; pairs that cancel out |
| "Vragen, meldingen en kleine standen die nergens anders staan" | A new rule that finds nothing; Bedrag bij and Bedrag af, with nothing to fill in |
| "Alle lege schermen en filters zonder resultaat" | No line for this choice |
| "Afschrift controleren, de overige standen" | Unticked by hand; ticked by hand; a line that cannot be read; lines the new rule would leave out; more lines than are shown; only what is left out, with a search; an edit or an answer failed; nothing goes along; reading in; a rule that is off; a rule of the user; no rules; the explanation with empty lines in the file; loading; loading failed; choosing a date; a date that was chosen |

## Akkoord: Geschiedenis

| Frame | States |
|---|---|
| "Akkoord, geschiedenis: elke uitkomst, onbekende uitkomst open" | A row of each outcome: waits, runs, done, partly done, failed, not known, refused, lapsed, withdrawn, sent back, without a yes; an unknown outcome with its question |
| "Akkoord, geschiedenis, details: technisch, inhoud opgeruimd, wacht nog" | Technisch; cleaned up; waits, with the way to the queue |
| "Akkoord, geschiedenis, details: de kop bij elke andere uitkomst, ..." | Runs; partly done; failed; looked after; reporting that failed; sent back, with the remark; refused; withdrawn; lapsed; lapsed while it ran; without a yes; Technisch loads; Technisch fails |
| "Vragen, meldingen en kleine standen die nergens anders staan" | The JSON copied |
| "Alle lege schermen en filters zonder resultaat" | No changes yet; nothing for this search or status |

## Verzoeken

| Frame | States |
|---|---|
| "Verzoeken: lijst" | Calls that went well, failed and wait; the three phases; Live |
| "Verzoeken: aanroep open die op akkoord wacht, andere aanroep uitgeklapt" | A call that waits, opened; a call with its calls to e-Boekhouden below it; its time line; its calls as bars |
| "Verzoeken, details: ..." | A call that failed; a call to e-Boekhouden with what is hidden; an answer that was shortened; done after a yes |
| "Verzoeken in het kleinste venster" | The filters on two lines beside an open call |
| "Verzoeken, de overige standen" | Paused, with what came since; only errors; refused, in the list; an error of e-Boekhouden, in the list; not sent, in the list; a call that runs; an error of e-Boekhouden, opened; not sent, opened, with an empty value; refused with Alles weigeren; lapsed; withdrawn; approved and still running; approved and failed |
| "Alle lege schermen en filters zonder resultaat" | No calls yet; nothing for this search or filter |

## Koppelen

| Frame | States |
|---|---|
| "Koppelen: server uit, client gekoppeld, oud token, kapot bestand, niet gekoppeld" | The card while the server is off; linked; linked with an old token; a file that cannot be read; not linked |
| "Koppelen: server actief, token getoond, net gekoppeld met Claude Code" | The token shown; just linked, with what to do now |
| "Koppelen, wat er wordt geschreven: ..." | A file with other servers; the token cannot be read; the file of Codex; a new file, while it is written |
| "Koppelen in het kleinste venster" | The cards two beside each other |
| "Koppelen, de overige standen" | Copied; nobody may book, Alleen lezen; the settings for another client copied; its own line replaced; the old name eb-mcp; the token shown in the sheet; the explanation of the token |

## Instellingen and the menu bar

| Frame | States |
|---|---|
| "Instellingen, helemaal uitgerold" | Everything as it comes; no sign-ins yet; waiting in the call off; what goes for the first time |
| "Instellingen: fouten bij opslaan, meldingen uit in macOS, aanmeldingen in Diagnose" | Saving failed; macOS holds back the notifications; a sign-in that runs, worked, failed, was cancelled or ended in an unknown error |
| "Instellingen en menubalkpaneel, de overige standen" | Blijf ingelogd on, with its explanation; macOS has to allow opening at login; turning that on failed; turning it off failed; the panel asks for a code; a sign-in in the panel failed; one that worked; Alles uitloggen; quitting |
| "Menubalkpaneel: ingelogd, er wacht iets" | Signed in; something waits |
| "Menubalkpaneel: verlopen, inloggen loopt, fout; server uit" | Session ended; signing in, with its steps; an error below an account; nobody signed in; the server is off |
| "Menubalkpaneel: nog geen accounts" | No accounts |
| "App-icoon: vijf voorstellen", light and dark | The sign in the menu bar: signed out; signed in; signing in; a call runs; something needs attention; an update waits; stopped; the count of what waits beside it. (The boards also show "Server start nog": that was a proposal, the app has no such sign) |

## Not drawn, and why

| States | Why |
|---|---|
| Accounts with one account, without Alles inloggen; Verzoeken without the three phases, when no call waited | A screen that is drawn, with one part less |
| The lines of the statement sheet, dimmed while a change is saved | It lasts a moment |
| The three windows of Sparkle: an update is there, it loads, it is ready | They are of Sparkle. EB MCP only gives them the text of the release |
| The choosing window of macOS for a file, and its question for permission for notifications | They are of macOS |
| An open list of choices, a menu for copying text, the grey text that shows when the pointer rests somewhere | macOS draws them, with words that stand in a drawing already |
| The explanation behind each question mark | One look, drawn four times. The words are in the code |
| The word "Demo" in the panel, and the windows of `--show-panel` | Only for whoever builds EB MCP |
| The failed sign-in that is not in the list any more, and a name longer than the row | The same state with other words. `--scene long` shows the long ones |
