//! 检查更新：拉取 latest.json 清单、版本比较、每天一次节流、跳过此版本。
//!
//! 设计（里程碑 6，发起人要求“弹提醒更新 + 版本号 + 更新内容”）：
//! - 清单格式 `{version, notes, download_url, published_at}`，默认地址在发起人
//!   自己的域名下（尚未部署，检查失败必须静默）；`TXTLENS_UPDATE_URL` 可覆盖。
//! - 启动时后台线程检查，每天最多一次；点「稍后提醒」后下次启动再提醒
//!   （绕过节流）；点「跳过此版本」后该版本不再弹（手动检查仍会显示）。
//! - 不做静默自动安装：「立即下载」应用内流式下载（进度/可取消）+ MZ 与
//!   可选 SHA256 校验，校验通过才启动安装程序由用户确认安装；下载/启动
//!   失败时弹窗报错并提供「用浏览器下载」兜底（0.1.5）。

use std::cmp::Ordering;
use std::path::PathBuf;

/// 默认更新清单地址（发起人域名，后续部署；不存在时检查静默失败）。
pub const DEFAULT_UPDATE_URL: &str = "https://tool.hiwenhua.cn/bigpad/latest.json";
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

/// 持久化状态（用户配置目录 update-state.json）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateState {
    /// 上次自动/手动检查完成时间（Unix 秒），None 为从未检查。
    pub last_check_unix: Option<u64>,
    /// 用户点过「跳过此版本」的版本号。
    pub skipped_version: Option<String>,
    /// 用户点过「稍后提醒」：下次启动绕过每天一次节流再检查并提醒。
    pub remind_next_launch: bool,
}

/// 一次检查的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    /// 已是最新（清单版本 <= 当前版本）。
    UpToDate,
    /// 发现新版本（是否弹窗由调用方结合跳过状态决定）。
    UpdateAvailable(Manifest),
    /// 检查失败（网络/解析）；自动检查时静默，手动检查时展示原因。
    Failed(String),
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

pub fn should_auto_check(state: &UpdateState, now_unix: u64) -> bool {
    if state.remind_next_launch {
        return true;
    }
    match state.last_check_unix {
        None => true,
        Some(last) => now_unix >= last && now_unix - last >= CHECK_INTERVAL_SECS,
    }
}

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

pub fn state_from_json(json: &str) -> UpdateState {
    UpdateState {
        last_check_unix: json_u64_field(json, "last_check_unix"),
        skipped_version: json_string_field(json, "skipped_version"),
        remind_next_launch: json_bool_field(json, "remind_next_launch").unwrap_or(false),
    }
}

pub fn state_file_path() -> Option<PathBuf> {
    let base = config_dir()?;
    Some(base.join("TxtLens").join("update-state.json"))
}

/// 平台配置目录（手写薄适配，只在 app 层）。
pub(crate) fn config_dir() -> Option<PathBuf> {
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

pub fn load_state() -> UpdateState {
    let Some(path) = state_file_path() else {
        return UpdateState::default();
    };
    if let Ok(text) = std::fs::read_to_string(&path) {
        return state_from_json(&text);
    }
    // 改名前（BigPad）的旧状态迁移：新路径不存在时读旧目录，
    // 下次 save_state 会写到新目录，旧文件保留不动。
    if let Some(base) = config_dir() {
        let legacy = base.join("BigPad").join("update-state.json");
        if let Ok(text) = std::fs::read_to_string(&legacy) {
            return state_from_json(&text);
        }
    }
    UpdateState::default()
}

pub fn save_state(state: &UpdateState) {
    let Some(path) = state_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, state_to_json(state));
}

pub fn update_url() -> String {
    // TXTLENS_UPDATE_URL 优先，兼容改名前的 BIGPAD_UPDATE_URL。
    for key in ["TXTLENS_UPDATE_URL", "BIGPAD_UPDATE_URL"] {
        if let Ok(url) = std::env::var(key) {
            if !url.trim().is_empty() {
                return url;
            }
        }
    }
    DEFAULT_UPDATE_URL.to_owned()
}

/// 构建带 TLS 后端的 HTTP agent。
///
/// ureq 的 `native-tls` feature 只提供 connector 类型，不会自动成为默认
/// TLS 后端；不手动 `tls_connector(...)` 配置的话，HTTPS 请求直接报
/// `Unknown Scheme: cannot make HTTPS request because no TLS backend is
/// configured`（0.1.1 真机故障，此前只测了 http 本地清单没暴露）。
fn build_agent() -> Result<ureq::Agent, String> {
    build_agent_with_timeouts(5, 5)
}

