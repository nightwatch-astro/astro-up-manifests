#![allow(clippy::expect_used)]

// Copyright (C) 2024-2026 Sjors Robroek
// SPDX-License-Identifier: AGPL-3.0-only

use astro_up_compiler::{compile, manifest, schema, version_file};
use astro_up_shared::version_file::VersionEntry;
use chrono::Utc;
use rusqlite::Connection;
use std::path::Path;

fn compile_sample_db() -> (tempfile::TempDir, Connection) {
    let dir = tempfile::tempdir().expect("tempdir should be created");
    let db_path = dir.path().join("test-catalog.db");

    let manifests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../manifests");
    let result = manifest::load_manifests(&manifests_dir).expect("manifests should load");
    assert!(
        !result.manifests.is_empty(),
        "expected at least one manifest to load"
    );

    let conn = Connection::open(&db_path).expect("SQLite connection should open");
    schema::create_schema(&conn).expect("schema should be created");
    let icons_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
    compile::compile_manifests(&conn, &result.manifests, &icons_dir)
        .expect("manifests should compile");

    (dir, conn)
}

#[test]
fn compile_produces_packages() {
    let (_dir, conn) = compile_sample_db();

    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM packages", [], |row| row.get(0))
        .expect("package count query should succeed");
    assert!(count >= 4, "expected at least 4 packages, got {count}");
}

#[test]
fn query_by_id() {
    let (_dir, conn) = compile_sample_db();

    let name: String = conn
        .query_row(
            "SELECT name FROM packages WHERE id = ?1",
            ["nina-app"],
            |row| row.get(0),
        )
        .expect("nina-app should exist in packages");
    assert_eq!(name, "N.I.N.A.");
}

#[test]
fn query_by_category() {
    let (_dir, conn) = compile_sample_db();

    let mut stmt = conn
        .prepare("SELECT id FROM packages WHERE category = ?1")
        .expect("category query should prepare");
    let ids: Vec<String> = stmt
        .query_map(["imaging"], |row| row.get(0))
        .expect("category query should execute")
        .filter_map(std::result::Result::ok)
        .collect();

    assert!(ids.contains(&"nina-app".to_string()));
    assert!(ids.contains(&"sharpcap-app".to_string()));
}

#[test]
fn fts5_search() {
    let (_dir, conn) = compile_sample_db();

    let mut stmt = conn
        .prepare("SELECT id FROM packages WHERE rowid IN (SELECT rowid FROM packages_fts WHERE packages_fts MATCH ?1)")
        .expect("FTS5 query should prepare");
    let ids: Vec<String> = stmt
        .query_map(["autoguiding"], |row| row.get(0))
        .expect("FTS5 query should execute")
        .filter_map(std::result::Result::ok)
        .collect();

    assert!(ids.contains(&"phd2-app".to_string()));
}

#[test]
fn checkver_preserved() {
    let (_dir, conn) = compile_sample_db();

    let provider: String = conn
        .query_row(
            "SELECT provider FROM checkver WHERE package_id = ?1",
            ["nina-app"],
            |row| row.get(0),
        )
        .expect("checkver provider query should succeed");
    assert_eq!(provider, "html_scrape");

    let autoupdate: String = conn
        .query_row(
            "SELECT autoupdate FROM checkver WHERE package_id = ?1",
            ["nina-app"],
            |row| row.get(0),
        )
        .expect("checkver autoupdate query should succeed");
    assert!(autoupdate.contains("backblazeb2"));
}

#[test]
fn hardware_compiled() {
    let (_dir, conn) = compile_sample_db();

    let device_class: String = conn
        .query_row(
            "SELECT device_class FROM hardware WHERE package_id = ?1",
            ["zwo-asi-driver"],
            |row| row.get(0),
        )
        .expect("hardware device_class query should succeed");
    assert_eq!(device_class, "Camera");
}

#[test]
fn meta_table_populated() {
    let (_dir, conn) = compile_sample_db();

    let schema_version: String = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |row| row.get(0),
        )
        .expect("schema_version meta query should succeed");
    assert_eq!(schema_version, "1");

    let compiled_at: String = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'compiled_at'",
            [],
            |row| row.get(0),
        )
        .expect("compiled_at meta query should succeed");
    assert_ne!(compiled_at, "");
}

#[test]
fn version_aggregation() {
    let dir = tempfile::tempdir().expect("tempdir should be created");
    let db_path = dir.path().join("test-catalog.db");
    let versions_dir = dir.path().join("versions");

    // Create a version file
    let nina_versions = versions_dir.join("nina-app");
    std::fs::create_dir_all(&nina_versions).expect("version dir should be created");
    let entry = VersionEntry {
        url: "https://example.com/nina-3.1.2.exe".into(),
        sha256: Some("abc123".into()),
        discovered_at: Utc::now(),
        release_notes_url: Some("https://example.com/release".into()),
        pre_release: false,
        assets: vec![],
        url_status: None,
    };
    entry
        .write(&nina_versions.join("3.1.2.json"))
        .expect("version entry should be written");

    // Compile with versions
    let manifests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../manifests");
    let result = manifest::load_manifests(&manifests_dir).expect("manifests should load");

    let conn = Connection::open(&db_path).expect("SQLite connection should open");
    schema::create_schema(&conn).expect("schema should be created");
    let icons_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
    compile::compile_manifests(&conn, &result.manifests, &icons_dir)
        .expect("manifests should compile");
    let count = version_file::aggregate_versions(&conn, &versions_dir)
        .expect("version aggregation should succeed");

    assert_eq!(count, 1);

    let url: String = conn
        .query_row(
            "SELECT url FROM versions WHERE package_id = ?1 AND version = ?2",
            ["nina-app", "3.1.2"],
            |row| row.get(0),
        )
        .expect("version URL query should succeed");
    assert_eq!(url, "https://example.com/nina-3.1.2.exe");
}

