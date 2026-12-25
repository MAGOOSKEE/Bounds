//! Self-update from GitHub Releases. A public repository needs no sign-in; a private one can be
//! reached by setting the `BOUNDS_GITHUB_TOKEN` environment variable (nothing is ever borrowed from
//! other programs). Every download is checked against the SHA-256 GitHub publishes for the file
//! before it is used. Uses the `curl.exe` that ships with Windows, so no HTTP stack is linked into
//! the app.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use crate::model::data_dir;

pub const DEFAULT_REPO: &str = "MAGOOSKEE/bounds";
/// The names of the programs in a release. Those for x64 have no ending: versions up to 0.3.1 look for these names.
macro_rules! asset {
    ($name:literal) => {
        if cfg!(target_arch = "aarch64") {
            concat!($name, "-arm64.exe")
        } else if cfg!(target_arch = "x86") {
            concat!($name, "-x86.exe")
        } else {
            concat!($name, ".exe")
        }
    };
}
pub const ASSET: &str = asset!("bounds");
pub const SETTINGS_ASSET: &str = asset!("bounds-settings");
pub const RECOVER_ASSET: &str = asset!("bounds-recover");
pub const SUMS_ASSET: &str = "SHA256SUMS.txt";
const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    pub asset_url: String,
    /// The SHA-256 of the main program, as the release publishes it.
    pub asset_sha: Option<String>,
    /// The settings program, when the release has one.
    pub settings_url: Option<String>,
    pub settings_sha: Option<String>,
    /// The recovery program, when the release has one.
    pub recover_url: Option<String>,
    pub recover_sha: Option<String>,
    /// A `SHA256SUMS.txt` file attached to the release (used when the API gives no hashes).
    pub sums_url: Option<String>,
    pub notes: String,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// The Microsoft Store build is updated by the Store: no checks, no downloads, no borrowed sign-in.
pub fn store_managed() -> bool {
    crate::integration::is_packaged()
}

const STORE_MSG: &str = "This copy of Bounds is updated by the Microsoft Store.";

fn token() -> Option<String> {
    if store_managed() {
        return None;
    }
    // Only a token the user set on purpose is used: nothing is borrowed from other programs.
    let t = std::env::var("BOUNDS_GITHUB_TOKEN").ok()?;
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

fn curl(args: &[&str], tok: &Option<String>) -> Result<Vec<u8>, String> {
    let mut c = Command::new(crate::link::curl());
    c.args(["-sSL", "--max-time", "120", "-H", "User-Agent: bounds-updater"]);
    if let Some(t) = tok {
        c.args(["-H", &format!("Authorization: Bearer {t}")]);
    }
    c.args(args).creation_flags(NO_WINDOW);
    let o = c.output().map_err(|e| format!("curl is not available ({e})"))?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
    }
    Ok(o.stdout)
}

/// The JSON with the white space outside strings taken out. GitHub answers with indented JSON
/// (`"name": "x"`), and the lookups below expect it tight (`"name":"x"`).
fn compact_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let (mut in_str, mut esc) = (false, false);
    for c in s.chars() {
        if in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
            out.push(c);
        } else if !c.is_whitespace() {
            out.push(c);
        }
    }
    out
}

/// The string value of `"key":"..."` at or after `from`.
fn json_str(s: &str, key: &str, from: usize) -> Option<(String, usize)> {
    let pat = format!("\"{key}\":");
    let i = s[from..].find(&pat)? + from + pat.len();
    let rest = s[i..].trim_start();
    let off = s.len() - rest.len();
    let body = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = body.chars();
    let mut used = 1;
    while let Some(c) = chars.next() {
        used += c.len_utf8();
        match c {
            '"' => return Some((out, off + used)),
            '\\' => {
                if let Some(n) = chars.next() {
                    used += n.len_utf8();
                    out.push(match n {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        o => o,
                    });
                }
            }
            c => out.push(c),
        }
    }
    None
}