/// connect/read 分开设：清单拉取 5 秒速败；安装包下载读超时放宽，
/// 避免慢网络下 6MB 包被总超时误杀（ureq timeout_read 是单次读等待）。
fn build_agent_with_timeouts(connect_secs: u64, read_secs: u64) -> Result<ureq::Agent, String> {
    let connector = native_tls::TlsConnector::new().map_err(|e| format!("初始化 TLS 失败：{e}"))?;
    Ok(ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(connect_secs))
        .timeout_read(std::time::Duration::from_secs(read_secs))
        .timeout_write(std::time::Duration::from_secs(connect_secs))
        .tls_connector(std::sync::Arc::new(connector))
        .build())
}

pub fn check_now(current_version: &str) -> CheckOutcome {
    let url = update_url();
    let agent = match build_agent() {
        Ok(agent) => agent,
        Err(e) => return CheckOutcome::Failed(e),
    };
    let body = match agent
        .get(&url)
        .set("User-Agent", &format!("TxtLens/{current_version}"))
        .call()
    {
        Ok(resp) => match resp.into_string() {
            Ok(text) => text,
            Err(e) => return CheckOutcome::Failed(format!("读取更新清单失败：{e}")),
        },
        Err(ureq::Error::Status(code, _)) => {
            return CheckOutcome::Failed(format!("更新服务器返回 HTTP {code}"));
        }
        Err(e) => return CheckOutcome::Failed(format!("连接更新服务器失败：{e}")),
    };
    match parse_manifest(&body) {
        Ok(manifest) => {
            if is_newer(&manifest.version, current_version) {
                CheckOutcome::UpdateAvailable(manifest)
            } else {
                CheckOutcome::UpToDate
            }
        }
        Err(e) => CheckOutcome::Failed(e),
    }
}

// ---------- 应用内下载安装包（0.1.5） ----------

/// 下载进度（后台线程经通道回 UI）。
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

/// 下载结果错误：取消与失败分开，UI 对取消不报错、直接回弹窗。
#[derive(Debug)]
pub enum DownloadError {
    Cancelled,
    Failed(String),
}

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

/// 手写 SHA256（FIPS 180-4）：项目风格零新依赖（同手写 JSON/Markdown 解析），
/// 不引入 sha2 crate；正确性由已知向量单测锁定（含跨块边界）。
#[cfg(test)]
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

/// 校验下载好的安装包：大小 >0、MZ 头、清单给了 sha256 则强校验。
/// 分块读文件算哈希，不整文件读入内存。
pub fn verify_installer(
    path: &std::path::Path,
    expected_sha256: Option<&str>,
) -> Result<(), String> {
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

/// 流式下载安装包到系统临时目录，逐块回调进度，cancel 置位即中止并删
/// 临时文件。下载完成先校验（MZ/可选 SHA256）再返回路径；校验失败删文件。
/// 阻塞调用，须在后台线程跑。
pub fn download_installer(
    manifest: &Manifest,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: &dyn Fn(DownloadProgress),
) -> Result<PathBuf, DownloadError> {
    use std::io::{Read, Write};
    use std::sync::atomic::Ordering;
    if cancel.load(Ordering::Relaxed) {
        return Err(DownloadError::Cancelled);
    }
    let filename = installer_filename(&manifest.download_url).map_err(DownloadError::Failed)?;
    let dest = std::env::temp_dir().join(&filename);
    let agent = build_agent_with_timeouts(10, 30).map_err(DownloadError::Failed)?;
    let resp = match agent
        .get(&manifest.download_url)
        .set(
            "User-Agent",
            &format!("TxtLens/{}", env!("CARGO_PKG_VERSION")),
        )
        .call()
    {
        Ok(resp) => resp,
        Err(ureq::Error::Status(code, _)) => {
            return Err(DownloadError::Failed(format!("下载服务器返回 HTTP {code}")));
        }
        Err(e) => return Err(DownloadError::Failed(format!("连接下载服务器失败：{e}"))),
    };
    let total = resp
        .header("Content-Length")
        .and_then(|v| v.trim().parse::<u64>().ok());
    let mut reader = resp.into_reader();
    let mut file = std::fs::File::create(&dest)
        .map_err(|e| DownloadError::Failed(format!("创建临时文件失败：{e}")))?;
    let mut downloaded: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    let result = (|| -> Result<(), DownloadError> {
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(DownloadError::Cancelled);
            }
            let n = reader
                .read(&mut buf)
                .map_err(|e| DownloadError::Failed(format!("下载中断：{e}")))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])
                .map_err(|e| DownloadError::Failed(format!("写入临时文件失败：{e}")))?;
            downloaded += n as u64;
            on_progress(DownloadProgress { downloaded, total });
        }
        file.flush()
            .map_err(|e| DownloadError::Failed(format!("写入临时文件失败：{e}")))?;
        Ok(())
    })();
    drop(file);
    if let Err(e) = result {
        let _ = std::fs::remove_file(&dest);
        return Err(e);
    }
    if let Err(e) = verify_installer(&dest, manifest.sha256.as_deref()) {
        let _ = std::fs::remove_file(&dest);
        return Err(DownloadError::Failed(e));
    }
    Ok(dest)
}

