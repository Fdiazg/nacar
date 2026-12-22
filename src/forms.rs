//! Reconoce qué es un texto copiado y en qué otras formas se puede pegar.
//! Sin estado ni ventana: entra un texto, sale una `Reading`.

use chrono::{DateTime, Datelike, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use serde_json::Value;

use crate::i18n::{Lang, lang, tr};
use crate::typegen;

/// Por encima de este tamaño el texto se guarda igual, pero no se analiza.
const ANALYSIS_LIMIT: usize = 400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Color,
    Image,
    Files,
    Link,
    Numbers,
    Json,
    Jwt,
    Curl,
    Date,
    Calculation,
    Text,
}

impl Kind {
    /// Palabra con la que se encuentra en el buscador.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Color => "color",
            Kind::Image => tr("imagen", "image"),
            Kind::Files => tr("archivo", "file"),
            Kind::Link => tr("enlace", "link"),
            Kind::Numbers => tr("números", "numbers"),
            Kind::Json => "json",
            Kind::Jwt => "jwt token",
            Kind::Curl => "curl",
            Kind::Date => tr("fecha", "date"),
            Kind::Calculation => tr("cálculo", "calculation"),
            Kind::Text => tr("texto", "text"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub name: &'static str,
    pub value: String,
}

fn form(name: &'static str, value: impl Into<String>) -> Form {
    Form { name, value: value.into() }
}

/// Lo que se muestra en grande para la forma original.
#[derive(Clone, Debug, PartialEq)]
pub enum Face {
    Phrase { title: String, detail: String },
    Code(String),
    Swatch,
}

#[derive(Clone, Debug)]
pub struct Reading {
    pub kind: Kind,
    pub name: String,
    pub face: Face,
    /// La primera es siempre «Tal cual» (`as_is`).
    pub forms: Vec<Form>,
    /// Color sRGB, si la copia es un color.
    pub color: Option<[u8; 3]>,
}

impl Reading {
    fn new(kind: Kind, name: impl Into<String>, face: Face, original: &str, others: Vec<Form>) -> Self {
        let mut forms = vec![form(as_is(), original)];
        forms.extend(others);
        Reading { kind, name: name.into(), face, forms, color: None }
    }
}

pub fn as_is() -> &'static str {
    tr("Tal cual", "As is")
}

/// Nombre de la forma que junta todo en una línea.
pub fn one_line() -> &'static str {
    tr("En una línea", "One line")
}

fn phrase(title: impl Into<String>, detail: impl Into<String>) -> Face {
    Face::Phrase { title: title.into(), detail: detail.into() }
}

pub fn read(original: &str) -> Reading {
    let s = original.trim();
    if original.len() <= ANALYSIS_LIMIT {
        let readings = [color, link, jwt, curl, json, date, numbers];
        if let Some(l) = readings.iter().find_map(|f| f(original, s)) {
            return l;
        }
    }
    text(original, s)
}

// ---------------------------------------------------------------- color

fn color(original: &str, s: &str) -> Option<Reading> {
    let h = s.strip_prefix('#')?;
    if !matches!(h.len(), 3 | 6) || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let h: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_owned() };
    let n = u32::from_str_radix(&h, 16).ok()?;
    let rgb = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
    let mut l = Reading::new(
        Kind::Color,
        s.to_uppercase(),
        Face::Swatch,
        original,
        vec![
            form("RGB", format!("rgb({} {} {})", rgb[0], rgb[1], rgb[2])),
            form("HSL", hsl(rgb)),
            form("OKLCH", oklch(rgb).0),
            form(tr("Variable CSS", "CSS variable"), format!("--color-{}: {s};", tr("acento", "accent"))),
        ],
    );
    l.color = Some(rgb);
    Some(l)
}

fn hsl(rgb: [u8; 3]) -> String {
    let [r, g, b] = rgb.map(|c| f64::from(c) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (d, l) = (max - min, (max + min) / 2.0);
    let s = if d == 0.0 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()) };
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    format!("hsl({:.0} {:.0}% {:.0}%)", h * 60.0, s * 100.0, l * 100.0)
}

/// El color en OKLCH y su luminosidad (0..1), que decide el color del texto encima.
pub fn oklch(rgb: [u8; 3]) -> (String, f64) {
    let [r, g, b] = rgb.map(|c| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    });
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let lightness = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
    let a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    let b = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    let c = a.hypot(b);
    // En los grises el tono es ruido numérico.
    let h = if c < 0.0005 { 0.0 } else { b.atan2(a).to_degrees().rem_euclid(360.0) };
    (format!("oklch({lightness:.3} {c:.3} {h:.1})"), lightness)
}

// ---------------------------------------------------------------- enlace

fn is_tracker(param: &str) -> bool {
    let k = param.split('=').next().unwrap_or("").to_lowercase();
    k.starts_with("utm_") || k.starts_with("mc_") || matches!(k.as_str(), "fbclid" | "gclid" | "igshid" | "msclkid")
}

