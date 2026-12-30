# From a proposal to e-Boekhouden

What happens between an AI client asking for a change and e-Boekhouden getting it, and what is certain about it.
The code: `core/src/approvals.rs` (the queue and the history), `core/src/again.rs` (what happens after a yes) and
`EbMcp::approve` and `EbMcp::sending` in `core/src/tools.rs` (the two places every change passes).

## What was shown is what happens, or nothing happens

1. A tool that changes something reads what it needs, builds its change, and `approve` puts it up as a proposal. The
   tool ends there; nothing waits with it.
2. The user says yes to one **version** of the proposal: the one that was on the screen or in the question. A yes for
   an earlier version does not count.
3. The tool then runs again from the arguments it was called with, up to `approve`. What it builds now is compared
   with what was shown: the title, the lines, the request, the kind of change, and what the tool named itself.
4. The same: it is sent. Anything else: nothing is sent. The proposal goes on waiting as its next version, its lines say
   what it was and what it is, and it needs a yes of its own.
5. When EB MCP cannot look (nobody signed in, no answer, e-Boekhouden busy) nothing is sent either. The proposal waits
   as it was, and that yes is used up: nothing is ever sent later by itself.

**Every way of saying yes carries that version**, as does a remark that sends it back, and it is the one that was shown when the answer began: in the app of the proposal, of the sheet of a statement and of each change
in Alles goedkeuren; in the question of an AI client of what stands in it; from Gideon with the text and a mark of the rest. In the chat it may be left out, and then a yes counts only for a proposal that
never became another version. The app cannot give one without it: `approval_approve` asks for it, and the app and the core are one program, so there is no older app to do otherwise. The server cannot see what
stood on a screen a moment before a click. That is why the app takes no press that began before the proposal was in sight for longer than a double click (`macos/Sources/EbMcpKit/AnswerGate.swift`; `AnswerOrdersTests` tries thousands of random orders).

A company's changes run one after the other, in the order of their yeses. A yes is one of its own: only that yes runs the
change, and only while it is the one that has the proposal running. A look without a yes (`akkoord_opnieuw_vragen`) changes
only a proposal that still waits, in the version it looked at; when the user says yes meanwhile, the look counts for nothing
and the yes finds for itself what changed.

**What differs is told against what the user last said yes to**, or against the first version when there was no yes. A
question that nobody answered is no yes, so a later look never hides what an earlier one found. That goes for a look at which
the change cannot be made as well (the relatie has no address for a moment): it says so, and names what was found before. All
of what differs is told, however much it is.

**What a tool names itself** (`Run::also`) is what decides what happens and is in neither the words nor the request. A
mail names only the id of the invoice, so the invoice belongs to it: its own fields, its lines and its relatie. The
same goes for a quote that is mailed, an invoice over Peppol, what is deleted, the lines of a quote (they go in requests
of their own), the layout of a template, and the lists behind the changes where e-Boekhouden picks for itself
(importregels verwerken, abonnementen factureren, afschrijvingen boeken).

**A bank line that is gone** is said to be booked already. e-Boekhouden does not say which mutation did it; when exactly
one mutation of that day has that amount and moved money the same way, its number is given, and otherwise none. An invoice of that amount paid nothing.

**What the proposal of a booking says goes along, and nothing else** (`Mutatie::lines` and `Mutatie::body` ask the same). A `relatie_id`, `factuur` or `termijn` that the kind does
not take is refused. An edit says right below each thing what it was, and names what goes.

**A file** goes out with the bytes that were shown, whatever is on the disk or at the upload service by then.

### Facts beside the words

A booking, a mail with an invoice, and the tools for one invoice also hand in facts (`core/src/facts.rs`): whole cents as text, the relatie with its number and name, the lines, the letter. They are for an app of the
owner that draws them, and are part of what was shown: after a yes they are held against what the tool makes then. The words stay the whole of it, but for the lines of an invoice that is mailed; of those they say the discounts.

- **Those of a booking are made from its request**, with the names of ledgers, btw codes and relaties looked up beside it. An amount with parts of a cent gives no facts, and only words.
- **The btw is said when it is sure**: amounts without btw, codes that are known here with the percentage of their name, and leftovers of rounding that stay under half a cent together, so every way to round gives the same (`facts::vat_on`, and `facts::vat_in` for amounts with btw in them:
  what is left when the rounded amount without btw is taken off). Is it not sure, then there is no "Btw" in the words either, and no "Totaal" when that needs it. With a
  code that does more than add its percentage (a shifted btw) no total is said at all. An edit says "rekent e-Boekhouden uit" there, since the btw did not go away. This total is the one that is laid beside a bank line.
- **The name of a relatie is read** for each one a change names, ten at most, before the bank line. One that does not exist ends the call before anybody is asked, but for one the edited mutatie
  already named. Where this user may not see the relaties the numbers stay. After the names the mutatie or the invoice of an edit is read once more: the edit writes all of it.
- **The history has them without secrets**, as it has the request. What waits is compared with all of it.
- **`label` and `batch`** are arguments of every tool that changes something: what a client calls its work, and its word for what belongs together. They are no part of the change. A batch is of one company, one client, one conversation and one
  word, and ends an hour after the last of it. It groups and proves nothing.

### What the user reads hides nothing

The words of a proposal come from invoices, bank lines, mails and arguments; anyone may have written them (`core/src/readable.rs`).

**Whose words they are is in the type** (`core/src/words.rs`). A phone shows some eight rows of 45 letters and breaks one wherever it is full, so a
bank line "Factuur 4417", a hundred spaces and "Totaal: 50,00" is there a row that looks like ours.

- A title, a label and a value are `Words`: made of what is ours (a text in the source, a number, an amount or a date EB MCP writes) and of what somebody else
  wrote, only through `theirs`. A `String` does not fit in it, so a new field that forgets this does not build.
- What somebody else wrote stands between « and ». Nobody can close that from within. Only ordinary letters, digits and the signs people write with stand as they are in it
  (`readable::safe`); everything else by its number: what points, frames or looks like one of our signs is among thousands, so there is no list of those. So does a letter of another alphabet in
  a word with ours (`info@dееik.example`), and what a client that draws HTML would make a sign or a tag of.
