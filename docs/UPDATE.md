# TxtLens 检查更新与发版流程

发起人要求：后续更新能弹提醒更新 / 检查更新，并且有版本号和更新内容。
实现：`crates/txtlens-gpui/src/update.rs`（0.4.0 起正式版；legacy egui 版
`crates/txtlens-app/src/update.rs` 同逻辑，两版清单格式与配置路径一致）。

## 用户端行为

- **启动自动检查**：后台线程拉取更新清单，不阻塞打开文件；每天最多一次
  （上次检查时间持久化在用户配置目录 `TxtLens/update-state.json`：
  Windows `%APPDATA%\TxtLens\`，macOS `~/Library/Application Support/TxtLens/`，
  Linux `$XDG_CONFIG_HOME/TxtLens/` 或 `~/.config/TxtLens/`）。
  网络超时 5 秒，**失败静默**（清单尚未部署时不打扰用户）。
- **发现新版弹窗**：显示新版本号、发布时间、更新内容（可滚动），按钮：
  - 「立即下载」：**应用内下载**（0.1.5 起，不再跳浏览器）：后台线程
    流式下载 `download_url` 到系统临时目录，弹窗显示进度条、百分比与
    已下载/总大小（服务器没给 Content-Length 时只显示已下载），
    「取消下载」中止并删除临时文件、回弹窗；
  - 下载完成先校验：文件大小 >0、MZ 头，清单带 `sha256` 时强校验
    SHA256（手写实现，零新依赖），不匹配报错且不运行；
  - 校验通过**自动启动安装程序**，由用户在向导里确认安装（非静默、
    不自动关闭 TxtLens；安装程序提示关闭旧版时，先保存再关闭继续）；
    启动前若当前文件有未保存修改，先弹窗确认
    「保存并安装 / 放弃修改并安装 / 取消」；
  - 下载/启动失败：弹窗显示原因，提供「重试下载」与
    「用浏览器下载」兜底（旧逻辑）；
  - 「稍后提醒」：关闭，下次启动再检查并提醒（绕过每天一次节流）；
  - 「跳过此版本」：该版本不再弹窗（更高版本仍会提醒）。
- **帮助菜单**：「检查更新」手动立即查，无论结果都反馈
  （已是最新 / 发现新版弹窗 / 检查失败原因；手动检查无视「跳过此版本」）；
  「关于 TxtLens」显示当前版本号，状态栏右下角也常显版本号。
- **不做静默自动安装**：安装包未签名，应用内下载后仍由用户在安装
  向导里确认（SmartScreen 选「更多信息 → 仍要运行」），不静默装、
  不自动关闭应用。下载地址强制 https 且文件名须为 .exe。

## 更新清单格式（latest.json）

```json
{
  "version": "0.2.0",
  "notes": "更新内容，多行文本，用 \\n 换行。\n第二行。",
  "download_url": "https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.2.0.exe",
  "published_at": "2026-12-25",
  "sha256": "安装包的 64 位十六进制 SHA256（可选，强烈建议填）"
}
```

| 字段 | 必填 | 说明 |
|---|---|---|
| `version` | 是 | 语义化版本，可带 `v` 前缀；大于当前版本才提醒 |
| `notes` | 否 | 更新内容，弹窗里可滚动展示；取 CHANGELOG 对应版本条目 |
| `download_url` | 是 | 安装包直链；应用内下载要求 https 且文件名以 .exe 结尾 |
| `published_at` | 否 | 发布时间文本，如 `2026-12-25`，弹窗展示 |
| `sha256` | 否 | 安装包 SHA256（64 位十六进制）；有则下载后强校验，不匹配拒绝运行。构建前不知道哈希时可先不填，构建后补填再上传清单 |

示例文件：`packaging/update/latest.json`（与当前版本号同步；`sha256` 构建后补填）。

## 清单地址

- 默认：`https://tool.hiwenhua.cn/bigpad/latest.json`
  （发起人自己的域名；**尚未部署**，部署前自动检查静默失败、手动检查
  会提示失败原因，属预期行为）。
- 环境变量 `TXTLENS_UPDATE_URL` 可覆盖（测试或将来切换地址用），例如
  本地验证：`TXTLENS_UPDATE_URL=http://127.0.0.1:8765/latest.json`。

## 发版流程（每次更新照此走）

1. **改版本号**：三个 crate 的 `Cargo.toml` `version` 同步 bump
   （语义化版本；`packaging/windows/txtlens.nsi` 的 APP_VERSION 默认值、
   release.yml 里 macOS Info.plist 版本按 PACKAGING.md 同步）。
2. **写更新日志**：在 `CHANGELOG.md` 顶部加新版本条目（日期 + 更新内容）。
3. **构建安装包**：Windows 上 `cargo build --release -p txtlens-gpui`
   （需 Windows SDK 的 `fxc.exe` 或 `GPUI_FXC_PATH`，见 PACKAGING.md）
   后用 NSIS 编译 `packaging/windows/txtlens.nsi`
   （`makensis /INPUTCHARSET UTF8 ...`），得到
   `TxtLens-Setup-<版本>.exe`；便携版同理打包。
4. **更新清单**：改 `packaging/update/latest.json`：`version` 新版本号、
   `notes` 填 CHANGELOG 本版条目（多行用 `\n`）、`download_url` 指向
   新安装包地址、`published_at` 发版日期；安装包构建完成后计算其
   SHA256 补填 `sha256` 字段再上传（客户端下载后强校验）。
5. **上传服务器**：把安装包与 `latest.json` 上传到服务器
   `tool.hiwenhua.cn` 的 `txtlens/` 目录下（即
   `https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-<版本>.exe` 与
   `https://tool.hiwenhua.cn/bigpad/latest.json` 可直接访问）。
   部署动作由发起人确认后执行（服务器凭据不进仓库、不进聊天记录）。
6. **验证**：浏览器打开 latest.json 确认内容为新版；旧版客户端启动
   （或帮助 → 检查更新）应弹出新版提醒，更新内容与版本号正确。

## 将来切 GitHub Releases 的改法

定名并上 GitHub 后，清单可迁到 GitHub：

- 方案 A（改动最小）：把 `latest.json` 作为 Release 资产或仓库文件托管，
  默认地址改成
  `https://github.com/<owner>/<repo>/releases/latest/download/latest.json`，
  `download_url` 指向同 Release 的安装包资产。只需改
  `update.rs` 的 `DEFAULT_UPDATE_URL` 一行，清单格式不变。
- 方案 B：直接查 GitHub API
  `https://api.github.com/repos/<owner>/<repo>/releases/latest`，
  用 `tag_name` 作版本、`body` 作更新内容、资产 `browser_download_url`
  作下载地址。需要改 `check_now` 的解析（字段映射不同），且 API 有
  未认证限流（60 次/小时/IP），不如方案 A 稳。
- 推荐方案 A；切换前可用 `TXTLENS_UPDATE_URL` 先行验证新地址。

## 已知限制

- 清单与安装包未签名：依赖 HTTPS + 清单可选 `sha256` 强校验；
  清单本身若被篡改可同时改哈希，正式分发仍应做代码签名
  （见 PACKAGING.md 待办）。
- 「跳过此版本」只记一个版本号；跳过后手动检查仍会展示该版本弹窗。
- 状态文件损坏时回退默认状态（可能多提醒一次），不会崩溃。
