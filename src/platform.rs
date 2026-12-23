//! Todo lo que habla con Windows: listen el portapapeles, escribirlo, pegar en la ventana
//! anterior y, si se pide, quedarse con Win + V mientras Nácar está abierta.
//!
//! Nada de lo copiado sale de la memoria del proceso ni llega a un registro.

use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, GetClipboardData, GetClipboardOwner, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_CONTROL, VK_LCONTROL,
    VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetCursorPos, GetForegroundWindow,
    GetMessageW, GetWindowRect,
    GetWindowThreadProcessId, HC_ACTION, HWND_MESSAGE, IsWindow, IsWindowVisible, KBDLLHOOKSTRUCT, MSG, PostThreadMessageW,
    RegisterClassW, SetForegroundWindow, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_CLIPBOARDUPDATE,
    WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSW,
};

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// ---------------------------------------------------------------- copias

/// Una copia tal como llegó, ya fuera del portapapeles.
pub struct Clip {
    pub content: Content,
    pub source: String,
}

pub enum Content {
    Text { text: String, html: Option<String> },
    Image { width: u32, height: u32, rgba: Vec<u8> },
    Files(Vec<PathBuf>),
}

type ClipCallback = Box<dyn Fn(Clip) + Send + Sync>;

static CALLBACK: OnceLock<ClipCallback> = OnceLock::new();
/// Secuencia del portapapeles que dejó Nácar: no se vuelve a guardar.
static OWN_SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// Los formatos enriquecidos más pesados que esto se guardan solo como texto.
const HTML_LIMIT: usize = 2_000_000;

/// Escucha el portapapeles en su propio hilo. `callback` corre en ese hilo.
pub fn listen(callback: impl Fn(Clip) + Send + Sync + 'static) {
    if CALLBACK.set(Box::new(callback)).is_err() {
        return;
    }
    let _ = thread::Builder::new().name("clipboard".into()).spawn(|| {
        let class = to_wide("NacarClipboard");
        // SAFETY: ventana de mensajes creada y atendida en este mismo hilo; las cadenas viven
        // hasta después de cada llamada.
        unsafe {
            let module = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: module,
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
            let hwnd =
                CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), module, null());
            if hwnd.is_null() || AddClipboardFormatListener(hwnd) == 0 {
                return;
            }
            let mut m: MSG = std::mem::zeroed();
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
                DispatchMessageW(&m);
            }
        }
    });
}

unsafe extern "system" fn on_message(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        // Muchos programas escriben en varias tandas: se espera a que el número se quede quieto.
        // SAFETY: consultas sin punteros.
        unsafe {
            let mut n = GetClipboardSequenceNumber();
            for _ in 0..6 {
                thread::sleep(Duration::from_millis(25));
                let other = GetClipboardSequenceNumber();
                if other == n {
                    break;
                }
                n = other;
            }
            static LAST: AtomicU32 = AtomicU32::new(0);
            if n != OWN_SEQUENCE.load(Ordering::SeqCst) {
                // Se copió otra cosa: el próximo Ctrl + V es para ella, no para la cola.
                crate::queue::stop();
            }
            if n != OWN_SEQUENCE.load(Ordering::SeqCst) && LAST.swap(n, Ordering::SeqCst) != n && !is_private() {
                let source = owner_name();
                if let (Some(content), Some(notify)) = (read_clipboard(), CALLBACK.get()) {
                    notify(Clip { content, source });
                }
            }
        }
        return 0;
    }
    // SAFETY: mismos argumentos que entregó Windows.
    unsafe { DefWindowProcW(h, msg, w, l) }
}