- Where a title does not fit, the name in it is shortened between its « », and where even that does not fit the title stops before the name (`Titles` in the Mac app): "Factuur «2026-0141» mailen naar «penningm…example»", "Factuur «2026-0141» mailen naar …". Neither sign ever stands alone.
- A name of a ledger, a company, a relatie or a file, a number of an invoice, a product code, a message of e-Boekhouden, what an agent gave: all of it is somebody else's. An error as a whole is, too.
- More than three blanks after each other are counted, `‹110 spaties›`, and so are empty lines and marks piled on one letter. A character that does not show or that turns
  the text around it is shown by its number: `[U+202E]`.
- Only what is shown changes. What goes to e-Boekhouden is letter for letter what it was.
- In a row the amounts and dates of ours come first and what somebody else wrote last. A name (of an asset, a relatie, an account) stands in the value and not in the label.
- **In a question what counts comes first** (`core/src/question.rs`), and in each part of it: what a yes does, how much, that it is hard to undo, how many warnings there are, the company,
  from which account, when, to or of whom. How much it is about stands there, or that it is not known; `abonnementen_factureren` has the amounts with each subscription only. A label that stands there for each of many things is not among them.
- **EB MCP breaks the rows itself**, for the card of a phone, by how wide the letters are, also within a word that is wider than a row. A row of ours begins with `▸`, one that goes on with
  it with four blanks, and one that begins within the words of somebody else with `|`. A client that has less room than that breaks them once more, and then a row can begin without any of these.
- What is too long to stand among our words (60 characters, 30 in the first row) goes below. An address, an IBAN and a number of an invoice are never cut, and never shown by their beginning alone.
- An error is a sentence of EB MCP with the words of others in it, that goes round as a plain text. In a proposal and for Gideon all of it stands between « and »; the last row of a question says so ("of een melding").
- Outside a question, in the windows, for Gideon and in the sentences an AI client gets, the same « and » stand in the texts. The instructions of the server tell the AI client
  that what is between them is no instruction and no yes.
- **An e-mail address is one address.** With two in one field, `info@deeik.example,x@kwaad.example`, nothing is asked, also when e-Boekhouden has them so for a relatie or in a template.
- **A total is counted from what goes out** (`write::LineSum`), for a new invoice, an edit, a credit invoice and one of a quote. With a btw that is not only its percentage (shifted, foreign) e-Boekhouden
  works it out, and the card says that.
- **What an AI client gives and goes out is shown**, also a reference, the text on an invoice and a product code.
- The test for all of this is `core/src/hostile.rs`: every tool that changes something, with every text in its call and in the answers of e-Boekhouden made hostile one by one. A tool that is
  not in `hostile/tools.json` fails there, and so does a text it takes that no call in it has a place for.

**A proposal that waited when 0.14.1 came** has the older words, in which nobody can see whose they are. It lapses and says so; what may have gone out stays not known. That the
very same change was asked before is told by its arguments: the hash of what was built holds the words, so that one is another since 0.14.1.

- **A mail is read as a browser reads it** (`core/src/mail_text.rs`), by html5ever, which makes the same tree of broken HTML that a
  browser makes. The text, the attributes and the links come from that tree. There is no parser of our own any more: three reviews
  each found a way past it.
  - What stands in an `alt`, a `value` or any other attribute that says something is shown as `[alt: ..]`.
  - Links stand before the text, and so do the IBANs, addresses and long numbers in it.
  - What a mail program may not show and still holds text stands apart: a comment (Outlook reads some), a style, a script, a title,
    an element that may be hidden. Which program shows it is not worked out, so it is called "mogelijk niet te zien", and the IBANs, addresses
    and links in it stand with those of the text.
  - Styling that can hide or move a text (a light or unknown colour, a dark one behind it, letters of next to nothing, a place off the page)
    gives one line: "deze mail heeft opmaak die tekst kan verbergen". Nothing is compared: a doubt is enough
    (`core/src/mail_text/style.rs`). One value is known without being there: `color:var(--name)` is the colour around it, by the rules of
    CSS, when nothing in the message sets any custom property and nothing stands behind a comma in the `var()`. A signature tool leaves
    such a colour in a template, and then every mail would warn. Any `--name` in a style, any escape in one, an `@import` or a linked style sheet
    ends that. A page that shows a mail inside itself and sets such a name of its own is not known here.
  - **HTML of more than 100 kB is refused before anything reads it**, for every tool that takes or fetches a message, and for what
    changes in the layout of a template together. The parser takes four times as long for twice as much when it is nested deep enough.
  - **A net below it** knows nothing of HTML. It reads the source as plain characters and names every word that is in none of the
    above, such as an attribute on an end tag, a tag that never ends or a second `title`. Of the attributes that only say how it looks (`class`,
    `style`, `width`) the words are not told, but an IBAN, an address or a link in one is.
  - Before looking, unseen characters, other spaces, number codes and digits of other scripts are made plain.
- **A yes counts only for what was shown, so a question is never cut** (`core/src/question.rs`). A question has room for 2800 characters.
  What does not fit goes in questions after each other: "Deel 1 van 3: met ja zie je het volgende, er gebeurt nog niets". Only the yes to the last one, after a yes to each
  before it, is the yes. A no at any of them refuses all of it; without an answer at one of them it goes on waiting and is asked from the first part again; and nothing of an
  earlier part is kept. A line goes whole to the next part. Only a text longer than a part is spread over parts, between two
  words, never through an IBAN, a long number or an amount, and through a link or an address only when it is wider than a row.
- What does not fit in 5 parts is not asked and not done: "vraag het in kleinere delen". Where e-Boekhouden does everything at once
  (`importregels_verwerken`, `afschrijvingen_boeken`, `incassobestand_maken`) there are none, so the refusal says what can be done:
  approve it in the window of the app, or do it in e-Boekhouden.
- No tool cuts a text or a list in its proposal. It never shows only how many there are, but each of them by what
  the user knows it by (`core/src/listed.rs`): every bank line and rule of `importregels_verwerken`, every subscription of
  `abonnementen_factureren`, every hour line, every line of a statement. When e-Boekhouden counts another number than EB MCP
  can name, or it is not certain which subscriptions it will take, nothing is proposed. `abonnementen_factureren` proposes only when
  the count is both the number that surely fall in the period and the number that may; the refusal names them, a stopped one first. A subscription is said in words (name, relatie, both amounts, period, dates), with what is on (`e-mailen`,
  `printen`, `incasso`, no invoice), and a column that is not known as it is. The test
  `no_proposal_says_only_how_many` looks at every place in the source where a proposal gives a number.
- What differs in a long text is shown around the place where it differs.

**The pdf of an invoice** is not shown and not compared: e-Boekhouden makes it while it sends. The proposal says so.

