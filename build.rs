// Incrusta en nacar.exe su ícono y los datos de versión, para que el archivo descargado,
// el menú Inicio, el buscador y "Agregar o quitar programas" muestren la perla.

use std::{env, fs, path::PathBuf};

include!("src/pearl.rs");

const SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

fn main() {
    println!("cargo:rerun-if-changed=src/pearl.rs");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let ico = out.join("nacar.ico");
    fs::write(&ico, icon_file()).unwrap();

    let v = |k: &str| env::var(k).unwrap();
    let (major, minor, patch) = (v("CARGO_PKG_VERSION_MAJOR"), v("CARGO_PKG_VERSION_MINOR"), v("CARGO_PKG_VERSION_PATCH"));
    let version = v("CARGO_PKG_VERSION");
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{ico}"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Nácar"
      VALUE "FileDescription", "Nácar"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "nacar"
      VALUE "LegalCopyright", "MIT License"
      VALUE "OriginalFilename", "nacar.exe"
      VALUE "ProductName", "Nácar"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        ico = ico.display().to_string().replace('\\', "/"),
    );
    let rc_path = out.join("nacar.rc");
    fs::write(&rc_path, rc).unwrap();
    embed_resource::compile(&rc_path, embed_resource::NONE).manifest_optional().unwrap();
}

/// Un .ico con la perla en cada tamaño que usa Windows, como mapas de bits de 32 bits con alfa.
fn icon_file() -> Vec<u8> {
    let images: Vec<Vec<u8>> = SIZES.iter().map(|&s| bitmap(s)).collect();
    let mut f = Vec::new();
    f.extend_from_slice(&[0, 0, 1, 0]);
    f.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * SIZES.len() as u32;
    for (&s, img) in SIZES.iter().zip(&images) {
        let b = if s >= 256 { 0 } else { s as u8 };
        f.extend_from_slice(&[b, b, 0, 0]);
        f.extend_from_slice(&1u16.to_le_bytes());
        f.extend_from_slice(&32u16.to_le_bytes());
        f.extend_from_slice(&(img.len() as u32).to_le_bytes());
        f.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in images {
        f.extend_from_slice(&img);
    }
    f
}

fn bitmap(side: u32) -> Vec<u8> {
    let rgba = pearl_rgba(side);
    let mask_row = side.div_ceil(32) * 4;
    let mut b = Vec::new();
    for v in [40u32, side, side * 2] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    for v in [0u32, side * side * 4 + mask_row * side, 0, 0, 0, 0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    // Las filas van de abajo arriba y en BGRA.
    for y in (0..side).rev() {
        for x in 0..side {
            let i = ((y * side + x) * 4) as usize;
            b.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    // La máscara AND queda en cero: la transparencia la da el canal alfa.
    b.resize(b.len() + (mask_row * side) as usize, 0);
    b
}
