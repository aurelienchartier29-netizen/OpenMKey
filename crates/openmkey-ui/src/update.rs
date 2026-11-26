//! Updates from the GitHub releases of OpenMKey.
//!
//! One request to `releases/latest` gives the newest version. When running as an
//! AppImage, the new AppImage is downloaded next to the current one, verified
//! (size, SHA-256 from the `.sha256` file published with it, AppImage type-2 magic),
//! then atomically renamed over the running file; OpenMKey restarts from it.
//! Other installs (distribution packages, source builds) open the release page.
//!
//! Rules: only URLs of this repository's GitHub releases are fetched, and the SHA-256 file is
//! mandatory: a release without it is never installed automatically.
//!
//! Developer hooks, compiled into debug builds only: `OPENMKEY_DEV_UPDATE_URL` (another
//! `releases/latest` document, `http://` accepted) and `OPENMKEY_DEV_PRETEND_VERSION`.

use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Duration;

pub const OWNER: &str = "aurelienchartier29-netizen";
pub const REPO: &str = "OpenMKey";
pub const REPO_URL: &str = "https://github.com/aurelienchartier29-netizen/OpenMKey";
const MAX_DOWNLOAD: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub page: String,
    pub notes: String,
    pub asset: Option<Asset>,
    pub checksum: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Check {
    UpToDate(String),
    Available(Release),
}

fn dev_var(name: &str) -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var(name).ok()
    } else {
        None
    }
}

pub fn current_version() -> String {
    dev_var("OPENMKEY_DEV_PRETEND_VERSION").unwrap_or_else(|| openmkey_core::VERSION.to_string())
}

/// Is this URL one OpenMKey may download from?
pub fn allowed_url(url: &str) -> bool {
    let api = format!("https://api.github.com/repos/{OWNER}/{REPO}/");
    let dl = format!("https://github.com/{OWNER}/{REPO}/releases/download/");
    if url.starts_with(&api) || url.starts_with(&dl) {
        return true;
    }
    // Debug builds: the local test server given by OPENMKEY_DEV_UPDATE_URL.
    dev_var("OPENMKEY_DEV_UPDATE_URL").is_some_and(|dev| {
        let origin: String = dev.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
        !origin.is_empty() && url.starts_with(&format!("{origin}/"))
    })
}

fn checked(url: &str) -> Result<&str> {
    if !allowed_url(url) {
        bail!(openmkey_core::tr!(
            "adresse refusée (hors des releases GitHub d'OpenMKey) : {}",
            "refused URL (not an OpenMKey GitHub release): {}",
            url
        ));
    }
    Ok(url)
}

/// Running from an AppImage that can replace itself?
pub fn appimage_path() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("APPIMAGE")?);
    p.is_file().then_some(p)
}

fn parse(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap_or("")
        .split('.')
        .map(|x| x.parse::<u64>().unwrap_or(0))
        .collect()
}

/// `a` strictly newer than `b`?
pub fn newer(a: &str, b: &str) -> bool {
    let (mut x, mut y) = (parse(a), parse(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x > y
}

/// HTTPS client. The system certificate store is tried first (corporate proxies with
/// their own CA), then the root certificates bundled in the binary.
fn agent_with(system_roots: bool) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    let roots = if system_roots {
        RootCerts::PlatformVerifier
    } else {
        RootCerts::WebPki
    };
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent(format!("OpenMKey/{} (+{REPO_URL})", openmkey_core::VERSION))
        .tls_config(TlsConfig::builder().root_certs(roots).build())
        .build()
        .into()
}

/// GET with a fallback to the bundled roots when the system store is unusable.
fn get(url: &str, accept: Option<&str>) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let call = |a: ureq::Agent| {
        let mut r = a.get(url);
        if let Some(h) = accept {
            r = r.header("Accept", h);
        }
        r.call()
    };
    match call(agent_with(true)) {
        Err(ureq::Error::Tls(_)) | Err(ureq::Error::Rustls(_)) => call(agent_with(false)),
        other => other,
    }
}

fn latest_url() -> String {
    dev_var("OPENMKEY_DEV_UPDATE_URL")
        .unwrap_or_else(|| format!("https://api.github.com/repos/{OWNER}/{REPO}/releases/latest"))
}

