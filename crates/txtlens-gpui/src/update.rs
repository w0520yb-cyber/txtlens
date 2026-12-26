//! 检查更新（GPUI 版）：拉取 latest.json 清单、版本比较、每天一次节流、
//! 跳过此版本、应用内下载安装包并校验后启动。
//!
//! 与 egui 版 `crates/txtlens-app/src/update.rs` 同源，抽掉 UI 后剩下的
//! 全部逻辑；弹窗/进度条等呈现由 GPUI 层负责，本模块只提供阻塞式函数
//! （须在后台线程调用，不要堵 UI 线程）。
//!
//! 设计（沿用 egui 版，发起人要求“弹提醒更新 + 版本号 + 更新内容”）：
//! - 清单格式 `{version, notes, download_url, published_at, sha256?}`，
//!   默认地址在发起人自己的域名下；`TXTLENS_UPDATE_URL` 可覆盖，兼容
//!   改名前的 `BIGPAD_UPDATE_URL`。
//! - 启动时后台检查，每天最多一次（状态文件节流）；点「稍后提醒」后
//!   下次启动再提醒（绕过节流）；点「跳过此版本」后该版本不再弹
//!   （手动检查仍会显示）。
//! - 状态文件与 egui 版共用同一路径与格式
//!   （`<config>/TxtLens/update-state.json`），两版并行安装时节流与
//!   跳过记录互通；改名前的 `BigPad/` 旧状态仍可迁移读取。
//! - 不做静默自动安装：应用内流式下载（进度回调/可取消）+ MZ 与可选
//!   SHA256 校验，校验通过才启动安装程序由用户确认安装；下载/启动
//!   失败时由 UI 报错并提供「用浏览器下载」兜底（[`open_download_url`]）。
//!
//! 集成方需在 `main.rs` 声明 `mod update;`，并给本 crate 的 Cargo.toml
//! 加上与 egui 版相同的依赖（ureq 2 + native-tls 0.2，见 egui 版注释：
//! 不用 rustls+ring，避免交叉检查目标时 ring 的 C 代码构建失败）。

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// 默认更新清单地址（发起人域名；不存在/不可达时检查返回 Err，
/// 自动检查时由调用方静默处理）。
pub const DEFAULT_MANIFEST_URL: &str = "https://tool.hiwenhua.cn/bigpad/latest.json";
/// egui 版的旧常量名，保留作别名方便对照移植。
pub const DEFAULT_UPDATE_URL: &str = DEFAULT_MANIFEST_URL;
/// 当前程序版本（本 crate 的 Cargo 版本），[`check_once`] 以此判定新版。
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// 自动检查节流间隔：每天一次。
pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// 更新清单（服务器上的 latest.json）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub version: String,
    pub notes: String,
    pub download_url: String,
    pub published_at: String,
    /// 安装包 SHA256（可选，64 位十六进制）；有则下载后强校验。
    pub sha256: Option<String>,
}

/// 持久化状态（用户配置目录 update-state.json，与 egui 版同格式）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateState {
    /// 上次自动/手动检查完成时间（Unix 秒），None 为从未检查。
    pub last_check_unix: Option<u64>,
    /// 用户点过「跳过此版本」的版本号。
    pub skipped_version: Option<String>,
    /// 用户点过「稍后提醒」：下次启动绕过每天一次节流再检查并提醒。
    pub remind_next_launch: bool,
}

pub fn parse_version(v: &str) -> Option<Vec<u64>> {
    let v = v.trim();
    let v = v
        .strip_prefix('v')
        .or_else(|| v.strip_prefix('V'))
        .unwrap_or(v);
    // 去掉预发布/构建后缀（-beta、+build）。
    let core = v.split(['-', '+']).next().unwrap_or("");
    if core.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for seg in core.split('.') {
        if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts.push(seg.parse::<u64>().ok()?);
    }
    Some(parts)
}

pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let (pa, pb) = (parse_version(a)?, parse_version(b)?);
    let len = pa.len().max(pb.len());
    for i in 0..len {
        let (x, y) = (
            pa.get(i).copied().unwrap_or(0),
            pb.get(i).copied().unwrap_or(0),
        );
        match x.cmp(&y) {
            Ordering::Equal => continue,
            ord => return Some(ord),
        }
    }
    Some(Ordering::Equal)
}

pub fn is_newer(manifest_version: &str, current_version: &str) -> bool {
    compare_versions(manifest_version, current_version) == Some(Ordering::Greater)
}

/// 极简 JSON 字符串字段提取：找 `"key"` 后跟 `:` 再跟字符串值，正确解码转义
/// （\" \\ \/ \n \r \t \b \f \uXXXX 含代理对）。清单与状态文件都是我们自己
/// 定义的扁平结构，不值得为它引入 serde；解析失败返回 None。
pub(crate) fn json_string_field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let mut search_from = 0;
    loop {
        let at = json[search_from..].find(&needle)? + search_from;
        let rest = json[at + needle.len()..].trim_start();
        if let Some(rest) = rest.strip_prefix(':') {
            let rest = rest.trim_start();
            if let Some(rest) = rest.strip_prefix('"') {
                return parse_json_string(rest);
            }
            return None;
        }
        search_from = at + needle.len();
    }
}

