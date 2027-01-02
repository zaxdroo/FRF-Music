use crate::storage::{now_ms, Store};
use boa_engine::{Context, Source};
use std::sync::{mpsc, Arc, Mutex};
use tokio::sync::oneshot;

const PLAYER_JS_RAM_TTL_MS: u64 = 90 * 1000;
const BOA_IDLE_SHUTDOWN_SECS: u64 = 20;

enum SolverJob {
    Decipher {
        base_js: String,
        sig: Option<String>,
        n: Option<String>,
        reply: oneshot::Sender<Result<(Option<String>, Option<String>), String>>,
    },
}

/// Fully lazy Boa JS decipher worker: allocates ZERO OS threads and ZERO Boa VM heap
/// at startup (direct InnerTube clients like VISIONOS never need JS deciphering).
/// If a `signatureCipher` stream is ever encountered, spawns a worker thread on demand
/// and automatically drops the Boa `Context` and exits after 60s of inactivity.
pub struct JsDecipherWorker {
    tx: Mutex<Option<mpsc::Sender<SolverJob>>>,
    store: Arc<Store>,
    client: reqwest::Client,
    mem_cache: tokio::sync::Mutex<Option<(String, u64, u64)>>,
}

impl JsDecipherWorker {
    pub fn spawn(client: reqwest::Client, store: Arc<Store>) -> Arc<Self> {
        Arc::new(Self {
            tx: Mutex::new(None),
            store,
            client,
            mem_cache: tokio::sync::Mutex::new(None),
        })
    }

    fn send_job(&self, job: SolverJob) -> Result<(), String> {
        let mut guard = self.tx.lock().unwrap();
        if let Some(ref sender) = *guard {
            match sender.send(job) {
                Ok(()) => return Ok(()),
                Err(mpsc::SendError(returned_job)) => {
                    *guard = None;
                    let new_tx = spawn_lazy_boa_thread()?;
                    let send_res = new_tx.send(returned_job);
                    *guard = Some(new_tx);
                    return send_res.map_err(|_| "solver stopped".to_string());
                }
            }
        }
        let new_tx = spawn_lazy_boa_thread()?;
        let send_res = new_tx.send(job);
        *guard = Some(new_tx);
        send_res.map_err(|_| "solver stopped".to_string())
    }

    pub async fn fetch_player_js(&self) -> Result<(String, u64), String> {
        let mut guard = self.mem_cache.lock().await;
        if let Some((ref js, sts, fetched_at)) = *guard {
            if now_ms().saturating_sub(fetched_at) < PLAYER_JS_RAM_TTL_MS {
                return Ok((js.clone(), sts));
            }
        }

        let iframe = tokio::time::timeout(
            std::time::Duration::from_secs(6),
            self.client.get("https://www.youtube.com/iframe_api").send(),
        )
        .await
        .map_err(|_| "iframe_api timeout".to_string())?
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;

        let player_id = extract_between(&iframe, "player\\/", "\\/")
            .or_else(|| extract_between(&iframe, "player/", "/"))
            .ok_or_else(|| "player id not found".to_string())?;

        let cache_dir = self.store.data_dir.join("player_js");
        let _ = std::fs::create_dir_all(&cache_dir);
        let gz_path = cache_dir.join(format!("{player_id}.js.gz"));
        let legacy_path = cache_dir.join(format!("{player_id}.js"));

        let base_js = if gz_path.exists() {
            let gz_bytes = tokio::fs::read(&gz_path)
                .await
                .map_err(|e| e.to_string())?;
            gunzip_to_string(&gz_bytes).map_err(|e| e.to_string())?
        } else if legacy_path.exists() {
            let js = tokio::fs::read_to_string(&legacy_path)
                .await
                .map_err(|e| e.to_string())?;
            if let Ok(gz) = gzip_bytes(js.as_bytes()) {
                if tokio::fs::write(&gz_path, gz).await.is_ok() {
                    let _ = tokio::fs::remove_file(&legacy_path).await;
                }
            }
            js
        } else {
            let url = format!("https://www.youtube.com/s/player/{player_id}/player_ias.vflset/en_US/base.js");
            let js = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                self.client.get(&url).send(),
            )
            .await
            .map_err(|_| "base.js timeout".to_string())?
            .map_err(|e| e.to_string())?
            .text()
            .await
            .map_err(|e| e.to_string())?;
            if let Ok(gz) = gzip_bytes(js.as_bytes()) {
                let _ = tokio::fs::write(&gz_path, gz).await;
            }
            js
        };
        prune_old_player_js(&cache_dir, &format!("{player_id}.js.gz"));

