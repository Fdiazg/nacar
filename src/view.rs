//! La Vitrina: a la izquierda lo copiado, a la derecha la pieza elegida sobre nácar.

use rune::{
    Align, Color, Cursor, Cx, Drag, El, Key, KeyEvent, Phase, ScrollSpec, Span, SurfaceFit, TextStyle, Tx, col, effect, el, icon,
    row, text, text_input,
};

use crate::forms::{Face, Kind};
use crate::history::{Item, State};
use crate::i18n::tr;
use crate::material::SLOT;
use crate::platform::{Keep, SECRET_MINUTES};
use crate::update::{Search, Update};

pub const SANS: &str = "Instrument Sans";
pub const MONO: &str = "Red Hat Mono";

/// Tamaño de la ventana: el panel ampliado más el aire de la sombra.
pub const WINDOW: (f32, f32) = (1000.0, 660.0);
const COMPACT: (f32, f32) = (640.0, 372.0);
const EXPANDED: (f32, f32) = (900.0, 560.0);
const ROW_HEIGHT: f32 = 44.0;

const SEARCH: TextStyle = TextStyle::new(15.0, 500.0);
const NAME: TextStyle = TextStyle::new(13.0, 550.0);
const DETAIL: TextStyle = TextStyle::new(11.5, 450.0);
const CODE: TextStyle = TextStyle::new(12.0, 450.0).mono().lh(18.0);

fn ink(a: f32) -> Color {
    c("#f1fbf8").alpha(a)
}
fn c(s: &str) -> Color {
    rune::color::hex(s).unwrap_or(Color::WHITE)
}

/// Tamaño del panel dentro de la ventana.
pub fn panel(expanded: bool) -> (f32, f32) {
    if expanded { EXPANDED } else { COMPACT }
}

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let (w, h) = panel(s.expanded);
    let list_width = if s.expanded { 290.0 } else { 226.0 };
    let target = s.selected as f32 * 0.17 + s.form as f32 * 0.07;

    let panel = el()
        .key("panel")
        .role("dialog")
        .label("Nácar")
        .size(w, h)
        .radius(18.0)
        .clip_rounded(18.0)
        // Los clics del panel no llegan al fondo, que es el que cierra.
        .on_press(|_: &mut State| {})
        // Se arrastra desde cualquier parte que no sea un control.
        .on_drag(|s: &mut State, d: &mut Drag, _| s.drag(d))
        .cursor(Cursor::Default)
        .child(
            effect(SLOT)
                .key("material")
                .effect_data([target, s.opening as f32, s.clock, 0.0])
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(18.0),
        )
        .child(
            row()
                .key("content")
                .w_full()
                .h_full()
                .child(
                    col()
                        .key("left")
                        .w(list_width)
                        .h_full()
                        .fill(c("#050f11").alpha(0.86))
                        .border_sides([0.0, 0.0, 1.0, 0.0], Color::WHITE.alpha(0.08))
                        .child(search_bar(s))
                        .child(history_list(s, list_width))
                        .child(update_card(s))
                        .child(clear_button(s)),
                )
                .child(if s.settings_open { settings_pane(s) } else { right_pane(s) }),
        )
        .child(
            row()
                .key("handle")
                .label(tr("Mover Nácar", "Move Nácar"))
                .pin(Some(list_width), Some(0.0), Some(0.0), None)
                .h(14.0)
                .center()
                .cursor(Cursor::Default)
                .on_drag(|s: &mut State, d: &mut Drag, _| s.drag(d))
                .child(el().size(44.0, 4.0).radius(2.0).fill(Color::WHITE.alpha(0.78)).inert()),
        )
        .child(
            el().key("border")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(18.0)
                .border(1.0, Color::WHITE.alpha(0.16))
                .inert(),
        );

    col()
        .key("backdrop")
        .w_full()
        .h_full()
        .center()
        .on_press(|s: &mut State| s.close())
        .child(
            el().key("shadow")
                .radius(18.0)
                .shadow(14.0, 44.0, c("#020b0d").alpha(0.55))
                .child(panel),
        )
}

fn search_bar(s: &State) -> El {
    row().key("search-bar").w_full().h(48.0).px(16.0).center_y().child(
        text_input(&s.search, SEARCH.lh(22.0))
            .key("search")
            .label(tr("Buscar en el historial", "Search history"))
            .single_line()
            .grow(1.0)
            .color(Color::WHITE)
            .caret(c("#a4f0c4"), c("#a4f0c4").alpha(0.28))
            .placeholder(tr("Busca lo que copiaste", "Search what you copied"), c("#a9bdbb"))
            .autofocus()
            .on_edit(|s: &mut State| &mut s.search)
            .on_input_change(|s: &mut State, tx: &mut Tx| {
                s.filter();
                tx.scroll_to_instant("list", 0.0, 0.0);
            })
            .on_input_key(on_key)
            .on_submit(|s: &mut State, _: &mut Tx| s.paste()),
    )
    .child(
        el().key("open-settings")
            .role("button")
            .label(tr("Configuración", "Settings"))
            .checked(s.settings_open)
            .size(28.0, 28.0)
            .radius(8.0)
            .center()
            .fill(if s.settings_open { Color::WHITE.alpha(0.12) } else { Color::TRANSPARENT })
            .hover_fill(Color::WHITE.alpha(0.14))
            .on_press(|s: &mut State, tx: &mut Tx| {
                tx.instant();
                if s.settings_open { s.close_settings() } else { s.open_settings() }
            })
            .child(icon(&icons::SLIDERS, 15.0).color(if s.settings_open { c("#a4f0c4") } else { c("#b9d5cf") })),
    )
}

