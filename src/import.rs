use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use chrono::Utc;
use flate2::read::GzDecoder;
use reqwest::blocking::Client;
use reqwest::header::{ACCEPT, HeaderMap, HeaderValue, USER_AGENT};
use serde::Deserialize;
use tempfile::{NamedTempFile, TempPath};
use url::Url;

use crate::catalog::{BuildRecord, Catalog};
use crate::cli::{InstallArgs, SwitchArgs};
use crate::config::Config;
use crate::paths::AppPaths;
use crate::util::{
    MAX_ASAR_BYTES, MAX_DOWNLOAD_BYTES, build_id, copy_limited, ensure_file_exists, expand_tilde,
    infer_version, sha256_file, short_hash,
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
}

#[derive(Debug)]
struct FetchedSource {
    path: PathBuf,
    original_filename: String,
    kind: InputKind,
    _temp_path: Option<TempPath>,
}

#[derive(Debug)]
struct NormalizedAsar {
    path: PathBuf,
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

pub(crate) struct PreparedCatalogFile {
    pub(crate) temp: NamedTempFile,
    pub(crate) sha256: String,
    pub(crate) size: u64,
}

pub(crate) fn install(paths: &AppPaths, args: InstallArgs) -> Result<()> {
    if matches!(args.alias.as_deref(), Some(alias) if alias.trim().is_empty()) {
        bail!("alias must not be empty");
    }
    if matches!(args.version.as_deref(), Some(version) if version.trim().is_empty()) {
        bail!("version must not be empty");
    }

    let downloaded = fetch_source(&args.source)?;
    let version = args
        .version
        .clone()
        .or_else(|| infer_version(&downloaded.original_filename))
        .unwrap_or_else(|| "unknown".to_string());

    let mut catalog = Catalog::load(&paths.catalog_path)?;
    let normalized = normalize_asar(&downloaded)?;
    let prepared = copy_to_catalog_temp(paths, &normalized.path)?;

    if let Some(index) = catalog
        .builds
        .iter()
        .position(|build| build.sha256 == prepared.sha256)
    {
        if let Some(alias) = args.alias {
            catalog.ensure_alias_available(Some(&alias), Some(&prepared.sha256))?;
            catalog.builds[index].alias = Some(alias);
            catalog.save(&paths.catalog_path)?;
        }
        let build = &catalog.builds[index];
        println!(
            "already cataloged: {} {} ({})",
            build.id,
            build
                .alias
                .as_deref()
                .map(|alias| format!("alias {alias}"))
                .unwrap_or_else(|| "no alias".to_string()),
            short_hash(&build.sha256)
        );
        prompt_switch_after_install(paths, &build.id)?;
        return Ok(());
    }

    catalog.ensure_alias_available(args.alias.as_deref(), None)?;
    let sequence = catalog.next_sequence(&version);
    let id = build_id(&version, sequence);
    catalog.ensure_id_available(&id)?;

    let stored_file = format!("{id}-{}.asar", short_hash(&prepared.sha256));
    let stored_path = paths.builds_dir.join(&stored_file);
    persist_catalog_file(prepared, &stored_path)?;

    let record_id = id.clone();
    let record = BuildRecord {
        id,
        alias: args.alias,
        version,
        sequence,
        timestamp: Utc::now(),
        source: args.source,
        original_filename: downloaded.original_filename,
        sha256: sha256_file(&stored_path)?,
        size: fs::metadata(&stored_path)
            .with_context(|| format!("failed to inspect {}", stored_path.display()))?
            .len(),
        stored_file,
    };
    println!(
        "installed: {} {} ({})",
        record.id,
        record
            .alias
            .as_deref()
            .map(|alias| format!("alias {alias}"))
            .unwrap_or_else(|| "no alias".to_string()),
        short_hash(&record.sha256)
    );
    catalog.builds.push(record);
    catalog.save(&paths.catalog_path)?;
    prompt_switch_after_install(paths, &record_id)
}

fn prompt_switch_after_install(paths: &AppPaths, build_id: &str) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Ok(());
    }

    let config = Config::load(&paths.config_path)?;
    match config.targets.as_slice() {
        [] => Ok(()),
        [target] => {
            if prompt_yes_no(&format!(
                "Switch target '{}' to {} now? [y/N] ",
                target.name, build_id
            ))? {
                crate::switching::switch(
                    paths,
                    SwitchArgs {
                        selector: build_id.to_string(),
                        target: Some(target.name.clone()),
                        all_targets: false,
                    },
                )?;
            }
            Ok(())
        }
        targets => {
            if prompt_yes_no(&format!(
                "Switch all {} configured targets to {} now? [y/N] ",
                targets.len(),
                build_id
            ))? {
                crate::switching::switch(
                    paths,
                    SwitchArgs {
                        selector: build_id.to_string(),
                        target: None,
                        all_targets: true,
                    },
                )?;
            }
            Ok(())
        }
    }
}