pub fn check() -> Result<Check> {
    use openmkey_core::tr;
    let url = latest_url();
    let mut resp =
        get(checked(&url)?, Some("application/vnd.github+json")).map_err(|e| match e {
            ureq::Error::StatusCode(404) => {
                anyhow!(tr!(
                    "aucune version publiée sur GitHub pour l'instant",
                    "no version published on GitHub yet"
                ))
            }
            other => anyhow!(tr!(
                "GitHub injoignable : {}",
                "GitHub unreachable: {}",
                other
            )),
        })?;
    let body = resp.body_mut().read_to_string()?;
    let v: serde_json::Value = serde_json::from_str(&body)
        .context(tr!("réponse GitHub illisible", "unreadable GitHub answer"))?;
    let tag = v["tag_name"]
        .as_str()
        .ok_or_else(|| anyhow!("release without tag"))?;
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    if !newer(&version, &current_version()) {
        return Ok(Check::UpToDate(version));
    }
    let assets = v["assets"].as_array().cloned().unwrap_or_default();
    let pick = |pred: &dyn Fn(&str) -> bool| {
        assets
            .iter()
            .find(|a| a["name"].as_str().map(pred).unwrap_or(false))
            .cloned()
    };
    let asset = pick(&|n: &str| n.ends_with(".AppImage") && n.contains("x86_64")).map(|a| Asset {
        name: a["name"].as_str().unwrap_or_default().to_string(),
        url: a["browser_download_url"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        size: a["size"].as_u64().unwrap_or(0),
    });
    let checksum = asset.as_ref().and_then(|a| {
        let want = format!("{}.sha256", a.name);
        pick(&|n: &str| n == want)
            .and_then(|c| c["browser_download_url"].as_str().map(String::from))
    });
    Ok(Check::Available(Release {
        version,
        page: v["html_url"].as_str().unwrap_or(REPO_URL).to_string(),
        notes: v["body"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(1200)
            .collect(),
        asset,
        checksum,
    }))
}

/// Download, verify and install the release over the running AppImage.
/// `progress(done, total)` is called from this thread.
pub fn install(rel: &Release, progress: impl FnMut(u64, u64)) -> Result<PathBuf> {
    use openmkey_core::tr;
    let target = appimage_path().ok_or_else(|| {
        anyhow!(tr!(
            "mise à jour automatique réservée à l'AppImage",
            "automatic updates need the AppImage"
        ))
    })?;
    install_to(rel, &target, progress)
}

fn install_to(
    rel: &Release,
    target: &std::path::Path,
    mut progress: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    use openmkey_core::tr;
    let target = target.to_path_buf();
    let asset = rel.asset.as_ref().ok_or_else(|| {
        anyhow!(tr!(
            "la release ne contient pas d'AppImage x86_64",
            "the release has no x86_64 AppImage"
        ))
    })?;
    let dir = target
        .parent()
        .ok_or_else(|| anyhow!("AppImage folder not found"))?;
    // The SHA-256 file is mandatory, and fetched first: no point downloading without it.
    let sum_url = rel.checksum.as_ref().ok_or_else(|| {
        anyhow!(tr!(
            "la release ne publie pas de somme SHA-256 : installation automatique refusée",
            "the release has no SHA-256 file: automatic installation refused"
        ))
    })?;
    checked(&asset.url)?;
    let expected = {
        let mut r = get(checked(sum_url)?, None)?;
        let txt = r.body_mut().with_config().limit(4096).read_to_string()?;
        txt.split_whitespace().next().unwrap_or("").to_lowercase()
    };
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!(tr!("fichier SHA-256 invalide", "invalid SHA-256 file"));
    }
    let part = dir.join(format!(".{}.part", asset.name));
    let mut resp = get(&asset.url, None)
        .map_err(|e| anyhow!(tr!("téléchargement : {}", "download: {}", e)))?;
    let total = asset.size.max(1);
    let mut reader = resp.body_mut().with_config().limit(MAX_DOWNLOAD).reader();
    let mut file = std::fs::File::create(&part).with_context(|| {
        tr!(
            "écriture impossible dans {}",
            "cannot write to {}",
            dir.display()
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(done, total);
    }
    file.sync_all()?;
    drop(file);
    let fail = |msg: String| -> Result<PathBuf> {
        let _ = std::fs::remove_file(&part);
        bail!(msg)
    };
    if asset.size > 0 && done != asset.size {
        return fail(tr!(
            "taille inattendue ({} au lieu de {} octets)",
            "unexpected size ({} instead of {} bytes)",
            done,
            asset.size
        ));
    }
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if expected != digest {
        return fail(
            tr!(
                "somme SHA-256 différente de celle publiée : fichier rejeté",
                "SHA-256 differs from the published one: file rejected"
            )
            .into(),
        );
    }
    let mut head = [0u8; 11];
    std::fs::File::open(&part)?.read_exact(&mut head)?;
    if &head[..4] != b"\x7fELF" || &head[8..11] != b"AI\x02" {
        return fail(
            tr!(
                "le fichier téléchargé n'est pas une AppImage",
                "the downloaded file is not an AppImage"
            )
            .into(),
        );
    }
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(&part, &target).with_context(|| {
        tr!(
            "remplacement de {} impossible",
            "cannot replace {}",
            target.display()
        )
    })?;
    Ok(target)
}

/// Start the given executable detached and leave.
pub fn restart(path: &std::path::Path) -> ! {
    let mut cmd = std::process::Command::new(path);
    cmd.arg("--after-update");
    cmd.env_remove("APPIMAGE")
        .env_remove("APPDIR")
        .env_remove("ARGV0")
        .env_remove("OWD");
    let _ = cmd.spawn();
    std::process::exit(0)
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Full flow against a local fake GitHub: check → download → SHA-256 → replace.
    #[test]
    fn end_to_end_update() {
        use std::io::{BufRead, BufReader};
        use std::net::TcpListener;
        for v in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            std::env::remove_var(v);
        }
        let mut payload = b"\x7fELF\x02\x01\x01\x00AI\x02".to_vec();
        payload.extend(std::iter::repeat_n(0x5Au8, 200_000));
        let sha: String = Sha256::digest(&payload)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let name = "OpenMKey-9.9.9-x86_64.AppImage";
        let json = format!(
            r#"{{"tag_name":"v9.9.9","html_url":"{base}/rel","body":"Notes","assets":[{{"name":"{name}","browser_download_url":"{base}/a","size":{}}},{{"name":"{name}.sha256","browser_download_url":"{base}/s","size":80}}]}}"#,
            payload.len()
        );
        let (p2, sha2) = (payload.clone(), sha.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                let mut r = BufReader::new(&stream);
                r.read_line(&mut line).unwrap();
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap() <= 2 {
                        break;
                    }
                }
                let body: Vec<u8> = if line.contains(" /latest ") {
                    json.clone().into_bytes()
                } else if line.contains(" /a ") {
                    p2.clone()
                } else {
                    format!("{sha2}  {name}\n").into_bytes()
                };
                let mut w = &stream;
                let _ = write!(
                    w,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = w.write_all(&body);
            }
        });
        let dir = std::env::temp_dir().join(format!("omk-upd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = dir.join("OpenMKey-x86_64.AppImage");
        std::fs::write(&app, b"old").unwrap();
        std::env::set_var("APPIMAGE", &app);
        std::env::set_var("OPENMKEY_DEV_UPDATE_URL", format!("{base}/latest"));
        let rel = match check().unwrap() {
            Check::Available(r) => r,
            other => panic!("{other:?}"),
        };
        assert_eq!(rel.version, "9.9.9");
        assert!(rel.checksum.is_some());
        let mut seen = 0;
        let out = install(&rel, |d, _| seen = d).unwrap();
        assert_eq!(out, app);
        assert_eq!(seen as usize, payload.len());
        assert_eq!(std::fs::read(&app).unwrap(), payload);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_foreign_urls_and_missing_checksum() {
        assert!(allowed_url("https://github.com/aurelienchartier29-netizen/OpenMKey/releases/download/v1.2.0/x.AppImage"));
        assert!(allowed_url(
            "https://api.github.com/repos/aurelienchartier29-netizen/OpenMKey/releases/latest"
        ));
        assert!(!allowed_url(
            "https://github.com/someone-else/OpenMKey/releases/download/v1.2.0/x.AppImage"
        ));
        assert!(!allowed_url(
            "https://evil.example/aurelienchartier29-netizen/OpenMKey/releases/download/x"
        ));
        assert!(!allowed_url(
            "http://github.com/aurelienchartier29-netizen/OpenMKey/releases/download/x"
        ));
        let dir = std::env::temp_dir().join(format!("omk-nosum-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rel = Release {
            version: "9.9.9".into(),
            page: REPO_URL.into(),
            notes: String::new(),
            asset: Some(Asset {
                name: "OpenMKey-9.9.9-x86_64.AppImage".into(),
                url: "https://evil.example/a".into(),
                size: 1,
            }),
            checksum: None,
        };
        // Without APPIMAGE the install is refused anyway; with it, the missing checksum is.
        let app = dir.join("OpenMKey.AppImage");
        std::fs::write(&app, b"old").unwrap();
        let err = install_into(&rel, &app).unwrap_err().to_string();
        assert!(err.contains("SHA-256"), "{err}");
        let rel = Release {
            checksum: Some("https://evil.example/s".into()),
            ..rel
        };
        assert!(install_into(&rel, &app).is_err());
        assert_eq!(std::fs::read(&app).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn install_into(rel: &Release, app: &std::path::Path) -> Result<PathBuf> {
        install_to(rel, app, |_, _| {})
    }

    #[test]
    fn versions() {
        assert!(newer("1.2.0", "1.1.0"));
        assert!(newer("v1.10.0", "1.9.9"));
        assert!(!newer("1.1.0", "1.1.0"));
        assert!(!newer("1.0.9", "1.1"));
        assert!(newer("2", "1.99.99"));
    }
}
