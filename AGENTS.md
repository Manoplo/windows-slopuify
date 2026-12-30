# Slopuify

Escritorio con temas para Windows 11, en Rust. Un theme es un `theme.json`; el programa lo monta.

## Si te piden crear o cambiar un theme

No hace falta tocar el código. Antes de contestar, lee la guía entera: [assets/slopuify-theme.md](assets/slopuify-theme.md). Dice qué preguntar y en qué orden; la primera respuesta es siempre la misma pregunta.

El programa `slop` está en `target\release\slop.exe`. Si no existe: `cargo build --release`. Los themes nuevos no van en este repositorio: `slop new` dice dónde.

## Si cambias el código

- Comprueba con `cargo test`, `cargo clippy --all-targets` y `cargo fmt --check`.
- Si cambia el formato: `cargo run --bin slop -- schema themes/theme.schema.json`.
- `ESCENA_PRUEBA=1` y `SLOPUIFY_DATA=<carpeta>` prueban la app fuera de la pantalla y sin tocar Windows ni los datos del usuario.