/// Las teclas que mandan sobre la lista; las demás escriben en el buscador.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Down => s.move_selection(1),
        Key::Up => s.move_selection(-1),
        Key::PageDown if s.settings_open => tx.scroll_page("settings", 1),
        Key::PageUp if s.settings_open => tx.scroll_page("settings", -1),
        Key::PageDown => s.move_selection(6),
        Key::PageUp => s.move_selection(-6),
        Key::Right => s.cycle_form(1),
        Key::Left => s.cycle_form(-1),
        Key::Enter if ev.mods.cmd => s.toggle_queued(),
        Key::Enter => s.paste(),
        Key::Escape if s.settings_open => s.close_settings(),
        Key::Escape if !s.queue.is_empty() => s.queue.clear(),
        Key::Escape => s.close(),
        Key::Command(',') if s.settings_open => s.close_settings(),
        Key::Command(',') => s.open_settings(),
        Key::Tab => s.toggle_expanded(),
        Key::Delete if ev.mods.shift || s.search.text.is_empty() => s.delete(),
        Key::Command('p') => s.toggle_pin(),
        Key::Command('c') if s.search.anchor == s.search.focus => s.copy(),
        Key::Command(d @ '1'..='9') => s.paste_nth(d as usize - '1' as usize),
        _ => return false,
    }
    // Atajos de teclado: cientos al día, así que cambian sin animar.
    tx.instant();
    if let Some(i) = s.selected_item() {
        tx.scroll_into_view_in("list", format!("item-{}", i.id));
    }
    true
}

fn history_list(s: &State, width: f32) -> El {
    let frame = col().key("list").w_full().grow(1.0).min_h(0.0).px(8.0).scroll(ScrollSpec::default()).scroll_edge_fade(24.0).scroll_margin(24.0);
    let rows: Vec<&Item> = s.rows().collect();
    if rows.is_empty() {
        let (title, hint) = if s.is_empty() {
            (tr("Todavía no hay nada", "Nothing here yet"), tr("Lo próximo que copies aparece aquí.", "Whatever you copy next shows up here."))
        } else {
            (
                tr("Nada parecido", "No matches"),
                tr("Prueba con otra palabra, o con una cuenta como 12990*1.19", "Try another word, or a sum like 12990*1.19"),
            )
        };
        return frame.child(
            col()
                .px(8.0)
                .pt(6.0)
                .gap(4.0)
                .child(text(title).font(NAME).color(ink(1.0)))
                .child(text(hint).font(DETAIL.lh(16.0)).color(c("#a9bdbb")).wrap()),
        );
    }
    let mut stack = col().key("stack").w_full().pb(10.0).child(
        el().key("highlight")
            .absolute(0.0, s.selected as f32 * ROW_HEIGHT)
            .size(width - 17.0, ROW_HEIGHT)
            .radius(11.0)
            .fill(Color::WHITE.alpha(0.12))
            .border(1.0, Color::WHITE.alpha(0.13))
            .inert(),
    );
    for (n, i) in rows.into_iter().enumerate() {
        stack = stack.child(item_row(s, i, n));
    }
    frame.child(stack)
}

fn item_row(s: &State, i: &Item, n: usize) -> El {
    let when = i.when();
    let footer = if i.source.is_empty() { when } else { format!("{}, {when}", i.source) };
    let id = i.id;
    row()
        .key(format!("item-{}", i.id))
        .role("option")
        .label(i.reading.name.clone())
        .w_full()
        .h(ROW_HEIGHT)
        .px(8.0)
        .gap(10.0)
        .center_y()
        .radius(11.0)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            if tx.mods().cmd {
                if s.selected != n {
                    s.select(n);
                }
                s.toggle_queued();
            } else if s.selected == n {
                s.paste();
            } else {
                s.select(n);
            }
        })
        .child(match s.queue_place(id) {
            Some(place) => queue_number(place, 28.0),
            None => glyph(i, n == s.selected),
        })
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(i.reading.name.clone()).font(NAME.lh(17.0)).color(ink(1.0)).truncate())
                .child(text(footer).font(DETAIL.lh(15.0)).color(c("#a9bdbb")).truncate()),
        )
        .on_hover_change(move |s: &mut State, inside, tx: &mut Tx| {
            tx.instant();
            s.hover(id, inside);
        })
        .child(row_actions(s, i, n))
}