/// Los gestores de contraseñas marcan lo que copian para que ningún historial lo guarde.
fn is_private() -> bool {
    // SAFETY: cada apertura del portapapeles se cierra; el bloque se lee solo mientras está fijo.
    unsafe {
        let clip_format = |n: &str| RegisterClipboardFormatW(to_wide(n).as_ptr());
        if IsClipboardFormatAvailable(clip_format("ExcludeClipboardContentFromMonitorProcessing")) != 0
            || IsClipboardFormatAvailable(clip_format("Clipboard Viewer Ignore")) != 0
        {
            return true;
        }
        let permission = clip_format("CanIncludeInClipboardHistory");
        if IsClipboardFormatAvailable(permission) == 0 {
            return false;
        }
        for _ in 0..8 {
            if OpenClipboard(null_mut()) != 0 {
                let h = GetClipboardData(permission);
                let mut vetoed = true;
                if !h.is_null() && GlobalSize(h) >= 4 {
                    let p = GlobalLock(h).cast::<u32>();
                    if !p.is_null() {
                        vetoed = p.read_unaligned() == 0;
                        GlobalUnlock(h);
                    }
                }
                CloseClipboard();
                return vetoed;
            }
            thread::sleep(Duration::from_millis(15));
        }
        // Trae la marca y no se pudo leer: ante la duda, no se guarda.
        true
    }
}

fn read_clipboard() -> Option<Content> {
    let mut p = arboard::Clipboard::new().ok()?;
    if let Ok(files) = retry(|| p.get().file_list())
        && !files.is_empty()
    {
        return Some(Content::Files(files));
    }
    if let Ok(text) = retry(|| p.get_text())
        && !text.is_empty()
    {
        let html = p.get().html().ok().filter(|h| !h.is_empty() && h.len() <= HTML_LIMIT);
        return Some(Content::Text { text, html });
    }
    let i = retry(|| p.get_image()).ok()?;
    Some(Content::Image { width: i.width as u32, height: i.height as u32, rgba: i.bytes.into_owned() })
}

/// Nombre legible del programa que copió.
fn owner_name() -> String {
    // SAFETY: el identificador del proceso se cierra; el búfer y su largo van juntos.
    unsafe {
        let mut h = GetClipboardOwner();
        if h.is_null() {
            h = GetForegroundWindow();
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return String::new();
        }
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, b.as_mut_ptr(), &mut n);
        CloseHandle(process);
        if ok == 0 {
            return String::new();
        }
        friendly_name(&String::from_utf16_lossy(&b[..n as usize]))
    }
}

fn friendly_name(path: &str) -> String {
    let exe = path.rsplit(['\\', '/']).next().unwrap_or("");
    let exe = exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe);
    match exe.to_lowercase().as_str() {
        "msedge" => "Edge".into(),
        "chrome" => "Chrome".into(),
        "code" => "VS Code".into(),
        "windowsterminal" => "Terminal".into(),
        "explorer" => crate::i18n::tr("Explorador", "File Explorer").into(),
        "ms-teams" | "teams" => "Teams".into(),
        "outlook" | "olk" => "Outlook".into(),
        "winword" => "Word".into(),
        "excel" => "Excel".into(),
        "powerpnt" => "PowerPoint".into(),
        "snippingtool" | "screenclippinghost" | "screensketch" => crate::i18n::tr("Recortes", "Snipping Tool").into(),
        "nacar" => "Nácar".into(),
        _ => {
            let mut c = exe.chars();
            c.next().map_or_else(String::new, |p| p.to_uppercase().chain(c).collect())
        }
    }
}

// ---------------------------------------------------------------- pegar

/// Lo que se va a dejar en el portapapeles.
pub enum Delivery {
    Text { text: String, html: Option<String> },
    Image(Arc<[u8]>),
    Files(Vec<PathBuf>),
}

static TARGET: AtomicIsize = AtomicIsize::new(0);

/// Recuerda la ventana en la que se estaba escribiendo, justo antes de mostrar Nácar.
pub fn remember_target() {
    // SAFETY: consulta sin punteros.
    let h = unsafe { GetForegroundWindow() };
    TARGET.store(h as isize, Ordering::SeqCst);
}

