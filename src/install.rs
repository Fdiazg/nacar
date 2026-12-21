//! Instalación sin instalador: al abrir el ejecutable desde cualquier carpeta, Nácar se copia a
//! `%LOCALAPPDATA%\Programs\Nacar`, se anota en Inicio y en Aplicaciones de Windows, y sigue desde
//! ahí. Así la carpeta de compilación se puede borrar. Todo es por usuario: no pide permisos de
//! administrador. Las versiones de desarrollo no se instalan.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegDeleteTreeW, RegSetKeyValueW};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_SETFOREGROUND, MB_YESNO, MessageBoxW,
};

use crate::i18n::tr;
use crate::{platform, store};

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Nacar";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

/// Carpeta donde vive la copia instalada.
pub fn dir() -> Option<PathBuf> {
    Some(local_app_data()?.join("Programs").join("Nacar"))
}

fn installed_exe() -> Option<PathBuf> {
    Some(dir()?.join("nacar.exe"))
}

fn shortcut() -> Option<PathBuf> {
    let start = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Start Menu\Programs");
    Some(start.join("Nácar.lnk"))
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
}

/// Atiende `--uninstall` y la primera apertura fuera de la carpeta instalada. Devuelve `true`
/// cuando este proceso ya terminó su trabajo y debe salir sin abrir la app.
pub fn handle_startup() -> bool {
    if std::env::args().any(|a| a == "--uninstall") {
        uninstall();
        return true;
    }
    if cfg!(debug_assertions) {
        return false;
    }
    let (Ok(me), Some(target)) = (std::env::current_exe(), installed_exe()) else { return false };
    if same_path(&me, &target) {
        // Ya instalada: se refresca su ficha en Aplicaciones (versión, tamaño).
        register(&target);
        return false;
    }
    match install(&me, &target) {
        Ok(()) => {
            let _ = Command::new(&target).spawn();
            true
        }
        Err(e) => {
            let msg = format!("{}\n\n{e}", tr("No se pudo instalar Nácar. Se abrirá desde esta carpeta.", "Nácar could not be installed. It will run from this folder."));
            message(&msg, MB_OK | MB_ICONERROR);
            false
        }
    }
}

fn install(me: &Path, target: &Path) -> std::io::Result<()> {
    // Una versión anterior abierta tiene el ejecutable tomado.
    stop_others(target);
    std::fs::create_dir_all(target.parent().unwrap_or(Path::new(".")))?;
    let mut tries = 0;
    loop {
        match std::fs::copy(me, target) {
            Ok(_) => break,
            Err(_) if tries < 10 => {
                tries += 1;
                thread::sleep(Duration::from_millis(200));
            }
            Err(e) => return Err(e),
        }
    }
    register(target);
    make_shortcut(target);
    Ok(())
}

/// La ficha en Configuración > Aplicaciones, desde donde también se desinstala.
fn register(exe: &Path) {
    let key = wide(UNINSTALL_KEY);
    let quoted = format!("\"{}\"", exe.display());
    let size_kb = std::fs::metadata(exe).map_or(0, |m| (m.len() / 1024) as u32);
    let strings = [
        ("DisplayName", "Nácar".to_owned()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").to_owned()),
        ("Publisher", "Fdiazg".to_owned()),
        ("DisplayIcon", quoted.clone()),
        ("InstallLocation", exe.parent().map(|p| p.display().to_string()).unwrap_or_default()),
        ("UninstallString", format!("{quoted} --uninstall")),
    ];
    let numbers = [("NoModify", 1u32), ("NoRepair", 1), ("EstimatedSize", size_kb)];
    // SAFETY: cadenas propias terminadas en cero; los largos van en bytes, con el cero incluido.
    unsafe {
        for (name, value) in strings {
            let v = wide(&value);
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), wide(name).as_ptr(), REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32);
        }
        for (name, value) in numbers {
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), wide(name).as_ptr(), REG_DWORD, (&value as *const u32).cast(), 4);
        }
    }
}

