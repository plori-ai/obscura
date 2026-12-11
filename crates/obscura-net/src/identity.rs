//! What the engine reports about itself and the host it runs on.
//!
//! Every surface that describes the browser or the machine reads this one
//! record: the `navigator` properties a page sees, the DevTools-protocol
//! answers (`Browser.getVersion`, `/json/version`) and the request headers
//! (`User-Agent`, the `Sec-CH-UA` client hints, `Accept-Language`). The values
//! are read from the real environment once, at the first use, so what a page
//! reads and what a server receives agree with each other and with the host.
//!
//! The formats follow Chrome on the same platform. The rules and the Chromium
//! sources they come from are given on each function.

use std::sync::OnceLock;

/// The Chrome major version whose behaviour the engine targets.
/// It is the version in the user agent and in the `Chromium` brand.
pub const CHROME_MAJOR: u32 = 152;

/// The full version of the Chrome 152 build the engine's behaviour is
/// measured against; reported as the full `Chromium` version.
pub const CHROME_FULL_VERSION: &str = "152.0.7977.30";

/// Whether pages are told the engine has a PDF viewer (`pdfViewerEnabled`
/// and the HTML Standard's fixed PDF plugin lists). The engine renders no
/// PDF, but every desktop Chrome reports these lists, and an empty list under
/// a Chrome user agent contradicts the rest of the identity.
pub const REPORT_PDF_VIEWER: bool = true;

static PDF_VIEWER_REPORT: OnceLock<bool> = OnceLock::new();

/// Fixes the PDF viewer report for this process before its first page, so a
/// test can check both outcomes of [`REPORT_PDF_VIEWER`].
#[doc(hidden)]
pub fn set_pdf_viewer_report(reported: bool) {
    let _ = PDF_VIEWER_REPORT.set(reported);
}

/// Whether this process reports a PDF viewer.
pub fn pdf_viewer_reported() -> bool {
    *PDF_VIEWER_REPORT.get().unwrap_or(&REPORT_PDF_VIEWER)
}

/// The browser and host description reported to pages and servers.
#[derive(Debug, Clone, PartialEq)]
pub struct Identity {
    /// `User-Agent` and `navigator.userAgent`.
    pub user_agent: String,
    /// `navigator.platform`.
    pub navigator_platform: String,
    /// `navigator.userAgentData.platform` and `Sec-CH-UA-Platform`.
    pub ua_platform: &'static str,
    /// The `platformVersion` high-entropy hint.
    pub ua_platform_version: String,
    /// The `architecture` high-entropy hint.
    pub architecture: &'static str,
    /// The `bitness` high-entropy hint.
    pub bitness: &'static str,
    /// `navigator.hardwareConcurrency`.
    pub hardware_concurrency: u32,
    /// `navigator.deviceMemory`, in GiB.
    pub device_memory: f64,
    /// The default locale: `navigator.language`, the ICU default locale and
    /// the first `Accept-Language` entry.
    pub locale: String,
}

static BROWSER_USER_AGENT: OnceLock<String> = OnceLock::new();
static IDENTITY: OnceLock<Identity> = OnceLock::new();

/// Sets the process-wide user agent a caller chose on the command line. The
/// browser-level protocol answers report it, as Chrome does for its
/// `--user-agent` switch; the client hints keep describing the engine.
pub fn set_browser_user_agent(user_agent: &str) {
    let _ = BROWSER_USER_AGENT.set(user_agent.to_string());
}

/// The browser-wide user agent: the command-line choice, else the engine's.
pub fn browser_user_agent() -> &'static str {
    BROWSER_USER_AGENT.get().map_or(identity().user_agent.as_str(), String::as_str)
}

/// The identity of this process, read from the host at the first call.
pub fn identity() -> &'static Identity {
    IDENTITY.get_or_init(|| {
        let machine = host_machine();
        Identity {
            user_agent: user_agent_for(UNIFIED_PLATFORM),
            navigator_platform: navigator_platform(&machine),
            ua_platform: UA_PLATFORM,
            ua_platform_version: platform_version(),
            architecture: architecture_for(&machine),
            bitness: bitness_for(&machine),
            hardware_concurrency: hardware_concurrency(),
            device_memory: device_memory_gib(physical_memory_bytes()),
            locale: locale_from_env(|name| std::env::var(name).ok()),
        }
    })
}