        let sts = extract_sts(&base_js).unwrap_or(20400);
        *guard = Some((base_js.clone(), sts, now_ms()));
        Ok((base_js, sts))
    }

    pub async fn decipher_params(
        &self,
        base_js: String,
        sig: Option<String>,
        n: Option<String>,
    ) -> Result<(Option<String>, Option<String>), String> {
        let (tx, rx) = oneshot::channel();
        self.send_job(SolverJob::Decipher {
            base_js,
            sig,
            n,
            reply: tx,
        })?;
        tokio::time::timeout(std::time::Duration::from_secs(4), rx)
            .await
            .map_err(|_| "solver timeout".to_string())?
            .map_err(|_| "solver dropped".to_string())?
    }
}

fn spawn_lazy_boa_thread() -> Result<mpsc::Sender<SolverJob>, String> {
    let (tx, rx) = mpsc::channel::<SolverJob>();
    std::thread::Builder::new()
        .name("frf-boa-decipher".into())
        .spawn(move || {
            let mut ctx = Context::default();
            let mut cached_hash: u64 = 0;
            let mut ready_funcs = false;

            while let Ok(job) = rx.recv_timeout(std::time::Duration::from_secs(BOA_IDLE_SHUTDOWN_SECS)) {
                match job {
                    SolverJob::Decipher {
                        base_js,
                        sig,
                        n,
                        reply,
                    } => {
                        let h = simple_hash(&base_js);
                        if h != cached_hash || !ready_funcs {
                            ctx = Context::default();
                            ready_funcs = setup_player_helpers(&mut ctx, &base_js);
                            cached_hash = h;
                        }
                        let res = run_transforms(&mut ctx, ready_funcs, sig, n);
                        let _ = reply.send(res);
                    }
                }
            }
            // Context drops here after idle timeout, freeing the entire Boa JS VM heap.
            drop(ctx);
            crate::win_integration::trim_process_working_set();
        })
        .map_err(|e| format!("spawn boa thread failed: {e}"))?;
    Ok(tx)
}

fn simple_hash(s: &str) -> u64 {
    let mut h: u64 = 14695981039346656037;
    for b in s.as_bytes().iter().step_by((s.len() / 2048).max(1)) {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h ^ (s.len() as u64)
}

fn extract_between<'a>(src: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let i = src.find(start)? + start.len();
    let j = src[i..].find(end)?;
    Some(&src[i..i + j])
}

