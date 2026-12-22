//! Lo que sobrevive al cierre se guarda cifrado con la cuenta de Windows (DPAPI), así que solo
//! este usuario, en este equipo, puede leerlo. Las copias fijas van siempre; el resto del
//! historial, solo si se pidió en la configuración.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

/// Lo que hace falta para rehacer una copia fija.
#[derive(Clone, Debug, PartialEq)]
pub enum Saved {
    Text { text: String, html: Option<String> },
    Image { png: Vec<u8> },
    Files(Vec<PathBuf>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub content: Saved,
    pub source: String,
    /// Segundos Unix.
    pub date: i64,
}

const VERSION: u64 = 1;

/// Cada grupo de copias va en su propio archivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    Pinned,
    History,
}

impl Shelf {
    fn index(self) -> usize {
        self as usize
    }
}

fn file(shelf: Shelf) -> Option<PathBuf> {
    let name = match shelf {
        Shelf::Pinned => "pinned.bin",
        Shelf::History => "history.bin",
    };
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Nacar").join(name))
}

/// Las copias guardadas, o ninguna si no hay archivo o no se puede leer.
pub fn load(shelf: Shelf) -> Vec<Record> {
    file(shelf)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| unprotect(&b))
        .and_then(|b| from_bytes(&b))
        .unwrap_or_default()
}

/// Guarda en segundo plano. Si llegan varias seguidas, gana la última.
pub fn save(shelf: Shelf, records: Vec<Record>) {
    static TURNS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
    static WRITING: Mutex<()> = Mutex::new(());
    let turns = &TURNS[shelf.index()];
    let turn = turns.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = thread::Builder::new().name("store".into()).spawn(move || {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        if turns.load(Ordering::SeqCst) != turn {
            return;
        }
        let Some(path) = file(shelf) else { return };
        if records.is_empty() {
            let _ = std::fs::remove_file(&path);
            return;
        }
        let Some(data) = protect(&to_bytes(&records)) else { return };
        let _ = path.parent().map(std::fs::create_dir_all);
        // Se escribe aparte y se reemplaza de una vez: un corte a mitad no deja el archivo roto.
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, data).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    });
}

/// Borra todo lo guardado en disco.
pub fn forget() {
    for shelf in [Shelf::Pinned, Shelf::History] {
        if let Some(p) = file(shelf) {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn to_bytes(records: &[Record]) -> Vec<u8> {
    let items: Vec<Value> = records
        .iter()
        .map(|r| {
            let content = match &r.content {
                Saved::Text { text, html } => json!({ "text": text, "html": html }),
                Saved::Image { png } => json!({ "png": STANDARD.encode(png) }),
                Saved::Files(f) => json!({ "files": f.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>() }),
            };
            json!({ "content": content, "source": r.source, "date": r.date })
        })
        .collect();
    json!({ "version": VERSION, "items": items }).to_string().into_bytes()
}

fn from_bytes(bytes: &[u8]) -> Option<Vec<Record>> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    if v["version"].as_u64()? != VERSION {
        return None;
    }
    let records = v["items"]
        .as_array()?
        .iter()
        .filter_map(|i| {
            let c = &i["content"];
            let content = if let Some(text) = c["text"].as_str() {
                Saved::Text { text: text.to_owned(), html: c["html"].as_str().map(str::to_owned) }
            } else if let Some(png) = c["png"].as_str() {
                Saved::Image { png: STANDARD.decode(png).ok()? }
            } else {
                Saved::Files(c["files"].as_array()?.iter().filter_map(|p| p.as_str().map(PathBuf::from)).collect())
            };
            Some(Record { content, source: i["source"].as_str().unwrap_or_default().to_owned(), date: i["date"].as_i64()? })
        })
        .collect();
    Some(records)
}

fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() }
}

/// Copia el resultado de DPAPI y libera su memoria.
///
/// SAFETY: `out` debe venir de una llamada exitosa a CryptProtectData o CryptUnprotectData.
unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    unsafe {
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        v
    }
}

fn protect(data: &[u8]) -> Option<Vec<u8>> {
    let input = blob(data);
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: los blobs viven durante la llamada; la salida la reserva Windows y se libera en `take`.
    unsafe {
        let ok = CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        );
        (ok != 0).then(|| take(out))
    }
}

fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    let input = blob(data);
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: igual que en `protect`.
    unsafe {
        let ok = CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        );
        (ok != 0).then(|| take(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records() -> Vec<Record> {
        vec![
            Record { content: Saved::Text { text: "#E4572E".into(), html: None }, source: "Figma".into(), date: 1_766_066_400 },
            Record {
                content: Saved::Text { text: "hola".into(), html: Some("<b>hola</b>".into()) },
                source: String::new(),
                date: 1,
            },
            Record { content: Saved::Image { png: vec![137, 80, 78, 71, 0, 255] }, source: "Recortes".into(), date: 2 },
            Record { content: Saved::Files(vec![PathBuf::from(r"C:\x\informe.pdf")]), source: "Explorador".into(), date: 3 },
        ]
    }

    #[test]
    fn records_round_trip_through_encryption() {
        let sealed = protect(&to_bytes(&records())).expect("DPAPI cifra");
        assert!(!sealed.windows(7).any(|w| w == b"#E4572E"), "lo guardado no queda en claro");
        let back = from_bytes(&unprotect(&sealed).expect("DPAPI descifra")).expect("se lee");
        assert_eq!(back, records());
    }

    #[test]
    fn damaged_or_foreign_data_is_ignored() {
        assert_eq!(unprotect(b"no es dpapi"), None);
        assert_eq!(from_bytes(br#"{"version":99,"items":[]}"#), None);
        assert_eq!(from_bytes(b"{"), None);
    }
}