/// 解析 JSON 字符串体（不含起始引号），返回解码后的字符串。
fn parse_json_string(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = s.chars();
    loop {
        match chars.next()? {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'b' => out.push('\u{0008}'),
                'f' => out.push('\u{000C}'),
                'u' => {
                    let hi = read_hex4(&mut chars)?;
                    if (0xD800..0xDC00).contains(&hi) {
                        // 高代理：期待紧跟 \uDC00-\uDFFF 低代理。
                        if chars.next() == Some('\\') && chars.next() == Some('u') {
                            let lo = read_hex4(&mut chars)?;
                            let c =
                                0x10000 + ((hi - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF);
                            out.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
                        } else {
                            out.push('\u{FFFD}');
                        }
                    } else {
                        out.push(char::from_u32(hi).unwrap_or('\u{FFFD}'));
                    }
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
}

fn read_hex4(chars: &mut std::str::Chars<'_>) -> Option<u32> {
    let mut val = 0u32;
    for _ in 0..4 {
        val = val * 16 + chars.next()?.to_digit(16)?;
    }
    Some(val)
}

/// JSON 字符串转义（写状态文件用）。
pub(crate) fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// 极简 JSON 数字字段提取。
pub(crate) fn json_u64_field(json: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\"");
    let at = json.find(&needle)? + needle.len();
    let rest = json[at..].trim_start().strip_prefix(':')?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// 极简 JSON 布尔字段提取。
pub(crate) fn json_bool_field(json: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\"");
    let at = json.find(&needle)? + needle.len();
    let rest = json[at..].trim_start().strip_prefix(':')?.trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// 解析 latest.json：version/download_url 必填且合法，notes/published_at
/// 可缺省（空串），sha256 可缺省但给了就必须是 64 位十六进制。
pub fn parse_manifest(json: &str) -> Result<Manifest, String> {
    let version = json_string_field(json, "version")
        .filter(|v| parse_version(v).is_some())
        .ok_or_else(|| "更新清单缺少有效的 version 字段".to_owned())?;
    let download_url = json_string_field(json, "download_url")
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        .ok_or_else(|| "更新清单缺少有效的 download_url 字段".to_owned())?;
    let sha256 = match json_string_field(json, "sha256") {
        None => None,
        Some(v) => {
            let v = v.trim().to_ascii_lowercase();
            if v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()) {
                Some(v)
            } else {
                return Err("更新清单 sha256 字段不合法（应为 64 位十六进制）".to_owned());
            }
        }
    };
    Ok(Manifest {
        version,
        notes: json_string_field(json, "notes").unwrap_or_default(),
        download_url,
        published_at: json_string_field(json, "published_at").unwrap_or_default(),
        sha256,
    })
}

/// 现在是否该做自动检查：从未查过、距上次满一天、或用户点过「稍后提醒」。
pub fn should_auto_check(state: &UpdateState, now_unix: u64) -> bool {
    if state.remind_next_launch {
        return true;
    }
    match state.last_check_unix {
        None => true,
        Some(last) => now_unix >= last && now_unix - last >= CHECK_INTERVAL_SECS,
    }
}

/// 发现的清单是否该弹窗：必须比当前版本新；自动检查尊重「跳过此版本」，
/// 手动检查无视跳过照常展示。
pub fn should_prompt(
    manifest: &Manifest,
    current_version: &str,
    state: &UpdateState,
    manual: bool,
) -> bool {
    if !is_newer(&manifest.version, current_version) {
        return false;
    }
    if manual {
        return true;
    }
    state.skipped_version.as_deref() != Some(manifest.version.as_str())
}

pub fn state_to_json(state: &UpdateState) -> String {
    let last = state
        .last_check_unix
        .map(|n| n.to_string())
        .unwrap_or_else(|| "null".to_owned());
    let skipped = state
        .skipped_version
        .as_ref()
        .map(|v| format!("\"{}\"", json_escape(v)))
        .unwrap_or_else(|| "null".to_owned());
    format!(
        "{{\"last_check_unix\":{last},\"skipped_version\":{skipped},\"remind_next_launch\":{}}}",
        state.remind_next_launch
    )
}

/// 状态 JSON 解析：损坏/缺字段一律回退默认值，绝不 panic。
pub fn state_from_json(json: &str) -> UpdateState {
    UpdateState {
        last_check_unix: json_u64_field(json, "last_check_unix"),
        skipped_version: json_string_field(json, "skipped_version"),
        remind_next_launch: json_bool_field(json, "remind_next_launch").unwrap_or(false),
    }
}

/// 状态文件路径：`<config>/TxtLens/update-state.json`（与 egui 版相同）。
pub fn state_file_path() -> Option<PathBuf> {
    let base = config_dir()?;
    Some(base.join("TxtLens").join("update-state.json"))
}

/// 平台配置目录（手写薄适配，只在 app 层）。
pub fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(PathBuf::from)
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library").join("Application Support"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                return Some(PathBuf::from(xdg));
            }
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))
    }
}

pub fn load_state_from(path: &Path) -> Option<UpdateState> {
    std::fs::read_to_string(path)
        .ok()
        .map(|text| state_from_json(&text))
}

/// 读状态：新路径优先；不存在时迁移读改名前（BigPad）的旧目录，
/// 下次 [`save_state`] 会写到新目录，旧文件保留不动。读不到回退默认。
pub fn load_state() -> UpdateState {
    if let Some(path) = state_file_path() {
        if let Some(state) = load_state_from(&path) {
            return state;
        }
    }
    if let Some(base) = config_dir() {
        let legacy = base.join("BigPad").join("update-state.json");
        if let Some(state) = load_state_from(&legacy) {
            return state;
        }
    }
    UpdateState::default()
}

pub fn save_state_to(path: &Path, state: &UpdateState) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建配置目录失败 {}：{e}", parent.display()))?;
    }
    std::fs::write(path, state_to_json(state))
        .map_err(|e| format!("写入更新状态失败 {}：{e}", path.display()))
}

/// 写状态到默认路径。失败返回 Err，调用方通常可忽略（节流/跳过记录
/// 丢了最坏是多弹一次），但不要无声吞掉到连日志都不留。
pub fn save_state(state: &UpdateState) -> Result<(), String> {
    let path = state_file_path().ok_or_else(|| "找不到用户配置目录".to_owned())?;
    save_state_to(&path, state)
}

/// 清单地址解析（纯函数，便于单测）：TXTLENS 优先、BIGPAD 兼容、
/// 都没设或为空则用默认地址。
fn resolve_manifest_url(txtlens: Option<String>, bigpad: Option<String>) -> String {
    for url in [txtlens, bigpad].into_iter().flatten() {
        if !url.trim().is_empty() {
            return url;
        }
    }
    DEFAULT_MANIFEST_URL.to_owned()
}

/// 当前生效的清单地址：`TXTLENS_UPDATE_URL` 优先，兼容改名前的
/// `BIGPAD_UPDATE_URL`，都没设则 [`DEFAULT_MANIFEST_URL`]。
pub fn manifest_url() -> String {
    resolve_manifest_url(
        std::env::var("TXTLENS_UPDATE_URL").ok(),
        std::env::var("BIGPAD_UPDATE_URL").ok(),
    )
}

/// egui 版的旧函数名，保留作别名方便对照移植。
pub fn update_url() -> String {
    manifest_url()
}

/// HTTP 超时配置。`read`/`write` 是单次 socket 读写的等待上限（分段
/// 超时），不是整次请求总时长；`overall` 为 ureq 的全局 deadline，
/// 一旦设置会覆盖 read/write（见 ureq 文档），下载时故意不设：
/// 只要数据在持续到达就不杀，60 秒完全无数据才判死，慢网下
/// 4.5MB 安装包也能下完。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpTimeouts {
    pub connect: std::time::Duration,
    pub read: std::time::Duration,
    pub write: std::time::Duration,
    pub overall: Option<std::time::Duration>,
}

