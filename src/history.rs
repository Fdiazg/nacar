//! Lo copiado, qué está elegido y la configuración. Al salir se olvida todo menos las copias
//! fijas y, si se pidió, el historial.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use rune::{AppHandle, DisplayTarget, Drag, OverlayPlacement, Phase, Pixels, ScreenEdge, TextEdit};

use crate::forms::{self, Face, Form, Kind, Reading, as_is};
use crate::i18n::{Lang, lang, tr};
use crate::platform::{self, Clip, Content, Delivery, Keep, Point, Settings};
use crate::ocr;
use crate::queue;
use crate::store::{self, Record, Saved, Shelf};
use crate::update::{self, Release, Search, Update};
use crate::view;

/// Copias que se recuerdan, sin contar las fijas.
const LIMIT: usize = 200;
/// Bytes de imágenes que se recuerdan, sin contar las fijas.
const IMAGE_BYTES_LIMIT: usize = 120 * 1024 * 1024;
/// Lado mayor de la vista previa de una imagen.
const PREVIEW_SIDE: u32 = 1200;

pub struct Image {
    png: Arc<[u8]>,
    pub preview: Pixels,
    size: usize,
    /// Lo que dice la imagen; nada mientras no se lee o si no trae texto.
    text: Option<String>,
}

pub struct Item {
    pub id: u64,
    pub reading: Reading,
    pub source: String,
    pub image: Option<Image>,
    pub pinned: bool,
    /// Parece una clave o un token: se olvida sola y no se guarda en disco.
    pub secret: bool,
    html: Option<String>,
    files: Vec<PathBuf>,
    date: DateTime<Utc>,
}

impl Item {
    pub fn when(&self) -> String {
        forms::ago(self.date, Utc::now())
    }

    fn age(&self) -> i64 {
        (Utc::now() - self.date).num_seconds()
    }

    /// Lee la copia y prepara su vista previa. Puede tardar con imágenes: se llama fuera del
    /// hilo de la ventana.
    pub fn from_clip(clip: Clip) -> Option<Item> {
        let mut item = Item {
            id: 0,
            reading: forms::read(""),
            source: clip.source,
            image: None,
            pinned: false,
            secret: false,
            html: None,
            files: Vec::new(),
            date: Utc::now(),
        };
        match clip.content {
            Content::Text { text, html } => {
                item.secret = forms::looks_secret(&text);
                item.reading = forms::read(&text);
                item.html = html;
            }
            Content::Image { width, height, rgba } => {
                let original = image::RgbaImage::from_raw(width, height, rgba)?;
                let mut png = Vec::new();
                original.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
                let preview = Pixels::new();
                if width.max(height) > PREVIEW_SIDE {
                    let small = image::DynamicImage::ImageRgba8(original).thumbnail(PREVIEW_SIDE, PREVIEW_SIDE).into_rgba8();
                    preview.set(small.width(), small.height(), small.into_raw());
                } else {
                    preview.set(width, height, original.into_raw());
                }
                let size = png.len() + preview.with_rgba(|w, h, _| (w * h * 4) as usize).unwrap_or(0);
                item.reading = Reading {
                    kind: Kind::Image,
                    name: match lang() {
                        Lang::Es => format!("Imagen de {width} × {height}"),
                        Lang::En => format!("{width} × {height} image"),
                    },
                    face: Face::Swatch,
                    forms: vec![
                        Form { name: as_is(), value: String::new() },
                        Form { name: "Data URI", value: data_uri(&png) },
                    ],
                    color: None,
                };
                item.image = Some(Image { png: png.into(), preview, size, text: None });
            }
            Content::Files(f) => {
                let name = |p: &PathBuf| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned();
                let join = |g: &dyn Fn(&PathBuf) -> String| f.iter().map(g).collect::<Vec<_>>().join("\n");
                let title = if f.len() == 1 { name(&f[0]) } else { format!("{} {}", f.len(), tr("archivos", "files")) };
                let detail = if f.len() == 1 {
                    f[0].parent().map(|p| p.display().to_string()).unwrap_or_default()
                } else {
                    join(&name)
                };
                item.reading = Reading {
                    kind: Kind::Files,
                    name: title.clone(),
                    face: Face::Phrase { title, detail },
                    forms: vec![
                        Form { name: as_is(), value: join(&|p| p.display().to_string()) },
                        Form { name: tr("Ruta", "Path"), value: join(&|p| p.display().to_string()) },
                        Form { name: tr("Ruta con /", "Path with /"), value: join(&|p| p.display().to_string().replace('\\', "/")) },
                        Form { name: tr("Nombre", "Name"), value: join(&name) },
                    ],
                    color: None,
                };
                item.files = f;
            }
        }
        Some(item)
    }

    /// Suma el texto leído de la imagen como la primera forma después de «Tal cual».
    fn set_image_text(&mut self, text: String) {
        if let Some(i) = self.image.as_mut().filter(|i| i.text.is_none()) {
            self.reading.forms.insert(1, Form { name: tr("Texto", "Text"), value: text.clone() });
            i.text = Some(text);
        }
    }

    fn same_as(&self, other: &Item) -> bool {
        match (&self.image, &other.image) {
            (Some(a), Some(b)) => a.png == b.png,
            (None, None) => {
                self.files == other.files && self.reading.forms[0].value == other.reading.forms[0].value
            }
            _ => false,
        }
    }