static OPEN_EPOCH: AtomicU32 = AtomicU32::new(0);

/// Al cerrar, para que `ensure_foreground` no traiga de vuelta una ventana ya oculta.
pub fn release_foreground() {
    OPEN_EPOCH.fetch_add(1, Ordering::SeqCst);
}

/// Windows a veces niega el frente a la primera apertura, mientras crea la ventana, y la deja
/// detrás. Si en 100 ms no llegó, se pide otra vez tras una tecla muda, que da el permiso.
pub fn ensure_foreground(title: &'static str) {
    let turn = OPEN_EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = thread::Builder::new().name("foreground".into()).spawn(move || {
        let title = to_wide(title);
        for _ in 0..40 {
            thread::sleep(Duration::from_millis(100));
            if OPEN_EPOCH.load(Ordering::SeqCst) != turn {
                return;
            }
            // SAFETY: cadena terminada en cero; los HWND solo se consultan o se traen al frente.
            unsafe {
                let h = FindWindowW(null(), title.as_ptr());
                let mut pid = 0;
                GetWindowThreadProcessId(h, &mut pid);
                if h.is_null() || pid != std::process::id() || IsWindowVisible(h) == 0 {
                    continue;
                }
                if GetForegroundWindow() == h {
                    return;
                }
                let silent = [key_input(0xE8, false), key_input(0xE8, true)];
                SendInput(2, silent.as_ptr(), size_of::<INPUT>() as i32);
                SetForegroundWindow(h);
            }
        }
    });
}

/// Otro programa puede tener el portapapeles abierto un momento: se insiste hasta un segundo.
fn retry<T>(mut f: impl FnMut() -> Result<T, arboard::Error>) -> Result<T, arboard::Error> {
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        match f() {
            Err(arboard::Error::ClipboardOccupied | arboard::Error::Unknown { .. }) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(15));
            }
            r => return r,
        }
    }
}

fn write_clipboard(e: &Delivery) -> Result<(), arboard::Error> {
    let mut p = arboard::Clipboard::new()?;
    match e {
        Delivery::Text { text, html: Some(h) } => p.set().html(h, Some(text))?,
        Delivery::Text { text, html: None } => p.set_text(text)?,
        Delivery::Files(a) => p.set().file_list(a)?,
        Delivery::Image(png) => {
            let i = image::load_from_memory(png).map_err(|_| arboard::Error::ConversionFailure)?.into_rgba8();
            let (width, height) = (i.width() as usize, i.height() as usize);
            p.set_image(arboard::ImageData { width, height, bytes: i.into_raw().into() })?;
        }
    }
    drop(p);
    // SAFETY: consulta sin punteros.
    OWN_SEQUENCE.store(unsafe { GetClipboardSequenceNumber() }, Ordering::SeqCst);
    Ok(())
}

/// Otros programas que vigilan el portapapeles lo abren entre 12 y 50 ms después de cada copia, y
/// si el destino intenta leerlo en ese momento no pega nada. Se espera a que pase esa ráfaga y a
/// que lleve un rato libre, con un tope.
fn wait_for_calm(written: Instant) {
    let mut free_since = Instant::now();
    while written.elapsed() < Duration::from_millis(500) {
        // SAFETY: se abre sin dueño y se cierra de inmediato.
        let free = unsafe { OpenClipboard(null_mut()) != 0 && CloseClipboard() != 0 };
        if !free {
            free_since = Instant::now();
        } else if written.elapsed() >= Duration::from_millis(60) && free_since.elapsed() >= Duration::from_millis(16) {
            return;
        }
        thread::sleep(Duration::from_millis(3));
    }
}

/// Deja `e` en el portapapeles y, si `paste`, lo pega en la ventana recordada. Si esa ventana no
/// vuelve al frente no se teclea nada: la copia queda lista para pegarla a mano.
pub fn deliver(e: Delivery, paste: bool) {
    if is_isolated() {
        return;
    }
    let _ = thread::Builder::new().name("paste".into()).spawn(move || {
        if paste {
            paste_in_target(&e);
        } else {
            let _ = retry(|| write_clipboard(&e));
        }
    });
}

