# SharkViewer

Para ver y jugar en Windows lo que entra por una capturadora o una cámara, sin abrir otros
programas ni ventanas de proyección. Eliges el dispositivo una vez y SharkViewer lo
recuerda: al abrirlo vuelve directo a la imagen, con su sonido, en la pantalla y el tamaño
donde lo dejaste. Gratuita y de código abierto, escrita en Rust (sin navegador embebido).

**[Descargar SharkViewer](https://kyosharkcode.github.io/SharkViewer/)** ·
[Todas las versiones](https://github.com/KyoSharkCode/SharkViewer/releases) ·
[Reportar un error o proponer una idea](https://github.com/KyoSharkCode/SharkViewer/issues)

## Qué hace

- **El mínimo retraso.** La imagen llega del dispositivo tal cual la manda (sin convertirla
  en el procesador) y la tarjeta gráfica la pasa a color y la muestra en el siguiente
  fotograma. Si llega una imagen nueva antes de mostrar la anterior, la anterior se
  descarta: nunca se acumula retraso.
- **Se acuerda de todo.** Dispositivo, resolución y fps, entrada y salida de audio,
  volumen, pantalla completa y posición de la ventana.
- **Se reconecta sola.** Si desconectas la capturadora o otro programa la está usando,
  espera y vuelve a conectarse en cuanto puede. Si la conectas en otro puerto USB, la
  reconoce por su nombre.
- **Sonido sincronizado.** Busca sola la entrada de audio que va con tu capturadora y la
  manda a tus altavoces o auriculares con la cola más corta posible. Si los relojes de los
  dos dispositivos se separan, corrige la diferencia cambiando la velocidad una fracción
  que no se oye, en vez de cortar el sonido.
- **Graba.** Con **R** (o el botón rojo) guarda lo que ves y oyes en MKV (H.264 y AAC),
  con el codificador de la tarjeta gráfica si lo hay y, si no, con el procesador. La
  pantalla nunca espera a la grabación. Si el equipo se apaga a mitad, lo grabado hasta
  entonces se conserva. Las grabaciones van a `Videos\SharkViewer` (se cambia en los
  ajustes).
- **Sin monitoreo, si quieres.** La salida de audio «Sin monitoreo» graba el sonido sin
  reproducirlo, para quien ya oye la consola por otro camino, como un mezclador de audio.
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
(las que funcionan sin programas propios, por USB: capturadoras HDMI, webcams…). Descarga
`SharkViewer-X.Y.Z-Setup.exe` y ejecútalo; no pide permisos de administrador. Si Windows
avisa («Windows protegió tu PC»), pulsa **Más información → Ejecutar de todas formas**: aún
no tiene firma digital.

SharkViewer no se conecta a internet, así que no busca versiones nuevas por su cuenta: si la
instalas con [SharkTools](https://kyosharkcode.github.io/SharkTools/), SharkTools la
mantiene al día.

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
inteligencia artificial, con la ayuda de Zoe (Claude, de Anthropic). Así nació SharkTools,
una familia de apps creadas con cariño para que crear sea más fácil, más rápido y más
divertido.

Cada app se puede descargar por separado o todas juntas en la suite SharkTools. El código es
abierto: puedes revisarlo y, si algo falla, contármelo en un *issue*. Si quieres saludarme,
me encuentras en directo como KyoSumiVT. ¡Bienvenid@ a la manada! 💙

## Privacidad

No recoge datos ni se conecta a internet: no hay cuentas, publicidad ni telemetría. La
imagen y el sonido de tu capturadora solo van a tu pantalla, a tus altavoces y, si grabas,
a la carpeta que elijas. Sus ajustes se guardan en `%APPDATA%\KyoSumiVT\SharkViewer`. Todos los
detalles, en la [política de privacidad](PRIVACIDAD.md).

¿Has encontrado un error o tienes una idea? Mira cómo contarlo en
[CONTRIBUTING.md](CONTRIBUTING.md).

## Desarrollo

- Cómo está hecha, cómo preparar el PC para compilarla e instrucciones para las sesiones
  de desarrollo: [CLAUDE.md](CLAUDE.md)
- Firma del código: [docs/FIRMA.md](docs/FIRMA.md)
- No se aceptan contribuciones de código, pero los reportes y las ideas ayudan muchísimo:
  ver [CONTRIBUTING.md](CONTRIBUTING.md).

```bash
cargo test
```

```bash
cargo run
```

- `SHARKVIEWER_DEMO=1` añade un patrón de prueba a la lista de dispositivos, para probar
  sin capturadora (fuera de Windows siempre está).
- La página de descarga está en `web/` y se publica sola en GitHub Pages al cambiarla en
  `main`.
- El icono se genera con `python3 tools/icono/generar_icono.py` (necesita Pillow).

### Publicar una versión

1. Sube la versión en `Cargo.toml` y escribe `docs/novedades/X.Y.Z.md`.
2. Crea la etiqueta `vX.Y.Z`. La integración continua compila, crea el instalador y el
   `.zip` y publica la versión en GitHub Releases, con el código fuente de los componentes
   que lo exigen.

## Licencia

SharkViewer es software libre bajo la licencia GPL 3.0 (ver [LICENSE](LICENSE)). El nombre
«SharkViewer», el logotipo y el icono **no** están cubiertos por la GPL: ver
[MARCA.md](MARCA.md). Los componentes de otros autores y dónde está su código fuente, en
[licenses/LEEME.md](licenses/LEEME.md).
