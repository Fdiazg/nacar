//! De un JSON de ejemplo a sus tipos: TypeScript, Zod y Pydantic.
//! Los elementos de una lista se funden: lo que falta en alguno queda opcional.

use serde_json::Value;

use crate::i18n::tr;

#[derive(Clone, Debug, PartialEq)]
enum Base {
    /// Todavía no se vio ningún valor (null o lista vacía).
    Nothing,
    Bool,
    Integer,
    Decimal,
    Text,
    List(Box<Shape>),
    Object(Vec<Field>),
    Anything,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    base: Base,
    nullable: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Field {
    name: String,
    shape: Shape,
    optional: bool,
}

pub fn infer(v: &Value) -> Shape {
    let base = match v {
        Value::Null => return Shape { base: Base::Nothing, nullable: true },
        Value::Bool(_) => Base::Bool,
        Value::Number(n) if n.is_f64() => Base::Decimal,
        Value::Number(_) => Base::Integer,
        Value::String(_) => Base::Text,
        Value::Array(a) => Base::List(Box::new(a.iter().map(infer).reduce(merge).unwrap_or(Shape { base: Base::Nothing, nullable: false }))),
        Value::Object(o) => Base::Object(
            o.iter().map(|(k, v)| Field { name: k.clone(), shape: infer(v), optional: false }).collect(),
        ),
    };
    Shape { base, nullable: false }
}

fn merge(a: Shape, b: Shape) -> Shape {
    let nullable = a.nullable || b.nullable;
    let base = match (a.base, b.base) {
        (Base::Nothing, x) | (x, Base::Nothing) => x,
        (Base::Integer, Base::Decimal) | (Base::Decimal, Base::Integer) => Base::Decimal,
        (Base::List(x), Base::List(y)) => Base::List(Box::new(merge(*x, *y))),
        (Base::Object(mut x), Base::Object(y)) => {
            for c in &mut x {
                c.optional |= !y.iter().any(|d| d.name == c.name);
            }
            for d in y {
                if let Some(c) = x.iter_mut().find(|c| c.name == d.name) {
                    c.shape = merge(c.shape.clone(), d.shape);
                    c.optional |= d.optional;
                } else {
                    x.push(Field { optional: true, ..d });
                }
            }
            Base::Object(x)
        }
        (x, y) if x == y => x,
        _ => Base::Anything,
    };
    Shape { base, nullable }
}

fn is_identifier(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn js_key(s: &str) -> String {
    if is_identifier(s) { s.to_owned() } else { Value::from(s).to_string() }
}

/// Nombre del tipo raíz en el código generado.
fn root_name() -> &'static str {
    tr("Datos", "Data")
}

pub fn typescript(t: &Shape) -> String {
    format!("type {} = {};", root_name(), ts_type(t, 0))
}

fn ts_type(t: &Shape, n: usize) -> String {
    let s = match &t.base {
        Base::Nothing if t.nullable => return "null".to_owned(),
        Base::Nothing | Base::Anything => "unknown".to_owned(),
        Base::Bool => "boolean".to_owned(),
        Base::Integer | Base::Decimal => "number".to_owned(),
        Base::Text => "string".to_owned(),
        Base::List(x) if x.nullable => format!("({})[]", ts_type(x, n)),
        Base::List(x) => format!("{}[]", ts_type(x, n)),
        Base::Object(c) if c.is_empty() => "Record<string, unknown>".to_owned(),
        Base::Object(c) => {
            let p = "  ".repeat(n + 1);
            let f: String = c
                .iter()
                .map(|c| format!("{p}{}{}: {};\n", js_key(&c.name), if c.optional { "?" } else { "" }, ts_type(&c.shape, n + 1)))
                .collect();
            format!("{{\n{f}{}}}", "  ".repeat(n))
        }
    };
    if t.nullable { format!("{s} | null") } else { s }
}

pub fn zod(t: &Shape) -> String {
    {
    let n = root_name();
    format!("import {{ z }} from \"zod\";\n\nconst {n} = {};\ntype {n} = z.infer<typeof {n}>;", zod_type(t, 0))
}
}

fn zod_type(t: &Shape, n: usize) -> String {
    let s = match &t.base {
        Base::Nothing if t.nullable => return "z.null()".to_owned(),
        Base::Nothing | Base::Anything => "z.unknown()".to_owned(),
        Base::Bool => "z.boolean()".to_owned(),
        Base::Integer => "z.number().int()".to_owned(),
        Base::Decimal => "z.number()".to_owned(),
        Base::Text => "z.string()".to_owned(),
        Base::List(x) => format!("z.array({})", zod_type(x, n)),
        Base::Object(c) => {
            let p = "  ".repeat(n + 1);
            let f: String = c
                .iter()
                .map(|c| format!("{p}{}: {}{},\n", js_key(&c.name), zod_type(&c.shape, n + 1), if c.optional { ".optional()" } else { "" }))
                .collect();
            format!("z.object({{\n{f}{}}})", "  ".repeat(n))
        }
    };
    if t.nullable { format!("{s}.nullable()") } else { s }
}

const RESERVED: [&str; 22] = [
    "and", "as", "class", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in",
    "is", "lambda", "not", "or", "pass", "return", "with",
];

struct Classes {
    classes: Vec<String>,
    names: Vec<String>,
    alias: bool,
    any: bool,
}

pub fn pydantic(t: &Shape) -> String {
    let mut c = Classes { classes: Vec::new(), names: Vec::new(), alias: false, any: false };
    let root = c.render_type(t, root_name());
    let mut imports = String::from("BaseModel");
    if c.alias {
        imports.push_str(", Field");
    }
    let mut out = if c.any { "from typing import Any\n\n".to_owned() } else { String::new() };
    if !c.classes.is_empty() {
        out.push_str(&format!("from pydantic import {imports}\n\n\n{}", c.classes.join("\n\n")));
    }
    if root != root_name() {
        out.push_str(&format!("{}{} = {root}\n", if out.is_empty() || out.ends_with("\n\n") { "" } else { "\n\n" }, tr("Lista", "List")));
    }
    out.trim_end().to_owned()
}

impl Classes {
    fn render_type(&mut self, t: &Shape, name: &str) -> String {
        let s = match &t.base {
            Base::Nothing if t.nullable => return "None".to_owned(),
            Base::Nothing | Base::Anything => {
                self.any = true;
                "Any".to_owned()
            }
            Base::Bool => "bool".to_owned(),
            Base::Integer => "int".to_owned(),
            Base::Decimal => "float".to_owned(),
            Base::Text => "str".to_owned(),
            Base::List(x) => format!("list[{}]", self.render_type(x, name)),
            Base::Object(fields) => self.render_class(fields, name),
        };
        if t.nullable { format!("{s} | None") } else { s }
    }

