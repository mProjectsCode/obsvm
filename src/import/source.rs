use std::fs::File;
use std::io::{BufReader, Write};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use flate2::read::GzDecoder;
use reqwest::blocking::Client;
use reqwest::header::{ACCEPT, HeaderMap, HeaderValue, USER_AGENT};
use serde::Deserialize;
use tempfile::{NamedTempFile, TempPath};
use url::Url;

use crate::util::{
    MAX_ASAR_BYTES, MAX_DOWNLOAD_BYTES, copy_limited, ensure_file_exists, expand_tilde,
    infer_version,
};

const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
const GITHUB_OWNER: &str = "obsidianmd";
const GITHUB_REPO: &str = "obsidian-releases";
const GITHUB_API_ACCEPT: &str = "application/vnd.github+json";
const USER_AGENT_VALUE: &str = concat!("obsvm/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputKind {
    Asar,
    GzipAsar,
    AppImage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AssetKind {
    Asar,
    AppImage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SourceOrigin {
    Direct,
    GithubRelease { tag: String },
}

#[derive(Debug)]
pub(crate) struct FetchedSource {
    pub(crate) path: PathBuf,
    pub(crate) original_filename: String,
    kind: InputKind,
    origin: SourceOrigin,
    _temp_path: Option<TempPath>,
}

impl FetchedSource {
    pub(crate) fn default_version(&self) -> String {
        match &self.origin {
            SourceOrigin::GithubRelease { tag } => version_from_github_tag(tag)
                .or_else(|| infer_version(&self.original_filename))
                .unwrap_or_else(|| "unknown".to_string()),
            SourceOrigin::Direct => {
                infer_version(&self.original_filename).unwrap_or_else(|| "unknown".to_string())
            }
        }
    }

    pub(crate) fn default_alias(&self, version: &str) -> Option<String> {
        matches!(self.origin, SourceOrigin::GithubRelease { .. }).then(|| version.to_string())
    }
}

#[derive(Debug)]
pub(crate) struct NormalizedAsar {
    pub(crate) path: PathBuf,
    _temp_path: Option<TempPath>,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

pub(crate) fn fetch_source(source: &str) -> Result<FetchedSource> {
    fetch_source_kind(source, AssetKind::Asar)
}

pub(crate) fn fetch_appimage_source(source: &str) -> Result<FetchedSource> {
    fetch_source_kind(source, AssetKind::AppImage)
}

fn fetch_source_kind(source: &str, asset_kind: AssetKind) -> Result<FetchedSource> {
    if crate::util::is_url(source) {
        download_url(source, asset_kind)
    } else {
        fetch_local_or_release(source, asset_kind)
    }
}

fn fetch_local_or_release(source: &str, asset_kind: AssetKind) -> Result<FetchedSource> {
    let path = expand_tilde(PathBuf::from(source));
    if !path.is_file() {
        if let Some(tag) = github_release_tag_from_input(source) {
            return download_github_release(&tag, asset_kind);
        }
        ensure_file_exists(&path)?;
    }

    let original_filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_else(|| default_filename(asset_kind))
        .to_string();
    let kind = input_kind_for(asset_kind, &original_filename)?;

    Ok(FetchedSource {
        path,
        original_filename,
        kind,
        origin: SourceOrigin::Direct,
        _temp_path: None,
    })
}

fn download_url(source: &str, asset_kind: AssetKind) -> Result<FetchedSource> {
    if let Some(tag) = github_release_tag_from_url(source)? {
        return download_github_release(&tag, asset_kind);
    }

    let client = http_client()?;
    download_direct_url(&client, source, None, SourceOrigin::Direct, asset_kind)
}

fn download_github_release(tag: &str, asset_kind: AssetKind) -> Result<FetchedSource> {
    let client = http_client()?;
    let release = fetch_github_release(&client, tag)?;
    let asset = select_release_asset(&release, asset_kind)?;

    download_direct_url(
        &client,
        &asset.browser_download_url,
        Some(asset.name.clone()),
        SourceOrigin::GithubRelease {
            tag: release.tag_name.clone(),
        },
        asset_kind,
    )
    .with_context(|| {
        format!(
            "failed to download release asset {} from {}",
            asset.name, release.tag_name
        )
    })
}

fn fetch_github_release(client: &Client, tag: &str) -> Result<GithubRelease> {
    let url = github_release_api_url(tag)?;
    let mut request = client.get(url).header(ACCEPT, GITHUB_API_ACCEPT);
    if let Ok(token) = std::env::var("GITHUB_TOKEN")
        && !token.trim().is_empty()
    {
        request = request.bearer_auth(token);
    }

    let response = request
        .send()
        .with_context(|| format!("failed to fetch GitHub release {tag}"))?
        .error_for_status()
        .with_context(|| format!("GitHub release {tag} was not found or is not accessible"))?;
    let raw = response
        .text()
        .with_context(|| format!("failed to read GitHub release {tag} response"))?;
    serde_json::from_str(&raw).with_context(|| format!("failed to parse GitHub release {tag}"))
}

fn github_release_api_url(tag: &str) -> Result<Url> {
    let mut url = Url::parse(&format!(
        "https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/tags"
    ))
    .context("failed to construct GitHub release API URL")?;
    url.path_segments_mut()
        .map_err(|_| anyhow!("failed to construct GitHub release API URL"))?
        .push(tag);
    Ok(url)
}

fn select_release_asset(release: &GithubRelease, asset_kind: AssetKind) -> Result<&GithubAsset> {
    select_release_asset_for_arch(release, asset_kind, std::env::consts::ARCH)
}

fn select_release_asset_for_arch<'a>(
    release: &'a GithubRelease,
    asset_kind: AssetKind,
    host_arch: &str,
) -> Result<&'a GithubAsset> {
    let mut candidates: Vec<_> = release
        .assets
        .iter()
        .filter(|asset| input_kind_for(asset_kind, &asset.name).is_ok())
        .collect();
    let unfiltered_names = candidate_names(&candidates);

    if asset_kind == AssetKind::AppImage {
        candidates.retain(|asset| installer_asset_matches_host_arch(&asset.name, host_arch));
        if candidates.is_empty() {
            bail!(
                "GitHub release {} has no .AppImage asset for host architecture {}; use a direct asset URL instead: {}",
                release.tag_name,
                host_arch,
                unfiltered_names
            );
        }
    }

    match candidates.as_slice() {
        [asset] => Ok(asset),
        [] => bail!(
            "GitHub release {} has no {} assets",
            release.tag_name,
            asset_description(asset_kind)
        ),
        _ => {
            let names = candidate_names(&candidates);
            bail!(
                "GitHub release {} has multiple {} assets; use a direct asset URL instead: {}",
                release.tag_name,
                multiple_asset_description(asset_kind),
                names
            )
        }
    }
}

fn candidate_names(candidates: &[&GithubAsset]) -> String {
    candidates
        .iter()
        .map(|asset| asset.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn installer_asset_matches_host_arch(name: &str, host_arch: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let is_arm = lower.contains("arm64")
        || lower.contains("aarch64")
        || lower.contains("armv7")
        || lower.contains("armhf");

    match host_arch {
        "x86_64" => !is_arm || lower.contains("x86_64") || lower.contains("amd64"),
        "aarch64" => lower.contains("arm64") || lower.contains("aarch64"),
        "arm" | "armv7" | "armv7l" => {
            lower.contains("armv7") || lower.contains("armhf") || lower.contains("arm.appimage")
        }
        _ => false,
    }
}

#[cfg(test)]
fn select_asar_asset(release: &GithubRelease) -> Result<&GithubAsset> {
    select_release_asset(release, AssetKind::Asar)
}

fn download_direct_url(
    client: &Client,
    source: &str,
    original_filename: Option<String>,
    origin: SourceOrigin,
    asset_kind: AssetKind,
) -> Result<FetchedSource> {
    let url = Url::parse(source).with_context(|| format!("invalid URL {source}"))?;
    let original_filename = original_filename.unwrap_or_else(|| {
        url.path_segments()
            .and_then(|mut segments| segments.next_back())
            .filter(|segment| !segment.is_empty())
            .unwrap_or_else(|| default_filename(asset_kind))
            .to_string()
    });
    let kind = input_kind_for(asset_kind, &original_filename)?;

    let mut response = client
        .get(source)
        .send()
        .with_context(|| format!("failed to download {source}"))?
        .error_for_status()
        .with_context(|| format!("download returned an error for {source}"))?;

    let mut temp = NamedTempFile::new()
        .with_context(|| "failed to create temporary download file".to_string())?;
    copy_limited(
        &mut response,
        &mut temp,
        MAX_DOWNLOAD_BYTES,
        "downloaded file",
    )?;
    temp.as_file_mut()
        .flush()
        .context("failed to flush downloaded file")?;
    let temp_path = temp.into_temp_path();
    let path = temp_path.to_path_buf();

    Ok(FetchedSource {
        path,
        original_filename,
        kind,
        origin,
        _temp_path: Some(temp_path),
    })
}

fn http_client() -> Result<Client> {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(USER_AGENT_VALUE));

    Client::builder()
        .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
        .timeout(DOWNLOAD_TIMEOUT)
        .default_headers(headers)
        .build()
        .context("failed to create HTTP client")
}

fn github_release_tag_from_input(source: &str) -> Option<String> {
    let trimmed = source.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.ends_with(".asar")
        || trimmed.ends_with(".asar.gz")
        || trimmed.ends_with(".AppImage")
        || !trimmed.chars().any(|character| character.is_ascii_digit())
        || !trimmed.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_')
        })
    {
        return None;
    }

    if trimmed.starts_with('v') {
        Some(trimmed.to_string())
    } else {
        Some(format!("v{trimmed}"))
    }
}