/// GET a GitHub API path (for example `repos/owner/name/contributors`) and return the JSON text.
pub fn github_get(path: &str) -> Result<String, String> {
    let tok = token();
    let url = format!("https://api.github.com/{path}");
    let body = curl(&["-H", "Accept: application/vnd.github+json", &url], &tok)?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Download a public file (such as a profile picture) to `out`.
pub fn download_file(url: &str, out: &std::path::Path) -> Result<(), String> {
    let bytes = curl(&[url], &None)?;
    std::fs::write(out, bytes).map_err(|e| e.to_string())
}

/// "v1.2.3" -> (1, 2, 3)
pub fn parse_version(v: &str) -> (u32, u32, u32) {
    let mut it = v.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map(|p| p.parse::<u32>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

pub fn is_newer(tag: &str, current: &str) -> bool {
    parse_version(tag) > parse_version(current)
}

/// Ask GitHub for the latest release. `Ok(None)` means there is nothing newer.
pub fn check(repo: &str) -> Result<Option<Release>, String> {
    if store_managed() {
        return Err(STORE_MSG.into());
    }
    let tok = token();
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let body = compact_json(&String::from_utf8_lossy(&curl(&["-H", "Accept: application/vnd.github+json", &url], &tok)?));
    if body.contains("\"message\":\"Not Found\"") {
        // No releases yet, or a private repo we have no access to.
        return Ok(None);
    }
    if let Some((m, _)) = json_str(&body, "message", 0) {
        if !body.contains("\"tag_name\"") {
            return Err(m);
        }
    }
    let (tag, _) = json_str(&body, "tag_name", 0).ok_or("no release information in the reply")?;
    if !is_newer(&tag, current_version()) {
        return Ok(None);
    }
    let asset = |name: &str| asset_url_of(&body, name);
    let asset_url = asset(ASSET).ok_or_else(|| format!("release {tag} has no {ASSET} file"))?;
    let settings_url = asset(SETTINGS_ASSET);
    let (asset_sha, settings_sha) = (asset_digest(&body, ASSET), asset_digest(&body, SETTINGS_ASSET));
    let sums_url = asset(SUMS_ASSET);
    let (recover_url, recover_sha) = (asset(RECOVER_ASSET), asset_digest(&body, RECOVER_ASSET));
    let notes = json_str(&body, "body", 0).map(|(n, _)| n).unwrap_or_default();
    Ok(Some(Release { tag, asset_url, asset_sha, settings_url, settings_sha, recover_url, recover_sha, sums_url, notes }))
}

/// The API address of the release file called `name` (in compact JSON).
fn asset_url_of(body: &str, name: &str) -> Option<String> {
    let name_at = body.find(&format!("\"name\":\"{name}\""))?;
    let url_at = body[..name_at].rfind("\"url\":")?;
    json_str(body, "url", url_at).map(|(u, _)| u)
}

/// The `sha256:` digest GitHub lists for the release file called `name` (in compact JSON).
fn asset_digest(body: &str, name: &str) -> Option<String> {
    let from = body.find(&format!("\"name\":\"{name}\""))?;
    // The digest sits in the same asset object, before the next asset begins.
    let end = body[from..].find("\"browser_download_url\"").map(|i| from + i).unwrap_or(body.len());
    let (d, _) = json_str(&body[..end], "digest", from)?;
    let h = d.strip_prefix("sha256:")?.trim().to_ascii_lowercase();
    (h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).then_some(h)
}

/// The hash listed for `name` in a `SHA256SUMS.txt` (`<hash>  <name>` per line).
fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut p = l.split_whitespace();
        let (h, n) = (p.next()?, p.next()?.trim_start_matches('*'));
        (n == name && h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| h.to_ascii_lowercase())
    })
}

fn exe_path() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

pub fn staged_path() -> PathBuf {
    let d = data_dir().join("update");
    let _ = std::fs::create_dir_all(&d);
    d.join("bounds-new.exe")
}

pub fn staged_settings_path() -> PathBuf {
    staged_path().with_file_name("bounds-settings-new.exe")
}

pub fn staged_recover_path() -> PathBuf {
    staged_path().with_file_name("bounds-recover-new.exe")
}