// Chrome's frozen per-OS token (user_agent_utils.cc GetUnifiedPlatform), on every Linux architecture.
#[cfg(target_os = "macos")]
const UNIFIED_PLATFORM: &str = "Macintosh; Intel Mac OS X 10_15_7";
#[cfg(target_os = "windows")]
const UNIFIED_PLATFORM: &str = "Windows NT 10.0; Win64; x64";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const UNIFIED_PLATFORM: &str = "X11; Linux x86_64";

#[cfg(target_os = "macos")]
const UA_PLATFORM: &str = "macOS";
#[cfg(target_os = "windows")]
const UA_PLATFORM: &str = "Windows";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const UA_PLATFORM: &str = "Linux";

/// The reduced Chrome user agent: the product token carries only the major
/// version, followed by `.0.0.0`.
fn user_agent_for(platform: &str) -> String {
    format!(
        "Mozilla/5.0 ({platform}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{CHROME_MAJOR}.0.0.0 Safari/537.36"
    )
}

/// Blink's `NavigatorID::platform`: `MacIntel` on macOS, `Win32` on Windows,
/// and the `uname` system name and machine elsewhere (`Linux x86_64`).
#[cfg(target_os = "macos")]
fn navigator_platform(_machine: &str) -> String {
    "MacIntel".to_string()
}
#[cfg(target_os = "windows")]
fn navigator_platform(_machine: &str) -> String {
    "Win32".to_string()
}
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn navigator_platform(machine: &str) -> String {
    let sysname = host_sysname();
    if machine.is_empty() { sysname } else { format!("{sysname} {machine}") }
}

#[cfg(unix)]
fn uname_field(pick: fn(&libc::utsname) -> &[libc::c_char]) -> String {
    let mut name: libc::utsname = unsafe { std::mem::zeroed() };
    if unsafe { libc::uname(&mut name) } != 0 {
        return String::new();
    }
    let field = pick(&name);
    let bytes: Vec<u8> = field.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn host_sysname() -> String {
    uname_field(|name| &name.sysname)
}

#[cfg(unix)]
fn host_machine() -> String {
    uname_field(|name| &name.machine)
}
#[cfg(not(unix))]
fn host_machine() -> String {
    std::env::consts::ARCH.to_string()
}

/// Chrome's `GetCpuArchitecture` on POSIX: `arm` for an ARM machine name,
/// `x86` otherwise.
fn architecture_for(machine: &str) -> &'static str {
    if machine.starts_with("arm") || machine.starts_with("aarch64") { "arm" } else { "x86" }
}

/// Chrome's `GetCpuBitness` on POSIX: `64` when the machine name contains it.
fn bitness_for(machine: &str) -> &'static str {
    if machine.contains("64") { "64" } else { "32" }
}

/// Chrome's `GetPlatformVersion`: the empty string on Linux, the OS version as
/// `major.minor.bugfix` on macOS. On Windows Chrome reads a registry contract
/// version, which the engine does not read; it reports the empty string.
#[cfg(target_os = "macos")]
fn platform_version() -> String {
    let mut buffer = [0u8; 64];
    let mut length = buffer.len();
    let name = c"kern.osproductversion";
    let status = unsafe {
        libc::sysctlbyname(name.as_ptr(), buffer.as_mut_ptr().cast(), &mut length, std::ptr::null_mut(), 0)
    };
    if status != 0 {
        return String::new();
    }
    let raw = String::from_utf8_lossy(&buffer[..length]).trim_end_matches('\0').to_string();
    let mut parts: Vec<&str> = raw.split('.').collect();
    parts.resize(3, "0");
    parts.join(".")
}
#[cfg(not(target_os = "macos"))]
fn platform_version() -> String {
    String::new()
}

/// Chromium's `SysInfo::NumberOfProcessors` on Linux: the configured CPU
/// count restricted to the process's affinity mask. Chrome does not apply a
/// cgroup CPU quota here.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn hardware_concurrency() -> u32 {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    let status = unsafe { libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) };
    if status == 0 {
        let count = unsafe { libc::CPU_COUNT(&set) };
        if count > 0 {
            return count as u32;
        }
    }
    let configured = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_CONF) };
    configured.max(1) as u32
}
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn hardware_concurrency() -> u32 {
    std::thread::available_parallelism().map_or(1, |count| count.get() as u32)
}

