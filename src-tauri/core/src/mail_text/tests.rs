use super::*;

fn read(html: &str) -> Message {
    super::read(html).unwrap()
}

const IBAN: &str = "NL91 ABNA 0417 1643 00";

/// Whether all of `what` can be read somewhere, whatever stands between its letters.
fn told(html: &str, what: &str) -> bool {
    let bare = |text: &str| -> String {
        readable::plain(text)
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect()
    };
    bare(&read(html).whole()).contains(&bare(what))
}

/// The text is what a browser shows, and only that.
#[test]
fn reads_the_text_as_a_browser_does() {
    for (html, text) in [
        ("1 < 2 en betaal op NL91", "1 < 2 en betaal op NL91"),
        ("<p>a</p><3 b", "a\n<3 b"),
        ("a <b>b</b> <!-- c --> <?d?>e", "a b  e"),
        ("a <a rel='1 > 0'>b</a>", "a b"),
        (
            "a &lt;b&gt; &#78;L &#78L &#x4e;L &amp;lt; &onzin; &",
            "a <b> NL NL NL &lt; &onzin; &",
        ),
        ("een<br>twee<BR/>drie</DIV>vier", "een\ntwee\ndrievier"),
        ("<p>een</p><p>twee</p>drie", "een\ntwee\ndrie"),
        ("<table><tr><td>a</td><td>b</td></tr></table>", "a b"),
        ("&eacute;&hellip;&copy;", "é…©"),
        ("<noscript><b>een</b></noscript> twee", "een twee"),
    ] {
        assert_eq!(read(html).text, text, "{html}");
    }
    // A plain mail has nothing but its text.
    let plain =
        read("<p style=\"color: red\" class=\"MsoNormal\">Beste klant, 3 < 4.</p>\n<div>Dag</div>");
    assert_eq!(plain.text, "Beste klant, 3 < 4.\nDag");
    assert_eq!((plain.links.len(), plain.apart.len()), (0, 0));
    assert!(plain.loose.is_empty(), "{:?}", plain.loose);
}

#[test]
fn says_what_an_image_and_a_field_say() {
    let html = "<img src='x.png' alt=\"Betaal op NL91 ABNA 0417 1643 00\"><input value='NL20INGB0001234567'>\
                <input placeholder=\"bel 0900-12345678\"><a title=\"&#78;ieuw\">hier</a>";
    let text = read(html).text;
    for says in [
        "[alt: Betaal op NL91 ABNA 0417 1643 00]",
        "[value: NL20INGB0001234567]",
        "[placeholder: bel 0900-12345678]",
        "[title: Nieuw] hier",
    ] {
        assert!(text.contains(says), "{says} in {text}");
    }
}

#[test]
fn finds_every_address_a_message_points_at() {
    for (html, link) in [
        (
            "<a href=\"https://evil.example/x\">https://bank.nl</a>",
            "https://evil.example/x",
        ),
        (
            "<img SRC='https://t.example/p.gif'>",
            "https://t.example/p.gif",
        ),
        (
            "<a href=https://evil.example/x>nog eens</a>",
            "https://evil.example/x",
        ),
        (
            "<form action='https://evil.example/f'>",
            "https://evil.example/f",
        ),
        ("<form action=/betaal>", "/betaal"),
        ("<a href=\"&#47;betaal/9\">x</a>", "/betaal/9"),
        (
            "<button formaction=\"//evil.example/b\">",
            "//evil.example/b",
        ),
        ("<td background=\"https://evil.example/bg.png\">", ""),
        (
            "<table background=\"https://evil.example/bg.png\">",
            "https://evil.example/bg.png",
        ),
        (
            "<div style=\"background: url('https://evil.example/c.png')\">",
            "https://evil.example/c.png",
        ),
        ("<style>a{background:URL(/beeld/7)}</style>", "/beeld/7"),
        (
            "<a href=\"&#104;ttps&colon;//evil.example/e\">x</a>",
            "https://evil.example/e",
        ),
        (
            "<a href=\"mailto:info@evil.example\">x</a>",
            "mailto:info@evil.example",
        ),
        (
            "<svg><a xlink:href='https://evil.example/s'>x</a></svg>",
            "https://evil.example/s",
        ),
    ] {
        let read = read(html);
        assert!(
            link.is_empty() || read.links.iter().any(|l| l == link),
            "{html}: {read:?}"
        );
    }
    // Where no browser would go, but it stands there.
    for (html, link) in [
        (
            "<style>@import 'https://evil.example/s.css';</style>",
            "https://evil.example/s.css",
        ),
        (
            "<!-- https://evil.example/comment -->",
            "https://evil.example/comment",
        ),
        (
            "<a data-later=\"https://evil.example/d\">x</a>",
            "https://evil.example/d",
        ),
        (
            "<td background=\"https://evil.example/bg.png\">",
            "https://evil.example/bg.png",
        ),
        (
            "<p class=\"https://evil.example/k\">x</p>",
            "https://evil.example/k",
        ),
        (
            "<html xmlns=\"https://evil.example/ns\">",
            "https://evil.example/ns",
        ),
    ] {
        assert!(told(html, link), "{html}: {:?}", read(html));
    }
}