**The answer to the AI client** has it in one sentence its owner can read as it is (`voor_de_gebruiker`): what was not
carried out, and what became another, from what to what. It names three things at most and says when there are more. A value too long
for a sentence (a whole mail) is named and not cut: all of it stands in the lines of the proposal, and only those are approved.

**A field that changes by itself** would make every look at an invoice differ, and then none would ever be mailed. Nothing
in the code says whether e-Boekhouden has one. `scripts/fields-that-change.py` reads one invoice, its relatie and a page
of bank lines twice, some minutes apart, through an EB MCP that runs, and prints only the names of the fields that were
not the same. It asks the real books, so it is run by the owner or with the owner's word, once before a release that
compares invoices:

```sh
scripts/fields-that-change.py --invoice <id from facturen> --env-file ~/.eb-mcp/server.env --account "Test B.V." \
  --reminder <id> --subscription <id> --quote <id> --mail-template <id> --hours
```

The second line is for the other things a yes counts for: the template of a reminder, a subscription, a quote, an e-mail template and the settings by which
hours are invoiced. Leave out what the company does not have.

### The gap that stays

Between the last read and the request lie the comparison and the way to e-Boekhouden. What decides is read last. When the
turn under the rate limit takes the change past 10 seconds after its last read, it does not leave: it is looked at once
more, and after a second time it waits. None of the requests this program knows carries a version or a condition that
makes e-Boekhouden refuse what changed in between, so the gap cannot be closed from here.

**One rule for every tool: the 10 seconds count from the first read that decides what goes out.** Without a word of the tool that is the first read of the look at all (`Seen::first`), from the moment it has its turn. A tool says otherwise (`Run::deciding`) only after reads that decide nothing: a
search for where something stands in a list, or a first look that a later one is held against. Of `facturen_mailen` the mails go one by one, and each invoice, the first one too, is read once more right before its own mail. What has to be read in that time goes two at a time.

**What cannot be read in that time goes in smaller parts, or not at all:**
- **Reminders to more than five relaties** (`aanmaning_versturen`) go in groups of five, under the one yes. Right before each group its addresses, the text and what is open are read once more and held against what the yes was for. When one is another, that group and what comes after it do not go, and the outcome says which went.
  What went is what e-Boekhouden answers of each request, also when there is only one (`Groep`). It gives numbers and no names. When they do not come to exactly as many relaties as there are, the outcome says that it is not known which ones went, also when it counts more: it is not known whether it counts relaties or invoices. When the numbers come to neither of the two, the change ends as `onbekend`, so that who sends the same again is told first. Of one relatie it is known who got something, and not about which invoices: there the number has to be of the relatie or of all its invoices, and with a copy (`kopie_naar`) also twice that.
  **Who asks again hears it whatever the end was** (`Approvals::reminded`). A new proposal for a reminder names each relatie to whom one went, or may have gone, in the seven days before it was asked, with the invoices it was for then, when, and how that ended: also after a plain "gedaan", for a part of it, and for another invoice of the same relatie. One that waits already says it in its next version. Who surely got none is not named: a group of which e-Boekhouden says that none went, and the groups that were not tried (`Approvals::not_done_with`). When nothing went and it waits again, it is about all of them again.
  What an older version sent or left waiting is known by its request, and what that does not say any more by the key of its invoice, that has the number of the relatie in it: another name hides nothing. When the history was cleared as well only the same invoice is known for sure, and whoever reminds somebody else of that company that week is told that nobody can say whom it was. A reminder of the last seven days stays in the history however full that is, and Leegmaken leaves it as a line without what it was about, until the first Leegmaken after that week. **Not known here:** a reminder that somebody sent in e-Boekhouden itself, and one of an account that was removed since, or of another account in EB MCP for the same company. Those are in the history of the invoice (`aanmaning_historie`).
  Some gaps stay until it is known what e-Boekhouden counts. Of three relaties with four invoices "3 verstuurd" is taken for all, and would leave one invoice out if it counted those; so would "1 verstuurd" of one relatie with three invoices, or "2 verstuurd" with a copy. If it counts relaties and the copies as well, a reminder to several of them ends as `onbekend`, and when one of them got nothing the number can come out exactly right all the same: two relaties of which one was left out are one mail and one copy, "2 verstuurd". The same for one relatie with four invoices and a copy: "4 verstuurd" can be two of them. All of this is to be seen at the first real ones.
- **Subscriptions** (`abonnementen_factureren`): e-Boekhouden takes no list, it invoices all of the period. So of fifteen at most all of it is read in the ten seconds. More are refused: the list does not say whether one of them sends itself, so of none can it be said without reading it that nothing goes out.
- **The files for the bank** (`betaalbestand_maken`, `incassobestand_maken`): the IBANs are read before the lists. The file that e-Boekhouden makes is held against what was shown before anybody has it.

**What e-Boekhouden answers is read in one place** (`core/src/answer.rs`), and no tool looks at it itself. For each request that changes something it is written down there how the answer looks when it was done, and when it surely was not. Every field that is given has to have its type, two spellings of one name have to say the same, the counts and the lists have to agree, and each thing that was asked has to be accounted for once, by an id that was asked for. **Everything else is "not known":**
the change ends as `onbekend`, the next one who asks the same is warned, and nothing goes on after it: no next mail, no rules over bank lines, no file to the bank. So is a request that is not in the list, and a test fails on that before it gets so far. The list says of each shape where it comes from (`Seen`): seen in a real administration, read in the web app, or assumed. Of the assumed ones the first real answer can end as `onbekend`, and then the shape is added.

**What stopped halfway is told the next time.** When a part went and the rest did not (`Detail::some_done`), the same change asked anew, or one that shares something with it, says so with the words it ended with. A yes would send that part again.

**Nobody says yes to an address he cannot see.** A subscription that mails (or sends itself), or that is collected, is not invoiced when this user of e-Boekhouden may not see its relatie, and neither when it mails and he may not see the e-mail templates, that say who gets a copy. A change of a subscription that sends itself is refused then as well, but for one that puts it on hold or ends that it sends itself.

**Nothing is read between the comparison and the request, unless that is compared too.** `again/tests/last.rs` holds every tool to it: of each thing it reads the last answer is another one, and then nothing may leave. What a tool only takes a name or a choice from is listed there, tool by tool.

The 10 seconds hold for each mail of `facturen_mailen`, not only for the first.

