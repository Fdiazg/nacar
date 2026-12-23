//! Actualizaciones desde los releases de GitHub. Una vez al día se pregunta cuál es la última
//! versión publicada; si es más nueva, Nácar lo avisa y, con un botón, baja el ejecutable, lo
//! comprueba y lo abre. Esa copia nueva se instala sobre esta con el mismo camino que la primera
//! instalación (cierra la vieja, se copia, se abre) y así no hay un segundo instalador.
//!
//! La red pasa por WinHTTP, que viene con Windows y usa el proxy del sistema. No se manda nada
//! del usuario: solo se pide la ficha pública del último release.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use rune::AppHandle;
use windows_sys::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

use crate::history::State;

const LATEST: &str = "https://api.github.com/repos/Fdiazg/nacar/releases/latest";
/// Solo se baja un ejecutable publicado en los releases de este repositorio.
const DOWNLOADS: &str = "https://github.com/Fdiazg/nacar/releases/download/";
const ASSET: &str = "nacar.exe";
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// Más que esto no es un nacar.exe: se corta la descarga.
const MAX_SIZE: u64 = 200 * 1024 * 1024;

/// Se apaga desde la configuración; el hilo que revisa lo mira antes de cada consulta.
pub static ENABLED: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: Option<[u8; 32]>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Update {
    #[default]
    None,
    Available(Release),
    /// Con el avance en porcentaje.
    Downloading(Release, u8),
    Failed(Release),
}

/// La búsqueda pedida a mano desde la configuración. Si encuentra algo, sigue en `Update`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Search {
    #[default]
    Idle,
    Running,
    UpToDate,
    Failed,
}

/// La versión de este ejecutable. En desarrollo `NACAR_FAKE_VERSION` finge una más vieja, para
/// probar el aviso y la descarga contra el último release de verdad.
pub fn current() -> String {
    if cfg!(debug_assertions)
        && let Ok(v) = std::env::var("NACAR_FAKE_VERSION")
    {
        return v;
    }
    env!("CARGO_PKG_VERSION").to_owned()
}

/// `v1.2.3` o `1.2.3`; las prerreleases (`1.2.3-beta`) no cuentan como versión estable.
fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let mut parts = s.trim().trim_start_matches('v').split('.');
    let n = |p: Option<&str>| p?.parse::<u32>().ok();
    let v = (n(parts.next())?, n(parts.next())?, n(parts.next())?);
    parts.next().is_none().then_some(v)
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    matches!((parse_version(candidate), parse_version(current)), (Some(a), Some(b)) if a > b)
}

/// Lee la ficha del último release. Devuelve nada si es borrador, prerrelease, o si no trae un
/// nacar.exe publicado en este repositorio.
pub fn parse_release(json: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let tag = v["tag_name"].as_str()?;
    parse_version(tag)?;
    let asset = v["assets"].as_array()?.iter().find(|a| a["name"].as_str() == Some(ASSET))?;
    let url = asset["browser_download_url"].as_str()?;
    if !url.starts_with(DOWNLOADS) {
        return None;
    }
    let size = asset["size"].as_u64().filter(|&s| s > 0 && s <= MAX_SIZE)?;
    let sha256 = match asset["digest"].as_str() {
        Some(d) => Some(hex32(d.strip_prefix("sha256:")?)?),
        None => None,
    };
    Some(Release { version: tag.trim_start_matches('v').to_owned(), url: url.to_owned(), size, sha256 })
}

fn hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// El archivo bajado sirve si mide lo que dice GitHub, es un ejecutable de Windows y, cuando
/// GitHub da la huella, coincide con ella.
fn verify(bytes: &[u8], r: &Release) -> Result<(), &'static str> {
    if bytes.len() as u64 != r.size {
        return Err("size");
    }
    if !bytes.starts_with(b"MZ") {
        return Err("not an executable");
    }
    if let Some(expected) = r.sha256
        && sha256(bytes)? != expected
    {
        return Err("digest");
    }
    Ok(())
}

fn sha256(bytes: &[u8]) -> Result<[u8; 32], &'static str> {
    let mut out = [0u8; 32];
    // SAFETY: entrada y salida son búferes propios con su largo; el algoritmo es un seudo-handle.
    let status = unsafe {
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, bytes.as_ptr(), bytes.len() as u32, out.as_mut_ptr(), 32)
    };
    if status == 0 { Ok(out) } else { Err("hash") }
}