/// Deja `e` en el portapapeles y la pega en la ventana recordada. Falso si no llegó a pegarse.
pub fn paste_in_target(e: &Delivery) -> bool {
    if retry(|| write_clipboard(e)).is_err() {
        return false;
    }
    let written = Instant::now();
    let target = TARGET.load(Ordering::SeqCst) as HWND;
    // SAFETY: un HWND viejo es válido como argumento; Windows responde que no existe.
    unsafe {
        if target.is_null() || IsWindow(target) == 0 {
            return false;
        }
        let deadline = Instant::now() + Duration::from_millis(400);
        SetForegroundWindow(target);
        while GetForegroundWindow() != target {
            if Instant::now() > deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(4));
            SetForegroundWindow(target);
        }
        wait_for_calm(written);
        // Esperando, el usuario pudo irse a otra ventana: ahí no se pega nada.
        GetForegroundWindow() == target && press_paste(false)
    }
}

/// Lo mismo, en la ventana que esté al frente. Es la respuesta a un Ctrl + V del usuario.
pub fn paste_in_front(e: &Delivery) -> bool {
    // SAFETY: consultas sin punteros.
    unsafe {
        let target = GetForegroundWindow();
        if target.is_null() || retry(|| write_clipboard(e)).is_err() {
            return false;
        }
        wait_for_calm(Instant::now());
        GetForegroundWindow() == target && press_paste(true)
    }
}

/// Escribe Ctrl + V. Una tecla que siga apretada lo convertiría en otro atajo, así que antes se
/// sueltan todas; con `keep_ctrl`, un Ctrl apretado se aprovecha: soltarlo haría que la V
/// siguiente de quien lo mantiene abajo se escribiera como letra.
fn press_paste(keep_ctrl: bool) -> bool {
    let v = u16::from(b'V');
    if keep_ctrl && only_ctrl_held() {
        return send_keys(&[(v, false), (v, true)]);
    }
    let mut keys: Vec<(u16, bool)> =
        [VK_LSHIFT, VK_RSHIFT, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN, VK_LCONTROL, VK_RCONTROL]
            .into_iter()
            .filter(|k| is_held(*k))
            .map(|k| (k, true))
            .collect();
    keys.extend([(VK_CONTROL, false), (v, false), (v, true), (VK_CONTROL, true)]);
    send_keys(&keys)
}

fn is_held(vk: u16) -> bool {
    // SAFETY: consulta sin punteros.
    unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
}