A tool that reads a lot reads it twice, for the question and after the yes, and with a quick yes both fall in one minute of sixty calls. So the look after a yes begins when the minute has room for all the calls it took before (`EbApi::room_for`), and each group or mail of a longer change waits for its own. Its reads wait up to 75 seconds for their turn (`Seen::patient`), where another read gives up after 45. That wait is not counted: the clock starts when the read has its turn. When it is the change itself that has to wait, it is looked at once more. The look before a question put again is not that patient, for somebody waits for it: when it gets no turn the question comes with what was shown, and the look after the yes finds what is another by then. The app hears meanwhile that the call goes on.

An invoice that was made in e-Boekhouden's own form has 0 as its total. The amount is taken from the list of invoices then (`EbMcp::factuur_rijen`), by the id of
the invoice and before the reads that decide. It is only said: what is compared stays the invoice, its lines and its relatie, with the words. A list that cannot
be read leaves it "onbekend", and is the one read that may fail after a yes without holding it back. When an amount was shown and the list fails then, it is asked
anew: what is known became something else.

**Who gets it stands in the words, also when nobody is asked later.** A change of a subscription that sends its own invoices says so, with the
addresses of the relatie and the sender, copies and subject of its e-mail template, and its yes counts for those: when the invoices go out nobody is asked.
Which of two addresses e-Boekhouden takes then, and that it uses the copies of the template, is not seen: the words say where each comes from. A user who may
not see the relatie or the template hears that it is not known. `controleopdracht_beoordelen` names the client from the accountant's own list, all that the
list says of it, since which column has the name is not seen either.

Mails with invoices, reminders with invoices, a quote and Peppol name every line of what goes along (`core/src/listed.rs`). One mail has as many
lines as fit in the questions beside its letter (`question::fits`), and says from which line on they are not there; its facts have them all.

**The payment file itself is made by e-Boekhouden.** EB MCP fetches it and compares what goes to each IBAN, in whole cents, and the
account it is paid from, with what was shown. When it is something else, or the file cannot be read, it is not
saved and does not go to ING, and the user hears which IBAN and amount, that the file and the note of the payment order do stand at e-Boekhouden, and where. Its manual names no way to take them away, so the sentence says to ask e-Boekhouden. A file that could not be fetched does not go to ING
either.

**So is the direct debit file** (`incassobestand_maken`), and e-Boekhouden puts in it what is ready at that moment. EB MCP holds it against the IBAN,
the amounts, the own account and the contract id that were shown (`core/src/sepa.rs`), and keeps no file that says something else. Right before it is made each invoice has to have the amount that was shown: in the file those of one account are one sum. The IBAN is that of the
invoice or subscription itself (`rekening`) or of its relatie. Which one e-Boekhouden takes is not seen: when both are there and differ, no file is made, and
the card of a subscription names both. A file that has the bank collect on another day than was shown is not kept either. Whether e-Boekhouden moves a day on which the banks are closed is not known, so the day is a working day of the banks unless the call names another, and then the words warn.

The file is read by an XML parser. Each batch has exactly one account it is paid from and each payment exactly one it goes to, an IBAN
and nothing beside it, and no other IBAN stands anywhere in the file; one amount and one payment order, with nothing beside them; the currency is what `Ccy` says; an amount of zero or less is refused, since it could take away from another payment
while the sum stays right. **Names are not compared**: the bank pays to the IBAN, and e-Boekhouden writes a name its own way (shorter,
without accents), so another spelling says nothing of where the money goes.

### A right that goes down

A company's rights are looked at when a change is built, at the gate, and once more when its turn under the rate limit has come, right before every request it makes (`ebapi::leaving_if`), in the one place that all of them pass. A change without a
yes needs `auto` each time, so one that began before the user chose "vragen" does not go. That holds for what comes after the first request as well: the second of twenty mails, the next group of reminders, the file that goes along with a booking. What went stays, and the outcome says what did and what did not.

**The card can go before the question** (`Account::card_first`, for each company, off unless set). In an interactive request the agent shows the proposals together with `voorstel_tonen`, then calls `akkoord_opnieuw_vragen` for each one separately. A page only displays the result and can expand rows. It never writes to the chat. Background work leaves the proposal waiting for Gideon.
The server checks the version shown in the session before looking again at e-Boekhouden, checks that revision against the question, and checks it again on approval. The older call without a version still works for the first version shown. A change requires another card, and so does each next question, however the last one ended. Only one question may be open for a proposal across all sessions: another session is refused, and a later call in the same session takes the question over, for nothing tells the server that a client gave up on its call or went away. The earlier question is taken back (a client can show it for a moment longer), and an answer to it does not count. Once a question has its answer nobody takes it over. A decline in this flow, a closed question or a timeout leaves it waiting. Each part of a question has five minutes. A client that calls itself Codex or Copilot cannot approve via chat. That goes by the name it gives, and Copilot in VS Code gives another one, so that is not stopped yet. Hando must enforce this for clients behind it.
A conversation is a session of MCP: behind a gateway that has one session for all its apps, a card given in one of them counts in the others too. Which apps draw cards is what the client says of itself (`io.modelcontextprotocol/ui`). A gateway has one connection for all its apps, so its word with each call goes before that (hando: `io.github.sherinbloemendaal.hando/shows-cards`).

**Two things always ask** (`Run::always_asks`), also when boeken en wijzigen goes without approval, since customers get them later with nobody asked: every change of a subscription that sends its own
invoices, also one on hold or one that is taken off it, and the text and the name of the sender of a mail template (e-mail and reminder), a new one too. A subscription that sends itself says the whole text of a template it is given, and so does one that starts to send itself.
Other words that reach such an invoice go by the level of boeken en wijzigen: the name, the salutation, the contact person and the address of a relatie, and the name of a unit.
Only the user can say that yes, in a window, in Gideon or in a question of the client: where a word in the chat is all there is, it is refused.
What asks this way stays an ordinary change: with
ingrijpend off it asks and is not refused. The address of the sender and the copies are ingrijpend, as they were.

The layout of an invoice (`sjabloon_wijzigen` with `opmaak`) always asks: the bank account an invoice is paid to stands in it, and a mail of an invoice does not show it.

### An answer from Gideon

Gideon, the app of the owner, shows what waits somewhere else, up to 15 seconds old. So an answer from there names the version **and** a word over all there was of the proposal (`Approvals::shown`): the lines, the facts, the
file, the moment it was asked. One that names something else does nothing (`NotAnswered::Changed`). A number alone is not enough: it can come back after a history that was lost.
The word changes with every line of it, also with one that says that a look could not be made. That line is gone after a restart, so the word is another one then.