/// Fijar y borrar: a la vista en la fila elegida o bajo el puntero. Una fija sin puntero
/// muestra solo su alfiler.
fn row_actions(s: &State, i: &Item, n: usize) -> El {
    let id = i.id;
    if s.hovered != Some(id) && s.selected != n {
        let pin = if i.pinned { icon(&icons::PIN, 14.0).color(c("#a4f0c4")) } else { el() };
        return row().gap(8.0).center_y().inert().child(pin).child(shortcut_cap(n));
    }
    let button = |key: &str, drawing: &'static rune::Icon, label: &'static str, tone: Color| {
        el().key(key.to_owned())
            .role("button")
            .label(label)
            .size(26.0, 26.0)
            .radius(7.0)
            .center()
            .hover_fill(Color::WHITE.alpha(0.14))
            .child(icon(drawing, 14.0).color(tone))
    };
    let (pin_label, pin_tone) = if i.pinned {
        (tr("Soltar", "Unpin"), c("#a4f0c4"))
    } else {
        (tr("Fijar arriba", "Pin to top"), c("#b9d5cf"))
    };
    row()
        .key("actions")
        .gap(2.0)
        .child(button("pin", &icons::PIN, pin_label, pin_tone).on_press(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            s.toggle_pin_id(id);
        }))
        .child(button("delete", &icons::TRASH, tr("Borrar", "Delete"), c("#b9d5cf")).on_press(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            s.delete_id(id);
        }))
}

/// La tecla que pega esta fila con Ctrl: solo las nueve primeras tienen una.
fn shortcut_cap(n: usize) -> El {
    if n >= 9 {
        return el();
    }
    el().size(18.0, 18.0)
        .radius(5.0)
        .center()
        .border(1.0, Color::WHITE.alpha(0.14))
        .child(text((n + 1).to_string()).font(DETAIL.lh(15.0)).color(ink(0.45)))
}

/// El lugar en la cola ocupa el del dibujo de la copia: se ve de un vistazo y no corre nada.
fn queue_number(place: usize, side: f32) -> El {
    el().size(side, side)
        .radius(side * 0.3)
        .center()
        .fill(c("#a4f0c4"))
        .child(text(place.to_string()).font(TextStyle::new(side * 0.47, 700.0)).color(c("#06211f")))
}

/// Botón de las tarjetas al pie de la lista.
fn card_button(key: &str, label: &str, primary: bool) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .h(26.0)
        .px(11.0)
        .center_y()
        .radius(13.0)
        .fill(if primary { c("#a4f0c4") } else { Color::TRANSPARENT })
        .hover_fill(if primary { c("#c2f7d8") } else { Color::WHITE.alpha(0.12) })
        .child(text(label.to_owned()).font(TextStyle::new(12.0, 600.0)).color(if primary { c("#06211f") } else { ink(0.8) }))
}

/// Con copias marcadas, dice cómo se pegan. Toma el lugar del botón de vaciar, así la lista
/// conserva su alto para seguir marcando.
fn queue_bar(s: &State) -> El {
    let label = format!("{} {}", tr("Pegar", "Paste"), s.queue.len());
    row()
        .key("queue-row")
        .w_full()
        .pl(16.0)
        .pr(10.0)
        .pt(4.0)
        .pb(12.0)
        .gap(8.0)
        .center_y()
        .child(card_button("queue-paste", &label, true).on_press(|s: &mut State, tx: &mut Tx| {
            tx.instant();
            s.paste();
        }))
        .child(
            text(tr("luego Ctrl + V", "then Ctrl + V"))
                .font(DETAIL)
                .color(c("#a9bdbb"))
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            el().key("queue-clear")
                .role("button")
                .label(tr("Vaciar la cola", "Empty the queue"))
                .size(26.0, 26.0)
                .radius(7.0)
                .center()
                .hover_fill(Color::WHITE.alpha(0.14))
                .on_press(|s: &mut State, tx: &mut Tx| {
                    tx.instant();
                    s.queue.clear();
                })
                .child(icon(&icons::CLOSE, 12.0).color(c("#b9d5cf"))),
        )
}

