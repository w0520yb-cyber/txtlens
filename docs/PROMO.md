# TxtLens 推广文案（仓库门面 + 中文推广帖草稿）

> 截图说明：`docs/assets/screenshot-*.png` 为自制示例内容渲染图（界面按
> `docs/DESIGN.md` 复刻，日志/文档/路径均为虚构示例），不含任何真实用户截图
> 或公司数据，可安全用于 README 与推广帖配图。

## 1. GitHub 仓库描述（Description）

英文版（推荐，面向国际访客）：

> TxtLens — a fast, simple text editor for huge files. Opens hundred-MB logs instantly, fully editable, GBK/UTF-8/UTF-16 aware, multi-tab, Markdown preview, log tailing. Built with Rust + GPUI.

中文版（备选）：

> TxtLens — 像记事本一样简单，但大文件秒开、能搜、能改。Rust + GPUI 打造，支持 GBK/UTF-8/UTF-16、多标签、Markdown 预览与日志尾随。

Website 字段建议填下载页/更新地址域名：`https://tool.hiwenhua.cn/bigpad/latest.json`
（或留空，只放描述；不要填无法打开的地址。）

## 2. GitHub Topics（标签）

```
rust, text-editor, notepad, large-files, log-viewer, gpui,
markdown, gbk, windows, editor, mmap, productivity
```

设置方式（任选其一，本文件不自动执行）：

- 网页：仓库首页右侧 About → 齿轮图标 → 填 Description / Website / Topics。
- 命令行（已登录 `gh` 的机器上）：

```bash
gh repo edit w0520yb-cyber/txtlens \
  --description "TxtLens — a fast, simple text editor for huge files. Opens hundred-MB logs instantly, fully editable, GBK/UTF-8/UTF-16 aware, multi-tab, Markdown preview, log tailing. Built with Rust + GPUI." \
  --add-topic rust --add-topic text-editor --add-topic notepad \
  --add-topic large-files --add-topic log-viewer --add-topic gpui \
  --add-topic markdown --add-topic gbk --add-topic windows \
  --add-topic editor --add-topic mmap --add-topic productivity
```

## 3. 中文推广帖草稿（V2EX / 掘金）

### 标题候选

1. 记事本打开几百 MB 日志直接卡死，我用 Rust 重写了一个
2. [开源] TxtLens：像记事本一样简单，但大文件秒开、能搜、能改
3. 受够了分段查看器？我做了个能编辑大日志的记事本替代品

### 正文

先说痛点。线上排查问题时拿到一个几百 MB 的日志文件，Windows 记事本双击
打开——直接卡死，标题栏转圈，半天没反应。换成分段查看的工具倒是能打开，
但内容被切成一段一段，看着眼花，而且只能看、不能改，改一行还得另想办法。
全功能编辑器又太重，为了看个日志打开一个 IDE，不值当。

所以我用 Rust 写了 **TxtLens**，定位一句话：**像记事本一样简单，但大文件
秒开、能搜、能改。**

它的做法是把分段藏起来：文件用 mmap 映射而不是全量读进内存，行索引只存
稀疏检查点（每 1024 行一个），界面只渲染屏幕上可见的那几十行，编辑走
piece table。所以你看到的始终是一个连续、完整的文档，不弹窗问你用什么
模式打开，也不把大文件锁成只读。

实测数据（只报真测过的）：200 MiB UTF-8 日志、1,969,942 行，打开并建
行索引 **89.7 ms**，全文搜索 `ERROR` **77.3 ms**（release 构建、热缓存、
Linux 虚拟机，2026-12-24 测；仓库里有生成样本和复现脚本，自己可以跑）。

几个我觉得对国内用户比较实用的点：

- **编码不乱码**：UTF-8、UTF-16LE/BE、GB18030（含 GBK）自动检测，
  保存时按原编码写回，不转码。老系统导出的 GBK 日志直接打开就是中文。
- **查找像样**：Ctrl+F 弹窗查找，后台搜索带进度可取消，命中高亮、
  第 k/N 处跳转；Ctrl+H 查找替换，全部替换一次撤销就能恢复。
- **日志尾随**：Ctrl+Shift+T 跟随文件追加内容并自动滚到底部，文件轮转
  也能自动重载，盯实时日志不用反复刷新。
- **Markdown 预览**：.md 文件打开自动渲染预览（表格、代码块、列表都
  有），Ctrl+Shift+V 切回编辑。
- **多标签 + 最近文件**：打开新文件不顶掉旧的；SQL 文件有语法高亮，
  并注册进右键「打开方式」，但不抢你的默认程序。
- **文字锐利**：Windows 版用 GPUI 渲染，走系统字体引擎 DirectWrite，
  和记事本同款锐度，不糊、不发粗；界面是苹果式克制风格，深色跟随系统。
- **快捷键可自定义**：帮助 → 快捷键，可搜索、可改绑、冲突检测。

安装包是免管理员的 per-user 安装，带应用内检查更新（显示版本号和更新
说明，下载后由你确认安装，不静默安装）。目前安装包还没有代码签名，
SmartScreen 首次运行可能拦截，选「更多信息 → 仍要运行」即可，这点先说
清楚。

- Windows 下载（0.4.1）：https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.4.1.exe
- GitHub（MIT 开源，欢迎 Star / Issue / PR）：https://github.com/w0520yb-cyber/txtlens
- 其他版本：https://github.com/w0520yb-cyber/txtlens/releases

配图建议（按顺序）：`docs/assets/screenshot-log.png`（大日志 + 查找弹窗）、
`screenshot-markdown.png`（Markdown 预览）、`screenshot-empty.png`（空状态页）。

现在 Windows 是正式版（GPUI），macOS/Linux 还在旧渲染层、等真机验证后
切换，这点不藏着。如果你也经常跟大日志打交道，欢迎试试，遇到打开慢、
乱码、卡顿的样本（脱敏后）发 Issue，我优先修。

### 发布注意

- V2EX 发「分享创造」节点，标题用候选 1 或 2；正文别堆链接，下载和
  GitHub 两个链接足够。
- 掘金可加「Rust」「开源」标签，代码块里放复现性能数据的命令。
- 性能数字只用上面实测的 89.7 ms / 77.3 ms 并注明条件，不要夸大到
  未测的 GB 级结论；有人质疑就贴复现脚本。
- 回复评论时如实说明：安装包未签名、macOS/Linux 未切 GPUI、截图为
  示例内容渲染图。
