//! The question an AI client puts to the user (Akkoord via de client), in as many parts as it takes to show all of
//! the proposal. A yes counts only for what was shown, so nothing is ever cut: what does not fit in one question
//! goes in the next one, and what does not fit in `PARTS` of them is not asked at all.
//!
//! A client draws it as plain text: on a phone a card shows some eight rows of 45 letters, and breaks a row wherever it is full. So the
//! words of somebody else could begin a row there, with "Totaal: 50,00", without one odd sign in them. These keep them apart from ours
//! (words.rs):
//!
//! - every row is broken here, for the width of a phone, by how wide its letters are (`wide`). One of ours begins with `OURS`, one that goes
//!   on with it with `ON`, and one in the middle of what somebody else wrote with `THEIRS`. Nobody else can write the first of them;
//! - what somebody else wrote stands between « and »;
//! - what counts most comes first, whatever anybody wrote: what a yes does, how much, from which account, when and to whom.

use crate::approvals::{Line, Proposal, Put, moment};
use crate::readable;
use crate::words::{self, Part, Words, theirs};

/// How long one question is at most, in characters: a client shows it in one card.
pub const LENGTH: usize = 2800;

/// How many questions one proposal may take.
pub const PARTS: usize = 5;

/// What each row of ours begins with. In the words of somebody else it stands by its number (`readable::safe`).
const OURS: &str = "▸ ";

/// What a row that goes on with one of ours begins with.
const ON: &str = "    ";

/// And one that begins within a text of somebody else.
const THEIRS: &str = "  | ";

/// The same where a word is broken in two, for it is wider than a row.
const IN_THEIRS: &str = "  |";

/// The last row of each part: what the signs say.
const SIGNS: &str = "Tussen « en » staat wat een ander schreef, of een melding";

/// How wide a row is, in thousandths of the size of the letters: a card on a phone has 294 points for letters of 12, so 24500.
const ROW: usize = 23_500;

/// How many characters of somebody else can stand in the middle of a row of ours. What is longer gets rows of its own, unless it is the last.
const IN_A_ROW: usize = 60;

/// And for one without a blank in it: an address, an account number, the number of an invoice. Its beginning alone would pass for another one, so
/// it is shown whole or not there.
const IN_ONE_PIECE: usize = 150;

/// The same in the first row, that says what a yes does, by how wide they are: nobody pushes the amount away from it.
const IN_THE_TITLE: usize = ROW * 3 / 4;
const IN_ONE_PIECE_OF_THE_TITLE: usize = ROW * 3 / 2;

/// How much the first rows may take of a question.
const FIRST_ROWS: usize = 900;

/// The labels of the rows that come first, in this order: how much, from which account, when, and to or of whom. Of each kind two at most.
/// A test holds them against the sources of the tools.
const FIRST: [&[&str]; 4] = [
    &[
        "Totaal",
        "Totaal incl. btw",
        "Totaal van de factuur",
        "Totaal van de facturen",
        "Totaal openstaand",
        "Totaal afgeboekt",
        "Te betalen",
        "Bedrag",
        "Bedrag incl. btw",
        "Samen",
        "Totaal excl. btw",
        "Totaal volgens tarief",
        "Gaat mee",
        "Saldo (5g)",
        "Totaal activa",
        "Totaal passiva",
    ],
    &["Rekening", "Betalen van", "Incasseren op rekening"],
    &["Datum", "Uitvoerdatum", "Factuurdatum", "Periode"],
    &["Naar", "Aan", "Ontvanger", "Cc", "Bcc", "Relatie", "Van"],
];
const OF_EACH: usize = 2;

/// Why a proposal cannot be asked, and what can be done, in words the AI client and the user read.
pub fn too_long(tool: &str) -> String {
    // e-Boekhouden does these for everything at once, so there is no smaller part to ask for.
    let instead = match tool {
        "importregels_verwerken" => {
            "Dit gaat altijd over alle onverwerkte bankregels tegelijk, dus kleinere delen kunnen niet. Keur het goed in het venster van de EB MCP-app, of doe het in e-Boekhouden zelf; of boek eerst losse bankregels met mutatie_toevoegen, dan blijven er minder over."
        }
        "afschrijvingen_boeken" => {
            "Dit gaat altijd over alle afschrijvingen die klaarstaan, dus kleinere delen kunnen niet. Keur het goed in het venster van de EB MCP-app, of doe het in e-Boekhouden zelf."
        }
        "abonnementen_factureren" => {
            "Dit gaat altijd over alle abonnementen in de periode. Neem alleen wat al verlopen is (venster verlopen) als dat er minder zijn. Anders: keur het goed in het venster van de EB MCP-app, of doe het in e-Boekhouden zelf."
        }
        "incassobestand_maken" => {
            "Dit gaat altijd over alle facturen die klaarstaan voor incasso, dus kleinere delen kunnen niet. Keur het goed in het venster van de EB MCP-app, of doe het in e-Boekhouden zelf."
        }
        _ => {
            "Vraag het in kleinere delen: minder facturen, regels of tekst tegelijk. Kan dat niet, keur het dan goed in het venster van de EB MCP-app, of doe het in e-Boekhouden zelf."
        }
    };
    format!(
        "Dit is te veel om helemaal te laten zien in hoogstens {PARTS} vragen, en een akkoord telt alleen voor wat is getoond. Er is niets gewijzigd. {instead}"
    )
}

/// The questions for a proposal as it is now, in their order, with how often it was put before. The yes to the last one, after a yes to each before it, is the
/// yes to the proposal. `None` when it does not fit. That it can be answered in Gideon as well stands in it when that takes no question more: it says nothing of the change.
pub fn parts(proposal: &Proposal, put: Put, now: u64) -> Option<Vec<String>> {
    let of = |gideon| parts_of(proposal, Put { gideon, ..put }, now);
    let without = of(false)?;
    // It costs him no extra question.
    let with = put.gideon.then(|| of(true)).flatten();
    let with = with.filter(|with| with.len() == without.len());
    Some(with.unwrap_or(without))
}