/// Vacía lo que no está fijo; el primer clic solo pide confirmación. Queda al fondo de la
/// columna, fuera del scroll: las filas se desvanecen al pasar sobre él.
fn clear_button(s: &State) -> El {
    if !s.queue.is_empty() {
        return queue_bar(s);
    }
    if !s.has_unpinned() || !s.search.text.is_empty() {
        return el();
    }
    let label = if s.confirm_clear {
        tr("¿Vaciar? Las fijas se quedan", "Clear? Pinned items stay")
    } else {
        tr("Vaciar historial", "Clear history")
    };
    row().key("clear-row").w_full().px(16.0).pt(4.0).pb(12.0).child(
        row()
            .key("clear")
            .role("button")
            .label(label)
            .h(26.0)
            .px(10.0)
            .gap(6.0)
            .center_y()
            .radius(13.0)
            .fill(if s.confirm_clear { c("#5a1d1d").alpha(0.9) } else { Color::WHITE.alpha(0.06) })
            .hover_fill(if s.confirm_clear { c("#7a2525") } else { Color::WHITE.alpha(0.12) })
            .on_press(|s: &mut State, tx: &mut Tx| {
                tx.instant();
                s.request_clear();
            })
            .child(icon(&icons::TRASH, 12.0).color(c("#b9d5cf")))
            .child(text(label).font(DETAIL).color(ink(0.92))),
    )
}

/// Hay una versión nueva: se ofrece al pie de la lista, sobre el botón de vaciar. Mientras baja
/// muestra el avance; si falla, deja reintentar.
fn update_card(s: &State) -> El {
    let (title, detail, progress) = match &s.update {
        Update::None => return el(),
        Update::Available(r) => (
            format!("{} {}", tr("Nácar", "Nácar"), r.version),
            tr("Versión nueva. Se instala y vuelve a abrirse sola.", "New version. It installs and reopens by itself."),
            None,
        ),
        Update::Downloading(r, p) => (format!("{} {}", tr("Bajando", "Downloading"), r.version), "", Some(*p)),
        Update::Failed(r) => (
            format!("{} {}", tr("Nácar", "Nácar"), r.version),
            tr("No se pudo bajar. Revisa la conexión y reintenta.", "The download failed. Check the connection and retry."),
            None,
        ),
    };
    let mut card = col()
        .key("update")
        .role("status")
        .label(title.clone())
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(13.0)
        .fill(c("#a4f0c4").alpha(0.1))
        .border(1.0, c("#a4f0c4").alpha(0.28))
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(el().size(7.0, 7.0).radius(3.5).fill(c("#a4f0c4")))
                .child(text(title).font(NAME.lh(17.0)).color(ink(1.0)).truncate()),
        );
    if !detail.is_empty() {
        card = card.child(text(detail).font(DETAIL.lh(15.0)).color(c("#b9d5cf")).wrap());
    }
    card = match progress {
        Some(p) => card.child(
            // Lo bajado y lo que falta se reparten el ancho en proporción.
            row()
                .key("update-track")
                .w_full()
                .h(4.0)
                .radius(2.0)
                .clip_rounded(2.0)
                .fill(Color::WHITE.alpha(0.12))
                .child(el().key("update-bar").grow(f32::from(p.max(3))).h_full().fill(c("#a4f0c4")))
                .child(el().grow(f32::from(100 - p.max(3))).h_full()),
        ),
        None => {
            let retry = matches!(s.update, Update::Failed(_));
            card.child(
                row()
                    .gap(4.0)
                    .child(
                        card_button("update-now", if retry { tr("Reintentar", "Retry") } else { tr("Actualizar", "Update") }, true)
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                tx.instant();
                                s.start_update();
                            }),
                    )
                    .child(card_button("update-later", tr("Ahora no", "Not now"), false).on_press(|s: &mut State, tx: &mut Tx| {
                        tx.instant();
                        s.dismiss_update();
                    })),
            )
        }
    };
    row().key("update-row").w_full().px(10.0).pt(6.0).pb(4.0).child(card)
}

fn glyph(i: &Item, active: bool) -> El {
    let base = el().size(28.0, 28.0).radius(8.0).clip_rounded(8.0).center();
    if let Some(v) = &i.image {
        return base.pixels_fit(&v.preview, SurfaceFit::Fill);
    }
    if let Some(rgb) = i.reading.color {
        return base.fill(from_rgb(rgb)).border(1.0, Color::WHITE.alpha(0.2));
    }
    let tone = if active { c("#eafff6") } else { c("#b9d5cf") };
    let base = base.fill(Color::WHITE.alpha(if active { 0.16 } else { 0.08 }));
    let drawing = match i.reading.kind {
        Kind::Link => &icons::LINK,
        Kind::Json => &icons::BRACES,
        Kind::Jwt => &icons::KEY,
        Kind::Curl => &icons::CONSOLE,
        Kind::Date => &icons::CLOCK,
        Kind::Numbers => &icons::SUM,
        Kind::Calculation => &icons::EQUALS,
        Kind::Files => &icons::FILE,
        _ => &icons::TEXT,
    };
    base.child(icon(drawing, 15.0).color(tone))
}

fn from_rgb([r, g, b]: [u8; 3]) -> Color {
    c(&format!("#{r:02x}{g:02x}{b:02x}"))
}

