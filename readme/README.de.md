<p align="center">
  <img src="../packaging/windows/txtlens-icon-1024.png" width="128" alt="TxtLens-Symbol">
</p>

<h1 align="center">TxtLens</h1>

<p align="center"><b>So einfach wie der Editor — aber riesige Dateien öffnen sofort und bleiben durchsuch- und bearbeitbar.</b></p>

<p align="center">
  <a href="../README.md">English</a> |
  <a href="./README.zh-CN.md">简体中文</a> |
  <a href="./README.zh-TW.md">繁體中文</a> |
  <a href="./README.ja.md">日本語</a> |
  <a href="./README.ko.md">한국어</a> |
  <a href="./README.es.md">Español</a> |
  <a href="./README.fr.md">Français</a> |
  <b>Deutsch</b> |
  <a href="./README.pt.md">Português</a> |
  <a href="./README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml"><img src="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT-Lizenz"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey.svg" alt="Plattformen: Windows | macOS | Linux">
  <img src="https://img.shields.io/badge/Rust-stable-orange.svg" alt="Rust stable">
</p>

## Download

| Plattform | Download |
|---|---|
| **Windows** (Installer pro Benutzer, keine Adminrechte nötig) | **[TxtLens-Setup-0.5.5.exe](https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.5.5.exe)** |
| Alle Plattformen / andere Versionen | [GitHub Releases](https://github.com/w0520yb-cyber/txtlens/releases) |

> Der Windows-Installer ist noch nicht code-signiert, daher kann SmartScreen
> beim ersten Start warnen — wählen Sie **Weitere Informationen → Trotzdem
> ausführen**. macOS-Builds sind noch nicht notarisiert; klicken Sie beim
> ersten Mal mit der rechten Maustaste auf die App und wählen Sie **Öffnen**.

## Warum TxtLens?

Der Windows-Editor friert bei einem Log mit mehreren hundert Megabyte
komplett ein. Segment-Viewer öffnen die Datei, zerhacken sie aber in Stücke,
die mühsam zu lesen und als ein Dokument gar nicht zu bearbeiten sind.
Ausgewachsene Editoren laden die ganze Datei in den Speicher und kriechen.

TxtLens hält die Segmentierung unsichtbar. Die Datei wird per mmap
eingeblendet, nicht geladen; nur die sichtbaren Zeilen werden gezeichnet;
Bearbeitung läuft über eine Piece Table. Sie bekommen ein einziges,
durchgehendes, bearbeitbares Dokument — ob 2 KB oder 2 GB.

## Funktionen

- **Riesige Dateien sofort offen** — `mmap` + dünner Zeilenindex (ein
  Kontrollpunkt alle 1024 Zeilen). Kein „Öffnungsmodus“-Dialog, keine
  Nur-Lesen-Sperre.
- **Virtuelles Scrollen** — nur sichtbare Zeilen werden gesetzt und
  gezeichnet, so bleibt das Scrollen durch ein Log mit einer Million Zeilen
  flüssig.
- **Voll bearbeitbar** — Piece-Table-Bearbeitung, Rückgängig/Wiederholen,
  Auswahl und Zwischenablage, CJK-IME-Komposition, atomares Speichern
  (temporäre Datei + Umbenennen; unter Windows wird das Mapping vorher
  gelöst).
- **Kodierungsbewusst** — erkennt UTF-8, UTF-16LE/BE und GB18030 (inkl. GBK)
  automatisch und speichert in der ursprünglichen Kodierung ohne
  Transkodierung; „Speichern unter“ kann auch nach UTF-8, GB18030 oder
  UTF-16LE konvertieren. Gebaut für chinesische Textdateien, die andere
  Editoren verstümmeln.
- **Schnelle Suche** — `Ctrl+F`-Popup, Byte-Suche im Hintergrund mit
  Fortschritt und Abbruch, Treffer-Hervorhebung und k/N-Navigation.
- **Mehrere Tabs** — eine Datei zu öffnen fügt einen Tab hinzu, statt den
  aktuellen zu ersetzen; Deduplizierung derselben Datei, Punkt für
  ungespeicherte Änderungen, Schließen-Bestätigung, `Ctrl+W` / `Ctrl+Tab` /
  `Ctrl+1..9`, neuer leerer Tab mit „Speichern unter“.
- **Syntaxhervorhebung** — SQL, JSON, XML, YAML, Rust und Python mit
  Farben für Schlüsselwörter, Zeichenketten, Zahlen und Kommentare (nur
  sichtbare Zeilen).
- **Markdown: Bearbeiten / Geteilt / Vorschau** — `.md`-Dateien öffnen
  automatisch als gerenderte Vorschau, mit Modusumschalter in der Tab-Leiste:
  Bearbeiten, Geteilt (Live-Vorschau mit synchronem Scrollen) oder Vorschau
  (`Ctrl+Shift+V` wechselt durch die Modi): Überschriften, Listen, Zitate,
  Codeblöcke, Tabellen und Links. Übergroße Dateien bleiben im
  Bearbeitungsmodus.
- **Klare UI im Apple-Stil** — feine Trennlinien, Kapsel-Tabs, Karten-Dialoge,
  Dunkelmodus folgt dem System, freundliche Leerzustandsseite mit
  Öffnen/Neu-Einstiegen. Keine Demodaten, kein Durcheinander.
- **Windows-Integration** — trägt sich für 25 Text-Erweiterungen in „Öffnen
  mit“ ein, ohne Ihre Standardprogramme zu stehlen; Update-Prüfung in der
  App zeigt Version und Versionshinweise und lädt den Installer herunter
  (installiert nie still).
- **Plattformübergreifend** — eine Rust-Codebasis: Windows ist die
  offizielle GPUI-Version, macOS hat eine experimentelle GPUI-Version,
  Linux nutzt derzeit die egui-Version.

Bewusste Nicht-Ziele: Plugins, Projektbaum,
Einstellungszentrale, Cloud-Sync. Einfachheit ist der Zweck.

## Leistung

Gemessen mit den mitgelieferten Benchmark-Skripten (Release-Build, warmer
Cache, Linux-VM, 2026-12-24; Methode und vollständige Tabelle in
[docs/BENCHMARKS.md](../docs/BENCHMARKS.md)):

| Probe | Operation | Median |
|---|---|---:|
| 200-MiB-UTF-8-Log, 1.969.942 Zeilen | Öffnen + Zeilenindex aufbauen (`info`) | **89,7 ms** |
| 200-MiB-UTF-8-Log | Volltextsuche nach `ERROR` | **77,3 ms** |

Selbst nachvollziehen:

```bash
python3 scripts/gen_big_log.py --size-mb 200 --out samples/big.log
python3 scripts/bench.py samples/big.log
```

`gen_big_log.py` erzeugt als Stream eine reproduzierbare Log-Probe
(UTF-8/GBK, ERROR-Zeilen, chinesische Zeilen, extralange Zeilen);
`bench.py` misst die CLI-Befehle `info` und `search`.

## Screenshots

![TxtLens — huge log with find popup](../docs/assets/screenshot-log.png)

![TxtLens — Markdown preview](../docs/assets/screenshot-markdown.png)

![TxtLens — empty state](../docs/assets/screenshot-empty.png)

## Tastaturkürzel

| Kürzel | Aktion |
|---|---|
| `Ctrl+O` | Datei öffnen |
| `Ctrl+N` | Neuer Tab |
| `Ctrl+S` | Speichern |
| `Ctrl+W` | Tab schließen |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Nächster / vorheriger Tab |
| `Ctrl+1..9` | Zu Tab springen |
| `Ctrl+F` | Suchen (Enter = nächster, Shift+Enter = vorheriger, Esc = schließen) |
| `Ctrl+Z` / `Ctrl+Y` | Rückgängig / Wiederholen |
| `Ctrl+A` / `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Alles auswählen / Kopieren / Ausschneiden / Einfügen |
| `Ctrl+Shift+V` | Markdown-Vorschau umschalten |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Vergrößern / Verkleinern / Zurücksetzen |

Unter macOS `Cmd` statt `Ctrl` verwenden.

## Aus dem Quellcode bauen

Rust stable erforderlich:

```bash
cargo build --release -p txtlens-app
cargo test --workspace
```

Linux-Builds brauchen die üblichen eframe/winit-Systembibliotheken und
OpenSSL (die Update-Prüfung nutzt das native TLS des Systems); siehe
[docs/PACKAGING.md](../docs/PACKAGING.md). Der Windows-Installer wird mit
Inno Setup 6 aus `packaging/windows/txtlens.iss` gebaut.

## Architektur

```
crates/
  txtlens-core/   # mmap-Dokument, Kodierungserkennung, dünner Zeilenindex,
                  # Piece-Table-Bearbeitung, Byte-Suche — null Plattformcode
  txtlens-app/    # egui/eframe-GUI: virtuelles Scrollen, Tabs, Such-Popup,
                  # Markdown-Vorschau, Update-Prüfung
```

Die Kern-Crate liest eine große Datei niemals ganz in ein `String`/`Vec`;
Positionen sind Byte-Offsets in der ursprünglichen Kodierung.
Plattformunterschiede (Schriften, Dialoge, Paketierung, Dateizuordnungen,
Ctrl/Cmd-Zuordnung) leben in der dünnen App-Schicht.

## Roadmap

- [ ] Rendering auf GPUI migrieren (nativer DirectWrite/CoreText-Text) für
      schärfere Schriften — Prototyp bereits validiert
- [ ] Zuletzt verwendete Dateien auf der Leerzustandsseite
- [ ] Einstellungen persistieren (Design, Schriftgröße, Zeilennummern)
- [ ] Segmentiertes Rendering für einzelne Zeilen mit Millionen von Zeichen
- [ ] Signierter Windows-Installer / notarisierte macOS-Builds

## Mitwirken

Issues und Pull Requests sind willkommen. Halten Sie den Umfang eng —
TxtLens ist ein Notizblock, keine IDE — und führen Sie vor dem Einreichen
`cargo test --workspace`, `cargo clippy --workspace -- -D warnings` und
`cargo fmt --all` aus. Benchmark-Zahlen müssen Maschine, Probe und
Cache-Zustand nennen, siehe [docs/BENCHMARKS.md](../docs/BENCHMARKS.md).

## Lizenz

[MIT](../LICENSE) © TxtLens Contributors
