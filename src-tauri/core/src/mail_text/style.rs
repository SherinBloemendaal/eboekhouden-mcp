//! Whether a style can hide or move a text. It looks at one declaration at a time and works nothing out: which one wins,
//! or which colour stands on which. When it does not know a value, it can.

/// Styling that a mail somebody typed does not have: a light or an unknown colour of the text, a dark one behind it, letters of next
/// to nothing, a place of its own or off the page, or anything that makes a text transparent, cut off or turned.
///
/// `unset`: nothing in the message can set a custom property (`may_set`), so `var(--name)` has no value anywhere.
pub fn can_hide(css: &str, unset: bool) -> bool {
    let css = without_comments(&css.to_ascii_lowercase());
    // A name or a value written with escapes.
    css.contains('\\')
        || css.split([';', '{', '}']).any(|declaration| {
            declaration
                .split_once(':')
                .is_some_and(|(name, value)| hides(name.trim(), value.trim(), unset))
        })
}

/// Whether this style can give a custom property (`--name`) a value, for any element: every `--` that is not the name in a
/// `var()` counts, also in a comment, and so does what is written with escapes or fetched from somewhere else.
pub fn may_set(css: &str) -> bool {
    let css = css.to_ascii_lowercase();
    if css.contains('\\') || css.contains("@import") {
        return true;
    }
    let mut rest = css.as_str();
    while let Some(at) = rest.find("--") {
        let (before, after) = (&rest[..at], &rest[at + 2..]);
        rest = if before.trim_end_matches(' ').ends_with("var(") {
            after.trim_start_matches(in_a_name)
        } else if before.ends_with("<!") || after.starts_with('>') {
            // `<!--` and `-->`, that Word puts around a style.
            after
        } else {
            return true;
        };
    }
    false
}

fn in_a_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_')
}

/// What a colour is when no custom property is set: a `var()` is what stands behind its comma, and without that the colour of
/// what it stands in.
fn without_variables(colour: &str) -> &str {
    let mut colour = colour;
    loop {
        let Some(inside) = colour
            .strip_prefix("var(")
            .and_then(|rest| rest.strip_suffix(')'))
        else {
            return colour;
        };
        let Some(name) = inside.trim_start().strip_prefix("--") else {
            return colour;
        };
        let rest = name.trim_start_matches(in_a_name);
        if rest.len() == name.len() {
            return colour;
        }
        match rest.trim_start().strip_prefix(',') {
            Some(fallback) => colour = fallback.trim(),
            None if rest.trim().is_empty() => return "inherit",
            None => return colour,
        }
    }
}

/// Whether a dark colour stands anywhere in a value, however deep: behind the comma of a `var()` more can stand than one colour.
fn names_a_dark_colour(value: &str) -> bool {
    value
        .split(|c: char| matches!(c, '(' | ')' | ',') || c.is_whitespace())
        .any(|word| !SAME.contains(&word) && shade(word) == Shade::Dark)
}