fn github_release_tag_from_url(source: &str) -> Result<Option<String>> {
    let url = Url::parse(source).with_context(|| format!("invalid URL {source}"))?;
    let Some(host) = url.host_str() else {
        return Ok(None);
    };
    if !host.eq_ignore_ascii_case("github.com") {
        return Ok(None);
    }

    let segments: Vec<_> = url
        .path_segments()
        .map(|segments| segments.collect())
        .unwrap_or_default();
    if segments.len() == 5
        && segments[0].eq_ignore_ascii_case(GITHUB_OWNER)
        && segments[1].eq_ignore_ascii_case(GITHUB_REPO)
        && segments[2] == "releases"
        && segments[3] == "tag"
        && !segments[4].is_empty()
    {
        Ok(Some(segments[4].to_string()))
    } else {
        Ok(None)
    }
}

pub(crate) fn normalize_asar(source: &FetchedSource) -> Result<NormalizedAsar> {
    match source.kind {
        InputKind::Asar => Ok(NormalizedAsar {
            path: source.path.clone(),
            _temp_path: None,
        }),
        InputKind::GzipAsar => decompress_asar(source),
        InputKind::AppImage => bail!("cannot normalize AppImage input as .asar"),
    }
}

fn decompress_asar(source: &FetchedSource) -> Result<NormalizedAsar> {
    let input = File::open(&source.path)
        .with_context(|| format!("failed to open {}", source.path.display()))?;
    let mut decoder = GzDecoder::new(BufReader::new(input));
    let mut temp = NamedTempFile::new()
        .with_context(|| "failed to create decompression temp file".to_string())?;
    copy_limited(
        &mut decoder,
        &mut temp,
        MAX_ASAR_BYTES,
        "decompressed .asar",
    )
    .context("failed to decompress .asar.gz input")?;
    temp.as_file_mut()
        .flush()
        .context("failed to flush decompressed file")?;
    let temp_path = temp.into_temp_path();
    let path = temp_path.to_path_buf();

    Ok(NormalizedAsar {
        path,
        _temp_path: Some(temp_path),
    })
}

