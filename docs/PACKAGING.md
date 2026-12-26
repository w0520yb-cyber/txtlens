# TxtLens 打包与发布说明

定位：Windows 先行、macOS 紧随、Linux 顺带。技术栈 GPUI + txtlens-core
（0.4.0 起 Windows 正式版；macOS 主产物已切 GPUI 并保留 egui legacy
对照包，Linux 继续用 egui 版 `txtlens-app`），单二进制、无 WebView。本文只说明构建与打包；正式发布（GitHub Release、签名、
公证）需发起人确认并用其账号处理，agent 不得自行发布。

## 本地构建

前置：Rust stable（rustup 安装，含 clippy/rustfmt 组件）。

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build --release -p txtlens-gpui  # 正式版，产物 target/release/txtlens-gpui(.exe)
# legacy egui 版：cargo build --release -p txtlens-app
```

Linux 额外需要系统库（eframe/egui 0.29 + winit/glow）：

```bash
sudo apt-get install -y pkg-config libxcb-render0-dev libxcb-shape0-dev \
  libxcb-xfixes0-dev libxkbcommon-dev libwayland-dev \
  libegl1-mesa-dev libgl1-mesa-dev libssl-dev
```

Windows 需要 MSVC 构建工具（rustup 默认 host 工具链会提示安装）；
macOS 需要 Xcode Command Line Tools。GPUI 的 D3D11 着色器构建还需要
Windows SDK 的 HLSL 编译器 `fxc.exe`：装了 Windows SDK 时构建脚本自动
在 SDK 目录里找；找不到时设环境变量 `GPUI_FXC_PATH` 指向任意
`fxc.exe`（GitHub windows-latest runner 自带 SDK，release.yml 会定位
`Windows Kits\10\bin\*\x64\fxc.exe` 并写入 `GPUI_FXC_PATH`）。
GNU 工具链（`stable-x86_64-pc-windows-gnu`）同样可构建，只需 windres
（rustup GNU self-contained 自带）+ `GPUI_FXC_PATH`。

## CI 与发布构建（GitHub Actions）

- `.github/workflows/ci.yml`：push / PR 触发，windows/macos/ubuntu 三平台
  矩阵跑 fmt --check、clippy -D warnings、cargo test --workspace，带 cargo 缓存。
- `.github/workflows/release.yml`：手动触发（workflow_dispatch）或推送 `v*`
  标签触发，Windows/macOS `cargo build --release -p txtlens-gpui`（macOS
  另构建 egui legacy 对照包）、Linux `cargo build --release -p txtlens-app`
  后打包并上传 Actions artifact。它**不**创建 GitHub Release、**不**签名、
  **不**公证。ci.yml 的 macOS 任务另做 GPUI release 构建（验证链接与
  Metal 着色器，Linux 交叉 check 因缺 Xcode 无法验证 metallib）。

## 三平台产物形态

| 平台 | 产物 | 内容 | 说明 |
|---|---|---|---|
| Windows x64 | `txtlens-<版本>-windows-x64.zip` | `TxtLens/TxtLens.exe` | 便携版，解压即用；未签名会触发 SmartScreen 提示 |
| Windows x64 | `TxtLens-Setup-<版本>.exe` | NSIS 品牌安装包 | per-user 安装（免管理员），开始菜单/桌面快捷方式，右键「打开方式」注册（可选 .txt/.log/.md 默认关联）；未签名会触发 SmartScreen 提示 |
| macOS arm64 | `txtlens-<版本>-macos-arm64.tar.gz` | GPUI 版 `TxtLens.app`（Contents/MacOS/TxtLens + Info.plist） | 未签名未公证，他人机器上会被 Gatekeeper 拦截；Intel Mac 需另加 x86_64 构建或 universal binary；尚无 .icns 图标与文件关联（Finder 双击打开未接） |
| macOS arm64 | `txtlens-<版本>-macos-arm64-egui-legacy.tar.gz` | egui 版 `TxtLens-egui-legacy.app` | GPUI 真机验证前的对照/回退包，验证通过后可去掉 |
| Linux x64 | `txtlens-<版本>-linux-x64.tar.gz` | `TxtLens/TxtLens` | 依赖系统 X11/Wayland 与 OpenGL 库；后续可考虑 AppImage |

版本号：标签构建用标签名（如 `v0.1.0`），手动构建用 `manual-<短SHA>`，
出现在压缩包文件名中；Windows 安装包由 release.yml 以
`/DAPP_VERSION=<去掉 v 的版本>` 注入同一版本。

## Windows 安装包（Inno Setup）

双形态并存：便携 zip 解压即用、不写注册表；安装包适合长期使用，
装完有开始菜单/桌面快捷方式和正常卸载入口。

- 脚本：`packaging/windows/txtlens.iss`（应用名/版本/发布者集中在顶部
  `#define`，暂定名 TxtLens、版本 0.1.0、发布者占位，定名后改这里）。
- 图标：`packaging/windows/txtlens.ico`（16–256 多尺寸），由
  `packaging/windows/make_icon.py` 生成（需 Pillow），随安装包一起
  装到安装目录供快捷方式与文件关联使用。exe 本体自 0.1.1 起
  已通过 build.rs + winresource 嵌入同一图标与版本信息，松散
  .ico 保留供注册表 DefaultIcon 与快捷方式引用。
- per-user 安装：`PrivilegesRequired=lowest`，装到
  `%LOCALAPPDATA%\Programs\TxtLens`，不要管理员权限；卸载走
  Windows「设置 → 应用」或开始菜单，注册表关联一并清理。