/// 清单拉取超时。原先 connect/read 各 5 秒，低配服务器+慢网容易
/// 还没连上就超时；放宽到 15 秒并配合自动重试。
pub const MANIFEST_TIMEOUTS: HttpTimeouts = HttpTimeouts {
    connect: std::time::Duration::from_secs(15),
    read: std::time::Duration::from_secs(15),
    write: std::time::Duration::from_secs(15),
    overall: None,
};

/// 安装包下载超时。原先 connect 10 秒（解析出多个 IP 时 ureq 还会
/// 把 connect deadline 对半分给每个地址），真机报 connection
/// timed out；放宽到 20 秒，read 分段 60 秒，不设总时长上限。
pub const DOWNLOAD_TIMEOUTS: HttpTimeouts = HttpTimeouts {
    connect: std::time::Duration::from_secs(20),
    read: std::time::Duration::from_secs(60),
    write: std::time::Duration::from_secs(20),
    overall: None,
};

/// 网络请求最多尝试次数（首次 + 2 次自动重试）。
pub const MAX_ATTEMPTS: u32 = 3;

/// 第 `retry` 次重试（1 起）前的等待，间隔递增。
pub fn retry_delay(retry: u32) -> std::time::Duration {
    match retry {
        0 | 1 => std::time::Duration::from_secs(1),
        _ => std::time::Duration::from_secs(3),
    }
}

/// 单次尝试的错误分类：瞬时网络问题可重试，校验/本地/配置类不重试。
#[derive(Debug)]
enum AttemptError {
    Cancelled,
    Retryable(String),
    Fatal(String),
}

impl AttemptError {
    fn into_message(self) -> String {
        match self {
            AttemptError::Cancelled => "已取消".to_owned(),
            AttemptError::Retryable(m) | AttemptError::Fatal(m) => m,
        }
    }
}

/// HTTP 状态是否值得重试：408/429 与 5xx 是瞬时问题，其余 4xx 重试无用。
fn is_retryable_status(code: u16) -> bool {
    matches!(code, 408 | 429) || (500..600).contains(&code)
}

/// 把 ureq/IO 的英文原始错误翻成用户能懂的提示，区分超时与连接失败，
/// 并给出手动下载地址（可复制）兜底。
fn friendly_network_error(action: &str, raw: &str, manual_url: Option<&str>) -> String {
    let lower = raw.to_ascii_lowercase();
    let reason = if lower.contains("timed out") || lower.contains("timeout") {
        "连接超时（服务器响应太慢或网络不稳定）"
    } else if lower.contains("dns") {
        "域名解析失败（网络或 DNS 不稳定）"
    } else if lower.contains("connection") || lower.contains("connect") {
        "连接失败（服务器暂时连不上）"
    } else {
        "网络请求失败"
    };
    let mut msg = format!(
        "{action}{reason}，已自动重试 {} 次仍未成功。",
        MAX_ATTEMPTS - 1
    );
    match manual_url {
        Some(url) => {
            msg.push_str(&format!("请稍后再点「重试下载」，或手动下载安装：\n{url}"));
        }
        None => msg.push_str("请检查网络后稍后重试。"),
    }
    msg.push_str(&format!("\n（详情：{raw}）"));
    msg
}

/// ureq 传输错误分类：DNS/连接/IO/代理连接等瞬时问题可重试，
/// URL/协议/配置类错误重试无用。
fn classify_transport(action: &str, e: &ureq::Error, manual_url: Option<&str>) -> AttemptError {
    let retryable = matches!(
        e.kind(),
        ureq::ErrorKind::Dns
            | ureq::ErrorKind::ConnectionFailed
            | ureq::ErrorKind::Io
            | ureq::ErrorKind::ProxyConnect
            | ureq::ErrorKind::BadStatus
            | ureq::ErrorKind::BadHeader
    );
    let msg = friendly_network_error(action, &e.to_string(), manual_url);
    if retryable {
        AttemptError::Retryable(msg)
    } else {
        AttemptError::Fatal(msg)
    }
}

fn classify_status(action: &str, code: u16, manual_url: Option<&str>) -> AttemptError {
    let mut msg = format!("{action}失败：服务器返回 HTTP {code}。");
    if is_retryable_status(code) {
        msg.push_str(&format!("已自动重试 {} 次仍未成功。", MAX_ATTEMPTS - 1));
    }
    if let Some(url) = manual_url {
        msg.push_str(&format!("请稍后再点「重试下载」，或手动下载安装：\n{url}"));
    }
    if is_retryable_status(code) {
        AttemptError::Retryable(msg)
    } else {
        AttemptError::Fatal(msg)
    }
}

/// 通用重试：最多 [`MAX_ATTEMPTS`] 次，只重试 `Retryable`，
/// 间隔递增（1s、3s）；取消在每次尝试前与等待后都检查。
/// `sleep` 注入便于单测不真等，生产传可取消的分段睡眠。
fn with_retry<T>(
    cancel: &std::sync::atomic::AtomicBool,
    mut sleep: impl FnMut(std::time::Duration),
    mut op: impl FnMut() -> Result<T, AttemptError>,
) -> Result<T, AttemptError> {
    use std::sync::atomic::Ordering;
    let mut attempt = 0;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(AttemptError::Cancelled);
        }
        attempt += 1;
        match op() {
            Ok(v) => return Ok(v),
            Err(AttemptError::Retryable(msg)) if attempt < MAX_ATTEMPTS => {
                sleep(retry_delay(attempt));
                if cancel.load(Ordering::Relaxed) {
                    return Err(AttemptError::Cancelled);
                }
                let _ = msg;
            }
            Err(e) => return Err(e),
        }
    }
}

/// 可取消睡眠：分段睡，取消置位立即返回（重试等待期间点取消不卡）。
fn sleep_cancellable(cancel: &std::sync::atomic::AtomicBool, total: std::time::Duration) {
    use std::sync::atomic::Ordering;
    let deadline = std::time::Instant::now() + total;
    while !cancel.load(Ordering::Relaxed) {
        let now = std::time::Instant::now();
        if now >= deadline {
            break;
        }
        std::thread::sleep((deadline - now).min(std::time::Duration::from_millis(100)));
    }
}

/// 构建带 TLS 后端的 HTTP agent。
///
/// ureq 的 `native-tls` feature 只提供 connector 类型，不会自动成为默认
/// TLS 后端；不手动 `tls_connector(...)` 配置的话，HTTPS 请求直接报
/// `Unknown Scheme: cannot make HTTPS request because no TLS backend is
/// configured`（0.1.1 真机故障，此前只测了 http 本地清单没暴露）。
fn build_agent() -> Result<ureq::Agent, String> {
    build_agent_with(MANIFEST_TIMEOUTS, false)
}

