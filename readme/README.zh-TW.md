<p align="center">
  <img src="../packaging/windows/txtlens-icon-1024.png" width="128" alt="TxtLens 圖示">
</p>

<h1 align="center">TxtLens</h1>

<p align="center"><b>像記事本一樣簡單，但大檔案秒開、能搜、能改。</b></p>

<p align="center">
  <a href="../README.md">English</a> |
  <a href="./README.zh-CN.md">简体中文</a> |
  <b>繁體中文</b> |
  <a href="./README.ja.md">日本語</a> |
  <a href="./README.ko.md">한국어</a> |
  <a href="./README.es.md">Español</a> |
  <a href="./README.fr.md">Français</a> |
  <a href="./README.de.md">Deutsch</a> |
  <a href="./README.pt.md">Português</a> |
  <a href="./README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml"><img src="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT License"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey.svg" alt="平台：Windows | macOS | Linux">
  <img src="https://img.shields.io/badge/Rust-stable-orange.svg" alt="Rust stable">
</p>

## 下載

| 平台 | 下載地址 |
|---|---|
| **Windows**（安裝程式，目前使用者安裝，不需系統管理員） | **[TxtLens-Setup-0.5.6.exe](https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.5.6.exe)** |
| 全部平台 / 其他版本 | [GitHub Releases](https://github.com/w0520yb-cyber/txtlens/releases) |

> Windows 安裝程式尚未做程式碼簽署，首次執行 SmartScreen 可能攔截，
> 點**其他資訊 → 仍要執行**即可。macOS 版尚未公證，首次開啟請按右鍵
> 選**打開**。

## 為什麼做 TxtLens？

Windows 記事本打開幾百 MB 的記錄檔會直接當機。分段檢視器打得開，卻把
檔案切成一段一段，看著眼花，也沒辦法當成一篇完整文件來改。功能齊全的
編輯器則把整個檔案讀進記憶體，慢到爬不動。

TxtLens 把分段藏在內部：檔案用 mmap 對應而不是全量載入，只算繪畫面上
看得見的行，編輯走 piece table。無論檔案是 2 KB 還是 2 GB，打開的都
是一篇連續、可編輯的文件。

## 功能

- **大檔案秒開**——mmap + 稀疏行索引（每 1024 行一個檢查點），沒有
  「開啟模式」對話框，也不鎖唯讀。
- **虛擬捲動**——只排版和繪製可見行，百萬行記錄檔捲動依然順暢。
- **真正可編輯**——piece table 編輯、復原/重做、選取與剪貼簿、中文
  IME 組字、原子儲存（暫存檔 + 重新命名，Windows 下先解除對應）。
- **編碼不亂**——自動偵測 UTF-8、UTF-16LE/BE、GB18030（含 GBK），
  以原編碼儲存不轉碼；另存新檔可轉換為 UTF-8、GB18030 或 UTF-16LE。
  專治中文文字檔亂碼。
- **搜尋快**——`Ctrl+F` 彈出視窗、背景位元組層級搜尋（有進度、可
  取消）、命中醒目提示與 k/N 跳轉。
- **多分頁**——開啟檔案新開分頁，不取代目前檔案；同檔案去重、未儲存
  圓點、關閉確認，`Ctrl+W` / `Ctrl+Tab` / `Ctrl+1..9`，可新增空白
  分頁另存新檔。
- **語法醒目提示**——SQL、JSON、XML、YAML、Rust、Python 六種語言
  關鍵字/字串/數字/註解著色（只掃可見行，大檔案不卡）。
- **Markdown 編輯/分割/預覽**——`.md` 檔案自動進入算繪預覽，標籤列
  右上角可切換編輯、分割（即時預覽、捲動同步）、預覽三種模式
  （`Ctrl+Shift+V` 循環切換）：標題、清單、引言、程式碼區塊、表格、
  連結；超大檔案自動停留在編輯模式。
- **Apple 風格介面**——細分隔線、膠囊分頁、卡片對話框、深色跟隨
  系統、空狀態頁有「開啟 / 新增」入口。沒有範例資料，沒有雜物。
- **Windows 整合**——註冊到 25 種文字副檔名的右鍵「開啟方式」，不搶
  預設程式；應用程式內檢查更新，顯示版本號與更新內容並下載安裝程式
  （絕不靜默安裝）。
- **跨平台**——一份 Rust 程式碼：Windows 是 GPUI 正式版，macOS 有
  GPUI 實驗包，Linux 目前是 egui 版。

刻意的非目標：外掛、專案樹、設定中心、雲端同步。簡單
本身就是目的。

## 效能

用倉庫內附基準指令碼實測（release 建置、熱快取、Linux 虛擬機，
2026-12-24；方法與完整表格見 [docs/BENCHMARKS.md](../docs/BENCHMARKS.md)）：

| 樣本 | 操作 | 中位數 |
|---|---|---:|
| 200 MiB UTF-8 記錄檔，1,969,942 行 | 開啟 + 建行索引（`info`） | **89.7 ms** |
| 200 MiB UTF-8 記錄檔 | 全文搜尋 `ERROR` | **77.3 ms** |

自行重現：

```bash
python3 scripts/gen_big_log.py --size-mb 200 --out samples/big.log
python3 scripts/bench.py samples/big.log
```

`gen_big_log.py` 串流產生可重現的記錄樣本（UTF-8/GBK、ERROR 行、中文行、
超長行），`bench.py` 計時 CLI 的 `info` 與 `search`。

## 螢幕截圖

![TxtLens — huge log with find popup](../docs/assets/screenshot-log.png)

![TxtLens — Markdown preview](../docs/assets/screenshot-markdown.png)

![TxtLens — empty state](../docs/assets/screenshot-empty.png)

## 鍵盤快速鍵

| 快速鍵 | 作用 |
|---|---|
| `Ctrl+O` | 開啟檔案 |
| `Ctrl+N` | 新增分頁 |
| `Ctrl+S` | 儲存 |
| `Ctrl+W` | 關閉分頁 |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | 下一個 / 上一個分頁 |
| `Ctrl+1..9` | 跳轉到分頁 |
| `Ctrl+F` | 搜尋（Enter 下一處、Shift+Enter 上一處、Esc 關閉） |
| `Ctrl+Z` / `Ctrl+Y` | 復原 / 重做 |
| `Ctrl+A` / `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | 全選 / 複製 / 剪下 / 貼上 |
| `Ctrl+Shift+V` | 切換 Markdown 預覽 |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | 放大 / 縮小 / 重置字型大小 |

macOS 上把 `Ctrl` 換成 `Cmd`。

## 從原始碼建置

需要 Rust stable：

```bash
cargo build --release -p txtlens-app
cargo test --workspace
```

Linux 建置需要 eframe/winit 的系統函式庫與 OpenSSL（更新檢查用系統原生
TLS），見 [docs/PACKAGING.md](../docs/PACKAGING.md)。Windows 安裝程式用
Inno Setup 6 編譯 `packaging/windows/txtlens.iss`。

## 架構

```
crates/
  txtlens-core/   # mmap 文件、編碼偵測、稀疏行索引、
                  # piece table 編輯、位元組層級搜尋——零平台程式碼
  txtlens-app/    # egui/eframe 介面：虛擬捲動、分頁、搜尋彈出視窗、
                  # Markdown 預覽、檢查更新
```

核心 crate 絕不把大檔案全量讀成 `String`/`Vec`，位置一律是原編碼下的
位元組偏移。平台差異（字型、對話框、打包、檔案關聯、Ctrl/Cmd 對應）都
在薄薄的應用層裡。

## 發展藍圖

- [ ] 算繪遷移 GPUI（原生 DirectWrite/CoreText 文字），字型更銳利
      ——原型已驗證
- [ ] 空狀態頁最近檔案
- [ ] 設定持久化（主題、字型大小、行號）
- [ ] 百萬字元單行的分段算繪
- [ ] Windows 安裝程式簽署 / macOS 公證

## 參與貢獻

歡迎提 Issue 和 PR。請守住範圍——TxtLens 是記事本，不是 IDE——提交前
跑 `cargo test --workspace`、`cargo clippy --workspace -- -D warnings`、
`cargo fmt --all`。效能數字必須附機器、樣本與快取狀態，見
[docs/BENCHMARKS.md](../docs/BENCHMARKS.md)。

## 授權

[MIT](../LICENSE) © TxtLens Contributors
