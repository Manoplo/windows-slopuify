//! La CLI. Es un ejecutable aparte porque un programa de ventana no puede
//! escribir bien en la terminal, y aquí la salida es lo importante.

use std::{path::Path, process::ExitCode};

use slopuify::{
    snapshot,
    theme::{Theme, schema_json},
};

const HELP: &str = "\
slop: herramientas para temas de Slopuify

  slop validate <theme.json>   comprueba un tema y lista todos sus errores
  slop apply <theme.json>      aplica el tema a Windows, guardando antes lo que había
  slop restore                 deja Windows como estaba antes del tema
  slop schema [archivo]        muestra o guarda el esquema JSON del formato

Código de salida: 0 correcto, 1 tema o archivo con errores, 2 comando mal escrito.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    let result = match args.as_slice() {
        ["validate", path] => Theme::load(Path::new(path))
            .map(|theme| println!("OK: {}", theme.name))
            .map_err(|e| e.to_string()),
        ["apply", path] => Theme::load(Path::new(path))
            .map_err(|e| e.to_string())
            .and_then(|theme| snapshot::apply(Path::new(path), &theme))
            .map(|msg| println!("{msg}")),
        ["restore"] => snapshot::restore().map(|msg| println!("{msg}")),
        ["schema"] => {
            print!("{}", schema_json());
            Ok(())
        }
        ["schema", path] => std::fs::write(path, schema_json())
            .map_err(|e| format!("no se pudo escribir {path}: {e}")),
        ["help" | "--help" | "-h"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
