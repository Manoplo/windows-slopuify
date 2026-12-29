//! Compara un JSON con el esquema del formato y apunta todo lo que no encaja.
//!
//! `serde` se para en el primer error y no dice dónde está si hay piezas con `type`.
//! Aquí se recorre todo, con la ruta de cada fallo: una persona o una IA pueden
//! corregirlo de una vez. Solo entiende lo que usa nuestro esquema.

use serde_json::{Map, Value};

pub fn check(schema: &Value, value: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    Walk {
        root: schema,
        errors: &mut errors,
    }
    .visit(schema, value, "");
    errors
}

struct Walk<'a> {
    root: &'a Value,
    errors: &'a mut Vec<String>,
}

impl<'a> Walk<'a> {
    fn fail(&mut self, path: &str, why: String) {
        self.errors.push(if path.is_empty() {
            why
        } else {
            format!("{path}: {why}")
        });
    }

    fn resolve(&self, schema: &'a Value) -> &'a Value {
        schema["$ref"]
            .as_str()
            .and_then(|r| r.strip_prefix('#'))
            .and_then(|r| self.root.pointer(r))
            .unwrap_or(schema)
    }

    fn visit(&mut self, schema: &'a Value, value: &Value, path: &str) {
        let schema = self.resolve(schema);
        if let Some(options) = schema["anyOf"].as_array() {
            // Solo sale de los campos opcionales: el valor, o nada.
            if !value.is_null() {
                self.visit(&options[0], value, path);
            }
            return;
        }
        if let Some(options) = schema["oneOf"].as_array() {
            self.one_of(options, value, path);
            return;
        }
        if let Some(options) = schema["enum"].as_array() {
            if !options.contains(value) {
                self.fail(path, format!("{value} no vale; usa {}", list(options)));
            }
            return;
        }
        if !self.type_fits(&schema["type"], value, path) {
            return;
        }
        match value {
            Value::Number(n) => self.number(schema, n.as_f64().unwrap_or(f64::NAN), path),
            Value::String(s) => self.string(schema, s, path),
            Value::Array(items) => {
                self.count(
                    schema,
                    items.len(),
                    ["minItems", "maxItems"],
                    "elementos",
                    path,
                );
                for (i, item) in items.iter().enumerate() {
                    self.visit(&schema["items"], item, &format!("{path}[{i}]"));
                }
            }
            Value::Object(fields) => self.object(schema, fields, path),
            Value::Bool(_) | Value::Null => {}
        }
    }

    /// Piezas con `type`, o listas de nombres con explicación.
    fn one_of(&mut self, options: &'a [Value], value: &Value, path: &str) {
        let tag = |o: &'a Value| &self.resolve(o)["properties"]["type"]["const"];
        if options.iter().all(|o| tag(o).is_string()) {
            let names: Vec<_> = options.iter().map(|o| tag(o).clone()).collect();
            let Some(fields) = value.as_object() else {
                return self.fail(path, "debe ser un objeto".into());
            };
            let found = fields
                .get("type")
                .and_then(|t| names.iter().position(|n| n == t));
            match (found, fields.get("type")) {
                (Some(i), _) => self.visit(&options[i], value, path),
                (None, Some(t)) => self.fail(
                    &join(path, "type"),
                    format!("{t} no existe; usa {}", list(&names)),
                ),
                (None, None) => self.fail(path, format!("falta \"type\"; usa {}", list(&names))),
            }
            return;
        }
        // Con y sin explicación, `schemars` los separa en `const` y `enum`.
        let names: Vec<Value> = options
            .iter()
            .flat_map(|o| match o["enum"].as_array() {
                Some(several) => several.clone(),
                None => vec![o["const"].clone()],
            })
            .collect();
        if !names.contains(value) {
            self.fail(path, format!("{value} no vale; usa {}", list(&names)));
        }
    }

    fn type_fits(&mut self, wanted: &Value, value: &Value, path: &str) -> bool {
        let wanted: Vec<&str> = match wanted {
            Value::String(one) => vec![one],
            Value::Array(several) => several.iter().filter_map(Value::as_str).collect(),
            _ => return true,
        };
        let fits = |t: &str| match t {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "null" => value.is_null(),
            "integer" => value.is_i64() || value.is_u64(),
            _ => value.is_number(),
        };
        if wanted.iter().any(|t| fits(t)) {
            return true;
        }
        let name = match wanted[0] {
            "object" => "un objeto",
            "array" => "una lista",
            "string" => "un texto",
            "boolean" => "true o false",
            "integer" => "un número entero",
            _ => "un número",
        };
        self.fail(path, format!("debe ser {name}"));
        false
    }

    fn number(&mut self, schema: &Value, n: f64, path: &str) {
        let min = schema["minimum"].as_f64().unwrap_or(f64::MIN);
        let max = schema["maximum"].as_f64().unwrap_or(f64::MAX);
        if !(min..=max).contains(&n) {
            // `f32` quita la cola de decimales de los límites como 0.05.
            let (min, max) = (min as f32, max as f32);
            self.fail(path, format!("{n} debe estar entre {min} y {max}"));
        }
    }

    fn string(&mut self, schema: &Value, s: &str, path: &str) {
        self.count(
            schema,
            s.trim().chars().count(),
            ["minLength", "maxLength"],
            "caracteres",
            path,
        );
        // Los únicos textos con patrón son los colores.
        if let Some(pattern) = schema["pattern"].as_str() {
            let (digits, example) = if pattern.contains("{8}") {
                (8, "#RRGGBBAA, por ejemplo #FFFFFF40")
            } else {
                (6, "#RRGGBB, por ejemplo #8B7CF6")
            };
            let hex = s.strip_prefix('#').unwrap_or_default();
            if hex.len() != digits || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                self.fail(path, format!("color no válido {s:?}: usa {example}"));
            }
        }
    }

    fn count(&mut self, schema: &Value, n: usize, keys: [&str; 2], what: &str, path: &str) {
        let limit = |key: &str| schema[key].as_u64().map(|v| v as usize);
        let (min, max) = (limit(keys[0]).unwrap_or(0), limit(keys[1]));
        if n >= min && max.is_none_or(|max| n <= max) {
            return;
        }
        let range = match max {
            Some(max) if max == min => format!("{min}"),
            Some(max) => format!("entre {min} y {max}"),
            None => format!("al menos {min}"),
        };
        self.fail(path, format!("debe tener {range} {what}; tiene {n}"));
    }

    fn object(&mut self, schema: &'a Value, fields: &Map<String, Value>, path: &str) {
        let known = schema["properties"].as_object();
        for name in schema["required"].as_array().into_iter().flatten() {
            let name = name.as_str().unwrap_or_default();
            if !fields.contains_key(name) {
                self.fail(path, format!("falta {name:?}"));
            }
        }
        for (name, value) in fields {
            let at = join(path, name);
            if let Some(property) = known.and_then(|k| k.get(name)) {
                self.visit(property, value, &at);
            } else if schema["additionalProperties"].is_object() {
                self.visit(&schema["additionalProperties"], value, &at);
            } else {
                let names: Vec<_> = known.into_iter().flat_map(|k| k.keys()).cloned().collect();
                self.fail(path, format!("sobra {name:?}; admite {}", names.join(", ")));
            }
        }
    }
}

fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.into()
    } else {
        format!("{path}.{name}")
    }
}

fn list(names: &[Value]) -> String {
    names
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}