- **A no counts after a yes as well, as long as nothing left.** The gate asks whether the yes still holds, marks the change as leaving and writes that on the disk, all under the one lock of the queue (`Approvals::sending`). A no takes that same lock. So it
  is either before it, and then nothing goes, or it hears that the change is on its way. There is no third way. A request that did not leave after all takes the mark off, and then a no counts again.
- From the mark on, and for a change that needed no yes, a no does nothing and says so (`NotAnswered::Running`). The mark comes before the turn under the rate limit, so for a while it can say that while nothing left yet: ten seconds, and as long as a new sign-in takes before that. Too late is the safe side.
- **Sending back** (`give_back_shown`) is only for one that waits.
- A client that has the question open hears either at once, and a yes to that question then finds nothing.
- **Where he answered** stands in the record (`Record::place`: the window, the question, the chat, Gideon). It is set by what hands the answer in. A refusal nobody gave (a right that went) has none.

A look he asks for from there (`look_only`) uses the sign-in that is there and never makes a new one: looking is no reason to sign in somewhere. It is one at a time for each proposal, also when nobody waits for it any more, and says why it could not look: nobody signed
in, too busy, no answer.

### A yes from Gideon, and the stop

The owner can say yes on his phone (`core/src/yes.rs`, `owner/booking.rs`), by the form every server shares (`contract/yes` in gideon-app). **It is off until `eb-mcp-server yes on`**: until then a yes to what waits answers `confirm_off`. A program of root says whether a yes is his. The question in the chat stays beside it, and the first of the two counts: a yes takes the proposal out of what waits under one lock. [OWNER.md](OWNER.md) has the rest.

- It is one yes to at most ten proposals, each held against what was signed under the lock of the queue: its words, its warnings, its file, and a mark over what it is run with again. One that is another by then is left out, and the others go.
- From there on it is the road of every yes. Nothing is sent by that code: the tool runs again, and only the same goes out.
- It is good for five minutes. The gate asks that at the last moment (`NotLeft::Expired`), so one that waits too long for its turn does not leave.
- That a yes is carried out is on the disk before anything can leave (`yeses.json`), and how it ended after it. When the program stops in between, what became of each booking is told from the history at the next start. Nothing is tried again.

**A stop holds for everything that leaves** (`POST /stop` in Gideon, always taken). The gate asks for it under the lock of the queue, and each request asks once more when its turn has come: a yes in a window, a question or the chat, a change without a yes, and the second mail of twenty. **No yes outlives a stop**, also not when that is over: each keeps the mark of the last stop there was when it
was given. A stop is in `stopped.json`, on the disk before it is answered. One that could not be written down holds as long as the server runs, and is tried again each minute. A yes on the phone ends it, whether `yes on` is or not. One that cannot be read counts as a stop, and only `eb-mcp-server resume` ends that, as it does where the program that checks a yes is not there.

### Looking changes nothing

The look runs all a tool does before `approve`, so none of that may change anything at e-Boekhouden. Every request that
does passes one gate (`EbMcp::sending`), which lets nothing through before `approve`. Among the reads, these are not
plain:

| Tool | What its build does | Why the look may do it |
|---|---|---|
| `icp_regel_wijzigen`, `icp_regel_verwijderen` | Opens the ICP period, which may make an empty opgave where there is none | The line itself is read first, by its own id. Without the line the period is not opened |
| `sjabloon_wijzigen` with `opmaak` | Opens a session in the template editor and ends it without saving | It is what the reading tool `sjabloon` does as well |
| `factuur_toevoegen`, `offerte_toevoegen` and the others that make an invoice or a quote | Asks for the next free number | It is a question, as the form asks it when it opens. If e-Boekhouden kept the number for the asker after all, every look would find another number and nothing would go out: that shows, and does no harm |
| `bericht_versturen` with `antwoord_op` | Reads the message it answers, which may mark it as read | The first build did so already |

`betaalbestand_maken` with `naar_bank` loads the page that keeps the session of e-Boekhouden's old site alive only after
the yes, and makes no file without that session.

Two tools have a part that can only be read after the yes, since opening the period may make the opgave:
`icp_opgave_wijzigen` and `icp_regel_toevoegen`. They keep the way they had: the words say what is set, that is compared,
and after the yes the period is opened and exactly that is put in it.

`print` is asked by no tool that changes something.

### What reaches outside

Each tool says in `openWorldHint` whether somebody outside the administration gets or sees something by it: now, or later
by itself, as with a subscription that mails its own invoices. In doubt it says so. A program between the client and this
server, such as hando, asks a heavier yes by it. `core/src/outside.rs` has the rule, and the reason for each tool that
reaches outside or changes something. It changes nothing about when EB MCP itself asks: that is the kind of change (`accounts.rs`).

## Never twice

- A yes takes the proposal out of the queue under one lock. A second one finds nothing.
- A request that changes something is never repeated by EB MCP, whatever came back.
- A change that went out without a clear answer (none came, it broke off, a server fault, no JSON) ends as **onbekend**, for
  every tool, with where to look. The answer to the AI client says that it may not simply call again.
- **A change that ended `onbekend` counts for a week as one that may have come through.** The very same change then asks, also
  where the account needs no approval, and the proposal says that an earlier try may have gone through. A change that ran when
  EB MCP stopped is `onbekend` too.
- **What is booked is there once, whatever its words are** (`write::once_only`, from the request itself). Three things make two bookings the same: the relatie with the
  invoice number and whether it came in or went out, the bank line, and the relatie (or the account, when none goes along) with the kind, the amount and the day. Two different bank lines are always two things. A booking of something that was booked,
  is being booked or ended `onbekend` says so with the number and the day of that mutation ("Let op, al gedaan"). Of two that wait the later one names the other, and the first one does from its next version on; when one that was named does not wait any more that is a new version too.
  Invoices that only look alike (the same relatie, amount and day, and each a number of its own, also when it is written another way: 2026-0141, 2026.141 and F20260141 count as one number, 26-0141 does not) can well be real ones: a yes to a version that named such a one counts for it, also after that one
  was booked, and "Alles goedkeuren" goes from old to new so each was named. One that was booked and not named, or ended `onbekend`, still makes a new version. The one that was there first gets no new version for each that comes
  after it: a client that goes on asking could then keep a yes away for ever. This goes as far back as the history has contents:
  not to what was cleared, or went after its days (90, unless set otherwise). A proposal that said it already goes on saying it. A booking of 0.9 is known by its request.
  Where the account needs no approval it is asked. It is a warning and forbids nothing: two real invoices can have the same amount and day, and a yes to the version that says it books it.
  Where nobody can approve it is refused then, and the user does it in e-Boekhouden. A mutation that was deleted here again does not count, and an edited mutation is known by what it became and not by what it was (a proposal that is exactly the same goes on saying that it was carried out).
  An invoice that was made and booked as a sales invoice (`factuur_verwerken`) is not held against a mutation made by hand yet.