    fn render_class(&mut self, fields: &[Field], base: &str) -> String {
        let mut name = base.to_owned();
        let mut n = 2;
        while self.names.contains(&name) {
            name = format!("{base}{n}");
            n += 1;
        }
        self.names.push(name.clone());
        let mut body = String::new();
        // Pydantic acepta cualquier orden: se conserva el del JSON.
        for c in fields {
            let t = self.render_type(&c.shape, &pascal(&c.name));
            let t = if c.optional && !c.shape.nullable && t != "None" { format!("{t} | None") } else { t };
            let valid = is_identifier(&c.name) && !c.name.starts_with('_') && !RESERVED.contains(&c.name.as_str());
            if valid {
                body.push_str(&format!("    {}: {t}{}\n", c.name, if c.optional { " = None" } else { "" }));
            } else {
                self.alias = true;
                let alias = Value::from(c.name.as_str());
                let default = if c.optional { "default=None, " } else { "" };
                body.push_str(&format!("    {}: {t} = Field({default}alias={alias})\n", to_identifier(&c.name)));
            }
        }
        if body.is_empty() {
            body.push_str("    pass\n");
        }
        // Las clases de adentro ya quedaron escritas antes que esta.
        self.classes.push(format!("class {name}(BaseModel):\n{body}"));
        name
    }
}

fn pascal(s: &str) -> String {
    let p: String = s
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|p| !p.is_empty())
        .map(|p| p[..1].to_uppercase() + &p[1..])
        .collect();
    if p.is_empty() || p.as_bytes()[0].is_ascii_digit() { format!("{}{p}", tr("Campo", "Field")) } else { p }
}

