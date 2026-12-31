//! Datos vivos dentro de los textos de un tema: `{time}`, `{cpu}`…

/// Los nombres que un tema puede poner entre llaves.
pub const PLACEHOLDERS: [&str; 14] = [
    "time", "hour", "minute", "date", "greeting", "mood", "cpu", "ram", "app", "title", "artist",
    "album", "elapsed", "length",
];

/// The ones that only mean something while there is music.
const MUSIC: [&str; 5] = ["title", "artist", "album", "elapsed", "length"];

/// Whether a text shows something about the music.
pub fn mentions_music(text: &str) -> bool {
    MUSIC
        .iter()
        .any(|name| text.contains(&format!("{{{name}}}")))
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
            Part::Data(name) if !PLACEHOLDERS.contains(name) => {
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
            Part::Data(name) => data(name),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_and_reports() {
        assert_eq!(fill("a {x} b{y}", |n| n.to_uppercase()), "a X bY");
        assert!(problem("Son las {time}.").is_none());
        assert!(problem("{hora}").unwrap().contains("{time}"));
        assert!(problem("{time").unwrap().contains("sin cerrar"));
        assert!(MUSIC.iter().all(|name| PLACEHOLDERS.contains(name)));
        assert!(mentions_music("♪ {title}") && !mentions_music("title {time}"));
    }
}