/// Total physical memory, as Chromium's `SysInfo::AmountOfTotalPhysicalMemory`
/// reads it (`sysconf(_SC_PHYS_PAGES)` times the page size on POSIX).
#[cfg(unix)]
fn physical_memory_bytes() -> u64 {
    let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if pages <= 0 || page_size <= 0 {
        return 0;
    }
    pages as u64 * page_size as u64
}
#[cfg(windows)]
fn physical_memory_bytes() -> u64 {
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut status: MemoryStatusEx = unsafe { std::mem::zeroed() };
    status.length = std::mem::size_of::<MemoryStatusEx>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return 0;
    }
    status.total_phys
}

/// Chromium's `ApproximatedDeviceMemory` (desktop): the memory in MiB is
/// rounded to the nearer of the two powers of two around it (the lower one on
/// a tie), converted to GiB and clamped to [2, 32]; the limits are Chromium's
/// (crbug.com/454354290). Unknown memory reports the lower limit.
pub fn device_memory_gib(physical_bytes: u64) -> f64 {
    const MIN_GIB: f64 = 2.0;
    const MAX_GIB: f64 = 32.0;
    let mib = physical_bytes / (1024 * 1024);
    if mib == 0 {
        return MIN_GIB;
    }
    let power = 63 - mib.leading_zeros();
    let lower = 1u64 << power;
    let upper = lower << 1;
    let nearest = if mib - lower <= upper - mib { lower } else { upper };
    (nearest as f64 / 1024.0).clamp(MIN_GIB, MAX_GIB)
}

/// The default locale from the environment, in the order GLib and therefore
/// Chrome on Linux read it: the first non-empty of `LANGUAGE` (a colon list,
/// first usable entry), `LC_ALL`, `LC_MESSAGES` and `LANG`. A POSIX locale
/// name `ll_CC.codeset@modifier` becomes the language tag `ll-CC`; `C` and
/// `POSIX` name no language. The fallback is `en-US`, as in Chrome.
pub fn locale_from_env(var: impl Fn(&str) -> Option<String>) -> String {
    for name in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        let Some(value) = var(name).filter(|value| !value.trim().is_empty()) else { continue };
        if let Some(tag) = value.split(':').find_map(language_tag) {
            return tag;
        }
        // As in GLib, the first non-empty variable decides even when it names no language.
        break;
    }
    "en-US".to_string()
}

/// Converts a POSIX locale name to a BCP 47 language tag, or `None` when it
/// names no language.
fn language_tag(posix: &str) -> Option<String> {
    let name = posix.trim();
    let name = name.split(['.', '@']).next().unwrap_or("");
    if name.is_empty() || name == "C" || name == "POSIX" {
        return None;
    }
    let mut parts = name.split(['_', '-']);
    let language = parts.next()?;
    if !(2..=3).contains(&language.len()) || !language.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let mut tag = language.to_ascii_lowercase();
    if let Some(region) = parts.next() {
        let valid = (region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic()))
            || (region.len() == 3 && region.bytes().all(|b| b.is_ascii_digit()));
        if !valid {
            return None;
        }
        tag.push('-');
        tag.push_str(&region.to_ascii_uppercase());
    }
    Some(tag)
}

/// The language list Chrome sends in `Accept-Language` for a locale: the tag,
/// then its base language when the tag has a region (`en-US` gives `en-US`,
/// `en`).
pub fn languages_for(locale: &str) -> Vec<String> {
    let mut languages = vec![locale.to_string()];
    if let Some((base, _)) = locale.split_once('-') {
        if !base.is_empty() {
            languages.push(base.to_string());
        }
    }
    languages
}

/// The `Accept-Language` header for a language list, with Chromium's q-value
/// rule (net/http/http_util.cc, GenerateAcceptLanguageHeader): the first entry
/// has the implicit q=1.0, each next one 0.1 less, never below 0.1.
pub fn accept_language_for(languages: &[String]) -> String {
    let mut header = String::new();
    let mut q10 = 10u32;
    for language in languages {
        if q10 == 10 {
            header.push_str(language);
        } else {
            header.push_str(&format!(",{language};q=0.{q10}"));
        }
        if q10 > 1 {
            q10 -= 1;
        }
    }
    header
}

/// One brand of `navigator.userAgentData` and `Sec-CH-UA`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Brand {
    pub brand: String,
    pub version: String,
}

