<p align="center">
  <img src="../packaging/windows/txtlens-icon-1024.png" width="128" alt="Icône TxtLens">
</p>

<h1 align="center">TxtLens</h1>

<p align="center"><b>Aussi simple que le Bloc-notes — mais les fichiers énormes s'ouvrent instantanément, et restent cherchables et modifiables.</b></p>

<p align="center">
  <a href="../README.md">English</a> |
  <a href="./README.zh-CN.md">简体中文</a> |
  <a href="./README.zh-TW.md">繁體中文</a> |
  <a href="./README.ja.md">日本語</a> |
  <a href="./README.ko.md">한국어</a> |
  <a href="./README.es.md">Español</a> |
  <b>Français</b> |
  <a href="./README.de.md">Deutsch</a> |
  <a href="./README.pt.md">Português</a> |
  <a href="./README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml"><img src="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="Licence MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey.svg" alt="Plateformes : Windows | macOS | Linux">
  <img src="https://img.shields.io/badge/Rust-stable-orange.svg" alt="Rust stable">
</p>

## Téléchargement

| Plateforme | Téléchargement |
|---|---|
| **Windows** (installeur par utilisateur, sans droits administrateur) | **[TxtLens-Setup-0.5.6.exe](https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.5.6.exe)** |
| Toutes plateformes / autres versions | [GitHub Releases](https://github.com/w0520yb-cyber/txtlens/releases) |

> L'installeur Windows n'est pas encore signé, SmartScreen peut donc avertir
> au premier lancement : choisissez **Informations complémentaires →
> Exécuter quand même**. Les versions macOS ne sont pas encore notarisées ;
> faites un clic droit sur l'app et choisissez **Ouvrir** la première fois.

## Pourquoi TxtLens ?

Le Bloc-notes de Windows se fige sur un journal de plusieurs centaines de
mégaoctets. Les visionneuses par segments ouvrent le fichier, mais le
découpent en morceaux pénibles à lire et impossibles à modifier comme un
seul document. Les éditeurs complets chargent tout le fichier en mémoire et
rampent.

TxtLens garde la segmentation invisible. Le fichier est mappé en mémoire
(mmap), pas chargé ; seules les lignes visibles sont dessinées ; l'édition
passe par une piece table. Vous obtenez un document unique, continu et
modifiable — qu'il fasse 2 Ko ou 2 Go.

## Fonctionnalités

- **Fichiers énormes instantanés** — `mmap` + index de lignes épars (un
  point de contrôle toutes les 1024 lignes). Pas de boîte de dialogue
  « mode d'ouverture », pas de verrou lecture seule.
- **Défilement virtuel** — seules les lignes visibles sont composées et
  dessinées, le défilement d'un journal d'un million de lignes reste fluide.
- **Entièrement modifiable** — édition piece table, annuler/rétablir,
  sélection et presse-papiers, composition IME CJK, enregistrement atomique
  (fichier temporaire + renommage ; sous Windows le mappage est libéré avant).
- **Respectueux des encodages** — détecte UTF-8, UTF-16LE/BE et GB18030
  (GBK inclus) et enregistre dans l'encodage d'origine sans transcodage.
  « Enregistrer sous » peut aussi convertir en UTF-8, GB18030 ou UTF-16LE.
  Conçu pour les fichiers texte chinois que d'autres éditeurs abîment.
- **Recherche rapide** — fenêtre `Ctrl+F`, recherche en arrière-plan au
  niveau octet avec progression et annulation, surlignage des occurrences
  et navigation k/N.
- **Multi-onglets** — ouvrir un fichier ajoute un onglet au lieu de remplacer
  le fichier courant ; déduplication du même fichier, point « non
  enregistré », confirmation de fermeture, `Ctrl+W` / `Ctrl+Tab` /
  `Ctrl+1..9`, nouvel onglet vide avec « enregistrer sous ».
- **Coloration syntaxique** — SQL, JSON, XML, YAML, Rust et Python :
  mots-clés, chaînes, nombres et commentaires colorés (lignes visibles
  uniquement).
- **Markdown : édition / partagé / aperçu** — les fichiers `.md` s'ouvrent
  en aperçu rendu automatiquement, avec un sélecteur de mode dans la barre
  d'onglets : édition, partagé (aperçu en direct, défilement synchronisé)
  ou aperçu (`Ctrl+Shift+V` fait défiler les modes) : titres, listes,
  citations, blocs de code, tableaux et liens. Les fichiers énormes restent
  en mode édition.
- **Interface épurée inspirée d'Apple** — séparateurs fins, onglets capsule,
  dialogues en carte, mode sombre suivant le système, page d'état vide avec
  accès Ouvrir / Nouveau. Pas de données de démo, pas de désordre.
- **Intégration Windows** — s'enregistre dans « Ouvrir avec » pour 25
  extensions texte sans voler vos programmes par défaut ; vérification de
  mise à jour intégrée qui affiche la version et les notes et télécharge
  l'installeur (jamais d'installation silencieuse).