/// Is `bytes` a real download of the file whose published SHA-256 is `want`?
fn verified(bytes: &[u8], want: &str) -> Result<(), String> {
    if bytes.len() < 100_000 || &bytes[..2] != b"MZ" {
        return Err("the downloaded file is not a valid Bounds program".into());
    }
    if crate::sha256::hex(bytes) != want.to_ascii_lowercase() {
        return Err("the downloaded file does not match the checksum published for this release, so it was not used".into());
    }
    Ok(())
}

fn fetch_exe(url: &str, want: &str, out: &PathBuf, tok: &Option<String>) -> Result<(), String> {
    let _ = std::fs::remove_file(out);
    let bytes = curl(&["-H", "Accept: application/octet-stream", url], tok)?;
    verified(&bytes, want)?;
    std::fs::write(out, &bytes).map_err(|e| e.to_string())
}

/// The published hashes for the release's programs (main, settings, recovery): from the API's own digests,
/// or a SHA256SUMS.txt.
fn hashes(r: &Release, tok: &Option<String>) -> Result<(String, Option<String>, Option<String>), String> {
    if let Some(m) = &r.asset_sha {
        return Ok((m.clone(), r.settings_sha.clone(), r.recover_sha.clone()));
    }
    let url = r.sums_url.as_ref().ok_or("this release has no published checksums, so it was not downloaded")?;
    let sums = String::from_utf8_lossy(&curl(&["-H", "Accept: application/octet-stream", url], tok)?).into_owned();
    let main = sum_for(&sums, ASSET).ok_or("the checksum list has no entry for the program")?;
    Ok((main, sum_for(&sums, SETTINGS_ASSET), sum_for(&sums, RECOVER_ASSET)))
}

fn tag_path() -> PathBuf {
    staged_path().with_file_name("staged.txt")
}

/// An update was downloaded and waits to be installed the next time Bounds starts.
pub fn write_staged_tag(tag: &str) {
    let _ = std::fs::write(tag_path(), tag);
}

pub fn staged_tag() -> Option<String> {
    if store_managed() {
        return None;
    }
    std::fs::read_to_string(tag_path()).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

pub fn clear_staged() {
    let _ = std::fs::remove_file(tag_path());
    let _ = std::fs::remove_file(staged_path());
    let _ = std::fs::remove_file(staged_settings_path());
    let _ = std::fs::remove_file(staged_recover_path());
}

/// Download the release's programs to the staging folder. Returns the main program's path.
pub fn download(r: &Release) -> Result<PathBuf, String> {
    if store_managed() {
        return Err(STORE_MSG.into());
    }
    let tok = token();
    let out = staged_path();
    let (main_sha, settings_sha, recover_sha) = hashes(r, &tok)?;
    fetch_exe(&r.asset_url, &main_sha, &out, &tok)?;
    let _ = std::fs::remove_file(staged_settings_path());
    if let (Some(u), Some(h)) = (&r.settings_url, &settings_sha) {
        // The settings program is optional; the main program matters most.
        let _ = fetch_exe(u, h, &staged_settings_path(), &tok);
    }
    let _ = std::fs::remove_file(staged_recover_path());
    if let (Some(u), Some(h)) = (&r.recover_url, &recover_sha) {
        let _ = fetch_exe(u, h, &staged_recover_path(), &tok);
    }
    Ok(out)
}

/// Swap the running exe for the staged one (Windows lets a running exe be renamed, not
/// overwritten), then start the new one. The caller exits afterwards.
pub fn install_and_restart(staged: &PathBuf, reopen_settings: bool) -> Result<(), String> {
    if store_managed() {
        return Err(STORE_MSG.into());
    }
    let exe = exe_path().ok_or("cannot find the running program")?;
    let old = exe.with_extension("old.exe");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| format!("cannot replace the program ({e}); is it in a protected folder?"))?;
    if let Err(e) = std::fs::copy(staged, &exe) {
        let _ = std::fs::rename(&old, &exe); // roll back
        return Err(format!("cannot write the new program ({e})"));
    }
    let _ = std::fs::remove_file(staged);
    // The settings and recovery programs sit next to the app; swap them too if they were downloaded.
    swap_beside(&staged_settings_path(), &exe.with_file_name("bounds-settings.exe"));
    swap_beside(&staged_recover_path(), &exe.with_file_name("bounds-recover.exe"));
    let mut next = Command::new(&exe);
    next.arg("--after-update");
    if reopen_settings {
        next.arg("--reopen-settings");
    }
    next.spawn().map_err(|e| format!("the new version did not start ({e})"))?;
    Ok(())
}

