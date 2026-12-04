#!/usr/bin/env python3
"""Genera el icono de SharkViewer (assets/icons/sharkviewer.svg, .png y .ico).

Comparte el sistema de los iconos de la suite (cuadro redondeado azul abisal con borde de
color, colores de la marca Marea Nocturna) con un dibujo propio: una pantalla en Espuma
con una fila de dientes arriba y otra abajo, la boca de un tiburón, y en medio el
triángulo de reproducir en Bioluz. Arriba a la derecha, el punto Carmesí de «en vivo».
El borde es Lavanda.

Uso: python3 tools/icono/generar_icono.py   (necesita Pillow)
"""

import pathlib

from PIL import Image, ImageDraw

RAIZ = pathlib.Path(__file__).resolve().parents[2]
DESTINO = RAIZ / "assets" / "icons"

ABISAL = "#0A1030"
BIOLUZ = "#6FE3F0"
ESPUMA = "#C9E6F2"
LAVANDA = "#BDB0E6"
CARMESI = "#E0445E"  # Carmesí aclarado: sobre el abisal, el de la marca apenas se ve

# Todo en un lienzo de 256 × 256.
PANTALLA = (44, 58, 212, 198)  # izquierda, arriba, derecha, abajo
PANTALLA_RADIO, PANTALLA_TRAZO = 18, 10
DIENTES = 6
DIENTE_ALTO = 29
# Los dientes nacen en el borde interior del marco, entre las curvas de las esquinas.
DIENTES_X = (56, 200)
REPRODUCIR = [(112, 108), (112, 148), (146, 128)]
PUNTO = (192, 48, 10)  # x, y, radio


def dientes():
    """Triángulos de los dientes: los de arriba apuntan abajo y los de abajo arriba."""
    izquierda, derecha = DIENTES_X
    ancho = (derecha - izquierda) / DIENTES
    arriba = PANTALLA[1] + PANTALLA_TRAZO / 2
    abajo = PANTALLA[3] - PANTALLA_TRAZO / 2
    triangulos = []
    for i in range(DIENTES):
        x0, x1 = izquierda + i * ancho, izquierda + (i + 1) * ancho
        medio = (x0 + x1) / 2
        triangulos.append([(x0, arriba), (x1, arriba), (medio, arriba + DIENTE_ALTO)])
        triangulos.append([(x0, abajo), (x1, abajo), (medio, abajo - DIENTE_ALTO)])
    return triangulos


def svg():
    def ruta(puntos):
        return "M" + " L".join(f"{x:g} {y:g}" for x, y in puntos) + " Z"

    izq, arr, der, aba = PANTALLA
    medio = PANTALLA_TRAZO / 2
    filas = "\n".join(f'  <path d="{ruta(t)}" fill="{ESPUMA}"/>' for t in dientes())
    x, y, r = PUNTO
    return f"""<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">
  <rect x="8" y="8" width="240" height="240" rx="56" fill="{ABISAL}" stroke="{LAVANDA}" stroke-width="10"/>
  <rect x="{izq + medio:g}" y="{arr + medio:g}" width="{der - izq - PANTALLA_TRAZO:g}" height="{aba - arr - PANTALLA_TRAZO:g}"
        rx="{PANTALLA_RADIO - medio:g}" fill="none" stroke="{ESPUMA}" stroke-width="{PANTALLA_TRAZO}"/>
{filas}
  <path d="{ruta(REPRODUCIR)}" fill="{BIOLUZ}"/>
  <circle cx="{x}" cy="{y}" r="{r}" fill="{CARMESI}"/>
</svg>
"""


def dibujar(lado=1024, tam=256):
    """El icono a `tam` px (se dibuja a `lado` y se reduce: bordes suaves)."""
    k = lado / 256
    imagen = Image.new("RGBA", (lado, lado), (0, 0, 0, 0))
    d = ImageDraw.Draw(imagen)
    d.rounded_rectangle([8 * k, 8 * k, 248 * k, 248 * k], radius=56 * k, fill=ABISAL,
                        outline=LAVANDA, width=round(10 * k))
    izq, arr, der, aba = PANTALLA
    d.rounded_rectangle([izq * k, arr * k, der * k, aba * k], radius=PANTALLA_RADIO * k,
                        outline=ESPUMA, width=round(PANTALLA_TRAZO * k))
    for triangulo in dientes():
        d.polygon([(x * k, y * k) for x, y in triangulo], fill=ESPUMA)
    d.polygon([(x * k, y * k) for x, y in REPRODUCIR], fill=BIOLUZ)
    x, y, r = PUNTO
    d.ellipse([(x - r) * k, (y - r) * k, (x + r) * k, (y + r) * k], fill=CARMESI)
    return imagen.resize((tam, tam), Image.LANCZOS)


def main():
    DESTINO.mkdir(parents=True, exist_ok=True)
    (DESTINO / "sharkviewer.svg").write_text(svg(), encoding="utf-8")
    imagen = dibujar()
    imagen.save(DESTINO / "sharkviewer.png")
    imagen.save(DESTINO / "sharkviewer.ico", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)])
    print(DESTINO / "sharkviewer.ico")


if __name__ == "__main__":
    main()