/// Ctrl abajo, sin Alt ni Win. Mayús se acepta: las terminales pegan con Ctrl + Mayús + V.
pub fn only_ctrl_held() -> bool {
    is_held(VK_CONTROL) && ![VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(is_held)
}

/// ¿Está al frente una ventana de Nácar?
pub fn own_window_in_front() -> bool {
    let mut pid = 0;
    // SAFETY: escribe en una variable propia.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    pid == std::process::id()
}

fn key_input(vk: u16, release: bool) -> INPUT {
    let ki = KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if release { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

// ---------------------------------------------------------------- Win + V

type OpenFn = Box<dyn Fn() + Send + Sync>;

static OPEN: OnceLock<OpenFn> = OnceLock::new();
static V_TAKEN: AtomicBool = AtomicBool::new(false);
static HOOK: Mutex<Option<u32>> = Mutex::new(None);

/// Qué hacer cuando se aprieta Win + V (solo mientras `capture_win_v(true)`).
pub fn on_win_v(f: impl Fn() + Send + Sync + 'static) {
    let _ = OPEN.set(Box::new(f));
}

/// Intercepta Win + V mientras la app vive, sin tocar el registro ni los ajustes de Windows: al
/// soltarlo o cerrar Nácar vuelve el historial de siempre. El gancho solo mira esa combinación.
pub fn capture_win_v(on: bool) {
    let mut current = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    if !on {
        return unhook_keyboard(current.take());
    }
    if current.is_some() {
        return;
    }
    *current = hook_keyboard("win-v", on_key);
}

/// Instala un gancho de teclado en su propio hilo. Devuelve ese hilo, para `unhook_keyboard`.
pub fn hook_keyboard(name: &str, f: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT) -> Option<u32> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = thread::Builder::new().name(name.into()).spawn(move || {
        // SAFETY: el gancho se instala, se atiende y se retira en este hilo.
        unsafe {
            let g = SetWindowsHookExW(WH_KEYBOARD_LL, Some(f), GetModuleHandleW(null()), 0);
            let _ = tx.send((!g.is_null()).then(|| GetCurrentThreadId()));
            if g.is_null() {
                return;
            }
            let mut m: MSG = std::mem::zeroed();
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {}
            UnhookWindowsHookEx(g);
        }
    });
    rx.recv().ok().flatten()
}

pub fn unhook_keyboard(thread_id: Option<u32>) {
    if let Some(id) = thread_id {
        // SAFETY: mensaje sin punteros a un hilo propio.
        unsafe { PostThreadMessageW(id, WM_QUIT, 0, 0) };
    }
}

/// La escribió Nácar, no el usuario.
pub fn is_own_key(key: &KBDLLHOOKSTRUCT) -> bool {
    key.dwExtraInfo == MARK
}

/// El mensaje de un gancho de teclado avisa que la tecla subió.
pub fn is_release(message: WPARAM) -> bool {
    matches!(message as u32, WM_KEYUP | WM_SYSKEYUP)
}

/// Marca las teclas que escribe Nácar, para que sus ganchos las dejen pasar.
const MARK: usize = 0x4E41_4341;

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: con HC_ACTION, `l` apunta a un KBDLLHOOKSTRUCT válido durante la llamada.
    unsafe {
        if code != HC_ACTION as i32 || (*(l as *const KBDLLHOOKSTRUCT)).dwExtraInfo == MARK {
            return CallNextHookEx(null_mut(), code, w, l);
        }
        let vk = (*(l as *const KBDLLHOOKSTRUCT)).vkCode as u16;
        let pressed = matches!(w as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let released = matches!(w as u32, WM_KEYUP | WM_SYSKEYUP);
        let held = |k: u16| GetAsyncKeyState(i32::from(k)) < 0;
        if vk == u16::from(b'V') {
            let win = held(VK_LWIN) || held(VK_RWIN);
            if pressed && win && !held(VK_CONTROL) && !held(VK_MENU) && !held(VK_SHIFT) {
                if !V_TAKEN.swap(true, Ordering::SeqCst) {
                    WIN_USED.store(true, Ordering::SeqCst);
                    // Haber escrito una tecla le da a este proceso el derecho de ponerse al frente.
                    send_keys(&[(SILENT_KEY, false), (SILENT_KEY, true)]);
                    if let Some(f) = OPEN.get() {
                        f();
                    }
                }
                return 1;
            }
            if released && V_TAKEN.swap(false, Ordering::SeqCst) {
                return 1;
            }
        } else if matches!(vk, VK_LWIN | VK_RWIN) && pressed {
            // Cuenta nueva, por si alguna subida se perdió.
            if !held(vk) {
                V_TAKEN.store(false, Ordering::SeqCst);
                WIN_USED.store(false, Ordering::SeqCst);
            }
        } else if matches!(vk, VK_LWIN | VK_RWIN)
            && released
            && WIN_USED.swap(false, Ordering::SeqCst)
            // Windows abre Inicio si Win sube sin otra tecla en medio, y la V no la vio. Se
            // reemplaza la subida por una que sí trae otra tecla, en el mismo envío.
            && send_keys(&[(VK_CONTROL, false), (VK_CONTROL, true), (vk, true)])
        {
            return 1;
        }
        CallNextHookEx(null_mut(), code, w, l)
    }
}

/// Tecla sin uso asignado.
const SILENT_KEY: u16 = 0xE8;
static WIN_USED: AtomicBool = AtomicBool::new(false);

/// Escribe (tecla, ¿se suelta?) en orden. Falso si Windows no las aceptó todas.
fn send_keys(keys: &[(u16, bool)]) -> bool {
    let mut v: Vec<INPUT> = keys.iter().map(|&(k, release)| key_input(k, release)).collect();
    for i in &mut v {
        i.Anonymous.ki.dwExtraInfo = MARK;
    }
    // SAFETY: arreglo propio con su largo y el tamaño de cada elemento.
    unsafe { SendInput(v.len() as u32, v.as_ptr(), size_of::<INPUT>() as i32) as usize == v.len() }
}

// ---------------------------------------------------------------- lugar en la pantalla

pub type Point = (i32, i32);

/// Dónde está el puntero, en píxeles del escritorio.
pub fn cursor_position() -> Option<Point> {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: escribe en un POINT propio.
    (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
}

/// Esquina superior izquierda de la ventana de este proceso con ese título.
pub fn window_corner(title: &str) -> Option<Point> {
    let title = to_wide(title);
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: cadena terminada en cero y estructuras propias.
    unsafe {
        let h = FindWindowW(null(), title.as_ptr());
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        (pid == std::process::id() && GetWindowRect(h, &mut r) != 0).then_some((r.left, r.top))
    }
}

/// Corrige `position` para que el panel, centrado en la ventana, quepa entero en la pantalla más
/// cercana. Sirve también si esa pantalla ya no está conectada. Tamaños en puntos.
pub fn fit_on_screen(position: Point, window: (f32, f32), panel: (f32, f32)) -> Point {
    // SAFETY: estructuras propias con su tamaño declarado.
    let screen = |p: Point| unsafe {
        let m = MonitorFromPoint(POINT { x: p.0, y: p.1 }, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..std::mem::zeroed() };
        let (mut dx, mut dy) = (96, 96);
        GetMonitorInfoW(m, &mut i);
        GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (i.rcWork, dx as f32 / 96.0)
    };
    let center = |scale: f32| {
        (position.0 + (window.0 * scale / 2.0) as i32, position.1 + (window.1 * scale / 2.0) as i32)
    };
    // La escala depende de la pantalla y la pantalla, del centro: con una segunda vuelta basta.
    let (_, scale) = screen(center(1.0));
    let (area, scale) = screen(center(scale));
    fit_in_area(position, window, panel, scale, [area.left, area.top, area.right, area.bottom])
}

fn fit_in_area(position: Point, window: (f32, f32), panel: (f32, f32), scale: f32, area: [i32; 4]) -> Point {
    let axis = |p: i32, v: f32, q: f32, from_edge: i32, to_edge: i32| {
        let (margin, length) = (((v - q) / 2.0 * scale).round() as i32, (q * scale).round() as i32);
        // Si no cabe, manda el borde de arriba o de la izquierda.
        (p + margin).min(to_edge - length).max(from_edge) - margin
    };
    (
        axis(position.0, window.0, panel.0, area[0], area[2]),
        axis(position.1, window.1, panel.1, area[1], area[3]),
    )
}

// ---------------------------------------------------------------- ajustes

/// Cuánto tiempo se guarda el historial después de cerrar Nácar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Off,
    Day,
    Week,
    Month,
    Always,
}

impl Keep {
    pub const ALL: [Keep; 5] = [Keep::Off, Keep::Day, Keep::Week, Keep::Month, Keep::Always];

    fn code(self) -> &'static str {
        match self {
            Keep::Off => "no",
            Keep::Day => "1d",
            Keep::Week => "7d",
            Keep::Month => "30d",
            Keep::Always => "always",
        }
    }

    fn from_code(s: &str) -> Option<Keep> {
        Keep::ALL.into_iter().find(|k| k.code() == s)
    }

    /// Edad máxima de una copia, en segundos; nada si no caduca.
    pub fn max_age(self) -> Option<i64> {
        match self {
            Keep::Day => Some(86_400),
            Keep::Week => Some(7 * 86_400),
            Keep::Month => Some(30 * 86_400),
            Keep::Off | Keep::Always => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Keep::Off => crate::i18n::tr("No", "Off"),
            Keep::Day => crate::i18n::tr("1 día", "1 day"),
            Keep::Week => crate::i18n::tr("7 días", "7 days"),
            Keep::Month => crate::i18n::tr("30 días", "30 days"),
            Keep::Always => crate::i18n::tr("Siempre", "Forever"),
        }
    }
}

/// Las esperas que se ofrecen para olvidar una clave copiada, en minutos.
pub const SECRET_MINUTES: [u32; 4] = [1, 5, 15, 60];

/// Lo único que se guarda en disco.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Win + V abre Nácar.
    pub win_v: bool,
    /// Arranca al iniciar sesión en Windows.
    pub start_with_windows: bool,
    /// Esquina de la ventana donde se la dejó; nada si sigue en su sitio de fábrica.
    pub position: Option<Point>,
    /// El historial sobrevive al cierre, y por cuánto tiempo.
    pub keep: Keep,
    /// Minutos que dura en el historial una clave o un token; nada si se queda como lo demás.
    pub forget_secrets: Option<u32>,
    /// Programas cuyas copias no se guardan, por el nombre que muestra Nácar.
    pub ignored: Vec<String>,
    /// Revisa una vez al día si hay una versión nueva en GitHub.
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            win_v: true,
            start_with_windows: true,
            position: None,
            keep: Keep::Off,
            forget_secrets: Some(15),
            ignored: Vec::new(),
            check_updates: true,
        }
    }
}