#[cfg(test)]
fn input_kind(filename: &str) -> Result<InputKind> {
    input_kind_for(AssetKind::Asar, filename)
}

fn input_kind_for(asset_kind: AssetKind, filename: &str) -> Result<InputKind> {
    match asset_kind {
        AssetKind::Asar if filename.ends_with(".asar.gz") => Ok(InputKind::GzipAsar),
        AssetKind::Asar if filename.ends_with(".asar") => Ok(InputKind::Asar),
        AssetKind::Asar => {
            bail!("unsupported input '{filename}'; expected a direct .asar or .asar.gz file")
        }
        AssetKind::AppImage if filename.ends_with(".AppImage") => Ok(InputKind::AppImage),
        AssetKind::AppImage => {
            bail!("unsupported input '{filename}'; expected a direct .AppImage file")
        }
    }
}

fn default_filename(asset_kind: AssetKind) -> &'static str {
    match asset_kind {
        AssetKind::Asar => "download.asar",
        AssetKind::AppImage => "download.AppImage",
    }
}

fn asset_description(asset_kind: AssetKind) -> &'static str {
    match asset_kind {
        AssetKind::Asar => ".asar or .asar.gz",
        AssetKind::AppImage => ".AppImage",
    }
}

fn multiple_asset_description(asset_kind: AssetKind) -> &'static str {
    match asset_kind {
        AssetKind::Asar => ".asar",
        AssetKind::AppImage => ".AppImage",
    }
}

