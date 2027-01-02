//! Datos vivos dentro de los textos de un tema: `{time}`, `{cpu}`…

/// Los nombres que un tema puede poner entre llaves.
pub const PLACEHOLDERS: [&str; 18] = [
    "time", "hour", "minute", "date", "weekday", "day", "month", "year", "greeting", "mood", "cpu",
    "ram", "app", "title", "artist", "album", "elapsed", "length",
];

/// The ones that only mean something while there is music.
const MUSIC: [&str; 5] = ["title", "artist", "album", "elapsed", "length"];

/// Whether a text shows something about the music.
pub fn mentions_music(text: &str) -> bool {
    mentions(text, &MUSIC)
}

/// Whether a text shows any of those data.
pub fn mentions(text: &str, names: &[&str]) -> bool {
    let wanted = |p: &Part| matches!(p, Part::Data(name) if names.contains(&&*capital(name).0));
    parts(text).is_ok_and(|parts| parts.iter().any(wanted))
}

/// `{Month}` asks for `{month}` with a capital letter. The name of the data, and whether it does.
fn capital(name: &str) -> (String, bool) {
    let mut letters = name.chars();
    match letters.next() {
        Some(c) if c.is_ascii_uppercase() => {
            let c = c.to_ascii_lowercase();
            (std::iter::once(c).chain(letters).collect(), true)
        }
        _ => (name.into(), false),
    }
}

fn with_capital(text: String) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(c) => c.to_uppercase().chain(letters).collect(),
        None => text,
    }
}

/// Trozos de un texto: literal, o el nombre de un dato.
enum Part<'a> {
    Plain(&'a str),
    Data(&'a str),
}

fn parts(text: &str) -> Result<Vec<Part<'_>>, String> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let close = after
            .find('}')
            .ok_or("hay una llave `{` sin cerrar".to_string())?;
        parts.push(Part::Plain(&rest[..open]));
        parts.push(Part::Data(&after[..close]));
        rest = &after[close + 1..];
    }
    parts.push(Part::Plain(rest));
    Ok(parts)
}

/// Qué está mal en las llaves de un texto, si algo lo está.
pub fn problem(text: &str) -> Option<String> {
    let known = PLACEHOLDERS.map(|p| format!("{{{p}}}")).join(", ");
    match parts(text) {
        Err(e) => Some(e),
        Ok(parts) => parts.iter().find_map(|p| match p {
            Part::Data(name) if !PLACEHOLDERS.contains(&&*capital(name).0) => {
                Some(format!("{{{name}}} no existe; usa {known}"))
            }
            _ => None,
        }),
    }
}

/// El texto con los datos en su sitio. Un texto validado no puede fallar; si aun así
/// está mal, se muestra tal cual.
pub fn fill(text: &str, data: impl Fn(&str) -> String) -> String {
    let Ok(parts) = parts(text) else {
        return text.into();
    };
    parts
        .into_iter()
        .map(|p| match p {
            Part::Plain(s) => s.to_string(),
            Part::Data(name) => match capital(name) {
                (name, true) => with_capital(data(&name)),
                (name, false) => data(&name),
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_and_reports() {
        assert_eq!(fill("a {x} b{y}", |n| n.repeat(2)), "a xx byy");
        assert_eq!(fill("{Élan} {Month}", |n| n.into()), "Élan Month");
        assert!(problem("{Month} {month}").is_none() && problem("{MONTH}").is_some());
        assert!(mentions_music("{Title}"));
        assert!(problem("Son las {time}.").is_none());
        assert!(problem("{hora}").unwrap().contains("{time}"));
        assert!(problem("{time").unwrap().contains("sin cerrar"));
        assert!(MUSIC.iter().all(|name| PLACEHOLDERS.contains(name)));
        assert!(mentions_music("♪ {title}") && !mentions_music("title {time}"));
    }
}