impl Settings {
    fn from_text(s: &str) -> Settings {
        let mut a = Settings::default();
        for (k, v) in s.lines().filter_map(|l| l.split_once('=')) {
            let v = v.trim();
            match k.trim() {
                "win_v" => a.win_v = v != "no",
                "startup" => a.start_with_windows = v != "no",
                "position" => {
                    a.position = v.split_once(',').and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)));
                }
                "history" => a.keep = Keep::from_code(v).unwrap_or(a.keep),
                "secrets" => a.forget_secrets = if v == "no" { None } else { v.parse().ok().or(a.forget_secrets) },
                "ignore" if !v.is_empty() => a.ignored.push(v.to_owned()),
                "updates" => a.check_updates = v != "no",
                _ => {}
            }
        }
        a
    }

    fn to_text(&self) -> String {
        let on = |b| if b { "si" } else { "no" };
        let mut s = format!(
            "win_v={}\nstartup={}\nupdates={}\n",
            on(self.win_v),
            on(self.start_with_windows),
            on(self.check_updates)
        );
        if let Some((x, y)) = self.position {
            s.push_str(&format!("position={x},{y}\n"));
        }
        s.push_str(&format!("history={}\n", self.keep.code()));
        match self.forget_secrets {
            Some(m) => s.push_str(&format!("secrets={m}\n")),
            None => s.push_str("secrets=no\n"),
        }
        for app in &self.ignored {
            s.push_str(&format!("ignore={app}\n"));
        }
        s
    }

    pub fn ignores(&self, source: &str) -> bool {
        !source.is_empty() && self.ignored.iter().any(|a| a.eq_ignore_ascii_case(source))
    }
}