/// 启动已校验的安装程序。Windows 直接运行 exe（用户在向导里确认安装，
/// 非静默）；macOS/Linux 无对应安装包形态，打开文件所在目录让用户处理。
pub fn launch_installer(path: &std::path::Path) -> Result<(), String> {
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
    /// 再 `TXTLENS_UPDATE_URL=http://127.0.0.1:8765/latest.json cargo test -p txtlens-app -- --ignored live_check`。
    #[test]
    #[ignore]
    fn live_check_against_env_url() {
        match check_now("0.1.0") {
            CheckOutcome::UpdateAvailable(m) => {
                assert_eq!(m.version, "9.9.9");
                assert!(!m.notes.is_empty());
            }
            other => panic!("期望发现 9.9.9 新版，实际 {other:?}"),
        }
        // 地址不可达：返回 Failed（自动检查静默、手动检查展示原因），不 panic。
        std::env::set_var("TXTLENS_UPDATE_URL", "http://127.0.0.1:9/latest.json");
        assert!(matches!(check_now("0.1.0"), CheckOutcome::Failed(_)));
    }

    #[test]
    fn agent_builds_with_tls_connector() {
        // 回归：ureq native-tls feature 不自动成为默认后端，必须手动
        // tls_connector 配置，否则 HTTPS 报 UnknownScheme（0.1.1 真机故障）。
        let agent = build_agent().expect("TLS connector 应配置成功");
        // 用 https URL 构造请求不触发网络；真正的拉取见 ignored live 测试。
        let req = agent.get(DEFAULT_UPDATE_URL);
        assert_eq!(req.url(), DEFAULT_UPDATE_URL);
    }

    /// 真实 HTTPS 拉取验证（手动跑，需公网）：
    /// `cargo test -p txtlens-app -- --ignored live_https`。
    /// 证明线上 https 清单可拉取解析、不再报 UnknownScheme。
    #[test]
    #[ignore]
    fn live_https_check_against_production_manifest() {
        std::env::remove_var("TXTLENS_UPDATE_URL");
        match check_now("0.0.1") {
            CheckOutcome::UpdateAvailable(m) => {
                assert!(!m.version.is_empty());
                assert!(m.download_url.starts_with("https://"));
            }
            other => panic!("期望从线上 https 清单发现新版，实际 {other:?}"),
        }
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
        let dir = std::env::temp_dir().join(format!("txtlens-test-{}", std::process::id()));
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
    fn download_cancelled_before_start() {
        let manifest = Manifest {
            version: "0.1.5".into(),
            notes: String::new(),
            download_url: "https://example.com/TxtLens-Setup.exe".into(),
            published_at: String::new(),
            sha256: None,
        };
        let cancel = std::sync::atomic::AtomicBool::new(true);
        let r = download_installer(&manifest, &cancel, &|_| {});
        assert!(matches!(r, Err(DownloadError::Cancelled)));
    }

    /// 真实应用内下载验证（手动跑，需公网，会真下载约 6MB 安装包到临时
    /// 目录、校验 MZ 后删除）：`cargo test -p txtlens-app -- --ignored live_download`。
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
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let last = std::cell::Cell::new(0u64);
        let path = download_installer(&manifest, &cancel, &|p| last.set(p.downloaded))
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