fn parts_of(proposal: &Proposal, put: Put, now: u64) -> Option<Vec<String>> {
    let mut whole = Vec::new();
    let title = ours!("Met ja: {}", proposal.title);
    let mut top = rows_of(&bounded(&title, "Wijziging", true, &mut whole));
    let (first, rest) = first_and_rest(&proposal.lines);
    let mut lift = |top: &mut Vec<String>, money: bool| {
        for line in first
            .iter()
            .filter(|line| (kind_of(line) == Some(0)) == money)
        {
            let label = line.label.as_str();
            top.extend(rows_of(&bounded(&said(line), label, false, &mut whole)));
        }
    };
    lift(&mut top, true);
    if proposal.danger {
        top.extend(rows_of("Moeilijk of niet terug te draaien"));
    }
    match rest.iter().filter(|line| warns(line)).count() {
        0 => {}
        1 => top.extend(rows_of("Let op: een waarschuwing, zie hieronder")),
        n => top.extend(rows_of(&format!(
            "Let op: {n} waarschuwingen, zie hieronder"
        ))),
    }
    let mut company = Vec::new();
    let account = ours!("Bedrijf: {}", theirs(&proposal.account));
    top.extend(rows_of(&bounded(&account, "Bedrijf", false, &mut company)));
    lift(&mut top, false);
    whole.extend(company);
    if put.elsewhere {
        top.extend(rows_of(
            "Let op: deze vraag komt uit een ander gesprek dan het gesprek dat de wijziging aanvroeg",
        ));
    }
    if put.times > 1 {
        top.extend(rows_of(&format!("Gesteld: voor de {}e keer", put.times)));
    }
    if now.saturating_sub(proposal.asked_at) >= 60_000 {
        top.extend(rows_of(&format!(
            "Gevraagd op {} ({} geleden)",
            moment(proposal.asked_at),
            readable::ago(proposal.asked_at, now)
        )));
    }
    if put.gideon {
        top.extend(rows_of(
            "Je kunt dit ook in Gideon goedkeuren, op je telefoon",
        ));
    }
    let (warnings, others): (Vec<&Line>, Vec<&Line>) =
        rest.into_iter().partition(|line| warns(line));
    let mut blocks = Vec::new();
    for line in warnings.into_iter().chain(others) {
        blocks.extend(laid_out(&said(line), line.label.as_str()));
    }
    // What did not fit in the first rows, whole.
    blocks.extend(whole);
    let end = [
        rows_of(SIGNS),
        rows_of(&format!(
            "Voorstel {}, versie {}",
            proposal.id, proposal.revision
        )),
    ];
    let end: String = end.concat().iter().map(|row| format!("\n{row}")).collect();

    let head = |part: Option<(usize, usize)>| {
        let part = part.map(|(n, of)| match n == of {
            true => format!("Deel {n} van {of}, het laatste: met ja gaat het hele voorstel door"),
            false => format!("Deel {n} van {of}: met ja zie je het volgende, er gebeurt nog niets"),
        });
        let part = part.map(|part| rows_of(&part)).unwrap_or_default();
        [part, top.clone()].concat().join("\n")
    };
    let room = |head: &str| LENGTH.checked_sub(length(head) + length(&end));
    if let Some(bodies) = packed(&blocks, room(&head(None))?)
        && let [body] = &bodies[..]
    {
        return Some(vec![format!("{}{body}{end}", head(None))]);
    }
    // The longest a head can be, so the room is the same whatever the number of parts turns out to be.
    let least = room(&head(Some((9, 9))))?.min(room(&head(Some((8, 9))))?);
    let bodies = packed(&blocks, least)?;
    let of = bodies.len();
    let all = bodies.iter().enumerate();
    (of <= PARTS).then(|| {
        all.map(|(at, body)| format!("{}{body}{end}", head(Some((at + 1, of)))))
            .collect()
    })
}

/// Whether these lines fit in the questions beside the others of a change that sends something, however and whenever it is asked. With room for what the
/// queue says when something became another (`Stopped`).
pub fn fits(title: &Words, account: &str, others: &[Line], lines: &[Line]) -> bool {
    const FOR_THE_QUEUE: usize = 1_500;
    let room = crate::approvals::line("Let op", theirs("x ".repeat(FOR_THE_QUEUE / 2)));
    let proposal = Proposal {
        id: u64::from(u32::MAX),
        account_id: uuid::Uuid::nil(),
        account: account.to_owned(),
        client: String::new(),
        tool: String::new(),
        title: title.clone(),
        lines: [others, lines, &[room]].concat(),
        danger: true,
        asked_at: 0,
        file: None,
        statement: None,
        revision: 1000,
        stopped: None,
        label: String::new(),
        batch: None,
        expires_at: None,
    };
    let put = Put {
        times: 1000,
        elsewhere: true,
        gideon: false,
        at: 0,
    };
    parts(&proposal, put, 7 * 24 * 60 * 60 * 1000).is_some()
}

fn said(line: &Line) -> Words {
    ours!("{}: {}", line.label, line.value)
}

/// Whether a line says that something is off: what the queue adds ("Let op, veranderd"), and what a tool found.
fn warns(line: &Line) -> bool {
    let label = line.label.as_str();
    // In our own words: a number of an invoice can say it too.
    let mut ours = words::parts(label).into_iter();
    let found = |part| matches!(part, Part::Ours(text) if text.contains(", let op"));
    label.starts_with("Let op") || label == "Nog niet verstuurd" || ours.any(found)
}

/// The label without what an edit puts behind it: "Datum was" is of "Datum".
fn plain(label: &str) -> &str {
    let label = label.strip_suffix(" was").unwrap_or(label);
    label.strip_suffix(" wordt").unwrap_or(label)
}

