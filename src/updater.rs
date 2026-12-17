use std::{
    env,
    fs::{self, File},
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_COPY_ALLOWED, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_TIMEOUT},
    System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
        REG_DWORD, REG_SZ,
    },
    System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
};

use crate::models::{UpdateAsset, UpdateRelease};

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const VERSION: &str = env!("CARGO_PKG_VERSION");
const LEGACY_PORTABLE_ASSET: &str = "PasteFlow.exe";
const PORTABLE_ASSET: &str = "FuckThePaste.exe";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_DOWNLOAD_BYTES: usize = 80 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct AvailableUpdate {
    pub version: String,
    pub notes: String,
    pub download_url: String,
    pub checksum_url: String,
}

pub fn check() -> Result<Option<AvailableUpdate>> {
    let api_url = REPOSITORY.replacen("https://github.com/", "https://api.github.com/repos/", 1)
        + "/releases/latest";
    let response =
        request(&api_url, Some("application/vnd.github+json")).context("请求更新信息失败")?;
    let release: UpdateRelease = response
        .into_json()
        .context("GitHub 返回了无法解析的版本信息")?;
    let remote = release.tag_name.trim_start_matches('v').to_string();
    if !is_newer(&remote, VERSION) {
        return Ok(None);
    }
    let (download, checksum_name) = if let Some(asset) = find_asset(&release.assets, PORTABLE_ASSET)
    {
        (asset, "FuckThePaste.exe.sha256")
    } else if let Some(asset) = find_asset(&release.assets, LEGACY_PORTABLE_ASSET) {
        // 让更名前的旧版本仍可读取兼容发布资产。
        (asset, "PasteFlow.exe.sha256")
    } else {
        bail!("新版本中既没有 FuckThePaste.exe，也没有兼容的 PasteFlow.exe")
    };
    let checksum = find_asset(&release.assets, checksum_name)
        .ok_or_else(|| anyhow!("新版本中没有校验文件"))?;
    Ok(Some(AvailableUpdate {
        version: remote,
        notes: release.body.unwrap_or_default(),
        download_url: download.browser_download_url.clone(),
        checksum_url: checksum.browser_download_url.clone(),
    }))
}

pub fn download_and_stage(update: &AvailableUpdate) -> Result<PathBuf> {
    let dir = crate::db::default_data_dir().join("updates");
    fs::create_dir_all(&dir).context("创建更新目录失败")?;
    let checksum_text = download_text(&update.checksum_url)?;
    let expected = checksum_text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("更新校验文件格式无效");
    }

    let response = request(&update.download_url, None).context("下载更新失败")?;
    let mut reader = response.into_reader().take((MAX_DOWNLOAD_BYTES + 1) as u64);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).context("读取更新文件失败")?;
    if bytes.len() > MAX_DOWNLOAD_BYTES {
        bail!("更新文件超过允许的大小");
    }
    let actual = format!("{:x}", Sha256::digest(&bytes));
    if actual != expected {
        bail!("更新文件校验失败，已取消安装");
    }

    let safe_version: String = update
        .version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    let staged = dir.join(format!("FuckThePaste-{safe_version}.exe"));
    let temp = staged.with_extension("download");
    {
        let mut file = File::create(&temp).context("创建更新文件失败")?;
        file.write_all(&bytes).context("写入更新文件失败")?;
        file.sync_all().context("刷新更新文件失败")?;
    }
    if staged.exists() {
        fs::remove_file(&staged).ok();
    }
    fs::rename(&temp, &staged).context("保存更新文件失败")?;
    Ok(staged)
}

pub fn launch_updater_and_exit(staged: &Path) -> Result<()> {
    let current = env::current_exe().context("无法定位当前程序")?;
    let updates = crate::db::default_data_dir().join("updates");
    fs::create_dir_all(&updates)?;
    let updater = updates.join("FuckThePaste-updater.exe");
    fs::copy(&current, &updater).context("无法准备更新程序")?;
    Command::new(&updater)
        .arg("--apply-update")
        .arg(std::process::id().to_string())
        .arg(staged)
        .arg(&current)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .context("无法启动更新程序")?;
    Ok(())
}