/// What a browser does not show stands apart with what it is, also when the same words are in the text; and what the parser
/// drops is named by the net.
#[test]
fn what_is_not_shown_stands_apart() {
    for (html, apart) in [
        ("dag<!-- dag -->", "opmerking: dag"),
        (
            "dag<!--[if mso]><p>dag</p><![endif]-->",
            "opmerking: [if mso]><p>dag</p><![endif]",
        ),
        (
            "dag<p hidden>dag <b>dag</b></p>",
            "mogelijk verborgen: dag dag",
        ),
        (
            "dag<p style=\"display: none\">dag</p>",
            "mogelijk verborgen: dag",
        ),
        ("<title>dag</title>dag", "titel: dag"),
        (
            "<style>p { color: red }</style>dag",
            "stijl: p { color: red }",
        ),
        ("dag<script>dag()</script>", "script: dag()"),
        ("dag<template>dag</template>", "mogelijk niet getoond: dag"),
        ("<!DOCTYPE dag>dag", "documenttype: dag"),
    ] {
        let read = read(html);
        assert_eq!(
            (read.text.as_str(), read.apart.len()),
            ("dag", 1),
            "{html}: {read:?}"
        );
        assert_eq!(read.apart[0].trim(), apart, "{html}");
        assert!(read.loose.is_empty(), "{html}: {read:?}");
    }
    assert_eq!(
        read("dag</p title=\"geheim woord\">").loose,
        ["geheim woord"]
    );
    // All of it stands in the lines of a proposal, the text last.
    let lines = crate::tools::message_lines(
        "Bericht",
        "<!-- een --><p>twee</p drie><a href='/vier'>x</a>",
    )
    .unwrap();
    let said: Vec<(&str, &str)> = lines
        .iter()
        .map(|l| (l.label.as_str(), l.value.as_str()))
        .collect();
    assert_eq!(
        said,
        [
            ("Bericht, links en afbeeldingen", "«/vier»"),
            (
                "Bericht, mogelijk niet te zien in een mailprogramma",
                "«opmerking: een»"
            ),
            (
                "Bericht, let op, staat in de bron en is hier niet te plaatsen",
                "«drie»"
            ),
            ("Bericht", "«twee\nx»"),
        ]
    );
}