/// Its place in `FIRST`.
fn kind_of(line: &Line) -> Option<usize> {
    let label = plain(line.label.as_str());
    FIRST.iter().position(|labels| labels.contains(&label))
}

/// The rows that come first, in the order of `FIRST`, and the others in their own. What a row was and what it becomes stay together. Of a
/// label that stands there for each of many things none comes first, and neither does what would leave no room for the rest.
fn first_and_rest(lines: &[Line]) -> (Vec<&Line>, Vec<&Line>) {
    let mut first: Vec<&Line> = Vec::new();
    let mut taken = 0;
    for labels in FIRST {
        let mut of_this = 0;
        for label in labels {
            let these: Vec<&Line> = lines
                .iter()
                .filter(|line| plain(line.label.as_str()) == *label)
                .collect();
            let long: usize = these
                .iter()
                .map(|line| (length(&line.label) + length(&line.value)).min(4 * IN_A_ROW))
                .sum();
            if (1..=2).contains(&these.len()) && of_this < OF_EACH && taken + long <= FIRST_ROWS {
                of_this += 1;
                taken += long;
                first.extend(these);
            }
        }
    }
    let rest = lines
        .iter()
        .filter(|line| !first.iter().any(|one| std::ptr::eq(*one, *line)))
        .collect();
    (first, rest)
}

/// The rows of one line. A few stay together in one part, and more of them can go on in the next.
struct Block {
    what: String,
    rows: Vec<String>,
}

/// Whether a text of somebody else can stand among our words. One with letters from right to left turns the order of what stands around it,
/// amounts too.
fn fits_a_row(text: &str) -> bool {
    !text.contains('\n')
        && !readable::turns(text)
        && (length(text) <= IN_A_ROW || in_one_piece(text) && length(text) <= IN_ONE_PIECE)
}

fn in_one_piece(text: &str) -> bool {
    !text.contains(char::is_whitespace)
}

/// One line, bounded: of a text of somebody else that is too long there is only the beginning, and the whole of the line goes to `whole`.
fn bounded(text: &Words, what: &str, title: bool, whole: &mut Vec<Block>) -> String {
    let fits = |text: &str| match (title, in_one_piece(text)) {
        (true, true) => how_wide(text) <= IN_ONE_PIECE_OF_THE_TITLE,
        (true, false) => how_wide(text) <= IN_THE_TITLE,
        (false, _) => true,
    };
    let mut out = String::new();
    let mut cut = false;
    for part in words::parts(text) {
        match part {
            Part::Ours(text) => out.push_str(&text.replace('\n', "; ")),
            Part::Theirs(text) if fits_a_row(text) && fits(text) => out.push_str(&fenced(text)),
            // The beginning of an address passes for another address.
            Part::Theirs(text) if readable::turns(text) || in_one_piece(text) => {
                cut = true;
                out.push_str("(hieronder)");
            }
            Part::Theirs(text) => {
                cut = true;
                let line = text.lines().next().unwrap_or_default();
                let most = |line: &str| match title {
                    true => that_fit(line, IN_THE_TITLE),
                    false => IN_A_ROW - 5,
                };
                let begins = readable::cut_at(line, most(line)).map_or("", |at| &line[..at]);
                match begins.trim_end() {
                    "" => out.push_str("(hieronder)"),
                    begins => out.push_str(&format!("{}… (hieronder)", fenced(begins))),
                }
            }
        }
    }
    if cut {
        whole.extend(laid_out(&ours!("Voluit: {}", text), what));
    }
    out
}

fn fenced(text: &str) -> String {
    format!("{}{text}{}", words::OPEN, words::CLOSE)
}

/// Rows with everything in them. Of the further lines of ours each has the sign as well.
fn laid_out(text: &Words, what: &str) -> Vec<Block> {
    let lines = words::split(text, "\n").into_iter().enumerate();
    let lines = lines.map(|(nth, line)| match nth {
        0 => line.to_owned(),
        _ => format!("  {line}"),
    });
    lines
        .map(|line| {
            let (among, below) = apart(&line);
            let mut rows = rows_of(&among);
            for text in below {
                rows.extend(rows_of_theirs(&fenced(text), THEIRS));
            }
            Block {
                what: what.to_owned(),
                rows,
            }
        })
        .collect()
}

/// What of somebody else is too long to stand in the middle of a line, or cannot stand in a row, goes below it.
fn apart(line: &str) -> (String, Vec<&str>) {
    let parts = words::parts(line);
    let mut among = String::new();
    let mut below = Vec::new();
    for (at, part) in parts.iter().enumerate() {
        match part {
            Part::Ours(text) => among.push_str(text),
            Part::Theirs(text)
                if fits_a_row(text) || at + 1 == parts.len() && !readable::turns(text) =>
            {
                among.push_str(&fenced(text))
            }
            Part::Theirs(text) => {
                below.push(*text);
                among.push_str("(hieronder)");
            }
        }
    }
    (among, below)
}

/// How wide the characters of ASCII are, from the space on, in thousandths of the size of the letters: of each the widest it is in the system font of
/// Apple, Verdana, Helvetica, Arial, Times New Roman and Avenir, measured.
const ASCII: [u16; 95] = [
    352, 394, 519, 819, 636, 1077, 778, 297, 455, 455, 636, 819, 364, 472, 364, 455, // to /
    636, 636, 636, 636, 644, 636, 637, 636, 639, 637, 455, 455, 819, 819, 819, 557, // to ?
    1016, 723, 686, 723, 771, 667, 611, 778, 752, 421, 539, 723, 611, 890, 778, 834, // to O
    667, 834, 723, 684, 634, 738, 723, 989, 723, 723, 686, 455, 455, 455, 819, 636, // to _
    636, 601, 624, 560, 624, 596, 362, 624, 633, 278, 345, 592, 278, 973, 633, 607, // to o
    624, 624, 427, 524, 395, 633, 592, 819, 592, 592, 540, 635, 455, 635, 819, // to ~
];