pub fn apply_update_if_requested() -> Option<i32> {
    let mut args = env::args_os();
    let _exe = args.next();
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--apply-update")) {
        return None;
    }
    let parent_pid = args
        .next()
        .and_then(|s| s.to_str().and_then(|s| s.parse::<u32>().ok()));
    let staged = args.next().map(PathBuf::from);
    let target = args.next().map(PathBuf::from);
    let (Some(parent_pid), Some(staged), Some(target)) = (parent_pid, staged, target) else {
        return Some(2);
    };
    Some(perform_update(parent_pid, &staged, &target))
}

fn perform_update(parent_pid: u32, staged: &Path, target: &Path) -> i32 {
    let deadline = Instant::now() + Duration::from_secs(30);
    while process_is_running(parent_pid) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(150));
    }
    if process_is_running(parent_pid) {
        return 3;
    }
    thread::sleep(Duration::from_millis(250));

    let mut replaced = false;
    for _ in 0..25 {
        if move_file(staged, target) {
            replaced = true;
            break;
        }
        thread::sleep(Duration::from_millis(200));
    }
    if !replaced {
        return 4;
    }
    let _ = Command::new(target)
        .arg("--background")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    0
}

fn move_file(source: &Path, target: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    let source_w: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let target_w: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: both paths are valid UTF-16 strings terminated by a null word.
    unsafe {
        MoveFileExW(
            source_w.as_ptr(),
            target_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH | MOVEFILE_COPY_ALLOWED,
        ) != 0
    }
}

fn process_is_running(pid: u32) -> bool {
    // SAFETY: OpenProcess only requests synchronize access to the parent PID.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return false;
    }
    // SAFETY: handle is a valid process handle; a zero timeout is nonblocking.
    let state = unsafe { WaitForSingleObject(handle, 0) };
    unsafe {
        CloseHandle(handle);
    }
    state == WAIT_TIMEOUT
}

fn build_agent(proxy: Option<String>) -> ureq::Agent {
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(12))
        .timeout_read(Duration::from_secs(90))
        .timeout_write(Duration::from_secs(30))
        .user_agent(&format!("FuckThePaste/{VERSION} (Windows)"));
    if let Some(raw) = proxy {
        if let Ok(proxy) = ureq::Proxy::new(&raw) {
            builder = builder.proxy(proxy);
        }
    }
    builder.build()
}

fn request(url: &str, accept: Option<&str>) -> Result<ureq::Response> {
    let proxy = configured_proxy();
    let proxied_agent = build_agent(proxy.clone());
    let first = send(&proxied_agent, url, accept);
    match (first, proxy.is_some()) {
        (Ok(response), _) => Ok(response),
        (Err(error), false) => Err(anyhow!("{error}")),
        (Err(proxy_error), true) => {
            let direct_agent = build_agent(None);
            send(&direct_agent, url, accept).map_err(|direct_error| {
                anyhow!("代理请求失败（{proxy_error}），直连也失败（{direct_error}）")
            })
        }
    }
}

fn send(
    agent: &ureq::Agent,
    url: &str,
    accept: Option<&str>,
) -> std::result::Result<ureq::Response, Box<ureq::Error>> {
    let request = agent.get(url);
    let request = if let Some(accept) = accept {
        request.set("Accept", accept)
    } else {
        request
    };
    request.call().map_err(Box::new)
}

fn download_text(url: &str) -> Result<String> {
    let response = request(url, None).context("下载更新校验信息失败")?;
    let mut text = String::new();
    response
        .into_reader()
        .take(4096)
        .read_to_string(&mut text)
        .context("读取更新校验信息失败")?;
    Ok(text)
}

fn configured_proxy() -> Option<String> {
    for name in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(value) = env::var(name) {
            if let Some(proxy) = normalize_proxy(&value) {
                return Some(proxy);
            }
        }
    }

    const INTERNET_SETTINGS: &str =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
    if registry_dword(INTERNET_SETTINGS, "ProxyEnable").unwrap_or(0) == 0 {
        return None;
    }
    registry_string(INTERNET_SETTINGS, "ProxyServer").and_then(|value| normalize_proxy(&value))
}