impl Identity {
    /// `navigator.appVersion`: the user agent without its `Mozilla/` prefix.
    pub fn app_version(&self) -> String {
        app_version_for(&self.user_agent)
    }

    /// The `product` field of `Browser.getVersion`.
    pub fn product(&self) -> String {
        format!("Chrome/{CHROME_MAJOR}.0.0.0")
    }

    /// The `uaFullVersion` high-entropy hint.
    pub fn ua_full_version(&self) -> String {
        CHROME_FULL_VERSION.to_string()
    }

    /// The default `navigator.languages`: the locale alone, as Chrome lists
    /// its accept-language preference.
    pub fn languages(&self) -> Vec<String> {
        vec![self.locale.clone()]
    }

    /// The default `Accept-Language` header, from the expanded list.
    pub fn accept_language(&self) -> String {
        accept_language_for(&languages_for(&self.locale))
    }

    /// The low-entropy brand list (`navigator.userAgentData.brands`).
    pub fn brands(&self) -> Vec<Brand> {
        self.brand_list(false)
    }

    /// The `fullVersionList` high-entropy hint.
    pub fn full_version_list(&self) -> Vec<Brand> {
        self.brand_list(true)
    }

    /// Chromium's `GenerateBrandVersionList` for a build with Chromium
    /// branding (user_agent_utils.cc, `GetUserAgentBrandList`: no product
    /// brand): the GREASE brand and `Chromium`, seeded by the major version.
    /// The GREASE brand is `Not` + c[seed % 11] + `A` + c[(seed + 1) % 11] +
    /// `Brand` with version ["8", "99", "24"][seed % 3]; a two-entry list is
    /// placed by `GetRandomOrder` as order {seed % 2, (seed + 1) % 2}, entry i
    /// at position order[i].
    fn brand_list(&self, full: bool) -> Vec<Brand> {
        const GREASE_CHARS: [char; 11] = [' ', '(', ':', '-', '.', '/', ')', ';', '=', '?', '_'];
        const GREASE_VERSIONS: [&str; 3] = ["8", "99", "24"];
        let seed = CHROME_MAJOR as usize;
        let grease_version = GREASE_VERSIONS[seed % 3];
        let list = [
            Brand {
                brand: format!("Not{}A{}Brand", GREASE_CHARS[seed % 11], GREASE_CHARS[(seed + 1) % 11]),
                version: if full { format!("{grease_version}.0.0.0") } else { grease_version.to_string() },
            },
            Brand {
                brand: "Chromium".to_string(),
                version: if full { CHROME_FULL_VERSION.to_string() } else { CHROME_MAJOR.to_string() },
            },
        ];
        let order = [seed % 2, (seed + 1) % 2];
        let mut placed: Vec<Option<Brand>> = vec![None, None];
        for (index, brand) in list.into_iter().enumerate() {
            placed[order[index]] = Some(brand);
        }
        placed.into_iter().flatten().collect()
    }

    /// The `Sec-CH-UA` header value.
    pub fn sec_ch_ua(&self) -> String {
        sec_ch_ua_for(&self.brands())
    }

    /// The `Sec-CH-UA-Platform` header value.
    pub fn sec_ch_ua_platform(&self) -> String {
        format!("\"{}\"", self.ua_platform)
    }

    /// The values the page-facing `navigator` reads, as JSON.
    pub fn page_json(&self) -> serde_json::Value {
        serde_json::json!({
            "userAgent": self.user_agent,
            "platform": self.navigator_platform,
            "uaPlatform": self.ua_platform,
            "uaPlatformVersion": self.ua_platform_version,
            "architecture": self.architecture,
            "bitness": self.bitness,
            "brands": self.brands(),
            "fullVersionList": self.full_version_list(),
            "uaFullVersion": self.ua_full_version(),
            "hardwareConcurrency": self.hardware_concurrency,
            "deviceMemory": self.device_memory,
            "locale": self.locale,
            "languages": self.languages(),
            "pdfViewer": pdf_viewer_reported(),
        })
    }
}

/// The low-entropy client hints a request carries (`Sec-CH-UA`,
/// `Sec-CH-UA-Mobile`, `Sec-CH-UA-Platform`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientHints {
    pub sec_ch_ua: String,
    pub mobile: bool,
    pub platform: String,
}

impl ClientHints {
    /// The hints that describe the engine.
    pub fn engine() -> Self {
        let id = identity();
        ClientHints { sec_ch_ua: id.sec_ch_ua(), mobile: false, platform: id.sec_ch_ua_platform() }
    }

