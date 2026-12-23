// Copyright (C) 2024-2026 Sjors Robroek
// SPDX-License-Identifier: AGPL-3.0-only

use astro_up_shared::version_file::VersionEntry;
use rusqlite::{Connection, params};
use std::collections::HashSet;
use std::path::Path;

/// Aggregate all version files from `versions/{id}/{ver}.json` into the versions table.
/// Only imports versions for packages that exist in the packages table (skips orphans).
///
/// # Errors
///
/// Returns an error if any database or filesystem operation fails.
pub fn aggregate_versions(conn: &Connection, versions_dir: &Path) -> anyhow::Result<u64> {
    if !versions_dir.exists() {
        tracing::debug!("versions directory does not exist, skipping aggregation");
        return Ok(0);
    }

    // Get the set of known package IDs
    let mut stmt = conn.prepare("SELECT id FROM packages")?;
    let known_ids: HashSet<String> = stmt
        .query_map([], |row| row.get(0))?
        .filter_map(std::result::Result::ok)
        .collect();

    let tx = conn.unchecked_transaction()?;
    let mut count = 0u64;

    for entry in std::fs::read_dir(versions_dir)? {
        let entry = entry?;
        let package_dir = entry.path();
        if !package_dir.is_dir() {
            continue;
        }

        let Some(package_id) = package_dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        // Skip orphaned version directories
        if !known_ids.contains(package_id) {
            tracing::debug!("skipping orphaned version directory: {package_id}");
            continue;
        }

        count += import_package_versions(&tx, package_id, &package_dir)?;
    }

    // Strip assets for packages that use a download URL resolver.
    // The html_scrape provider populates assets from <a href> matches which
    // are garbage when a resolver generates the correct download URL.
    let cleared = tx.execute(
        "UPDATE versions SET assets = NULL
         WHERE package_id IN (
             SELECT c.package_id FROM checkver c
             WHERE c.autoupdate LIKE '%\"resolver\"%'
         ) AND assets IS NOT NULL",
        [],
    )?;
    if cleared > 0 {
        tracing::info!("cleared assets from {cleared} version entries (resolver-managed packages)");
    }

    tx.commit()?;
    tracing::info!("aggregated {count} version entries");
    Ok(count)
}

/// Import every `*.json` version file in one package directory. Returns the number inserted.
fn import_package_versions(
    tx: &Connection,
    package_id: &str,
    package_dir: &Path,
) -> anyhow::Result<u64> {
    let mut count = 0u64;
    for version_entry in std::fs::read_dir(package_dir)? {
        let version_entry = version_entry?;
        let version_path = version_entry.path();

        if version_path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }

        let version = version_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");

        match VersionEntry::read(&version_path) {
            Ok(ve) => {
                if has_url_without_scheme(&ve) {
                    tracing::warn!(
                        "{package_id}/{version}: invalid URL '{}' (no scheme) — skipping",
                        ve.url
                    );
                    continue;
                }
                insert_version(tx, package_id, version, &ve)?;
                count += 1;
            }
            Err(e) => {
                tracing::warn!("{}: {e}", version_path.display());
            }
        }
    }
    Ok(count)
}

/// Version entries with a non-empty URL must carry an http(s) scheme.
fn has_url_without_scheme(ve: &VersionEntry) -> bool {
    !ve.url.is_empty() && !ve.url.starts_with("http://") && !ve.url.starts_with("https://")
}

fn insert_version(
    tx: &Connection,
    package_id: &str,
    version: &str,
    ve: &VersionEntry,
) -> anyhow::Result<()> {
    let assets_json = if ve.assets.is_empty() {
        None
    } else {
        serde_json::to_string(&ve.assets).ok()
    };
    tx.execute(
        "INSERT OR REPLACE INTO versions (package_id, version, url, sha256, discovered_at, release_notes_url, pre_release, assets)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            package_id,
            version,
            ve.url,
            ve.sha256,
            ve.discovered_at.to_rfc3339(),
            ve.release_notes_url,
            i32::from(ve.pre_release),
            assets_json,
        ],
    )?;
    Ok(())
}