fn build_agent_with(timeouts: HttpTimeouts, https_only: bool) -> Result<ureq::Agent, String> {
    let connector = native_tls::TlsConnector::new().map_err(|e| format!("初始化 TLS 失败：{e}"))?;
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(timeouts.connect)
        .timeout_read(timeouts.read)
        .timeout_write(timeouts.write)
        .https_only(https_only)
        .tls_connector(std::sync::Arc::new(connector));
    if let Some(overall) = timeouts.overall {
        builder = builder.timeout(overall);
    }
    Ok(builder.build())
}

fn fetch_manifest_once(url: &str) -> Result<Manifest, AttemptError> {
    let agent = build_agent().map_err(AttemptError::Fatal)?;
    let body = match agent
        .get(url)
        .set("User-Agent", &format!("TxtLens/{CURRENT_VERSION}"))
        .call()
    {
        Ok(resp) => resp.into_string().map_err(|e| {
            AttemptError::Retryable(friendly_network_error("检查更新", &e.to_string(), None))
        })?,
        Err(ureq::Error::Status(code, _)) => {
            return Err(classify_status("检查更新", code, None));
        }
        Err(e) => return Err(classify_transport("检查更新", &e, None)),
    };
    parse_manifest(&body).map_err(AttemptError::Fatal)
}

/// 拉取并解析清单（不做版本判定）。阻塞调用，须在后台线程跑；
/// 瞬时网络失败自动重试（见 [`MAX_ATTEMPTS`]）。
pub fn fetch_manifest(url: &str) -> Result<Manifest, String> {
    let never_cancel = std::sync::atomic::AtomicBool::new(false);
    with_retry(&never_cancel, std::thread::sleep, || {
        fetch_manifest_once(url)
    })
    .map_err(AttemptError::into_message)
}

fn newer_or_none(manifest: Manifest, current_version: &str) -> Option<Manifest> {
    if is_newer(&manifest.version, current_version) {
        Some(manifest)
    } else {
        None
    }
}

/// 检查一次：拉清单并与指定当前版本比较，有新版返回 `Some(manifest)`，
/// 已是最新返回 `None`，网络/解析失败返回 `Err(原因)`（自动检查静默、
/// 手动检查展示原因，由调用方决定）。阻塞调用，后台线程跑。
pub fn check_once_for_version(
    url: &str,
    current_version: &str,
) -> Result<Option<Manifest>, String> {
    Ok(newer_or_none(fetch_manifest(url)?, current_version))
}

/// 检查一次（当前版本取本 crate 的 [`CURRENT_VERSION`]）。
/// 典型用法：`check_once(&manifest_url())`。
pub fn check_once(url: &str) -> Result<Option<Manifest>, String> {
    check_once_for_version(url, CURRENT_VERSION)
}

// ---------- 应用内下载安装包 ----------

/// 下载进度（经回调传给 UI 层）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded: u64,
    /// Content-Length；服务器没给时 None（只显示已下载大小）。
    pub total: Option<u64>,
}

impl DownloadProgress {
    pub fn percent(&self) -> Option<f32> {
        match self.total {
            Some(total) if total > 0 => {
                Some((self.downloaded as f64 / total as f64 * 100.0).min(100.0) as f32)
            }
            _ => None,
        }
    }
}

/// 人类可读字节数（弹窗进度文案）。
pub fn format_bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// 下载错误：取消与失败分开，UI 对取消不报错、直接回弹窗。
#[derive(Debug)]
pub enum DownloadError {
    Cancelled,
    Failed(String),
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DownloadError::Cancelled => write!(f, "下载已取消"),
            DownloadError::Failed(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for DownloadError {}

/// 从 download_url 提取安装包文件名：必须 https、末段为 .exe、
/// 无路径穿越/分隔符注入（清单虽来自自家服务器，仍按不可信输入处理）。
pub fn installer_filename(url: &str) -> Result<String, String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| "下载地址必须是 https".to_owned())?;
    let path = rest.split(['?', '#']).next().unwrap_or("");
    if path.split('/').any(|seg| seg == "..") {
        return Err("下载地址含路径穿越".to_owned());
    }
    let name = path
        .rsplit('/')
        .next()
        .filter(|n| !n.is_empty())
        .ok_or_else(|| "下载地址缺少文件名".to_owned())?;
    if name == "." || name == ".." || name.contains('%') || name.contains('\\') {
        return Err(format!("安装包文件名不合法：{name}"));
    }
    if !name.to_ascii_lowercase().ends_with(".exe") {
        return Err(format!("安装包必须是 .exe 文件：{name}"));
    }
    if name.len() <= 4
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(format!("安装包文件名不合法：{name}"));
    }
    Ok(name.to_owned())
}

/// 手写 SHA256（FIPS 180-4）：项目风格零新依赖（同手写 JSON 解析），
/// 不引入 sha2 crate；正确性由已知向量单测锁定（含跨块边界）。
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize_hex()
}

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) = (
            self.state[0],
            self.state[1],
            self.state[2],
            self.state[3],
            self.state[4],
            self.state[5],
            self.state[6],
            self.state[7],
        );
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (s, v) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }

    fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        // 填充：0x80 + 零 + 8 字节大端位长（update 会改 total_len，先存好）。
        self.update(&[0x80]);
        while self.buf_len != 56 {
            self.update(&[0]);
        }
        // 直接拼长度块，避免 update 再次累计（total_len 已无用）。
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        self.compress(&block);
        self.state.iter().map(|v| format!("{v:08x}")).collect()
    }
}

/// 校验下载好的安装包：大小 >0、MZ 头、给了 sha256 则强校验。
/// 分块读文件算哈希，不整文件读入内存。
pub fn verify_installer(path: &Path, expected_sha256: Option<&str>) -> Result<(), String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| format!("打开安装包失败：{e}"))?;
    let mut hasher = Sha256::new();
    let mut head = [0u8; 2];
    let mut first = true;
    let mut size: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("读取安装包失败：{e}"))?;
        if n == 0 {
            break;
        }
        if first {
            if n < 2 {
                return Err("安装包文件不完整（过小）".to_owned());
            }
            head.copy_from_slice(&buf[..2]);
            first = false;
        }
        size += n as u64;
        hasher.update(&buf[..n]);
    }
    if size == 0 {
        return Err("安装包文件为空".to_owned());
    }
    if &head != b"MZ" {
        return Err("安装包不是有效的 Windows 程序（MZ 头校验失败）".to_owned());
    }
    if let Some(expected) = expected_sha256 {
        let actual = hasher.finalize_hex();
        if !actual.eq_ignore_ascii_case(expected.trim()) {
            return Err(format!(
                "安装包 SHA256 校验不匹配，已拒绝运行（期望 {expected}，实际 {actual}）"
            ));
        }
    }
    Ok(())
}

