//! Whether a style can hide or move a text. It looks at one declaration at a time and works nothing out: which one wins,
//! or which colour stands on which. When it does not know a value, it can.

/// Styling that a mail somebody typed does not have: a light or an unknown colour of the text, a dark one behind it, letters of next
/// to nothing, a place of its own or off the page, or anything that makes a text transparent, cut off or turned.
pub fn can_hide(css: &str) -> bool {
    let css = without_comments(&css.to_ascii_lowercase());
    // A name or a value written with escapes.
    css.contains('\\')
        || css.split([';', '{', '}']).any(|declaration| {
            declaration
                .split_once(':')
                .is_some_and(|(name, value)| hides(name.trim(), value.trim()))
        })
}

fn hides(name: &str, value: &str) -> bool {
    let value = value.trim_end_matches("!important").trim();
    let unknown = value.contains("var(") || value.contains("calc(");
    match name {
        "color" | "-webkit-text-fill-color" => shade(value) != Shade::Dark,
        "background" | "background-color" => parts(value)
            .iter()
            .any(|part| matches!(shade(part), Shade::Dark)),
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
    // The colour of what it stands in, which is looked at itself.
    const SAME: [&str; 6] = [
        "inherit",
        "initial",
        "unset",
        "revert",
        "currentcolor",
        "auto",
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

fn without_comments(css: &str) -> String {
    let mut out = String::new();
    let mut rest = css;
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        rest = rest[at + 2..]
            .split_once("*/")
            .map_or("", |(_, after)| after);
    }
    out + rest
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
        ] {
            assert!(can_hide(css), "{css}");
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
            "margin:0cm;margin-bottom:.0001pt;font-size:11.0pt;font-family:\"Calibri\",sans-serif",
            "margin-left:36.0pt;text-indent:-18.0pt;mso-list:l0 level1 lfo1",
            "width:100%;max-width:600px;height:auto;min-height:0",
            "font:normal 12px/18px Arial",
            "/* Font Definitions */ @font-face {font-family:Calibri; panose-1:2 15 5 2 2 2 4 3 2 4;} p.MsoNormal {margin:0cm; font-size:11.0pt;} a:link {color:blue;} @page WordSection1 {size:612.0pt 792.0pt;}",
        ] {
            assert!(!can_hide(css), "{css}");
        }
    }
}