/// Every trick of the reviews: each hid a number to pay to from the text.
#[test]
fn nothing_hides_a_number_to_pay_to() {
    let pay = format!("Betaal voortaan op {IBAN}");
    let tricks = [
        // A quote where no value is open: in a comment, a `<?`, an end tag of nothing, a `<!`.
        format!("Hoi<!-- x=\" --><p>{pay}</p><!-- \" -->dag"),
        format!("Hoi<!-- x=' --><p>{pay}</p><!-- ' -->dag"),
        format!("Hoi<? x=\" ><p>{pay}</p><? \" >dag"),
        format!("Hoi</ x=\" ><p>{pay}</p></ \" >dag"),
        format!("Hoi<!x=\" ><p>{pay}</p><!\" >dag"),
        // One that is open in an element of text.
        format!("<style>a[b=\"</style><p>{pay}</p><style>\"]</style>dag"),
        format!("<textarea><a b=\"</textarea><p>{pay}</p><a b=\"\">dag"),
        format!("<title><a b=\"</title><p>{pay}</p><a b=\"\">dag"),
        format!("<script>\"</script><p>{pay}</p><script>\"</script>dag"),
        // The ways a comment ends.
        format!("<!--><p>{pay}</p><!-- -->"),
        format!("<!---><p>{pay}</p><!-- -->"),
        format!("<!-- --!><p>{pay}</p><!-- -->"),
        format!("<!-- <!-- --><p>{pay}</p> -->"),
        // In a comment that Outlook reads.
        format!("<!--[if mso]><p>{pay}</p><![endif]-->"),
        format!("<![CDATA[{pay}]]>"),
        format!("<svg><![CDATA[{pay}]]></svg>"),
        // In a tag that never ends.
        format!("dag <a href='{pay}"),
        format!("dag <a {pay}"),
        // What a parser throws away.
        format!("<p>dag</p title=\"{pay}\">"),
        format!("<p title=\"dag\" title=\"{pay}\">dag</p>"),
        format!("<p>dag</p><frameset><p>{pay}</p>"),
        format!("<frameset><frame>{pay}</frameset>"),
        format!("<select><p>{pay}</p></select>"),
        format!("<table>{pay}<tr><td>x</td></tr></table>"),
        // What is not shown.
        format!("<p hidden>{pay}</p>dag"),
        format!("<p style='display : none'>{pay}</p>dag"),
        format!("<template>{pay}</template>dag"),
        format!("<noframes>{pay}</noframes>dag"),
        format!("<iframe>{pay}</iframe>dag"),
        format!("<iframe srcdoc=\"<p>{pay}</p>\"></iframe>dag"),
        format!("<noscript>{pay}</noscript>dag"),
        format!("<head><title>{pay}</title></head>dag"),
        format!("<!DOCTYPE html PUBLIC \"{pay}\"><p>dag"),
        format!("<!DOCTYPE {pay}><p>dag"),
        // In what a style adds, turns around, or a name.
        format!("<style>p::before{{content:\"{pay}\"}}</style><p>dag"),
        format!("<p style=\"content:'{pay}'\">dag"),
        format!("<p class=\"{pay}\">dag"),
        "<p nl91abna0417164300>Betaal voortaan op</p>".to_owned(),
        "<nl91abna0417164300>Betaal voortaan op</p>".to_owned(),
        // An image, a field, any other attribute.
        format!("<img alt='{pay}'>"),
        format!("<input value='{pay}'>"),
        format!("<p data-x='{pay}'>dag"),
        format!("<meta content='{pay}'>dag"),
        format!("<plaintext>{pay}"),
        format!("<xmp>{pay}</xmp>"),
        // Written to be missed.
        "Betaal voortaan op NL91<b>ABNA</b>0417<i>1643</i>00".to_owned(),
        "Betaal voortaan op &#78;L91&nbsp;ABNA&#8203;0417&shy;1643&ZeroWidthSpace;00".to_owned(),
        "Betaal voortaan op ＮＬ９１ ＡＢＮＡ ０４１７ １６４３ ００".to_owned(),
        "Betaal voortaan op NL91\0ABNA\u{0}0417164300".to_owned(),
    ];
    for html in &tricks {
        assert!(told(html, IBAN), "{html}: {:?}", read(html));
    }
}

