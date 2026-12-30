use serde::{Deserialize, Serialize};
use std::time::Duration;

const RELEASES_API_URL: &str =
    "https://api.github.com/repos/mdiazlar-debug/DataSolutions-IT-Tools/releases/latest";
const RELEASES_FALLBACK_URL: &str =
    "https://github.com/mdiazlar-debug/DataSolutions-IT-Tools/releases/latest";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub has_update: bool,
    pub current_version: String,
    pub latest_version: String,
    pub release_url: String,
    pub published_at: Option<String>,
    pub summary: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: Option<String>,
    html_url: Option<String>,
    name: Option<String>,
    published_at: Option<String>,
}

fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?.trim();
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

pub async fn check_for_updates() -> Result<UpdateInfo, String> {
    let current_version = env!("CARGO_PKG_VERSION").to_string();

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .user_agent("DataSolutions-IT-Tools")
        .build()
        .map_err(|e| format!("Error al inicializar cliente HTTP: {e}"))?;

    let resp = client
        .get(RELEASES_API_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| "No se pudo conectar con GitHub para buscar actualizaciones.".to_string())?;

    let status = resp.status();
    if status.as_u16() == 403 || status.as_u16() == 429 {
        return Err("Límite de consultas de GitHub alcanzado. Intentá nuevamente en unos minutos.".to_string());
    }
    if status.as_u16() == 404 {
        return Ok(UpdateInfo {
            has_update: false,
            current_version: current_version.clone(),
            latest_version: current_version,
            release_url: RELEASES_FALLBACK_URL.to_string(),
            published_at: None,
            summary: None,
        });
    }
    if !status.is_success() {
        return Err(format!("GitHub devolvió un error HTTP ({}).", status.as_u16()));
    }

    let body = resp
        .text()
        .await
        .map_err(|_| "No se pudo leer la respuesta de GitHub Releases.".to_string())?;
    let release: GithubRelease = serde_json::from_str(&body)
        .map_err(|_| "Respuesta inesperada de GitHub Releases.".to_string())?;

    let tag = release.tag_name.unwrap_or_default();
    let latest_version = tag.trim().trim_start_matches(['v', 'V']).to_string();
    if parse_semver(&latest_version).is_none() {
        return Err("La última publicación en GitHub no tiene una versión semántica válida.".to_string());
    }

    let release_url = release
        .html_url
        .filter(|u| u.starts_with("https://"))
        .unwrap_or_else(|| RELEASES_FALLBACK_URL.to_string());

    let has_update = is_newer_version(&current_version, &latest_version);

    Ok(UpdateInfo {
        has_update,
        current_version,
        latest_version,
        release_url,
        published_at: release.published_at,
        summary: release.name.filter(|s| !s.trim().is_empty()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_works() {
        assert!(is_newer_version("1.4.1", "1.4.2"));
        assert!(is_newer_version("1.4.1", "v1.5.0"));
        assert!(is_newer_version("1.4.1", "2.0.0"));
        assert!(!is_newer_version("1.4.1", "1.4.1"));
        assert!(!is_newer_version("1.4.1", "1.4.0"));
        assert!(!is_newer_version("1.10.0", "1.9.9"));
    }
}