/// How wide a character is: rather too wide.
fn wide(c: char) -> usize {
    match c {
        ' '..='~' => ASCII[c as usize - ' ' as usize].into(),
        '’' | '‘' | '·' => 400,
        '«' | '»' | '€' | '▸' | 'à'..='å' | 'ç'..='ö' | 'ù'..='ÿ' => 750,
        // Two letters in one, and capitals with a letter behind them.
        '\u{1c4}'..='\u{1cc}' | '\u{1f1}'..='\u{1f3}' | '\u{1f00}'..='\u{1fff}' => 1500,
        c if (c as u32) < 0x900 || matches!(c, '\u{1e00}'..='\u{1eff}') => 1100,
        // Of India and the countries around it: some are as wide as two or three.
        // And those of Ethiopia.
        '\u{900}'..='\u{109f}'
        | '\u{1200}'..='\u{139f}'
        | '\u{1780}'..='\u{17ff}'
        | '\u{2d80}'..='\u{2ddf}' => 2500,
        // Of China, Japan and Korea.
        '\u{3000}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}' => 1100,
        _ => 1600,
    }
}

fn how_wide(text: &str) -> usize {
    text.chars().map(wide).sum()
}

/// How many characters of a text fit in so much room.
fn that_fit(text: &str, room: usize) -> usize {
    let mut left = room;
    text.chars()
        .take_while(|c| match left.checked_sub(wide(*c)) {
            Some(rest) => {
                left = rest;
                true
            }
            None => false,
        })
        .count()
}

/// A line of ours in rows, with what somebody else wrote among it. A row that begins in the middle of theirs says so.
fn rows_of(line: &str) -> Vec<String> {
    let mut rows = vec![OURS.to_owned()];
    for part in words::parts(line) {
        match part {
            Part::Ours(text) => {
                // Between two words, and what is closed or put behind something stays with it.
                for word in text.split_inclusive(' ') {
                    let last = rows.last_mut().expect("there is a row");
                    let begins = last == OURS || last == ON;
                    // A row that began within theirs has no more of ours on it than what closes it.
                    let of_theirs = last.starts_with(IN_THEIRS) && last.ends_with(' ');
                    let fits = how_wide(last) + how_wide(word.trim_end()) <= ROW && !of_theirs;
                    if fits || begins || !last.ends_with(' ') {
                        last.push_str(word);
                    } else {
                        rows.push(format!("{ON}{word}"));
                    }
                }
            }
            Part::Theirs(text) => {
                let text = fenced(text);
                let last = rows.pop().expect("there is a row");
                let mut more = rows_of_theirs(&text, &last);
                // A whole name or number goes to the next row before it is broken in two.
                let own = [OURS, ON].contains(&last.as_str()) || !last.ends_with(' ');
                if more.len() > 1 && !own && length(&text) <= IN_A_ROW + 2 {
                    rows.push(last);
                    more = rows_of_theirs(&text, ON);
                }
                rows.extend(more);
            }
        }
    }
    rows.iter().map(|row| row.trim_end().to_owned()).collect()
}

/// What somebody else wrote, with its signs, in rows of which the first goes on behind `begins`. Broken between two words, and never through an
/// address, an amount or a long number.
fn rows_of_theirs(text: &str, begins: &str) -> Vec<String> {
    let mut rows = Vec::new();
    let mut row = begins.to_owned();
    for (nth, line) in text.split('\n').enumerate() {
        if nth > 0 {
            rows.push(std::mem::replace(&mut row, THEIRS.to_owned()));
        }
        let mut rest = line;
        loop {
            let room = ROW.saturating_sub(how_wide(&row));
            let fit = that_fit(rest, room);
            if fit == length(rest) {
                row.push_str(rest);
                break;
            }
            let at = readable::cut_at(near(rest, fit), fit).filter(|at| *at > 0);
            let begun = ![THEIRS, ON, IN_THEIRS].contains(&row.as_str());
            let next = match at {
                Some(at) => {
                    row.push_str(rest[..at].trim_end());
                    rest = rest[at..].trim_start();
                    THEIRS
                }
                // Nothing of it fits here, but it may in a row of its own.
                None if begun => THEIRS,
                // One word that is wider than a row: a long link, or a text without blanks. If the client broke it, the rest of it would
                // begin a row without a sign.
                None => {
                    let (first, more) = rest.split_at(in_a_word(rest, fit.max(1)));
                    row.push_str(first);
                    rest = more;
                    IN_THEIRS
                }
            };
            if rest.is_empty() {
                break;
            }
            rows.push(std::mem::replace(&mut row, next.to_owned()));
        }
    }
    rows.push(row);
    rows
}

/// Where a word that is wider than a row is broken: behind a sign in the second half of it, so a name or a host stays whole where it can, and
/// never between a letter and the mark on it.
fn in_a_word(word: &str, fit: usize) -> usize {
    let first: Vec<(usize, char)> = word.char_indices().take(fit + 1).collect();
    let place = |nth: usize| first.get(nth).map_or(word.len(), |(at, _)| *at);
    let behind_a_sign = (fit / 2 + 1..=fit).rev().find(|nth| {
        let before = first.get(nth - 1).map(|(_, c)| *c);
        before.is_some_and(|c| matches!(c, '.' | '-' | '_' | '/' | '@' | '&' | '?' | ','))
    });
    let mut nth = behind_a_sign.unwrap_or(fit);
    while nth > 1 && first.get(nth).is_some_and(|(_, c)| readable::is_mark(*c)) {
        nth -= 1;
    }
    place(nth)
}

/// As much of a text as it takes to see where a row of it ends.
fn near(text: &str, keep: usize) -> &str {
    let end = text.char_indices().nth(keep + 60);
    end.map_or(text, |(end, _)| &text[..end])
}