fn right_pane(s: &State) -> El {
    let frame = col().key("right").grow(1.0).min_w(0.0).h_full().padding(14.0).gap(10.0);
    let Some(i) = s.selected_item() else { return frame };
    let mut forms = row().key("forms").role("listbox").label(tr("Pegar como", "Paste as")).w_full().flex_wrap().gap(4.0);
    for (n, f) in i.reading.forms.iter().enumerate() {
        let on = n == s.form;
        forms = forms.child(
            row()
                .key(format!("form-{n}"))
                .role("option")
                .label(f.name)
                .checked(on)
                .h(27.0)
                .px(9.5)
                .center_y()
                .radius(14.0)
                .fill(if on { c("#f3fffb") } else { c("#050f11").alpha(0.74) })
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    tx.instant();
                    if s.form == n { s.paste() } else { s.form = n }
                })
                .child(text(f.name).font(TextStyle::new(12.0, 550.0)).color(if on { c("#06211f") } else { ink(1.0) })),
        );
    }
    frame
        .child(
            el().key("piece")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .radius(13.0)
                .clip_rounded(13.0)
                .child(face_view(s, i))
                .child(queue_toggle(s, i))
                .child(
                    el().key("edge")
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .radius(13.0)
                        .border(1.0, Color::WHITE.alpha(0.19))
                        .inert(),
                ),
        )
        .child(forms)
}

/// La configuración ocupa el lugar de la pieza elegida; cada cambio se guarda al instante.
fn settings_pane(s: &State) -> El {
    let p = &s.prefs;
    let header = row()
        .key("settings-header")
        .w_full()
        .pl(20.0)
        .pr(14.0)
        .pt(12.0)
        .pb(8.0)
        .center_y()
        .gap(8.0)
        .child(text(tr("Configuración", "Settings")).font(TextStyle::new(17.0, 620.0).lh(22.0)).color(ink(1.0)).grow(1.0))
        .child(
            el().key("close-settings")
                .role("button")
                .label(tr("Volver a la copia", "Back to the copy"))
                .size(28.0, 28.0)
                .radius(8.0)
                .center()
                .hover_fill(Color::WHITE.alpha(0.14))
                .on_press(|s: &mut State, tx: &mut Tx| {
                    tx.instant();
                    s.close_settings();
                })
                .child(icon(&icons::CLOSE, 15.0).color(c("#b9d5cf"))),
        );

    let mut keep = row().key("keep").role("radiogroup").w_full().flex_wrap().gap(4.0);
    for k in Keep::ALL {
        keep = keep.child(chip(format!("keep-{k:?}"), k.label(), p.keep == k, move |s| s.set_keep(k)));
    }

    let mut secrets = row().key("secrets").role("radiogroup").w_full().flex_wrap().gap(4.0);
    secrets = secrets.child(chip("secrets-never".into(), tr("Nunca", "Never"), p.forget_secrets.is_none(), |s| {
        s.set_forget_secrets(None)
    }));
    for m in SECRET_MINUTES {
        let label = if m == 60 { tr("1 hora", "1 hour").to_owned() } else { format!("{m} min") };
        secrets = secrets.child(chip(format!("secrets-{m}"), label, p.forget_secrets == Some(m), move |s| {
            s.set_forget_secrets(Some(m))
        }));
    }

    let known = s.known_apps();
    let mut apps = row().key("apps").w_full().flex_wrap().gap(4.0);
    if known.is_empty() {
        apps = apps.child(
            text(tr("Copia algo desde una app y aparecerá aquí.", "Copy something from an app and it shows up here."))
                .font(DETAIL.lh(16.0))
                .color(ink(0.6)),
        );
    }
    for (n, app) in known.into_iter().enumerate() {
        let on = p.ignores(&app);
        let name = app.clone();
        apps = apps.child(chip(format!("app-{n}"), app, on, move |s| s.toggle_ignored(&name)));
    }

    let body = col()
        .key("settings")
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(20.0)
        .on_scroll_offset_state(|s: &mut State, at, _| s.settings_scroll = [at.offset[1], at.max[1], at.viewport[1]])
        .child(
            col()
                .w_full()
                .px(20.0)
                .pt(6.0)
                .pb(18.0)
                .gap(16.0)
                .child(setting(
                    "win-v",
                    tr("Abrir con Win + V", "Open with Win + V"),
                    tr(
                        "Apagado, Win + V vuelve al historial de Windows. Ctrl + Alt + V siempre abre Nácar.",
                        "When off, Win + V opens the Windows history again. Ctrl + Alt + V always opens Nácar.",
                    ),
                    switch("win-v-switch", tr("Abrir con Win + V", "Open with Win + V"), p.win_v, State::toggle_win_v),
                ))
                .child(setting(
                    "startup",
                    tr("Iniciar con Windows", "Start with Windows"),
                    tr("Nácar arranca sola al iniciar sesión.", "Nácar starts when you sign in."),
                    switch("startup-switch", tr("Iniciar con Windows", "Start with Windows"), p.start_with_windows, State::toggle_startup),
                ))
                .child(setting(
                    "updates",
                    tr("Avisar versiones nuevas", "Tell me about new versions"),
                    tr(
                        "Una vez al día mira en GitHub si salió una versión nueva. Tú decides cuándo instalarla.",
                        "Once a day it checks GitHub for a new version. You decide when to install it.",
                    ),
                    switch("updates-switch", tr("Avisar versiones nuevas", "Tell me about new versions"), p.check_updates, State::toggle_updates),
                ))
                .child(version_setting(s))
                .child(divider())
                .child(
                    col().w_full().gap(10.0)
                        .child(setting(
                            "keep-title",
                            tr("Guardar el historial al cerrar", "Keep history after closing"),
                            tr(
                                "Cifrado con tu cuenta de Windows. Las imágenes y las claves no se guardan; las fijas, siempre.",
                                "Encrypted with your Windows account. Images and secrets are not kept; pinned items always are.",
                            ),
                            el(),
                        ))
                        .child(keep),
                )
                .child(
                    col().w_full().gap(10.0)
                        .child(setting(
                            "secrets-title",
                            tr("Olvidar claves y tokens", "Forget keys and tokens"),
                            tr(
                                "Claves de API, tokens y llaves privadas desaparecen solos pasado este tiempo, salvo si los fijas.",
                                "API keys, tokens and private keys disappear after this long, unless you pin them.",
                            ),
                            el(),
                        ))
                        .child(secrets),
                )
                .child(
                    col().w_full().gap(10.0)
                        .child(setting(
                            "apps-title",
                            tr("Ignorar apps", "Ignore apps"),
                            tr(
                                "Lo que copies desde las apps marcadas no entra al historial.",
                                "Whatever you copy from the marked apps stays out of the history.",
                            ),
                            el(),
                        ))
                        .child(apps),
                ),
        );
    // El encabezado queda quieto; solo se desplazan los ajustes, con su barra a la derecha.
    let piece = col()
        .key("settings-piece")
        .w_full()
        .h_full()
        .radius(13.0)
        .clip_rounded(13.0)
        .fill(c("#050f11").alpha(0.84))
        .child(header)
        .child(el().key("settings-area").w_full().grow(1.0).min_h(0.0).child(body).child(scroll_bar(s)));
    col().key("right").grow(1.0).min_w(0.0).h_full().padding(14.0).child(piece)
}

