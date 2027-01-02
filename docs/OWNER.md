# The side of the owner: bookkeeping for Gideon

The plan of part G5: what Gideon needs from this repository, held against the code of 0.10.0 (`d30c45b`). Until a step is merged it is a plan.
The shapes and the calls are agreed with G6, who writes them in `docs/BOOKS.md` of gideon-app; the yes is `contract/yes/` there, of G1. This file says how
they are made here. How a change goes from a proposal to e-Boekhouden is in [APPROVAL.md](APPROVAL.md), and nothing here makes a second road.

Three reviewers held it against the code, and it was mended after each. What they found in the road that exists is step 0.

## Is BOOKS.md still right

It was read from 0.9.1. Of its six steps two are done.

| BOOKS.md | In 0.10.0 |
|---|---|
| 1. Facts, `label`, `batch` | Not there. Amounts are in sentences, a relatie is `id 812`, a mail is words |
| 2. A proposal that outlives the program | **Done** (`proposals.rs`, #18): files of its own, 7 days, a lock on the folder, `unknown` after a stop halfway. More than was asked: a proposal with a secret in it is not written, and says so |
| 3. The work done again at the yes | **Done** (`again.rs`, #18), for every tool in `approve`. `Stopped` says `AlreadyBooked` or `Changed` and what differs. A question nobody answers goes on waiting |
| 4. The socket | Not there |
| 5. The companies over the socket | Not there. The app changes rights while it runs (`service.rs`, `account_update`), the server does not |
| 6. The yes | Not there |

What it says that is not so any more, or never was:

- **The socket in the data folder is not enough.** On the gateway Gideon runs as `_gideon`, and that folder is closed to it. It has to be a socket for another
  user, as mail-mcp has (`second.rs`).
- **`version` is there** (`Proposal::revision`), and a yes names it. A no and a sending back do not name one yet.
- **The mutation of `already_booked`** is a number, a day and a total: the only one of that day with that amount. No hour and no lines, and it is
  "probably": e-Boekhouden does not say which one it was.
- **The pdf of an invoice that is mailed cannot be read beforehand.** APPROVAL.md has the rule that no tool that changes something asks for `print`, since it
  may count as printed, and nothing here can find that out without the real e-Boekhouden. So there is no paper with a mail.
- **The history forgets.** After 90 days only the number, the dates, the company, the kind and the outcome are left.
- **An unknown outcome can be settled** (`Approvals::settle`), on the server only with the service off. The owner should do that over the socket.
- **What the queue adds to the words** ("Let op, al eerder verstuurd") did not exist. A screen that draws the facts would hide it.

## As which user it runs, and the other ways to the books

On spb-gateway-1 `eb-mcp-server` is a launch agent of the daily user (hub-setup, README, "Boekhouding"). Agents run there as that same user. So today an agent
that can run a command has these ways to change the books, and **not one of them passes Gideon**:

| Way | What it takes |
|---|---|
| Answer the question itself | The token in `~/.eb-mcp/server.env`, and an MCP client that says it shows questions and answers "accept". The server cannot tell it from Hando (`EB_MCP_CLIENT_APPROVAL=alles`) |
| Raise the rights | `eb-mcp-server account rights <naam> --change auto`, or `accounts.json` in an editor |
| Start a second server | The same signed program with another data folder and other settings: the Keychain gives it the passwords without asking |
| Use the passwords | From the Keychain of that user, on the website of e-Boekhouden |
| Change the program, or its data | `~/.local/bin/eb-mcp-server`, and the files in `proposals` |
| Ask e-Boekhouden for a new password | By mail, when the address of the account is a mailbox agents read |
| The app EB MCP on another Mac | A queue, rights and sign-in of its own, with an approval in its window |

**The owner decided on 28 December 2026 that this stays so:** EB MCP gets no user of its own, and the passwords at e-Boekhouden stay as they are. What follows from that:

- Rights, questions and refusals in EB MCP hold for whoever comes in through `/mcp`: they guard against a mistake of an agent, not against a program that runs commands as the user of the server.
- A yes that is checked against a key adds nothing against such a program, so `serve --owner-approval` (step E) stays off. It is worth something only with a user of its own.

## Step 0: the road itself

Faults the reviews found in what is there already. They count without Gideon too, so they go first.

**Never twice** (in 0.10.0: `again/tests/twice.rs`, APPROVAL.md)

| Fault | What it becomes |
|---|---|
| Of two equal changes that wait the second is carried out, and the first says nothing of it | Everything that waits hears it, as a new version, and it is looked up again at the yes, under the lock |
| An invoice that was booked, or ended `onbekend`, is booked again with another description: no warning, and at `auto` no question | A booking is known by its invoice, its bank line, or its relatie with the amount and the day (`write::once_only`) |

**The rest of the road** (0.10.1)

| Fault | What it becomes |
|---|---|
| An agent puts up 2000 proposals and pushes an `onbekend` out of the history (`push`) | An `onbekend` nobody settled, or of this week, is never dropped. A guard against floods beside it: 500 for one company, far above honest work |
| A change that began at `auto` still leaves after the owner set it to "vragen", and also after "uit" while it waits for its turn (`still_allowed`, 75 seconds) | Without a yes it needs `auto` at the gate, and the right is looked at once more when its turn has come. Only before the first request: a change that stops halfway is worse |
| `geld_uitgegeven` with a `relatie_id` shows that relatie, and sends none (`lines` and `body` in `write.rs`) | `lines` shows what `body` sends, by one condition. A `relatie_id`, `factuur` or `termijn` that the call gives and this kind does not send is refused, with what to do. The `termijn` of a memoriaal is sent, so it is shown |
| The description of a line is sent and not shown | It is shown |
| An edited mutation shows only what it becomes | Each line says what it was where that was something else, and what disappears is named |
| An invoice or memoriaal can use up a bank line of another amount without a word | The same warning as with the other kinds |
| `already_booked` names any mutation with that amount, also an invoice | Only one of a kind that moves money, with the sign of the line. What cannot be told from the list is not named |
| The layout of an invoice, with the bank account on it, changes as an ordinary change (`sjabloon_wijzigen`) | `opmaak` is `heavy`: never without a yes. Making a template is not: it copies a layout that is there |
| U+034F and U+FE00 to U+FE0F pass `readable::shown` | Shown by number, but for one U+FE0F right after a symbol: that is an ordinary emoji |
| The account list is written by several programs and the last one wins (step C has how) | One lock of the system, read again under it. On its own, before step C |

## Step A: facts beside the words

Two pull requests: `label` and `batch`, and the facts with the names.

**Where they live.** A new `facts.rs`:

```rust
pub struct Facts {
    pub about: Option<String>,   // "Houthandel De Eik"
    pub what: Option<String>,    // "Factuur ontvangen"; the title when it is None
    pub total: Option<Cents>,
    pub booking: Option<Booking>,
    pub mail: Option<InvoiceMail>,
}
```

`Cents` is a whole number (`i64`) that is written as text. No amount becomes one but through `cents::of`. **The facts of a booking are made from its request** (`body`), with the names
of ledgers, vat codes and relaties looked up beside it. So a fact cannot say what is not sent. When any amount in it is no whole cents (an old mutation can hold 12,345) there is no booking, only words.
A relatie is an id **and** a name: two can have the same name, and an agent can make the second.

**A tool hands them in** with `run.facts(..)` before `approve`, as it does with `run.attach` and `run.also`. `Built` stays as it is: its 109 places need
nothing. `approve` puts them in `Shown`, so they are compared after the yes with everything else and stand in the file of the proposal. **What Gideon shows is
therefore what is held against the second look,** `about` and `what` too: somebody who says yes in a list goes by those. A payment that 0.17.0 kept
has other words, and is still the same one: only where they are to the letter what that very payment was called then (`write::in_words_of_now`). Five places have to know it, and the compiler points out none of them:

| `differs` | Names them, before it says that only the order is another |
|---|---|
| `holds_a_secret` | Looks in them |
| `saved` | Takes the marks out, as it does for the request |
| `believed`, `reopen` | Make what the record has from `Shown` |
| `scrub` for the history | As for the words |

`Known` does not count the facts. `Detail` keeps them for the history, and they go with the other contents after 90 days: `without_contents` names each field, so it has to be thought of.

**Which tools.** `mutatie_toevoegen` and `mutatie_wijzigen` (a booking), `factuur_mailen` (a mail, with `totaal` of the invoice), `factuur_verwerken` (who and how much, from the row it
reads already), `factuur_toevoegen`, `factuur_wijzigen` and `factuur_crediteren` (who), and `relatie_wijzigen` (who, and in `what` what changes of it: "Nieuw IBAN, eindigt op 0002 (en 1 andere wijziging)"). Everything else keeps its words.
**`what` of a payment** is "Betaalde factuur" or "Betaling van een klant", and says how many when there are more (`Soort::in_a_list`): the word of e-Boekhouden, "Factuurbetaling verstuurd", sounds
as if money goes out by the yes. It stays in the words of the proposal. **It counts relaties and invoices,** not names and not rows: above ten relaties nobody looks up who they are, and one invoice can be paid in parts. **As soon as one amount is below zero it is the word of e-Boekhouden after all:** then money comes back, or a credit note goes off it. In `about` it says how many relaties there are, also when they have one name ("Houthandel De Eik, 2 relaties"): somebody can choose a name that looks like one that is known. Each payment has its own relatie, with its number. An invoice number is the same one in other capitals. `for_good` follows from the kind: everything but `change`.

**The name of a relatie** is read (`GET relatie/{id}`) for each relatie in the request, and stands in the words as well: "812 «Houthandel De Eik»", since those are
what the question in the client shows today.

- It is read before the bank line, whose reading begins the 10 seconds in which the change has to leave.
- A relatie that is not there ends the call, for a new booking and for one an edit gives: e-Boekhouden answers a booking for it with a bare 500, and then the outcome is `onbekend`. It says so with an empty
  answer (204). One that the old mutation names keeps its number: it may be gone. So does every relatie where this user may not see them (403), as before there were names. Any other failure is no look.
- An edit writes the whole mutation or invoice, so that is read once more after the names, as the last: what somebody else changed meanwhile is not put back.
- A payment of more than ten relaties keeps the numbers: each name is a read, and there are 60 a minute.
- **What waited since 0.10.0** becomes a new version at its yes, for every tool that has facts or other words now. Nothing is sent and it is asked again, as APPROVAL.md has it for another version of the program. The release notes say so. Since 0.14.1 a proposal in the words of an older version lapses at the start (APPROVAL.md).

**The vat is said when it is sure and otherwise not.** e-Boekhouden works it out itself, and how it rounds is written nowhere. The owner let it be read once from bookings that exist (28 December 2026): with vat in the amount it rounds the amount without vat, and the rest is vat (100,00 is 82,64 and 17,36);
without vat in the amounts it takes lines together before it rounds. By what it takes them together was not seen. So:

| Lines | `vat` | `total` |
|---|---|---|
| All `GEEN`, or a payment | 0 | The sum |
| With vat in the amounts, sure (`facts::vat_in`) | What is left of each amount when the rounded one without vat is taken off | The sum |
| With vat in the amounts, not sure | Null: more lines, of which together another cent can be left than of each by itself, or a code that is not one of the five below | The sum, and null with a code that does more than add its percentage (a shifted vat): nothing here shows what e-Boekhouden books then |
| Without vat in the amounts, sure | The sum of each rounded | The sum and the vat |
| Without vat in the amounts, not sure | Null | Null |

Sure is: each code is `HOOG_INK_21`, `HOOG_VERK_21`, `LAAG_INK_9`, `LAAG_VERK_9` or `GEEN`, has in `btwinfo/all` the percentage of its name and fits the kind of mutation; and what rounding each line leaves over, upwards together and downwards together,
is each less than 0,49 cent. Then rounding by line, by code, by ledger or over the whole gives the same. One line by itself with the vat in it is always sure: what is left of it is never just between two cents. In whole numbers. A memoriaal with any other code than `GEEN` is not sure.

**`label` and `batch`** are two arguments every tool that changes something takes beside its own, read in `call_tool` where `ook_naast_voorstel` is read. They are not in what is
kept to run the tool again, and make no other change of the same one. At most 80 characters each, one line; more is refused and not cut.
`batch` becomes an id that says nothing: the same for calls of the same client, MCP session, **company** and word, as long as the last one was within the hour. Hando has one session for all its apps, so on the gateway only the
company, the word and the hour keep them apart. It groups, and proves nothing.

## Steps 2 and 3 of BOOKS.md

Done, held against the code by a reviewer. What is missing of them against the shapes: `field` and `amounts` of what differs. They are made in step B, from the name of the field in the invoice (`totaalIncl`) and never from the text; what is not known there is `other`.

## Step B: the socket for the owner

Three pull requests: the queue (a no and a sending back for one version, the mark that something left, `place`, a look that does not sign in), then the door with the calls that read, then the calls that change and the history. The first is reviewed alone, since it touches "never twice".

**The door** (`owner/door.rs`). Off until `eb-mcp-server service socket on --user _gideon`. `off`, `renew` and `status` beside it.

- `/usr/local/var/eb-mcp-owner`, made once by root with the command that is printed, and in it, made by the server, `run/api.sock` (0660) and `run/secret` (0640), of the group of
  that user. Every rule of `second.rs` of mail-mcp holds: the user has a group of its own, no folder above can be written by others, no link is followed, who is let in is
  who the system says the connection is of, at most 32 at once.
- There is no other door: one for the own user would be a second set of rules to guard, for nobody. A test makes its own.
- The secret is new at each `on` and `renew`, is read at each call, and is not the token of `/mcp`. No call of the owner is on the TCP port, and a test holds that.
- The app does not open it: its owner has windows.
- The lock on `proposals` is held before the door opens, so a socket that is there is one of a server that ended.

**The calls** (`owner/api.rs`, axum, `/api/v1`), as mail-mcp has them: `Authorization: Bearer`, a call with an `Origin` is refused, an unknown name in a query or a body is refused, at most
256 kB, the body is read to its end before the answer. Every answer has `ok`, `api` and `server` (the version).

| Call | Here |
|---|---|
| `GET /status` | How many wait, whether the yes is on |
| `GET /proposals` | What waits and runs, and beside it `unsettled`: what ended `onbekend` and nobody looked at yet, however old. From memory: it never asks e-Boekhouden anything |
| `GET /proposals/{id}` | One, also when it ended |
| `POST /proposals/{id}/look` | `Approvals::look`. It does not sign in: `Work::Look` says so, and the run it starts keeps `revive` out. 25 seconds at most, and then `not_looked` with `busy`; the look goes on by itself, and one at a time for each proposal |
| `GET /proposals/{id}/paper?version=N&shown=S` | The bytes that go along, for that version. `shown` is a SHA-256 over all that is given of a proposal: a number can come back after a damaged history, and this cannot |
| `DELETE /proposals/{id}?version=N&shown=S` | A no for that version, under the one lock. **Also after a yes, as long as nothing left:** `sending` takes the turn, looks whether that yes still holds, marks the change as leaving and writes it, all under one lock, and says no when the yes is over. (Now `holds` and `sending` are two locks, and a no between them would be told as "niets gewijzigd" while the request goes.) `not_sent` takes the mark off. From the mark on, and for a change without a yes, it is 409 `running`. A question that is open in a client hears it at once |
| `POST /proposals/{id}/return` | Back to the agent, only of one that waits. The remark is told as one that came through Gideon |
| `POST /proposals/{id}/settle` | `Approvals::settle`. It stays `onbekend` and goes out of `unsettled`, and from then on the days count that its contents are kept |
| `GET /history` | What ended, 50 at a time, by when it ended and its number: a no to many has one moment. With `search`. `failed_calls` from the request log: only of tools that read |
| `POST /prepare`, `POST /confirm` | 403 `confirm_off` until step D |

**The translation** (`owner/shapes.rs`) is one way and in one place: `ask` to `asks`, `auto` to `self`, `delete` to `remove`. All text of others goes through `readable`, as in the windows. It
is the only file that knows the shapes of Gideon.

**What somebody else wrote** stands between « and » in every text that is a sentence or a row of EB MCP: `words`, `warnings`, `what`, `stopped` (APPROVAL.md, "What the user reads hides nothing"). A field
that holds only a name (`about`, a relatie, a ledger, a file) has no signs around it, also when the title of a proposal stands in `about` because no more is known: Gideon says a title once, and knows it by `what` without its signs being `about`. Its blanks and hidden characters are counted and numbered. An error (`said`) is to be shown as somebody else's.

**`warnings`** are the lines the queue adds, by their kind, and each line of a tool that begins with "Let op". The kind comes from where the line is made and not from its words. They
stay in `words` as well. A warning names the other proposals it is about (`proposals`), only those that can still be opened, and the mutation that the one it is about made. A yes says only the kind and the words of it.

**A payment of an invoice that waits itself** says so (`invoice_waits`), by the relation and the number of the invoice, out of what waits: no call. Who gives the invoice its yes and then the payment did the last one knowing the first, so that makes no new version. A no to the invoice does, and so does a look once it is booked. A booking an account lets go without a yes is not held up by it.

**What nobody knows the end of** stands in `unsettled` until the owner looked. Nothing takes it out before that: not its age, not the 2000 changes the history has, not Leegmaken. A damaged history does not either: the file that says that it left stays in the folder until the owner looked. One of which those files could not be read after a stop is in it with little more than its number, and with a company that is in no list. When the program stopped while it ran, its end is the moment of the next start, and its words say so. A proposal says when it ended, when the owner looked and
what its line in the history says (`ended_at`, `settled_at`, `said`): for this one where to look, in words for the owner. An agent hears in the answer to its call where to look with its tools. What ended so before 0.14 still has the words for an agent, and no file any more when it was over a week old. None of the three is in `shown`. Since 0.19.0 each that ended has more of that line (`mutation`, `by`, `place`), with the moment of the answer (`answered_at`, only where it is known that the owner gave one) and what the owner wrote as it went back (`remark`, whole).

**How each proposal can be approved** (`ways`): the chat takes only adding and changing, for half an hour, and no more once a client put the question to the user. Empty for one that could not be made anew, that ended, and for all while the owner stopped it. One that became another waits as a new version, and takes a yes as any other.

**What was booked before** (`owner/past.rs`): the last three of the same kind of that relation, read when the owner looks at a proposal and never else: one call for the list, one for each to know its ledger. It is in memory, in no yes and not in `shown`. **Each has the `what` of the proposal it stands beside** (`Pasts::of`), when it is of the same kind, for Gideon names the kind of an earlier one only when that is another word: "Betaalde factuur" beside "2 betaalde facturen" would be another. Money that came back is another kind than money that went, and so is a payment with a credit note in it. Beside a change of a mutation, which is called by its number, each has the word of its own kind. Whatever is not sure is null: a page that is full, a call that failed, nobody signed in. `new` is true when
the list is empty and says so: without a period e-Boekhouden gives the mutations of all years, also of one relation (seen in two administrations on 28 December 2026). As soon as a change of that company is sent, what said `new` goes until the next look: it can be the first mutation of that relation.

**Where an answer was given** gets a field of its own in the record (`place`: `chat`, `gideon`, `window`), set by who gives it. Not guessed from the words.

## Step C: the companies

- `GET /companies`, with `sign_in`: the state and since when. `AppState` keeps the moment of each change of state, also of a session that expired or was ended: those are no steps of a sign-in.
- **How long a sign-in holds** (`AppState::holds`), in `sign_in` as well, and only when it is `signed_in`:
  - `until`: EB MCP does not sign out here before it, also when nobody uses it. After it that comes within two minutes. Each use moves it: any call for e-Boekhouden in it, also a look and one that then got no turn, and not what is answered from memory. Null when it is `kept`.
  - `kept`: EB MCP does not end it, and asks e-Boekhouden every five minutes whether it still stands (`EB_MCP_KEEP_SIGNED_IN`, on by default). Without that `EB_MCP_IDLE_MINUTES` counts, 30 by default.
  - `used_at`: the last use, or when it began.
  - **When e-Boekhouden itself ends one is not known.** It does not publish it, and it shows only at the next call or check: `expired`. So `until` is never a promise that it holds so long. Each time it happens the log of the server says how many minutes after the sign-in it was noticed.
- **Several companies** need no call of their own: one `POST` for each. Each answers at once, four run beside each other and the rest wait their turn, all as `busy` (`signin::MAX_AT_ONCE`). One that failed holds up no other. One that is `failed` is not for "all of them": after a few wrong passwords e-Boekhouden blocks the account.
  A sign-in in two steps EB MCP cannot do: it ends as `failed` and says so.
- `PATCH /companies/{id}`: a level that goes down counts at once. The store first, then what waits of a kind that went off is refused. That part of `account_update` moves to one
  function that the app and the socket both call. A level that goes up: 403 `only_lowered`, and nothing of the call is done, also not the rest of it.
- **The account list is one file with several writers:** the server after each sign-in, the socket, and the command line, which reads it before it asks for a password. Now the last one wins, and a right that went down is up again. So each
  change takes a lock of the system on a file beside it (as `proposals.rs` does), **reads the list again under that lock**, changes **the fields it is about** of one account, writes it (synced, for the same user, 0600), and only then changes that account in memory. Now `update` replaces every field from a copy that was read before, so a new user name would put an old right back.
  "Only down" is judged under that lock, against the list just read. The command line lets go of the lock before it starts the service again. A write that fails changes nothing.
- `POST /companies/{id}/sign-in`: one attempt, the answer is `busy`. 409 `busy` while one runs, and for a minute after one that failed: attempts that fail can block the account. An attempt of the owner counts for `revive` as well, so nothing tries again by itself after it. `DELETE` signs out; an agent
  can sign in again with `inloggen`, as now.
- No call takes or gives a password.

`GET /status` has the companies with their sign-in as well from then on: Gideon does not understand an answer without them, so this step is in before the two are switched on together.

## Step D: the yes

By `contract/yes/README.md` of gideon-app, to the letter: the statement, the ticket, the check, the stop, the outcome and how it is written down. `src/yes.rs` of mail-mcp is the example. This adds two actions there, both of server `books`, each with
its form in the table, an example file, its form in `tests/yes.rs`, vectors, and vectors of `same`. The app draws them first, then the server gives them.

**This server checks no signature.** It starts `/usr/local/libexec/gideon-yes/gideon-yes check`, that belongs to root as the list of keys does, with the statement it kept itself, and hears yes or why not. Anything but its one good line is no. The place of that program
is fixed in the code: a setting that moves it would be a yes.

**The time of a yes goes by two clocks** (`core/src/until.rs`): the one of the machine, and one that nobody sets and that goes on while the machine sleeps. It is over as soon as either says so, at each place that looks: when the ticket is looked up, right after the check, when a test, a right or a resume
begins, and for a booking in the step in which its first request leaves. Set back while a yes is on its way, the clock of the machine alone would make it good for longer. `gideon-yes` knows that one only, and has the word `over` for it.

- `over` is 409 `no_approval` with `reason` `over`, and says that nothing was done with this yes and nothing will be. So it is only said by the call that found the ticket there and threw it away in that same step: by the word of the program, or by our own look. Of a ticket that is gone there is no `reason`.

**`booking`**, for each of one or more proposals (10 at most: one takes about five calls, there are 60 a minute, and a statement lives five minutes).

1. `prepare` takes the proposals, each with its version and `shown`. `about` has for each its company, kind and version, what it is about with its total, the warnings, all words, the name and SHA-256 of its file, and the lines of an invoice that is mailed, since only those stand in no word (their discounts do). Each has a `mark` of its own: over the arguments it is run with again, the request and what the tool named
   (`Shown`), which no person can read. It reads nothing at e-Boekhouden. What does not fit in a statement gets none: nothing is cut.
2. `confirm`: once the check is good the ticket is gone. Then the statement is made anew under the lock of the queue. A proposal that is not the same any more is left out as `not_done`, `changed`, and **the others go**. (An earlier plan had all or nothing.)
3. Each that goes gets its yes for its version, under that same lock, and from there on it is the road of every yes: the tool runs again, and only the same goes out. What turns out to be different at e-Boekhouden waits again by itself, and is `changed` as well.
   The oldest goes first, and a payment after the invoices that go with the same yes. When its invoice did not become a booking nothing of the payment leaves: it waits again, as `other`, and says which proposal it was.
4. That a try begins is on the disk with its moment, the device and the ticket before the request leaves, where `sending` writes today that it leaves. When `expires` is over by then it does not begin: `not_done`, `expired`. That takes the place of a limit of our own. Reads after a yes wait a
   whole window for their turn (75 seconds, now 45), or a yes for ten would be used up by waiting.
5. The outcome has `parts`, one for each. One that may have gone is `not_known`, as `onbekend` is here, and is never tried again by itself. One that could not be looked at is
   `not_done`, `not_looked`, and goes on waiting. Ten can take minutes, so the answer can get lost: Gideon waits 300 seconds, and then asks after the ticket. A yes that is for no one thing in the path stands in a list, `last_tries`, for 7 days. Each booking is written down as it goes; in the list `outcome` and
   `parts` are both null until the last one ended, and then both are there.
6. **A series of which a part went is `not_known`, whatever ended it** (`Detail::some_done`): of twenty mails three went, and then an invoice was another. `not_done` says that surely nothing happened, and the owner would give all of it his yes again. The history says which went. So is what is there without all that goes with it, though the history calls it done and says what is missing: a booking whose file did not come along, a payment file that did not reach the bank, reminders that did not reach everybody, open posts or subscriptions of which e-Boekhouden refused one, rules that did not run or did not book every line, a file for the bank that EB MCP could not look into. Those stand in `some_done` too.
7. When the file with the tries is damaged it is set aside, and when it cannot be opened no yes is carried out. As long as a yes in it can be asked after, `last_tries` is null: a yes that is not in the list did nothing, and that cannot be said then. So all are kept for their days, however many. Those are 15: the 7 in which Gideon can ask, and the 8 a clock can jump and be believed at once (clock.rs). They begin only when the clock can be believed. Only what surely did nothing goes before that, once there are 50 of one action.

**`right`**, a pull request of its own: one company, and for each kind that goes up `from` and `to`, for all of them or for none. It counts only when each level is still `from`. `send` and `heavy` never above `asks`, as everywhere. **`mark` is over how often agents were given less in that
company**, also when a level was only said once more: when the owner takes a right back, a yes to give more that is still on its way is worth nothing. So each lowering puts another word there (`Account::less`), in the file with the rights, under the lock of step C, whatever way it came: the window, `account rights` or Gideon.

**The stop.** `POST /stop` has nothing in its address and no body, and is **always taken**, whether a yes to a booking is or not and whether the program of root is there or not (`Yeses::stop`). Anything in the address is 400, `only=on` of an earlier plan too, and then nothing stands still by it. It throws every ticket away, and from then on nothing leaves by any way: no yes in a question or in the chat, and no change without a yes.
It is on the disk before it is answered, and is asked once more right before each request, not only the first: of twenty mails the second one does not go either, also when the stop was lifted before its turn. When it cannot be written down the answer is 500 `internal`: it stands still all the same for as long as the server runs, the status says `"kept": false`, and the server tries to write it each minute until it is there (`Yeses::write_the_stop`).

**What ends it** is said by `resumes`, in the status (also before there is one) and in the answer to a stop. `phone`: a yes to `resume`, that is taken whether `yes on` is or not, as `test` is (`switch::always`): who can stop it has to be able to go on. `server`: only `eb-mcp-server resume`, for the program that checks a yes is not there, or the stop is damaged or cannot be read. What an agent hears of a stop names that command only then. The status says `"stops": "always"`:
what this version can. Up to 0.18.0 a stop was taken as well, and a yes ended it only with `--owner-approval`.

**Off** means: `prepare` works, `confirm` says `confirm_off` before it looks at anything, and a test holds that. `test` and `resume` have no switch: they are off only where the program of root is not there. What turns it on are the two switches of step E: `--owner-approval`, that no setting and no file of this server is, and `yes on`, for a few actions.

## Step E: the switch, and its ground

- **`serve --owner-approval`** is the switch: an option in the LaunchDaemon of root, and in no setting and no file of the server, as `contract/yes` has it. A change that needs a yes goes up and waits, whatever the client can show, and only a signature approves it.
- **It is made for a server with a user of its own, that never logs in and that no agent runs as.** The program cannot see whether that is so, and starts for the daily user as well when the rest of the ground is right. Then it guards nothing.
- **The ground** (`owner/ground.rs`) is looked at when it starts, and on another one the server does not start: one that went on without it would seem to guard what it does not. The program, the settings file and `gideon-yes` can only be changed by root, with every folder and every link on the way, by mode and by access list. The data folder
  is of the server alone, in a place of root. It is not root itself, the other two ways to a yes are off, and the passwords are in the data folder. The list of keys is looked at by `gideon-yes` at each check. The settings can be read by
  root and the group of the server only, since the token stands in them, and no password of an account does. The folder for files is in a place of root as well.
- `EB_MCP_PASSWORDS=bestand`: the passwords in `secrets.json` in the data folder, also on a Mac.
- **Files** (`within.rs`). `EB_MCP_FILES` was a folder of the daily user, whose user the server was as well. With a user of its own it is one that both use, so an agent writes in it beside the server, and could turn a folder on the way into a link to the data folder between the look at a path and the use of it: that would send `secrets.json` to
  e-Boekhouden as an attachment. So what counts is where the file is that was opened, as the system says of the open file. The shared folder is not in the data folder or above it.
- `GET /status` names `gideon` among the ways to a yes.
- **Before it goes on, for a yes to more than one booking** (decided 29 December 2026, for the page of a group in Gideon; "What is still to be decided" in `docs/BOOKS.md` of gideon-app): a box that was
  unticked stays so, also after opening something else and coming back, and the page says how many of the group cannot be undone (`for_good` says it of each).
- **Not built:** that `account rights` refuses to raise a level. It writes in the data folder, so with a user of its own only root and the server itself can give it, and root is who has to be able to.

It is built and stays off ("As which user it runs" above says why).

### Beside the question in the chat

`eb-mcp-server yes on` is the other switch, decided 29 December 2026: the server keeps running as the user of the agents, the question in the chat stays, and a yes in Gideon is a second way. **The first of the two counts.**

- **It is for `booking` alone** (`owner/switch.rs`, `BOOKINGS`; `yes.json` in the data folder), and `Yeses::checker_of` is the one place that chooses, as for step F. `right` is not in it: that has a switch of its own (`RIGHTS`, `eb-mcp-server rights on`), since with such a yes agents can come to book without a question. It is no `--owner-approval`: `Yeses::alone` stays false, so nothing of the chat closes.
- **Who can put it on.** The switch is a file in the data folder, so the user of the server can write it, and so can an agent that runs as that user. That gives nobody a yes: the signature is checked by `gideon-yes`, a program of root, and the switch counts only while nobody but root can change that program. That the list of keys is of root as well is looked at by `gideon-yes` itself, at each check.
- **One lock.** A yes takes the proposal out of what waits, whoever gives it (`Approvals::approve`). The second does nothing, and hears what came of the first: a client that the proposal has its yes, given in Gideon and when (no error, for an agent tries those again), and Gideon the outcome itself. It waits for that when the other one is still on its way. **`not_done` is only for what surely did not go**: of another version than was signed that was carried out Gideon hears `not_known`.
- **After a restart** a yes that broke off counts what was carried out for its own only when the history says that it was by that very yes (`Detail::yes`, its ticket) and to that version. Else that is `not_known`.
- **It is for the company as it was signed.** The proposal keeps whose sign-in it was asked for (`proposals::identity`), and so does the session. The gate holds both against the list right before each request, of every change: with other sign-in details in between nothing leaves, it ends as refused and says so. A session of the sign-in of before ends.
- **The question that is open** hears of the yes at once (`Approvals::hears_a_yes`), before the change went out, and is taken back with `notifications/cancelled`. rmcp sends that over the stream that is of no one call, as a rule, and not over the one of the question. A client that has no such stream open sees the question go when the call ends. A yes in a window or in another conversation does the same.
- **What the question says of it** ("Je kunt dit ook in Gideon goedkeuren, op je telefoon") stands in it only while a yes counts there and the socket is on (`AppState::also_in_gideon`), and only when it takes no question more.
- **Too long for a question** is refused at once, as before, with what can be done: ask it in smaller parts. It waits for Gideon only when somebody can approve it there: the yes is on, and the app on the phone said that it draws a booking (`draws`, that comes with every `prepare`; `AppState::draws_in_gideon`). That is kept in memory alone, so after a start of the server nothing too long waits until the app was used once. When the switch goes off while one waits, `akkoord_status` says that nobody can approve it and what can be done (`niemand_kan_goedkeuren`).
- **A yes that could not be carried out** (nobody signed in, a stop, over by then) says that: there was a yes, it is used up, and why nothing went. Never that nobody answered.
- **Off counts at once**, also for a yes that is being checked at that moment: it is looked at once more when the program answered, and the ticket stays. One that was taken before goes on.

### To try it

The real server with its socket, its yes and its stop, and a stand-in in the place of e-Boekhouden. It is a test that runs by hand, so it is in no release, and nothing leaves the computer:

```sh
cd src-tauri && cargo test -p eb-mcp-core --lib -- --ignored --nocapture a_server_to_try_it_with
```

It says where its socket is, the file with its secret, and a folder. A file in that folder with a word for its name does something, and is gone when it is done: `on` and `off` (a yes to a booking), `cannot-write` (a stop that comes after it cannot be written down, so `kept` is false) and `can-write`, `damage`, `go-on` (as `eb-mcp-server resume`), `more` (a booking and a mail that wait) and `end`. With `EB_MCP_TRIAL_CHECKER=<path>` that program checks each yes, as `gideon-yes` does; without it a yes is good when its signature is the word `good`. The token of its MCP server is another one each time, and it reads no file of yours.

## Step G: a bank statement the owner gives

The contract is `contract/statement-import` of gideon-app, the reasons are in its `docs/STATEMENT-IMPORT.md`. Here it is `owner/imports.rs`.

- **One road.** What the owner gives goes by the tool `afschrift_inlezen` up to where it waits (`EbMcp::run_for_owner`, with `ForOwner` in the context of the call), and after his yes that tool runs again as for everything else. `Statement::giver` says whose it is, and is kept with it.
- **The rights are not about it.** `approve`, `allowed_now` and `check_accounts` pass it, all three by `Proposal::is_of_the_owner` or the same of the run. Another sign-in, a company that is gone and a stop count as ever. `ways` is `gideon` alone.
- **No agent reaches it.** `call_tool` answers every tool that names its number as if there were none (`voorstel_id` and `voorstel_ids`), and every number that is not there yet, for it can be his a moment later, the lists of `akkoord_status` and `voorstel_tonen` leave it out, and an agent that proposes the same file hears that it is there and nothing of it. Taking back and a yes in a chat look at it once more under the lock: it can have come up since the call was looked at.
- **The selection** is changed by `statement_edit_shown`, for the version and the word that were shown, all of a call or none. The window of the app goes by the same function.
- **The same file on the same account** waits once (`same_file`): under the lock of the queue, at putting one up and at choosing another account. One that ended `onbekend` counts until the owner looked, and is in the way of every yes as well (`in_the_way`): an account that is gone at e-Boekhouden puts one that waits on another. One of before 0.19.0 that ended so does not say which file it was, so it counts for every file of its company.
- **What was read in before** (`imported.rs`): a file for each account, by its number at e-Boekhouden and not by the company here, with of each import the SHA-256 of its file, and of each line that went its number in the file and a hash, with which one it was of the lines that say the same. Written right before the first request. An import that surely did not go counts for nothing (`Approvals::may_have_gone`) and is struck off. Which one it was is known by its number and its moment together, for after a lost history the numbers begin again. The last look and the writing down are one step (`goes_as_seen`), for two companies here can be one administration: who comes second does not go. It is looked up when one is put up, opened, asked for and at the look after the yes: what says more by then than what was signed waits again as another version, and with a line that was read in before `ontdubbelen` cannot be off.
- **The edition** goes up with the first change after `hand-out` or `prepare`, whatever made the change. It is kept with the statement.
- **The yes** is form 2 of `booking` (`booking::IMPORT`). It is made once more while the queue is held, so nothing in it may ask the queue for something (`approvals::Same`): that would wait for itself.
- **After the end** the history keeps how it was, with the lines that went (`Detail::sheet`), for as long as its other contents. Of one that did not go it keeps the numbers and no lines.
- **The lines are worked out once** for what the statement is (`Worked`), since the queue is held while somebody asks how one stands.

`GET /sent` counts what surely went out by mail in a time, for the dashboard of Gideon. Null when one in it has an end that nobody knows, and for a time of which the history lost something (`lost`): it was cleared, or it was full.

## Step F: taking a company away

The form is `contract/manage` of gideon-app, form 1 of `books`: `POST /manage/prepare`, `/manage/confirm` and `/manage/less` (`owner/away.rs`). It is a yes as those of step D, with the same tickets and the same stop, and with two things of its own.

- **A check and a switch apart** (`owner/switch.rs`, `yes::Apart`). `Yeses::checker_of` is the one place that says with what a yes to an action is checked: `manage_books` has its own, `test` and `resume` have one that is on wherever the program of root is there, and every other action has the one of `--owner-approval`, or of `yes on` where that is for it. So neither being on lets anything through of the other, and a
  test tries each action against each of the three. The switch is `manage.json` in the data folder, that `eb-mcp-server manage on` writes. It counts only while nobody but root can change `gideon-yes`. `GET /companies` says whether it is on, as `takes_away`.
- **What it is worth.** A program that runs as the user of the server can write that file, and the list of companies as well. So it adds no way for such a program, and guards nothing against one. It is there for a mistake, and for somebody at the page of Gideon without the password.

**What was shown is what goes.** The statement says the company, how many proposals wait, each right that agents have and whether it is signed in. Its `mark` is over which proposals wait in which version, over the levels and how often one went down. At the yes all of it is made anew under the lock of the list and the lock of the
proposals (`Approvals::hold`), and both are held until the list is on the disk: nothing can come up, begin or end in between. Anything else than what was shown is `not_done` with `changed`.

**The order.** 1. That this password has to go is written down (`passwords-to-go.json`), under the lock of the list, as is striking it off. 2. The list, without the company. When that cannot be written nothing went: `cannot_keep`. When it stands there and only the last step of writing it failed, the outcome is `not_known`, and the password waits for the next start. 3. What waits is refused, under the same lock. 4. The session ends. 5. The password goes. When it does not, the outcome is `done` with `password_left`,
and each start of a server tries it again (`away::finish`). A start finds the company still in the list when it stopped before 2, and then its password stays. Without `accounts.json` on the disk no password goes at all.

**A stop** throws every ticket away, so a yes that is being checked at that moment is answered with 409 `no_approval`. `not_done` with `stopped` is for one that comes after the ticket was used.

**Nothing is asked of e-Boekhouden for it.** What it did is in `last_tries` beside the companies, and in the log of the server with the device. The history of approvals has a line for each proposal that was refused by it.

## Tests

No test calls e-Boekhouden: `EbClient` is made with an address of the test itself, and the stand-in of `again/tests.rs` answers. What counts is what reached it (`sent`).

- **0:** each fault of its two tables, as it was found: the scenario, and what reached the stand-in.
- **A:** every value in the request of a tool with facts stands in its words, or in a list in the test of what is not shown, with the reason. The numbers of the reviews for the vat: € 1,01 with 21% in it; 10,30, 10,30 and 10,70 without; a code with another percentage, one of the other
  direction, a memoriaal. A name that changes between proposal and yes sends nothing. The same change with another `label` is the same change. Nothing of the facts is left after 90 days.
- **B:** the real door on a real socket: another secret, another user, an `Origin`, a folder others can write, a second server. Of every call that no request reaches e-Boekhouden, and of all but the look no read either. A no for an older version does nothing; one after the yes stops it before its request, and never after it. A look does not sign in. No route of the
  owner on the TCP port. The answers against the files of `contract/books/` of gideon-app.
- **C:** down, up, both in one call, two at once, and one of another process between reading and writing; a full disk; what waits of a kind that goes off; one attempt is one.
- **D:** of `contract/yes` the examples of a statement and `same`, copied with their commit. The `checks` are for the program that checks, and run where it is made, in gideon-app: here a made-up checker gives each of its answers, `over` too. A checker that is not there, takes too long, says two lines or ends with another code. A ticket twice, twice at once, too late, of another proposal; one
  that `expires` while it waits for its turn; a proposal that changed after `prepare` while the others go; ten of which the fifth fails and the sixth gets no answer; a stop at every moment, also for the chat and for a change without a yes; a right taken back while the yes to raise it is on its way.
- **E:** each part of the ground made wrong on its own; a folder that becomes a link and back all the time while files are read and made; every setting given and still off; and the whole road, from a call that waits to a signature that sends it.
- Each guard has a test that falls when the guard is taken out. Not that the second clock goes on while the machine sleeps: no test makes it sleep, that is from the manuals of macOS and Linux.

## What can go wrong

| | What holds it |
|---|---|
| A fact is another thing than what is sent | Both are made from the same values in one place, and a test holds the cents against the request |
| Two clients share a batch | Every proposal is shown with its company, and a yes names each |
| A screen hides a warning | `warnings` apart, agreed with G6 |
| An extra read for each booking uses up the 60 a minute | One, and at most ten. Fourteen bookings of a bank line are 70 calls: the last ones wait for their turn and are not given up |
| Agents use up the 60 a minute, so a yes finds no turn | It waits 75 seconds, and then the proposal waits again. No share is kept apart: that is for when it is seen to happen |
| The history file grows | The facts are at most what the words are; the limits of the history stay |
| Somebody lowers and another raises at once | One lock |
| Gideon is taken over | It can read, refuse, send back, lower, sign in and sign out. A remark it sends back is read by an agent as words of the owner, and what stands on `auto` can be done with that. It cannot approve, raise or read a password |

## What was not chosen

- **Facts in `Built`:** 109 places that would say `None`.
- **Working the vat out and showing it always:** by what e-Boekhouden takes more lines together before it rounds was not seen.
- **Reading the pdf at the proposal:** it may mark an invoice as printed.
- **Drawing the paper here:** a program that holds the books should not open a pdf of a stranger. Gideon does it, apart.
- **One crate for the door, shared with mail-mcp:** the better end, but two repositories would wait for a third. The copy says where it comes from, and an issue says that they become one.
- **A look at everything in `prepare`:** fourteen bookings would take minutes of a statement that lives five, and the look after the yes is the one that counts.
- **The layout of an invoice among what a mail depends on:** it opens an editor session at e-Boekhouden for each mail. That it never changes without a yes closes the same hole.
- **The calls of the owner on the TCP port with another token:** every agent behind Hando reaches that port.
- **A yes by the secret of the socket:** whoever takes over Gideon could then book.
- **Checking the signature here:** one program of root does it for every server, so there is one place where it can be wrong.

## For the owner

Nothing is open. What goes without a yes (`auto`) was the last question: on 28 December 2026 the owner set booking to `ask` at every company, so no booking goes by itself now.
