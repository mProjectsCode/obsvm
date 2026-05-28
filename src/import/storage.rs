use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use chrono::Utc;
use tempfile::NamedTempFile;

use crate::catalog::{BuildRecord, Catalog};
use crate::paths::AppPaths;
use crate::util::{MAX_ASAR_BYTES, build_id, copy_limited, sha256_file, short_hash};

pub(crate) struct PreparedCatalogFile {
    pub(crate) temp: NamedTempFile,
    pub(crate) sha256: String,
    pub(crate) size: u64,
}

pub(crate) struct CatalogBuildMetadata {
    pub(crate) alias: Option<String>,
    pub(crate) version: String,
    pub(crate) source: String,
    pub(crate) original_filename: String,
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

pub(crate) fn store_catalog_build(
    paths: &AppPaths,
    catalog: &mut Catalog,
    prepared: PreparedCatalogFile,
    metadata: CatalogBuildMetadata,
) -> Result<BuildRecord> {
    let sequence = catalog.next_sequence(&metadata.version);
    let id = build_id(&metadata.version, sequence);
    catalog.ensure_id_available(&id)?;

    let stored_file = format!("{id}-{}.asar", short_hash(&prepared.sha256));
    let stored_path = paths.builds_dir.join(&stored_file);
    let sha256 = prepared.sha256.clone();
    let size = prepared.size;
    persist_catalog_file(prepared, &stored_path)?;

    let record = BuildRecord {
        id,
        alias: metadata.alias,
        version: metadata.version,
        sequence,
        timestamp: Utc::now(),
        source: metadata.source,
        original_filename: metadata.original_filename,
        sha256,
        size,
        stored_file,
    };
    catalog.builds.push(record.clone());
    Ok(record)
}

fn persist_catalog_file(prepared: PreparedCatalogFile, stored_path: &Path) -> Result<()> {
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