/// Put a downloaded program in place of the one at `target` (which may be running: it is renamed out of the
/// way, not overwritten). Nothing happens if there is no download.
fn swap_beside(staged: &PathBuf, target: &PathBuf) {
    if !staged.exists() {
        return;
    }
    let old = target.with_extension("old.exe");
    let _ = std::fs::remove_file(&old);
    if (!target.exists() || std::fs::rename(target, &old).is_ok()) && std::fs::copy(staged, target).is_err() && old.exists() {
        let _ = std::fs::rename(&old, target);
    }
    let _ = std::fs::remove_file(staged);
}

/// Updaters up to 0.3.0 swap only the program and the settings window, leaving the old recovery program.
/// Fetch this version's (checked like any download) if the one beside Bounds is different. `Ok(true)` when
/// it was replaced, `Ok(false)` when there was nothing to do.
pub fn refresh_recovery(repo: &str) -> Result<bool, String> {
    if store_managed() {
        return Err(STORE_MSG.into());
    }
    let target = exe_path().ok_or("cannot find the running program")?.with_file_name("bounds-recover.exe");
    if !target.exists() {
        return Ok(false); // the two programs on their own
    }
    let tok = token();
    let url = format!("https://api.github.com/repos/{repo}/releases/tags/v{}", current_version());
    let body = compact_json(&String::from_utf8_lossy(&curl(&["-H", "Accept: application/vnd.github+json", &url], &tok)?));
    if body.contains("\"message\":\"Not Found\"") {
        return Ok(false); // a build that was never released
    }
    let (Some(want), Some(from)) = (asset_digest(&body, RECOVER_ASSET), asset_url_of(&body, RECOVER_ASSET)) else {
        return Err("the release information could not be read".into());
    };
    if std::fs::read(&target).is_ok_and(|b| crate::sha256::hex(&b) == want) {
        return Ok(false);
    }
    let staged = staged_recover_path();
    fetch_exe(&from, &want, &staged, &tok)?;
    swap_beside(&staged, &target);
    Ok(true)
}

