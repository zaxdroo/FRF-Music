//! In-app updates for the Windows app. The download, checksum check and exe
//! swap are the same code the Rust edition uses.

#[path = "../../pc-rust/src/update.rs"]
#[allow(dead_code)]
mod shared;

pub use shared::finish_update;

/// Downloads the release exe, checks it, puts it in this one's place and
/// restarts. The page only finds the release; everything it passes is checked.
#[tauri::command]
pub async fn install_update(
    app: tauri::AppHandle,
    url: String,
    sha256: String,
    size: u64,
) -> Result<(), String> {
    use tauri::Manager;
    let release = shared::Release { version: String::new(), url, sha256, size };
    let folder = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("updates");
    let file = shared::download(&release, &folder, "FRF-Music-update.exe", |_| {}).await?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    shared::replace_exe(&file, &exe).map_err(|e| {
        format!("Could not replace the app ({e}). Get it from the downloads page.")
    })?;
    std::process::Command::new(&exe)
        .arg("--after-update")
        .spawn()
        .map_err(|e| format!("Updated, but it could not restart: {e}"))?;
    app.exit(0);
    Ok(())
}