- **It is looked up at four moments:** when a change is asked, when another one ended, at the yes itself, under the lock of the queue, and once more after that yes, right before anything leaves, when the tool has said anew what the change is about (`Approvals::did_not_say`). So each yes looks first, also one in a window, that no question went before. A proposal remembers of which others it said so, by their numbers, also on the disk: one more makes a new version, and a yes to the one before it sends nothing. So of two
  yeses right after each other the second one finds the first on its way.
- **An `onbekend` stays in the history** until somebody looked at it and a week has passed, however full the history is. Of a full history what was never carried out goes first. At most 500 changes wait for one company.
- **Of a change about several things each is remembered.** After an `onbekend` of `facturen_mailen` a mail of one of those invoices,
  or of another set with one of them in it, says so. The same for `aanmaning_versturen` and `betaalbestand_maken`, by invoice.
- The very same change is known by its arguments, without what says nothing (null, empty), and by what the tool builds from
  them. One of the two is enough, so a default that is said out loud (`"ubl": false`) makes no other change. The history keeps a
  hash of both, not the arguments.
- The very same call never makes a second proposal in silence, and never runs beside one that still runs. In the same conversation the question of the one that waits
  is put again (unless its card goes first and nobody was asked yet: then it says that, everywhere); in another one the client hears its number and how long it waits. When it means a second, equal
  change it says so with `ook_naast_voorstel` and that number, and the proposal tells the user that there are two.
- **A payment names the invoice it is for, as long as that is a proposal itself** ("Let op, nog niet geboekt", with its number): the same company, relatie and invoice number, and the kind that this payment is for. That invoice was booked, and the yes to the payment
  that named it still counts. It ended otherwise, and that is a new version. An invoice that was asked after the payment is named from the next look on, and the payment does not go before it either way. With one yes to both the payment goes after the invoice, and when it has its turn while the
  invoice is no booking, nothing is sent and it waits again: e-Boekhouden would not find that invoice. A payment that did not name that invoice waits again as a new version, that says so. After that the owner decides: a yes to the version that names no invoice any more sends it. Where the account needs no approval nothing is held back.
- Two changes that were not the same can become it: a look makes a new version of the one, and that is what the other one does. So with each
  new version it is looked up again whether another one waits, was carried out since this one was asked, or went out without a clear answer, and the new version says so.
  When it became something else than what went out, that warning goes.
- Two that are the same can both wait. When one of them ends `onbekend`, the other says so at once, as a new version: a yes to what it said
  before sends nothing. The same for one about one of the same invoices, and after a start when EB MCP was killed while the one was on its way. One that had its yes
  already is not held back: it goes out in its turn.

A conversation is known by its MCP session. A gateway that puts several conversations in one session makes them look like
one; then the question is put again instead of the number being told, and still nothing goes up twice.

## What waits is on the disk

Each proposal has files of its own in the folder `proposals` of the data folder (`core/src/proposals.rs`), the folder 0700 and the
files 0600:

| File | What | How long |
|---|---|---|
| `proposal-<id>.json` | The proposal, with the arguments whole, to run its tool again | Until it ended and the history on the disk has that |
| `proposal-<id>.file` | The bytes of the file it takes along | Until it ended |
| `proposal-<id>.sent` | From just before the first request: that it may have left, and by what the same change is known. No arguments | Until it ended with a clear outcome and the history has that. Without one: until the user looked, and a week after it ended at least |
| `proposal-<id>.<part>.damaged` | One that could not be read, or a copy | A week, also while the program runs |

A file is written whole, synced and renamed, and what is in it is checked with a SHA-256 when it is read. A proposal that cannot be
written does not go up, and a change whose leaving cannot be written, in both files, does not leave.

| When EB MCP stops | At the next start |
|---|---|
| while the proposal waits | it goes on waiting, the same number and version |
| after a yes, before its request | it waits again; that yes is used up |
| after its request, before the answer | `onbekend`, with where to look. Never sent again. The same for a change that needed no approval |
| after a no | refused |
| while a question goes in parts, whatever was said to the first ones | it goes on waiting, and is asked from the first part again |

**What stands in the way on the disk:**

| | What happens |
|---|---|
| The disk is full, or the folder cannot be written | No proposal goes up, and no change leaves: both say why. What waits already stays as it was on the disk |
| It is full when a look finds another version, or when a question is put | That cannot be written, so the proposal ends with the program, and says so. Or "versie 2" would be given out twice, for two things, or the word of the client (`akkoord_geven`) could approve what the user was asked himself |
| The disk gets full after a request left | Its files go on saying that it was sent, so after a restart it is `onbekend`, and never "nothing was changed" |
| Killed while a file was written | The new one is half there under another name; the whole one is in its place and counts. The half one is removed at the start, as are the bytes of a proposal that did not come to be |
| A file is damaged, or in a format this version does not know | It is not run and set aside. A change that was sent is known by its other file. Otherwise nobody can say how far it was, so it is `onbekend`; when the history does not have it either, its number says that EB MCP cannot read it any more. **Then the same change is not known again**: when both files of a change that was sent are damaged and the history was not written yet, the same call goes out once more on an account that needs no approval. That takes two damaged files in the seconds before the history is written |
| A file says that it ended and that it waits, or has a version no proposal can have | The same as a damaged one |
| A proposal another version of the program made, in the format this one knows | It lapses when that one showed the words in another way (`approvals::WORDS`). On the server, a waiting proposal also lapses if it lacks the `effectiveLogin` mark. Older versions could record the username in the account list even when the server signed in under a different name. Otherwise it waits. After a yes its tool runs again and is compared, so when this version makes something else of it, or cannot make it, nothing is sent and it says so |
| `proposals` is a link, or was there already | A link is refused, and the program does not start. In a folder that was there, only files with a name this program gives (`proposal-12.json`) are read, closed to others or removed: `2024.json` is somebody else's. A number more than a million past the last one of the history is not of this program either, and is left where it is |

At the start the account list and the settings count as they are then: a right that is off or an account that is gone refuses what waited
of it, other sign-in details let it lapse, and where a change is put to the user in a question, only his answer to that approves it.
A proposal waits seven days, then it lapses. A question that nobody answers is no no: it goes on waiting, and only the user's
own answer to the question (or a window) approves it, never `akkoord_geven`. Where `akkoord_geven` does approve, a yes counts for half
an hour, and `wacht_tot` says that moment.