    /// Lo que se guarda en disco de una copia.
    fn record(&self) -> Record {
        let content = if let Some(i) = &self.image {
            Saved::Image { png: i.png.to_vec() }
        } else if !self.files.is_empty() {
            Saved::Files(self.files.clone())
        } else {
            Saved::Text { text: self.reading.forms[0].value.clone(), html: self.html.clone() }
        };
        Record { content, source: self.source.clone(), date: self.date.timestamp() }
    }

    /// Rehace una copia guardada; se vuelve a leer, así que sale en el idioma de ahora.
    fn from_record(r: Record, pinned: bool) -> Option<Item> {
        let content = match r.content {
            Saved::Text { text, html } => Content::Text { text, html },
            Saved::Files(f) => Content::Files(f),
            Saved::Image { png } => {
                let i = image::load_from_memory(&png).ok()?.into_rgba8();
                Content::Image { width: i.width(), height: i.height(), rgba: i.into_raw() }
            }
        };
        let mut item = Item::from_clip(Clip { content, source: r.source })?;
        item.pinned = pinned;
        item.date = DateTime::from_timestamp(r.date, 0).unwrap_or_else(Utc::now);
        Some(item)
    }

    fn delivery(&self, form: usize) -> Delivery {
        if form == 0 {
            if let Some(i) = &self.image {
                return Delivery::Image(i.png.clone());
            }
            if !self.files.is_empty() {
                return Delivery::Files(self.files.clone());
            }
        }
        Delivery::Text {
            text: self.reading.forms[form].value.clone(),
            html: self.html.clone().filter(|_| form == 0),
        }
    }

    fn matches(&self, q: &str) -> bool {
        let has = |s: &str| s.to_lowercase().contains(q);
        has(&self.reading.name)
            || has(self.reading.kind.label())
            || has(&self.source)
            || match &self.image {
                Some(i) => i.text.as_deref().is_some_and(has),
                None => has(&self.reading.forms[0].value),
            }
    }
}

fn data_uri(png: &[u8]) -> String {
    use base64::Engine as _;
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
}

pub struct State {
    /// Las fijas primero y, dentro de cada grupo, lo más reciente arriba.
    items: Vec<Item>,
    /// Índices de `items` que pasan el filtro.
    visible: Vec<usize>,
    calculation: Option<Item>,
    pub search: TextEdit,
    pub selected: usize,
    pub form: usize,
    pub expanded: bool,
    pub is_open: bool,
    /// Ya tuvo el foco desde que se abrió.
    focused: bool,
    /// Esquina de la ventana donde la dejó el usuario; nada si sigue en su sitio de fábrica.
    pub position: Option<Point>,
    /// Mientras se arrastra: puntero y esquina al empezar, y si ya se movió.
    grab: Option<(Point, Point, bool)>,
    pub opening: u32,
    pub handle: Option<AppHandle<State>>,
    next_id: u64,
    /// Copias marcadas para pegarse una tras otra, en orden: número de copia y forma.
    pub queue: Vec<(u64, usize)>,
    /// La fila bajo el puntero, que muestra sus botones.
    pub hovered: Option<u64>,
    /// El botón de vaciar ya se apretó una vez.
    pub confirm_clear: bool,
    /// Reloj del nácar: cambia en cada cuadro de la ventana abierta, para que Rune lo dibuje.
    pub clock: f32,
    /// La configuración, tal como está en disco.
    pub prefs: Settings,
    /// A la derecha se ve la configuración en vez de la copia elegida.
    pub settings_open: bool,
    /// Desplazamiento de la configuración, su tope y el alto a la vista, para dibujar la barra.
    pub settings_scroll: [f32; 3],
    /// Lo que se sabe de una versión nueva.
    pub update: Update,
    /// En qué va la búsqueda de actualización pedida a mano.
    pub update_search: Search,
    /// Versión que el usuario dejó para después: no se vuelve a ofrecer en esta sesión.
    update_dismissed: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        let mut search = TextEdit::new("");
        search.focused = true;
        State {
            items: Vec::new(),
            visible: Vec::new(),
            calculation: None,
            search,
            selected: 0,
            form: 0,
            expanded: false,
            is_open: false,
            focused: false,
            position: None,
            grab: None,
            opening: 0,
            handle: None,
            next_id: 1,
            queue: Vec::new(),
            hovered: None,
            confirm_clear: false,
            clock: 0.0,
            prefs: Settings::default(),
            settings_open: false,
            settings_scroll: [0.0; 3],
            update: Update::None,
            update_search: Search::Idle,
            update_dismissed: None,
        }
    }
}

impl State {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn rows(&self) -> impl Iterator<Item = &Item> {
        self.calculation.iter().chain(self.visible.iter().filter_map(|&i| self.items.get(i)))
    }

    pub fn selected_item(&self) -> Option<&Item> {
        self.rows().nth(self.selected)
    }

    /// Posición en `items` de lo elegido; nada si es una cuenta.
    fn selected_index(&self) -> Option<usize> {
        let n = self.selected.checked_sub(usize::from(self.calculation.is_some()))?;
        self.visible.get(n).copied()
    }