/// Quita los parámetros de rastreo sin recodificar el resto. Devuelve también cuántos había.
fn without_tracking(url: &str) -> (String, usize) {
    let (base, anchor) = url.split_once('#').map_or((url, None), |(b, a)| (b, Some(a)));
    let Some((path, query)) = base.split_once('?') else { return (url.to_owned(), 0) };
    let all: Vec<&str> = query.split('&').collect();
    let clean_params: Vec<&str> = all.iter().copied().filter(|p| !is_tracker(p)).collect();
    let mut out = path.to_owned();
    if !clean_params.is_empty() {
        out.push('?');
        out.push_str(&clean_params.join("&"));
    }
    if let Some(a) = anchor {
        out.push('#');
        out.push_str(a);
    }
    (out, all.len() - clean_params.len())
}

/// (dominio sin www, ruta) de una URL http(s).
fn split_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..end].rsplit('@').next()?;
    if host.is_empty() {
        return None;
    }
    let path = rest[end..].split(['?', '#']).next().unwrap_or("");
    Some((host.strip_prefix("www.").unwrap_or(host).to_owned(), path.to_owned()))
}

fn from_percent(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let pair = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten();
        if let Some(n) = pair.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            out.push(n);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

fn link(original: &str, s: &str) -> Option<Reading> {
    if s.chars().any(char::is_whitespace) {
        return None;
    }
    let (host, path) = split_url(s)?;
    let (clean_url, trackers) = without_tracking(s);
    let last = path.split('/').rfind(|p| !p.is_empty());
    let title = last.map_or_else(|| host.clone(), |p| from_percent(p).replace(['-', '_'], " "));
    let readable_path = from_percent(path.trim_end_matches('/'));
    let mut detail = readable_path.clone();
    if trackers > 0 {
        if !detail.is_empty() {
            detail.push('\n');
        }
        detail.push_str(&match (lang(), trackers) {
            (Lang::Es, 1) => "Trae 1 rastreador".to_owned(),
            (Lang::Es, n) => format!("Trae {n} rastreadores"),
            (Lang::En, 1) => "Has 1 tracker".to_owned(),
            (Lang::En, n) => format!("Has {n} trackers"),
        });
    }
    let mut others = Vec::new();
    if trackers > 0 {
        others.push(form(tr("Sin rastreo", "No trackers"), clean_url.clone()));
    }
    others.push(form("Markdown", format!("[{title}]({clean_url})")));
    others.push(form(tr("Solo el dominio", "Domain only"), host.clone()));
    Some(Reading::new(Kind::Link, format!("{host}{readable_path}"), phrase(host, detail), original, others))
}

// ---------------------------------------------------------------- jwt

fn jwt(original: &str, s: &str) -> Option<Reading> {
    use base64::Engine as _;
    let token = s.strip_prefix("Bearer ").unwrap_or(s).trim();
    let mut p = token.split('.');
    let (header, body, _signature) = (p.next()?, p.next()?, p.next()?);
    if p.next().is_some() || !header.starts_with("eyJ") {
        return None;
    }
    let decode_part = |x: &str| -> Option<Value> {
        let b = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(x.trim_end_matches('=')).ok()?;
        serde_json::from_slice(&b).ok()
    };
    decode_part(header)?;
    let claims = decode_part(body)?;
    let field = |names: &[&str]| {
        names.iter().find_map(|n| claims.get(*n)).and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_i64().map(|n| n.to_string())))
    };
    let who = field(&["name", "nombre", "email", "preferred_username", "sub"]);
    let expires = claims.get("exp").and_then(Value::as_i64).and_then(|e| Utc.timestamp_opt(e, 0).single());
    let status = match expires {
        Some(v) if v < Utc::now() => tr("Venció", "Expired"),
        _ => tr("Vigente", "Valid"),
    };
    let mut detail: Vec<String> = Vec::new();
    detail.push(expires.map_or_else(|| tr("Sin fecha de vencimiento", "No expiry date").to_owned(), |v| ago(v, Utc::now())));
    if let Some(q) = &who {
        detail.push(match field(&["role", "rol"]) {
            Some(r) => format!("{q}, {} {r}", tr("rol", "role")),
            None => q.clone(),
        });
    }
    let mut others = vec![form(tr("Contenido", "Contents"), serde_json::to_string_pretty(&claims).ok()?)];
    if let Some(v) = expires {
        others.push(form(tr("Vencimiento", "Expiry"), in_zone(v, chrono_tz::America::Santiago)));
    }
    others.push(form(tr("Cabecera", "Header"), format!("Authorization: Bearer {token}")));
    Some(Reading::new(
        Kind::Jwt,
        who.map_or_else(
            || tr("Token JWT", "JWT token").to_owned(),
            |q| match lang() {
                Lang::Es => format!("Token de {q}"),
                Lang::En => format!("{q}'s token"),
            },
        ),
        phrase(status, detail.join("\n")),
        original,
        others,
    ))
}

// ---------------------------------------------------------------- curl

#[derive(Debug, Default, PartialEq)]
struct Request {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
    user: Option<String>,
}