    /// The hints a protocol `userAgentMetadata` describes.
    pub fn from_metadata(metadata: &serde_json::Value) -> Self {
        let brands: Vec<Brand> = metadata["brands"].as_array().into_iter().flatten()
            .map(|brand| Brand {
                brand: brand["brand"].as_str().unwrap_or_default().to_string(),
                version: brand["version"].as_str().unwrap_or_default().to_string(),
            })
            .collect();
        ClientHints {
            sec_ch_ua: sec_ch_ua_for(&brands),
            mobile: metadata["mobile"].as_bool().unwrap_or(false),
            platform: format!("\"{}\"", metadata["platform"].as_str().unwrap_or_default()),
        }
    }

    /// The header name and value pairs, in Chrome's order.
    pub fn headers(&self) -> [(&'static str, String); 3] {
        [
            ("sec-ch-ua", self.sec_ch_ua.clone()),
            ("sec-ch-ua-mobile", if self.mobile { "?1" } else { "?0" }.to_string()),
            ("sec-ch-ua-platform", self.platform.clone()),
        ]
    }
}

/// Whether a URL is potentially trustworthy (Secure Contexts, section 3.1):
/// Chrome sends the user-agent client hints only to such URLs. https and wss,
/// file, loopback addresses and `localhost` names qualify.
pub fn is_potentially_trustworthy(url: &url::Url) -> bool {
    match url.scheme() {
        "https" | "wss" | "file" => true,
        "http" | "ws" => match url.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            Some(url::Host::Domain(name)) => {
                let name = name.trim_end_matches('.').to_ascii_lowercase();
                name == "localhost" || name.ends_with(".localhost")
            }
            None => false,
        },
        _ => false,
    }
}

/// The protocol a document arrived over, as `chrome.loadTimes()` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct DocumentProtocol {
    /// net's `HttpConnectionInfoToString`: `http/1.0`, `http/1.1`, `h2`, `h3`.
    pub connection_info: String,
    /// Whether TLS negotiated the protocol by ALPN.
    pub alpn_negotiated: bool,
}

impl DocumentProtocol {
    /// From an HTTP version's `Debug` text (`HTTP/1.1`) and the URL scheme;
    /// the engine's TLS clients offer ALPN on every https connection.
    pub fn from_version(version_debug: &str, https: bool) -> Self {
        let connection_info = match version_debug {
            "HTTP/1.0" => "http/1.0",
            "HTTP/1.1" => "http/1.1",
            "HTTP/2.0" => "h2",
            "HTTP/3.0" => "h3",
            _ => "unknown",
        };
        DocumentProtocol { connection_info: connection_info.to_string(), alpn_negotiated: https && connection_info != "unknown" }
    }
}

/// `navigator.appVersion` for a user agent string.
pub fn app_version_for(user_agent: &str) -> String {
    user_agent.strip_prefix("Mozilla/").unwrap_or(user_agent).to_string()
}