fn hides(name: &str, value: &str, unset: bool) -> bool {
    // Also `! important`, and with a comment between.
    let value = match value.rsplit_once('!') {
        Some((value, last)) if last.trim() == "important" => value.trim(),
        _ => value,
    };
    let unknown = value.contains("var(") || value.contains("calc(");
    match name {
        "color" if unset => shade(without_variables(value)) != Shade::Dark,
        "color" | "-webkit-text-fill-color" => shade(value) != Shade::Dark,
        // What stands behind the comma of a `var()` may be what is seen, whatever the message sets. Without one there is no
        // background here.
        "background" | "background-color" => parts(value).iter().any(|part| {
            let seen = without_variables(part);
            (seen == *part || seen != "inherit")
                && parts(seen).iter().any(|part| shade(part) == Shade::Dark)
                || part.contains("var(") && names_a_dark_colour(part)
        }),
        "font-size" => unknown || pixels(value).is_some_and(|size| size < 5.0),
        "font" => parts(value)
            .iter()
            .filter_map(|part| pixels(part.split('/').next().unwrap_or_default()))
            .any(|size| size < 5.0),
        "height" | "max-height" | "width" | "max-width" => pixels(value) == Some(0.0),
        "position" => matches!(value, "absolute" | "fixed"),
        "opacity" | "clip" | "clip-path" | "transform" | "filter" | "mask" => value != "none",
        // Off the page. A list has a small one.
        _ if name.starts_with("margin")
            || matches!(name, "left" | "right" | "top" | "bottom" | "text-indent") =>
        {
            unknown
                || parts(value)
                    .iter()
                    .filter_map(|part| pixels(part))
                    .any(|size| size <= -50.0)
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shade {
    Dark,
    Light,
    Unknown,
}

/// The colour of what it stands in, which is looked at itself.
const SAME: [&str; 6] = [
    "inherit",
    "initial",
    "unset",
    "revert",
    "currentcolor",
    "auto",
];

/// Light is what is hard to see on white. Every colour with something missing in it counts as dark.
fn shade(colour: &str) -> Shade {
    const DARK: [&str; 26] = [
        "black",
        "windowtext",
        "navy",
        "blue",
        "darkblue",
        "mediumblue",
        "royalblue",
        "red",
        "darkred",
        "crimson",
        "firebrick",
        "green",
        "darkgreen",
        "gray",
        "grey",
        "dimgray",
        "dimgrey",
        "darkgray",
        "darkgrey",
        "darkslategray",
        "maroon",
        "purple",
        "indigo",
        "teal",
        "brown",
        "orange",
    ];
    let of = |channels: &[u32]| {
        if channels.iter().all(|c| *c >= 0xc0) {
            Shade::Light
        } else {
            Shade::Dark
        }
    };
    if DARK.contains(&colour) {
        return Shade::Dark;
    }
    if SAME.contains(&colour) {
        return Shade::Dark;
    }
    if let Some(hex) = colour.strip_prefix('#') {
        let digits: Option<Vec<u32>> = hex.chars().map(|c| c.to_digit(16)).collect();
        return match digits.as_deref() {
            Some([r, g, b]) => of(&[r * 17, g * 17, b * 17]),
            Some([r, r2, g, g2, b, b2]) => of(&[r * 16 + r2, g * 16 + g2, b * 16 + b2]),
            _ => Shade::Unknown,
        };
    }
    let inside = colour
        .strip_prefix("rgba(")
        .or_else(|| colour.strip_prefix("rgb("))
        .and_then(|c| c.strip_suffix(')'));
    let channels: Option<Vec<u32>> = inside.and_then(|c| {
        c.split([',', ' ', '/'])
            .filter(|c| !c.is_empty())
            .map(|c| c.parse().ok())
            .collect()
    });
    match channels.as_deref() {
        Some([r, g, b] | [r, g, b, 1]) => of(&[*r, *g, *b]),
        _ => Shade::Unknown,
    }
}

/// A size in pixels, roughly. `None` when it is no number.
fn pixels(value: &str) -> Option<f64> {
    let end = value
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(value.len());
    let number: f64 = value[..end].parse().ok()?;
    Some(match &value[end..] {
        "em" | "rem" | "ex" | "ch" | "vw" | "vh" | "pc" => number * 16.0,
        "%" => number * 0.16,
        "in" => number * 96.0,
        "cm" => number * 38.0,
        "mm" => number * 3.8,
        _ => number,
    })
}

/// The words of a value; what stands in brackets is one with the name before it.
fn parts(value: &str) -> Vec<&str> {
    let mut depth = 0;
    value
        .split(move |c: char| {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            depth <= 0 && c.is_whitespace()
        })
        .filter(|part| !part.is_empty())
        .collect()
}

/// With a space in the place of each comment. In a string and in a bare `url(..)` a `/*` begins none.
///
/// It knows no escapes, and need not: `can_hide` says yes to any that is left.
fn without_comments(css: &str) -> String {
    let mut out = String::new();
    let mut rest = css;
    while let Some(c) = rest.chars().next() {
        let end = if let Some(comment) = rest.strip_prefix("/*") {
            out.push(' ');
            rest = comment.split_once("*/").map_or("", |(_, after)| after);
            continue;
        } else if matches!(c, '"' | '\'') {
            // To the same quote, or to the end of the line, where a string that is not closed ends.
            let after = &rest[1..];
            let end = after.find([c, '\n', '\r', '\u{c}']);
            end.map_or(rest.len(), |end| end + 2)
        } else if rest.starts_with("url(") && !out.ends_with(in_a_name) {
            let after = rest[4..].trim_start();
            if after.starts_with(['"', '\'']) {
                rest.len() - after.len()
            } else {
                rest.find(')').map_or(rest.len(), |end| end + 1)
            }
        } else {
            c.len_utf8()
        };
        out.push_str(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_can_hide_a_text() {
        for css in [
            "color:#fff",
            "color: WHITE",
            "color:#FEFEFE !important",
            "color:rgb(250, 250, 250)",
            "color:rgba(0,0,0,0)",
            "color:transparent",
            "color:hsl(0,0%,100%)",
            "color:#00000000",
            "color:var(--x)",
            "color:snow",
            "background:#000",
            "background: url(x.png) #111 no-repeat",
            "background-color:black",
            "font-size:0",
            "font-size:0px",
            "font-size:.1em",
            "font-size:1pt",
            "font:0/0 a",
            "font-size:calc(1px - 1px)",
            "height:0;overflow:hidden",
            "position:absolute;left:-9999px",
            "text-indent:-999em",
            "margin-left:-2000px",
            "margin:0 0 0 -90%;margin-top:-100px",
            "opacity:0.01",
            "transform:scale(0)",
            "clip:rect(0 0 0 0)",
            "col\\6fr:#fff",
            "/* x */color/* y */:/* z */#fff",
            ".a{color:#111}.b{color:#fff}",
            // What only looks like a comment.
            "*{content:'/*';color:#fff;x:'*/'}",
            "*{content:\"/*\";color:#fff;x:\"*/\"}",
            "*{content:'/*';color/**/:#fff;x:'*/'}",
            "*{content:'\"/*';color:#fff;x:'*/'}",
            "*{content:'\n;color/**/:#fff}",
            "*{content:'\r;color/**/:#fff}",
            "*{content:'\u{c};color/**/:#fff}",
            "*{background:url('a)/*');color:#fff;x:'*/'}",
            "*{background:url(/*);color:#fff;x:url(*/)}",
            "*{background:url( a'/* );color:#fff;x:url(*/)}",
            "*{background:url( '/*' );color:#fff;x:'*/'}",
            // And what is one: a space, and no more.
            "background:#000/**/url(x.png)",
            "*{x:myurl(/*);color:#111;x:*/);color:#fff}",
            "*{x:/*'*/1;color:#fff;y:/*'*/1}",
            "background-color:#000! important",
            "position:absolute !/**/important",
            // A dark one behind the comma.
            "background:var(--a, #000)",
            "background-color:VAR(--A,VAR(--B,BLACK)) !important",
            "background:url(x.png) var(--a, #111 no-repeat)",
            "background:var(--a, var(--b, #000) no-repeat)",
            "background:url(x.png)var(--a,var(--b, url(y.png) black))",
        ] {
            assert!(can_hide(css, false), "{css}");
            assert!(can_hide(css, true) || css == "color:var(--x)", "{css}");
        }
    }

    /// What stands in what people type and paste: the line that warns is only read when it is not always there.
    #[test]
    fn an_ordinary_style_is_not_told() {
        for css in [
            "",
            "color:#333333;font-family:Arial, sans-serif;font-size:14px;line-height:1.5",
            "color: rgb(34, 34, 34); background-color: rgb(255, 255, 255); font-size: small",
            "color:windowtext;mso-fareast-language:EN-US",
            "color:#0563C1;text-decoration:underline",
            "color:inherit;background:none",
            "background:#f4f4f4;border:1px solid #ddd;padding:0 10px",
            "background-color: rgba(0, 0, 0, 0)",
            "background:var(--a, #f4f4f4)",
            "background:var(--a)",
            "background:var(--black, var(--b, inherit) url(black.png))",
            "/* color:#fff */ color:#333",
            "content:'/* color:#fff */';color:#333 !important",
            "background:url(//x.example/a.png) #fff;color:#333",
            "x:myurl(/*);color:#fff;*/1);color:#333",
            "margin:0cm;margin-bottom:.0001pt;font-size:11.0pt;font-family:\"Calibri\",sans-serif",
            "margin-left:36.0pt;text-indent:-18.0pt;mso-list:l0 level1 lfo1",
            "width:100%;max-width:600px;height:auto;min-height:0",
            "font:normal 12px/18px Arial",
            "/* Font Definitions */ @font-face {font-family:Calibri; panose-1:2 15 5 2 2 2 4 3 2 4;} p.MsoNormal {margin:0cm; font-size:11.0pt;} a:link {color:blue;} @page WordSection1 {size:612.0pt 792.0pt;}",
        ] {
            assert!(!can_hide(css, false) && !can_hide(css, true), "{css}");
        }
    }

    /// Without a value it is the colour of what it stands in, and what stands behind the comma is judged as any colour.
    #[test]
    fn a_colour_without_a_value_is_the_one_around_it() {
        for css in [
            "color:var(--linkColor)",
            "COLOR : VAR( --linkColor ) !important",
            "color:var(--a, #333)",
            "color:var(--a, var(--b, rgb(1, 2, 3)))",
            "color:var(--a,var(--b))",
        ] {
            assert!(!can_hide(css, true), "{css}");
            assert!(can_hide(css, false), "{css}");
        }
        for css in [
            "color:var(--a, white)",
            "color:VAR(--A,WHITE)",
            "color:var(--a, var(--b, #fff))",
            "color:var(--a,)",
            "color:var(--a, unknown)",
            "color:var(--a) white",
            "color:var(--a white)",
            "color:var(--)",
            "color:var(a)",
            "color:v\\61r(--a)",
            "color:#fff;color:var(--a)",
            // In every other place it stays unknown.
            "-webkit-text-fill-color:var(--a)",
            "font-size:var(--a)",
            "margin-left:var(--a)",
            "opacity:var(--a)",
        ] {
            assert!(can_hide(css, true), "{css}");
        }
        // As deep as a message can be long.
        let deep = 10_000;
        let of = |colour: &str| {
            format!(
                "color:{}{colour}{}",
                "var(--a,".repeat(deep),
                ")".repeat(deep)
            )
        };
        assert!(!can_hide(&of("#333"), true) && can_hide(&of("#fff"), true));
    }

    #[test]
    fn knows_what_can_set_a_custom_property() {
        for css in [
            "--x:#fff",
            "color:red;--X : white",
            ":root{--x:#fff}",
            "@property --x {syntax:'<color>';inherits:true;initial-value:white}",
            "@import url(https://x.example/a.css);",
            "@IMPORT 'a.css';",
            "\\2d\\2dx:#fff",
            "-\\2d x:#fff",
            "color:var(--y);--x:#fff",
            "/*var(*/--x:#fff",
            "content:\"/*\";--x:#fff;/**/",
            "<!----x:#fff",
            "<!/**/--x:#fff",
            "color:var(--a--b);/**/--x/**/:/**/#fff",
        ] {
            assert!(may_set(css), "{css}");
        }
        for css in [
            "",
            "color:var(--linkColor)",
            "color:var( --a, var(--b--c))",
            "<!-- p.MsoNormal {margin:0cm; color:#111} -->",
            "margin-left:-3px;-webkit-hyphens:none",
        ] {
            assert!(!may_set(css), "{css}");
        }
    }
}
