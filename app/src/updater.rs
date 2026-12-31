//! Atualizador nativo leve via GitHub Releases API (`releases/latest`), com comparação
//! SemVer e verificação SHA-256 em Rust puro (sem dependências externas adicionais).

use std::cmp::Ordering;
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use url::Url;

pub const DEFAULT_GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/Guga2111/idle-hub-macos/releases/latest";
pub const DEFAULT_GITHUB_RELEASES_WEB: &str =
    "https://github.com/Guga2111/idle-hub-macos/releases/latest";
pub const UPDATE_URL_ENV_VAR: &str = "IDLE_HUB_UPDATE_URL";
pub const LOCAL_APP_ENV_VAR: &str = "IDLE_HUB_LOCAL_APP";
pub const CURRENT_APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Metadados de um build local mais novo em `dist/Idle Hub.app` pronto para instalação em 1 clique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalBuildInfo {
    pub app_bundle_path: PathBuf,
    pub binary_sha256: String,
    pub modified_epoch_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl SemVer {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        let stripped = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        if stripped.is_empty() {
            return Err("versão vazia".to_string());
        }
        let without_build = stripped.split('+').next().unwrap_or(stripped);
        let (core, pre) = match without_build.split_once('-') {
            Some((c, p)) if !p.trim().is_empty() => (c, Some(p.trim().to_string())),
            Some((c, _)) => (c, None),
            None => (without_build, None),
        };
        let parts: Vec<&str> = core.split('.').collect();
        if parts.is_empty() || parts.len() > 3 {
            return Err(format!("formato SemVer inválido: '{raw}'"));
        }
        let parse_num = |idx: usize| -> Result<u64, String> {
            match parts.get(idx) {
                Some(part) if !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()) => part
                    .parse::<u64>()
                    .map_err(|_| format!("componente SemVer inválido em '{raw}'")),
                None => Ok(0),
                _ => Err(format!("componente SemVer inválido em '{raw}'")),
            }
        };
        Ok(Self {
            major: parse_num(0)?,
            minor: parse_num(1)?,
            patch: parse_num(2)?,
            pre,
        })
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                // Versão estável é maior que pré-lançamento do mesmo número.
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_prerelease(a, b),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let mut a_parts = a.split('.');
    let mut b_parts = b.split('.');
    loop {
        match (a_parts.next(), b_parts.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ap), Some(bp)) => {
                let ord = match (ap.parse::<u64>(), bp.parse::<u64>()) {
                    (Ok(an), Ok(bn)) => an.cmp(&bn),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => ap.cmp(bp),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

/// Compara duas versões SemVer (`v0.3.0`, `0.4.0`, `0.4.0-rc.1`).
pub fn compare_versions(a: &str, b: &str) -> Result<Ordering, String> {
    let va = SemVer::parse(a)?;
    let vb = SemVer::parse(b)?;
    Ok(va.cmp(&vb))
}

/// Retorna `true` se `candidate` for estritamente mais nova que `current`.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    compare_versions(candidate, current).is_ok_and(|ord| ord == Ordering::Greater)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub version: String,
    pub tag_name: String,
    pub release_notes: String,
    pub html_url: String,
    pub dmg_asset: Option<ReleaseAsset>,
    pub sha256_asset: Option<ReleaseAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateCheckOutcome {
    UpToDate { current_version: String },
    UpdateAvailable(UpdateInfo),
}

#[derive(Debug, Deserialize)]
struct GitHubReleaseWire {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAssetWire>,
}

#[derive(Debug, Deserialize)]
struct GitHubAssetWire {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// URL efetiva da API de atualizações (permite override via `IDLE_HUB_UPDATE_URL`).
pub fn effective_update_api_url() -> String {
    if let Ok(raw) = env::var(UPDATE_URL_ENV_VAR) {
        if let Some(valid) = validate_update_url(&raw) {
            return valid;
        }
    }
    DEFAULT_GITHUB_RELEASES_API.to_string()
}

pub fn validate_update_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).ok()?;
    let host = parsed.host_str()?;
    let is_loopback = matches!(host, "127.0.0.1" | "localhost" | "::1");
    if parsed.scheme() == "https" || (parsed.scheme() == "http" && is_loopback) {
        Some(parsed.to_string())
    } else {
        None
    }
}

pub fn updates_cache_dir() -> PathBuf {
    if let Ok(home) = env::var("HOME") {
        PathBuf::from(home)
            .join("Library")
            .join("Caches")
            .join("IdleHub")
            .join("updates")
    } else {
        env::temp_dir().join("idle-hub-updates")
    }
}

/// Interpreta o JSON de `releases/latest` do GitHub e escolhe os assets `.dmg` e `.sha256`.
pub fn parse_github_release_json(
    current_version: &str,
    body: &str,
) -> Result<UpdateCheckOutcome, String> {
    let release: GitHubReleaseWire = serde_json::from_str(body)
        .map_err(|err| format!("resposta de atualização inválida: {err}"))?;

    if release.draft || release.prerelease {
        return Ok(UpdateCheckOutcome::UpToDate {
            current_version: current_version.to_string(),
        });
    }

    let parsed_ver = SemVer::parse(&release.tag_name)?;
    let normalized_version = format!(
        "{}.{}.{}{}",
        parsed_ver.major,
        parsed_ver.minor,
        parsed_ver.patch,
        parsed_ver
            .pre
            .as_deref()
            .map(|p| format!("-{p}"))
            .unwrap_or_default()
    );

    if !is_newer_version(current_version, &release.tag_name) {
        return Ok(UpdateCheckOutcome::UpToDate {
            current_version: current_version.to_string(),
        });
    }

    let dmg_assets: Vec<ReleaseAsset> = release
        .assets
        .iter()
        .filter(|a| {
            a.name.to_ascii_lowercase().ends_with(".dmg")
                && validate_update_url(&a.browser_download_url).is_some()
        })
        .map(|a| ReleaseAsset {
            name: a.name.clone(),
            browser_download_url: a.browser_download_url.clone(),
            size: a.size,
        })
        .collect();

    let dmg_asset = select_preferred_dmg_asset(&dmg_assets);

    let sha256_asset = select_matching_sha256_asset(&release.assets, dmg_asset.as_ref());

    let html_url = release
        .html_url
        .as_deref()
        .and_then(validate_update_url)
        .unwrap_or_else(|| DEFAULT_GITHUB_RELEASES_WEB.to_string());

    Ok(UpdateCheckOutcome::UpdateAvailable(UpdateInfo {
        version: normalized_version,
        tag_name: release.tag_name,
        release_notes: release
            .body
            .unwrap_or_default()
            .trim()
            .chars()
            .take(4000)
            .collect(),
        html_url,
        dmg_asset,
        sha256_asset,
    }))
}

fn select_preferred_dmg_asset(assets: &[ReleaseAsset]) -> Option<ReleaseAsset> {
    if assets.is_empty() {
        return None;
    }
    let arch_hints: &[&str] = if cfg!(target_arch = "aarch64") {
        &["arm64", "aarch64", "apple-silicon", "universal"]
    } else {
        &["x86_64", "intel", "universal"]
    };
    for hint in arch_hints {
        if let Some(found) = assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().contains(hint))
        {
            return Some(found.clone());
        }
    }
    assets.first().cloned()
}

fn select_matching_sha256_asset(
    assets: &[GitHubAssetWire],
    dmg: Option<&ReleaseAsset>,
) -> Option<ReleaseAsset> {
    let candidates: Vec<ReleaseAsset> = assets
        .iter()
        .filter(|a| {
            let lower = a.name.to_ascii_lowercase();
            (lower.ends_with(".sha256")
                || lower.ends_with(".sha256.txt")
                || lower == "sha256sums"
                || lower == "sha256sums.txt")
                && validate_update_url(&a.browser_download_url).is_some()
        })
        .map(|a| ReleaseAsset {
            name: a.name.clone(),
            browser_download_url: a.browser_download_url.clone(),
            size: a.size,
        })
        .collect();

    if let Some(dmg) = dmg {
        let exact = format!("{}.sha256", dmg.name.to_ascii_lowercase());
        if let Some(found) = candidates
            .iter()
            .find(|a| a.name.to_ascii_lowercase() == exact)
        {
            return Some(found.clone());
        }
        let stem = dmg
            .name
            .strip_suffix(".dmg")
            .unwrap_or(&dmg.name)
            .to_ascii_lowercase();
        if let Some(found) = candidates
            .iter()
            .find(|a| a.name.to_ascii_lowercase().contains(&stem))
        {
            return Some(found.clone());
        }
    }
    candidates.first().cloned()
}

// ---------------------------------------------------------------------------
// SHA-256 em Rust puro (FIPS 180-4)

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

struct Sha256Hasher {
    state: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_len: u64,
}

impl Sha256Hasher {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buffer: [0u8; 64],
            buffer_len: 0,
            total_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buffer_len > 0 {
            let take = (64 - self.buffer_len).min(data.len());
            self.buffer[self.buffer_len..self.buffer_len + take].copy_from_slice(&data[..take]);
            self.buffer_len += take;
            data = &data[take..];
            if self.buffer_len == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffer_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffer_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buffer[self.buffer_len] = 0x80;
        self.buffer_len += 1;

        if self.buffer_len > 56 {
            self.buffer[self.buffer_len..64].fill(0);
            let block = self.buffer;
            self.compress(&block);
            self.buffer.fill(0);
            self.buffer_len = 0;
        } else {
            self.buffer[self.buffer_len..56].fill(0);
        }
        self.buffer[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buffer;
        self.compress(&block);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
        }
        out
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

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256Hasher::new();
    hasher.update(data);
    hasher.finalize()
}

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256_bytes(data);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path)
        .map_err(|err| format!("falha ao abrir arquivo para verificar SHA-256: {err}"))?;
    let mut hasher = Sha256Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|err| format!("falha ao ler arquivo para SHA-256: {err}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    Ok(out)
}

/// Extrai um hash SHA-256 (64 caracteres hexadecimais) de um arquivo `.sha256` / `SHA256SUMS`.
pub fn parse_sha256_file(content: &str, expected_filename: Option<&str>) -> Option<String> {
    let mut fallback: Option<String> = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(first) = parts.next() else {
            continue;
        };
        if !is_valid_sha256_hex(first) {
            continue;
        }
        let hash = first.to_ascii_lowercase();
        let rest_name = parts
            .next()
            .map(|s| s.trim_start_matches('*').trim_start_matches("./"));

        if let Some(expected) = expected_filename {
            if let Some(name) = rest_name {
                let base = Path::new(name)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(name);
                if base.eq_ignore_ascii_case(expected) {
                    return Some(hash);
                }
            }
        }
        if fallback.is_none() {
            fallback = Some(hash);
        }
    }
    fallback
}

fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn verify_file_sha256(file_path: &Path, expected_sha256_hex: &str) -> Result<(), String> {
    let expected = expected_sha256_hex.trim().to_ascii_lowercase();
    if !is_valid_sha256_hex(&expected) {
        return Err("arquivo .sha256 inválido ou incompleto".to_string());
    }
    let actual = sha256_file(file_path)?;
    if actual != expected {
        return Err(format!(
            "verificação SHA-256 falhou (esperado {}…, obtido {}…)",
            &expected[..12],
            &actual[..12]
        ));
    }
    Ok(())
}

/// Caminho padrão do bundle compilado localmente (`<repo>/dist/Idle Hub.app` ou `IDLE_HUB_LOCAL_APP`).
pub fn default_local_app_bundle_path() -> Option<PathBuf> {
    if let Ok(raw) = env::var(LOCAL_APP_ENV_VAR) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent()?;
    Some(repo_root.join("dist").join("Idle Hub.app"))
}

fn file_modified_epoch_secs(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// Verifica de forma leve (`stat` antes de hash) se existe um build local mais novo em `candidate_app`
/// comparado ao executável atual `current_exe`.
pub fn detect_local_build_update_between(
    current_exe: &Path,
    candidate_app: &Path,
) -> Option<LocalBuildInfo> {
    let candidate_exe = candidate_app
        .join("Contents")
        .join("MacOS")
        .join("idle-hub");
    if !candidate_exe.is_file() || !current_exe.is_file() {
        return None;
    }
    let cur_canon = fs::canonicalize(current_exe).ok()?;
    let cand_canon = fs::canonicalize(&candidate_exe).ok()?;
    if cur_canon == cand_canon {
        return None;
    }

    let cur_mtime = file_modified_epoch_secs(&cur_canon)?;
    let cand_mtime = file_modified_epoch_secs(&cand_canon)?;
    if cand_mtime <= cur_mtime {
        return None;
    }

    let cur_sha = sha256_file(&cur_canon).ok()?;
    let cand_sha = sha256_file(&cand_canon).ok()?;
    if cur_sha == cand_sha {
        return None;
    }

    Some(LocalBuildInfo {
        app_bundle_path: candidate_app.to_path_buf(),
        binary_sha256: cand_sha,
        modified_epoch_secs: cand_mtime,
    })
}

/// Detecta se há um build local mais novo em `dist/Idle Hub.app` pronto para substituir o app atual.
pub fn detect_local_build_update() -> Option<LocalBuildInfo> {
    let current_exe = env::current_exe().ok()?;
    let candidate_app = default_local_app_bundle_path()?;
    detect_local_build_update_between(&current_exe, &candidate_app)
}

// ---------------------------------------------------------------------------
// Cliente nativo macOS (NSURLSession + NSWorkspace)

#[cfg(target_os = "macos")]
pub use macos_updater::{
    check_for_updates, download_and_verify_update, install_local_app_and_relaunch,
    install_verified_dmg_and_relaunch, open_verified_dmg,
};

#[cfg(target_os = "macos")]
mod macos_updater {
    use std::io::Write;
    use std::sync::mpsc;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::{msg_send, ClassType};
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{
        ns_string, NSData, NSError, NSHTTPURLResponse, NSInteger, NSMutableURLRequest, NSString,
        NSURLRequest, NSURLRequestCachePolicy, NSURLResponse, NSURLSession,
        NSURLSessionConfiguration, NSURL,
    };

    use super::*;
    use crate::hub_client::USER_AGENT;

    const CHECK_TIMEOUT_SECS: f64 = 10.0;
    const DOWNLOAD_TIMEOUT_SECS: f64 = 300.0;

    fn http_get_bytes(url_str: &str, accept: &str, timeout_secs: f64) -> Result<Vec<u8>, String> {
        let valid = validate_update_url(url_str)
            .ok_or_else(|| format!("URL de atualização não permitida: {url_str}"))?;
        let ns_url_str = NSString::from_str(&valid);
        let ns_url =
            NSURL::URLWithString(&ns_url_str).ok_or_else(|| format!("URL inválida: {valid}"))?;

        let req = NSMutableURLRequest::requestWithURL(&ns_url);
        req.setHTTPMethod(ns_string!("GET"));
        req.setTimeoutInterval(timeout_secs);
        req.setCachePolicy(NSURLRequestCachePolicy::ReloadIgnoringLocalCacheData);
        req.setValue_forHTTPHeaderField(Some(&NSString::from_str(accept)), ns_string!("Accept"));
        req.setValue_forHTTPHeaderField(
            Some(&NSString::from_str(USER_AGENT)),
            ns_string!("User-Agent"),
        );

        let cfg = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        cfg.setTimeoutIntervalForRequest(timeout_secs);
        cfg.setTimeoutIntervalForResource(timeout_secs);
        let session = NSURLSession::sessionWithConfiguration(&cfg);

        let (tx, rx) = mpsc::channel::<Result<Vec<u8>, String>>();
        let handler = RcBlock::new(
            move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
                let res = if !error.is_null() {
                    let err_ref = unsafe { &*error };
                    Err(format!(
                        "falha de rede ao consultar atualizações: {}",
                        err_ref.localizedDescription()
                    ))
                } else if response.is_null() {
                    Err("sem resposta HTTP do servidor de atualizações".to_string())
                } else {
                    let resp_ref = unsafe { &*response };
                    let is_http: bool =
                        unsafe { msg_send![resp_ref, isKindOfClass: NSHTTPURLResponse::class()] };
                    if !is_http {
                        Err("resposta não-HTTP recebida".to_string())
                    } else {
                        let status: NSInteger = unsafe { msg_send![resp_ref, statusCode] };
                        if (200..=299).contains(&status) {
                            if data.is_null() {
                                Ok(Vec::new())
                            } else {
                                let data_ref = unsafe { &*data };
                                Ok(data_ref.to_vec())
                            }
                        } else if status == 404 {
                            Err("nenhum release publicado encontrado no repositório ainda"
                                .to_string())
                        } else {
                            Err(format!("servidor retornou HTTP {status}"))
                        }
                    }
                };
                let _ = tx.send(res);
            },
        );

        let req_ref: &NSURLRequest = &req;
        let task = unsafe { session.dataTaskWithRequest_completionHandler(req_ref, &handler) };
        task.resume();

        let wait = Duration::from_secs_f64(timeout_secs + 3.0);
        let result = rx
            .recv_timeout(wait)
            .map_err(|_| "tempo esgotado ao baixar dados de atualização".to_string())?;
        session.finishTasksAndInvalidate();
        result
    }

    pub fn check_for_updates(current_version: &str) -> Result<UpdateCheckOutcome, String> {
        let url = effective_update_api_url();
        let bytes = http_get_bytes(&url, "application/vnd.github+json", CHECK_TIMEOUT_SECS)?;
        let body = String::from_utf8(bytes)
            .map_err(|_| "resposta UTF-8 inválida ao verificar atualizações".to_string())?;
        parse_github_release_json(current_version, &body)
    }

    pub fn download_and_verify_update<F>(
        info: &UpdateInfo,
        on_progress: F,
    ) -> Result<PathBuf, String>
    where
        F: Fn(u64, Option<u64>) + Send + 'static,
    {
        let dmg = info.dmg_asset.as_ref().ok_or_else(|| {
            "Este release ainda não possui um arquivo .dmg disponível para download.".to_string()
        })?;
        let sha_asset = info.sha256_asset.as_ref().ok_or_else(|| {
            "Este release não possui arquivo .sha256 para verificação de integridade.".to_string()
        })?;

        let safe_name = Path::new(&dmg.name)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty() && n.ends_with(".dmg"))
            .ok_or_else(|| format!("nome de arquivo .dmg inválido: '{}'", dmg.name))?;

        let cache_dir = updates_cache_dir();
        fs::create_dir_all(&cache_dir)
            .map_err(|err| format!("falha ao criar pasta de cache de atualizações: {err}"))?;

        let expected_total = (dmg.size > 0).then_some(dmg.size);
        on_progress(0, expected_total);

        let sha_bytes = http_get_bytes(
            &sha_asset.browser_download_url,
            "text/plain, application/octet-stream",
            CHECK_TIMEOUT_SECS,
        )?;
        let sha_text = String::from_utf8(sha_bytes)
            .map_err(|_| "arquivo .sha256 contém caracteres inválidos".to_string())?;
        let expected_hash = parse_sha256_file(&sha_text, Some(safe_name))
            .ok_or_else(|| "não foi possível encontrar o hash SHA-256 do .dmg".to_string())?;

        let dmg_bytes = http_get_bytes(
            &dmg.browser_download_url,
            "application/octet-stream",
            DOWNLOAD_TIMEOUT_SECS,
        )?;
        on_progress(dmg_bytes.len() as u64, Some(dmg_bytes.len() as u64));

        let part_path = cache_dir.join(format!("{safe_name}.part"));
        let final_path = cache_dir.join(safe_name);
        {
            let mut file = File::create(&part_path)
                .map_err(|err| format!("falha ao salvar .dmg em cache: {err}"))?;
            file.write_all(&dmg_bytes)
                .map_err(|err| format!("falha ao gravar .dmg em cache: {err}"))?;
            file.sync_all()
                .map_err(|err| format!("falha ao sincronizar .dmg em disco: {err}"))?;
        }

        if let Err(err) = verify_file_sha256(&part_path, &expected_hash) {
            let _ = fs::remove_file(&part_path);
            return Err(err);
        }

        fs::rename(&part_path, &final_path)
            .map_err(|err| format!("falha ao finalizar arquivo .dmg verificado: {err}"))?;

        Ok(final_path)
    }

    pub fn open_verified_dmg(path: &Path) -> Result<(), String> {
        if !path.is_file() {
            return Err("arquivo .dmg não encontrado no cache local".to_string());
        }
        let ns_path = NSString::from_str(&path.to_string_lossy());
        let file_url = NSURL::fileURLWithPath(&ns_path);
        let opened = NSWorkspace::sharedWorkspace().openURL(&file_url);
        if opened {
            Ok(())
        } else {
            Err("não foi possível abrir o arquivo .dmg pelo macOS".to_string())
        }
    }

    fn running_app_bundle() -> Option<PathBuf> {
        env::current_exe()
            .ok()
            .and_then(|exe| {
                // .../Idle Hub.app/Contents/MacOS/idle-hub -> .../Idle Hub.app
                let macos_dir = exe.parent()?;
                let contents_dir = macos_dir.parent()?;
                let app_bundle = contents_dir.parent()?;
                if app_bundle
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("app"))
                {
                    Some(app_bundle.to_path_buf())
                } else {
                    None
                }
            })
            .filter(|p| p.exists())
    }

    fn is_target_app_writable(target_app: &Path) -> bool {
        target_app
            .parent()
            .and_then(|dir| {
                let probe = dir.join(format!(".idle-hub-update-probe-{}", std::process::id()));
                File::create(&probe).ok().map(|_| {
                    let _ = fs::remove_file(&probe);
                    true
                })
            })
            .unwrap_or(false)
    }

    fn spawn_atomic_bundle_swap(
        src_app: &Path,
        target_app: &Path,
        mount_point: Option<&Path>,
    ) -> Result<(), String> {
        use std::process::Command;

        let pid = std::process::id();
        let script = r#"
pid="$1"
src="$2"
dst="$3"
mnt="$4"
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  sleep 0.3
done
tmp="${dst}.new.$$"
rm -rf "$tmp"
if /usr/bin/ditto "$src" "$tmp"; then
  rm -rf "$dst"
  mv "$tmp" "$dst"
  /usr/bin/xattr -dr com.apple.quarantine "$dst" 2>/dev/null || true
  /usr/bin/open "$dst"
fi
if [ -n "$mnt" ]; then
  /usr/bin/hdiutil detach -quiet "$mnt" 2>/dev/null || true
  rmdir "$mnt" 2>/dev/null || true
fi
"#;
        let mnt_arg = mount_point
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .arg("idle-hub-updater")
            .arg(pid.to_string())
            .arg(src_app)
            .arg(target_app)
            .arg(mnt_arg)
            .spawn()
            .map(|_| ())
            .map_err(|err| format!("falha ao iniciar instalador de atualização: {err}"))
    }

    /// Instala um bundle local (`dist/Idle Hub.app`) sobre o `Idle Hub.app` atualmente em execução
    /// (ex.: `/Applications/Idle Hub.app`) e relança o app automaticamente.
    pub fn install_local_app_and_relaunch(src_app: &Path) -> Result<Option<String>, String> {
        let src_exe = src_app.join("Contents").join("MacOS").join("idle-hub");
        if !src_app.is_dir() || !src_exe.is_file() {
            return Err(format!(
                "Build local inválido ou não encontrado em {}",
                src_app.display()
            ));
        }

        let Some(target_app) = running_app_bundle() else {
            return Err(
                "Atualização em 1 clique exige estar rodando pelo Idle Hub.app (ex.: /Applications/Idle Hub.app)."
                    .to_string(),
            );
        };

        if let (Ok(src_c), Ok(dst_c)) = (fs::canonicalize(src_app), fs::canonicalize(&target_app)) {
            if src_c == dst_c {
                return Err("Você já está executando diretamente este bundle local.".to_string());
            }
        }

        if !is_target_app_writable(&target_app) {
            return Err(format!(
                "Sem permissão de escrita na pasta de {}.",
                target_app.display()
            ));
        }

        spawn_atomic_bundle_swap(src_app, &target_app, None)?;
        Ok(Some(format!(
            "Instalando build local em {} e reiniciando…",
            target_app.display()
        )))
    }

    /// Monta o `.dmg` já verificado por SHA-256, agenda a substituição do `Idle Hub.app`
    /// atual (sem exigir certificado pago) e relança o app automaticamente.
    /// Retorna `Ok(Some(msg))` se a instalação automática foi disparada (app deve encerrar),
    /// ou `Ok(None)` se caiu no fallback abrindo o `.dmg` no Finder.
    pub fn install_verified_dmg_and_relaunch(dmg_path: &Path) -> Result<Option<String>, String> {
        use std::process::Command;

        if !dmg_path.is_file() {
            return Err("arquivo .dmg não encontrado no cache local".to_string());
        }

        let Some(target_app) = running_app_bundle() else {
            open_verified_dmg(dmg_path)?;
            return Ok(None);
        };

        let mount_point =
            env::temp_dir().join(format!("idle-hub-update-mount-{}", std::process::id()));
        let _ = fs::create_dir_all(&mount_point);

        let attach_status = Command::new("/usr/bin/hdiutil")
            .args([
                "attach",
                "-nobrowse",
                "-readonly",
                "-quiet",
                "-mountpoint",
                &mount_point.to_string_lossy(),
                &dmg_path.to_string_lossy(),
            ])
            .status();

        if !attach_status.is_ok_and(|s| s.success()) {
            let _ = fs::remove_dir_all(&mount_point);
            open_verified_dmg(dmg_path)?;
            return Ok(None);
        }

        // Procura `Idle Hub.app` (ou qualquer `.app`) na raiz do volume montado.
        let src_app = fs::read_dir(&mount_point).ok().and_then(|entries| {
            entries.filter_map(Result::ok).map(|e| e.path()).find(|p| {
                p.is_dir()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("app"))
            })
        });

        let Some(src_app) = src_app else {
            let _ = Command::new("/usr/bin/hdiutil")
                .args(["detach", "-quiet", &mount_point.to_string_lossy()])
                .status();
            open_verified_dmg(dmg_path)?;
            return Ok(None);
        };

        if !is_target_app_writable(&target_app) {
            let _ = Command::new("/usr/bin/hdiutil")
                .args(["detach", "-quiet", &mount_point.to_string_lossy()])
                .status();
            open_verified_dmg(dmg_path)?;
            return Ok(None);
        }

        match spawn_atomic_bundle_swap(&src_app, &target_app, Some(&mount_point)) {
            Ok(()) => Ok(Some(format!(
                "Atualização verificada! Instalando em {} e reiniciando…",
                target_app.display()
            ))),
            Err(_) => {
                let _ = Command::new("/usr/bin/hdiutil")
                    .args(["detach", "-quiet", &mount_point.to_string_lossy()])
                    .status();
                open_verified_dmg(dmg_path)?;
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions_correctly() {
        assert_eq!(compare_versions("0.3.0", "v0.3.0"), Ok(Ordering::Equal));
        assert_eq!(
            compare_versions("V0.3.0+build1", "0.3.0"),
            Ok(Ordering::Equal)
        );
        assert!(is_newer_version("0.3.0", "v0.4.0"));
        assert!(is_newer_version("0.3.0", "0.3.1"));
        assert!(!is_newer_version("0.4.0", "0.3.9"));
        assert!(!is_newer_version("0.4.0", "0.4.0"));
        assert!(is_newer_version("0.4.0-rc.1", "0.4.0"));
        assert!(is_newer_version("0.4.0-alpha.1", "0.4.0-beta.1"));
        assert!(is_newer_version("0.4.0-beta.2", "0.4.0-beta.10"));
        assert!(SemVer::parse("").is_err());
        assert!(SemVer::parse("1.2.3.4").is_err());
        assert!(SemVer::parse("1.x.0").is_err());
    }

    #[test]
    fn computes_known_sha256_vectors_and_verifies_files() {
        // NIST FIPS 180-4 test vectors
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        let multi_line = "\
# Checksums release 0.4.0
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  IdleHub-0.4.0-x86_64.dmg
ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad *./IdleHub-0.4.0-arm64.dmg
";
        assert_eq!(
            parse_sha256_file(multi_line, Some("IdleHub-0.4.0-arm64.dmg")).as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(parse_sha256_file("not-a-hash file.dmg", None), None);

        let tmp = env::temp_dir().join(format!(
            "idle-hub-sha256-test-{}.bin",
            uuid::Uuid::new_v4().simple()
        ));
        fs::write(&tmp, b"abc").unwrap();
        assert!(verify_file_sha256(
            &tmp,
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
        )
        .is_ok());
        assert!(verify_file_sha256(
            &tmp,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        )
        .is_err());
        assert!(verify_file_sha256(&tmp, "short").is_err());
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn parses_github_releases_json_and_selects_assets() {
        let release_json = r#"{
            "tag_name": "v0.4.0",
            "body": "Novidades da versão 0.4.0",
            "html_url": "https://github.com/luisgosampaio/idle-hub-macos/releases/tag/v0.4.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "IdleHub-0.4.0-arm64.dmg",
                    "browser_download_url": "https://github.com/luisgosampaio/idle-hub-macos/releases/download/v0.4.0/IdleHub-0.4.0-arm64.dmg",
                    "size": 12345678
                },
                {
                    "name": "IdleHub-0.4.0-arm64.dmg.sha256",
                    "browser_download_url": "https://github.com/luisgosampaio/idle-hub-macos/releases/download/v0.4.0/IdleHub-0.4.0-arm64.dmg.sha256",
                    "size": 96
                }
            ]
        }"#;

        let outcome = parse_github_release_json("0.3.0", release_json).unwrap();
        match outcome {
            UpdateCheckOutcome::UpdateAvailable(info) => {
                assert_eq!(info.version, "0.4.0");
                assert_eq!(info.tag_name, "v0.4.0");
                assert_eq!(
                    info.dmg_asset.as_ref().map(|a| a.name.as_str()),
                    Some("IdleHub-0.4.0-arm64.dmg")
                );
                assert_eq!(
                    info.sha256_asset.as_ref().map(|a| a.name.as_str()),
                    Some("IdleHub-0.4.0-arm64.dmg.sha256")
                );
            }
            other => panic!("esperava UpdateAvailable, obtido {other:?}"),
        }

        // Mesma versão ou mais nova já instalada -> UpToDate
        assert_eq!(
            parse_github_release_json("0.4.0", release_json).unwrap(),
            UpdateCheckOutcome::UpToDate {
                current_version: "0.4.0".to_string()
            }
        );

        // Draft e prerelease são ignorados
        let draft_json = r#"{"tag_name":"v9.0.0","draft":true,"prerelease":false,"assets":[]}"#;
        assert_eq!(
            parse_github_release_json("0.3.0", draft_json).unwrap(),
            UpdateCheckOutcome::UpToDate {
                current_version: "0.3.0".to_string()
            }
        );
        let pre_json = r#"{"tag_name":"v9.0.0-rc.1","draft":false,"prerelease":true,"assets":[]}"#;
        assert_eq!(
            parse_github_release_json("0.3.0", pre_json).unwrap(),
            UpdateCheckOutcome::UpToDate {
                current_version: "0.3.0".to_string()
            }
        );
        assert!(parse_github_release_json("0.3.0", "{invalido").is_err());
        assert!(DEFAULT_GITHUB_RELEASES_API.contains("Guga2111/idle-hub-macos"));
    }

    #[test]
    fn detects_newer_local_app_bundle_only_when_mtime_and_sha_differ() {
        let root = env::temp_dir().join(format!(
            "idle-hub-local-upd-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let installed_bin = root.join("Installed.app/Contents/MacOS/idle-hub");
        let dist_app = root.join("dist/Idle Hub.app");
        let dist_bin = dist_app.join("Contents/MacOS/idle-hub");
        fs::create_dir_all(installed_bin.parent().unwrap()).unwrap();
        fs::create_dir_all(dist_bin.parent().unwrap()).unwrap();

        fs::write(&installed_bin, b"v1-binary").unwrap();
        // Mesmo conteúdo não deve disparar atualização
        std::thread::sleep(std::time::Duration::from_millis(1100));
        fs::write(&dist_bin, b"v1-binary").unwrap();
        assert!(detect_local_build_update_between(&installed_bin, &dist_app).is_none());

        // Conteúdo diferente e mtime mais recente -> detecta!
        fs::write(&dist_bin, b"v2-new-binary").unwrap();
        let found = detect_local_build_update_between(&installed_bin, &dist_app)
            .expect("deveria detectar build local mais novo");
        assert_eq!(found.app_bundle_path, dist_app);
        assert_eq!(found.binary_sha256, sha256_hex(b"v2-new-binary"));

        // Mesmo caminho não pode atualizar de si mesmo
        assert!(detect_local_build_update_between(&dist_bin, &dist_app).is_none());

        let _ = fs::remove_dir_all(&root);
    }
}