#[test]
fn orphaned_versions_skipped() {
    let dir = tempfile::tempdir().expect("tempdir should be created");
    let db_path = dir.path().join("test-catalog.db");
    let versions_dir = dir.path().join("versions");

    // Create version file for a package that doesn't exist
    let orphan_dir = versions_dir.join("nonexistent-pkg");
    std::fs::create_dir_all(&orphan_dir).expect("orphan dir should be created");
    let entry = VersionEntry {
        url: "https://example.com/orphan.exe".into(),
        sha256: None,
        discovered_at: Utc::now(),
        release_notes_url: None,
        pre_release: false,
        assets: vec![],
        url_status: None,
    };
    entry
        .write(&orphan_dir.join("1.0.0.json"))
        .expect("orphan version entry should be written");

    let manifests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../manifests");
    let result = manifest::load_manifests(&manifests_dir).expect("manifests should load");

    let conn = Connection::open(&db_path).expect("SQLite connection should open");
    schema::create_schema(&conn).expect("schema should be created");
    let icons_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
    compile::compile_manifests(&conn, &result.manifests, &icons_dir)
        .expect("manifests should compile");
    let count = version_file::aggregate_versions(&conn, &versions_dir)
        .expect("version aggregation should succeed");

    assert_eq!(count, 0, "orphaned version files should be skipped");
}

type VersionRow = (String, String, String, String, i32, Option<String>);

fn version_rows(conn: &Connection) -> Vec<VersionRow> {
    let mut stmt = conn
        .prepare(
            "SELECT package_id, version, url, sha256, pre_release, assets
             FROM versions ORDER BY package_id, version",
        )
        .expect("select should prepare");
    stmt.query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
        ))
    })
    .expect("select should run")
    .map(|r| r.expect("row should map"))
    .collect()
}

/// Characterises which version files `aggregate_versions` imports, skips, and strips assets from.
#[test]
fn version_aggregation_import_rules() {
    let dir = tempfile::tempdir().expect("tempdir should be created");
    let versions_dir = dir.path().join("versions");
    let conn = Connection::open_in_memory().expect("in-memory database should open");
    schema::create_schema(&conn).expect("schema should be created");

    for id in ["pkg-resolver", "pkg-plain"] {
        conn.execute(
            "INSERT INTO packages (id, manifest_version, name, category, type, slug)
             VALUES (?1, 1, ?1, 'utility', 'application', ?1)",
            [id],
        )
        .expect("package row should insert");
    }
    conn.execute(
        "INSERT INTO checkver (package_id, provider, autoupdate)
         VALUES ('pkg-resolver', 'html_scrape', '{\"resolver\":\"x\"}')",
        [],
    )
    .expect("checkver row should insert");

    let write = |package: &str, file: &str, body: &str| {
        let package_dir = versions_dir.join(package);
        std::fs::create_dir_all(&package_dir).expect("package dir should be created");
        std::fs::write(package_dir.join(file), body).expect("version file should be written");
    };
    let entry = |url: &str, assets: &str| {
        format!(
            r#"{{"url":"{url}","sha256":"abc","discovered_at":"2026-01-02T03:04:05Z","pre_release":true{assets}}}"#
        )
    };
    let assets = r#","assets":[{"name":"a.exe","url":"https://example.com/a.exe","size":7}]"#;

    write(
        "pkg-resolver",
        "1.0.0.json",
        &entry("https://example.com/r.exe", assets),
    );
    write(
        "pkg-plain",
        "1.0.0.json",
        &entry("https://example.com/p.exe", assets),
    );
    write("pkg-plain", "3.0.0.json", &entry("", ""));
    write(
        "pkg-plain",
        "2.0.0.json",
        &entry("example.com/no-scheme.exe", ""),
    );
    write("pkg-plain", "broken.json", "not json");
    write("pkg-plain", "notes.txt", "ignored");
    std::fs::write(versions_dir.join("stray-file.json"), "{}")
        .expect("stray file should be written");

    let count = version_file::aggregate_versions(&conn, &versions_dir)
        .expect("version aggregation should succeed");
    assert_eq!(count, 3);

    let rows = version_rows(&conn);

    let plain_assets = r#"[{"name":"a.exe","url":"https://example.com/a.exe","size":7}]"#;
    assert_eq!(
        rows,
        vec![
            (
                "pkg-plain".into(),
                "1.0.0".into(),
                "https://example.com/p.exe".into(),
                "abc".into(),
                1,
                Some(plain_assets.into())
            ),
            (
                "pkg-plain".into(),
                "3.0.0".into(),
                String::new(),
                "abc".into(),
                1,
                None
            ),
            // Resolver-managed packages keep the version but lose scraped assets.
            (
                "pkg-resolver".into(),
                "1.0.0".into(),
                "https://example.com/r.exe".into(),
                "abc".into(),
                1,
                None
            ),
        ]
    );
}

#[test]
fn version_aggregation_missing_directory_imports_nothing() {
    let dir = tempfile::tempdir().expect("tempdir should be created");
    let conn = Connection::open_in_memory().expect("in-memory database should open");
    schema::create_schema(&conn).expect("schema should be created");
    let count = version_file::aggregate_versions(&conn, &dir.path().join("absent"))
        .expect("missing directory is not an error");
    assert_eq!(count, 0);
}