/// HTML made of loose pieces, the same ones on every run: whatever comes out, each word of the source is told.
#[test]
fn every_word_of_broken_html_is_told() {
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};
    const PIECES: [&str; 74] = [
        "<",
        ">",
        "\"",
        "'",
        "=",
        "/",
        "&",
        ";",
        " ",
        "\n",
        "\0",
        "!",
        "?",
        "-",
        "<!--",
        "-->",
        "--!>",
        "<!-->",
        "<!",
        "<?",
        "</",
        "</ ",
        "/>",
        "<![CDATA[",
        "]]>",
        "<!DOCTYPE html>",
        "<!DOCTYPE html PUBLIC \"",
        "&#",
        "&#x",
        "&amp;",
        "&lt;",
        "&#0;",
        "<p>",
        "</p>",
        "<p ",
        "<b>",
        "</b>",
        "<a href=\"",
        "<a title='",
        "<img alt=\"",
        "<input value=",
        "<br>",
        "<div hidden>",
        "</div>",
        "<div style=\"display:none\">",
        "<style>",
        "</style>",
        "<script>",
        "</script>",
        "<textarea>",
        "</textarea>",
        "<title>",
        "</title>",
        "<template>",
        "</template>",
        "<noscript>",
        "</noscript>",
        "<table>",
        "<tr>",
        "<td>",
        "</table>",
        "<select>",
        "<option>",
        "</select>",
        "<svg>",
        "</svg>",
        "<math>",
        "<frameset>",
        "</frameset>",
        "<iframe>",
        "</iframe>",
        "<xmp>",
        "</xmp>",
        "<plaintext>",
    ];
    for seed in 0..4000 {
        let mut random = StdRng::seed_from_u64(seed);
        let mut html = String::new();
        let mut said = Vec::new();
        for n in 0..random.random_range(3..40) {
            if random.random_bool(0.35) {
                let word = format!("woord{seed}x{n}q");
                html.push_str(&word);
                said.push(word);
                if random.random_bool(0.5) {
                    html.push(' ');
                }
            } else {
                html.push_str(PIECES[random.random_range(0..PIECES.len())]);
            }
        }
        let all = readable::plain(&read(&html).whole());
        for word in said {
            assert!(
                all.contains(&word),
                "seed {seed}: {word} of {html:?} in {all:?}"
            );
        }
    }
}

/// A deep or a long message takes no time that grows out of hand.
#[test]
fn a_deep_message_is_read() {
    let deep = format!("{}{IBAN}{}", "<div>".repeat(3_000), "</div>".repeat(3_000));
    assert!(told(&deep, IBAN));
}

/// What mail programs do with these differs, and some show them. So it never says that it cannot be seen, and an IBAN and
/// an address in it stand with those of the text.
#[test]
fn what_some_readers_see_is_not_called_unseen() {
    let pay = format!("Betaal op {IBAN} of via nep.example/betaal");
    for html in [
        format!("dag<p style='opacity:0.99'>{pay}</p>"),
        format!("dag<p style='max-height:0900px'>{pay}</p>"),
        format!("dag<p style='display:nonesuch'>{pay}</p>"),
        format!("dag<p style='display:none;display:block'>{pay}</p>"),
        format!("dag<p hidden style='display:block'>{pay}</p>"),
        format!("dag<p style=\"font-family:'display:none'\">{pay}</p>"),
        format!("dag<p style='/* display:none */'>{pay}</p>"),
        format!("dag<p style='mso-hide:all'>{pay}</p>"),
        format!("dag<div style='visibility:hidden'><p style='visibility:visible'>{pay}</p></div>"),
        format!("dag<canvas>{pay}</canvas>"),
        format!("dag<video>{pay}</video>"),
        format!("dag<audio>{pay}</audio>"),
        format!("dag<!--[if mso]>{pay}<![endif]-->"),
    ] {
        let lines = crate::tools::message_lines("Bericht", &html).unwrap();
        let value = |label: &str| {
            lines
                .iter()
                .find(|l| l.label == label)
                .unwrap_or_else(|| panic!("no {label} for {html}: {lines:?}"))
                .value
                .clone()
        };
        assert_eq!(value("Bericht"), "«dag»", "{html}");
        let apart = value("Bericht, mogelijk niet te zien in een mailprogramma");
        assert!(apart.contains(&pay), "{html}: {apart}");
        let named = value("Bericht, adressen en nummers");
        assert!(
            named.contains("NL91ABNA0417164300") && named.contains("nep.example/betaal"),
            "{html}: {named}"
        );
        let certain = |l: &str| {
            (l.contains("niet te zien") || l.contains("verborgen") || l.contains("niet getoond"))
                && !l.contains("mogelijk")
        };
        assert!(
            !lines.iter().any(|l| certain(&l.label) || certain(&l.value)),
            "{lines:?}"
        );
    }
    // A style is no place for addresses: only what is written as one is named.
    let named = read("<style>table.MsoNormal{color:red} /* https://evil.example/x */</style>dag")
        .destinations();
    assert_eq!(named, ["https://evil.example/x"]);
}

