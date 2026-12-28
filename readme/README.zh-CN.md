<p align="center">
  <img src="../packaging/windows/txtlens-icon-1024.png" width="128" alt="TxtLens 图标">
</p>

<h1 align="center">TxtLens</h1>

<p align="center"><b>像记事本一样简单，但大文件秒开、能搜、能改。</b></p>

<p align="center">
  <a href="../README.md">English</a> |
  <b>简体中文</b> |
  <a href="./README.zh-TW.md">繁體中文</a> |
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

![TxtLens — 大日志 + 查找弹窗](../docs/assets/screenshot-log.png)

## 下载

| 平台 | 下载地址 |
|---|---|
| **Windows**（安装包，当前用户安装，无需管理员） | **[TxtLens-Setup-0.5.5.exe](https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.5.5.exe)** |
| 全部平台 / 其他版本 | [GitHub Releases](https://github.com/w0520yb-cyber/txtlens/releases) |

> Windows 安装包暂未代码签名，首次运行 SmartScreen 可能拦截，点
> **更多信息 → 仍要运行**即可。macOS 版暂未公证，首次打开请右键选
> **打开**。

## 为什么做 TxtLens？

Windows 记事本打开几百 MB 的日志会直接卡死。分段查看器能打开，却把文件
切成一段一段，看着眼花，也没法当成一篇完整文档来改。功能齐全的编辑器
则把整个文件读进内存，慢得爬不动。

TxtLens 把分段藏在内部：文件用 mmap 映射而不是全量加载，只渲染屏幕上
看得见的行，编辑走 piece table。无论文件是 2 KB 还是 2 GB，打开的都是
一篇连续、可编辑的文档。

|  | Windows 记事本 | 分段查看器 | TxtLens |
|---|---|---|---|
| 打开几百 MB 日志 | 卡死 / 极慢 | 能打开，但切成一段段 | 能打开，一篇连续文档 |
| 编辑整个文件 | 小文件可以 | 只读分段，不能改 | 可以，piece table 编辑 |
| GBK / GB18030 编码 | 经常乱码 | 看工具 | 自动识别，按原编码保存 |
| 大文件查找 | 慢，全量加载 | 只能逐段找 | 后台字节搜索，k/N 跳转 |

## 功能

- **大文件秒开**——mmap + 稀疏行索引（每 1024 行一个检查点），没有
  「打开模式」弹窗，也不锁只读。
- **虚拟滚动**——只排版和绘制可见行，百万行日志滚动依然顺滑。
- **真正可编辑**——piece table 编辑、撤销/重做、选区与剪贴板、中文
  IME 组字、原子保存（临时文件 + 重命名，Windows 下先解除映射）。
- **编码不乱**——自动识别 UTF-8、UTF-16LE/BE、GB18030（含 GBK），
  按原编码保存不转码；需要转码时另存为可选 UTF-8、GB18030 或
  UTF-16LE。专治中文文本文件乱码。
- **查找快**——`Ctrl+F` 弹窗、后台字节级搜索（带进度、可取消）、
  命中高亮与 k/N 跳转。
- **多标签页**——打开文件新开标签不替换当前文件；同文件去重、未保存
  圆点、关闭确认，`Ctrl+W` / `Ctrl+Tab` / `Ctrl+1..9`，可新建空标签
  另存为。
- **语法高亮**——SQL、JSON、XML、YAML、Rust、Python 六种语言关键字/
  字符串/数字/注释着色（只扫可见行，大文件不卡）。
- **Markdown 编辑/分屏/预览**——`.md` 文件自动进入渲染预览，标签栏
  右上角有 IDEA 式模式切换：编辑、分屏（左边改、右边实时预览，滚动
  同步）、预览，`Ctrl+Shift+V` 循环切换。标题、列表、引用、代码块、
  表格、链接都能渲染；超大文件自动停留在编辑模式。
- **原生锐利文字（GPUI，0.4.0 起）**——Windows 版用 GPUI + 系统字体
  引擎渲染（Windows DirectWrite、macOS CoreText，与记事本同一引擎），
  不再发虚发粗，中文 IME 组字候选框跟随光标。
- **最近文件、查找替换、日志尾随**——空状态页与文件菜单最近列表；
  `Ctrl+H` 替换/全部替换（一次撤销全还原，百万命中上限保护）；尾随模式
  跟随日志追加（增量索引、轮转检测）。
- **可自定义快捷键与设置持久化**——帮助→快捷键可改绑（带冲突检测）；
  深色、字号、行号开关重启保留。
- **苹果风格界面**——弱分隔线、胶囊标签、卡片弹窗、深色跟随系统、
  空状态页有「打开 / 新建」入口。没有示例数据，没有杂物。
- **Windows 集成**——注册到 25 种文本扩展名的右键「打开方式」，不抢
  默认程序；应用内检查更新，显示版本号与更新内容并下载安装包（绝不
  静默安装）。
- **跨平台**——一份 Rust 代码：Windows 是 GPUI 正式版，macOS 有 GPUI
  实验包，Linux 目前是 egui 版。

刻意的非目标：插件、项目树、设置中心、云同步。简单本身就是目的。

## 性能

用仓库自带基准脚本实测（release 构建、热缓存、Linux 虚拟机，
2026-12-24；方法与完整表格见 [docs/BENCHMARKS.md](../docs/BENCHMARKS.md)）：

| 样本 | 操作 | 中位数 |
|---|---|---:|
| 200 MiB UTF-8 日志，1,969,942 行 | 打开 + 建行索引（`info`） | **89.7 ms** |
| 200 MiB UTF-8 日志 | 全文搜索 `ERROR` | **77.3 ms** |

自己复现：

```bash
python3 scripts/gen_big_log.py --size-mb 200 --out samples/big.log
python3 scripts/bench.py samples/big.log
```

`gen_big_log.py` 流式生成可复现的日志样本（UTF-8/GBK、ERROR 行、中文行、
超长行），`bench.py` 计时 CLI 的 `info` 与 `search`。

## 截图

![TxtLens — Markdown preview](../docs/assets/screenshot-markdown.png)

![TxtLens — empty state](../docs/assets/screenshot-empty.png)

## 快捷键

| 快捷键 | 作用 |
|---|---|
| `Ctrl+O` | 打开文件 |
| `Ctrl+N` | 新建标签 |
| `Ctrl+S` | 保存 |
| `Ctrl+W` | 关闭标签 |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | 下一个 / 上一个标签 |
| `Ctrl+1..9` | 跳转到标签 |
| `Ctrl+F` | 查找（Enter 下一处、Shift+Enter 上一处、Esc 关闭） |
| `Ctrl+H` | 查找替换 |
| `Ctrl+Shift+T` | 日志尾随开关 |
| `Ctrl+Z` / `Ctrl+Y` | 撤销 / 重做 |
| `Ctrl+A` / `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | 全选 / 复制 / 剪切 / 粘贴 |
| `Ctrl+Shift+V` | 循环切换 Markdown 编辑/分屏/预览 |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | 放大 / 缩小 / 重置字号 |

macOS 上把 `Ctrl` 换成 `Cmd`。全部快捷键可在帮助→快捷键里自定义。

## 从源码构建

需要 Rust stable：

```bash
cargo build --release -p txtlens-gpui   # 正式版 GUI（Windows）
cargo test --workspace
```

Windows 上 GPUI 的着色器构建需要 Windows SDK 的 HLSL 编译器
`fxc.exe`：装了 SDK 会自动找到，否则用 `GPUI_FXC_PATH` 指向一个
`fxc.exe`。Linux 构建需要 eframe/winit 的系统库与 OpenSSL（更新检查用
系统原生 TLS），见 [docs/PACKAGING.md](../docs/PACKAGING.md)。Windows
安装包用 NSIS 编译 `packaging/windows/txtlens.nsi`
（`makensis /INPUTCHARSET UTF8 packaging\windows\txtlens.nsi`）。

## 架构

```
crates/
  txtlens-core/   # mmap 文档、编码探测、稀疏行索引、
                  # piece table 编辑、字节级搜索——零平台代码
  txtlens-gpui/   # GPUI 界面：Windows 0.4.0 起正式版，macOS 0.5.0 起
                  # 实验包；原生 DirectWrite/CoreText 文字、虚拟滚动、
                  # 标签页、查找弹窗、Markdown 三模式
  txtlens-app/    # legacy egui/eframe 界面，目前是 Linux 版，也是
                  # macOS 在 GPUI 真机验证前的对照包
```

核心 crate 绝不把大文件全量读成 `String`/`Vec`，位置一律是原编码下的
字节偏移。平台差异（字体、对话框、打包、文件关联、Ctrl/Cmd 映射）都在
薄薄的应用层里。

## 路线图

- [x] 渲染迁移 GPUI（原生 DirectWrite/CoreText 文本），字体更锐利
      ——0.4.0 已作为 Windows 正式版发布
- [x] 空状态页最近文件
- [x] 设置持久化（主题、字号、行号）
- [ ] GPUI 在 Mac 真机验证后由实验转正，再把 GPUI 带到 Linux
- [ ] 百万字符单行的分段渲染
- [ ] Windows 安装包签名 / macOS 公证

## 常见问题

**SmartScreen 拦截安装包怎么办？** 安装包暂未代码签名，点
**更多信息 → 仍要运行**即可；是当前用户安装，不需要管理员权限。

**GBK 文件在别的编辑器里乱码？** TxtLens 自动识别 GB18030（含 GBK）
并按原编码保存。想转码就用另存为，选 UTF-8、GB18030 或 UTF-16LE。

**大文件只能看不能改吗？** 能改。文件用 mmap 映射、编辑走 piece
table，几百 MB 的日志也是一篇连续、可编辑的文档。

**macOS 怎么装？** 到
[GitHub Releases](https://github.com/w0520yb-cyber/txtlens/releases)
下载 macOS 包（GPUI 实验包，另有 egui 对照包）。暂未公证，首次打开
请右键选**打开**。

## 参与贡献

欢迎提 Issue 和 PR。请守住范围——TxtLens 是记事本，不是 IDE——提交前跑
`cargo test --workspace`、`cargo clippy --workspace -- -D warnings`、
`cargo fmt --all`。性能数字必须附机器、样本与缓存状态，见
[docs/BENCHMARKS.md](../docs/BENCHMARKS.md)。

## 许可证

[MIT](../LICENSE) © TxtLens Contributors

如果 TxtLens 帮你躲过了一次记事本卡死，点个 ⭐ 能让更多人找到它；
如果它在你的文件上翻车，提个 Issue 附上脱敏样本，是修得最快的办法。