/// Parte una línea de comandos en palabras: comillas, barras y continuaciones de bash y cmd.
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\'' => {
                let a = current.get_or_insert_default();
                a.extend(it.by_ref().take_while(|c| *c != '\''));
            }
            '"' => {
                let a = current.get_or_insert_default();
                while let Some(c) = it.next() {
                    match c {
                        '"' => break,
                        '\\' if matches!(it.peek(), Some('"' | '\\' | '$' | '`')) => a.extend(it.next()),
                        c => a.push(c),
                    }
                }
            }
            '\\' | '^' if matches!(it.peek(), Some('\n' | '\r')) => {}
            '\\' => current.get_or_insert_default().extend(it.next()),
            c if c.is_whitespace() => out.extend(current.take()),
            c => current.get_or_insert_default().push(c),
        }
    }
    out.extend(current);
    out
}

fn parse_request(s: &str) -> Option<Request> {
    let mut args = words(s).into_iter();
    if !matches!(args.next()?.as_str(), "curl" | "curl.exe") {
        return None;
    }
    let mut p = Request::default();
    while let Some(arg) = args.next() {
        // `--opcion=valor` y `-XPOST` también valen.
        let (op, attached) = if let Some((a, b)) = arg.split_once('=').filter(|_| arg.starts_with("--")) {
            (a.to_owned(), Some(b.to_owned()))
        } else if arg.len() > 2 && arg.is_char_boundary(2) && matches!(&arg[..2], "-X" | "-H" | "-d" | "-u" | "-b") {
            (arg[..2].to_owned(), Some(arg[2..].to_owned()))
        } else {
            (arg, None)
        };
        let mut value = || attached.clone().or_else(|| args.next());
        match op.as_str() {
            "-X" | "--request" => p.method = value()?.to_uppercase(),
            "-H" | "--header" => {
                let v = value()?;
                let (k, v) = v.split_once(':')?;
                p.headers.push((k.trim().to_owned(), v.trim().to_owned()));
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-ascii" | "--data-urlencode" => {
                let v = value()?;
                p.body = Some(p.body.take().map_or(v.clone(), |c| format!("{c}&{v}")));
            }
            "--json" => {
                p.body = Some(value()?);
                p.headers.push(("Content-Type".into(), "application/json".into()));
            }
            "-u" | "--user" => p.user = value(),
            "-b" | "--cookie" => p.headers.push(("Cookie".into(), value()?)),
            "-A" | "--user-agent" => p.headers.push(("User-Agent".into(), value()?)),
            "-e" | "--referer" => p.headers.push(("Referer".into(), value()?)),
            "-o" | "--output" | "-m" | "--max-time" | "--connect-timeout" | "--retry" | "-x" | "--proxy" | "-w"
            | "--write-out" => {
                value()?;
            }
            "--url" => p.url = value()?,
            "-I" | "--head" => p.method = "HEAD".into(),
            o if o.starts_with('-') => {}
            o if p.url.is_empty() => p.url = o.to_owned(),
            _ => {}
        }
    }
    if p.url.is_empty() {
        return None;
    }
    if !p.url.contains("://") {
        p.url = format!("http://{}", p.url);
    }
    if p.method.is_empty() {
        p.method = if p.body.is_some() { "POST" } else { "GET" }.into();
    }
    Some(p)
}

fn indent(s: &str, n: usize) -> String {
    s.replace('\n', &format!("\n{}", " ".repeat(n)))
}

/// Literal de JavaScript o Python: ambos aceptan el escape de JSON.
fn literal(s: &str) -> String {
    Value::from(s).to_string()
}

impl Request {
    fn json_body(&self) -> Option<Value> {
        self.body.as_deref().and_then(|c| serde_json::from_str(c).ok()).filter(|v: &Value| v.is_object() || v.is_array())
    }

    fn fetch(&self) -> String {
        let mut ops = Vec::new();
        if self.method != "GET" {
            ops.push(format!("  method: {},", literal(&self.method)));
        }
        let mut hdrs: Vec<String> =
            self.headers.iter().map(|(k, v)| format!("    {}: {},", literal(k), literal(v))).collect();
        if let Some(u) = &self.user {
            hdrs.push(format!("    \"Authorization\": \"Basic \" + btoa({}),", literal(u)));
        }
        if !hdrs.is_empty() {
            ops.push(format!("  headers: {{\n{}\n  }},", hdrs.join("\n")));
        }
        if let Some(v) = self.json_body() {
            let v = serde_json::to_string_pretty(&v).unwrap_or_default();
            ops.push(format!("  body: JSON.stringify({}),", indent(&v, 2)));
        } else if let Some(c) = &self.body {
            ops.push(format!("  body: {},", literal(c)));
        }
        let url = literal(&self.url);
        let ops = if ops.is_empty() { String::new() } else { format!(", {{\n{}\n}}", ops.join("\n")) };
        format!("const res = await fetch({url}{ops});\nconst {} = await res.json();", tr("datos", "data"))
    }