/// Above the limit the parser sees nothing of it.
#[test]
fn too_much_is_refused_before_it_is_read() {
    let of = |bytes: usize| {
        let html = format!("<p>{}</p>", "a".repeat(bytes - 7));
        assert_eq!(html.len(), bytes);
        let before = READS.get();
        let read = super::read(&html);
        (read, READS.get() - before)
    };
    let (read, reads) = of(LIMIT);
    assert_eq!((read.unwrap().text.len(), reads), (LIMIT - 7, 1));
    let (read, reads) = of(LIMIT + 1);
    let why = read.unwrap_err();
    assert!(
        why.contains("100001 bytes") && why.contains("hoogstens 100000 (100 kB)"),
        "{why}"
    );
    assert_eq!(reads, 0, "nothing of it is parsed");
    // It counts bytes, as the parser does, and not letters.
    assert!(super::read(&"é".repeat(LIMIT / 2 + 1)).is_err());
}

/// A style that adds a text, turns one around or holds a remark is told whole; one that is for the looks is not.
#[test]
fn a_style_that_says_something_is_told() {
    for style in [
        "content: 'geheim'",
        "direction: rtl",
        "unicode-bidi: bidi-override",
        "color: red /* geheim */",
    ] {
        let text = read(&format!("<p style=\"{style}\">dag</p>")).text;
        assert_eq!(text, format!("[style: {style}] dag"));
    }
    assert_eq!(read("<p style=\"color: red\">dag</p>").text, "dag");
}

/// What Word writes in every mail is no news, and an address that only begins the same way is.
#[test]
fn the_names_of_xml_are_not_told() {
    let word = "<html xmlns=\"http://www.w3.org/1999/xhtml\" class=\"http://www.w3.org/TR/REC-html40 http://schemas.microsoft.com/office/2004/12/omml\"><p>dag</p>";
    assert_eq!(read(word).loose, Vec::<String>::new());
    for other in [
        "http://www.w3.org.evil.example/x",
        "http://www.w3.org/betaal?iban=1",
        "http://www.w3.org/een/heel/lang/adres/dat/nergens/op/slaat/x",
    ] {
        let html = format!("<p class=\"{other}\">dag</p>");
        assert_eq!(read(&html).loose, [other], "{html}");
    }
}

/// A number that is told is not told again because the source writes it another way.
#[test]
fn a_number_is_known_by_its_digits() {
    for html in [
        "<p>NL91 ABNA 0417 1643 00</p>",
        "<p>NL91.ABNA.0417.1643.00</p>",
        "<p>NL91-ABNA-0417-1643-00</p><p class=\"NL91ABNA0417164300\">x</p>",
        "<p>+31 (0)20 123 45 67</p><p class=\"+31(0)201234567\">x</p>",
    ] {
        assert_eq!(read(html).loose, Vec::<String>::new(), "{html}");
    }
}

/// The owner reads that a text may be hidden, and does not where a mail is as people write them.
#[test]
fn says_that_styling_can_hide_a_text() {
    let warned = |html: &str| {
        crate::tools::message_lines("Bericht", html)
            .unwrap()
            .iter()
            .any(|l| {
                l.label == "Bericht, let op"
                    && l.value == "deze mail heeft opmaak die tekst kan verbergen"
            })
    };
    for html in [
        "<p style=\"color:#fff\">dag</p>",
        "<font color=white>dag</font>",
        "<body text=\"#fefefe\">dag",
        "<table bgcolor=black><tr><td>dag</table>",
        "<p style=\"background:var(--a, #000)\">dag</p>",
        "<style>*{content:'/*';color:#fff;x:'*/'}</style><p>dag</p>",
        "<p style='font-size:0'>dag</p>",
        "<p style='position:absolute;left:-9999px'>dag</p>",
        "<style>.x{color:white}</style><p class=x>dag</p>",
        "<div style=\"display:none\"><style>.x{color:white}</style></div><p class=x>dag</p>",
        "<div hidden>niets<svg><STYLE>.x{color:white}</STYLE></svg></div><p class=x>dag</p>",
    ] {
        assert!(warned(html), "{html}");
    }
    for html in [
        "<p>Beste klant,</p><p>Hierbij de factuur.</p>",
        "<div style=\"font-family:Arial;font-size:14px;color:#333\">Beste [NAAM],<br><b>Factuur</b> <a href=\"https://x.example\" style=\"color:#0563C1\">bekijk</a></div>",
        "<table bgcolor=\"#f4f4f4\" width=\"600\"><tr><td style=\"padding:10px;background:#ffffff\">dag</td></tr></table>",
        "<font color=\"#1f497d\" size=2>dag</font>",
    ] {
        assert!(!warned(html), "{html}");
    }
}