fn normalize_proxy(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let selected = if raw.contains('=') {
        raw.split(';')
            .filter_map(|part| part.split_once('='))
            .find(|(kind, _)| kind.eq_ignore_ascii_case("https"))
            .or_else(|| {
                raw.split(';')
                    .filter_map(|part| part.split_once('='))
                    .find(|(kind, _)| kind.eq_ignore_ascii_case("http"))
            })?
            .1
    } else {
        raw
    }
    .trim();
    if selected.is_empty() {
        return None;
    }
    if selected.contains("://") {
        Some(selected.to_string())
    } else {
        Some(format!("http://{selected}"))
    }
}

fn registry_dword(path: &str, name: &str) -> Option<u32> {
    let (kind, bytes) = registry_value(path, name)?;
    if kind != REG_DWORD || bytes.len() < 4 {
        return None;
    }
    Some(u32::from_le_bytes(bytes[..4].try_into().ok()?))
}

fn registry_string(path: &str, name: &str) -> Option<String> {
    let (kind, bytes) = registry_value(path, name)?;
    if kind != REG_SZ {
        return None;
    }
    let words: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|word| u16::from_le_bytes(*word))
        .take_while(|word| *word != 0)
        .collect();
    Some(String::from_utf16_lossy(&words))
}

fn registry_value(path: &str, name: &str) -> Option<(u32, Vec<u8>)> {
    let path = wide(path);
    let name = wide(name);
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: path and name are valid null-terminated UTF-16 strings.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if status != 0 {
        return None;
    }

    let mut kind = 0u32;
    let mut size = 0u32;
    // SAFETY: key was opened for KEY_QUERY_VALUE and output pointers are valid.
    let status = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if status != 0 || size == 0 || size > 64 * 1024 {
        unsafe {
            RegCloseKey(key);
        }
        return None;
    }

    let mut bytes = vec![0u8; size as usize];
    // SAFETY: bytes is allocated for exactly `size` bytes.
    let status = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            bytes.as_mut_ptr(),
            &mut size,
        )
    };
    unsafe {
        RegCloseKey(key);
    }
    if status != 0 {
        return None;
    }
    bytes.truncate(size as usize);
    Some((kind, bytes))
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn find_asset<'a>(assets: &'a [UpdateAsset], name: &str) -> Option<&'a UpdateAsset> {
    assets
        .iter()
        .find(|asset| asset.name.eq_ignore_ascii_case(name))
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    fn parts(version: &str) -> (Vec<u64>, bool) {
        let main = version.split(['-', '+']).next().unwrap_or(version);
        let numbers = main
            .split('.')
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect();
        (numbers, version.contains('-'))
    }
    let (mut remote, remote_pre) = parts(remote);
    let (mut current, current_pre) = parts(current);
    remote.resize(3, 0);
    current.resize(3, 0);
    if remote != current {
        remote > current
    } else {
        current_pre && !remote_pre
    }
}

pub fn cleanup_old_updates() {
    let dir = crate::db::default_data_dir().join("updates");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".download") || name == "fuckthepaste-updater.exe" {
            // The updater executable may still exist briefly after hand-off.
            // Failure is harmless; it will be removed on the next launch.
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_newer, normalize_proxy};

    #[test]
    fn version_comparison_handles_padding_and_prerelease() {
        assert!(is_newer("1.0.1", "1.0.0"));
        assert!(is_newer("1.2", "1.1.9"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(is_newer("1.0.0", "1.0.0-beta.1"));
        assert!(!is_newer("1.0.0-beta.1", "1.0.0"));
    }

    #[test]
    fn windows_proxy_forms_are_normalized() {
        assert_eq!(
            normalize_proxy("127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            normalize_proxy("http=127.0.0.1:7890;https=127.0.0.1:7891").as_deref(),
            Some("http://127.0.0.1:7891")
        );
        assert_eq!(normalize_proxy("   "), None);
    }
}