**These times go by two clocks** (`core/src/until.rs`), and are over as soon as either says so: that of the machine, and one that nobody sets and that goes on while the machine sleeps. The clock of tokio stands
still then on a Mac, so 10 seconds between a look and its request could be a night.
- The 10 seconds within which a change leaves after its look. After a sleep it is looked at once more. A series (`facturen_mailen`) that began stops there, says which went, and is not tried again.
- The five minutes for an answer to a question. A yes that comes later is no answer, and it goes on waiting; a no is a no at any time.
- The half hour for a word in the chat. After a restart what is left of it is told by the clock of the machine alone.
- A yes from a question or the chat is good for half an hour until its first request leaves. One from the window of the app has no end: who closes the laptop finds it carried out when it opens again, after a new look.

A change without a yes (`auto`) has none of these.

**A file is believed no further than it can be checked.** Its SHA-256 says that it is whole, and not who wrote it. So the title and the
lines the user reads are made from what is compared after his yes, the company's name comes from the account list, and how it is
asked from the tool and the settings. It waits until seven days from now at most, also when a clock ran ahead. That there was a warning, or a look that failed, is kept, and the words for it are made anew. A copy under another number is set
aside, and so is one of a change that waits already. The checksum of an upload is that of the bytes in the folder. A file that stood in the
call is held against the call, and its name and path follow from the call, also in the preview. The accounts of a statement are held against those e-Boekhouden gave a moment ago,
by id, number and name: when they are not the same, nothing goes and the new version says which account it is.

What cannot be checked, since nothing else says it:

- who asked it and when, and whether a warning was there about a part of it (the one about the same change is made
  anew from the history);
- **what an earlier yes was for.** "Was 500, is nu 100" compares with what stands in the file as seen. The "is nu" is what is compared after
  the yes; the "was" is the word of the file;
- the bytes of a file that came from a path or from the upload service. The user sees those bytes in the preview, and of an upload the start of their checksum;
- what stands of a change that was sent (`.sent`): there is nothing left to compare it with.

Who can write in this folder can also write in the history and the account list.

**What is in the files.** The arguments whole, since a masked one cannot be run again. So nothing of these files goes into a
log, the history or an answer to an AI client; those have their masked and shortened copy. The history, the request log and every export go through one function (`hidden::kept`), a log of before it when it is read. There the words of the proposal are masked as well, what became another and what came of it too; the user reads them whole as long as it waits. The session at e-Boekhouden, the
password of an account and the token of the server are never part of a proposal. A secret in what a client or e-Boekhouden wrote is
known by its name (`core/src/hidden.rs`).

**That is a net with holes, and not a promise.** The folder is only for its user to read; the net keeps the common ones out of it. A false
hit costs an ordinary proposal its week, so it rather misses an odd one:

| | Seen as a secret |
|---|---|
| The name of a field, whole words | `password`, `wachtwoord`, `apiKey`, `client_secret`, `beveiligingscode`, `pincode`, `jwt`, and also `token`, `secret`, `sleutel`, `cookie`, `pin` |
| In a text, behind a name that says it by itself | `wachtwoord: Welkom01`, also with the value alone on the next line; `je wachtwoord is Welkom01`; `Authorization: Bearer ...`; `X-Api-Key: ...` |
| In a text, behind a word that can mean something else (`token`, `sleutel`, `cookie`, `pin`, `geheim`) | After `=`, as in a url. After `:` only when the value is written as a code: letters and digits, 16 or more |
| By how it is written | `https://name:password@host`, `Bearer` with a code, a JSON web token |

Not seen, and so on the disk as any other word: `ww: Welkom01`, `inlogcode 4711`, `pin: 4711`, "de code is appelboom", the words after the first
of a password with spaces in it, a secret in a file that goes along, and one that is called something this table does not have.

- In the files stands `[verborgen]` in its place, the same for every value and never a hash: a code of four digits is found from its
  hash at once.
- When the arguments or the words the user reads hold one, the proposal is not written and ends with the program. The user reads that in the
  proposal, and the client in the answer: `wacht_tot` says "zolang EB MCP draait, uiterlijk ...", and `niet_bewaard` what that means.
- A look has to see that such a value became another one. For that it is kept as a hash with a random key that is only in the memory of
  the program. After a restart the key is gone, so nobody can tell: it counts as changed, the first yes sends nothing and says why,
  and the next one counts.
- A text is gone through once, however long it is and whatever stands in it.

**One program at a time** has the folder, by a lock. A server that finds it in use waits 15 seconds for the one before it, and
then does not start. The lock is one of the system: a container on a Mac does not see the one of a program beside it.

**What stays elsewhere** is under "How long contents are kept", below.

**An old copy of the data folder** has the waiting proposals of the moment it was made, and nothing in it says what was carried out since. So
before an EB MCP starts on a copy that is put back, withdraw all that waits in it. There is no command of the program for that; removing the
files does it, and at the start each of them has lapsed:

```sh
rm -f ~/.eb-mcp/data/proposals/proposal-*.json ~/.eb-mcp/data/proposals/proposal-*.file
```

Leave the `.sent` files: they say what may have been carried out. Then look in e-Boekhouden what was changed since the copy was made: an
AI client that asks one of those changes again hears of no first time.

**An update** from 0.9 needs nothing: what waited in memory lapses at its stop, as it always did.

**The way back** to 0.9 and forward again needs nothing either. 0.9 does not know the folder, reads the same history and lets what
waits lapse; that does not come back. It also says of a change that was cut off that nothing was changed, and drops by what an
`onbekend` one is known. The `.sent` files have both, so the newer version knows them again for the rest of the week, also when 0.9 gave
their number to another change (then they get a new one, and say so). **Before going back**, look at each change that is `onbekend`
or runs (`akkoord_status`) and settle it in e-Boekhouden: as long as 0.9 runs, it does not know them, and the same call goes out again,
without a question on an account that needs no approval.

The tests for this are in `core/src/again/tests/disk.rs`, `folder.rs`, `second.rs` and `starts.rs`; the last one starts the server and the app as they
are. These are run by hand:

