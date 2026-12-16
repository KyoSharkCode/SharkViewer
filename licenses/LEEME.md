# Licencias de los componentes de SharkViewer

SharkViewer usa estas bibliotecas de otros autores. Se reparten junto al programa en esta
carpeta (`licenses/`), con el texto de cada licencia.

SharkViewer es software libre y gratuito bajo la licencia GPL 3.0 (`GPL-3.0.txt`; el
archivo `LICENSE` del repositorio). Su código está en
<https://github.com/KyoSharkCode/SharkViewer>. © 2026 KyoSumiVT.

**Marca:** el nombre «SharkViewer», el logotipo y el icono (`assets/icons/`) no están
cubiertos por la GPL. Una versión modificada que se reparta debe llevar otro nombre y otro
icono. Ver `MARCA.md` en el repositorio.

| Componente | Para qué | Licencia | Texto | Código |
|---|---|---|---|---|
| FFmpeg 9.0.2 (compilación «full shared» de Gyan Doshi; incluye x264, x265, dav1d y otras) | Grabar video y audio | GPL 3.0 (por x264/x265) | `FFmpeg.txt`, `GPL-3.0.txt` | <https://ffmpeg.org/download.html>, <https://github.com/GyanD/codexffmpeg/releases/tag/9.0.2> |
| egui, eframe y egui-wgpu 0.37 | Interfaz | MIT o Apache 2.0 | — | <https://github.com/emilk/egui> |
| wgpu 30 | Dibujo por la GPU (Direct3D 12) | MIT o Apache 2.0 | — | <https://github.com/gfx-rs/wgpu> |
| winit 0.30 | Ventana | Apache 2.0 | — | <https://github.com/rust-windowing/winit> |
| cpal 0.18 | Audio (WASAPI) | Apache 2.0 | — | <https://github.com/RustAudio/cpal> |
| windows 0.62 | Captura (Media Foundation) y Windows | MIT o Apache 2.0 | — | <https://github.com/microsoft/windows-rs> |
| ffmpeg-sys-next 9.1 | Enlace con FFmpeg | WTFPL | — | <https://github.com/zmwangx/rust-ffmpeg-sys> |
| Otras bibliotecas de Rust (`Cargo.lock`) | Varias | MIT, Apache 2.0, Zlib y otras compatibles con la GPL 3.0 | `crates-rust.html` | <https://crates.io> |

## Notas

- **FFmpeg** va como bibliotecas dinámicas (`avcodec`, `avformat`, `avutil` y
  `swresample`, `*.dll`), las mismas que usa SharkCut. La compilación incluye componentes
  GPL, así que el conjunto se reparte bajo la GPL 3.0. Ver «Código fuente de FFmpeg» más
  abajo.
- Las bibliotecas de Rust se compilan dentro de `SharkViewer.exe`. La lista completa, con
  el texto de cada licencia, se genera al compilar cada versión: `crates-rust.html`.

## Código fuente de FFmpeg

La compilación de FFmpeg que va con SharkViewer en Windows es la «full shared» 9.0.2 de
Gyan Doshi (<https://www.gyan.dev/ffmpeg/builds/>), la misma que SharkCut. Su configuración
completa (todas las bibliotecas que incluye) está en el `README.txt` de esa compilación.

**Junto a cada versión de SharkViewer en GitHub Releases** se publica el código fuente de:

| Componente | Versión | Archivo en la versión | Origen |
|---|---|---|---|
| FFmpeg | 9.0.2 (commit `946fcce07b`) | `ffmpeg-9.0.2.tar.xz` | <https://ffmpeg.org/releases/> |
| x264 | r3223 (commit `0480cb05`) | `x264-0480cb05.tar.gz` | <https://code.videolan.org/videolan/x264> |

El resto de bibliotecas de la compilación (x265, dav1d, libvpx, libaom, etc.) tienen su
código en sus proyectos de origen. x265 es la versión `4.3+45` (commit `116b875`); su
repositorio oficial es <https://bitbucket.org/multicoreware/x265_git>.

Si necesitas el código de algún componente de una versión concreta de SharkViewer, pídelo
en <https://github.com/KyoSharkCode/SharkViewer/issues>.