/// Acceso en el menú Inicio. Windows solo crea accesos con su objeto COM, que se usa desde
/// PowerShell para no cargar una librería COM entera por esto.
fn make_shortcut(exe: &Path) {
    let Some(link) = shortcut() else { return };
    let quote = |p: &Path| p.display().to_string().replace('\'', "''");
    let script = format!(
        "$s = (New-Object -ComObject WScript.Shell).CreateShortcut('{}'); $s.TargetPath = '{}'; $s.WorkingDirectory = '{}'; $s.Save()",
        quote(&link),
        quote(exe),
        quote(exe.parent().unwrap_or(Path::new("."))),
    );
    let encoded: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    use base64::Engine;
    let arg = base64::engine::general_purpose::STANDARD.encode(encoded);
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-EncodedCommand", &arg])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

/// Pregunta y desinstala: quita el inicio con Windows, la ficha, el acceso, los ajustes y las
/// copias fijas, y borra la carpeta instalada cuando este proceso ya cerró. Devuelve si se hizo.
pub fn uninstall() -> bool {
    let ask = tr(
        "¿Desinstalar Nácar?\n\nTambién se borran las copias fijas y los ajustes.",
        "Uninstall Nácar?\n\nPinned items and settings are deleted too.",
    );
    if message(ask, MB_YESNO | MB_ICONQUESTION) != IDYES {
        return false;
    }
    if let Some(exe) = installed_exe() {
        stop_others(&exe);
    }
    platform::set_start_with_windows(false);
    store::forget();
    // SAFETY: cadena propia terminada en cero.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(UNINSTALL_KEY).as_ptr()) };
    if let Some(link) = shortcut() {
        let _ = std::fs::remove_file(link);
    }
    if let Some(data) = local_app_data().map(|d| d.join("Nacar")) {
        let _ = std::fs::remove_dir_all(data);
    }
    // Un ejecutable abierto no se puede borrar: lo borra una consola oculta un par de segundos
    // después de que este proceso salga.
    if let Some(d) = dir() {
        let command = format!("ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"", d.display());
        let _ = Command::new("cmd.exe").raw_arg("/c").raw_arg(command).creation_flags(CREATE_NO_WINDOW).spawn();
    }
    true
}

fn message(text: &str, flags: u32) -> i32 {
    // SAFETY: cadenas propias terminadas en cero; sin ventana dueña.
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide("Nácar").as_ptr(), flags | MB_SETFOREGROUND) }
}

/// Cierra las otras Nácar que corren desde `exe` (no esta).
fn stop_others(exe: &Path) {
    let me = std::process::id();
    // SAFETY: la instantánea y cada proceso abierto se cierran; los búferes van con su largo.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap as isize == -1 {
            return;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut entry) != 0;
        while more {
            let name = String::from_utf16_lossy(&entry.szExeFile[..entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0)]);
            if entry.th32ProcessID != me && name.eq_ignore_ascii_case("nacar.exe") {
                let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, 0, entry.th32ProcessID);
                if !p.is_null() {
                    let mut buf = [0u16; 1024];
                    let mut n = buf.len() as u32;
                    if QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut n) != 0
                        && same_path(Path::new(&String::from_utf16_lossy(&buf[..n as usize])), exe)
                    {
                        TerminateProcess(p, 0);
                        WaitForSingleObject(p, 3000);
                    }
                    CloseHandle(p);
                }
            }
            more = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_compare_without_case() {
        assert!(same_path(Path::new(r"C:\Users\A\AppData\Local\Programs\Nacar\nacar.exe"), Path::new(r"c:\users\a\appdata\local\programs\nacar\NACAR.EXE")));
        assert!(!same_path(Path::new(r"C:\a\nacar.exe"), Path::new(r"C:\b\nacar.exe")));
    }
}