    fn httpx(&self) -> String {
        let mut ops = vec![format!("    {},", literal(&self.url))];
        if !self.headers.is_empty() {
            let hdrs: Vec<String> =
                self.headers.iter().map(|(k, v)| format!("        {}: {},", literal(k), literal(v))).collect();
            ops.push(format!("    headers={{\n{}\n    }},", hdrs.join("\n")));
        }
        if let Some(u) = &self.user {
            let (a, b) = u.split_once(':').unwrap_or((u, ""));
            ops.push(format!("    auth=({}, {}),", literal(a), literal(b)));
        }
        if let Some(v) = self.json_body() {
            ops.push(format!("    json={},", indent(&typegen::python_literal(&v, 0), 4)));
        } else if let Some(c) = &self.body {
            ops.push(format!("    content={},", literal(c)));
        }
        let (function, first) = match self.method.as_str() {
            m @ ("GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS")
                // Los atajos get/delete/head de httpx no aceptan cuerpo.
                if self.body.is_none() || matches!(m, "POST" | "PUT" | "PATCH") =>
            {
                (m.to_lowercase(), String::new())
            }
            m => ("request".to_owned(), format!("    {},\n", literal(m))),
        };
        format!("import httpx\n\nres = httpx.{function}(\n{first}{}\n)\n{} = res.json()", ops.join("\n"), tr("datos", "data"))
    }
}

fn curl(original: &str, s: &str) -> Option<Reading> {
    if !s.starts_with("curl") {
        return None;
    }
    let p = parse_request(s)?;
    let (host, path) = split_url(&p.url)?;
    let target = if path.len() > 1 { &path } else { &host };
    Some(Reading::new(
        Kind::Curl,
        format!("{} {target}", p.method),
        phrase(p.method.clone(), p.url.clone()),
        original,
        vec![form("fetch", p.fetch()), form("httpx", p.httpx()), form(tr("Solo la URL", "URL only"), p.url.clone())],
    ))
}

// ---------------------------------------------------------------- json

fn json(original: &str, s: &str) -> Option<Reading> {
    if !matches!(s.as_bytes().first(), Some(b'{' | b'[')) {
        return None;
    }
    let v: Value = serde_json::from_str(s).ok()?;
    let name = match &v {
        Value::Object(o) if o.is_empty() => tr("JSON vacío", "Empty JSON").to_owned(),
        Value::Object(o) => format!("JSON: {}", o.keys().take(4).cloned().collect::<Vec<_>>().join(", ")),
        Value::Array(a) if a.len() == 1 => tr("Lista con 1 elemento", "List with 1 item").to_owned(),
        Value::Array(a) => match lang() {
            Lang::Es => format!("Lista con {} elementos", a.len()),
            Lang::En => format!("List with {} items", a.len()),
        },
        _ => return None,
    };
    let pretty = serde_json::to_string_pretty(&v).ok()?;
    let layout = if s.contains('\n') { form(one_line(), v.to_string()) } else { form(tr("Ordenado", "Formatted"), pretty.clone()) };
    let shape = typegen::infer(&v);
    Some(Reading::new(
        Kind::Json,
        name,
        Face::Code(if s.contains('\n') { s.to_owned() } else { pretty }),
        original,
        vec![
            form("TypeScript", typegen::typescript(&shape)),
            form("Zod", typegen::zod(&shape)),
            form("Pydantic", typegen::pydantic(&shape)),
            layout,
        ],
    ))
}

// ---------------------------------------------------------------- fecha

const DAYS_ES: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];
const DAYS_EN: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS_ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn in_zone(t: DateTime<Utc>, zone: Tz) -> String {
    let t = t.with_timezone(&zone);
    let (day, month) = (t.weekday().num_days_from_monday() as usize, t.month0() as usize);
    match lang() {
        Lang::Es => format!(
            "{} {} {} {}, {:02}:{:02}",
            DAYS_ES[day],
            t.day(),
            MONTHS_ES[month],
            t.year(),
            t.hour(),
            t.minute()
        ),
        Lang::En => format!(
            "{}, {} {}, {}, {:02}:{:02}",
            DAYS_EN[day],
            MONTHS_EN[month],
            t.day(),
            t.year(),
            t.hour(),
            t.minute()
        ),
    }
}

pub fn ago(t: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let d = (now - t).num_seconds();
    let (n, unit) = match d.unsigned_abs() {
        0..45 => return tr("recién", "just now").to_owned(),
        s @ 45..3_600 => ((s as f64 / 60.0).round() as u64, "min"),
        s @ 3_600..86_400 => (s / 3_600, "h"),
        s @ 86_400..2_592_000 => (s / 86_400, "day"),
        s @ 2_592_000..31_536_000 => (s / 2_592_000, "month"),
        s => (s / 31_536_000, "year"),
    };
    let past = d >= 0;
    match lang() {
        Lang::Es => {
            let (unit, plural) = match (unit, n != 1) {
                ("day", false) => ("día", ""),
                ("day", true) => ("día", "s"),
                ("month", false) => ("mes", ""),
                ("month", true) => ("mes", "es"),
                ("year", false) => ("año", ""),
                ("year", true) => ("año", "s"),
                (u, _) => (u, ""),
            };
            format!("{} {n} {unit}{plural}", if past { "hace" } else { "en" })
        }
        Lang::En => {
            let plural = if n != 1 && unit != "min" && unit != "h" { "s" } else { "" };
            if past { format!("{n} {unit}{plural} ago") } else { format!("in {n} {unit}{plural}") }
        }
    }
}