    pub fn save(&mut self, mut new: Item) {
        if self.prefs.ignores(&new.source) {
            return;
        }
        let secret = new.secret;
        let before = self.selected_item().map(|i| i.id);
        if let Some(n) = self.items.iter().position(|i| i.same_as(&new)) {
            let old = self.items.remove(n);
            (new.id, new.pinned) = (old.id, old.pinned);
            if let Some(text) = old.image.and_then(|i| i.text) {
                new.set_image_text(text);
            }
        } else {
            new.id = self.next_id;
            self.next_id += 1;
        }
        let id = new.id;
        self.insert(new);
        self.prune();
        self.read_images(|i| i.id == id);
        let form = self.form;
        self.filter();
        // Con la ventana abierta, lo que se estaba mirando sigue elegido.
        let at = before.and_then(|id| self.rows().position(|i| i.id == id));
        if let Some(n) = at.filter(|_| self.is_open) {
            (self.selected, self.form) = (n, form);
        }
        if secret && let Some(m) = self.prefs.forget_secrets {
            self.forget_later(u64::from(m) * 60);
        }
        self.persist_history();
    }

    /// Lee en otro hilo el texto de las imágenes elegidas que aún no lo tienen, de a una.
    fn read_images(&self, chosen: impl Fn(&Item) -> bool) {
        let Some(handle) = self.handle.clone() else { return };
        let pending: Vec<(u64, Arc<[u8]>)> = self
            .items
            .iter()
            .filter(|i| chosen(i))
            .filter_map(|i| i.image.as_ref().filter(|v| v.text.is_none()).map(|v| (i.id, v.png.clone())))
            .collect();
        if pending.is_empty() {
            return;
        }
        let _ = std::thread::Builder::new().name("ocr".into()).spawn(move || {
            for (id, png) in pending {
                if let Some(text) = ocr::read(&png) {
                    handle.update(move |s, _| s.image_was_read(id, text));
                }
            }
        });
    }

    /// Llegó el texto de una imagen. Si se la está mirando, sigue elegida la misma forma.
    fn image_was_read(&mut self, id: u64, text: String) {
        let looking = self.selected_item().is_some_and(|i| i.id == id);
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else { return };
        let before = item.reading.forms.len();
        item.set_image_text(text);
        if item.reading.forms.len() > before {
            if looking && self.form >= 1 {
                self.form += 1;
            }
            self.queue.iter_mut().filter(|q| q.0 == id && q.1 >= 1).for_each(|q| q.1 += 1);
        }
    }

