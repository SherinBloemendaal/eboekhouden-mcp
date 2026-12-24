//! What an HTML message says and where it points, for the person who has to say yes to it.
//!
//! The message is read by html5ever, which makes the tree of it that a browser makes, also of HTML that is broken. The text,
//! the attributes and the links come from that tree. What a browser does not show stands apart. Below it is a net that knows
//! nothing of HTML: every word of the source that is in none of these is named, and so is every IBAN, address and link.

use std::collections::HashSet;

use ego_tree::iter::Edge;
use html5ever::tendril::TendrilSink;
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{ParseOpts, QualName, local_name, ns};
use scraper::{Html, HtmlTreeSink, Node};

use crate::readable;

mod style;

/// How much HTML is read, in bytes. The parser takes four times as long for twice as much when it is nested deep enough,
/// and a call can be 4 MB.
pub const LIMIT: usize = 100_000;

/// Refuses HTML that is too much to read, before anything reads it.
pub fn fits(bytes: usize) -> Result<(), String> {
    if bytes <= LIMIT {
        return Ok(());
    }
    Err(format!(
        "De opgemaakte tekst (HTML) is {bytes} bytes, en EB MCP leest er hoogstens {LIMIT} (100 kB). Daarboven is niet te laten zien wat erin staat. Er is niets gewijzigd of verstuurd. Maak de tekst kleiner: minder opmaak, en geen plaatjes die in de tekst zelf staan."
    ))
}

/// An HTML message as a person can read it.
#[derive(Debug, Default, PartialEq)]
pub struct Message {
    /// What a mail program shows, with the words of an image and of a field.
    pub text: String,
    /// Where it points: behind a link, an image, a form, a background.
    pub links: Vec<String>,
    /// What a mail program may not show, each with what it is. Which one does is not worked out: some show it.
    pub apart: Vec<String>,
    /// What stands in the source and in none of the above.
    pub loose: Vec<String>,
    /// It has styling that can hide or move a text (`can_hide`).
    pub can_hide: bool,
}

impl Message {
    /// Where its words say that money, a click or an answer goes, also the words a mail program may not show.
    pub fn destinations(&self) -> Vec<String> {
        let mut named = readable::destinations(&self.text);
        for part in &self.apart {
            // In a style or a script every name with a dot in it looks like an address.
            named.extend(
                if part.starts_with("stijl: ") || part.starts_with("script: ") {
                    readable::sure_destinations(part)
                } else {
                    readable::destinations(part)
                },
            );
        }
        let mut seen = HashSet::new();
        named.retain(|one| {
            !self.links.contains(one) && !known_address(one) && seen.insert(one.clone())
        });
        named
    }

    /// All of it as one text.
    pub fn whole(&self) -> String {
        let mut all = self.text.clone();
        for (what, parts) in [
            ("links", &self.links),
            ("mogelijk niet te zien", &self.apart),
            ("ook in de bron", &self.loose),
        ] {
            if !parts.is_empty() {
                all.push_str(&format!("\n[{what}: {}]", parts.join("; ")));
            }
        }
        all.trim().to_owned()
    }
}

/// Elements of which a browser may not show what is in them.
fn hidden_element(name: &str) -> Option<&'static str> {
    Some(match name {
        "title" => "titel",
        "style" => "stijl",
        "script" => "script",
        "meta" | "link" | "base" => "kop",
        "template" | "noframes" | "noembed" | "iframe" | "datalist" | "canvas" | "audio"
        | "video" | "metadata" | "desc" | "rp" => "mogelijk niet getoond",
        _ => return None,
    })
}

/// Whether the element may say of itself that it is not to be seen. It looks for the words and works nothing out, so what is
/// told of it is "mogelijk".
fn hidden_by_style(name: &str, value: &str) -> bool {
    let value: String = value
        .to_ascii_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    name == "hidden"
        || name == "style"
            && [
                "display:none",
                "visibility:hidden",
                "opacity:0",
                "mso-hide:all",
                "max-height:0",
            ]
            .iter()
            .any(|h| value.contains(h))
}

/// Attributes that hold an address, also one without `https://` before it.
const POINTS: [&str; 15] = [
    "href",
    "src",
    "action",
    "formaction",
    "background",
    "poster",
    "cite",
    "data",
    "srcset",
    "xlink:href",
    "longdesc",
    "ping",
    "codebase",
    "lowsrc",
    "manifest",
];