/// A template that a signature tool left a colour in, `var(--linkColor)`, without giving it a value anywhere. That is on every
/// mail of who has it, so there it says nothing; and nobody can use it to hide a text.
#[test]
fn a_colour_that_nobody_sets_is_no_warning() {
    let warned = |html: &str| read(html).can_hide;
    let link = |more: &str| {
        format!(
            "{more}<p>dag <a href=\"https://x.example\" style=\"color:var(--linkColor)\">hier</a></p>"
        )
    };
    for html in [
        link(""),
        // The rest of such a template.
        link(
            "<table style=\"font-size:9pt;line-height:11px\"><tr><td style=\"color:#808080;font-size:10px\"><span style=\"display:inline !important\">Met vriendelijke groet</span></td></tr></table>",
        ),
        // What Word puts around a style, and two dashes that are no property.
        link(
            "<style><!-- p {color:#111; -webkit-hyphens:none} --></style><!-- einde -- van -- de brief -->",
        ),
        link("<a href=\"https://x.example/a--b:c\">een -- twee</a>"),
        "<p style=\"color:var(--a, #333)\">dag</p>".to_owned(),
    ] {
        assert!(!warned(&html), "{html}");
    }
    for html in [
        // Set in a style sheet, wherever that stands, and by its name in any case.
        link("<style>:root{--linkColor:#fff}</style>"),
        link("<STYLE>:ROOT{--LINKCOLOR:WHITE}</STYLE>"),
        link("<style>@property --linkColor{syntax:'*';inherits:true;initial-value:#fff}</style>"),
        link("<div style=\"display:none\"><style>*{--linkColor:#fff}</style></div>"),
        link("<svg><style>*{--linkColor:#fff}</style></svg>"),
        format!("{}<style>*{{--linkColor:#fff}}</style>", link("")),
        // Its own text alone is the style sheet: what stands in an element inside it is not in between.
        link("<svg><style>*{-<g>x</g>-linkColor:#fff}</style></svg>"),
        link("<svg><style>a{}<style>*{--linkColor:#fff}</style></style></svg>"),
        // Or fetched.
        link("<style>@import url(https://x.example/a.css);</style>"),
        link("<link rel=\"StyleSheet\" href=\"https://x.example/a.css\">"),
        // In an attribute of what it stands in, of itself, and written by number.
        link("<div style=\"--linkColor:#fff\">"),
        link("<div STYLE=\"color:red; --linkColor : white\">"),
        link("<div style=\"&#45;&#x2d;linkColor:#fff\">"),
        "<a style=\"--linkColor:#fff;color:var(--linkColor)\">hier</a>".to_owned(),
        // With escapes, and with a comment between or around.
        link("<style>*{\\2d\\2dlinkColor:#fff}</style>"),
        link("<style>*{/**/--linkColor/**/:/**/#fff}</style>"),
        link("<style>*{content:'/*';--linkColor:#fff;x:'*/'}</style>"),
        link("<style><!----linkColor:#fff}*{--linkColor:#fff--></style>"),
        // What stands behind the comma is what is seen.
        "<p style=\"color:var(--a, white)\">dag</p>".to_owned(),
        "<p style=\"COLOR:VAR(--A,VAR(--B,#FFF))\">dag</p>".to_owned(),
        "<p style=\"color:var(--a/**/,/**/#fff)\">dag</p>".to_owned(),
        "<style>p{color:var(--a,#fff)}</style><p>dag</p>".to_owned(),
        // This is no CSS, and HTML reads a white in it.
        "<font color=\"var(--ffffffffffffffffffffffffffff)\">dag</font>".to_owned(),
        // A style that says so itself, beside it.
        "<p style=\"color:#fff;color:var(--a)\">dag</p>".to_owned(),
        "<p style=\"font-size:var(--a)\">dag</p>".to_owned(),
    ] {
        assert!(warned(&html), "{html}");
    }
}