    /// Despierta pasados esos segundos para olvidar lo que ya caducó.
    fn forget_later(&self, seconds: u64) {
        let Some(handle) = self.handle.clone() else { return };
        let _ = std::thread::Builder::new().name("forget".into()).spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(seconds + 1));
            handle.update(|s, _| s.forget_expired());
        });
    }

    /// Quita las claves que ya cumplieron su espera y lo que pasó el tiempo que se guarda el
    /// historial. Las fijas no caducan.
    pub fn forget_expired(&mut self) {
        let secrets = self.prefs.forget_secrets.map(|m| i64::from(m) * 60);
        let oldest = self.prefs.keep.max_age();
        let before = self.items.len();
        self.items.retain(|i| {
            let stays = i.pinned
                || !((i.secret && secrets.is_some_and(|t| i.age() >= t)) || oldest.is_some_and(|t| i.age() >= t));
            if !stays {
                queue::forget(i.id);
            }
            stays
        });
        if self.items.len() != before {
            let selected = self.selected;
            self.filter();
            self.selected = selected.min(self.rows().count().saturating_sub(1));
            self.persist_history();
        }
    }

    fn insert(&mut self, item: Item) {
        let n = if item.pinned { 0 } else { self.items.iter().take_while(|i| i.pinned).count() };
        self.items.insert(n, item);
    }

    fn prune(&mut self) {
        let (mut count, mut bytes) = (0, 0);
        self.items.retain(|i| {
            if i.pinned {
                return true;
            }
            count += 1;
            bytes += i.image.as_ref().map_or(0, |v| v.size);
            // La última copia se conserva aunque sola pase el tope.
            count == 1 || (count <= LIMIT && (i.image.is_none() || bytes <= IMAGE_BYTES_LIMIT))
        });
    }

    /// Rehace la lista para lo escrito en el buscador y vuelve a la primera fila.
    pub fn filter(&mut self) {
        let q = self.search.text.trim().to_lowercase();
        self.visible = (0..self.items.len()).filter(|&i| q.is_empty() || self.items[i].matches(&q)).collect();
        self.calculation = forms::calculate(&q).map(|reading| Item {
            id: 0,
            reading,
            source: tr("Cálculo", "Calculation").into(),
            image: None,
            pinned: false,
            secret: false,
            html: None,
            files: Vec::new(),
            date: Utc::now(),
        });
        (self.selected, self.form) = (0, 0);
        // Toda copia que sale del historial pasa por aquí: también sale de la cola.
        self.queue.retain(|q| self.items.iter().any(|i| i.id == q.0));
    }

    /// Marca lo elegido, en la forma que se está viendo, para pegarlo en orden; o lo desmarca.
    pub fn toggle_queued(&mut self) {
        // Una cuenta no está en el historial: no tiene qué recordar.
        let Some(id) = self.selected_index().map(|n| self.items[n].id) else { return };
        if self.queue_place(id).is_some() {
            self.queue.retain(|q| q.0 != id);
        } else {
            self.queue.push((id, self.form));
        }
    }

    /// Lugar de esa copia en la cola, desde 1.
    pub fn queue_place(&self, id: u64) -> Option<usize> {
        self.queue.iter().position(|q| q.0 == id).map(|n| n + 1)
    }

    /// Lo que se pegará, en orden.
    fn queued(&self) -> Vec<queue::Queued> {
        self.queue
            .iter()
            .filter_map(|&(id, form)| self.items.iter().find(|i| i.id == id).map(|i| (id, i.delivery(form))))
            .collect()
    }

    pub fn move_selection(&mut self, d: isize) {
        let last = self.rows().count().saturating_sub(1);
        let n = self.selected.saturating_add_signed(d).min(last);
        if n != self.selected {
            self.select(n);
        }
    }

    pub fn select(&mut self, n: usize) {
        (self.selected, self.form) = (n, 0);
    }

    pub fn cycle_form(&mut self, d: isize) {
        let last = self.selected_item().map_or(0, |i| i.reading.forms.len() - 1);
        self.form = self.form.saturating_add_signed(d).min(last);
    }

    pub fn toggle_pin(&mut self) {
        let Some(n) = self.selected_index() else { return };
        let mut item = self.items.remove(n);
        item.pinned = !item.pinned;
        let (id, form) = (item.id, self.form);
        self.insert(item);
        self.filter();
        let selected = self.rows().position(|i| i.id == id).unwrap_or(0);
        (self.selected, self.form) = (selected, form);
        self.persist();
        self.persist_history();
    }

    pub fn delete(&mut self) {
        let Some(n) = self.selected_index() else { return };
        let selected = self.selected;
        let pinned = self.items.remove(n).pinned;
        if pinned {
            self.persist();
        }
        self.persist_history();
        self.filter();
        let last = self.rows().count().saturating_sub(1);
        self.selected = selected.min(last);
    }

    /// Vacía lo que no está fijo.
    pub fn clear(&mut self) {
        queue::stop();
        self.items.retain(|i| i.pinned);
        self.confirm_clear = false;
        self.filter();
        self.persist_history();
    }

    /// El botón de vaciar pide un segundo clic antes de borrar.
    pub fn request_clear(&mut self) {
        if self.confirm_clear {
            self.clear();
        } else {
            self.confirm_clear = true;
        }
    }

    pub fn has_unpinned(&self) -> bool {
        self.items.iter().any(|i| !i.pinned)
    }

    /// Elige la fila con esa copia, para que los botones de una fila actúen sobre ella.
    fn select_id(&mut self, id: u64) -> bool {
        let at = self.rows().position(|i| i.id == id);
        match at {
            Some(n) => {
                if n != self.selected {
                    self.select(n);
                }
                true
            }
            None => false,
        }
    }

    pub fn toggle_pin_id(&mut self, id: u64) {
        if self.select_id(id) {
            self.toggle_pin();
        }
    }

    pub fn delete_id(&mut self, id: u64) {
        if self.select_id(id) {
            self.delete();
        }
    }

    pub fn hover(&mut self, id: u64, inside: bool) {
        if inside {
            self.hovered = Some(id);
        } else if self.hovered == Some(id) {
            self.hovered = None;
        }
    }

    /// Carga las copias fijas de la sesión anterior y, si se guarda, el resto del historial.
    pub fn load_saved(&mut self) {
        let history = if self.prefs.keep == Keep::Off { Vec::new() } else { store::load(Shelf::History) };
        let records = store::load(Shelf::Pinned).into_iter().map(|r| (r, true)).chain(history.into_iter().map(|r| (r, false)));
        for (r, pinned) in records {
            if let Some(mut item) = Item::from_record(r, pinned) {
                item.id = self.next_id;
                self.next_id += 1;
                self.items.push(item);
            }
        }
        self.filter();
        self.forget_expired();
        self.read_images(|_| true);
    }

    /// Guarda las copias fijas, en su orden.
    fn persist(&self) {
        store::save(Shelf::Pinned, self.items.iter().filter(|i| i.pinned).map(Item::record).collect());
    }

    /// Guarda el resto del historial si así se pidió. Quedan fuera las claves y las imágenes,
    /// que pesan demasiado para reescribirlas en cada copia.
    fn persist_history(&self) {
        if self.prefs.keep == Keep::Off || self.handle.is_none() {
            return;
        }
        let records = self.items.iter().filter(|i| !i.pinned && !i.secret && i.image.is_none()).map(Item::record).collect();
        store::save(Shelf::History, records);
    }

    // ------------------------------------------------------------ configuración

    /// Abre la ventana, si hace falta, con la configuración a la derecha.
    pub fn open_settings(&mut self) {
        if !self.is_open {
            self.open();
        }
        self.settings_open = true;
        self.settings_scroll = [0.0; 3];
        // El resultado de una búsqueda anterior ya puede estar viejo.
        if self.update_search != Search::Running {
            self.update_search = Search::Idle;
        }
    }

    pub fn close_settings(&mut self) {
        self.settings_open = false;
    }

    /// Escribe la configuración en disco sin pisar la posición, que se guarda aparte.
    fn save_prefs(&self) {
        let prefs = self.prefs.clone();
        platform::update_settings(move |a| {
            let position = a.position;
            *a = prefs;
            a.position = position;
        });
    }

    pub fn toggle_win_v(&mut self) {
        self.prefs.win_v = !self.prefs.win_v;
        platform::capture_win_v(self.prefs.win_v);
        self.save_prefs();
    }

    pub fn toggle_startup(&mut self) {
        self.prefs.start_with_windows = !self.prefs.start_with_windows;
        platform::set_start_with_windows(self.prefs.start_with_windows);
        self.save_prefs();
    }

    pub fn set_keep(&mut self, keep: Keep) {
        self.prefs.keep = keep;
        self.save_prefs();
        if keep == Keep::Off {
            store::save(Shelf::History, Vec::new());
        } else {
            self.forget_expired();
            self.persist_history();
        }
    }

    pub fn set_forget_secrets(&mut self, minutes: Option<u32>) {
        self.prefs.forget_secrets = minutes;
        self.save_prefs();
        self.forget_expired();
        // Las claves que ya están en la lista se olvidan con la espera nueva.
        if let Some(m) = minutes
            && let Some(age) = self.items.iter().filter(|i| i.secret && !i.pinned).map(Item::age).max()
        {
            self.forget_later((i64::from(m) * 60 - age).max(0) as u64);
        }
    }

    pub fn toggle_ignored(&mut self, app: &str) {
        if let Some(n) = self.prefs.ignored.iter().position(|a| a.eq_ignore_ascii_case(app)) {
            self.prefs.ignored.remove(n);
        } else {
            self.prefs.ignored.push(app.to_owned());
        }
        self.save_prefs();
    }

    pub fn toggle_updates(&mut self) {
        self.prefs.check_updates = !self.prefs.check_updates;
        update::ENABLED.store(self.prefs.check_updates, std::sync::atomic::Ordering::Relaxed);
        self.save_prefs();
    }

    /// GitHub tiene una versión más nueva. No pisa una descarga en curso ni insiste con una
    /// versión que el usuario dejó para después.
    pub fn offer_update(&mut self, r: Release) {
        if matches!(self.update, Update::Downloading(..)) || self.update_dismissed.as_deref() == Some(r.version.as_str()) {
            return;
        }
        self.update = Update::Available(r);
    }

    /// Busca una versión nueva ahora, aunque el aviso diario esté apagado.
    pub fn search_update(&mut self) {
        if self.update_search == Search::Running {
            return;
        }
        let Some(handle) = self.handle.clone() else { return };
        self.update_search = Search::Running;
        update::check_now(handle);
    }

    pub fn search_finished(&mut self, found: Result<Release, &'static str>) {
        self.update_search = match found {
            Err(_) => Search::Failed,
            Ok(r) if update::is_newer(&r.version, &update::current()) => {
                // La pidió a mano: vale aunque antes la haya dejado para después.
                self.update_dismissed = None;
                self.offer_update(r);
                Search::Idle
            }
            Ok(_) => Search::UpToDate,
        };
    }

    pub fn start_update(&mut self) {
        let (Update::Available(r) | Update::Failed(r)) = self.update.clone() else { return };
        let Some(handle) = self.handle.clone() else { return };
        self.update = Update::Downloading(r.clone(), 0);
        update::download(handle, r);
    }

    pub fn update_progress(&mut self, percent: u8) {
        if let Update::Downloading(_, p) = &mut self.update {
            *p = percent;
        }
    }

    pub fn update_failed(&mut self) {
        if let Update::Downloading(r, _) = self.update.clone() {
            self.update = Update::Failed(r);
        }
    }

    /// La copia nueva está bajada y comprobada: se abre y esta se cierra para dejarla instalarse.
    pub fn update_ready(&mut self, path: PathBuf) {
        if update::launch(&path) {
            if let Some(h) = &self.handle {
                h.quit();
            }
        } else {
            self.update_failed();
        }
    }

    pub fn dismiss_update(&mut self) {
        if let Update::Available(r) | Update::Failed(r) = &self.update {
            self.update_dismissed = Some(r.version.clone());
            self.update = Update::None;
        }
    }

    /// Las apps que se pueden ignorar: las ya ignoradas y las que copiaron algo en esta sesión.
    pub fn known_apps(&self) -> Vec<String> {
        let mut apps: Vec<String> = self.prefs.ignored.clone();
        for i in &self.items {
            if !i.source.is_empty() && !apps.iter().any(|a| a.eq_ignore_ascii_case(&i.source)) {
                apps.push(i.source.clone());
            }
        }
        apps
    }

    pub fn open(&mut self) {
        if self.is_open {
            return self.close();
        }
        queue::stop();
        self.queue.clear();
        platform::remember_target();
        (self.is_open, self.focused) = (true, false);
        self.opening = self.opening.wrapping_add(1);
        (self.expanded, self.settings_open) = (false, false);
        self.search.clear();
        self.filter();
        if let Some(handle) = &self.handle {
            if let Some(p) = self.position {
                handle.set_position(platform::fit_on_screen(p, view::WINDOW, view::panel(false)));
            } else {
                handle.place(
                    DisplayTarget::UnderPointer,
                    OverlayPlacement::Edge { edge: ScreenEdge::Top, margin: 90.0, align: view::CENTER, inset: 0.0 },
                );
            }
            handle.open();
            platform::ensure_foreground(crate::TITLE);
        }
    }

    /// Cambia de tamaño. Si el panel grande no cabe donde está, se corre lo justo; al achicarlo
    /// vuelve a su lugar.
    pub fn toggle_expanded(&mut self) {
        self.expanded = !self.expanded;
        self.reposition();
    }

    fn reposition(&self) {
        if let (Some(handle), Some(p)) = (&self.handle, self.position) {
            handle.set_position(platform::fit_on_screen(p, view::WINDOW, view::panel(self.expanded)));
        }
    }

    pub fn drag(&mut self, d: &Drag) {
        match d.phase {
            Phase::Down => {
                // El punto del clic y no el puntero de ahora, que ya pudo haberse movido.
                self.grab = d.screen_point().zip(platform::window_corner(crate::TITLE)).map(|(p, v)| (p, v, false));
            }
            Phase::Move => {
                let (Some((p0, v0, moved)), Some(p)) = (&mut self.grab, platform::cursor_position()) else { return };
                let (dx, dy) = (p.0 - p0.0, p.1 - p0.1);
                // Un clic con algo de temblor no mueve nada.
                if *moved || dx.abs() + dy.abs() > 5 {
                    *moved = true;
                    let pos = (v0.0 + dx, v0.1 + dy);
                    self.position = Some(pos);
                    if let Some(handle) = &self.handle {
                        handle.set_position(pos);
                    }
                }
            }
            Phase::Up => {
                if self.grab.take().is_some_and(|(_, _, moved)| moved) {
                    self.position = self.position.map(|p| platform::fit_on_screen(p, view::WINDOW, view::panel(self.expanded)));
                    self.reposition();
                    let position = self.position;
                    platform::update_settings(|s| s.position = position);
                }
            }
        }
    }

    /// Olvida dónde se la dejó: vuelve a abrirse centrada en la pantalla del puntero.
    pub fn recenter(&mut self) {
        self.position = None;
        platform::update_settings(|s| s.position = None);
    }

    /// Perder el foco cierra, como un menú. Windows también avisa «sin foco» mientras crea la
    /// ventana: ese aviso llega antes de haberlo tenido y no cuenta.
    pub fn focus_changed(&mut self, has_focus: bool) {
        if has_focus {
            self.focused = true;
        } else if self.focused {
            self.close();
        }
    }

    pub fn close(&mut self) {
        if self.is_open {
            self.is_open = false;
            (self.hovered, self.confirm_clear) = (None, false);
            platform::release_foreground();
            if let Some(handle) = &self.handle {
                handle.hide();
            }
        }
    }

    fn deliver(&mut self, paste: bool) {
        let Some(delivery) = self.selected_item().map(|i| i.delivery(self.form)) else { return };
        // Lo usado sube, como en el historial de Windows.
        if let Some(n) = self.selected_index() {
            let item = self.items.remove(n);
            let pinned = item.pinned;
            self.insert(item);
            if pinned {
                self.persist();
            }
            self.persist_history();
        }
        self.close();
        platform::deliver(delivery, paste);
    }

    /// Pega lo elegido o, si hay cola, parte con ella. La cola no reordena el historial: así el
    /// correo y la clave siguen en su lugar para la próxima vez.
    pub fn paste(&mut self) {
        let queued = self.queued();
        if queued.is_empty() {
            return self.deliver(true);
        }
        self.close();
        queue::start(queued);
    }

    /// Ctrl + 1…9: pega esa fila de la lista sin tener que elegirla antes.
    pub fn paste_nth(&mut self, n: usize) {
        if n < self.rows().count() {
            self.select(n);
            self.deliver(true);
        }
    }

    pub fn copy(&mut self) {
        self.deliver(false);
    }

    /// Historial de muestra para las capturas sin ventana.
    pub fn sample(&mut self) {
        let clips: [(&str, &str); 8] = match lang() {
            Lang::Es => [
                ("1766066400", "Logs de GCP"),
                ("12990\n8490\n4500\n21990", "Excel"),
                (
                    "curl -X POST 'https://api.tienda.example/v1/pedidos' -H 'Content-Type: application/json' -d '{\"cliente\":42,\"items\":[{\"sku\":\"CAF-250\",\"cantidad\":2}]}'",
                    "Teams",
                ),
                ("  te confirmo   la reunión del JUEVES a las 10:30,   saludos ", "Outlook"),
                (
                    "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiI0MiIsIm5vbWJyZSI6IkFuYSBSb2phcyIsInJvbCI6ImFkbWluIiwiZXhwIjoxNjAwMDAwMDAwfQ.x",
                    "Postman",
                ),
                ("https://www.tienda.example/cafe/huila-250g?utm_source=newsletter&utm_campaign=dic&fbclid=x91&talla=250", "Chrome"),
                (
                    "{\"pedido\":\"A-1042\",\"cliente\":{\"nombre\":\"Librería Austral\",\"rut\":null},\"items\":[{\"sku\":\"CAF-250\",\"precio\":12990},{\"sku\":\"TAZ-01\",\"precio\":8490.5,\"regalo\":true}],\"pagado\":true}",
                    "Postman",
                ),
                ("#E4572E", "Figma"),
            ],
            Lang::En => [
                ("1766066400", "GCP Logs"),
                ("12990\n8490\n4500\n21990", "Excel"),
                (
                    "curl -X POST 'https://api.shop.example/v1/orders' -H 'Content-Type: application/json' -d '{\"customer\":42,\"items\":[{\"sku\":\"COF-250\",\"quantity\":2}]}'",
                    "Teams",
                ),
                ("  confirming   the meeting for THURSDAY at 10:30,   thanks ", "Outlook"),
                (
                    "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiI0MiIsIm5hbWUiOiJBbmEgUm9qYXMiLCJyb2xlIjoiYWRtaW4iLCJleHAiOjE2MDAwMDAwMDB9.x",
                    "Postman",
                ),
                ("https://www.shop.example/coffee/huila-250g?utm_source=newsletter&utm_campaign=dec&fbclid=x91&size=250", "Chrome"),
                (
                    "{\"order\":\"A-1042\",\"customer\":{\"name\":\"Austral Books\",\"taxId\":null},\"items\":[{\"sku\":\"COF-250\",\"price\":12990},{\"sku\":\"MUG-01\",\"price\":8490.5,\"gift\":true}],\"paid\":true}",
                    "Postman",
                ),
                ("#E4572E", "Figma"),
            ],
        };
        for (n, (t, source)) in clips.into_iter().enumerate() {
            let content = Content::Text { text: t.into(), html: None };
            if let Some(mut i) = Item::from_clip(Clip { content, source: source.into() }) {
                i.date -= chrono::Duration::minutes((7 - n as i64) * 6);
                self.save(i);
            }
        }
        (self.selected, self.is_open, self.opening) = (1, true, 1);
    }

    /// Los ejemplos más una captura de pantalla ya leída, mostrando su texto.
    pub fn sample_image(&mut self) {
        self.sample();
        let Some(i) = std::fs::read("docs/img/sample-error.png").ok().and_then(|b| image::load_from_memory(&b).ok()) else {
            return;
        };
        let i = i.into_rgba8();
        let content = Content::Image { width: i.width(), height: i.height(), rgba: i.into_raw() };
        let Some(mut item) = Item::from_clip(Clip { content, source: tr("Recortes", "Snipping Tool").into() }) else { return };
        if let Some(text) = item.image.as_ref().and_then(|v| ocr::read(&v.png)) {
            item.set_image_text(text);
        }
        self.save(item);
        (self.selected, self.form) = (0, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy_text(s: &mut State, t: &str) {
        let content = Content::Text { text: t.into(), html: None };
        s.save(Item::from_clip(Clip { content, source: "Prueba".into() }).unwrap());
    }
    fn names(s: &State) -> Vec<&str> {
        s.rows().map(|i| i.reading.name.as_str()).collect()
    }

    #[test]
    fn the_queue_keeps_the_marked_order_and_forms_and_drops_deleted_copies() {
        let mut s = State::default();
        for t in ["ana@tienda.example", "https://www.tienda.example/a?utm_source=x", "Clave123"] {
            copy_text(&mut s, t);
        }
        let texts = |s: &State| -> Vec<String> {
            s.queued()
                .into_iter()
                .map(|(_, d)| match d {
                    Delivery::Text { text, .. } => text,
                    _ => unreachable!(),
                })
                .collect()
        };
        s.select(2);
        s.toggle_queued();
        s.select(1);
        s.cycle_form(1);
        let clean = s.selected_item().unwrap().reading.forms[1].value.clone();
        s.toggle_queued();
        // Buscar otra cosa no pierde lo marcado.
        s.search = TextEdit::new("clave");
        s.filter();
        s.toggle_queued();
        assert_eq!(texts(&s), ["ana@tienda.example", &clean, "Clave123"]);
        s.delete();
        assert_eq!(texts(&s), ["ana@tienda.example", &clean]);
        // Marcar de nuevo desmarca, y las demás se corren.
        s.search.clear();
        s.filter();
        s.select(1);
        s.toggle_queued();
        assert_eq!(texts(&s), [clean]);
    }

    #[test]
    fn searching_by_hand_offers_a_dismissed_version_again_and_tells_failure_from_up_to_date() {
        let release = |v: &str| Release { version: v.into(), url: String::new(), size: 1, sha256: None };
        let mut s = State::default();
        s.offer_update(release("99.0.0"));
        s.dismiss_update();
        s.offer_update(release("99.0.0"));
        assert_eq!(s.update, Update::None);

        s.search_finished(Err("send"));
        assert_eq!((s.update_search, &s.update), (Search::Failed, &Update::None));
        s.search_finished(Ok(release(&update::current())));
        assert_eq!((s.update_search, &s.update), (Search::UpToDate, &Update::None));
        s.search_finished(Ok(release("99.0.0")));
        assert_eq!((s.update_search, &s.update), (Search::Idle, &Update::Available(release("99.0.0"))));

        // Una descarga en curso no se pierde si la búsqueda termina después.
        s.update = Update::Downloading(release("99.0.0"), 40);
        s.search_finished(Ok(release("99.0.0")));
        assert_eq!(s.update, Update::Downloading(release("99.0.0"), 40));
    }

    #[test]
    fn a_pinned_copy_comes_back_the_same_after_saving() {
        let clips = [
            Content::Text { text: "#E4572E".into(), html: Some("<b>#E4572E</b>".into()) },
            Content::Image { width: 3, height: 2, rgba: [228, 87, 46, 255].repeat(6) },
            Content::Files(vec![PathBuf::from(r"C:\x\informe.pdf")]),
        ];
        for content in clips {
            let item = Item::from_clip(Clip { content, source: "Figma".into() }).unwrap();
            let back = Item::from_record(item.record(), true).unwrap();
            assert!(back.pinned);
            assert!(back.same_as(&item));
            assert_eq!((back.source.as_str(), back.date.timestamp()), ("Figma", item.date.timestamp()));
            assert_eq!(back.reading.name, item.reading.name);
            assert_eq!(back.html, item.html);
        }
    }

    #[test]
    fn text_read_from_an_image_can_be_searched_and_pasted() {
        let mut s = State::default();
        let shot = || {
            let content = Content::Image { width: 3, height: 2, rgba: [228, 87, 46, 255].repeat(6) };
            Item::from_clip(Clip { content, source: "Recortes".into() }).unwrap()
        };
        s.save(shot());
        let id = s.items[0].id;
        // Se está mirando el Data URI cuando llega el texto: sigue elegido.
        s.form = 1;
        s.image_was_read(id, "Pedido A-1042\nPagado".into());
        assert_eq!(s.items[0].reading.forms[s.form].name, "Data URI");
        assert!(matches!(s.items[0].delivery(0), Delivery::Image(_)));
        assert!(matches!(s.items[0].delivery(1), Delivery::Text { text, .. } if text == "Pedido A-1042\nPagado"));

        // Copiar otra vez la misma imagen no pierde ni repite el texto.
        s.save(shot());
        assert_eq!(s.items.len(), 1);
        assert_eq!(s.items[0].reading.forms.iter().filter(|f| f.name == "Texto").count(), 1);

        s.search = TextEdit::new("a-1042");
        s.filter();
        assert_eq!(s.rows().count(), 1);
        s.search = TextEdit::new("a-9999");
        s.filter();
        assert_eq!(s.rows().count(), 0);
    }

    #[test]
    fn copies_from_an_ignored_app_are_not_kept() {
        let mut s = State::default();
        s.prefs.ignored = vec!["prueba".into()];
        copy_text(&mut s, "secreto del banco");
        assert!(s.is_empty());
        s.prefs.ignored.clear();
        copy_text(&mut s, "ahora sí");
        assert_eq!(names(&s).len(), 1);
    }

    #[test]
    fn expired_secrets_and_old_copies_are_forgotten_but_pinned_stay() {
        let mut s = State::default();
        s.prefs.forget_secrets = Some(5);
        copy_text(&mut s, "ghp_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8");
        copy_text(&mut s, "sk-proj-4fJ8kLmN2pQrS7tUvWxYz0aBcDeFgHiJ");
        copy_text(&mut s, "una nota cualquiera");
        assert!(s.items.iter().filter(|i| i.secret).count() == 2);
        s.select(1);
        s.toggle_pin();
        let ten_minutes_ago = Utc::now() - chrono::Duration::minutes(10);
        s.items.iter_mut().for_each(|i| i.date = ten_minutes_ago);
        s.forget_expired();
        assert_eq!(s.items.len(), 2, "se va la clave suelta; quedan la fija y la nota");
        assert!(s.items.iter().all(|i| !i.secret || i.pinned));

        s.prefs.keep = Keep::Day;
        let two_days_ago = Utc::now() - chrono::Duration::days(2);
        s.items.iter_mut().for_each(|i| i.date = two_days_ago);
        s.forget_expired();
        assert_eq!(s.items.len(), 1);
        assert!(s.items[0].pinned);
    }

    #[test]
    fn clearing_needs_two_clicks_and_keeps_pinned() {
        let mut s = State::default();
        copy_text(&mut s, "uno");
        copy_text(&mut s, "dos");
        s.select(0);
        s.items[0].pinned = true;
        s.request_clear();
        assert_eq!(s.items.len(), 2, "el primer clic solo pregunta");
        s.request_clear();
        assert_eq!(names(&s), ["dos"]);
        assert!(!s.has_unpinned());
    }

    #[test]
    fn repeating_a_copy_moves_it_up_without_duplicating() {
        let mut s = State::default();
        for t in ["uno", "dos", "uno"] {
            copy_text(&mut s, t);
        }
        assert_eq!(names(&s), ["uno", "dos"]);
    }

    #[test]
    fn pinned_stay_on_top_and_survive_the_limit_and_clearing() {
        let mut s = State::default();
        copy_text(&mut s, "firma");
        s.toggle_pin();
        for i in 0..LIMIT + 20 {
            copy_text(&mut s, &format!("copia {i}"));
        }
        assert_eq!(s.items.len(), LIMIT + 1);
        assert_eq!(names(&s)[0], "firma");
        s.clear();
        assert_eq!(names(&s), ["firma"]);
    }

    #[test]
    fn copying_with_the_window_open_does_not_move_the_selection() {
        let mut s = State::default();
        copy_text(&mut s, "uno");
        copy_text(&mut s, "dos");
        s.is_open = true;
        s.move_selection(1);
        s.cycle_form(1);
        copy_text(&mut s, "tres");
        assert_eq!(s.selected_item().unwrap().reading.name, "uno");
        assert_eq!((s.selected, s.form), (2, 1));
    }

    #[test]
    fn the_calculation_goes_first_and_nothing_else_is_deleted() {
        let mut s = State::default();
        copy_text(&mut s, "2+2 es cuatro");
        s.search = TextEdit::new("2+2");
        s.filter();
        assert_eq!(names(&s), ["4", "2+2 es cuatro"]);
        s.delete();
        assert_eq!(s.items.len(), 1);
        s.move_selection(1);
        s.delete();
        assert!(s.is_empty());
    }

    #[test]
    fn only_the_original_form_keeps_the_formatting() {
        let content = Content::Text { text: "hola".into(), html: Some("<b>hola</b>".into()) };
        let i = Item::from_clip(Clip { content, source: String::new() }).unwrap();
        assert!(matches!(i.delivery(0), Delivery::Text { html: Some(_), .. }));
        assert!(matches!(i.delivery(1), Delivery::Text { html: None, .. }));
    }
}
