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

A company's changes run one after the other, in the order of their yeses. A yes is one of its own: only that yes runs the
change, and only while it is the one that has the proposal running. A look without a yes (`akkoord_opnieuw_vragen`) changes
only a proposal that still waits, in the version it looked at; when the user says yes meanwhile, the look counts for nothing
and the yes finds for itself what changed.

**What differs is told against what the user last said yes to**, or against the first version when there was no yes. A
question that nobody answered is no yes, so a later look never hides what an earlier one found.

**What a tool names itself** (`Run::also`) is what decides what happens and is in neither the words nor the request. A
mail names only the id of the invoice, so the invoice belongs to it: its own fields, its lines and its relatie. The
same goes for a quote that is mailed, an invoice over Peppol, what is deleted, the lines of a quote (they go in requests
of their own), the layout of a template, and the lists behind the changes where e-Boekhouden picks for itself
(importregels verwerken, abonnementen factureren, afschrijvingen boeken).

**A bank line that is gone** is said to be booked already. e-Boekhouden does not say which mutation did it; when exactly
one mutation of that day has that amount, its number is given, and otherwise none.

**A file** goes out with the bytes that were shown, whatever is on the disk or at the upload service by then.

### What the user reads hides nothing

The words of a proposal come from invoices, bank lines, mails and arguments; anyone may have written them (`core/src/readable.rs`).

- A character that does not show or that turns the text around it is shown by its number: `[U+202E]`.
- A title, a name and a label are one line. The further lines of a value start with a mark (`|`) in the question, so none of
  them reads as a line of the question.
- Of a mail only what a mail program takes for a tag is left out; a loose `<` is text. Links, mail addresses, IBANs and other
  numbers of nine digits or more stand before the text.
- A question has room for 2500 characters. When a proposal is longer, its long values are cut and never a whole line, and the first
  line of the question says that it is not complete, how much is missing and where all of it stands.
- What differs in a long text is shown around the place where it differs.

**The pdf of an invoice** is not shown and not compared: e-Boekhouden makes it while it sends. The proposal says so.

### The gap that stays

Between the last read and the request lie the comparison and the way to e-Boekhouden. What decides is read last. When the
turn under the rate limit takes the change past 10 seconds after its last read, it does not leave: it is looked at once
more, and after a second time it waits. None of the requests this program knows carries a version or a condition that
makes e-Boekhouden refuse what changed in between, so the gap cannot be closed from here.

The 10 seconds count from the first of the reads that decide (the invoice of a mail), not from the last one.

Of `facturen_mailen` the mails go one by one, and each invoice, the first one too, is read once more right before its own mail.
Of `betaalbestand_maken` the open amounts are read once more after the last IBAN; with many relaties the first IBANs are as old
as it takes to read them all. Everything else that takes several requests is looked at once, before the first.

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

## Never twice

- A yes takes the proposal out of the queue under one lock. A second one finds nothing.
- A request that changes something is never repeated by EB MCP, whatever came back.
- A change that went out without a clear answer (none came, it broke off, a server fault, no JSON) ends as **onbekend**, for
  every tool, with where to look. The answer to the AI client says that it may not simply call again.
- **A change that ended `onbekend` counts for a week as one that may have come through.** The very same change then asks, also
  where the account needs no approval, and the proposal says that an earlier try may have gone through. A change that ran when
  EB MCP stopped is `onbekend` too.
- The very same change is known by its arguments, without what says nothing (null, empty), and by what the tool builds from
  them. One of the two is enough, so a default that is said out loud (`"ubl": false`) makes no other change. The history keeps a
  hash of both, not the arguments.
- The very same call never makes a second proposal in silence, and never runs beside one that still runs. In the same conversation the question of the one that waits
  is put again; in another one the client hears its number and how long it waits. When it means a second, equal
  change it says so with `ook_naast_voorstel` and that number, and the proposal tells the user that there are two.

A conversation is known by its MCP session. A gateway that puts several conversations in one session makes them look like
one; then the question is put again instead of the number being told, and still nothing goes up twice.

## Putting the question again

`akkoord_opnieuw_vragen` (`voorstel_id`, and nothing else) puts the question of a waiting proposal again, on a server with
`EB_MCP_CLIENT_APPROVAL`. EB MCP looks at it first and then asks itself, with everything in it as it is now and with its
version. The tool takes no yes: only the answer to the question counts. It is held by the right the change itself needs.

It leads to the same changes as the tools that ask for them, so **in hando it gets the level the changing tools have**.