fn date(original: &str, s: &str) -> Option<Reading> {
    let t = if s.bytes().all(|b| b.is_ascii_digit()) && matches!(s.len(), 10 | 13) {
        let n: i64 = s.parse().ok()?;
        let t = Utc.timestamp_millis_opt(if s.len() == 10 { n * 1000 } else { n }).single()?;
        // Un número de 10 cifras fuera de este rango es más probable que sea un teléfono o un id.
        (2001..2100).contains(&t.year()).then_some(t)?
    } else {
        DateTime::parse_from_rfc3339(s).ok()?.with_timezone(&Utc)
    };
    let santiago = in_zone(t, chrono_tz::America::Santiago);
    let (day, hour) = santiago.rsplit_once(", ")?;
    Some(Reading::new(
        Kind::Date,
        santiago.clone(),
        phrase(hour, format!("{day} {}\n{}", tr("en Santiago", "in Santiago"), ago(t, Utc::now()))),
        original,
        vec![
            form("Santiago", santiago.clone()),
            form("Madrid", in_zone(t, chrono_tz::Europe::Madrid)),
            form("ISO", t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
            form("Unix", t.timestamp().to_string()),
        ]
        .into_iter()
        .filter(|f| f.value != s)
        .collect(),
    ))
}

// ---------------------------------------------------------------- números

/// Número sin ceros de sobra y con seis decimales como mucho.
pub fn format_number(n: f64) -> String {
    let s = format!("{n:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_owned() } else { s.to_owned() }
}

/// Lee «12.990», «1.234,5» o «3.14»: un punto seguido de tres cifras separa miles.
fn number(s: &str) -> Option<f64> {
    let s = s.trim().trim_start_matches('$').trim();
    if !s.bytes().any(|b| b.is_ascii_digit()) || !s.bytes().all(|b| b.is_ascii_digit() || b"-.,".contains(&b)) {
        return None;
    }
    let parts: Vec<&str> = s.split(',').next()?.split('.').collect();
    let miles = parts.len() > 1 && parts[1..].iter().all(|p| p.len() == 3) && parts[0].trim_start_matches('-') != "0";
    let s = if miles { s.replace('.', "") } else { s.to_owned() };
    s.replace(',', ".").parse().ok()
}

fn numbers(original: &str, s: &str) -> Option<Reading> {
    let n: Vec<f64> = s.lines().filter(|l| !l.trim().is_empty()).map(number).collect::<Option<_>>()?;
    if n.len() < 2 {
        return None;
    }
    let sum: f64 = n.iter().sum();
    let all: Vec<String> = n.iter().copied().map(format_number).collect();
    let mut detail = format!("{} {}", tr("suma de", "sum of"), all.iter().take(6).cloned().collect::<Vec<_>>().join(" + "));
    if n.len() > 6 {
        detail.push_str(&format!(" {} {} {}", tr("y", "and"), n.len() - 6, tr("más", "more")));
    }
    Some(Reading::new(
        Kind::Numbers,
        format!("{} {}", n.len(), tr("números", "numbers")),
        phrase(format_number(sum), detail),
        original,
        vec![
            form(tr("Suma", "Sum"), format_number(sum)),
            form(tr("Promedio", "Average"), format_number(sum / n.len() as f64)),
            form(tr("Lista JSON", "JSON list"), format!("[{}]", all.join(", "))),
            form(one_line(), all.join(", ")),
        ],
    ))
}

// ---------------------------------------------------------------- texto

fn clean_text(s: &str) -> String {
    let s = s.replace(['\u{200b}', '\u{feff}'], "").replace("\r\n", "\n");
    let mut out_lines: Vec<String> = Vec::new();
    for l in s.lines() {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        // Como mucho una línea en blanco seguida.
        if !(l.is_empty() && out_lines.last().is_none_or(String::is_empty)) {
            out_lines.push(l);
        }
    }
    out_lines.join("\n").trim_end().to_owned()
}

fn for_url(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

fn text(original: &str, s: &str) -> Reading {
    let name: String = s.lines().next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = if name.is_empty() { tr("Espacio en blanco", "Whitespace").to_owned() } else { name.chars().take(120).collect() };
    let mut others = Vec::new();
    if original.len() <= ANALYSIS_LIMIT && !s.is_empty() {
        let l = clean_text(s);
        let single_line = !s.contains('\n');
        if l != original {
            others.push(form(tr("Limpio", "Cleaned"), l.clone()));
        }
        if single_line {
            others.push(form(tr("MAYÚSCULAS", "UPPERCASE"), l.to_uppercase()));
            others.push(form(tr("minúsculas", "lowercase"), l.to_lowercase()));
            let url = for_url(&l);
            if l.len() <= 160 && !url.is_empty() {
                others.push(form(tr("para-url", "url-slug"), url));
            }
        } else {
            let non_empty_lines = || l.lines().filter(|x| !x.is_empty());
            others.push(form(one_line(), non_empty_lines().collect::<Vec<_>>().join(" ")));
            others.push(form(tr("Viñetas", "Bullets"), non_empty_lines().map(|x| format!("- {x}")).collect::<Vec<_>>().join("\n")));
        }
    }
    let face = if s.contains('\n') || s.len() > 140 { Face::Code(original.trim_matches(['\r', '\n']).to_owned()) } else { phrase(name.clone(), "") };
    Reading::new(Kind::Text, name, face, original, others)
}

// ---------------------------------------------------------------- cuentas

/// Si lo escrito en el buscador es una cuenta, su resultado.
pub fn calculate(s: &str) -> Option<Reading> {
    let s = s.trim();
    if !s.bytes().any(|b| b"+-*/%^".contains(&b)) {
        return None;
    }
    let mut c = Calculator { s: s.as_bytes(), i: 0, steps: 0 };
    let v = c.parse_sum(0)?;
    c.skip_spaces();
    if c.i != s.len() || c.steps == 0 || !v.is_finite() {
        return None;
    }
    let r = format_number(v);
    let mut l = Reading::new(Kind::Calculation, r.clone(), phrase(r.clone(), s), &r, vec![form(tr("Con la cuenta", "With equation"), format!("{s} = {r}"))]);
    l.forms[0].name = tr("Resultado", "Result");
    Some(l)
}

struct Calculator<'a> {
    s: &'a [u8],
    i: usize,
    steps: usize,
}

impl Calculator<'_> {
    fn skip_spaces(&mut self) {
        while self.s.get(self.i) == Some(&b' ') {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.skip_spaces();
        self.s.get(self.i).copied()
    }
    fn parse_sum(&mut self, depth: usize) -> Option<f64> {
        let mut v = self.parse_product(depth)?;
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            self.i += 1;
            self.steps += 1;
            let b = self.parse_product(depth)?;
            v = if op == b'+' { v + b } else { v - b };
        }
        Some(v)
    }
    fn parse_product(&mut self, depth: usize) -> Option<f64> {
        let mut v = self.parse_unit(depth)?;
        while let Some(op @ (b'*' | b'/' | b'%' | b'^')) = self.peek() {
            self.i += 1;
            self.steps += 1;
            let b = self.parse_unit(depth)?;
            v = match op {
                b'*' => v * b,
                b'/' => v / b,
                b'%' => v % b,
                _ => v.powf(b),
            };
        }
        Some(v)
    }
    fn parse_unit(&mut self, depth: usize) -> Option<f64> {
        if depth > 64 {
            return None;
        }
        let v = match self.peek()? {
            b'-' => {
                self.i += 1;
                -self.parse_unit(depth + 1)?
            }
            b'(' => {
                self.i += 1;
                let v = self.parse_sum(depth + 1)?;
                (self.peek()? == b')').then(|| self.i += 1)?;
                v
            }
            _ => {
                let start = self.i;
                while self.s.get(self.i).is_some_and(|b| b.is_ascii_digit() || matches!(b, b'.' | b',')) {
                    self.i += 1;
                }
                std::str::from_utf8(&self.s[start..self.i]).ok()?.replace(',', ".").parse().ok()?
            }
        };
        // «15%» como porcentaje, salvo que después venga otro número (resto de la división).
        if self.peek() == Some(b'%') {
            let rest = self.s[self.i + 1..].iter().find(|b| **b != b' ');
            if !rest.is_some_and(|b| b.is_ascii_digit() || *b == b'(') {
                self.i += 1;
                self.steps += 1;
                return Some(v / 100.0);
            }
        }
        Some(v)
    }
}

/// Claves de API, tokens y llaves privadas: lo que no conviene que se quede en el historial.
pub fn looks_secret(text: &str) -> bool {
    let t = text.trim();
    if t.contains("-----BEGIN") && t.contains("PRIVATE KEY") {
        return true;
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.len() > 1 {
        // «Bearer …» o «Authorization: Bearer …».
        return words.len() <= 3 && t.to_lowercase().contains("bearer") && words.last().is_some_and(|w| token_like(w));
    }
    const PREFIXES: [&str; 20] = [
        "sk-", "sk_live_", "sk_test_", "rk_live_", "ghp_", "gho_", "ghu_", "ghs_", "github_pat_", "glpat-", "xoxb-",
        "xoxp-", "AKIA", "ASIA", "AIza", "ya29.", "npm_", "pypi-", "hf_", "eyJ",
    ];
    (t.len() >= 20 && PREFIXES.iter().any(|p| t.starts_with(p))) || token_like(t)
}

/// Una sola palabra larga que mezcla mayúsculas, minúsculas y dígitos, como un token. Los
/// hashes y los UUID, en hexadecimal sin mayúsculas, no cuentan.
fn token_like(w: &str) -> bool {
    (32..=512).contains(&w.len())
        && !w.contains("://")
        && w.chars().all(|c| c.is_ascii_alphanumeric() || "-_=+/.".contains(c))
        && w.chars().any(|c| c.is_ascii_uppercase())
        && w.chars().any(|c| c.is_ascii_lowercase())
        && w.chars().any(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    #[test]
    fn secrets_are_recognized_and_ordinary_text_is_not() {
        for t in [
            "sk-proj-4fJ8kLmN2pQrS7tUvWxYz0aBcDeFgHiJ",
            "ghp_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8",
            "Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiI0MiJ9.x9Kq2LmZpQ7rTt",
            "AKIAIOSFODNN7EXAMPLE",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\n-----END OPENSSH PRIVATE KEY-----",
            "q8ZrT2vLm9XwP4kNa7Bc3Df6Gh1Jk5Lm0Np",
        ] {
            assert!(looks_secret(t), "{t}");
        }
        for t in [
            "te confirmo la reunión del jueves",
            "3454d51a2d1aace81c808c8dda7691a08ec4cff2",
            "550e8400-e29b-41d4-a716-446655440000",
            "https://github.com/Fdiazg/nacar/releases/download/v0.2.0/nacar.exe",
            "C:/Users/fdiaz/AppData/Local/Programs/Nacar/nacar.exe",
            "#E4572E",
        ] {
            assert!(!looks_secret(t), "{t}");
        }
    }

    use super::*;

    fn value(text: &str, name: &str) -> String {
        let l = read(text);
        l.forms.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{text:?} no ofrece {name}: {:?}", l.forms)).value.clone()
    }

    #[test]
    fn original_form_is_never_altered() {
        for t in ["  hola  mundo \r\n", "#abc", " {\"a\":1} ", "12990\n8490\n", "curl https://a.cl", "\n"] {
            assert_eq!(read(t).forms[0].value, t);
        }
    }

    #[test]
    fn each_text_falls_into_its_kind() {
        for (t, c) in [
            ("#E4572E", Kind::Color),
            ("#hola00", Kind::Text),
            ("https://a.cl/x?y=1", Kind::Link),
            ("mira https://a.cl", Kind::Text),
            ("{\"a\":1}", Kind::Json),
            ("{no es json}", Kind::Text),
            ("curl -I https://a.cl", Kind::Curl),
            ("curly hair", Kind::Text),
            ("1766066400", Kind::Date),
            ("9999999999", Kind::Text),
            ("2026-12-18T10:30:00-03:00", Kind::Date),
            ("12.990\n8.490", Kind::Numbers),
            ("12990", Kind::Text),
        ] {
            assert_eq!(read(t).kind, c, "{t}");
        }
    }

    #[test]
    fn color_converts() {
        assert_eq!(value("#E4572E", "RGB"), "rgb(228 87 46)");
        assert_eq!(value("#E4572E", "HSL"), "hsl(14 77% 54%)");
        assert_eq!(value("#fff", "OKLCH"), "oklch(1.000 0.000 0.0)");
    }

    #[test]
    fn link_loses_only_trackers() {
        let u = "https://www.tienda.example/caf%C3%A9/huila-250g?utm_source=x&talla=250&q=a%20b&fbclid=1#fotos";
        assert_eq!(value(u, "Sin rastreo"), "https://www.tienda.example/caf%C3%A9/huila-250g?talla=250&q=a%20b#fotos");
        assert_eq!(value(u, "Solo el dominio"), "tienda.example");
        assert!(read("https://a.cl/x?y=1").forms.iter().all(|f| f.name != "Sin rastreo"));
    }

    #[test]
    fn chilean_numbers_and_decimals() {
        assert_eq!(value("12.990\n8.490", "Suma"), "21480");
        assert_eq!(value("$ 1.234,5\n0,5", "Suma"), "1235");
        assert_eq!(value("3.14\n1", "Suma"), "4.14");
        assert_eq!(value("0.125\n1", "Suma"), "1.125");
    }

    #[test]
    fn curl_becomes_code() {
        let c = "curl -X POST 'https://api.cl/v1/pedidos' \\\n  -H \"Content-Type: application/json\" \\\n  --data-raw '{\"ok\":true,\"n\":null}'";
        let f = value(c, "fetch");
        assert!(f.contains("method: \"POST\"") && f.contains("JSON.stringify({\n    \"ok\": true"), "{f}");
        let h = value(c, "httpx");
        assert!(h.contains("httpx.post(") && h.contains("\"ok\": True") && h.contains("\"n\": None"), "{h}");
        assert_eq!(parse_request("curl -d a=1 -d b=2 x.cl").unwrap().body.unwrap(), "a=1&b=2");
        assert_eq!(parse_request("curl x.cl -XDELETE").unwrap().method, "DELETE");
        assert!(value("curl -X DELETE x.cl -d a=1", "httpx").contains("httpx.request(\n    \"DELETE\","));
    }

    #[test]
    fn jwt_shows_its_contents() {
        let t = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiI0MiIsImV4cCI6MTYwMDAwMDAwMH0.firma";
        let l = read(t);
        assert_eq!(l.kind, Kind::Jwt);
        assert!(matches!(&l.face, Face::Phrase { title, .. } if title == "Venció"));
        assert!(value(t, "Contenido").contains("\"sub\": \"42\""));
    }

    #[test]
    fn dates_in_two_zones() {
        assert_eq!(value("2026-12-18T13:30:00Z", "Santiago"), "vie 18 dic 2026, 10:30");
        assert_eq!(value("2026-12-18T13:30:00Z", "Madrid"), "vie 18 dic 2026, 14:30");
        assert_eq!(value("1766066400", "ISO"), "2025-12-18T14:00:00Z");
        let t0 = Utc.timestamp_opt(1_000_000, 0).unwrap();
        assert_eq!(ago(t0, t0 + chrono::Duration::days(1)), "hace 1 día");
        assert_eq!(ago(t0 + chrono::Duration::days(70), t0), "en 2 meses");
    }

    #[test]
    fn clean_text_respects_case() {
        assert_eq!(value("  Reunión   con  ACME \n\n\n\n a las 10 ", "Limpio"), "Reunión con ACME\n\na las 10");
        assert_eq!(value("¡Ñandú & Café!", "para-url"), "nandu-cafe");
    }

    #[test]
    fn calculations() {
        let r = |s: &str| calculate(s).map(|l| l.forms[0].value.clone());
        assert_eq!(r("12990*1.19").as_deref(), Some("15458.1"));
        assert_eq!(r("2 + 3 * (4 - 1)").as_deref(), Some("11"));
        assert_eq!(r("200 * 15%").as_deref(), Some("30"));
        assert_eq!(r("10 % 3").as_deref(), Some("1"));
        assert_eq!(r("-5 + 2").as_deref(), Some("-3"));
        for bad in ["12990", "-5", "1/0", "2+", "(2+3", "a+b", "utm-x", "10-"] {
            assert_eq!(r(bad), None, "{bad}");
        }
    }

    #[test]
    fn english_forms_and_names() {
        use crate::i18n::{Lang, with_lang};
        with_lang(Lang::En, || {
            assert_eq!(value("#E4572E", "CSS variable"), "--color-accent: #E4572E;");
            assert_eq!(read("#E4572E").forms[0].name, "As is");
            let u = "https://www.shop.example/coffee/huila-250g?utm_source=x&size=250";
            assert_eq!(value(u, "No trackers"), "https://www.shop.example/coffee/huila-250g?size=250");
            assert_eq!(value(u, "Domain only"), "shop.example");
            let Face::Phrase { detail, .. } = read(u).face else { panic!() };
            assert!(detail.ends_with("Has 1 tracker"), "{detail}");
            assert_eq!(read("{}").name, "Empty JSON");
            assert_eq!(read("[1,2]").name, "List with 2 items");
            assert_eq!(value("1\n2", "Sum"), "3");
            assert_eq!(read("1\n2").name, "2 numbers");
            assert_eq!(value("a\nb", "One line"), "a b");
            assert_eq!(value("Hello World", "UPPERCASE"), "HELLO WORLD");
            assert_eq!(calculate("2*3").unwrap().forms[0].name, "Result");
            assert_eq!(Kind::Link.label(), "link");
        });
    }

    #[test]
    fn english_relative_time_and_dates() {
        use crate::i18n::{Lang, with_lang};
        with_lang(Lang::En, || {
            let t0 = Utc.timestamp_opt(1_000_000, 0).unwrap();
            let after = |s: i64| ago(t0, t0 + chrono::Duration::seconds(s));
            assert_eq!(after(10), "just now");
            assert_eq!(after(6 * 60), "6 min ago");
            assert_eq!(after(3 * 3_600), "3 h ago");
            assert_eq!(after(86_400), "1 day ago");
            assert_eq!(after(3 * 86_400), "3 days ago");
            assert_eq!(after(70 * 86_400), "2 months ago");
            assert_eq!(ago(t0 + chrono::Duration::days(70), t0), "in 2 months");
            assert_eq!(value("2026-12-18T13:30:00Z", "Santiago"), "Fri, Dec 18, 2026, 10:30");
            assert_eq!(value("2026-12-18T13:30:00Z", "Madrid"), "Fri, Dec 18, 2026, 14:30");
            let Face::Phrase { title, detail } = read("2026-12-18T13:30:00Z").face else { panic!() };
            assert_eq!(title, "10:30");
            assert!(detail.starts_with("Fri, Dec 18, 2026 in Santiago"), "{detail}");
        });
    }

    #[test]
    fn english_jwt() {
        use crate::i18n::{Lang, with_lang};
        let t = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiI0MiIsIm5hbWUiOiJBbmEgUm9qYXMiLCJyb2xlIjoiYWRtaW4iLCJleHAiOjE2MDAwMDAwMDB9.x";
        with_lang(Lang::En, || {
            let l = read(t);
            assert_eq!(l.name, "Ana Rojas's token");
            assert!(matches!(&l.face, Face::Phrase { title, detail } if title == "Expired" && detail.contains("Ana Rojas, role admin")));
        });
    }
}