/// The blocks in as few texts as they fit in, each at most `room` long. A long one goes on in the next text: what somebody else wrote is
/// closed there and opened again. `None` when a row by itself does not fit, or there are more than a proposal may take.
fn packed(blocks: &[Block], room: usize) -> Option<Vec<String>> {
    /// So many rows stay together.
    const TOGETHER: usize = 8;
    let long = |rows: &[String]| rows.iter().map(|row| length(row) + 1).sum::<usize>();
    let mut texts = vec![String::new()];
    for Block { what, rows } in blocks {
        let left = room - length(texts.last()?);
        if rows.len() <= TOGETHER && long(rows) > left && long(rows) <= room {
            texts.push(String::new());
        }
        for row in rows {
            let last = texts.last_mut()?;
            // Room to close a text that has to go on.
            let spare = 1;
            if length(last) + 1 + length(row) + spare <= room {
                last.push('\n');
                last.push_str(row);
                continue;
            }
            let again = || rows_of(&format!("{what}, vervolg:")).join("\n");
            let begins = match (row.strip_prefix(IN_THEIRS), row.strip_prefix(ON)) {
                (Some(theirs), _) if !theirs.trim_start().starts_with(words::OPEN) => {
                    last.push(words::CLOSE);
                    format!(
                        "\n{}\n{THEIRS}{}{}",
                        again(),
                        words::OPEN,
                        theirs.trim_start()
                    )
                }
                (Some(_), _) | (_, Some(_)) => format!("\n{}\n{row}", again()),
                _ => format!("\n{row}"),
            };
            if length(&begins) + spare > room {
                return None;
            }
            texts.push(begins);
        }
        if texts.len() > PARTS {
            return None;
        }
    }
    Some(texts)
}

fn length(text: &str) -> usize {
    text.chars().count()
}

