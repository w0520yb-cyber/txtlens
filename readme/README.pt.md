<p align="center">
  <img src="../packaging/windows/txtlens-icon-1024.png" width="128" alt="Ícone do TxtLens">
</p>

<h1 align="center">TxtLens</h1>

<p align="center"><b>Tão simples quanto o Bloco de Notas — mas arquivos enormes abrem na hora e continuam pesquisáveis e editáveis.</b></p>

<p align="center">
  <a href="../README.md">English</a> |
  <a href="./README.zh-CN.md">简体中文</a> |
  <a href="./README.zh-TW.md">繁體中文</a> |
  <a href="./README.ja.md">日本語</a> |
  <a href="./README.ko.md">한국어</a> |
  <a href="./README.es.md">Español</a> |
  <a href="./README.fr.md">Français</a> |
  <a href="./README.de.md">Deutsch</a> |
  <b>Português</b> |
  <a href="./README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml"><img src="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="Licença MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey.svg" alt="Plataformas: Windows | macOS | Linux">
  <img src="https://img.shields.io/badge/Rust-stable-orange.svg" alt="Rust stable">
</p>

## Download

| Plataforma | Download |
|---|---|
| **Windows** (instalador por usuário, sem administrador) | **[TxtLens-Setup-0.5.5.exe](https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.5.5.exe)** |
| Todas as plataformas / outras versões | [GitHub Releases](https://github.com/w0520yb-cyber/txtlens/releases) |

> O instalador do Windows ainda não é assinado, então o SmartScreen pode
> avisar na primeira execução — escolha **Mais informações → Executar assim
> mesmo**. As builds do macOS ainda não são notarizadas; clique com o botão
> direito no app e escolha **Abrir** na primeira vez.

## Por que o TxtLens?

O Bloco de Notas do Windows congela com um log de várias centenas de
megabytes. Visualizadores por segmentos abrem o arquivo, mas o picam em
pedaços difíceis de ler e impossíveis de editar como um único documento.
Editores completos carregam o arquivo inteiro na memória e se arrastam.

O TxtLens mantém a segmentação invisível. O arquivo é mapeado em memória
(mmap), não carregado; só as linhas visíveis são desenhadas; a edição usa
uma piece table. Você ganha um único documento contínuo e editável — tenha
ele 2 KB ou 2 GB.

## Recursos

- **Arquivos enormes na hora** — `mmap` + índice de linhas esparso (um ponto
  de verificação a cada 1024 linhas). Sem diálogo de "modo de abertura", sem
  trava somente leitura.
- **Rolagem virtual** — só as linhas visíveis são compostas e desenhadas,
  então rolar um log de um milhão de linhas continua suave.
- **Totalmente editável** — edição com piece table, desfazer/refazer,
  seleção e área de transferência, composição IME para CJK, salvamento
  atômico (arquivo temporário + renomear; no Windows o mapeamento é liberado
  antes).
- **Consciente da codificação** — detecta UTF-8, UTF-16LE/BE e GB18030
  (incluindo GBK) e salva na codificação original sem transcodificar;
  "salvar como" também converte para UTF-8, GB18030 ou UTF-16LE. Feito
  para arquivos de texto em chinês que outros editores estragam.
- **Busca rápida** — popup com `Ctrl+F`, busca em segundo plano em nível de
  byte com progresso e cancelamento, destaque de ocorrências e navegação
  k/N.
- **Várias abas** — abrir um arquivo adiciona uma aba em vez de substituir a
  atual; deduplicação do mesmo arquivo, ponto de não salvo, confirmação ao
  fechar, `Ctrl+W` / `Ctrl+Tab` / `Ctrl+1..9`, nova aba vazia com "salvar
  como".
- **Destaque de sintaxe** — SQL, JSON, XML, YAML, Rust e Python com cores
  para palavras-chave, strings, números e comentários (só linhas visíveis).
- **Markdown: edição / dividido / pré-visualização** — arquivos `.md`
  abrem renderizados automaticamente, com seletor de modo na barra de abas:
  edição, dividido (pré-visualização ao vivo com rolagem sincronizada) ou
  pré-visualização (`Ctrl+Shift+V` alterna entre os modos): títulos, listas,
  citações, blocos de código, tabelas e links. Arquivos enormes ficam no
  modo de edição.
- **Interface limpa estilo Apple** — separadores finos, abas em cápsula,
  diálogos em cartão, modo escuro seguindo o sistema e uma página de estado
  vazio com acessos Abrir / Novo. Sem dados de demonstração, sem bagunça.
- **Integração com o Windows** — registra-se em "Abrir com" para 25
  extensões de texto sem roubar seus programas padrão; verificação de
  atualizações no app que mostra a versão e as notas e baixa o instalador
  (nunca instala em silêncio).
- **Multiplataforma** — uma única base de código Rust: Windows é a versão
  oficial GPUI, macOS tem uma versão GPUI experimental e Linux usa por
  enquanto a versão egui.

Não-objetivos deliberados: plugins, árvore de projeto,
central de configurações, sincronização na nuvem. A simplicidade é o ponto.

## Desempenho

Medido com os scripts de benchmark incluídos (build release, cache quente,
VM Linux, 2026-12-24; método e tabela completa em
[docs/BENCHMARKS.md](../docs/BENCHMARKS.md)):

| Amostra | Operação | Mediana |
|---|---|---:|
| Log UTF-8 de 200 MiB, 1.969.942 linhas | Abrir + construir índice de linhas (`info`) | **89,7 ms** |
| Log UTF-8 de 200 MiB | Busca de texto completo por `ERROR` | **77,3 ms** |

Reproduza você mesmo:

```bash
python3 scripts/gen_big_log.py --size-mb 200 --out samples/big.log
python3 scripts/bench.py samples/big.log
```

`gen_big_log.py` gera em fluxo uma amostra de log reproduzível (UTF-8/GBK,
linhas ERROR, linhas em chinês, linhas extralongas); `bench.py` cronometra
os comandos CLI `info` e `search`.

## Capturas de tela

![TxtLens — huge log with find popup](../docs/assets/screenshot-log.png)

![TxtLens — Markdown preview](../docs/assets/screenshot-markdown.png)

![TxtLens — empty state](../docs/assets/screenshot-empty.png)

## Atalhos de teclado

| Atalho | Ação |
|---|---|
| `Ctrl+O` | Abrir arquivo |
| `Ctrl+N` | Nova aba |
| `Ctrl+S` | Salvar |
| `Ctrl+W` | Fechar aba |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Próxima / aba anterior |
| `Ctrl+1..9` | Ir para uma aba |
| `Ctrl+F` | Buscar (Enter = próximo, Shift+Enter = anterior, Esc = fechar) |
| `Ctrl+Z` / `Ctrl+Y` | Desfazer / refazer |
| `Ctrl+A` / `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Selecionar tudo / copiar / recortar / colar |
| `Ctrl+Shift+V` | Alternar pré-visualização Markdown |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Ampliar / reduzir / redefinir |

No macOS, use `Cmd` em vez de `Ctrl`.

## Compilar a partir do código-fonte

Requer Rust stable:

```bash
cargo build --release -p txtlens-app
cargo test --workspace
```

Builds Linux precisam das bibliotecas de sistema habituais do eframe/winit e
do OpenSSL (a verificação de atualizações usa o TLS nativo do sistema);
veja [docs/PACKAGING.md](../docs/PACKAGING.md). O instalador do Windows é
construído com Inno Setup 6 a partir de `packaging/windows/txtlens.iss`.

## Arquitetura

```
crates/
  txtlens-core/   # documento mmap, detecção de codificação, índice esparso,
                  # edição piece table, busca por bytes — zero código de plataforma
  txtlens-app/    # GUI egui/eframe: rolagem virtual, abas, busca,
                  # pré-visualização Markdown, verificação de atualizações
```

O crate central nunca lê um arquivo grande inteiro para um `String`/`Vec`;
as posições são deslocamentos em bytes na codificação original. As diferenças
de plataforma (fontes, diálogos, empacotamento, associações de arquivo,
correspondência Ctrl/Cmd) vivem na fina camada do app.

## Roteiro

- [ ] Migrar a renderização para GPUI (texto nativo DirectWrite/CoreText)
      para fontes mais nítidas — protótipo já validado
- [ ] Arquivos recentes na página de estado vazio
- [ ] Persistir configurações (tema, tamanho da fonte, números de linha)
- [ ] Renderização por segmentos para linhas únicas de milhões de caracteres
- [ ] Instalador Windows assinado / builds macOS notarizadas

## Contribuir

Issues e pull requests são bem-vindos. Mantenha o escopo enxuto — o TxtLens
é um bloco de notas, não uma IDE — e execute `cargo test --workspace`,
`cargo clippy --workspace -- -D warnings` e `cargo fmt --all` antes de
enviar. Números de benchmark devem vir com a máquina, a amostra e o estado
do cache, conforme [docs/BENCHMARKS.md](../docs/BENCHMARKS.md).

## Licença

[MIT](../LICENSE) © TxtLens Contributors