fn extract_sts(js: &str) -> Option<u64> {
    let key = "signatureTimestamp:";
    let pos = js.find(key)? + key.len();
    let digits: String = js[pos..]
        .chars()
        .skip_while(|c| c.is_whitespace())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// Extracts and compiles the classic `signatureCipher` split-helper snippet from `base.js`
/// into a clean global `window.__frfSig(s)` inside Boa.
fn setup_player_helpers(ctx: &mut Context, js: &str) -> bool {
    let sig_fn_src = extract_sig_fn(js);
    if let Some(snippet) = sig_fn_src {
        let _ = ctx.eval(Source::from_bytes(snippet.as_bytes()));
    }
    true
}

fn extract_sig_fn(js: &str) -> Option<String> {
    // Look for `a=a.split("");XY.ab(a,3);...;return a.join("")`
    let needle = ".split(\"\");";
    let mut search_from = 0usize;
    while let Some(rel) = js[search_from..].find(needle) {
        let pos = search_from + rel;
        let window_end = (pos + 400).min(js.len());
        let slice = &js[pos..window_end];
        if let Some(ret) = slice.find(".join(\"\")") {
            if let Some(fn_start) = js[..pos].rfind("function(") {
                let helper_body_end = pos + ret + ".join(\"\")".len();
                let fn_body = &js[fn_start..helper_body_end];
                if let Some(dot) = slice[needle.len()..].find('.') {
                    let after_dot = needle.len();
                    let helper_obj_name: String = slice[after_dot..after_dot + dot]
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .collect();
                    if !helper_obj_name.is_empty() {
                        let decl = format!("var {helper_obj_name}={{");
                        if let Some(obj_pos) = js.find(&decl) {
                            if let Some(obj_end) = js[obj_pos..].find("};") {
                                let obj_code = &js[obj_pos..obj_pos + obj_end + 2];
                                return Some(format!(
                                    "{obj_code}\nvar __frfSig = {fn_body}}};"
                                ));
                            }
                        }
                    }
                }
            }
        }
        search_from = pos + needle.len();
    }
    None
}

fn run_transforms(
    ctx: &mut Context,
    _ready: bool,
    sig: Option<String>,
    n: Option<String>,
) -> Result<(Option<String>, Option<String>), String> {
    let out_sig = if let Some(s) = sig {
        let arg = serde_json::to_string(&s).unwrap_or_else(|_| "\"\"".into());
        let call = format!("typeof __frfSig === 'function' ? String(__frfSig({arg})) : ''");
        match ctx.eval(Source::from_bytes(call.as_bytes())) {
            Ok(v) => {
                let res = v
                    .to_string(ctx)
                    .map(|js_s| js_s.to_std_string_escaped())
                    .unwrap_or_default();
                if res.is_empty() { None } else { Some(res) }
            }
            Err(_) => None,
        }
    } else {
        None
    };
    let _ = n;
    Ok((out_sig, None))
}

fn gzip_bytes(raw: &[u8]) -> std::io::Result<Vec<u8>> {
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw)?;
    enc.finish()
}

fn gunzip_to_string(gz: &[u8]) -> std::io::Result<String> {
    use flate2::read::GzDecoder;
    use std::io::Read;
    let mut dec = GzDecoder::new(gz);
    let mut out = String::new();
    dec.read_to_string(&mut out)?;
    Ok(out)
}

fn prune_old_player_js(cache_dir: &std::path::Path, keep_filename: &str) {
    let Ok(rd) = std::fs::read_dir(cache_dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name != keep_filename && (name.ends_with(".js") || name.ends_with(".js.gz")) {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_and_evaluates_sig_cipher_with_boa() {
        let fake_js = r#"
var XY={ab:function(a,b){a.splice(0,b)},cd:function(a){a.reverse()}};
var foo=function(a){a=a.split("");XY.cd(a);XY.ab(a,1);return a.join("")};
"#;
        let mut ctx = Context::default();
        assert!(setup_player_helpers(&mut ctx, fake_js));
        let (sig, _) = run_transforms(&mut ctx, true, Some("abcde".into()), None).unwrap();
        // reverse("abcde") -> "edcba", splice(0,1) -> "dcba"
        assert_eq!(sig.as_deref(), Some("dcba"));
    }

    #[test]
    fn player_js_gzip_roundtrip_and_prune_removes_stale_versions() {
        let sample = "var player = function(a){return a;};".repeat(80);
        let gz = gzip_bytes(sample.as_bytes()).unwrap();
        assert!(gz.len() < sample.len() / 3);
        assert_eq!(gunzip_to_string(&gz).unwrap(), sample);

        let dir = std::env::temp_dir().join(format!("frf_pjs_{}", now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old1.js"), b"old").unwrap();
        std::fs::write(dir.join("old2.js.gz"), b"old").unwrap();
        std::fs::write(dir.join("cur.js.gz"), &gz).unwrap();
        prune_old_player_js(&dir, "cur.js.gz");
        assert!(!dir.join("old1.js").exists());
        assert!(!dir.join("old2.js.gz").exists());
        assert!(dir.join("cur.js.gz").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
