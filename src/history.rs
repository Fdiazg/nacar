//! Lo copiado y qué está elegido. Vive solo en memoria: al salir se olvida.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use rune::{AppHandle, DisplayTarget, Drag, OverlayPlacement, Phase, Pixels, ScreenEdge, TextEdit};

use crate::forms::{self, Face, Form, Kind, Reading, as_is};
use crate::i18n::{Lang, lang, tr};
use crate::platform::{self, Clip, Content, Delivery, Point};
use crate::store::{self, Record, Saved};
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
}

pub struct Item {
    pub id: u64,
    pub reading: Reading,
    pub source: String,
    pub image: Option<Image>,
    pub pinned: bool,
    html: Option<String>,
    files: Vec<PathBuf>,
    date: DateTime<Utc>,
}

impl Item {
    pub fn when(&self) -> String {
        forms::ago(self.date, Utc::now())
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
            html: None,
            files: Vec::new(),
            date: Utc::now(),
        };
        match clip.content {
            Content::Text { text, html } => {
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
                item.image = Some(Image { png: png.into(), preview, size });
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

    fn same_as(&self, other: &Item) -> bool {
        match (&self.image, &other.image) {
            (Some(a), Some(b)) => a.png == b.png,
            (None, None) => {
                self.files == other.files && self.reading.forms[0].value == other.reading.forms[0].value
            }
            _ => false,
        }
    }

    /// Lo que se guarda en disco de una copia fija.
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

    /// Rehace una copia fija guardada; se vuelve a leer, así que sale en el idioma de ahora.
    fn from_record(r: Record) -> Option<Item> {
        let content = match r.content {
            Saved::Text { text, html } => Content::Text { text, html },
            Saved::Files(f) => Content::Files(f),
            Saved::Image { png } => {
                let i = image::load_from_memory(&png).ok()?.into_rgba8();
                Content::Image { width: i.width(), height: i.height(), rgba: i.into_raw() }
            }
        };
        let mut item = Item::from_clip(Clip { content, source: r.source })?;
        item.pinned = true;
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
            || (self.image.is_none() && has(&self.reading.forms[0].value))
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
    /// La fila bajo el puntero, que muestra sus botones.
    pub hovered: Option<u64>,
    /// El botón de vaciar ya se apretó una vez.
    pub confirm_clear: bool,
    /// Reloj del nácar: cambia en cada cuadro de la ventana abierta, para que Rune lo dibuje.
    pub clock: f32,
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
            hovered: None,
            confirm_clear: false,
            clock: 0.0,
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
        let before = self.selected_item().map(|i| i.id);
        if let Some(n) = self.items.iter().position(|i| i.same_as(&new)) {
            let old = self.items.remove(n);
            (new.id, new.pinned) = (old.id, old.pinned);
        } else {
            new.id = self.next_id;
            self.next_id += 1;
        }
        self.insert(new);
        self.prune();
        let form = self.form;
        self.filter();
        // Con la ventana abierta, lo que se estaba mirando sigue elegido.
        let at = before.and_then(|id| self.rows().position(|i| i.id == id));
        if let Some(n) = at.filter(|_| self.is_open) {
            (self.selected, self.form) = (n, form);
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
            html: None,
            files: Vec::new(),
            date: Utc::now(),
        });
        (self.selected, self.form) = (0, 0);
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
    }

    pub fn delete(&mut self) {
        let Some(n) = self.selected_index() else { return };
        let selected = self.selected;
        let pinned = self.items.remove(n).pinned;
        if pinned {
            self.persist();
        }
        self.filter();
        let last = self.rows().count().saturating_sub(1);
        self.selected = selected.min(last);
    }

    /// Vacía lo que no está fijo.
    pub fn clear(&mut self) {
        self.items.retain(|i| i.pinned);
        self.confirm_clear = false;
        self.filter();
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

    /// Carga las copias fijas de la sesión anterior.
    pub fn load_pinned(&mut self) {
        for r in store::load() {
            if let Some(mut item) = Item::from_record(r) {
                item.id = self.next_id;
                self.next_id += 1;
                self.items.push(item);
            }
        }
        self.filter();
    }

    /// Guarda las copias fijas, en su orden.
    fn persist(&self) {
        store::save(self.items.iter().filter(|i| i.pinned).map(Item::record).collect());
    }

    pub fn open(&mut self) {
        if self.is_open {
            return self.close();
        }
        platform::remember_target();
        (self.is_open, self.focused) = (true, false);
        self.opening = self.opening.wrapping_add(1);
        self.expanded = false;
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
        }
        self.close();
        platform::deliver(delivery, paste);
    }

    pub fn paste(&mut self) {
        self.deliver(true);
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
    fn a_pinned_copy_comes_back_the_same_after_saving() {
        let clips = [
            Content::Text { text: "#E4572E".into(), html: Some("<b>#E4572E</b>".into()) },
            Content::Image { width: 3, height: 2, rgba: [228, 87, 46, 255].repeat(6) },
            Content::Files(vec![PathBuf::from(r"C:\x\informe.pdf")]),
        ];
        for content in clips {
            let item = Item::from_clip(Clip { content, source: "Figma".into() }).unwrap();
            let back = Item::from_record(item.record()).unwrap();
            assert!(back.pinned);
            assert!(back.same_as(&item));
            assert_eq!((back.source.as_str(), back.date.timestamp()), ("Figma", item.date.timestamp()));
            assert_eq!(back.reading.name, item.reading.name);
            assert_eq!(back.html, item.html);
        }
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
