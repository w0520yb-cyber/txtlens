<p align="center">
  <img src="../packaging/windows/txtlens-icon-1024.png" width="128" alt="Icono de TxtLens">
</p>

<h1 align="center">TxtLens</h1>

<p align="center"><b>Tan simple como el Bloc de notas, pero los archivos enormes se abren al instante y se pueden buscar y editar.</b></p>

<p align="center">
  <a href="../README.md">English</a> |
  <a href="./README.zh-CN.md">简体中文</a> |
  <a href="./README.zh-TW.md">繁體中文</a> |
  <a href="./README.ja.md">日本語</a> |
  <a href="./README.ko.md">한국어</a> |
  <b>Español</b> |
  <a href="./README.fr.md">Français</a> |
  <a href="./README.de.md">Deutsch</a> |
  <a href="./README.pt.md">Português</a> |
  <a href="./README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml"><img src="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="Licencia MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey.svg" alt="Plataformas: Windows | macOS | Linux">
  <img src="https://img.shields.io/badge/Rust-stable-orange.svg" alt="Rust stable">
</p>

## Descarga

| Plataforma | Descarga |
|---|---|
| **Windows** (instalador por usuario, sin permisos de administrador) | **[TxtLens-Setup-0.5.6.exe](https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.5.6.exe)** |
| Todas las plataformas / otras versiones | [GitHub Releases](https://github.com/w0520yb-cyber/txtlens/releases) |

> El instalador de Windows aún no está firmado, así que SmartScreen puede
> avisar la primera vez: elige **Más información → Ejecutar de todas formas**.
> Las compilaciones de macOS aún no están notarizadas; haz clic derecho en
> la app y elige **Abrir** la primera vez.

## ¿Por qué TxtLens?

El Bloc de notas de Windows se congela con un registro de varios cientos de
megabytes. Los visores por segmentos abren el archivo, pero lo trocean en
pedazos incómodos de leer e imposibles de editar como un solo documento. Los
editores completos cargan todo el archivo en memoria y se arrastran.

TxtLens mantiene la segmentación invisible. El archivo se mapea en memoria
(mmap), no se carga; solo se dibujan las líneas visibles; la edición usa una
piece table. Obtienes un único documento continuo y editable, tenga 2 KB o
2 GB.

## Características

- **Archivos enormes al instante** — `mmap` + un índice de líneas disperso
  (un punto de control cada 1024 líneas). Sin diálogo de "modo de apertura"
  ni bloqueo de solo lectura.
- **Desplazamiento virtual** — solo se componen y dibujan las líneas
  visibles, así que recorrer un registro de un millón de líneas es fluido.
- **Totalmente editable** — edición con piece table, deshacer/rehacer,
  selección y portapapeles, composición IME para CJK, guardado atómico
  (archivo temporal + renombrado; en Windows el mapeo se libera antes).
- **Consciente de la codificación** — detecta UTF-8, UTF-16LE/BE y GB18030
  (incluido GBK) y guarda en la codificación original sin transcodificar.
  "Guardar como" también puede convertir a UTF-8, GB18030 o UTF-16LE.
  Pensado para archivos de texto en chino que otros editores destrozan.
- **Búsqueda rápida** — ventana emergente con `Ctrl+F`, búsqueda en segundo
  plano a nivel de byte con progreso y cancelación, resaltado de
  coincidencias y navegación k/N.
- **Pestañas múltiples** — abrir un archivo añade una pestaña en lugar de
  reemplazar la actual; deduplicación del mismo archivo, punto de cambios
  sin guardar, confirmación al cerrar, `Ctrl+W` / `Ctrl+Tab` /
  `Ctrl+1..9`, pestaña nueva vacía con "guardar como".
- **Resaltado de sintaxis** — SQL, JSON, XML, YAML, Rust y Python con
  colores para palabras clave, cadenas, números y comentarios (solo las
  líneas visibles).
- **Markdown: edición / dividido / vista previa** — los archivos `.md` se
  abren renderizados automáticamente, con un selector de modo en la barra
  de pestañas: edición, dividido (vista previa en vivo con desplazamiento
  sincronizado) o vista previa (`Ctrl+Shift+V` alterna entre modos):
  títulos, listas, citas, bloques de código, tablas y enlaces. Los archivos
  enormes se quedan en modo edición.
- **Interfaz limpia estilo Apple** — separadores finos, pestañas en cápsula,
  diálogos en tarjeta, modo oscuro que sigue al sistema y una página de
  estado vacío con accesos de Abrir / Nuevo. Sin datos de demostración ni
  desorden.
- **Integración con Windows** — se registra en "Abrir con" para 25
  extensiones de texto sin robar tus programas predeterminados; comprobación
  de actualizaciones dentro de la app que muestra la versión y las notas y
  descarga el instalador (nunca instala en silencio).
- **Multiplataforma** — una sola base de código Rust: Windows es la
  versión oficial con GPUI, macOS tiene una versión experimental con GPUI
  y Linux usa por ahora la versión egui.

No-objetivos deliberados: complementos, árboles de
proyecto, centros de configuración, sincronización en la nube. La simplicidad
es el objetivo.

## Rendimiento

Medido con los scripts de referencia incluidos (compilación release, caché
caliente, VM Linux, 2026-12-24; método y tabla completa en
[docs/BENCHMARKS.md](../docs/BENCHMARKS.md)):

| Muestra | Operación | Mediana |
|---|---|---:|
| Registro UTF-8 de 200 MiB, 1.969.942 líneas | Abrir + construir índice de líneas (`info`) | **89,7 ms** |
| Registro UTF-8 de 200 MiB | Búsqueda de texto completo de `ERROR` | **77,3 ms** |

Reprodúcelo tú mismo:

```bash
python3 scripts/gen_big_log.py --size-mb 200 --out samples/big.log
python3 scripts/bench.py samples/big.log
```

`gen_big_log.py` genera en flujo una muestra de registro reproducible
(UTF-8/GBK, líneas ERROR, líneas en chino, líneas extralargas); `bench.py`
cronometra los comandos CLI `info` y `search`.

## Capturas

![TxtLens — huge log with find popup](../docs/assets/screenshot-log.png)

![TxtLens — Markdown preview](../docs/assets/screenshot-markdown.png)

![TxtLens — empty state](../docs/assets/screenshot-empty.png)

## Atajos de teclado

| Atajo | Acción |
|---|---|
| `Ctrl+O` | Abrir archivo |
| `Ctrl+N` | Pestaña nueva |
| `Ctrl+S` | Guardar |
| `Ctrl+W` | Cerrar pestaña |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Pestaña siguiente / anterior |
| `Ctrl+1..9` | Saltar a una pestaña |
| `Ctrl+F` | Buscar (Enter = siguiente, Shift+Enter = anterior, Esc = cerrar) |
| `Ctrl+Z` / `Ctrl+Y` | Deshacer / rehacer |
| `Ctrl+A` / `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Seleccionar todo / copiar / cortar / pegar |
| `Ctrl+Shift+V` | Alternar vista previa Markdown |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Acercar / alejar / restablecer |

En macOS usa `Cmd` en lugar de `Ctrl`.

## Compilar desde el código fuente

Requiere Rust stable:

```bash
cargo build --release -p txtlens-app
cargo test --workspace
```

Las compilaciones de Linux necesitan las bibliotecas del sistema habituales
de eframe/winit y OpenSSL (la comprobación de actualizaciones usa el TLS
nativo del sistema); consulta [docs/PACKAGING.md](../docs/PACKAGING.md). El
instalador de Windows se construye con Inno Setup 6 desde
`packaging/windows/txtlens.iss`.

## Arquitectura

```
crates/
  txtlens-core/   # documento mmap, detección de codificación, índice disperso,
                  # edición piece table, búsqueda por bytes — cero código de plataforma
  txtlens-app/    # GUI egui/eframe: desplazamiento virtual, pestañas, búsqueda,
                  # vista previa Markdown, comprobación de actualizaciones
```

El crate central nunca lee un archivo grande entero a un `String`/`Vec`; las
posiciones son desplazamientos en bytes en la codificación original. Las
diferencias de plataforma (fuentes, diálogos, empaquetado, asociaciones de
archivo, correspondencia Ctrl/Cmd) viven en la fina capa de la app.

## Hoja de ruta

- [ ] Migrar el renderizado a GPUI (texto nativo DirectWrite/CoreText) para
      fuentes más nítidas — prototipo ya validado
- [ ] Archivos recientes en la página de estado vacío
- [ ] Persistir ajustes (tema, tamaño de fuente, números de línea)
- [ ] Renderizado por segmentos para líneas únicas de millones de caracteres
- [ ] Instalador de Windows firmado / compilaciones de macOS notarizadas

## Contribuir

Se agradecen issues y pull requests. Mantén el alcance ajustado: TxtLens es
un bloc de notas, no un IDE. Ejecuta `cargo test --workspace`,
`cargo clippy --workspace -- -D warnings` y `cargo fmt --all` antes de
enviar. Las cifras de rendimiento deben venir con la máquina, la muestra y
el estado de la caché, según [docs/BENCHMARKS.md](../docs/BENCHMARKS.md).

## Licencia

[MIT](../LICENSE) © TxtLens Contributors