fn prompt_yes_no(prompt: &str) -> Result<bool> {
    print!("{prompt}");
    io::stdout().flush().context("failed to flush prompt")?;

    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .context("failed to read prompt answer")?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

pub(crate) fn copy_to_catalog_temp(paths: &AppPaths, source: &Path) -> Result<PreparedCatalogFile> {
    fs::create_dir_all(&paths.builds_dir)
        .with_context(|| format!("failed to create {}", paths.builds_dir.display()))?;

    let mut input =
        File::open(source).with_context(|| format!("failed to open {}", source.display()))?;
    let mut temp = NamedTempFile::new_in(&paths.builds_dir).with_context(|| {
        format!(
            "failed to create temp file in {}",
            paths.builds_dir.display()
        )
    })?;
    let size = copy_limited(&mut input, &mut temp, MAX_ASAR_BYTES, ".asar file")
        .with_context(|| format!("failed to copy {}", source.display()))?;
    temp.as_file_mut()
        .flush()
        .context("failed to flush catalog temp file")?;
    let sha256 = sha256_file(temp.path())?;

    Ok(PreparedCatalogFile { temp, sha256, size })
}

pub(crate) fn persist_catalog_file(
    prepared: PreparedCatalogFile,
    stored_path: &Path,
) -> Result<()> {
    prepared
        .temp
        .persist_noclobber(stored_path)
        .map(|_| ())
        .map_err(|error| {
            anyhow!(
                "failed to store catalog file at {}: {}",
                stored_path.display(),
                error.error
            )
        })
}

fn fetch_source(source: &str) -> Result<FetchedSource> {
    if crate::util::is_url(source) {
        download_url(source)
    } else {
        let path = expand_tilde(PathBuf::from(source));
        if !path.is_file() {
            if let Some(tag) = github_release_tag_from_input(source) {
                return download_github_release(&tag);
            }
            ensure_file_exists(&path)?;
        }
        let original_filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("download.asar")
            .to_string();
        let kind = input_kind(&original_filename)?;
        Ok(FetchedSource {
            path,
            original_filename,
            kind,
            _temp_path: None,
        })
    }
}

fn download_url(source: &str) -> Result<FetchedSource> {
    if let Some(tag) = github_release_tag_from_url(source)? {
        return download_github_release(&tag);
    }

    let client = http_client()?;
    download_direct_url(&client, source, None)
}

fn download_github_release(tag: &str) -> Result<FetchedSource> {
    let client = http_client()?;
    let release = fetch_github_release(&client, tag)?;
    let asset = select_asar_asset(&release)?;
    download_direct_url(
        &client,
        &asset.browser_download_url,
        Some(asset.name.clone()),
    )
    .with_context(|| {
        format!(
            "failed to download release asset {} from {}",
            asset.name, release.tag_name
        )
    })
}

fn fetch_github_release(client: &Client, tag: &str) -> Result<GithubRelease> {
    let mut url = Url::parse(&format!(
        "https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/tags/"
    ))
    .context("failed to construct GitHub release API URL")?;
    url.path_segments_mut()
        .map_err(|_| anyhow!("failed to construct GitHub release API URL"))?
        .push(tag);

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

fn select_asar_asset(release: &GithubRelease) -> Result<&GithubAsset> {
    let candidates: Vec<_> = release
        .assets
        .iter()
        .filter(|asset| input_kind(&asset.name).is_ok())
        .collect();

    match candidates.as_slice() {
        [asset] => Ok(asset),
        [] => bail!(
            "GitHub release {} has no .asar or .asar.gz assets",
            release.tag_name
        ),
        _ => {
            let names = candidates
                .iter()
                .map(|asset| asset.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            bail!(
                "GitHub release {} has multiple .asar assets; use a direct asset URL instead: {}",
                release.tag_name,
                names
            )
        }
    }
}

fn download_direct_url(
    client: &Client,
    source: &str,
    original_filename: Option<String>,
) -> Result<FetchedSource> {
    let url = Url::parse(source).with_context(|| format!("invalid URL {source}"))?;
    let original_filename = original_filename.unwrap_or_else(|| {
        url.path_segments()
            .and_then(|mut segments| segments.next_back())
            .filter(|segment| !segment.is_empty())
            .unwrap_or("download.asar")
            .to_string()
    });
    let kind = input_kind(&original_filename)?;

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

fn normalize_asar(source: &FetchedSource) -> Result<NormalizedAsar> {
    match source.kind {
        InputKind::Asar => Ok(NormalizedAsar {
            path: source.path.clone(),
            _temp_path: None,
        }),
        InputKind::GzipAsar => {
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
    }
}

fn input_kind(filename: &str) -> Result<InputKind> {
    if filename.ends_with(".asar.gz") {
        Ok(InputKind::GzipAsar)
    } else if filename.ends_with(".asar") {
        Ok(InputKind::Asar)
    } else {
        bail!("unsupported input '{filename}'; expected a direct .asar or .asar.gz file")
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use tempfile::TempDir;

    use super::*;
    use crate::paths::AppPaths;

    fn paths() -> (TempDir, AppPaths) {
        let temp = TempDir::new().unwrap();
        let paths = AppPaths::from_root(temp.path().join("home"));
        (temp, paths)
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn rejects_non_asar_inputs() {
        assert!(input_kind("obsidian-1.0.asar").is_ok());
        assert!(input_kind("obsidian-1.0.asar.gz").is_ok());
        assert!(input_kind("v1.12.7").is_err());
        assert!(input_kind("obsidian-1.0.gz").is_err());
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
            _temp_path: None,
        };
        let normalized = normalize_asar(&source).unwrap();

        assert_eq!(fs::read(normalized.path).unwrap(), b"asar-body");
    }

    #[test]
    fn installs_local_asar() {
        let (temp, paths) = paths();
        let source = temp.path().join("obsidian-1.2.3.asar");
        write_file(&source, b"alpha");

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("latest".to_string()),
            },
        )
        .unwrap();

        let catalog = Catalog::load(&paths.catalog_path).unwrap();
        assert_eq!(catalog.builds.len(), 1);
        assert_eq!(catalog.builds[0].id, "1.2.3-alpha.1");
        assert_eq!(catalog.builds[0].alias.as_deref(), Some("latest"));
        assert_eq!(catalog.builds[0].size, 5);
    }
}