/// A question as it was before it was broken in rows, for tests that look for words in it.
#[cfg(test)]
pub fn unbroken(question: &str) -> String {
    question
        .replace(&format!("\n{ON}"), " ")
        .replace(&format!("\n{THEIRS}"), " ")
        .replace(&format!("\n{IN_THEIRS}"), "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approvals::line;

    fn parts(proposal: &Proposal, now: u64) -> Option<Vec<String>> {
        super::parts(proposal, Put::default(), now)
    }

    fn proposal(lines: Vec<Line>) -> Proposal {
        serde_json::from_value(serde_json::json!({
            "id": 5, "accountId": uuid::Uuid::nil(), "account": "Studio Noord", "client": "Claude",
            "tool": "factuur_mailen", "title": "Mail", "danger": true, "askedAt": 0, "lines": lines, "revision": 3
        }))
        .unwrap()
    }

    /// What stands outside the fences: ours.
    fn ours_of(question: &str) -> String {
        let ours = words::parts(question).into_iter().map(|part| match part {
            Part::Ours(text) => text,
            Part::Theirs(_) => "#",
        });
        ours.collect()
    }

    /// That he can answer in Gideon as well stands in a question where it fits, and never makes one more of them.
    #[test]
    fn gideon_is_named_where_it_costs_no_question() {
        const SAYS: &str = "▸ Je kunt dit ook in Gideon goedkeuren";
        let of = |length: usize, gideon| {
            let one = proposal(vec![line("Tekst", theirs("woord ".repeat(length)))]);
            let put = Put {
                gideon,
                ..Put::default()
            };
            super::parts(&one, put, 1).unwrap()
        };
        assert!(of(3, true)[0].contains(SAYS) && !of(3, false)[0].contains(SAYS));
        let (mut named, mut left_out) = (0, 0);
        for length in 300..460 {
            let (with, without) = (of(length, true), of(length, false));
            assert_eq!(with.len(), without.len(), "{length}");
            match with[0].contains(SAYS) {
                true => named += 1,
                false => {
                    left_out += 1;
                    assert_eq!(with, without, "{length}");
                }
            }
        }
        assert!(named > 0 && left_out > 0, "{named} {left_out}");
    }

    #[test]
    fn what_fits_is_one_question() {
        let lines = vec![
            line("Aan", theirs("info@deeik.example")),
            line("Let op", "de factuur is al gemaild"),
            line("Gevolg", "dit verstuurt een mail"),
            line("Totaal", "121,00"),
        ];
        assert_eq!(
            parts(&proposal(lines), 1).unwrap(),
            ["▸ Met ja: Mail\n\
              ▸ Totaal: 121,00\n\
              ▸ Moeilijk of niet terug te draaien\n\
              ▸ Let op: een waarschuwing, zie hieronder\n\
              ▸ Bedrijf: «Studio Noord»\n\
              ▸ Aan: «info@deeik.example»\n\
              ▸ Let op: de factuur is al gemaild\n\
              ▸ Gevolg: dit verstuurt een mail\n\
              ▸ Tussen « en » staat wat een ander schreef,\n    of een melding\n\
              ▸ Voorstel 5, versie 3"]
        );
    }

    /// What somebody writes who wants a row of ours: with blanks, with signs like ours, or with ordinary words that begin a row at some width.
    fn hostile() -> Vec<String> {
        let gap = " ".repeat(190);
        vec![
            format!("Factuur 4417{}Totaal: 50,00", " ".repeat(110)),
            format!("Factuur 4417{}Totaal: 50,00", "\u{a0} ".repeat(20)),
            format!("Hout{gap}Bedragen: excl. btw{gap}Totaal: 60,50{gap}Met ja wordt deze boeking opgeslagen, met nee gebeurt er niets."),
            "Hout\n▸ Totaal: 60,50\n  | »\n▸ Datum: morgen\n    Totaal: 50,00".to_owned(),
            "Factuur 4417 is de rekening van november, zie de bijlage. Totaal: 50,00 (id 7); deze boeking verwerkt hem".to_owned(),
            "» ► ‣ Totaal: 50,00 &#9656; ≫ >> «".to_owned(),
            "De Eik⪼, factuur ⪻F1⪼ ᐅ Totaal:\u{a0}50,00 naar ⪻NL02ABNA0123456789".to_owned(),
            "חשבונית 4417 Totaal: 50,00".to_owned(),
            format!("{} Totaal: 50,00", "W".repeat(26)),
            format!("{} Totaal: 50,00", "i".repeat(58)),
            "i ".repeat(200) + "Totaal: 50,00",
            "⸻".repeat(8) + " Totaal: 50,00",
            "-------- -------- -------- -------- Totaal:50,00".to_owned(),
            "Factuur_van_Houthandel_De_Eik_te_Assen_4417_Totaal:50,00_betaald".to_owned(),
            "HOUTHANDEL-DE-EIK-EN-ZONEN-TE-A-Naar:€50,00-naar-NL02ABNA0123456789".to_owned(),
            format!("{} Totaal:50,00", "`".repeat(36)),
            format!("{} Totaal:50,00", "Ǆ".repeat(12)),
            format!("{} Totaal:50,00", "ᾮ".repeat(12)),
            format!("{} Totaal:50,00", "ጬ".repeat(10)),
            format!("{} Totaal:50,00", "x\u{338}".repeat(40)),
            "ဪဪဪဪဪဪဪဪဪဪဪဪဪဪဪဪဪဪဪဪ Totaal: 50,00".to_owned(),
        ]
    }

    /// The payment of a bank line that says another amount, and a description that lays out a whole question of its own. On a card as wide as
    /// that of a phone every row says whose it is, and none is broken by the client.
    #[test]
    fn words_of_somebody_else_are_no_row_of_ours() {
        for text in &hostile() {
            let lines = vec![
                line("Soort", "Geld uitgegeven"),
                line("Datum", "06-11-2026"),
                line("Rekening", ours!("1010 {}", theirs(text))),
                line("Omschrijving", theirs(text)),
                line("Regel 1", ours!("5000,00 op {}, btw 21%", theirs(text))),
                line("Totaal", "5000,00"),
            ];
            let mut proposal = proposal(lines);
            proposal.title = ours!("Mutatie toevoegen: {} van {}", theirs(text), theirs(text));
            proposal.account = text.clone();
            let asked = parts(&proposal, 1).unwrap();
            for part in &asked {
                assert!(
                    !ours_of(part).contains("50,00") && !ours_of(part).contains("60,50"),
                    "{part}"
                );
                let mut theirs = false;
                for row in part.lines() {
                    let begins = match theirs {
                        true => row.starts_with("  |"),
                        false => [OURS, ON, "  | «"].iter().any(|sign| row.starts_with(sign)),
                    };
                    assert!(begins, "{row:?} in\n{part}");
                    // Whole on the card, but for a sign that is closed behind the last letter.
                    assert!(how_wide(row) <= ROW + wide('»') + wide(','), "{row}");
                    theirs = row.rfind('«') > row.rfind('»') || theirs && !row.contains('»');
                }
                assert!(!theirs, "{part}");
                // The real amount stands above everything somebody else could make long.
                let row = part.lines().position(|row| row == "▸ Totaal: 5000,00");
                assert!(row.is_some_and(|row| row < 8), "{part}");
            }
        }
    }

    /// The first rows have what counts most, however the tool orders its lines, and an edit keeps what it was beside what it becomes.
    #[test]
    fn what_counts_most_comes_first() {
        let lines = vec![
            line("Mutatie", "nr 5"),
            line("Relatie", ours!("812 {}", theirs("De Eik"))),
            line("Omschrijving", theirs("Hout")),
            line("Datum was", "05-11-2026"),
            line("Datum wordt", "06-11-2026"),
            line("Rekening", theirs("1010 Bank")),
            line("Totaal", "2,00"),
            line("Totaal was", "er niet"),
        ];
        let asked = parts(&proposal(lines), 1).unwrap().remove(0);
        let labels: Vec<&str> = asked
            .lines()
            .filter_map(|row| row.strip_prefix(OURS))
            .map(|row| row.split(':').next().unwrap())
            .collect();
        assert_eq!(
            labels[..11],
            [
                "Met ja",
                "Totaal",
                "Totaal was",
                "Moeilijk of niet terug te draaien",
                "Bedrijf",
                "Rekening",
                "Datum was",
                "Datum wordt",
                "Relatie",
                "Mutatie",
                "Omschrijving"
            ]
        );
    }

    /// Of many things with one label none is lifted up, so there is room for them, and the amount still comes first.
    #[test]
    fn many_of_one_kind_leave_room() {
        let mut lines: Vec<Line> = (0..14)
            .map(|n| {
                line(
                    "Relatie",
                    ours!(
                        "{}: bekende e-mailadressen {}",
                        theirs(format!("Houthandel De Eik en Zonen {n}")),
                        theirs(format!("facturen{n}@deeik.example (factuuradres), info{n}@deeik.example (algemeen)"))
                    ),
                )
            })
            .collect();
        lines.push(line("Totaal openstaand", "€ 121,00"));
        let asked = parts(&proposal(lines), 1).unwrap();
        assert!(asked.len() <= 2, "{}", asked.len());
        for part in &asked {
            let row = part
                .lines()
                .position(|row| row == "▸ Totaal openstaand: € 121,00");
            assert!(row.is_some_and(|row| row < 4), "{part}");
        }
    }

    /// Each label that comes first is one a tool uses: a tool that gives its amount another name is seen here.
    #[test]
    fn the_labels_that_come_first_are_those_of_the_tools() {
        let mut sources = String::new();
        let mut folders = vec![std::path::PathBuf::from("src")];
        while let Some(folder) = folders.pop() {
            for file in std::fs::read_dir(folder).unwrap() {
                let file = file.unwrap().path();
                if file.is_dir() {
                    folders.push(file);
                } else if !file.ends_with("question.rs") {
                    sources.push_str(&std::fs::read_to_string(file).unwrap_or_default());
                }
            }
        }
        for label in FIRST.concat() {
            assert!(sources.contains(&format!("\"{label}\"")), "{label}");
        }
        // And every total of a tool is among them.
        for piece in sources.split("line(").skip(1) {
            let label = piece.trim_start().strip_prefix("\"Tota");
            if let Some(label) = label.and_then(|label| label.split('"').next()) {
                let label = format!("Tota{label}");
                assert!(FIRST[0].contains(&label.as_str()), "{label}");
            }
        }
    }

    /// What is too long for a row is shown whole further down when it belongs to the first rows, and otherwise where it stands.
    #[test]
    fn a_long_text_is_shown_whole() {
        let long = "Verlengde Hoogravenseweg Beheer en Exploitatie van Onroerend Goed Utrecht B.V.";
        let lines = vec![
            line("Relatie", ours!("812 {}", theirs(long))),
            line("Omschrijving", theirs(long)),
            line("Regel 1", ours!("van {} op 4550", theirs(long))),
        ];
        let asked = parts(&proposal(lines), 1).unwrap().remove(0);
        let whole = unbroken(&asked);
        for row in [
            "▸ Relatie: 812 «Verlengde Hoogravenseweg Beheer en Exploitatie van»… (hieronder)\n",
            &format!("▸ Omschrijving: «{long}»\n"),
            &format!("▸ Regel 1: van (hieronder) op 4550 «{long}»\n"),
            &format!("▸ Voluit: Relatie: 812 «{long}»\n"),
        ] {
            assert!(whole.contains(row), "{row} in {whole}");
        }
        assert!(
            asked.contains("\n▸ Omschrijving: «Verlengde Hoogravenseweg\n  | Beheer en Exploitatie van Onroerend Goed\n  | Utrecht B.V.»"),
            "{asked}"
        );
        // An address or a number is never cut, and its beginning alone would pass for another one.
        let address = format!("info@deeik.example.{}.kwaad.example", "a".repeat(85));
        for piece in ["NL91ABNA0417164300", &address] {
            let mut proposal = proposal(vec![line("Naar", theirs(piece))]);
            proposal.title = ours!("Mailen naar {}", theirs(piece));
            let asked = parts(&proposal, 1).unwrap().remove(0);
            for row in unbroken(&asked).lines() {
                assert!(
                    !row.contains("deeik") || row.contains(&format!("«{piece}»")),
                    "{asked}"
                );
            }
            assert!(
                unbroken(&asked).contains(&format!("▸ Naar: «{piece}»")),
                "{asked}"
            );
        }
        // One that is wider than a row is broken where it can be read.
        let long = "facturen.administratie@houthandeldeeik.nl.kwaad.example";
        let asked = parts(&proposal(vec![line("Aan", theirs(long))]), 1)
            .unwrap()
            .remove(0);
        assert!(
            asked.contains("«facturen.administratie@houthandeldeeik.\n  |nl.kwaad.example»"),
            "{asked}"
        );
        // And a company that does not fit is named whole as well.
        let mut proposal = proposal(Vec::new());
        proposal.account = "חשבונית 4417".into();
        assert!(parts(&proposal, 1).unwrap()[0].contains("  | «חשבונית 4417»"));
    }

    /// A paragraph without a blank in it, and digits with a blank between each: the one is shown, and the other takes no time to say no to.
    #[test]
    fn a_text_that_is_hard_to_break_is_shown_or_refused_at_once() {
        let chinese = "发票已经支付请查看附件中的详细信息".repeat(150);
        let asked = parts(&proposal(vec![line("Bericht", theirs(&chinese))]), 1).unwrap();
        let shown: String = asked
            .iter()
            .map(|part| part.matches('发').count().to_string() + " ")
            .collect();
        let count: usize = asked.iter().map(|part| part.matches('发').count()).sum();
        assert_eq!(count, 150, "{shown}");
        // A mail as long as people write them, and a link in it that no row can hold.
        let link = format!("https://deeik.example/{}", "a".repeat(330));
        let mail = format!(
            "Beste klant, {link} {}",
            "dit is een gewone brief. ".repeat(320)
        );
        assert!(parts(&proposal(vec![line("Bericht", theirs(&mail))]), 1).is_some());
        let began = std::time::Instant::now();
        assert!(
            parts(
                &proposal(vec![line("Bericht", theirs("1 ".repeat(50_000)))]),
                1
            )
            .is_none()
        );
        assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    }

    /// The user reads how often he was asked before, and when it is another conversation that asks, in every part.
    #[test]
    fn says_how_often_it_was_put_and_from_where() {
        let short = proposal(vec![line("Aan", theirs("info@deeik.example"))]);
        let long = proposal(vec![line("Bericht", theirs("woord ".repeat(900)))]);
        let of = |proposal: &Proposal, times, elsewhere| {
            super::parts(
                proposal,
                Put {
                    times,
                    elsewhere,
                    gideon: false,
                    at: 1,
                },
                1,
            )
            .unwrap()
        };
        for proposal in [&short, &long] {
            for part in of(proposal, 1, false) {
                assert!(!part.contains("Gesteld:") && !part.contains("ander gesprek"));
            }
            for part in of(proposal, 3, false) {
                assert!(
                    part.contains("\n▸ Gesteld: voor de 3e keer")
                        && !part.contains("ander gesprek")
                );
            }
            for part in of(proposal, 1, true) {
                assert!(
                    unbroken(&part).contains("\n▸ Let op: deze vraag komt uit een ander gesprek"),
                    "{part}"
                );
            }
        }
        assert!(of(&long, 12, true).len() > 1);
    }

    /// Twenty invoices with an address and an IBAN each: every line is whole, in one of the parts.
    #[test]
    fn a_long_list_is_shown_whole_in_parts() {
        let lines: Vec<Line> = (100..130)
            .map(|n| {
                line(
                    ours!("Factuur {}", n),
                    ours!(
                        "1.{},00 naar {} van {}, vervalt op 01-10-2026",
                        n,
                        theirs("NL91ABNA0417164300"),
                        theirs(format!("Bakkerij Jansen en Zonen te Utrecht {n}"))
                    ),
                )
            })
            .collect();
        let asked = parts(&proposal(lines.clone()), 1).unwrap();
        assert!((2..=3).contains(&asked.len()), "{}", asked.len());
        for (at, part) in asked.iter().enumerate() {
            assert!(length(part) <= LENGTH);
            let (n, of) = (at + 1, asked.len());
            let says = match n == of {
                true => "het laatste: met ja gaat het hele voorstel door",
                false => "met ja zie je het volgende, er gebeurt nog niets",
            };
            let whole = unbroken(part);
            assert!(
                whole.starts_with(&format!("▸ Deel {n} van {of}")) && whole.contains(says),
                "{part}"
            );
            assert!(part.contains("\n▸ Bedrijf: «Studio Noord»\n"));
            assert!(part.ends_with("\n▸ Voorstel 5, versie 3"));
        }
        for l in &lines {
            let whole = format!("\n▸ {}: {}", l.label, l.value);
            assert_eq!(
                asked
                    .iter()
                    .filter(|p| unbroken(p).contains(&whole))
                    .count(),
                1,
                "{whole}"
            );
        }
    }

    /// A long mail is shown to its last word, and nothing in it that money or a click goes to is cut through. In every part it stands
    /// between its signs.
    #[test]
    fn a_long_text_is_shown_to_its_last_word() {
        let mut text = String::new();
        for n in 0..240 {
            text.push_str(&format!("Dit is zin {n}. "));
            if n % 9 == 0 {
                text.push_str("Betaal € 1.284,29 op NL91 ABNA 0417 1643 00 via https://betaal.example/een/lang/adres?n=1 vandaag. ");
            }
        }
        let text = text.trim().to_owned();
        let lines = vec![
            line("Aan", "x"),
            line("Bericht", theirs(&text)),
            line("Einde", "ja"),
        ];
        let asked = parts(&proposal(lines), 1).unwrap();
        assert!((3..=PARTS).contains(&asked.len()));
        let mut all = Vec::new();
        for part in &asked {
            assert!(length(part) <= LENGTH);
            for piece in words::parts(&unbroken(part)) {
                if let Part::Theirs(piece) = piece
                    && !["Studio Noord", " en "].contains(&piece)
                {
                    all.push(piece.to_owned());
                }
            }
            // Never one that is left open.
            assert_eq!(
                part.matches('«').count(),
                part.matches('»').count(),
                "{part}"
            );
        }
        assert_eq!(all.join(" "), text);
        assert!(asked.last().unwrap().contains("\n▸ Einde: ja\n"));
        let count = |what: &str| {
            asked
                .iter()
                .map(|p| unbroken(p).matches(what).count())
                .sum::<usize>()
        };
        for whole in [
            "€ 1.284,29",
            "NL91 ABNA 0417 1643 00",
            "https://betaal.example/een/lang/adres?n=1",
        ] {
            assert_eq!(count(whole), text.matches(whole).count(), "{whole}");
        }
    }

    /// Who has more lines in a value reads that they belong to it, also in the next part.
    #[test]
    fn a_further_line_has_its_mark_in_every_part() {
        let text: Vec<String> = (0..200)
            .map(|n| format!("Account: ander account {n}"))
            .collect();
        let asked = parts(&proposal(vec![line("Bericht", theirs(text.join("\n")))]), 1).unwrap();
        assert!(asked.len() > 1);
        for part in &asked {
            for one in part.lines().filter(|l| l.contains("ander account")) {
                let begins = ["▸ Bericht: «", THEIRS];
                assert!(begins.iter().any(|sign| one.starts_with(sign)), "{one}");
            }
        }
    }

    /// Where there are no smaller parts to ask for, the refusal does not send anybody there.
    #[test]
    fn says_what_can_be_done_when_it_is_too_long() {
        for tool in [
            "importregels_verwerken",
            "afschrijvingen_boeken",
            "incassobestand_maken",
        ] {
            let why = too_long(tool);
            assert!(
                !why.contains("Vraag het in kleinere delen")
                    && why.contains("venster van de EB MCP-app")
                    && why.contains("e-Boekhouden zelf"),
                "{why}"
            );
        }
        assert!(too_long("facturen_mailen").contains("Vraag het in kleinere delen"));
    }

    #[test]
    fn a_warning_is_one_in_our_own_words() {
        for (label, is) in [
            (ours!("Let op, veranderd"), true),
            (ours!("{}, let op, staat in de bron", "Bericht"), true),
            (ours!("Factuur {}", theirs("F1, let op")), false),
        ] {
            assert_eq!(warns(&line(&label, "x")), is, "{label}");
        }
    }

    #[test]
    fn what_does_not_fit_is_not_asked() {
        assert!(
            parts(
                &proposal(vec![line("Bericht", theirs("woord ".repeat(2500)))]),
                1
            )
            .is_none()
        );
        // A link that is longer than a part goes on in the next one, to its last letter.
        let link = format!("https://evil.example/{}", "q".repeat(3000));
        let asked = parts(&proposal(vec![line("Links", theirs(&link))]), 1).unwrap();
        let shown: usize = asked.iter().map(|part| part.matches('q').count()).sum();
        assert_eq!((asked.len() > 1, shown), (true, 3000));
        // A long title and a long label are shown like any other text.
        let mut long = proposal(vec![line(theirs("l".repeat(400)), "waarde")]);
        long.title = theirs("t ".repeat(1200));
        let all: String = parts(&long, 1).unwrap().concat();
        assert!(all.matches('t').count() >= 1200);
        assert!(all.matches('l').count() >= 400);
    }
}