/// Los tests y las corridas sin ventana (capturas, guiones) pasan por el mismo código que la app,
/// pero nunca tocan los datos del usuario, su portapapeles ni su teclado.
static NO_DATA: AtomicBool = AtomicBool::new(cfg!(test));

pub fn without_user_data() {
    NO_DATA.store(true, Ordering::Relaxed);
}

pub fn is_isolated() -> bool {
    NO_DATA.load(Ordering::Relaxed)
}

/// Carpeta de los ajustes y las copias guardadas; nada si esta corrida no debe tocarla.
pub fn data_dir() -> Option<PathBuf> {
    if is_isolated() {
        return None;
    }
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Nacar"))
}

fn settings_file() -> Option<PathBuf> {
    Some(data_dir()?.join("settings.txt"))
}

pub fn load_settings() -> Settings {
    settings_file().and_then(|p| std::fs::read_to_string(p).ok()).map_or_else(Settings::default, |s| Settings::from_text(&s))
}

pub fn update_settings(change: impl FnOnce(&mut Settings)) {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut a = load_settings();
    change(&mut a);
    if let Some(p) = settings_file() {
        let _ = p.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(p, a.to_text());
    }
}

/// Pone o quita Nácar de los programas de inicio de este usuario. Si se la desactivó desde el
/// Administrador de tareas, esa decisión se guarda en otro lado y Windows la sigue respetando.
pub fn set_start_with_windows(on: bool) {
    // La versión de desarrollo no se instala sola en el inicio.
    if cfg!(debug_assertions) {
        return;
    }
    let (key, name) = (to_wide(r"Software\Microsoft\Windows\CurrentVersion\Run"), to_wide("Nacar"));
    let Ok(exe) = std::env::current_exe() else { return };
    let command = to_wide(&format!("\"{}\"", exe.display()));
    // SAFETY: cadenas propias terminadas en cero; el largo va en bytes e incluye el cero.
    unsafe {
        if on {
            let length = size_of_val(command.as_slice()) as u32;
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, command.as_ptr().cast(), length);
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_names() {
        assert_eq!(friendly_name(r"C:\Program Files\Google\Chrome\Application\chrome.exe"), "Chrome");
        assert_eq!(friendly_name(r"C:\x\figma.exe"), "Figma");
        assert_eq!(friendly_name(""), "");
    }

    #[test]
    fn settings_round_trip() {
        let custom = Settings {
            win_v: false,
            start_with_windows: false,
            position: Some((-1200, 40)),
            keep: Keep::Week,
            forget_secrets: None,
            ignored: vec!["1Password".into(), "Excel".into()],
            check_updates: false,
        };
        for a in [Settings::default(), custom] {
            assert_eq!(Settings::from_text(&a.to_text()), a);
        }
        // El archivo de la versión anterior, o uno dañado.
        assert_eq!(Settings::from_text("win_v=no\n"), Settings { win_v: false, ..Settings::default() });
        assert_eq!(Settings::from_text("position=x,3\nbasura\nhistory=mucho\nsecrets=pronto"), Settings::default());
    }

    #[test]
    fn panel_always_fits_on_screen() {
        let (v, compact, expanded) = ((1000.0, 660.0), (640.0, 372.0), (900.0, 560.0));
        let area = [0, 0, 1920, 1040];
        // En medio no se toca.
        assert_eq!(fit_in_area((300, 100), v, compact, 1.0, area), (300, 100));
        // Pegado a una esquina: el panel toca el borde y la ventana transparente se sale.
        assert_eq!(fit_in_area((-900, -900), v, compact, 1.0, area), (-180, -144));
        assert_eq!(fit_in_area((5000, 5000), v, compact, 1.0, area), (1920 - 820, 1040 - 516));
        // Al ampliarse junto al borde se corre hacia adentro.
        assert_eq!(fit_in_area((-180, -144), v, expanded, 1.0, area), (-50, -50));
        // Pantalla a la izquierda y al 150 %.
        assert_eq!(fit_in_area((-4000, 0), v, compact, 1.5, [-2560, 0, 0, 1400]).0, -2560 - 270);
    }
}