/// Revisa al rato de abrir y después una vez al día mientras Nácar sigue corriendo.
pub fn watch(handle: AppHandle<State>) {
    let _ = std::thread::Builder::new().name("updates".into()).spawn(move || {
        // Sin apuro: que la app termine de abrir y que la copia que instaló esta ya haya salido.
        std::thread::sleep(Duration::from_secs(30));
        clean_leftovers();
        let mut last: Option<SystemTime> = None;
        loop {
            let due = last.is_none_or(|t| t.elapsed().map_or(true, |e| e >= EVERY));
            if due
                && ENABLED.load(Ordering::Relaxed)
                && let Ok(r) = check()
            {
                last = Some(SystemTime::now());
                if is_newer(&r.version, &current()) {
                    handle.update(move |s, _| s.offer_update(r));
                }
            }
            std::thread::sleep(Duration::from_secs(60 * 60));
        }
    });
}

/// Pregunta ahora, sin esperar la revisión diaria.
pub fn check_now(handle: AppHandle<State>) {
    let _ = std::thread::Builder::new().name("update-check".into()).spawn(move || {
        let found = check();
        handle.update(move |s, _| s.search_finished(found));
    });
}

fn check() -> Result<Release, &'static str> {
    let body = get(LATEST, "application/vnd.github+json", 1024 * 1024, |_| {})?;
    std::str::from_utf8(&body).ok().and_then(parse_release).ok_or("release")
}

fn staging() -> PathBuf {
    std::env::temp_dir().join("nacar-update")
}

/// La copia bajada ya se instaló en la sesión anterior: se borra.
fn clean_leftovers() {
    let _ = std::fs::remove_dir_all(staging());
}

/// Baja el release en otro hilo, avisando el avance, y lo deja listo para abrir.
pub fn download(handle: AppHandle<State>, r: Release) {
    let _ = std::thread::Builder::new().name("update-download".into()).spawn(move || {
        let mut shown = 0u8;
        let progress = |n: u64| {
            let p = (n * 100 / r.size.max(1)).min(100) as u8;
            if p != shown {
                shown = p;
                handle.update(move |s, _| s.update_progress(p));
            }
        };
        let result = get(&r.url, "application/octet-stream", MAX_SIZE, progress)
            .and_then(|bytes| verify(&bytes, &r).map(|()| bytes))
            .and_then(|bytes| {
                let dir = staging();
                std::fs::create_dir_all(&dir).map_err(|_| "folder")?;
                let path = dir.join(ASSET);
                std::fs::write(&path, bytes).map_err(|_| "write")?;
                Ok(path)
            });
        match result {
            Ok(path) => handle.update(move |s, _| s.update_ready(path)),
            Err(_) => handle.update(|s, _| s.update_failed()),
        }
    });
}

