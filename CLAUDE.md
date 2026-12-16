# SharkViewer

Muestra en Windows la imagen de una capturadora o una cámara con el menor retraso
posible, recuerda cómo y graba. Parte de la familia de apps Shark de KyoSumiVT. Gratuita y
libre (GPL 3.0).

Las reglas comunes de la familia están en las skills **sharktools-familia** y
**sharktools-diseno**: mandan sobre este archivo. Si algo de aquí las contradice, se
corrige aquí.

## Decisiones propias de esta app
- **No se actualiza sola** (excepción al §2 de sharktools-familia, decidida por Kyo el
  16/12/2026): SharkViewer nunca se conecta a internet; la mantiene al día SharkTools. La
  web, el README y `PRIVACIDAD.md` lo dicen.
- El hardware se describe en términos generales («capturadoras que Windows reconoce como
  cámara»), sin marcas, en los textos públicos y en la interfaz.

## Stack
- Rust (edición 2021), interfaz con egui/eframe sobre wgpu (Direct3D 12 en Windows, en
  modo *mailbox* con la sincronización vertical). Un único `SharkViewer.exe` más las DLL de
  FFmpeg con las que graba.
- Captura con Media Foundation (crate `windows`); sonido con WASAPI a través de `cpal`;
  grabación con FFmpeg a través de `ffmpeg-sys-next`.
- Pruebas: `cargo test`. El núcleo se prueba sin ventana, sin dispositivo y sin internet;
  una prueba graba un MKV real con FFmpeg y lo comprueba con `ffprobe` si está instalado.

## Arquitectura (src/)
- El núcleo no dibuja:
  - `capture/`: el hilo de captura (`mod.rs`), Media Foundation (`mf.rs`, solo Windows) y
    un patrón de prueba en movimiento (`demo.rs`, fuera de Windows o con
    `SHARKVIEWER_DEMO=1`). Se reconecta sola y encuentra el dispositivo por su nombre si
    cambia de puerto.
  - `video.rs`: los modos (tamaño, fps, formato de píxeles), cuáles mostrar y cuál elegir.
  - `frame.rs`: `FrameSlot`, donde el hilo de captura deja la imagen más nueva (las
    anteriores se descartan, nunca se encolan) y la grabación toma su copia.
  - `audio/`: dispositivos y sesión (`mod.rs`) y la cola adaptativa entre la captura y la
    salida (`bridge.rs`): sigue el tamaño de bloque de cada lado y corrige la deriva de
    reloj estirando un bloque un 0,2 % como mucho, nunca cortando el sonido.
  - `record/`: el hilo de grabación (`mod.rs`: tiempos, repetir la última imagen sin
    señal, sonido continuo) y el codificador de FFmpeg (`encoder.rs`: MKV, H.264 con el
    primer codificador de la tarjeta gráfica que abre o el procesador, AAC).
  - `settings.rs` (`ajustes.txt`, clave=valor), `i18n.rs`.
- La ventana:
  - `main.rs`: una sola copia, configuración de wgpu (Direct3D 12 primero), abrir la
    ventana.
  - `app.rs`: la imagen, la barra, el panel de ajustes (con «Acerca de» al final), los
    atajos y la grabación.
  - `render.rs`: NV12/YUY2/BGRX a color en la GPU y escalado a la ventana.
  - `theme.rs`, `widgets.rs` e `icons.rs`: tema «Marea Profunda», los componentes de
    SharkCut y los trazados de su `Trazos.qml` (con los mismos nombres). Copiados de
    SharkTools y SharkCut: mantenerlos al día con ellos.
  - `shell.rs`: lo propio de Windows (una sola copia, elegir carpeta, abrir una carpeta).

## Datos
- Ajustes en `%APPDATA%\KyoSumiVT\SharkViewer\ajustes.txt`. La 0.1.0 los guardaba en
  `%APPDATA%\SharkViewer`: `settings::move_old_folder` los mueve al arrancar, antes de
  leerlos (si la carpeta nueva ya existe, solo copia `ajustes.txt` cuando allí no hay uno:
  nunca se pierden ni se pisan).
- Grabaciones en la carpeta elegida en los ajustes (por defecto `Videos\SharkViewer`).

## Compilar en Windows
FFmpeg es la misma compilación que la de SharkCut, la «full shared» 9.0.2 de Gyan Doshi
(<https://github.com/GyanD/codexffmpeg/releases/tag/9.0.2>; su SHA-256 está en
`.github/workflows/build.yml`). Descomprímela, apunta `FFMPEG_DIR` a su carpeta (la que
tiene `bin`, `include` y `lib`), añade su `bin` al `PATH` y define `LIBCLANG_PATH` (el `bin`
de LLVM) y `BINDGEN_EXTRA_CLANG_ARGS=-D__SCE__`, como hace la integración continua (lo
último evita que bindgen se encuentre intrínsecas que no sabe traducir y que trae
`windows.h`). En Linux: `libavcodec-dev`, `libavformat-dev`, `libavutil-dev`,
`libclang-dev` y `libasound2-dev`.

## Reparto y web
- `installer/SharkViewer.iss` (Inno Setup, por usuario, español e inglés; el `AppId` no
  cambia nunca). El acceso directo va en la carpeta «SharkApps» del menú Inicio.
- `.github/workflows/build.yml`: pruebas en Linux y Windows; con una etiqueta `vX.Y.Z`
  igual a la de `Cargo.toml`, publica la versión con su instalador, su `.zip`, las
  novedades de `docs/novedades/X.Y.Z.md` y el código fuente de FFmpeg y x264 (lo exige la
  GPL). `cargo about` genera `licenses/crates-rust.html` (`about.toml`,
  `tools/licencias/crates.hbs`). La firma con SignPath está preparada y desactivada
  (`docs/FIRMA.md`).
- `web/` (marca Marea Nocturna) se publica con `.github/workflows/pages.yml`.
  `web/privacidad.html` repite `PRIVACIDAD.md`: cambiar los dos a la vez.
- La entrada del catálogo vive en el repositorio de SharkTools y no se toca desde aquí.

## Reglas
- Textos de la interfaz siempre en los dos idiomas: `tr("…", "…")` o `trf`. Los
  comentarios del código, en inglés (los antiguos en español se quedan; lo nuevo o
  reescrito, en inglés).
- Ko-fi nunca en la app ni en el README; solo en la página de descarga.
- No se nombran programas de terceros en textos públicos ni en la interfaz: se describe el
  comportamiento. Las dependencias se acreditan en `licenses/`.
- Los tests no usan internet.

## Comandos
- cargo test
- cargo clippy --all-targets
- cargo run (fuera de Windows, el único dispositivo es el patrón de prueba)