/// 临时下载文件路径：同目录 `.part` 后缀 + pid/计数器防撞，
/// 校验通过后才改名为正式文件名，半截文件不会冒充完整安装包。
fn temp_download_path(dest: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "installer.exe".to_owned());
    dest.with_file_name(format!(".{name}.{}.{seq}.part", std::process::id()))
}

/// 流式下载安装包到系统临时目录，逐块回调进度，`cancel` 置位即中止并删
/// 临时文件。先写 `.part` 临时文件，下载完整（与 Content-Length 对齐）
/// 且校验通过（MZ/可选 SHA256）后才改名为正式文件名并返回其路径；
/// 任一步失败都删临时文件。阻塞调用，须在后台线程跑。
pub fn download_cancellable(
    url: &str,
    expected_sha256: Option<&str>,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: &dyn Fn(DownloadProgress),
) -> Result<PathBuf, DownloadError> {
    use std::sync::atomic::Ordering;
    if cancel.load(Ordering::Relaxed) {
        return Err(DownloadError::Cancelled);
    }
    if let Some(sha) = expected_sha256 {
        let sha = sha.trim();
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(DownloadError::Failed(
                "期望的 SHA256 不合法（应为 64 位十六进制）".to_owned(),
            ));
        }
    }
    // installer_filename 同时做 https 校验与文件名合法性校验，
    // 这类配置错误重试无用，先于网络直接失败。
    let filename = installer_filename(url).map_err(DownloadError::Failed)?;
    let dest = std::env::temp_dir().join(&filename);
    let mut attempt = 0u32;
    let result = with_retry(
        cancel,
        |d| sleep_cancellable(cancel, d),
        || {
            attempt += 1;
            if attempt > 1 {
                // 重试从头下，进度归零让 UI 不显示旧的半截进度。
                on_progress(DownloadProgress {
                    downloaded: 0,
                    total: None,
                });
            }
            download_once(url, expected_sha256, &dest, cancel, on_progress)
        },
    );
    match result {
        Ok(path) => Ok(path),
        Err(AttemptError::Cancelled) => Err(DownloadError::Cancelled),
        Err(e) => Err(DownloadError::Failed(e.into_message())),
    }
}

/// 单次下载尝试：流式写 `.part`、完整性/MZ/SHA256 校验后改名。
/// 网络类失败标 Retryable（连接超时、读中断、不完整、5xx 等），
/// 校验与本地文件失败标 Fatal 不重试；任一失败都删临时文件。
fn download_once(
    url: &str,
    expected_sha256: Option<&str>,
    dest: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: &dyn Fn(DownloadProgress),
) -> Result<PathBuf, AttemptError> {
    use std::io::{Read, Write};
    use std::sync::atomic::Ordering;
    let tmp = temp_download_path(dest);
    // https_only：重定向也不许降级到 http。
    let agent = build_agent_with(DOWNLOAD_TIMEOUTS, true).map_err(AttemptError::Fatal)?;
    let resp = match agent
        .get(url)
        .set("User-Agent", &format!("TxtLens/{CURRENT_VERSION}"))
        .call()
    {
        Ok(resp) => resp,
        Err(ureq::Error::Status(code, _)) => {
            return Err(classify_status("下载更新", code, Some(url)));
        }
        Err(e) => return Err(classify_transport("下载更新", &e, Some(url))),
    };
    let total = resp
        .header("Content-Length")
        .and_then(|v| v.trim().parse::<u64>().ok());
    let mut reader = resp.into_reader();
    let mut file = std::fs::File::create(&tmp)
        .map_err(|e| AttemptError::Fatal(format!("创建临时文件失败：{e}")))?;
    let mut downloaded: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    let result = (|| -> Result<(), AttemptError> {
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(AttemptError::Cancelled);
            }
            let n = reader.read(&mut buf).map_err(|e| {
                AttemptError::Retryable(friendly_network_error(
                    "下载更新",
                    &e.to_string(),
                    Some(url),
                ))
            })?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])
                .map_err(|e| AttemptError::Fatal(format!("写入临时文件失败：{e}")))?;
            downloaded += n as u64;
            on_progress(DownloadProgress { downloaded, total });
        }
        file.flush()
            .map_err(|e| AttemptError::Fatal(format!("写入临时文件失败：{e}")))?;
        if let Some(total) = total {
            if downloaded != total {
                return Err(AttemptError::Retryable(format!(
                    "下载更新不完整（应为 {}，实际 {}），已自动重试 {} 次仍未成功。请稍后再点「重试下载」，或手动下载安装：\n{url}",
                    format_bytes(total),
                    format_bytes(downloaded),
                    MAX_ATTEMPTS - 1
                )));
            }
        }
        Ok(())
    })();
    drop(file);
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = verify_installer(&tmp, expected_sha256) {
        let _ = std::fs::remove_file(&tmp);
        return Err(AttemptError::Fatal(e));
    }
    // Windows 上 rename 不能覆盖已存在的目标，先删旧的同名安装包。
    let _ = std::fs::remove_file(dest);
    if let Err(e) = std::fs::rename(&tmp, dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(AttemptError::Fatal(format!("保存安装包失败：{e}")));
    }
    Ok(dest.to_path_buf())
}

/// 下载安装包（不可取消版）：https 校验、流式进度回调、MZ 与可选
/// SHA256 校验，成功返回临时目录中的安装包路径。阻塞调用，后台线程跑。
pub fn download(
    url: &str,
    expected_sha256: Option<&str>,
    on_progress: &dyn Fn(DownloadProgress),
) -> Result<PathBuf, String> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    download_cancellable(url, expected_sha256, &cancel, on_progress).map_err(|e| e.to_string())
}

/// 按清单下载（取清单的 download_url 与 sha256），不可取消版。
pub fn download_manifest(
    manifest: &Manifest,
    on_progress: &dyn Fn(DownloadProgress),
) -> Result<PathBuf, String> {
    download(
        &manifest.download_url,
        manifest.sha256.as_deref(),
        on_progress,
    )
}

/// 启动已校验的安装程序。Windows 直接运行 exe（用户在向导里确认安装，
/// 非静默）；macOS/Linux 无对应安装包形态，打开文件所在目录让用户处理。
pub fn open_installer(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("启动安装程序失败：{e}"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let dir = path.parent().unwrap_or(path);
        #[cfg(target_os = "macos")]
        let mut cmd = {
            let mut c = std::process::Command::new("open");
            c.arg(dir);
            c
        };
        #[cfg(not(target_os = "macos"))]
        let mut cmd = {
            let mut c = std::process::Command::new("xdg-open");
            c.arg(dir);
            c
        };
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("打开下载目录失败：{e}"))
    }
}

