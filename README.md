# SharkViewer

Para ver y jugar en Windows lo que entra por una capturadora o una cámara, sin abrir OBS ni
lanzar un proyector. Eliges el dispositivo una vez y SharkViewer lo recuerda: al abrirlo
vuelve directo a la imagen, con su sonido, en la pantalla y el tamaño donde lo dejaste.
Gratuita y de código abierto, escrita en Rust (sin navegador embebido: se compila a un único
`SharkViewer.exe`).

**[Descargar SharkViewer](https://kyosharkcode.github.io/SharkViewer/)** ·
[Todas las versiones](https://github.com/KyoSharkCode/SharkViewer/releases) ·
[Reportar un error o proponer una idea](https://github.com/KyoSharkCode/SharkViewer/issues)

## Qué hace

- **Lo mínimo de retraso.** La imagen llega de la capturadora tal cual la manda (NV12, YUY2
  o RGB, sin convertirla en el procesador) y la tarjeta gráfica la pasa a color y la pinta
  en el siguiente fotograma. Si llega una imagen nueva antes de mostrar la anterior, la
  anterior se descarta: nunca se acumula retraso. Con Direct3D 12, cada imagen sale en
  cuanto está lista y sin cortes (modo *mailbox*).
- **Se acuerda de todo.** Dispositivo, resolución y fps, entrada y salida de audio, volumen,
  pantalla completa y posición de la ventana.
- **Se reconecta sola.** Si desconectas la capturadora o otro programa la está usando,
  espera y vuelve a conectarse en cuanto puede. Si la conectas en otro puerto USB, la
  reconoce por su nombre.
- **Sonido sincronizado.** Busca sola la entrada de audio de la capturadora (por ejemplo,
  la de una Elgato 4K S) y la manda a tus altavoces o auriculares con la cola más corta
  que permiten los dos dispositivos. Si sus relojes se separan, corrige la diferencia
  cambiando la velocidad una fracción inaudible, en vez de cortar el sonido, así que el
  audio no se atrasa respecto a la imagen ni suena entrecortado.
- **Graba.** Con **R** (o el botón rojo) guarda lo que ves y oyes en MKV (H.264 y AAC),
  con el codificador de la tarjeta gráfica si lo hay (NVIDIA NVENC, AMD AMF o Intel Quick
  Sync; si no, x264 en el procesador). La pantalla nunca espera a la grabación. Si el
  equipo se apaga a mitad, lo grabado hasta entonces se conserva. Las grabaciones van a
  `Videos\SharkViewer` (se cambia en los ajustes).
- **Sin monitoreo, si quieres.** La salida de audio «Sin monitoreo» graba el sonido sin
  reproducirlo, para quien ya oye la consola por otro camino (por ejemplo, Wave Link).
- **Una interfaz que no estorba.** Con **H** se oculta del todo; el puntero también
  desaparece cuando no lo mueves.
- **En español y en inglés.** Por defecto, el idioma de Windows; se cambia en los ajustes.

### Atajos

| Tecla | Qué hace |
| --- | --- |
| **H** | Mostrar u ocultar la interfaz |
| **F11**, **Alt+Intro** o doble clic | Pantalla completa |
| **Esc** | Salir de pantalla completa |
| **R** | Grabar o detener la grabación |
| **M** | Silenciar o activar el sonido |
| **↑ ↓** | Subir o bajar el volumen |
| **F1** | Lista de atajos |

## Requisitos e instalación

Windows 10 u 11 de 64 bits y una capturadora o cámara que Windows reconozca como cámara
(UVC): Elgato 4K S, HD60 S+, Cam Link, AVerMedia Live Gamer, webcams… Descarga
`SharkViewer-X.Y.Z-Setup.exe` y ejecútalo; no pide permisos de administrador. Si Windows
avisa («Windows protegió tu PC»), pulsa **Más información → Ejecutar de todas formas**: aún
no tiene firma digital.

Si la consola manda la imagen a la capturadora pero SharkViewer muestra «Sin señal», revisa
que la consola esté encendida y el cable HDMI conectado en la entrada (*IN*) de la
capturadora.

## ¿Quién es KyoSumi?

Soy Kyo Sumi, una tiburoncita VTuber 🦈 que hace directos en Twitch y Kick como KyoSumiVT,
además de videos para YouTube y TikTok. En mis streams hay de todo: League of Legends,
Zenless Zone Zero, partidas multijugador con la comunidad y los lanzamientos del momento.

Fuera de cámara creo videojuegos y herramientas. Casi todas mis apps nacieron de algo que yo
misma necesitaba como creadora de contenido y que no encontraba como quería, así que me puse
a hacerlas. No soy desarrolladora: las ideo, las diseño y las pruebo, y están hechas con
inteligencia artificial, con la ayuda de Zoe (Claude, de Anthropic). SharkViewer es parte de
[SharkTools](https://github.com/KyoSharkCode/SharkTools), una familia de apps creadas con
cariño para que crear sea más fácil, más rápido y más divertido.

El código es abierto: puedes revisarlo y, si algo falla, contármelo en un *issue*. Si quieres
saludarme, me encuentras en directo como KyoSumiVT. ¡Bienvenid@ a la manada! 💙

## Apoyar el proyecto

SharkViewer es gratis. Si te sirve, puedes apoyar su desarrollo en
[Ko-fi](https://ko-fi.com/kyosumi).

## Privacidad

No recoge datos ni se conecta a internet: no hay cuentas, publicidad ni telemetría. La imagen
y el sonido de tu capturadora solo van a tu pantalla, a tus altavoces y, si grabas, a la
carpeta que elijas.

## Desarrollo

Hace falta FFmpeg para grabar:

- **Windows:** la misma compilación que SharkCut, la «full shared» 9.0.2 de Gyan Doshi
  (<https://github.com/GyanD/codexffmpeg/releases/tag/9.0.2>). Descomprímela, apunta
  `FFMPEG_DIR` a su carpeta (la que tiene `bin`, `include` y `lib`), añade su `bin` al
  `PATH` y define `LIBCLANG_PATH` (el `bin` de LLVM) y `BINDGEN_EXTRA_CLANG_ARGS=-D__SCE__`,
  como hace la integración continua.
- **Linux:** `libavcodec-dev`, `libavformat-dev`, `libavutil-dev`, `libclang-dev` y
  `libasound2-dev`.

```bash
cargo test
```

```bash
cargo run
```

- `src/` — el núcleo (`capture`, `video`, `frame`, `audio`, `settings`) no dibuja nada y se
  prueba sin ventana; la ventana (egui sobre wgpu) está en `app.rs`, `widgets.rs`, `icons.rs`
  y `theme.rs`, y el dibujado del video en `render.rs`.
- La captura usa Media Foundation (`capture/mf.rs`) y el sonido, WASAPI a través de `cpal`.
- La grabación (`record/`) va en un hilo propio; `record/encoder.rs` es lo único que habla
  con FFmpeg. Los ajustes de los codificadores son los de las exportaciones de SharkCut.
- Cada texto se escribe donde se usa, en los dos idiomas: `tr("Abrir", "Open")` (`i18n.rs`).
- La interfaz copia la de SharkCut: los colores de su `Theme.qml` y sus componentes
  (`Boton`, `BotonIcono`, `Selector`, `Deslizador`, `Chip`); los iconos son los trazos de su
  `Trazos.qml`.
- `SHARKVIEWER_DEMO=1` añade un patrón de prueba a la lista de dispositivos, para probar sin
  capturadora (fuera de Windows siempre está).
- La página de descarga está en `web/` y se publica sola en GitHub Pages al cambiarla en `main`.
- El icono se genera con `python3 tools/icono/generar_icono.py` (necesita Pillow).

### Publicar una versión

1. Sube la versión en `Cargo.toml` y escribe `docs/novedades/X.Y.Z.md`.
2. Crea la etiqueta `vX.Y.Z`. La integración continua compila, crea el instalador y
   publica la versión en GitHub Releases.

## Licencia

SharkViewer es software libre bajo la licencia GPL 3.0 (ver [LICENSE](LICENSE)). El nombre
«SharkViewer», el logotipo y el icono **no** están cubiertos por la GPL: ver
[MARCA.md](MARCA.md). Los componentes de otros autores, como FFmpeg, y dónde está su código
fuente, en [licenses/LEEME.md](licenses/LEEME.md).