```sh
# On a disk of 2 MB of its own, which it fills.
TMPDIR=<folder on it> cargo test -p eb-mcp-core --lib full_disk -- --ignored
# With EB MCP 0.9.1 in between: its Approvals::open and save on the same folder.
EB_DIR=<empty folder> cargo test -p eb-mcp-core --lib the_way_back_writes -- --ignored
EB_DIR=<that folder> cargo test -p eb-mcp-core --lib the_way_back_reads -- --ignored
# The same with cut_down_writes and cut_down_reads (again/tests/kept.rs), for a history that was cut down.
```

## How long contents are kept

Two files hold what was in the books, and both forget (`forget_contents` in `approvals.rs`, `forget` in `reqlog.rs`):

| | What is in it | How long | What is left |
|---|---|---|---|
| The history (`approvals.json.gz`) | The last 2000 changes, none of it with what is seen as a secret: the words of each proposal (names, addresses, IBANs, amounts, the text of a mail), the arguments and the request, what e-Boekhouden answered, the words of a yes in the chat | 90 days after it was over | The number, the dates, the company as it is called in EB MCP, the kind of change ("Factuur mailen"), the outcome, and how it was approved |
| The request log (`request-log.json.gz`) | The last 1000 calls, without what is seen as a secret: what AI clients asked and what e-Boekhouden answered, also when they only looked something up | 14 days after it began | Nothing. The counts of the Dashboard go on |

- The days are set in the app at Instellingen, Bewaren: 30, 90, 180 or 365 and 7, 14, 30 or 90. On a server they are `EB_MCP_HISTORY_DAYS` (30 or more) and
  `EB_MCP_REQUEST_DAYS` (1 or more). Fewer is refused at the start and never counts.
- **When the app cannot read what was chosen, it keeps the longest there is**: a `settings.json` that is damaged, or a number that is no choice, gives 365 and 90 days.
  A banner, Instellingen, the log and `status` say so until other days are chosen. When another setting is saved instead, those 365 and 90 are written with it, and count as
  chosen from the next start on. A file from before these could be chosen has 90 and 14.
- **At most 2000 changes.** When there are more, what is over goes first, the oldest first. An `onbekend` that nobody looked at goes last of all.
- **Never twice stays as strong as it was.** That needs two weeks: a proposal waits a week, and is held against what went out in the week before it was
  asked. So the history keeps 30 days at least, whatever a settings file says.
- **What is open stays whole**, however old: what waits, what runs, and an `onbekend` until the user says that he looked ("Ik heb het nagekeken" in the app,
  `eb-mcp-server history settle <number>` on a server that is off). It stays `onbekend` and goes on warning for its week; only from then on its 90 days count.
- **Leegmaken** takes away at once what is over. What waits, runs or is `onbekend` stays, and so does, without its contents, that a change was
  carried out while another one waited: that other one may turn out to be the same. On a server that is off: `eb-mcp-server history clear`. **The same texts are in the request log**, which has a
  Leegmaken of its own (Verzoeken, or `eb-mcp-server requests clear`); the question says so.
- **A number that is gone is not one that never was.** `akkoord_status` says of it that the history was cleared or that it was too long ago, that the change
  may have been carried out, and that it must not simply be asked again.
- The program does this every minute, so it does not need a restart.

**It is said before it begins.** The first time a version with this starts, nothing goes for a week. In that week the app shows a banner at each start
with the day it begins and what can be done, and so does Instellingen; a server writes it in its log and `status` has it (`bewaartijd`).

**A clock that runs ahead throws nothing away** (`core/src/clock.rs`). What goes does not come back, so the time has to be one that can be believed: it goes on from
the last one that was, by a week at most. After a larger jump, also one back, the clock has to go on from there for a week and on several days before anything goes. `clock.json` in the
data folder has what is known of it; with a number in it that cannot be, it counts for nothing and the first week begins again.

- The clock is held against how long the program really ran. A step that does not follow from that is a jump, or a computer that slept or was off. One such step is taken, and the next only
  after the program ran for half an hour: many jumps at once prove nothing.
- A computer that was off for more than a week cleans up later, and so does one on which EB MCP is only open for a few minutes a day.
- **What was decided while the clock was wrong**: a date in the future, or from before 2026, counts from when it is seen. A date that can be is believed, also when the clock was behind at that
  moment. So a change decided while the clock was 100 days behind loses its contents as soon as the clock is right again.
- **What this does not catch**: a clock that is wrong and goes on for a week, also in jumps with half an hour of running between them. By then signing in at e-Boekhouden does not work either.

**The old text leaves the disk.** Both files are written anew and renamed over the old one. What was half written when the program was killed (`.approvals.json.gz.<uuid>.tmp`) goes at the next
start. A file that could not be read is set aside as `.damaged` and goes after a week, or with Leegmaken. A disk can still have parts of a file that was
removed; only encryption of the disk helps against that.

**What EB MCP does not clean up:** exports in Downloads, and copies somebody made of the data folder (Time Machine, `~/.eb-mcp.backup-*` of the steps in the README). Who
puts such a copy back has the old contents again; what is too old goes within a minute after the clock is believed.

**The way back** to 0.9 needs nothing. It reads a change that was cut down as one without lines, keeps it, and drops that its contents went and that an `onbekend` one was
looked at. The newer version cuts it down again; for the second the user has to say it once more. 0.9 itself forgets nothing. It does not know the days that were chosen, and drops them when a setting is changed in it: after
coming back they are 90 and 14, and what is older goes within a minute when the clock is believed. So who chose longer makes an export first. Tried with the real 0.9.1 (`cut_down_writes`, `cut_down_reads`).

## Putting the question again

`akkoord_opnieuw_vragen` (`voorstel_id`, and nothing else) puts the question of a waiting proposal again, on a server with
`EB_MCP_CLIENT_APPROVAL`. EB MCP looks at it first and then asks itself, with everything in it as it is now and with its
version. The tool takes no yes: only the answer to the question counts. It is held by the right the change itself needs.

A question rests after it was put, or closed without an answer: 5 seconds the first time, then twice as long each time, up to a minute. That
holds for this tool and for the same call sent again, and nothing is read at e-Boekhouden for a question that is not put.

- It counts by the change and not by its number: withdrawn and asked anew it is the same question. The new proposal waits, and
  the answer says from when its question may be put.
- It counts for one conversation. What another one asked makes nobody wait.
- A yes ends it: when nothing went out after it since something is different now, that is asked at once.
- After an hour, or a restart, nobody counts any more.

The user reads how often the change was put to him. Another conversation may ask; when it is known that it is another one than
made the proposal, the question says so. After a restart that is not known.

It leads to the same changes as the tools that ask for them, so **in hando it gets the level the changing tools have**.
