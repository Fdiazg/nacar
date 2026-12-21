//! Idioma de la interfaz: español o inglés, según `NACAR_LANG` o el idioma de Windows.
//! Sin catálogos ni librerías: cada texto lleva sus dos versiones donde se usa.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Es,
    En,
}

#[cfg(not(test))]
pub fn lang() -> Lang {
    static LANG: std::sync::OnceLock<Lang> = std::sync::OnceLock::new();
    *LANG.get_or_init(detect)
}

/// En los tests el idioma es español, que es en el que están escritas las afirmaciones, salvo
/// que el hilo pida otro con `with_lang`. Es por hilo: los tests en paralelo no se pisan.
#[cfg(test)]
pub fn lang() -> Lang {
    FORCED.with(std::cell::Cell::get).unwrap_or(Lang::Es)
}

#[cfg(test)]
thread_local! {
    static FORCED: std::cell::Cell<Option<Lang>> = const { std::cell::Cell::new(None) };
}

/// Ejecuta `f` con el idioma forzado en este hilo.
#[cfg(test)]
pub fn with_lang<R>(l: Lang, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Lang>);
    impl Drop for Restore {
        fn drop(&mut self) {
            FORCED.with(|c| c.set(self.0));
        }
    }
    let _restore = Restore(FORCED.with(|c| c.replace(Some(l))));
    f()
}

/// El texto en el idioma activo.
pub fn tr(es: &'static str, en: &'static str) -> &'static str {
    match lang() {
        Lang::Es => es,
        Lang::En => en,
    }
}

#[cfg(not(test))]
fn detect() -> Lang {
    from_env(std::env::var("NACAR_LANG").ok().as_deref()).unwrap_or_else(system)
}

fn from_env(v: Option<&str>) -> Option<Lang> {
    match v?.trim().to_lowercase().get(..2)? {
        "es" => Some(Lang::Es),
        "en" => Some(Lang::En),
        _ => None,
    }
}

#[cfg(all(windows, not(test)))]
fn system() -> Lang {
    // SAFETY: no recibe punteros ni tiene precondiciones.
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    from_language_id(id)
}

#[cfg(all(not(windows), not(test)))]
fn system() -> Lang {
    Lang::En
}

/// El idioma primario son los 10 bits bajos del identificador: 0x0A es el español.
#[cfg_attr(not(windows), allow(dead_code))]
fn from_language_id(id: u16) -> Lang {
    if id & 0x3ff == 0x0a { Lang::Es } else { Lang::En }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_language_ids() {
        // es-CL, es-ES, es-MX, en-US, pt-BR, fr-FR
        for (id, l) in [(0x340a, Lang::Es), (0x0c0a, Lang::Es), (0x080a, Lang::Es), (0x0409, Lang::En), (0x0416, Lang::En), (0x040c, Lang::En)] {
            assert_eq!(from_language_id(id), l, "{id:#x}");
        }
    }

    #[test]
    fn environment_variable_values() {
        assert_eq!(from_env(Some("EN")), Some(Lang::En));
        assert_eq!(from_env(Some(" es-CL ")), Some(Lang::Es));
        assert_eq!(from_env(Some("fr")), None);
        assert_eq!(from_env(None), None);
    }

    #[test]
    fn forcing_applies_only_inside_and_restores() {
        assert_eq!(tr("hola", "hello"), "hola");
        with_lang(Lang::En, || assert_eq!(tr("hola", "hello"), "hello"));
        assert_eq!(lang(), Lang::Es);
    }
}
