//! In-app updates for the Rust edition: looks for a newer release on GitHub,
//! downloads it and checks it against the checksum GitHub publishes for it.
//! Installing is the platform's part (Windows swaps the exe, Android hands the
//! APK to the system installer).

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const RELEASES_API: &str =
    "https://api.github.com/repos/zaxdroo/FRF-Music/releases?per_page=30";
/// How often the app checks GitHub for a newer release while open.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(30 * 60);
/// Downloads are only ever taken from this project's own releases (both current and renamed owner).
const DOWNLOAD_PREFIXES: &[&str] = &[
    "https://github.com/zaxdroo/FRF-Music/releases/download/",
    "https://github.com/zaxslikesu456-ship-it/FRF-Music/releases/download/",
];
/// Releases of this edition. The main app's releases are not offered here.
const TAG_PREFIX: &str = "rust-v";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub enum UpdateState {
    /// Nothing to show: not checked yet, up to date, or put off with "Later".
    Idle,
    Available(Release),
    Downloading { release: Release, percent: u8 },
    Ready { release: Release, file: PathBuf },
    Failed { release: Release, message: String },
}

fn parse_version(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.split('.').map(|p| p.parse::<u64>().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

/// The newest release after `current` that has a file ending in `suffix`.
pub fn pick_release(releases: &serde_json::Value, suffix: &str, current: &str) -> Option<Release> {
    let current = parse_version(current)?;
    releases
        .as_array()?
        .iter()
        .filter(|r| r["draft"].as_bool() != Some(true))
        .filter_map(|r| {
            let text = r["tag_name"].as_str()?.strip_prefix(TAG_PREFIX)?;
            let version = parse_version(text).filter(|v| *v > current)?;
            let asset = r["assets"].as_array()?.iter().find(|a| {
                a["name"].as_str().is_some_and(|n| n.ends_with(suffix))
            })?;
            let url = asset["browser_download_url"].as_str()?;
            // No checksum, no install.
            let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
            if !DOWNLOAD_PREFIXES.iter().any(|p| url.starts_with(p)) {
                return None;
            }
            let release = Release {
                version: text.to_string(),
                url: url.to_string(),
                sha256: sha256.to_ascii_lowercase(),
                size: asset["size"].as_u64()?,
            };
            Some((version, release))
        })
        .max_by_key(|(version, _)| *version)
        .map(|(_, release)| release)
}

async fn latest(
    client: &reqwest::Client,
    suffix: &str,
    current: &str,
) -> Result<Option<Release>, String> {
    let response = client
        .get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let releases: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
    Ok(pick_release(&releases, suffix, current))
}

/// Downloads the release into `folder`. The file only gets its real name once
/// its size and checksum match what GitHub published.
pub async fn download(
    release: &Release,
    folder: &Path,
    file_name: &str,
    mut progress: impl FnMut(u8),
) -> Result<PathBuf, String> {
    use std::io::Write;
    if !DOWNLOAD_PREFIXES.iter().any(|p| release.url.starts_with(p)) {
        return Err("Not an FRF Music release".to_string());
    }
    // No overall time limit (slow connections), but a stall gives up.
    let client = reqwest::Client::builder()
        .user_agent("FRF-Music-updater")
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let mut response = client
        .get(&release.url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| "Could not download. Check your connection.".to_string())?;

    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let target = folder.join(file_name);
    let part = folder.join(format!("{file_name}.part"));
    let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut received = 0u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "The download stopped. Try again.".to_string())?
    {
        received += chunk.len() as u64;
        if received > release.size {
            break;
        }
        hash.update(&chunk);
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        progress((received * 100 / release.size.max(1)) as u8);
    }
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);

    let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if received != release.size || found != release.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err("The download did not match the release, so it was thrown away.".to_string());
    }
    std::fs::rename(&part, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

fn old_exe(exe: &Path) -> PathBuf {
    exe.with_extension("exe.old")
}

/// Windows lets a running exe be renamed but not overwritten: it moves aside
/// and the new one takes its name, so shortcuts keep working.
#[allow(dead_code)]
pub fn replace_exe(new_file: &Path, exe: &Path) -> std::io::Result<()> {
    let old = old_exe(exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old)?;
    if let Err(e) = std::fs::copy(new_file, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(e);
    }
    let _ = std::fs::remove_file(new_file);
    Ok(())
}

/// Removes the exe left over from an update. Right after updating, this also
/// waits for the old app to close (its file cannot be removed until it has).
#[allow(dead_code)]
pub fn finish_update(exe: &Path, just_updated: bool) {
    let old = old_exe(exe);
    let tries = if just_updated { 100 } else { 1 };
    for _ in 0..tries {
        if !old.exists() || std::fs::remove_file(&old).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The update prompt's state, shared with the download running behind it.
pub struct Updater {
    state: Mutex<UpdateState>,
    put_off_version: Mutex<Option<String>>,
}

fn should_apply_discovered_release(current: &UpdateState, found: &Release) -> bool {
    let Some(found_v) = parse_version(&found.version) else {
        return false;
    };
    match current {
        UpdateState::Idle => true,
        UpdateState::Available(r) | UpdateState::Failed { release: r, .. } => {
            parse_version(&r.version).is_some_and(|cur_v| found_v > cur_v)
        }
        UpdateState::Downloading { .. } | UpdateState::Ready { .. } => false,
    }
}

impl Updater {
    /// Checks on startup and every 30 minutes in the background.
    pub fn start(
        runtime: &tokio::runtime::Handle,
        client: reqwest::Client,
        suffix: &'static str,
        current: &'static str,
        repaint: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        let updater = Arc::new(Self {
            state: Mutex::new(UpdateState::Idle),
            put_off_version: Mutex::new(None),
        });
        let shared = updater.clone();
        runtime.spawn(async move {
            loop {
                // Offline or GitHub busy: say nothing, the next 30-minute check asks again.
                if let Ok(Some(release)) = latest(&client, suffix, current).await {
                    let changed = {
                        let mut st = shared.state.lock().unwrap();
                        if should_apply_discovered_release(&st, &release) {
                            let mut dismissed = shared.put_off_version.lock().unwrap();
                            if dismissed.as_deref() != Some(release.version.as_str()) {
                                *dismissed = None;
                                *st = UpdateState::Available(release);
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    };
                    if changed {
                        repaint();
                    }
                }
                tokio::time::sleep(CHECK_INTERVAL).await;
            }
        });
        updater
    }

    pub fn state(&self) -> UpdateState {
        let st = self.state.lock().unwrap().clone();
        let dismissed = self.put_off_version.lock().unwrap();
        match &st {
            UpdateState::Available(r) | UpdateState::Failed { release: r, .. }
                if dismissed.as_deref() == Some(r.version.as_str()) =>
            {
                UpdateState::Idle
            }
            _ => st,
        }
    }

    fn set(&self, state: UpdateState) {
        *self.state.lock().unwrap() = state;
    }

    /// "Later": hides this version until a newer one appears or the app restarts.
    pub fn put_off(&self) {
        let ver = {
            let st = self.state.lock().unwrap();
            match &*st {
                UpdateState::Available(r) | UpdateState::Failed { release: r, .. } => {
                    Some(r.version.clone())
                }
                _ => None,
            }
        };
        if let Some(v) = ver {
            *self.put_off_version.lock().unwrap() = Some(v);
        }
    }

    pub fn fail(&self, release: Release, message: String) {
        self.set(UpdateState::Failed { release, message });
    }

    pub fn begin_download(
        self: &Arc<Self>,
        runtime: &tokio::runtime::Handle,
        release: Release,
        folder: PathBuf,
        file_name: &'static str,
        repaint: impl Fn() + Send + Sync + 'static,
    ) {
        self.set(UpdateState::Downloading { release: release.clone(), percent: 0 });
        let shared = self.clone();
        runtime.spawn(async move {
            let mut shown = 0u8;
            let result = download(&release, &folder, file_name, |percent| {
                if percent != shown {
                    shown = percent;
                    shared.set(UpdateState::Downloading { release: release.clone(), percent });
                    repaint();
                }
            })
            .await;
            match result {
                Ok(file) => shared.set(UpdateState::Ready { release: release.clone(), file }),
                Err(message) => shared.fail(release.clone(), message),
            }
            repaint();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, name: &str, digest: Option<&str>, url_base: &str) -> serde_json::Value {
        json!({
            "tag_name": tag,
            "draft": false,
            "assets": [{ "name": name, "browser_download_url": format!("{url_base}{tag}/{name}"), "digest": digest, "size": 10 }]
        })
    }

    #[test]
    fn offers_only_a_newer_release_of_this_edition_with_a_checksum() {
        let good = Some("sha256:AB12");
        let prefix = DOWNLOAD_PREFIXES[0];
        let old_prefix = DOWNLOAD_PREFIXES[1];
        let list = json!([
            release("v9.9.9", "FRF-Music-9.9.9-windows.exe", good, prefix),
            release("rust-v7.0.2", "x-windows.exe", good, prefix),
            release("rust-v7.1.0", "x-windows.exe", good, old_prefix),
            release("rust-v7.3.0", "x-windows.exe", None, prefix),
            release("rust-v7.4.0", "x-windows.exe", good, "https://example.com/"),
            release("rust-v7.5.0", "x-android.apk", good, prefix),
        ]);
        let found = pick_release(&list, "-windows.exe", "7.0.2").unwrap();
        assert_eq!(found.version, "7.1.0");
        assert_eq!(found.sha256, "ab12");
        assert!(pick_release(&list, "-windows.exe", "7.1.0").is_none());
    }

    #[test]
    fn periodic_check_interval_is_30_minutes_and_newer_release_replaces_dismissed() {
        assert_eq!(CHECK_INTERVAL, Duration::from_secs(1800));
        let r1 = Release {
            version: "7.0.5".into(),
            url: "https://github.com/zaxdroo/FRF-Music/releases/download/rust-v7.0.5/a.exe".into(),
            sha256: "aa".into(),
            size: 10,
        };
        let r2 = Release {
            version: "7.0.6".into(),
            url: "https://github.com/zaxdroo/FRF-Music/releases/download/rust-v7.0.6/a.exe".into(),
            sha256: "bb".into(),
            size: 10,
        };
        let updater = Updater {
            state: Mutex::new(UpdateState::Available(r1.clone())),
            put_off_version: Mutex::new(None),
        };
        updater.put_off();
        assert!(matches!(updater.state(), UpdateState::Idle));
        assert!(!should_apply_discovered_release(&UpdateState::Available(r1.clone()), &r1));
        assert!(should_apply_discovered_release(&UpdateState::Available(r1.clone()), &r2));
        assert!(!should_apply_discovered_release(
            &UpdateState::Downloading { release: r1, percent: 40 },
            &r2,
        ));
    }

    #[test]
    fn the_new_exe_takes_the_old_ones_name_and_the_old_one_is_removed() {
        let dir = std::env::temp_dir().join(format!("frf-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("app.exe");
        let new = dir.join("download.bin");
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(&new, "new").unwrap();
        replace_exe(&new, &exe).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        assert!(!new.exists());
        finish_update(&exe, false);
        assert!(!old_exe(&exe).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Needs the network: `cargo test --release update -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn finds_downloads_and_checks_the_real_release() {
        let client = reqwest::Client::builder().user_agent("FRF-Music-test").build().unwrap();
        let found = latest(&client, "-windows.exe", "0.0.1").await.unwrap().unwrap();
        let dir = std::env::temp_dir().join("frf-update-live");
        let file = download(&found, &dir, "update.bin", |_| {}).await.unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().len(), found.size);
        let mut wrong = found.clone();
        wrong.sha256 = "0".repeat(64);
        assert!(download(&wrong, &dir, "bad.bin", |_| {}).await.is_err());
        assert!(!dir.join("bad.bin").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