/// Serializes a brand list as a structured-header list, as in `Sec-CH-UA`.
pub fn sec_ch_ua_for(brands: &[Brand]) -> String {
    brands
        .iter()
        .map(|brand| format!("\"{}\";v=\"{}\"", brand.brand, brand.version))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether the host has a network connection, by Chromium's Linux rule
/// (net/base/address_tracker_linux.cc): a link that is not loopback is up,
/// has carrier (lower up) and is running. Tunnel links do not count. Read at
/// each call, so a document sees the state at its start.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn network_online() -> bool {
    const IFF_LOWER_UP: libc::c_uint = 0x10000;
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return true;
    }
    let mut online = false;
    let mut cursor = list;
    while !cursor.is_null() {
        let entry = unsafe { &*cursor };
        let flags = entry.ifa_flags;
        let required = libc::IFF_UP as libc::c_uint | libc::IFF_RUNNING as libc::c_uint | IFF_LOWER_UP;
        let name = unsafe { std::ffi::CStr::from_ptr(entry.ifa_name) }.to_string_lossy();
        if flags & libc::IFF_LOOPBACK as libc::c_uint == 0 && flags & required == required && !name.starts_with("tun") {
            online = true;
            break;
        }
        cursor = entry.ifa_next;
    }
    unsafe { libc::freeifaddrs(list) };
    online
}
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn network_online() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_agent_is_the_reduced_chrome_form() {
        assert_eq!(
            user_agent_for("X11; Linux x86_64"),
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/152.0.0.0 Safari/537.36"
        );
        assert_eq!(app_version_for(&user_agent_for("X11; Linux x86_64")),
            "5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/152.0.0.0 Safari/537.36");
    }

    #[test]
    fn brands_follow_the_chromium_grease_and_order_for_the_major_version() {
        let id = identity();
        assert_eq!(id.sec_ch_ua(), r#""Not?A_Brand";v="24", "Chromium";v="152""#);
        let full = id.full_version_list();
        assert_eq!(full.iter().map(|b| (b.brand.as_str(), b.version.as_str())).collect::<Vec<_>>(),
            vec![("Not?A_Brand", "24.0.0.0"), ("Chromium", "152.0.7977.30")]);
        assert_eq!(id.ua_full_version(), "152.0.7977.30");
    }

    #[test]
    fn device_memory_rounds_to_the_nearer_power_of_two_within_chromium_limits() {
        let gib = 1024 * 1024 * 1024u64;
        assert_eq!(device_memory_gib(15 * gib), 16.0);
        assert_eq!(device_memory_gib(12 * gib), 8.0);
        assert_eq!(device_memory_gib(13 * gib), 16.0);
        assert_eq!(device_memory_gib(gib), 2.0);
        assert_eq!(device_memory_gib(256 * gib), 32.0);
        assert_eq!(device_memory_gib(0), 2.0);
    }

    #[test]
    fn locale_comes_from_the_first_set_variable_in_glib_order() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| {
            pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
        };
        assert_eq!(locale_from_env(env(&[])), "en-US");
        assert_eq!(locale_from_env(env(&[("LANG", "de_DE.UTF-8")])), "de-DE");
        assert_eq!(locale_from_env(env(&[("LANG", "C.UTF-8")])), "en-US");
        assert_eq!(locale_from_env(env(&[("LANG", "POSIX")])), "en-US");
        assert_eq!(locale_from_env(env(&[("LANGUAGE", "fr_CA:de"), ("LANG", "de_DE.UTF-8")])), "fr-CA");
        assert_eq!(locale_from_env(env(&[("LANGUAGE", ""), ("LC_ALL", "ja_JP.eucJP"), ("LANG", "de_DE")])), "ja-JP");
        assert_eq!(locale_from_env(env(&[("LC_MESSAGES", "pt_BR@latin"), ("LANG", "de_DE")])), "pt-BR");
        assert_eq!(locale_from_env(env(&[("LANG", "es_419.UTF-8")])), "es-419");
        assert_eq!(locale_from_env(env(&[("LANG", "sr")])), "sr");
    }

    #[test]
    fn accept_language_uses_decreasing_q_values() {
        assert_eq!(accept_language_for(&languages_for("en-US")), "en-US,en;q=0.9");
        assert_eq!(accept_language_for(&languages_for("fr")), "fr");
        let many: Vec<String> = (0..12).map(|i| format!("l{i}")).collect();
        assert!(accept_language_for(&many).ends_with("l10;q=0.1,l11;q=0.1"));
    }

    #[test]
    fn only_potentially_trustworthy_urls_get_client_hints() {
        let trusted = |u: &str| is_potentially_trustworthy(&url::Url::parse(u).unwrap());
        assert!(trusted("https://example.com/") && trusted("wss://example.com/") && trusted("file:///tmp/a"));
        assert!(trusted("http://127.0.0.1:8080/") && trusted("http://127.9.9.9/") && trusted("http://[::1]/"));
        assert!(trusted("http://localhost/") && trusted("http://app.localhost./"));
        assert!(!trusted("http://example.com/") && !trusted("http://10.0.0.1/") && !trusted("ws://example.com/"));
        assert!(!trusted("http://localhost.example.com/") && !trusted("data:text/plain,a"));
    }

    #[test]
    fn architecture_and_bitness_follow_the_machine_name() {
        assert_eq!((architecture_for("x86_64"), bitness_for("x86_64")), ("x86", "64"));
        assert_eq!((architecture_for("aarch64"), bitness_for("aarch64")), ("arm", "64"));
        assert_eq!((architecture_for("armv7l"), bitness_for("armv7l")), ("arm", "32"));
        assert_eq!((architecture_for("i686"), bitness_for("i686")), ("x86", "32"));
    }
}