fn to_identifier(s: &str) -> String {
    let p: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let p = p.trim_matches('_');
    if RESERVED.contains(&p) {
        format!("{p}_")
    } else if p.is_empty() || p.as_bytes()[0].is_ascii_digit() {
        format!("{}_{p}", tr("campo", "field"))
    } else {
        p.to_owned()
    }
}

/// Un JSON escrito como literal de Python.
pub fn python_literal(v: &Value, n: usize) -> String {
    let (p, end) = ("    ".repeat(n + 1), "    ".repeat(n));
    match v {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Array(a) if !a.is_empty() => {
            let f: String = a.iter().map(|x| format!("{p}{},\n", python_literal(x, n + 1))).collect();
            format!("[\n{f}{end}]")
        }
        Value::Object(o) if !o.is_empty() => {
            let f: String =
                o.iter().map(|(k, x)| format!("{p}{}: {},\n", Value::from(k.as_str()), python_literal(x, n + 1))).collect();
            format!("{{\n{f}{end}}}")
        }
        v => v.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_json(s: &str) -> Shape {
        infer(&serde_json::from_str(s).unwrap())
    }

    #[test]
    fn merges_list_elements() {
        let t = from_json(r#"{"items":[{"id":1,"nota":null},{"id":2.5,"nota":"x","extra":true}]}"#);
        assert_eq!(
            typescript(&t),
            "type Datos = {\n  items: {\n    id: number;\n    nota: string | null;\n    extra?: boolean;\n  }[];\n};"
        );
        let z = zod(&t);
        assert!(z.contains("nota: z.string().nullable(),") && z.contains("extra: z.boolean().optional(),"), "{z}");
    }

    #[test]
    fn pydantic_declares_before_use_and_handles_names() {
        let p = pydantic(&from_json(r#"{"cliente":{"class":"a","x-id":1},"ruta":[]}"#));
        assert!(p.find("class Cliente").unwrap() < p.find("class Datos").unwrap(), "{p}");
        assert!(p.contains("class_: str = Field(alias=\"class\")") && p.contains("x_id: int = Field(alias=\"x-id\")"), "{p}");
        assert!(p.contains("ruta: list[Any]") && p.starts_with("from typing import Any"), "{p}");
    }

    #[test]
    fn list_at_root() {
        assert!(pydantic(&from_json(r#"[{"a":1}]"#)).ends_with("Lista = list[Datos]"));
        assert_eq!(typescript(&from_json("[1,null]")), "type Datos = (number | null)[];");
    }

    #[test]
    fn equal_keys_do_not_collide() {
        let p = pydantic(&from_json(r#"{"a":{"b":{"x":1}},"c":{"b":{"y":1}}}"#));
        assert!(p.contains("class B(") && p.contains("class B2("), "{p}");
    }

    #[test]
    fn english_generated_names() {
        use crate::i18n::{Lang, with_lang};
        with_lang(Lang::En, || {
            let t = from_json(r#"{"items":[{"id":1}],"1st":2}"#);
            assert!(typescript(&t).starts_with("type Data = {"));
            assert!(zod(&t).contains("const Data = z.object") && zod(&t).contains("type Data = z.infer<typeof Data>;"));
            let p = pydantic(&t);
            assert!(p.contains("class Data(BaseModel)") && p.contains("1st") && p.contains("field_1st: int = Field(alias=\"1st\")"), "{p}");
            assert!(pydantic(&from_json(r#"[{"a":1}]"#)).ends_with("List = list[Data]"));
            assert!(pydantic(&from_json(r#"{"3d":{"a":1}}"#)).contains("class Field3d("));
        });
    }
}