/// Barra de la configuración: siempre a la vista cuando hay más abajo, y se puede arrastrar.
fn scroll_bar(s: &State) -> El {
    let [offset, max, height] = s.settings_scroll;
    if max < 1.0 {
        return el();
    }
    let track = height - 8.0;
    let thumb = (track * height / (height + max)).max(28.0);
    let travel = track - thumb;
    el().key("settings-bar")
        .pin(None, Some(4.0 + (offset / max).clamp(0.0, 1.0) * travel), Some(2.0), None)
        .size(10.0, thumb)
        .cursor(Cursor::Default)
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
            if d.phase == Phase::Down {
                d.data = s.settings_scroll[0];
            }
            tx.scroll_to_instant("settings", 0.0, (d.data + d.dy * max / travel).clamp(0.0, max));
        })
        .child(el().pin(None, Some(0.0), Some(2.0), Some(0.0)).w(4.0).radius(2.0).fill(Color::WHITE.alpha(0.3)).inert())
}

/// La versión instalada y un botón para buscar otra sin esperar el aviso diario. Si la hay, se
/// instala desde aquí mismo.
fn version_setting(s: &State) -> El {
    let installed = format!("{} {}", tr("Versión", "Version"), crate::update::current());
    let (title, hint, action) = match (&s.update, s.update_search) {
        (Update::Downloading(r, p), _) => (format!("{} {}", tr("Bajando", "Downloading"), r.version), format!("{p} %"), None),
        (Update::Available(r), _) => (
            format!("{} {}", tr("Salió Nácar", "New: Nácar"), r.version),
            tr("Se instala y vuelve a abrirse sola.", "It installs and reopens by itself.").into(),
            Some(tr("Actualizar", "Update")),
        ),
        (Update::Failed(_), _) => (
            installed,
            tr("No se pudo bajar. Revisa la conexión y reintenta.", "The download failed. Check the connection and retry.").into(),
            Some(tr("Reintentar", "Retry")),
        ),
        (Update::None, Search::Running) => (installed, tr("Buscando en GitHub…", "Checking GitHub…").into(), None),
        (Update::None, Search::UpToDate) => {
            (installed, tr("Ya tienes la última.", "You have the latest one.").into(), Some(tr("Buscar otra vez", "Check again")))
        }
        (Update::None, Search::Failed) => (
            installed,
            tr("No se pudo revisar. Revisa la conexión y reintenta.", "The check failed. Check the connection and retry.").into(),
            Some(tr("Reintentar", "Retry")),
        ),
        (Update::None, Search::Idle) => (
            installed,
            tr("Mira ahora mismo si salió una más nueva.", "See right now if a newer one is out.").into(),
            Some(tr("Buscar actualización", "Check for updates")),
        ),
    };
    let control = match action {
        Some(label) => card_button("version-action", label, true).on_press(|s: &mut State, tx: &mut Tx| {
            tx.instant();
            if s.update == Update::None { s.search_update() } else { s.start_update() }
        }),
        None => el(),
    };
    setting("version", title, hint, control)
}