- 右键「打开方式」注册（0.1.4 起无条件写入，per-user HKCU）：
  `Software\Classes\Applications\TxtLens.exe`（FriendlyAppName、
  DefaultIcon、shell\open\command、SupportedTypes）+ ProgId
  `TxtLens.TextFile`，并为 .txt/.log/.md/.markdown/.json/.xml/.csv/
  .ini/.conf/.cfg/.yaml/.yml/.toml/.rs/.py/.js/.ts/.html/.css/.sh/
  .bat/.ps1 写 OpenWithProgids，只进打开方式列表、不写扩展名
  默认值，不抢用户已选默认应用；卸载时 uninsdeletekey/
  uninsdeletevalue 一并清理。
- 可选任务：桌面快捷方式（默认勾选）；.txt/.log/.md 默认用
  TxtLens 打开（默认不勾选，勾选才写扩展名默认值。注意
  Win10/11 上用户已手动选定的默认应用 UserChoice 仍优先）。
- 安装界面为英文（Inno Setup 自带 Default.isl）；简体中文界面需
  外部 ChineseSimplified.isl 语言文件，脚本未引用以保证开箱可编译。

本地做安装包（Windows 上）：

```powershell
winget install -e --id JRSoftware.InnoSetup
cargo build --release -p txtlens-app
& "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" packaging\windows\txtlens.iss
# 产物：packaging\windows\output\TxtLens-Setup-0.1.0.exe
```

源 exe 默认取仓库 `target\release\txtlens-app.exe`；若构建产物在
别处（如 GNU 工具链的 target 目录），用
`ISCC.exe /DSourceExe=C:\path\to\txtlens-app.exe packaging\windows\txtlens.iss`
覆盖。release.yml 的 Windows 任务会自动装 Inno Setup（choco）、
编译安装包并与便携 zip 一起上传 artifact。

未签名提示：安装包与 exe 均未做代码签名，首次运行 Windows
SmartScreen 会拦截，选「更多信息 → 仍要运行」即可；正式分发前
按下方待办做签名。

## 版本号策略

- 遵循语义化版本 `MAJOR.MINOR.PATCH`，标签写 `vX.Y.Z`。
- 三个 crate（`txtlens-core`/`txtlens-gpui`/`txtlens-app`）`Cargo.toml` 的
  `version` 与标签保持一致，发布前由负责人统一 bump 并更新 CHANGELOG（待建）。
- 0.x 阶段允许破坏性变更，但要在 Release 说明里写清。
- macOS Info.plist 中的 `CFBundleShortVersionString`/`CFBundleVersion`
  由 release.yml 从 `crates/txtlens-gpui/Cargo.toml` 读取注入。

## 发布前待办（需发起人账号/决策）

1. **定名与仓库**：TxtLens 为暂定代号，发布前查 GitHub 重名与商标，
   定正式名后同步改二进制名、Bundle ID（当前占位 `com.example.txtlens`）、README。
2. **Windows 签名**：购买/申请代码签名证书（或用 SignPath 等开源签名服务），
   在 release.yml 打包步前对 `TxtLens.exe` 与安装包签名；无签名时
   SmartScreen 会警告。文件关联已由 NSIS 品牌安装包写入
   `HKCU\Software\Classes`（打开方式无条件注册、默认关联可选），
   便携版不写注册表。
3. **macOS 签名与公证**：需 Apple Developer 账号（年费）与 Developer ID
   证书；流程为 codesign（hardened runtime）→ 打包 → notarytool 提交公证
   → stapler 装订 → 再分发（可进一步做 .dmg）。证书与 App 专用密码只能
   由发起人放进 GitHub Secrets，agent 不接触明文凭据。
4. **GitHub Release**：确认后把三平台 artifact 挂到 Release 页，
   附更新说明与校验和（SHA256）。
5. **Linux 分发**：视需求再做 AppImage / .deb，第一版 tar.gz 足够。

## 已知限制

- macOS 产物目前只有 arm64（macos-latest runner 架构），Intel 用户暂不支持。
- Linux 二进制在较新的 glibc 上构建，旧发行版可能跑不了；后续可用
  musl 静态构建或在旧版 ubuntu runner 上构建缓解（GUI 动态库仍需系统提供）。
- CI/release workflow 尚未在真实 GitHub 仓库跑过，首次推送后需看一轮结果再修。

## Windows 安装包（NSIS，0.2.4 起）

品牌定制安装器（MUI2）：欢迎横幅、页眉图标、中文文案、完成页一键运行，
功能与旧 Inno 版对等（per-user 免管理员、右键「打开方式」注册 25 个扩展名、
可选 .txt/.log/.md 默认关联默认不勾、覆盖升级自动关闭旧进程、`/S` 静默）。

- 脚本：`packaging/windows/txtlens.nsi`；素材 `packaging/windows/nsis-assets/`
  （welcome.bmp 164x314、header.bmp 150x57），由
  `packaging/windows/make_nsis_assets.py` 从横幅原图 + 图标生成（需 Pillow）。
- 安装 NSIS：`winget install NSIS.NSIS` 或 `choco install nsis`。
- 构建（仓库根目录，先 `cargo build --release -p txtlens-gpui`；源 exe
  默认 `target\release\txtlens-gpui.exe`，安装后名为 `TxtLens.exe`）：

```powershell
makensis /INPUTCHARSET UTF8 packaging\windows\txtlens.nsi
# 覆盖版本/源 exe（脚本为 UTF-8 无 BOM，必须带 /INPUTCHARSET UTF8）：
makensis /INPUTCHARSET UTF8 /DAPP_VERSION=0.5.5 /DSOURCE_EXE=C:\path\txtlens-gpui.exe packaging\windows\txtlens.nsi
# 产物：packaging\windows\output\TxtLens-Setup-<版本>.exe
```

- Inno 脚本 `txtlens.iss` 保留为 legacy，不再用于正式发布。