- **Multiplateforme** — une seule base de code Rust : Windows est la
  version officielle GPUI, macOS a une version GPUI expérimentale, Linux
  utilise pour l'instant la version egui.

Non-objectifs assumés : extensions, arborescence de
projet, centre de réglages, synchronisation cloud. La simplicité est le but.

## Performances

Mesuré avec les scripts de benchmark fournis (build release, cache chaud,
VM Linux, 2026-12-24 ; méthode et tableau complet dans
[docs/BENCHMARKS.md](../docs/BENCHMARKS.md)) :

| Échantillon | Opération | Médiane |
|---|---|---:|
| Journal UTF-8 de 200 Mio, 1 969 942 lignes | Ouverture + index de lignes (`info`) | **89,7 ms** |
| Journal UTF-8 de 200 Mio | Recherche plein texte de `ERROR` | **77,3 ms** |

Reproduisez-le vous-même :

```bash
python3 scripts/gen_big_log.py --size-mb 200 --out samples/big.log
python3 scripts/bench.py samples/big.log
```

`gen_big_log.py` génère en flux un journal reproductible (UTF-8/GBK, lignes
ERROR, lignes chinoises, lignes très longues) ; `bench.py` chronomètre les
commandes CLI `info` et `search`.

## Captures d'écran

![TxtLens — huge log with find popup](../docs/assets/screenshot-log.png)

![TxtLens — Markdown preview](../docs/assets/screenshot-markdown.png)

![TxtLens — empty state](../docs/assets/screenshot-empty.png)

## Raccourcis clavier

| Raccourci | Action |
|---|---|
| `Ctrl+O` | Ouvrir un fichier |
| `Ctrl+N` | Nouvel onglet |
| `Ctrl+S` | Enregistrer |
| `Ctrl+W` | Fermer l'onglet |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Onglet suivant / précédent |
| `Ctrl+1..9` | Aller à un onglet |
| `Ctrl+F` | Rechercher (Entrée = suivant, Shift+Entrée = précédent, Échap = fermer) |
| `Ctrl+Z` / `Ctrl+Y` | Annuler / rétablir |
| `Ctrl+A` / `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Tout sélectionner / copier / couper / coller |
| `Ctrl+Shift+V` | Basculer l'aperçu Markdown |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom avant / arrière / réinitialiser |

Sous macOS, utilisez `Cmd` au lieu de `Ctrl`.

## Compiler depuis les sources

Rust stable requis :

```bash
cargo build --release -p txtlens-app
cargo test --workspace
```

Les builds Linux demandent les bibliothèques système habituelles
d'eframe/winit et OpenSSL (la vérification de mise à jour utilise le TLS
natif du système) ; voir [docs/PACKAGING.md](../docs/PACKAGING.md).
L'installeur Windows est construit avec Inno Setup 6 depuis
`packaging/windows/txtlens.iss`.

## Architecture

```
crates/
  txtlens-core/   # document mmap, détection d'encodage, index épars,
                  # édition piece table, recherche par octets — zéro code plateforme
  txtlens-app/    # GUI egui/eframe : défilement virtuel, onglets, recherche,
                  # aperçu Markdown, vérification de mise à jour
```

Le crate central ne lit jamais un gros fichier entier dans un `String`/`Vec` ;
les positions sont des décalages en octets dans l'encodage d'origine. Les
différences de plateforme (polices, dialogues, packaging, associations de
fichiers, correspondance Ctrl/Cmd) vivent dans la fine couche applicative.

## Feuille de route

- [ ] Migrer le rendu vers GPUI (texte natif DirectWrite/CoreText) pour des
      polices plus nettes — prototype déjà validé
- [ ] Fichiers récents sur la page d'état vide
- [ ] Persistance des réglages (thème, taille de police, numéros de ligne)
- [ ] Rendu par segments pour les lignes uniques de millions de caractères
- [ ] Installeur Windows signé / builds macOS notarisés

## Contribuer

Issues et pull requests bienvenues. Gardez le périmètre serré — TxtLens est
un bloc-notes, pas un IDE — et lancez `cargo test --workspace`,
`cargo clippy --workspace -- -D warnings` et `cargo fmt --all` avant de
soumettre. Les chiffres de benchmark doivent indiquer la machine,
l'échantillon et l'état du cache, selon
[docs/BENCHMARKS.md](../docs/BENCHMARKS.md).

## Licence

[MIT](../LICENSE) © TxtLens Contributors
