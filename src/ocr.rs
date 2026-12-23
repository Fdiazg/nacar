//! Texto dentro de una imagen, con el lector que trae Windows (`Windows.Media.Ocr`). Trabaja en
//! este PC, sin red, con los idiomas instalados en la cuenta del usuario.

use image::{GrayImage, Luma, RgbaImage, imageops};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

/// La letra de pantalla es chica para el lector: a tamaño real se salta pedazos y al triple los
/// lee. Se amplía hasta tres veces, sin pasar de este lado para que no demore.
const ENLARGED_SIDE: f64 = 4000.0;

/// Lee el texto de un PNG, una línea por renglón. Nada si no hay texto o si Windows no tiene un
/// lector para los idiomas del usuario. Tarda: se llama fuera del hilo de la ventana.
pub fn read(png: &[u8]) -> Option<String> {
    let image = image::load_from_memory(png).ok()?.into_rgba8();
    let lines = recognize(prepare(&image)).ok()?;
    let text = lines.join("\n");
    let text = text.trim();
    // Un dibujo o una foto a veces dejan una marca suelta que no es texto.
    (text.chars().filter(|c| c.is_alphanumeric()).count() >= 2).then(|| text.to_owned())
}

/// Lo transparente pasa a blanco, y los colores a gris: con letra de color sobre fondo oscuro el
/// lector pierde palabras. El tamaño queda dentro de lo que acepta.
fn prepare(image: &RgbaImage) -> GrayImage {
    let (w, h) = image.dimensions();
    let gray = GrayImage::from_fn(w, h, |x, y| {
        let [r, g, b, a] = image.get_pixel(x, y).0.map(u32::from);
        let luma = (r * 299 + g * 587 + b * 114) / 1000;
        Luma([((luma * a + 255 * (255 - a)) / 255) as u8])
    });
    let max = OcrEngine::MaxImageDimension().unwrap_or(2600);
    let side = f64::from(w.max(h));
    let scale = (ENLARGED_SIDE / side).clamp(1.0, 3.0).min(f64::from(max) / side);
    if scale == 1.0 {
        return gray;
    }
    let fit = |n: u32| ((f64::from(n) * scale) as u32).clamp(1, max);
    imageops::resize(&gray, fit(w), fit(h), imageops::FilterType::Triangle)
}

/// El lector en español también lee inglés, pero el inglés cambia las tildes y la eñe por otras
/// letras: si está instalado se prefiere el español, y si no, el del idioma del usuario.
fn engine() -> windows::core::Result<OcrEngine> {
    for l in OcrEngine::AvailableRecognizerLanguages()? {
        if l.LanguageTag()?.to_string().starts_with("es") {
            return OcrEngine::TryCreateFromLanguage(&l);
        }
    }
    OcrEngine::TryCreateFromUserProfileLanguages()
}

fn recognize(image: GrayImage) -> windows::core::Result<Vec<String>> {
    let (w, h) = image.dimensions();
    let writer = DataWriter::new()?;
    writer.WriteBytes(image.as_raw())?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Gray8, w as i32, h as i32)?;
    let result = engine()?.RecognizeAsync(&bitmap)?.join()?;
    result.Lines()?.into_iter().map(|l| Ok(l.Text()?.to_string())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Usa el lector de este Windows, que en un servidor de compilación puede no estar:
    /// `cargo test -- --ignored reads`.
    #[test]
    #[ignore]
    fn reads_small_screen_text_and_ignores_blank_images() {
        let text = read(include_bytes!("../docs/img/sample-error.png")).unwrap();
        for place in ["src/users.ts:42:17", "src/orders.ts:88:5", "src/index.ts:8:3"] {
            assert!(text.contains(place), "{text}");
        }
        let mut blank = Vec::new();
        let image = RgbaImage::from_pixel(300, 200, image::Rgba([70, 130, 180, 255]));
        image.write_to(&mut std::io::Cursor::new(&mut blank), image::ImageFormat::Png).unwrap();
        assert_eq!(read(&blank), None);
    }

    #[test]
    fn small_images_grow_and_transparency_turns_white() {
        let small = prepare(&RgbaImage::new(100, 40));
        assert_eq!(small.dimensions(), (300, 120));
        assert_eq!(small.get_pixel(5, 5).0, [255]);
        assert_eq!(prepare(&RgbaImage::new(5000, 10)).dimensions(), (5000, 10));
    }
}