/// At startup: remove the previous version left by an update.
pub fn cleanup_old() {
    if store_managed() {
        return;
    }
    if let Some(exe) = exe_path() {
        let _ = std::fs::remove_file(exe.with_extension("old.exe"));
        let _ = std::fs::remove_file(exe.with_file_name("bounds-settings.old.exe"));
        let _ = std::fs::remove_file(exe.with_file_name("bounds-recover.old.exe"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_processor_type_has_its_own_files() {
        let end = if cfg!(target_arch = "aarch64") { "-arm64.exe" } else if cfg!(target_arch = "x86") { "-x86.exe" } else { ".exe" };
        for (asset, name) in [(ASSET, "bounds"), (SETTINGS_ASSET, "bounds-settings"), (RECOVER_ASSET, "bounds-recover")] {
            assert_eq!(asset, format!("{name}{end}"));
        }
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.0.9", "0.1.0"));
    }

    #[test]
    fn finds_assets_in_indented_json() {
        // What GitHub really sends: indented, with a space after every colon.
        let pretty = "{\n  \"tag_name\": \"v0.3.0\",\n  \"assets\": [\n    {\n      \"url\": \"https://api.github.com/repos/o/r/releases/assets/9\",\n      \"id\": 9,\n      \"name\": \"bounds.exe\"\n    }\n  ],\n  \"body\": \"two words\"\n}";
        let j = compact_json(pretty);
        assert_eq!(json_str(&j, "tag_name", 0).unwrap().0, "v0.3.0");
        assert_eq!(json_str(&j, "body", 0).unwrap().0, "two words");
        let name_at = j.find("\"name\":\"bounds.exe\"").unwrap();
        let url_at = j[..name_at].rfind("\"url\":").unwrap();
        assert!(json_str(&j, "url", url_at).unwrap().0.ends_with("/assets/9"));
    }

    /// With BOUNDS_RELEASE_JSON set to a saved reply of the releases API, the asset lookup finds both programs.
    #[test]
    #[ignore]
    fn finds_both_assets_in_a_real_reply() {
        let Some(path) = std::env::var_os("BOUNDS_RELEASE_JSON") else { return };
        let j = compact_json(&std::fs::read_to_string(path).unwrap());
        let asset = |name: &str| -> Option<String> {
            let name_at = j.find(&format!("\"name\":\"{name}\""))?;
            let url_at = j[..name_at].rfind("\"url\":")?;
            json_str(&j, "url", url_at).map(|(u, _)| u)
        };
        assert!(asset(ASSET).unwrap().contains("/releases/assets/"));
        assert!(asset(SETTINGS_ASSET).unwrap().contains("/releases/assets/"));
        // The hashes the updater checks downloads against are there for both programs, and differ.
        let (a, b) = (asset_digest(&j, ASSET).unwrap(), asset_digest(&j, SETTINGS_ASSET).unwrap());
        assert_ne!(a, b);
        eprintln!("{ASSET} {a}\n{SETTINGS_ASSET} {b}");
        assert!(json_str(&j, "tag_name", 0).unwrap().0.starts_with('v'));
    }

    #[test]
    fn reads_the_digest_of_the_right_asset() {
        let h1 = "a".repeat(64);
        let h2 = "b".repeat(64);
        let j = format!("{{\"assets\":[{{\"url\":\"u1\",\"name\":\"bounds.exe\",\"digest\":\"sha256:{h1}\",\"browser_download_url\":\"x\"}},{{\"url\":\"u2\",\"name\":\"bounds-settings.exe\",\"digest\":\"sha256:{h2}\",\"browser_download_url\":\"y\"}}]}}");
        assert_eq!(asset_digest(&j, "bounds.exe").unwrap(), h1);
        assert_eq!(asset_digest(&j, "bounds-settings.exe").unwrap(), h2);
        // An asset without a digest does not borrow the next one's.
        let none = format!("{{\"assets\":[{{\"name\":\"bounds.exe\",\"browser_download_url\":\"x\"}},{{\"name\":\"other\",\"digest\":\"sha256:{h2}\",\"browser_download_url\":\"y\"}}]}}");
        assert!(asset_digest(&none, "bounds.exe").is_none());
    }

    #[test]
    fn reads_a_checksum_list() {
        let h = "c".repeat(64);
        let sums = format!("{h}  bounds.exe\n{} *bounds-settings.exe\n", "d".repeat(64));
        assert_eq!(sum_for(&sums, "bounds.exe").unwrap(), h);
        assert_eq!(sum_for(&sums, "bounds-settings.exe").unwrap(), "d".repeat(64));
        assert!(sum_for(&sums, "missing.exe").is_none());
    }

    #[test]
    fn a_download_with_the_wrong_hash_is_refused() {
        let mut file = vec![b'M', b'Z'];
        file.extend(std::iter::repeat(7u8).take(120_000));
        let good = crate::sha256::hex(&file);
        assert!(verified(&file, &good).is_ok());
        assert!(verified(&file, &"0".repeat(64)).is_err());
        // Something that is not a program is refused even with a matching hash.
        let junk = vec![b'x'; 120_000];
        assert!(verified(&junk, &crate::sha256::hex(&junk)).is_err());
        // A short reply (an error page) is refused.
        assert!(verified(b"MZ", &crate::sha256::hex(b"MZ")).is_err());
    }

    #[test]
    fn finds_json_strings_and_escapes() {
        let j = r#"{"tag_name":"v0.2.0","body":"line1\nline \"two\"","assets":[{"url":"https://api.github.com/repos/o/r/releases/assets/7","id":7,"name":"bounds.exe"}]}"#;
        assert_eq!(json_str(j, "tag_name", 0).unwrap().0, "v0.2.0");
        assert_eq!(json_str(j, "body", 0).unwrap().0, "line1\nline \"two\"");
        let name_at = j.find("\"name\":\"bounds.exe\"").unwrap();
        let url_at = j[..name_at].rfind("\"url\":").unwrap();
        assert!(json_str(j, "url", url_at).unwrap().0.ends_with("/assets/7"));
    }
}