/// Attributes that only say how it looks or what it is called inside. Every other one is shown with its name.
const LOOKS: [&str; 41] = [
    "style",
    "class",
    "id",
    "face",
    "color",
    "bgcolor",
    "size",
    "width",
    "height",
    "align",
    "valign",
    "border",
    "bordercolor",
    "cellpadding",
    "cellspacing",
    "colspan",
    "rowspan",
    "scope",
    "span",
    "nowrap",
    "noshade",
    "clear",
    "hspace",
    "vspace",
    "marginwidth",
    "marginheight",
    "topmargin",
    "leftmargin",
    "link",
    "vlink",
    "alink",
    "text",
    "rel",
    "target",
    "role",
    "lang",
    "xml:lang",
    "xmlns",
    "loading",
    "data-mce-style",
    "hidden",
];

/// The addresses in a style: `url(..)`.
fn urls(style: &str) -> Vec<String> {
    let lower = style.to_ascii_lowercase();
    lower
        .match_indices("url(")
        .map(|(at, _)| {
            let inside = style[at + 4..].split(')').next().unwrap_or_default();
            inside.trim().trim_matches(['"', '\'']).trim().to_owned()
        })
        .filter(|url| !url.is_empty())
        .collect()
}

/// A style that says more than how it looks: it adds a text or turns one around.
fn style_that_says(style: &str) -> bool {
    let lower = style.to_ascii_lowercase();
    ["content", "direction:", "bidi", "/*"]
        .iter()
        .any(|w| lower.contains(w))
}

fn says(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "li"
            | "ul"
            | "ol"
            | "dl"
            | "dt"
            | "dd"
            | "table"
            | "caption"
            | "tr"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "blockquote"
            | "pre"
            | "form"
            | "fieldset"
            | "legend"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "nav"
            | "aside"
            | "address"
            | "center"
            | "hr"
            | "option"
    )
}

/// The document types every mail program writes; another one can hold any text.
fn known_doctype(name: &str, public: &str, system: &str) -> bool {
    const PUBLIC: [&str; 7] = [
        "",
        "-//W3C//DTD HTML 4.01//EN",
        "-//W3C//DTD HTML 4.01 Transitional//EN",
        "-//W3C//DTD HTML 4.0 Transitional//EN",
        "-//W3C//DTD XHTML 1.0 Strict//EN",
        "-//W3C//DTD XHTML 1.0 Transitional//EN",
        "-//W3C//DTD XHTML 1.1//EN",
    ];
    const SYSTEM: [&str; 9] = [
        "",
        "about:legacy-compat",
        "http://www.w3.org/TR/html4/strict.dtd",
        "http://www.w3.org/TR/html4/loose.dtd",
        "http://www.w3.org/TR/REC-html40/loose.dtd",
        "http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd",
        "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd",
        "http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd",
        "xhtml11.dtd",
    ];
    name.eq_ignore_ascii_case("html") && PUBLIC.contains(&public) && SYSTEM.contains(&system)
}

/// No mail program runs a script, so what stands for one that does not run is shown.
fn opts() -> ParseOpts {
    ParseOpts {
        tree_builder: TreeBuilderOpts {
            scripting_enabled: false,
            ..TreeBuilderOpts::default()
        },
        ..ParseOpts::default()
    }
}

/// The source with what HTML writes by name or number as the characters they are, and every `<` still in it: read as
/// what stands in a `<title>`, where there are no tags.
fn decoded(html: &str) -> String {
    let title = QualName::new(None, ns!(html), local_name!("title"));
    let read = html5ever::driver::parse_fragment(
        HtmlTreeSink::new(Html::new_fragment()),
        opts(),
        title,
        Vec::new(),
        false,
    )
    .one(html);
    read.tree
        .values()
        .filter_map(|node| node.as_text().map(|text| &**text))
        .collect()
}

