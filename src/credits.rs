//! The Credits page's people: the project owner and the other contributors, with their GitHub pictures.
//! Fetched the first time the page is opened and kept next to the settings. Best effort: without a
//! picture the page shows an initial instead.
use std::path::PathBuf;

use crate::model::data_dir;
use crate::update;

pub const OWNER: &str = "MAGOOSKEE";

fn folder() -> PathBuf {
    let d = data_dir().join("avatars");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// GitHub serves PNG or JPEG; the file name has to say which for it to load.
pub(crate) fn extension(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else {
        None
    }
}

fn safe(login: &str) -> bool {
    !login.is_empty() && login.len() < 40 && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// A picture already on disk.
pub fn cached(login: &str) -> Option<PathBuf> {
    if !safe(login) {
        return None;
    }
    ["png", "jpg"].iter().map(|e| folder().join(format!("{login}.{e}"))).find(|p| p.is_file())
}

/// Fetch (or reuse) a user's picture.
pub fn avatar(login: &str) -> Option<PathBuf> {
    if let Some(p) = cached(login) {
        return Some(p);
    }
    if !safe(login) {
        return None;
    }
    let tmp = folder().join(format!("{login}.download"));
    update::download_file(&format!("https://github.com/{login}.png?size=128"), &tmp).ok()?;
    let data = std::fs::read(&tmp).ok()?;
    let _ = std::fs::remove_file(&tmp);
    let out = folder().join(format!("{login}.{}", extension(&data)?));
    std::fs::write(&out, data).ok()?;
    Some(out)
}

/// Logins of the repository's contributors, most active first, without the owner and without bots.
pub fn contributors(repo: &str) -> Vec<String> {
    let Ok(json) = update::github_get(&format!("repos/{repo}/contributors?per_page=30")) else { return vec![] };
    logins(&json).into_iter().filter(|l| !l.eq_ignore_ascii_case(OWNER)).collect()
}

fn logins(json: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = json;
    while let Some(i) = rest.find("\"login\":\"") {
        rest = &rest[i + 9..];
        if let Some(end) = rest.find('"') {
            let l = &rest[..end];
            if safe(l) && !out.iter().any(|x: &String| x == l) {
                out.push(l.to_string());
            }
            rest = &rest[end..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_are_kept() {
        assert_eq!(extension(b"\x89PNG\r\n\x1a\nrest"), Some("png"));
        assert_eq!(extension(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(extension(b"<html>not found</html>"), None);
    }

    #[test]
    fn reads_logins_from_the_contributors_reply() {
        let j = r#"[{"login":"MAGOOSKEE","id":1},{"login":"someone-else","id":2},{"login":"dependabot[bot]","id":3}]"#;
        assert_eq!(logins(j), vec!["MAGOOSKEE", "someone-else"]);
    }
}