/// Un ajuste: nombre y explicación a la izquierda, su control a la derecha.
fn setting(key: &str, title: impl Into<String>, hint: impl Into<String>, control: El) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .gap(16.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(title.into()).font(NAME.lh(18.0)).color(ink(1.0)))
                .child(text(hint.into()).font(DETAIL.lh(16.0)).color(c("#a9bdbb")).wrap()),
        )
        .child(control)
}

fn switch(key: &str, label: &'static str, on: bool, press: fn(&mut State)) -> El {
    let track = row()
        .key(key.to_owned())
        .role("switch")
        .label(label)
        .checked(on)
        .w(38.0)
        .h(22.0)
        .padding(3.0)
        .radius(11.0)
        .center_y()
        .fill(if on { c("#a4f0c4") } else { Color::WHITE.alpha(0.16) })
        .on_press(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            press(s);
        });
    let knob = el().size(16.0, 16.0).radius(8.0).fill(if on { c("#06211f") } else { Color::WHITE.alpha(0.9) }).inert();
    if on { track.justify_end().child(knob) } else { track.child(knob) }
}

/// Una opción entre varias, con el mismo dibujo que las formas de pegar.
fn chip(key: String, label: impl Into<String>, on: bool, press: impl Fn(&mut State) + Send + Sync + 'static) -> El {
    let label = label.into();
    row()
        .key(key)
        .role("radio")
        .label(label.clone())
        .checked(on)
        .h(27.0)
        .px(10.0)
        .center_y()
        .radius(14.0)
        .fill(if on { c("#f3fffb") } else { Color::WHITE.alpha(0.07) })
        .hover_fill(if on { c("#f3fffb") } else { Color::WHITE.alpha(0.14) })
        .on_press(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            press(s);
        })
        .child(text(label).font(TextStyle::new(12.0, 550.0)).color(if on { c("#06211f") } else { ink(1.0) }))
}

fn divider() -> El {
    el().w_full().h(1.0).fill(Color::WHITE.alpha(0.08))
}

/// En la esquina de la pieza: suma a la cola la forma que se está viendo, o la quita.
fn queue_toggle(s: &State, i: &Item) -> El {
    // Una cuenta no se puede encolar: no está en el historial.
    if i.id == 0 {
        return el();
    }
    let place = s.queue_place(i.id);
    row()
        .key("queue-toggle")
        .role("button")
        .label(if place.is_some() { tr("Quitar de la cola", "Remove from the queue") } else { tr("Sumar a la cola", "Add to the queue") })
        .pin(None, Some(8.0), Some(8.0), None)
        .h(26.0)
        .px(9.5)
        .gap(5.0)
        .center_y()
        .radius(13.0)
        .fill(c("#050f11").alpha(0.74))
        .hover_fill(c("#17403a"))
        .on_press(|s: &mut State, tx: &mut Tx| {
            tx.instant();
            s.toggle_queued();
        })
        .child(match place {
            Some(n) => queue_number(n, 16.0),
            None => icon(&icons::PLUS, 11.0).color(c("#a4f0c4")),
        })
        .child(text(tr("Cola", "Queue")).font(TextStyle::new(12.0, 550.0)).color(c("#a4f0c4")))
}

fn face_view(s: &State, i: &Item) -> El {
    let value = i.reading.forms.get(s.form).map_or("", |f| f.value.as_str());
    if let Some(rgb) = i.reading.color {
        let (_, lightness) = crate::forms::oklch(rgb);
        let over = if lightness > 0.66 { c("#10201f") } else { Color::WHITE };
        return phrase(s, value.trim(), "", over).fill(from_rgb(rgb));
    }
    if s.form == 0 {
        if let Some(v) = &i.image {
            return el().w_full().h_full().fill(c("#050f11").alpha(0.6)).pixels_fit(&v.preview, SurfaceFit::Fit);
        }
        return match &i.reading.face {
            Face::Phrase { title, detail } => over_nacre(phrase(s, title, detail, Color::WHITE)),
            Face::Code(t) => code_block(t, i.reading.kind != Kind::Text),
            Face::Swatch => el(),
        };
    }
    if value.contains('\n') || value.len() > 110 {
        code_block(value, !matches!(i.reading.kind, Kind::Text | Kind::Image))
    } else {
        over_nacre(phrase(s, value, "", Color::WHITE))
    }
}

