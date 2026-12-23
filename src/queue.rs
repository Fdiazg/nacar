//! La cola de pegado: la primera copia se pega al partir y cada Ctrl + V pega la siguiente.
//!
//! El gancho de teclado existe solo mientras quedan copias por pegar y solo mira Ctrl + V. La
//! cola se acaba al vaciarse, al copiar otra cosa, al abrir Nácar o tras un rato sin usarla:
//! si no, un Ctrl + V de mucho después pegaría algo que ya nadie espera.

use std::collections::VecDeque;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT};

use crate::platform::{self, Delivery};

/// Cuánto espera la cola entre un pegado y el siguiente antes de darse por abandonada.
const IDLE: Duration = Duration::from_secs(120);
/// Respiro para que el programa lea lo pegado antes de cambiarle el portapapeles.
const SETTLE: Duration = Duration::from_millis(150);

enum Event {
    Paste,
    Forget(u64),
    Stop,
}

/// Una copia en espera, con el número que tiene en el historial.
pub type Queued = (u64, Delivery);

static EVENTS: Mutex<Option<Sender<Event>>> = Mutex::new(None);
/// La V que se tomó sigue apretada: ni sus repeticiones ni su subida llegan al programa.
static V_TAKEN: AtomicBool = AtomicBool::new(false);

fn events() -> MutexGuard<'static, Option<Sender<Event>>> {
    EVENTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Pega la primera en la ventana recordada y deja las demás esperando cada Ctrl + V.
pub fn start(items: Vec<Queued>) {
    stop();
    if platform::is_isolated() {
        return;
    }
    let (tx, rx) = channel();
    *events() = Some(tx);
    let _ = thread::Builder::new().name("queue".into()).spawn(move || {
        let mut waiting = VecDeque::from(items);
        let Some(first) = waiting.pop_front() else { return };
        // El gancho va antes del primer pegado, por si el siguiente Ctrl + V llega muy rápido.
        let hook = (!waiting.is_empty()).then(|| platform::hook_keyboard("queue-keys", on_key)).flatten();
        if !platform::paste_in_target(&first.1) {
            // Quedó en el portapapeles sin pegarse: que el primer Ctrl + V sea para ella.
            waiting.push_front(first);
        }
        if hook.is_some() {
            thread::sleep(SETTLE);
            run(&mut waiting, &rx, IDLE, SETTLE, platform::paste_in_front);
        }
        platform::unhook_keyboard(hook);
        V_TAKEN.store(false, Ordering::SeqCst);
    });
}

/// Olvida lo que falte por pegar.
pub fn stop() {
    if let Some(tx) = events().take() {
        let _ = tx.send(Event::Stop);
    }
}

/// Esa copia ya no está en el historial: tampoco se pega.
pub fn forget(id: u64) {
    if let Some(tx) = events().as_ref() {
        let _ = tx.send(Event::Forget(id));
    }
}

/// Atiende la cola hasta que se vacía, la detienen o pasa `idle` sin que nadie pegue. `paste`
/// responde si alcanzó a pegar; si no, esa copia sigue siendo la próxima.
fn run(
    waiting: &mut VecDeque<Queued>,
    rx: &Receiver<Event>,
    idle: Duration,
    settle: Duration,
    mut paste: impl FnMut(&Delivery) -> bool,
) {
    while let Some(next) = waiting.front() {
        match rx.recv_timeout(idle) {
            Ok(Event::Paste) => {
                if paste(&next.1) {
                    waiting.pop_front();
                }
                if !waiting.is_empty() {
                    thread::sleep(settle);
                }
            }
            Ok(Event::Forget(id)) => waiting.retain(|q| q.0 != id),
            Ok(Event::Stop) | Err(_) => return,
        }
    }
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: con HC_ACTION, `l` apunta a un KBDLLHOOKSTRUCT válido durante la llamada.
    unsafe {
        if code == HC_ACTION as i32 {
            let key = &*(l as *const KBDLLHOOKSTRUCT);
            if key.vkCode as u16 == u16::from(b'V') && !platform::is_own_key(key) {
                if platform::is_release(w) {
                    if V_TAKEN.swap(false, Ordering::SeqCst) {
                        return 1;
                    }
                } else if V_TAKEN.load(Ordering::SeqCst) {
                    return 1;
                } else if platform::only_ctrl_held()
                    && !platform::own_window_in_front()
                    && events().as_ref().is_some_and(|tx| tx.send(Event::Paste).is_ok())
                {
                    V_TAKEN.store(true, Ordering::SeqCst);
                    return 1;
                }
            }
        }
        CallNextHookEx(null_mut(), code, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(texts: &[&str]) -> VecDeque<Queued> {
        texts.iter().zip(1..).map(|(t, id)| (id, Delivery::Text { text: (*t).into(), html: None })).collect()
    }

    /// Corre la cola con esos eventos y devuelve lo que se intentó pegar.
    fn pasted(waiting: &mut VecDeque<Queued>, events: Vec<Event>, mut works: impl FnMut(usize) -> bool) -> Vec<String> {
        let (tx, rx) = channel();
        events.into_iter().for_each(|e| tx.send(e).unwrap());
        let mut out = Vec::new();
        run(waiting, &rx, Duration::from_millis(5), Duration::ZERO, |d| {
            let Delivery::Text { text, .. } = d else { unreachable!() };
            out.push(text.clone());
            works(out.len())
        });
        out
    }

    #[test]
    fn each_press_pastes_the_next_copy_and_extra_presses_paste_nothing() {
        let mut q = queue(&["correo", "clave"]);
        assert_eq!(pasted(&mut q, vec![Event::Paste, Event::Paste, Event::Paste], |_| true), ["correo", "clave"]);
        assert!(q.is_empty());
    }

    #[test]
    fn a_failed_paste_is_retried_instead_of_skipped() {
        let mut q = queue(&["correo", "clave"]);
        let tries = pasted(&mut q, vec![Event::Paste, Event::Paste, Event::Paste], |n| n != 1);
        assert_eq!(tries, ["correo", "correo", "clave"]);
    }

    #[test]
    fn forgotten_copies_and_a_stopped_queue_are_never_pasted() {
        let mut q = queue(&["correo", "clave", "código"]);
        let events = vec![Event::Forget(2), Event::Paste, Event::Stop, Event::Paste];
        assert_eq!(pasted(&mut q, events, |_| true), ["correo"]);
        assert_eq!(q.len(), 1);
        // Olvidar lo último que quedaba termina la cola, y nadie apretando nada también.
        assert!(pasted(&mut queue(&["clave"]), vec![Event::Forget(1), Event::Paste], |_| true).is_empty());
        assert!(pasted(&mut queue(&["clave"]), vec![], |_| true).is_empty());
    }
}