/// egui 版的旧函数名，保留作别名方便对照移植。
pub fn launch_installer(path: &Path) -> Result<(), String> {
    open_installer(path)
}

/// 用系统浏览器打开下载地址（应用内下载/启动失败时的兜底）。
pub fn open_download_url(url: &str) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(format!("下载地址不合法：{url}"));
    }
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("打开浏览器失败：{e}"))
}

/// 当前 Unix 时间（秒）。
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare_basic_and_v_prefix() {
        assert_eq!(compare_versions("0.2.0", "0.1.0"), Some(Ordering::Greater));
        assert_eq!(compare_versions("v0.2.0", "0.1.9"), Some(Ordering::Greater));
        assert_eq!(compare_versions("1.0.0", "1.0.0"), Some(Ordering::Equal));
        assert_eq!(compare_versions("0.1.0", "0.2.0"), Some(Ordering::Less));
        assert_eq!(compare_versions("0.10.0", "0.9.9"), Some(Ordering::Greater));
    }

    #[test]
    fn version_compare_missing_segments_and_suffix() {
        assert_eq!(compare_versions("1.0", "1.0.0"), Some(Ordering::Equal));
        assert_eq!(compare_versions("1", "0.9.9"), Some(Ordering::Greater));
        assert_eq!(compare_versions("0.2", "0.2.1"), Some(Ordering::Less));
        assert_eq!(
            compare_versions("v1.2.3-beta.1", "1.2.3"),
            Some(Ordering::Equal)
        );
        assert_eq!(
            compare_versions("1.2.3+build5", "1.2.3"),
            Some(Ordering::Equal)
        );
    }

    #[test]
    fn version_compare_invalid() {
        assert_eq!(compare_versions("", "1.0.0"), None);
        assert_eq!(compare_versions("abc", "1.0.0"), None);
        assert_eq!(compare_versions("1.x.0", "1.0.0"), None);
        assert!(!is_newer("abc", "0.1.0"));
        assert!(is_newer("9.9.9", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
    }

    #[test]
    fn manifest_parse_full() {
        let json = r#"{
            "version": "0.2.0",
            "notes": "第一行\n第二行：修复 GBK 显示",
            "download_url": "https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.2.0.exe",
            "published_at": "2026-12-25"
        }"#;
        let m = parse_manifest(json).expect("应解析成功");
        assert_eq!(m.version, "0.2.0");
        assert_eq!(m.notes, "第一行\n第二行：修复 GBK 显示");
        assert_eq!(
            m.download_url,
            "https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.2.0.exe"
        );
        assert_eq!(m.published_at, "2026-12-25");
        assert_eq!(m.sha256, None);
    }

    #[test]
    fn manifest_parse_escapes_and_optional_fields() {
        // \u 转义、引号转义；notes/published_at 可缺省。
        let json = r#"{"version":"v1.0.0","download_url":"https://example.com/a.exe","notes":"他说\"好\" \u4e2d\u6587"}"#;
        let m = parse_manifest(json).expect("应解析成功");
        assert_eq!(m.version, "v1.0.0");
        assert_eq!(m.notes, "他说\"好\" 中文");
        assert_eq!(m.published_at, "");
    }

    #[test]
    fn manifest_parse_missing_required_fails() {
        assert!(parse_manifest(r#"{"notes":"x"}"#).is_err());
        assert!(parse_manifest(r#"{"version":"1.0.0"}"#).is_err());
        assert!(parse_manifest("不是 JSON").is_err());
        assert!(parse_manifest("").is_err());
    }

    #[test]
    fn manifest_sha256_optional() {
        let sha = "a".repeat(64);
        let json = format!(
            r#"{{"version":"0.1.5","download_url":"https://e.com/a.exe","sha256":"{sha}"}}"#
        );
        assert_eq!(
            parse_manifest(&json).unwrap().sha256.as_deref(),
            Some(sha.as_str())
        );
        let json2 = r#"{"version":"0.1.5","download_url":"https://e.com/a.exe"}"#;
        assert_eq!(parse_manifest(json2).unwrap().sha256, None);
        let json3 = r#"{"version":"0.1.5","download_url":"https://e.com/a.exe","sha256":"xyz"}"#;
        assert!(parse_manifest(json3).is_err());
    }

    #[test]
    fn check_once_decision_newer_or_none() {
        let manifest = Manifest {
            version: "0.2.0".into(),
            notes: String::new(),
            download_url: "https://example.com/a.exe".into(),
            published_at: String::new(),
            sha256: None,
        };
        assert!(newer_or_none(manifest.clone(), "0.1.0").is_some());
        assert!(newer_or_none(manifest.clone(), "0.2.0").is_none());
        assert!(newer_or_none(manifest, "0.3.0").is_none());
    }

    #[test]
    fn manifest_url_env_precedence() {
        assert_eq!(resolve_manifest_url(None, None), DEFAULT_MANIFEST_URL);
        assert_eq!(
            resolve_manifest_url(Some("https://a.example/x.json".into()), None),
            "https://a.example/x.json"
        );
        // TXTLENS 优先于 BIGPAD。
        assert_eq!(
            resolve_manifest_url(
                Some("https://a.example/x.json".into()),
                Some("https://b.example/x.json".into())
            ),
            "https://a.example/x.json"
        );
        // TXTLENS 未设/为空时回退 BIGPAD。
        assert_eq!(
            resolve_manifest_url(None, Some("https://b.example/x.json".into())),
            "https://b.example/x.json"
        );
        assert_eq!(
            resolve_manifest_url(Some("  ".into()), Some("https://b.example/x.json".into())),
            "https://b.example/x.json"
        );
        assert_eq!(
            resolve_manifest_url(Some(String::new()), None),
            DEFAULT_MANIFEST_URL
        );
    }

    #[test]
    fn auto_check_throttle_daily() {
        let now = 1_000_000_000u64;
        // 从未查过：查。
        assert!(should_auto_check(&UpdateState::default(), now));
        // 刚查过：不查。
        let recent = UpdateState {
            last_check_unix: Some(now - 3600),
            ..Default::default()
        };
        assert!(!should_auto_check(&recent, now));
        // 超过一天：查。
        let old = UpdateState {
            last_check_unix: Some(now - CHECK_INTERVAL_SECS),
            ..Default::default()
        };
        assert!(should_auto_check(&old, now));
        // 系统时钟回拨（last 在未来）：不查，避免每次启动都查。
        let future = UpdateState {
            last_check_unix: Some(now + 3600),
            ..Default::default()
        };
        assert!(!should_auto_check(&future, now));
    }

    #[test]
    fn remind_next_launch_bypasses_throttle() {
        let now = 1_000_000_000u64;
        let state = UpdateState {
            last_check_unix: Some(now - 60),
            skipped_version: None,
            remind_next_launch: true,
        };
        assert!(should_auto_check(&state, now));
    }

    #[test]
    fn prompt_respects_skip_unless_manual() {
        let manifest = Manifest {
            version: "0.2.0".into(),
            notes: String::new(),
            download_url: "https://example.com/a.exe".into(),
            published_at: String::new(),
            sha256: None,
        };
        let skipped = UpdateState {
            skipped_version: Some("0.2.0".into()),
            ..Default::default()
        };
        assert!(!should_prompt(&manifest, "0.1.0", &skipped, false));
        // 手动检查无视跳过，照常展示。
        assert!(should_prompt(&manifest, "0.1.0", &skipped, true));
        // 跳过的是旧版本、新版本更高：照常弹。
        let skipped_old = UpdateState {
            skipped_version: Some("0.1.5".into()),
            ..Default::default()
        };
        assert!(should_prompt(&manifest, "0.1.0", &skipped_old, false));
        // 清单不比当前新：不弹。
        assert!(!should_prompt(
            &manifest,
            "0.2.0",
            &UpdateState::default(),
            true
        ));
    }

    #[test]
    fn state_json_round_trip() {
        let state = UpdateState {
            last_check_unix: Some(1_767_000_000),
            skipped_version: Some("0.2.0".into()),
            remind_next_launch: true,
        };
        assert_eq!(state_from_json(&state_to_json(&state)), state);
        let empty = UpdateState::default();
        assert_eq!(state_from_json(&state_to_json(&empty)), empty);
    }

    #[test]
    fn state_file_round_trip_and_egui_compat() {
        // egui 版写出的状态 JSON 必须原样可读（同路径同格式）。
        let egui_json = r#"{"last_check_unix":1767000000,"skipped_version":"0.2.0","remind_next_launch":false}"#;
        let state = state_from_json(egui_json);
        assert_eq!(state.last_check_unix, Some(1_767_000_000));
        assert_eq!(state.skipped_version.as_deref(), Some("0.2.0"));
        assert!(!state.remind_next_launch);

        let dir = std::env::temp_dir().join(format!("txtlens-gpui-state-{}", std::process::id()));
        let path = dir.join("TxtLens").join("update-state.json");
        save_state_to(&path, &state).expect("应写入成功");
        assert_eq!(load_state_from(&path), Some(state));
        assert_eq!(load_state_from(&dir.join("不存在.json")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_json_corrupt_falls_back() {
        assert_eq!(state_from_json(""), UpdateState::default());
        assert_eq!(state_from_json("garbage{{{"), UpdateState::default());
        // 部分字段可读。
        let s = state_from_json(r#"{"skipped_version":"1.2.3"}"#);
        assert_eq!(s.skipped_version.as_deref(), Some("1.2.3"));
        assert_eq!(s.last_check_unix, None);
        assert!(!s.remind_next_launch);
    }

    #[test]
    fn example_manifest_file_parses() {
        // packaging/update/latest.json 示例必须能被客户端解析。
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../packaging/update/latest.json"
        );
        let text = std::fs::read_to_string(path).expect("示例清单应存在");
        let m = parse_manifest(&text).expect("示例清单应解析成功");
        assert_eq!(m.version, env!("CARGO_PKG_VERSION"));
        assert!(m
            .download_url
            .starts_with("https://tool.hiwenhua.cn/bigpad/"));
        assert!(!m.notes.is_empty());
    }

    /// 真实拉取验证（手动跑）：先起本地清单服务
    /// `python3 -m http.server 8765`（目录内放 version=9.9.9 的 latest.json），
    /// 再 `TXTLENS_UPDATE_URL=http://127.0.0.1:8765/latest.json cargo test -p txtlens-gpui -- --ignored live_check`。
    #[test]
    #[ignore]
    fn live_check_against_env_url() {
        match check_once(&manifest_url()) {
            Ok(Some(m)) => {
                assert_eq!(m.version, "9.9.9");
                assert!(!m.notes.is_empty());
            }
            other => panic!("期望发现 9.9.9 新版，实际 {other:?}"),
        }
        // 地址不可达：返回 Err（自动检查静默、手动检查展示原因），不 panic。
        assert!(check_once("http://127.0.0.1:9/latest.json").is_err());
    }

    #[test]
    fn agent_builds_with_tls_connector() {
        // 回归：ureq native-tls feature 不自动成为默认后端，必须手动
        // tls_connector 配置，否则 HTTPS 报 UnknownScheme（0.1.1 真机故障）。
        let agent = build_agent().expect("TLS connector 应配置成功");
        // 用 https URL 构造请求不触发网络；真正的拉取见 ignored live 测试。
        let req = agent.get(DEFAULT_MANIFEST_URL);
        assert_eq!(req.url(), DEFAULT_MANIFEST_URL);
    }

    /// 真实 HTTPS 拉取验证（手动跑，需公网）：
    /// `cargo test -p txtlens-gpui -- --ignored live_https`。
    /// 证明线上 https 清单可拉取解析、不再报 UnknownScheme。
    #[test]
    #[ignore]
    fn live_https_check_against_production_manifest() {
        match check_once_for_version(DEFAULT_MANIFEST_URL, "0.0.1") {
            Ok(Some(m)) => {
                assert!(!m.version.is_empty());
                assert!(m.download_url.starts_with("https://"));
            }
            other => panic!("期望从线上 https 清单发现新版，实际 {other:?}"),
        }
    }

    #[test]
    fn installer_filename_from_url() {
        assert_eq!(
            installer_filename("https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.1.5.exe").unwrap(),
            "TxtLens-Setup-0.1.5.exe"
        );
        assert_eq!(
            installer_filename("https://example.com/a/B.EXE?x=1#y").unwrap(),
            "B.EXE"
        );
        assert!(installer_filename("http://example.com/a.exe").is_err());
        assert!(installer_filename("https://example.com/a.zip").is_err());
        assert!(installer_filename("https://example.com/").is_err());
        assert!(installer_filename("https://example.com/../evil.exe").is_err());
        assert!(installer_filename("https://example.com/a%2Fb.exe").is_err());
    }

    #[test]
    fn download_progress_percent_and_format() {
        let p = DownloadProgress {
            downloaded: 3_000_000,
            total: Some(6_000_000),
        };
        assert_eq!(p.percent(), Some(50.0));
        assert_eq!(
            DownloadProgress {
                downloaded: 10,
                total: None
            }
            .percent(),
            None
        );
        assert_eq!(
            DownloadProgress {
                downloaded: 10,
                total: Some(0)
            }
            .percent(),
            None
        );
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(6_000_000), "5.7 MB");
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 跨 64 字节块边界。
        assert_eq!(
            sha256_hex(&vec![b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn verify_installer_mz_and_sha() {
        let dir = std::env::temp_dir().join(format!("txtlens-gpui-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("setup.exe");
        std::fs::write(&path, b"MZhello").unwrap();
        let sha = sha256_hex(b"MZhello");
        assert!(verify_installer(&path, Some(&sha)).is_ok());
        assert!(verify_installer(&path, Some(&sha.to_uppercase())).is_ok());
        assert!(verify_installer(&path, None).is_ok());
        assert!(verify_installer(&path, Some(&"0".repeat(64))).is_err());
        std::fs::write(&path, b"PKzip").unwrap();
        assert!(verify_installer(&path, None).is_err());
        std::fs::write(&path, b"").unwrap();
        assert!(verify_installer(&path, None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_rejects_http_and_bad_sha_before_network() {
        // https 校验与 sha 格式校验都在发请求前，离线可测。
        assert!(download("http://example.com/a.exe", None, &|_| {}).is_err());
        assert!(download("https://example.com/a.zip", None, &|_| {}).is_err());
        assert!(download("https://example.com/a.exe", Some("xyz"), &|_| {}).is_err());
    }

    #[test]
    fn download_cancelled_before_start() {
        let cancel = std::sync::atomic::AtomicBool::new(true);
        let r = download_cancellable(
            "https://example.com/TxtLens-Setup.exe",
            None,
            &cancel,
            &|_| {},
        );
        assert!(matches!(r, Err(DownloadError::Cancelled)));
    }

    #[test]
    fn timeout_configs_tolerate_slow_networks() {
        // 真机故障：下载 connect 只有 10s（多 IP 时 ureq 还会再对半分），
        // 低配服务器/慢网直接 connection timed out 且无重试。
        assert!(MANIFEST_TIMEOUTS.connect >= std::time::Duration::from_secs(15));
        assert!(MANIFEST_TIMEOUTS.read >= std::time::Duration::from_secs(15));
        assert!(DOWNLOAD_TIMEOUTS.connect >= std::time::Duration::from_secs(15));
        // read 是单次读等待（分段），60s 无数据才判死；只要在持续
        // 下载就不设总时长上限，慢网下 4.5MB 也能下完。
        assert!(DOWNLOAD_TIMEOUTS.read >= std::time::Duration::from_secs(60));
        assert_eq!(DOWNLOAD_TIMEOUTS.overall, None);
    }

    #[test]
    fn retry_delays_increase_and_attempts_capped() {
        assert_eq!(MAX_ATTEMPTS, 3);
        assert_eq!(retry_delay(1), std::time::Duration::from_secs(1));
        assert_eq!(retry_delay(2), std::time::Duration::from_secs(3));
        assert!(retry_delay(2) > retry_delay(1));
    }

    #[test]
    fn retry_helper_retries_transient_then_succeeds() {
        let mut calls = 0;
        let mut delays = Vec::new();
        let result: Result<&str, AttemptError> = with_retry(
            &std::sync::atomic::AtomicBool::new(false),
            |d| delays.push(d),
            || {
                calls += 1;
                if calls < 3 {
                    Err(AttemptError::Retryable("连接超时".into()))
                } else {
                    Ok("ok")
                }
            },
        );
        assert_eq!(result.unwrap(), "ok");
        assert_eq!(calls, 3);
        assert_eq!(
            delays,
            vec![
                std::time::Duration::from_secs(1),
                std::time::Duration::from_secs(3)
            ]
        );
    }

    #[test]
    fn retry_helper_stops_on_fatal_and_cancel() {
        let mut calls = 0;
        let result: Result<(), AttemptError> = with_retry(
            &std::sync::atomic::AtomicBool::new(false),
            |_| panic!("致命错误不应等待重试"),
            || {
                calls += 1;
                Err(AttemptError::Fatal("校验失败".into()))
            },
        );
        assert!(matches!(result, Err(AttemptError::Fatal(_))));
        assert_eq!(calls, 1);

        let cancel = std::sync::atomic::AtomicBool::new(true);
        let result: Result<(), AttemptError> = with_retry(&cancel, |_| {}, || Ok(()));
        assert!(matches!(result, Err(AttemptError::Cancelled)));
    }

    #[test]
    fn http_status_retryability() {
        assert!(is_retryable_status(408));
        assert!(is_retryable_status(429));
        assert!(is_retryable_status(500));
        assert!(is_retryable_status(503));
        assert!(!is_retryable_status(400));
        assert!(!is_retryable_status(404));
    }

    #[test]
    fn friendly_network_error_distinguishes_timeout() {
        let timeout = friendly_network_error(
            "下载更新",
            "Connection Failed: Connect error: connection timed out (os error 10060)",
            Some("https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.5.2.exe"),
        );
        assert!(timeout.contains("连接超时"), "{timeout}");
        assert!(timeout.contains("已自动重试"), "{timeout}");
        assert!(timeout.contains("手动下载"), "{timeout}");
        assert!(
            timeout.contains("https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.5.2.exe"),
            "{timeout}"
        );

        let refused = friendly_network_error(
            "下载更新",
            "Connection Failed: Connect error: Connection refused",
            None,
        );
        assert!(refused.contains("连接失败"), "{refused}");
        assert!(!refused.contains("连接超时"), "{refused}");
    }

    /// 真实应用内下载验证（手动跑，需公网，会真下载约 6MB 安装包到临时
    /// 目录、校验 MZ 后删除）：`cargo test -p txtlens-gpui -- --ignored live_download`。
    #[test]
    #[ignore]
    fn live_download_installer_from_production() {
        let manifest = Manifest {
            version: "0.1.4".into(),
            notes: String::new(),
            download_url: "https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.1.4.exe".into(),
            published_at: String::new(),
            sha256: None,
        };
        let last = std::cell::Cell::new(0u64);
        let path = download_manifest(&manifest, &|p| last.set(p.downloaded))
            .expect("线上安装包应下载并通过 MZ 校验");
        assert!(
            last.get() > 1_000_000,
            "应有进度回调且下载量合理：{}",
            last.get()
        );
        assert!(verify_installer(&path, None).is_ok());
        let _ = std::fs::remove_file(&path);
    }
}