#[cfg(test)]
thread_local! {
    /// How often this thread had the parser read something.
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What stands in a `<style>` itself: that is its style sheet, and not what stands in an element inside it (in an svg).
fn sheet(style: ego_tree::NodeRef<'_, Node>) -> String {
    let texts = style.children().filter_map(|n| n.value().as_text());
    texts.map(|text| &**text).collect()
}

/// Whether anything in the message can give a CSS custom property a value: a style of any element, a style sheet wherever it
/// stands, or one from somewhere else.
fn sets_a_property(dom: &Html) -> bool {
    dom.tree.nodes().any(|node| {
        let Node::Element(element) = node.value() else {
            return false;
        };
        let name = element.name();
        let has = |key: &str, says: &dyn Fn(&str) -> bool| {
            element
                .attrs
                .iter()
                .any(|(k, value)| str::eq_ignore_ascii_case(&k.local, key) && says(value))
        };
        has("style", &style::may_set)
            || name.eq_ignore_ascii_case("style") && style::may_set(&sheet(node))
            || name.eq_ignore_ascii_case("link")
                && has("rel", &|rel| {
                    rel.to_ascii_lowercase().contains("stylesheet")
                })
    })
}

/// Reads a message as a browser does. An error, before the parser sees any of it, when it is more than `LIMIT`.
pub fn read(html: &str) -> Result<Message, String> {
    fits(html.len())?;
    #[cfg(test)]
    READS.set(READS.get() + 1);
    let dom = html5ever::driver::parse_document(HtmlTreeSink::new(Html::new_document()), opts())
        .one(html);
    let unset = !sets_a_property(&dom);
    let mut message = Message::default();
    let mut out = String::new();
    // What is in an element that is not shown, and which one that is.
    let mut hidden: Option<(ego_tree::NodeId, &'static str, String)> = None;
    // What only says how it looks, and is not told: the net still finds an IBAN or a link in it.
    let mut looks: Vec<String> = Vec::new();
    let add = |links: &mut Vec<String>, link: &str| {
        let link = link.trim();
        if !link.is_empty() && !links.iter().any(|l| l == link) {
            links.push(link.to_owned());
        }
    };
    for edge in dom.tree.root().traverse() {
        match edge {
            Edge::Open(node) => match node.value() {
                Node::Text(text) => {
                    let text = text.replace(['\n', '\r', '\t'], " ");
                    match &mut hidden {
                        Some((_, _, apart)) => apart.push_str(&text),
                        None => out.push_str(&text),
                    }
                }
                Node::Comment(comment) if says(&comment.comment) => {
                    message
                        .apart
                        .push(format!("opmerking: {}", one_line(&comment.comment)));
                }
                Node::Doctype(doctype) => {
                    let (name, public, system) =
                        (doctype.name(), doctype.public_id(), doctype.system_id());
                    if known_doctype(name, public, system) {
                        looks.extend([public.to_owned(), system.to_owned()]);
                    } else {
                        message.apart.push(format!(
                            "documenttype: {}",
                            one_line(&format!("{name} {public} {system}"))
                        ));
                    }
                }
                Node::ProcessingInstruction(pi) => {
                    message.apart.push(format!(
                        "opmerking: {} {}",
                        &*pi.target,
                        one_line(&pi.data)
                    ));
                }
                Node::Element(element) => {
                    let name = element.name().to_ascii_lowercase();
                    let attributes: Vec<(String, &str)> = element
                        .attrs
                        .iter()
                        .map(|(key, value)| {
                            let prefix = key.prefix.as_ref().map(|p| format!("{p}:"));
                            let key = format!("{}{}", prefix.unwrap_or_default(), &*key.local);
                            (key.to_ascii_lowercase(), &**value)
                        })
                        .collect();
                    // It counts for the whole message, also when it stands in what is not shown.
                    if name == "style" {
                        message.can_hide |= style::can_hide(&sheet(node), unset);
                    }
                    if hidden.is_none() {
                        let what = hidden_element(&name).or_else(|| {
                            attributes
                                .iter()
                                .any(|(key, value)| hidden_by_style(key, value))
                                .then_some("mogelijk verborgen")
                        });
                        if let Some(what) = what {
                            hidden = Some((node.id(), what, String::new()));
                        }
                    }
                    let to = match &mut hidden {
                        Some((_, _, apart)) => apart,
                        None => &mut out,
                    };
                    if name == "br" {
                        to.push('\n');
                    } else if is_block(&name) {
                        end_line(to);
                    }
                    for (key, value) in attributes {
                        message.can_hide |= match key.as_str() {
                            "style" => style::can_hide(value, unset),
                            // No CSS: HTML makes a colour of whatever stands here, also of `var(--ffffff)`.
                            "color" | "text" => style::can_hide(&format!("color:{value}"), false),
                            "bgcolor" => style::can_hide(&format!("background:{value}"), false),
                            _ => false,
                        };
                        if POINTS.contains(&key.as_str()) {
                            add(&mut message.links, value);
                        }
                        for url in urls(value) {
                            add(&mut message.links, &url);
                        }
                        let points = POINTS.contains(&key.as_str());
                        let only_looks = LOOKS.contains(&key.as_str()) && !(style_that_says(value));
                        if only_looks {
                            looks.push(value.to_owned());
                        } else if !points && says(value) {
                            to.push_str(&format!(" [{key}: {}] ", one_line(value)));
                        }
                    }
                }
                _ => {}
            },
            Edge::Close(node) => {
                if let Node::Element(element) = node.value() {
                    let to = match &mut hidden {
                        Some((_, _, apart)) => apart,
                        None => &mut out,
                    };
                    if is_block(element.name()) {
                        end_line(to);
                    } else if matches!(element.name(), "td" | "th") {
                        to.push(' ');
                    }
                }
                if hidden.as_ref().is_some_and(|(id, _, _)| *id == node.id())
                    && let Some((_, what, text)) = hidden.take()
                    && says(&text)
                {
                    for url in urls(&text) {
                        add(&mut message.links, &url);
                    }
                    message.apart.push(format!("{what}: {}", one_line(&text)));
                }
            }
        }
    }
    message.text = tidy(&out);
    message.loose = loose(&decoded(html), &message, &looks);
    Ok(message)
}

/// A new line, unless there is one already.
fn end_line(out: &mut String) {
    if !out.trim_end_matches(' ').ends_with('\n') && !out.trim().is_empty() {
        out.push('\n');
    }
}

/// Lines without white space around them, and never more than one empty line.
fn tidy(text: &str) -> String {
    let mut tidy = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() && (tidy.is_empty() || tidy.ends_with("\n\n")) {
            continue;
        }
        tidy.push_str(line);
        tidy.push('\n');
    }
    tidy.trim().to_owned()
}

/// Runs of letters and digits.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

/// The net: what is in the source and in nothing that is told. It does not know what a tag is, so nothing that HTML allows can
/// make it miss something; at worst it names a word that does no harm.
fn loose(source: &str, message: &Message, looks: &[String]) -> Vec<String> {
    // What the parser puts for a character that may not be there.
    let same = |text: &str| readable::plain(&text.replace('\u{fffd}', "")).to_lowercase();
    let mut told = message.text.clone();
    for part in message.links.iter().chain(&message.apart) {
        told.push('\n');
        told.push_str(part);
    }
    let bare = |text: &str| -> String { text.chars().filter(|c| c.is_alphanumeric()).collect() };
    let told_bare = bare(&same(&told));
    let mut found: Vec<String> = Vec::new();
    // Where money, a click or an answer goes, also when it stands in what is only for the looks.
    let points = readable::sure_destinations(source);
    for one in points {
        if !told_bare.contains(&bare(&same(&one))) && !known_address(&one) {
            found.push(one);
        }
    }
    let told = same(&told);
    let mut known: HashSet<&str> = words(&told).collect();
    let looks = same(&looks.join("\n"));
    known.extend(words(&looks));
    let mut run: Vec<&str> = Vec::new();
    let source = same(source);
    for word in words(&source).map(Some).chain([None]) {
        match word {
            Some(word)
                if !known.contains(word) && !NAMES.contains(&word) && !told.contains(word) =>
            {
                run.push(word);
            }
            _ if run.is_empty() => {}
            _ => {
                let words = run.join(" ");
                if !found.iter().any(|f| bare(&same(f)).contains(&bare(&words))) {
                    found.push(words);
                }
                run.clear();
            }
        }
    }
    found
}

/// The names of XML that Word and others write in every mail.
fn known_address(address: &str) -> bool {
    [
        "http://www.w3.org/",
        "https://www.w3.org/",
        "http://schemas.microsoft.com/office/",
    ]
    .iter()
    .any(|known| {
        address.strip_prefix(known).is_some_and(|rest| {
            rest.len() <= 40
                && rest
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-' | '#'))
        })
    })
}

/// The names of elements and attributes in HTML. Another name can be a word that somebody wrote, so the net tells it.
const NAMES: [&str; 277] = [
    "a",
    "abbr",
    "accept",
    "accesskey",
    "acronym",
    "action",
    "address",
    "align",
    "alink",
    "alt",
    "applet",
    "area",
    "aria",
    "article",
    "aside",
    "async",
    "audio",
    "autocomplete",
    "autofocus",
    "autoplay",
    "axis",
    "b",
    "background",
    "base",
    "basefont",
    "bdi",
    "bdo",
    "bgcolor",
    "big",
    "blink",
    "blockquote",
    "body",
    "border",
    "bordercolor",
    "br",
    "button",
    "canvas",
    "caption",
    "cdata",
    "cellpadding",
    "cellspacing",
    "center",
    "char",
    "charoff",
    "charset",
    "checked",
    "cite",
    "class",
    "classid",
    "clear",
    "code",
    "codebase",
    "codetype",
    "col",
    "colgroup",
    "color",
    "cols",
    "colspan",
    "command",
    "compact",
    "content",
    "contenteditable",
    "controls",
    "coords",
    "data",
    "datalist",
    "datetime",
    "dd",
    "declare",
    "defer",
    "del",
    "details",
    "dfn",
    "dialog",
    "dir",
    "disabled",
    "div",
    "dl",
    "doctype",
    "download",
    "draggable",
    "dt",
    "em",
    "embed",
    "enctype",
    "equiv",
    "face",
    "fieldset",
    "figcaption",
    "figure",
    "font",
    "footer",
    "for",
    "form",
    "formaction",
    "formmethod",
    "frame",
    "frameborder",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "headers",
    "height",
    "hgroup",
    "hidden",
    "high",
    "hr",
    "href",
    "hreflang",
    "hspace",
    "html",
    "http",
    "i",
    "id",
    "iframe",
    "image",
    "img",
    "input",
    "ins",
    "ismap",
    "itemprop",
    "kbd",
    "keygen",
    "label",
    "lang",
    "language",
    "leftmargin",
    "legend",
    "li",
    "link",
    "list",
    "listing",
    "longdesc",
    "loop",
    "low",
    "lowsrc",
    "main",
    "map",
    "marginheight",
    "marginwidth",
    "mark",
    "marquee",
    "math",
    "max",
    "maxlength",
    "media",
    "menu",
    "menuitem",
    "meta",
    "meter",
    "method",
    "min",
    "multiple",
    "muted",
    "name",
    "nav",
    "nobr",
    "noembed",
    "noframes",
    "nohref",
    "noresize",
    "noscript",
    "noshade",
    "novalidate",
    "nowrap",
    "object",
    "ol",
    "open",
    "optgroup",
    "optimum",
    "option",
    "output",
    "p",
    "param",
    "pattern",
    "picture",
    "ping",
    "placeholder",
    "plaintext",
    "poster",
    "pre",
    "preload",
    "profile",
    "progress",
    "prompt",
    "public",
    "q",
    "rb",
    "readonly",
    "rel",
    "required",
    "rev",
    "reversed",
    "role",
    "rows",
    "rowspan",
    "rp",
    "rt",
    "rtc",
    "ruby",
    "rules",
    "s",
    "samp",
    "sandbox",
    "scheme",
    "scope",
    "script",
    "scrolling",
    "section",
    "select",
    "selected",
    "shape",
    "size",
    "sizes",
    "slot",
    "small",
    "source",
    "span",
    "spellcheck",
    "src",
    "srcdoc",
    "srclang",
    "srcset",
    "standby",
    "start",
    "step",
    "strike",
    "strong",
    "style",
    "sub",
    "summary",
    "sup",
    "svg",
    "system",
    "tabindex",
    "table",
    "target",
    "tbody",
    "td",
    "template",
    "text",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "time",
    "title",
    "topmargin",
    "tr",
    "track",
    "translate",
    "tt",
    "type",
    "u",
    "ul",
    "usemap",
    "valign",
    "value",
    "valuetype",
    "var",
    "version",
    "video",
    "vlink",
    "vspace",
    "wbr",
    "width",
    "wrap",
    "xlink",
    "xml",
    "xmlns",
    "xmp",
];

#[cfg(test)]
mod tests;