/// Oscurece la base, donde va el texto, para que se lea también sobre un brillo.
fn over_nacre(e: El) -> El {
    e.gradient(c("#020b0d").alpha(0.0), c("#020b0d").alpha(0.62))
}

/// Un dato en grande. El cuerpo baja de tamaño cuando el texto es largo.
fn phrase(s: &State, title: &str, detail: &str, color: Color) -> El {
    let n = title.chars().count();
    let size = match (n, s.expanded) {
        (0..=10, false) => 38.0,
        (0..=10, true) => 56.0,
        (11..=22, false) => 24.0,
        (11..=22, true) => 36.0,
        (23..=60, false) => 18.0,
        (23..=60, true) => 26.0,
        (_, false) => 15.0,
        (_, true) => 19.0,
    };
    let style = TextStyle::new(size, 620.0).lh((size * 1.18_f32).round()).tracking(if size > 20.0 { -0.018 } else { -0.005 });
    let mut stack = col()
        .w_full()
        .h_full()
        .padding(18.0)
        .gap(5.0)
        .justify_end()
        .child(text(title).font(style).color(color).wrap().max_lines(if s.expanded { 8 } else { 6 }));
    for l in detail.lines() {
        stack = stack.child(text(l).font(TextStyle::new(13.0, 500.0).lh(18.0)).color(color.alpha(0.86)).wrap().max_lines(3));
    }
    stack
}

fn code_block(t: &str, colorize: bool) -> El {
    // Solo lo que se alcanza a leer: pegar usa siempre el texto completo.
    let mut cut = t.len().min(6_000);
    while !t.is_char_boundary(cut) {
        cut -= 1;
    }
    let mut shown = t[..cut].replace('\t', "    ");
    if cut < t.len() {
        shown.push('…');
    }
    let colors = if colorize { highlight(&shown) } else { Vec::new() };
    col()
        .key("code")
        .w_full()
        .h_full()
        .fill(c("#050f11").alpha(0.88))
        .scroll(ScrollSpec::default())
        .child(text(shown).key("text").font(CODE).color(ink(0.95)).spans(colors).wrap().w_full().px(16.0).py(14.0))
}

const KEYWORDS: [&str; 24] = [
    "type", "const", "class", "import", "from", "await", "export", "None", "null", "true", "false", "True", "False", "str",
    "int", "float", "bool", "string", "number", "boolean", "unknown", "Any", "optional", "nullable",
];

fn highlight(t: &str) -> Vec<Span> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        let color = match b[i] {
            q @ (b'"' | b'\'') => {
                i += 1;
                while i < b.len() && b[i] != q && b[i] != b'\n' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(b.len());
                Some("#a4f0c4")
            }
            x if x.is_ascii_alphabetic() || x == b'_' => {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                KEYWORDS.contains(&&t[start..i]).then_some("#b5c8ff")
            }
            x if x.is_ascii_digit() => {
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                Some("#ffd79a")
            }
            _ => {
                i += 1;
                None
            }
        };
        while !t.is_char_boundary(i) {
            i += 1;
        }
        if let Some(h) = color {
            out.push(Span { start: start as u32, end: i as u32, color: Some(c(h)), ..Default::default() });
        }
    }
    out
}

/// Alineación con la que se coloca la ventana en la pantalla.
pub const CENTER: Align = Align::Center;

mod icons {
    use rune::Icon;

    macro_rules! strokes {
        ($($n:ident = $d:expr;)*) => { $(pub static $n: Icon = Icon {
            name: stringify!($n),
            view: 24.0,
            body: concat!(
                r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d=""#,
                $d,
                r#""/>"#
            ),
        };)* };
    }
    strokes! {
        TEXT = "M5 7V5h14v2M12 5v14M9 19h6";
        LINK = "M7 17L17 7M9 7h8v8";
        BRACES = "M9 4C6 4 7 8 7 10s-2 2-2 2 2 0 2 2-1 6 2 6M15 4c3 0 2 4 2 6s2 2 2 2-2 0-2 2 1 6-2 6";
        KEY = "M11 13l8-8M16 8l3 3M12 16a4 4 0 1 1-8 0a4 4 0 1 1 8 0";
        CONSOLE = "M5 7l5 5-5 5M13 17h6";
        CLOCK = "M21 12a9 9 0 1 1-18 0a9 9 0 1 1 18 0M12 7v5l3.5 2";
        SUM = "M17 6H7l6 6-6 6h10";
        EQUALS = "M6 9h12M6 15h12";
        FILE = "M14 3H7v18h11V7zM14 3v4h4";
        PIN = "M12 16v5M8 3h8M9 3v6l-3 4h12l-3-4V3";
        TRASH = "M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3";
        SLIDERS = "M4 7h9M17 7h3M15 5v4M4 17h3M11 17h9M9 15v4";
        CLOSE = "M6 6l12 12M18 6L6 18";
        PLUS = "M12 5v14M5 12h14";
    }
}
