# Nácar

[English](README.md) · **Español**

Historial del portapapeles para Windows que sabe qué copiaste y te deja pegarlo en otra forma. Nativa en Rust, con [Rune](https://github.com/anomalyco/rune) y un shader propio: sin navegador, Electron ni Tauri.

![Nácar mostrando un enlace con sus formas de pegado](docs/img/es/link.png)

## Lo principal

- **Sabe qué copiaste.** Colores, enlaces, JSON, JWT, comandos curl, fechas y marcas de tiempo, listas de números y texto: cada uno tiene su propia vista.
- **Lo pega en otra forma.** JSON como TypeScript, Zod o Pydantic. Un color como RGB, HSL, OKLCH o variable CSS. Un enlace sin rastreadores o en Markdown. Un curl como `fetch` o `httpx`. Números como suma, promedio o lista JSON.
- **Lee el texto de las imágenes.** Copia una captura y aparece la forma **Texto**, lista para pegar; el buscador también la encuentra. Usa el lector que trae Windows, así que la imagen no sale de tu PC.
- **Rápida y liviana.** Abre en unos 40 ms. Oculta no dibuja nada ni usa CPU.
- **Privada por defecto.** El historial vive en memoria salvo que le pidas guardarlo, y lo que se guarda va cifrado con tu cuenta de Windows. Las claves de API y los tokens se olvidan solos a los pocos minutos, las apps que elijas se ignoran, y lo que un gestor de contraseñas marca como privado no se guarda nunca.
- **No estorba.** Se arrastra a cualquier lugar y se vuelve a abrir ahí.
- **Habla tu idioma.** Español o inglés, según el idioma de Windows.

![JSON pegado como modelos de Pydantic](docs/img/es/types.png)

## Instalar

Funciona en Windows 11 de 64 bits; no está probada en Windows 10. Descarga `nacar.exe` de la [última versión](https://github.com/Fdiazg/nacar/releases/latest) y ábrelo. El archivo no está firmado, así que SmartScreen puede avisar la primera vez: elige **Más información** y luego **Ejecutar de todas formas**.

Después no hace falta volver aquí: una vez al día Nácar revisa si hay una versión nueva y la ofrece al pie de la lista. **Actualizar** la baja, la comprueba con la huella SHA-256 del release y se vuelve a abrir en la versión nueva. Para mirar en el momento, usa **Buscar actualización** en la configuración o en el menú de la bandeja.

Para compilarla desde el código:

```powershell
.\scripts\fetch-rune.ps1   # una vez: clona Rune en la revisión fijada, en .deps/rune
cargo build --release
.\target\release\nacar.exe
```

La versión de Rust está fijada en `rust-toolchain.toml`, y `rustup` la instala en la primera compilación.

La primera vez que abres `nacar.exe`, Nácar se instala para tu usuario, sin permisos de administrador. Se copia a `%LOCALAPPDATA%\Programs\Nacar`, aparece en el menú Inicio y en Configuración > Aplicaciones, y arranca con Windows. Desde ahí, la carpeta de compilación se puede borrar. Para quitarla, usa **Desinstalar** en Configuración > Aplicaciones o en el menú de la bandeja: también borra el historial guardado, las copias fijas y los ajustes.

## Uso

`Win + V` o `Ctrl + Alt + V` la abre, y pega en la ventana donde estabas. Mientras Nácar está abierta, intercepta `Win + V` con un gancho de teclado. No cambia los ajustes de Windows, y al salir vuelve el historial de siempre. El botón de ajustes junto al buscador, `Ctrl + ,` o **Configuración…** en el menú de la bandeja abren la configuración: `Win + V`, el inicio con Windows, el aviso de versiones nuevas, guardar el historial al cerrar, cuándo olvidar claves y tokens, y qué apps ignorar. El menú de la bandeja también devuelve la ventana al centro.

| Tecla | Hace |
| --- | --- |
| `↑` `↓` | Elige qué copia |
| `←` `→` | Elige en qué forma |
| `Enter` | Pega en la ventana donde estabas |
| `Ctrl + Enter` | Suma la forma a la cola de pegado, o la quita. `Ctrl + clic` en una fila hace lo mismo |
| `Ctrl + C` | Deja la forma copiada, sin pegar |
| `Re Pág` `Av Pág` | Salta por la lista, o recorre la configuración |
| `Tab` | Amplía o achica el panel |
| `Ctrl + P` | Fija la copia arriba, o la suelta |
| `Supr` | La borra del historial (con el buscador vacío) |
| `Ctrl + 1` … `Ctrl + 9` | Pega esa fila al tiro; las nueve primeras muestran su número |
| `Ctrl + ,` | Abre o cierra la configuración |
| `Esc` | Vacía la cola, o cierra |

La fila elegida, o la que está bajo el puntero, también tiene botones para fijar y borrar. **Vaciar historial**, al final de la lista, borra todo lo que no está fijo y pregunta antes.

**Cola de pegado.** Marca varias copias en orden, como un correo y una clave, y aprieta `Enter`: la primera se pega al tiro y cada `Ctrl + V` pega la siguiente. La cola se acaba cuando no queda nada, si copias otra cosa, si abres Nácar o tras dos minutos sin pegar.

![Dos copias en la cola de pegado](docs/img/es/queue.png)

Escribir filtra. Una cuenta como `12990*1.19` muestra el resultado.

![El panel ampliado](docs/img/es/expanded.png)

![Texto leído de una captura](docs/img/es/image.png)

![La configuración](docs/img/es/settings.png)

## Privacidad

De fábrica, el historial se pierde al salir, salvo las copias fijas. Esas se guardan en `%LOCALAPPDATA%\Nacar\pinned.bin`, cifradas con DPAPI de Windows, así que solo tu cuenta en este PC puede leerlas. Si activas **Guardar el historial al cerrar**, el resto va a `history.bin`, al lado y cifrado igual, por 1, 7 o 30 días o para siempre; quedan fuera las imágenes y lo que parezca una clave o un token. Al apagarlo se borra el archivo. `settings.txt` guarda la configuración y el lugar de la ventana. El texto de las imágenes se lee en este PC y queda solo en memoria. El gancho de teclado solo reacciona a `Win + V`; otro reacciona a `Ctrl + V`, solo mientras queda algo en la cola de pegado. Ninguno registra nada.

Lo único que sale a la red es la revisión de versiones, una vez al día o cuando aprietas **Buscar actualización**: le pide a GitHub la ficha pública del último release y no manda nada tuyo ni de lo que copiaste. La diaria se apaga con **Avisar versiones nuevas**.

Para probar el otro idioma, define `NACAR_LANG` como `es` o `en` antes de abrirla.

## Desarrollo

```powershell
cargo test
cargo clippy
.\scripts\screenshots.ps1   # genera docs/img con datos de muestra (solo en la versión de desarrollo)
```

| Ruta | Qué hace |
| --- | --- |
| `src/forms.rs`, `src/typegen.rs` | Reconocen el texto y generan sus formas |
| `src/history.rs` | Historial, selección y estado de la ventana |
| `src/platform.rs` | Windows: portapapeles, pegado, `Win + V`, ajustes |
| `src/store.rs` | Guardado cifrado de las copias fijas |
| `src/install.rs` | Instalación y desinstalación por usuario |
| `src/i18n.rs` | Textos en español e inglés |
| `src/view.rs` | La interfaz |
| `src/material.rs`, `src/material.wgsl` | El shader del material |

## Licencia

[MIT](LICENSE). Las fuentes incluidas y Rune tienen sus propias licencias; ver [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