/// Abre la copia nueva, que se instala sobre esta. En desarrollo no se abre nada: la copia ya
/// bajada y comprobada basta para probar el camino.
pub fn launch(path: &std::path::Path) -> bool {
    if cfg!(debug_assertions) {
        eprintln!("update ready at {}", path.display());
        return false;
    }
    std::process::Command::new(path).spawn().is_ok()
}

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle de WinHTTP propio, cerrado una sola vez.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// GET por HTTPS. WinHTTP sigue solo las redirecciones (los archivos de GitHub viven en otro
/// dominio). Corta si la respuesta pasa de `limit` bytes.
fn get(url: &str, accept: &str, limit: u64, mut progress: impl FnMut(u64)) -> Result<Vec<u8>, &'static str> {
    let rest = url.strip_prefix("https://").ok_or("not https")?;
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let path = if path.is_empty() { "/" } else { path };
    let headers = wide(&format!("Accept: {accept}\r\n"));
    // SAFETY: cadenas propias terminadas en cero; cada handle se cierra al salir; el búfer de
    // lectura va con su largo.
    unsafe {
        let session = Handle(WinHttpOpen(
            wide(concat!("Nacar/", env!("CARGO_PKG_VERSION"))).as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        ));
        if session.0.is_null() {
            return Err("session");
        }
        WinHttpSetTimeouts(session.0, 15_000, 15_000, 15_000, 30_000);
        let connection = Handle(WinHttpConnect(session.0, wide(host).as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0));
        if connection.0.is_null() {
            return Err("connect");
        }
        let request = Handle(WinHttpOpenRequest(
            connection.0,
            wide("GET").as_ptr(),
            wide(path).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return Err("request");
        }
        if WinHttpSendRequest(request.0, headers.as_ptr(), u32::MAX, std::ptr::null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, std::ptr::null_mut()) == 0
        {
            return Err("send");
        }
        let mut status = 0u32;
        let mut len = 4u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut status as *mut u32).cast(),
            &mut len,
            std::ptr::null_mut(),
        );
        if status != 200 {
            return Err("status");
        }
        let mut body = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read) == 0 {
                return Err("read");
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
            if body.len() as u64 > limit {
                return Err("too large");
            }
            progress(body.len() as u64);
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "tag_name": "v0.4.0", "draft": false, "prerelease": false,
        "assets": [
            {"name": "notes.txt", "size": 10, "browser_download_url": "https://github.com/Fdiazg/nacar/releases/download/v0.4.0/notes.txt"},
            {"name": "nacar.exe", "size": 30911488,
             "digest": "sha256:f755871e3051338d4aa2a544d644d592453d27f9dd272ef94eaef5ff0fdce788",
             "browser_download_url": "https://github.com/Fdiazg/nacar/releases/download/v0.4.0/nacar.exe"}
        ]
    }"#;

    /// Contra GitHub de verdad: `cargo test -- --ignored live`.
    #[test]
    #[ignore]
    fn live_latest_release_downloads_and_verifies() {
        let r = check().expect("latest release");
        assert!(r.sha256.is_some());
        let bytes = get(&r.url, "application/octet-stream", MAX_SIZE, |_| {}).expect("download");
        assert_eq!(verify(&bytes, &r), Ok(()));
    }

    #[test]
    fn versions_compare_by_number_not_by_text() {
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("0.3.2", "0.3.1"));
        assert!(!is_newer("v0.3.1", "0.3.1"));
        assert!(!is_newer("0.3.0", "0.3.1"));
        // Una prerrelease o una etiqueta rara nunca se ofrece.
        assert!(!is_newer("v1.0.0-beta", "0.3.1"));
        assert!(!is_newer("latest", "0.3.1"));
    }

    #[test]
    fn the_release_brings_the_executable_and_its_digest() {
        let r = parse_release(SAMPLE).unwrap();
        assert_eq!(r.version, "0.4.0");
        assert!(r.url.ends_with("/v0.4.0/nacar.exe"));
        assert_eq!(r.size, 30911488);
        assert_eq!(r.sha256.unwrap()[..2], [0xf7, 0x55]);
    }

    #[test]
    fn executables_from_elsewhere_or_unfinished_releases_are_refused() {
        let elsewhere = SAMPLE.replace("https://github.com/Fdiazg/nacar/releases/download/v0.4.0/nacar.exe", "https://evil.example/nacar.exe");
        assert_eq!(parse_release(&elsewhere), None);
        let draft = SAMPLE.replace(r#""draft": false"#, r#""draft": true"#);
        assert_eq!(parse_release(&draft), None);
        let bad_digest = SAMPLE.replace("sha256:f755", "md5:f755");
        assert_eq!(parse_release(&bad_digest), None);
    }

    #[test]
    fn a_download_must_match_size_header_and_digest() {
        let body = b"MZ rest of the program".to_vec();
        let mut r = Release { version: "0.4.0".into(), url: String::new(), size: body.len() as u64, sha256: Some(sha256(&body).unwrap()) };
        assert_eq!(verify(&body, &r), Ok(()));
        let mut tampered = body.clone();
        tampered[5] ^= 1;
        assert_eq!(verify(&tampered, &r), Err("digest"));
        assert_eq!(verify(b"PK zip file, not a program", &Release { size: 26, ..r.clone() }), Err("not an executable"));
        r.size += 1;
        assert_eq!(verify(&body, &r), Err("size"));
    }
}