fn version_from_github_tag(tag: &str) -> Option<String> {
    let trimmed = tag.trim();
    let normalized = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);

    if normalized.is_empty()
        || !normalized
            .chars()
            .any(|character| character.is_ascii_digit())
    {
        None
    } else {
        Some(normalized.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use tempfile::TempDir;

    use super::*;

    fn fetched_source(original_filename: &str, origin: SourceOrigin) -> FetchedSource {
        FetchedSource {
            path: PathBuf::from(original_filename),
            original_filename: original_filename.to_string(),
            kind: InputKind::Asar,
            origin,
            _temp_path: None,
        }
    }

    #[test]
    fn rejects_non_asar_inputs() {
        assert!(input_kind("obsidian-1.0.asar").is_ok());
        assert!(input_kind("obsidian-1.0.asar.gz").is_ok());
        assert!(input_kind("v1.12.7").is_err());
        assert!(input_kind("obsidian-1.0.gz").is_err());
        assert!(input_kind_for(AssetKind::AppImage, "Obsidian-1.0.AppImage").is_ok());
        assert!(input_kind_for(AssetKind::AppImage, "obsidian-1.0.asar").is_err());
    }

    #[test]
    fn recognizes_obsidian_release_tags_and_urls() {
        assert_eq!(
            github_release_tag_from_input("v1.12.7").as_deref(),
            Some("v1.12.7")
        );
        assert_eq!(
            github_release_tag_from_input("1.12.7").as_deref(),
            Some("v1.12.7")
        );
        assert_eq!(github_release_tag_from_input("notes").as_deref(), None);
        assert_eq!(
            github_release_tag_from_input("missing.asar").as_deref(),
            None
        );
        assert_eq!(
            github_release_tag_from_input("Obsidian-1.12.7.AppImage").as_deref(),
            None
        );
        assert_eq!(
            github_release_tag_from_url(
                "https://github.com/obsidianmd/obsidian-releases/releases/tag/v1.12.7"
            )
            .unwrap()
            .as_deref(),
            Some("v1.12.7")
        );
        assert_eq!(
            github_release_tag_from_url(
                "https://github.com/obsidianmd/obsidian-releases/releases/download/v1.12.7/obsidian-1.12.7.asar.gz"
            )
            .unwrap()
            .as_deref(),
            None
        );
    }

    #[test]
    fn constructs_github_release_api_url_without_double_slash() {
        assert_eq!(
            github_release_api_url("v1.12.7").unwrap().as_str(),
            "https://api.github.com/repos/obsidianmd/obsidian-releases/releases/tags/v1.12.7"
        );
    }

    #[test]
    fn uses_github_release_tag_as_default_version() {
        let source = fetched_source(
            "obsidian-1.12.7.asar.gz",
            SourceOrigin::GithubRelease {
                tag: "v1.12.7".to_string(),
            },
        );

        assert_eq!(source.default_version(), "1.12.7");
    }

    #[test]
    fn aliases_github_release_installs_to_version_by_default() {
        let source = fetched_source(
            "obsidian-1.12.7.asar.gz",
            SourceOrigin::GithubRelease {
                tag: "v1.12.7".to_string(),
            },
        );

        assert_eq!(source.default_alias("1.12.7").as_deref(), Some("1.12.7"));
    }

    #[test]
    fn does_not_auto_alias_direct_installs() {
        let source = fetched_source("obsidian-1.12.7.asar", SourceOrigin::Direct);

        assert_eq!(source.default_alias("1.12.7"), None);
    }

    #[test]
    fn selects_single_asar_asset_from_release() {
        let release = GithubRelease {
            tag_name: "v1.12.7".to_string(),
            assets: vec![
                GithubAsset {
                    name: "Obsidian-1.12.7.AppImage".to_string(),
                    browser_download_url: "https://example.com/appimage".to_string(),
                },
                GithubAsset {
                    name: "obsidian-1.12.7.asar.gz".to_string(),
                    browser_download_url: "https://example.com/obsidian-1.12.7.asar.gz".to_string(),
                },
            ],
        };

        let asset = select_asar_asset(&release).unwrap();
        assert_eq!(asset.name, "obsidian-1.12.7.asar.gz");
    }

    #[test]
    fn rejects_releases_with_ambiguous_asar_assets() {
        let release = GithubRelease {
            tag_name: "v1.12.7".to_string(),
            assets: vec![
                GithubAsset {
                    name: "obsidian-1.12.7.asar".to_string(),
                    browser_download_url: "https://example.com/obsidian-1.12.7.asar".to_string(),
                },
                GithubAsset {
                    name: "obsidian-1.12.7.asar.gz".to_string(),
                    browser_download_url: "https://example.com/obsidian-1.12.7.asar.gz".to_string(),
                },
            ],
        };

        let error = select_asar_asset(&release).unwrap_err();
        assert!(error.to_string().contains("multiple .asar assets"));
    }

    #[test]
    fn selects_single_appimage_asset_from_release() {
        let release = GithubRelease {
            tag_name: "v1.12.7".to_string(),
            assets: vec![
                GithubAsset {
                    name: "Obsidian-1.12.7.AppImage".to_string(),
                    browser_download_url: "https://example.com/appimage".to_string(),
                },
                GithubAsset {
                    name: "obsidian-1.12.7.asar.gz".to_string(),
                    browser_download_url: "https://example.com/obsidian-1.12.7.asar.gz".to_string(),
                },
            ],
        };

        let asset = select_release_asset_for_arch(&release, AssetKind::AppImage, "x86_64").unwrap();
        assert_eq!(asset.name, "Obsidian-1.12.7.AppImage");
    }

    #[test]
    fn selects_appimage_asset_for_host_architecture() {
        let release = GithubRelease {
            tag_name: "v1.12.7".to_string(),
            assets: vec![
                GithubAsset {
                    name: "Obsidian-1.12.7.AppImage".to_string(),
                    browser_download_url: "https://example.com/appimage".to_string(),
                },
                GithubAsset {
                    name: "Obsidian-1.12.7-arm64.AppImage".to_string(),
                    browser_download_url: "https://example.com/appimage-arm".to_string(),
                },
            ],
        };

        let x64 = select_release_asset_for_arch(&release, AssetKind::AppImage, "x86_64").unwrap();
        assert_eq!(x64.name, "Obsidian-1.12.7.AppImage");

        let arm64 =
            select_release_asset_for_arch(&release, AssetKind::AppImage, "aarch64").unwrap();
        assert_eq!(arm64.name, "Obsidian-1.12.7-arm64.AppImage");
    }

    #[test]
    fn rejects_appimage_release_without_host_architecture_asset() {
        let release = GithubRelease {
            tag_name: "v1.12.7".to_string(),
            assets: vec![
                GithubAsset {
                    name: "Obsidian-1.12.7.AppImage".to_string(),
                    browser_download_url: "https://example.com/appimage".to_string(),
                },
                GithubAsset {
                    name: "Obsidian-1.12.7-arm64.AppImage".to_string(),
                    browser_download_url: "https://example.com/appimage-arm".to_string(),
                },
            ],
        };

        let error =
            select_release_asset_for_arch(&release, AssetKind::AppImage, "powerpc").unwrap_err();
        assert!(
            error
                .to_string()
                .contains("no .AppImage asset for host architecture powerpc")
        );
    }

    #[test]
    fn rejects_unmarked_appimage_asset_on_arm_host() {
        let release = GithubRelease {
            tag_name: "v1.12.7".to_string(),
            assets: vec![GithubAsset {
                name: "Obsidian-1.12.7.AppImage".to_string(),
                browser_download_url: "https://example.com/appimage".to_string(),
            }],
        };

        let error =
            select_release_asset_for_arch(&release, AssetKind::AppImage, "aarch64").unwrap_err();
        assert!(
            error
                .to_string()
                .contains("no .AppImage asset for host architecture aarch64")
        );
    }

    #[test]
    fn decompresses_gzipped_asar() {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("obsidian-1.0.asar.gz");
        let file = File::create(&path).unwrap();
        let mut encoder = GzEncoder::new(file, Compression::default());
        encoder.write_all(b"asar-body").unwrap();
        encoder.finish().unwrap();

        let source = FetchedSource {
            path,
            original_filename: "obsidian-1.0.asar.gz".to_string(),
            kind: InputKind::GzipAsar,
            origin: SourceOrigin::Direct,
            _temp_path: None,
        };
        let normalized = normalize_asar(&source).unwrap();

        assert_eq!(fs::read(normalized.path).unwrap(), b"asar-body");
    }
}
