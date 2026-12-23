// Copyright (C) 2024-2026 Sjors Robroek
// SPDX-License-Identifier: AGPL-3.0-only

use crate::audit_types::FileType;

/// Minimum bytes needed for magic byte detection.
pub const MIN_DETECTION_BYTES: usize = 8;

/// Detect the file type from the first bytes of a downloaded file.
///
/// - `4D 5A` -> PE executable (further classified by installer signatures)
/// - `50 4B 03 04` -> ZIP archive
/// - `D0 CF 11 E0 A1 B1 1A E1` -> MSI (OLE Compound Document)
#[must_use]
pub fn detect_file_type(bytes: &[u8]) -> FileType {
    if bytes.len() < 2 {
        return FileType::Unknown;
    }
    if bytes.len() >= 8 && bytes[..8] == [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1] {
        return FileType::Msi;
    }
    if bytes.len() >= 4 && bytes[..4] == [0x50, 0x4B, 0x03, 0x04] {
        return FileType::Zip;
    }
    if bytes[..2] == [0x4D, 0x5A] {
        return classify_pe(bytes);
    }
    FileType::Unknown
}

/// Check if a ZIP archive contains a nested installer (exe or msi).
///
/// Scans both local file headers (`PK\x03\x04`, at start of zip) and
/// central directory headers (`PK\x01\x02`, typically at end).
/// Local headers are available even with partial downloads (range requests).
#[must_use]
pub fn zip_contains_installer(bytes: &[u8]) -> bool {
    local_headers_contain_installer(bytes) || central_directory_contains_installer(bytes)
}

const LOCAL_HEADER_SIG: [u8; 4] = [0x50, 0x4B, 0x03, 0x04];
const LOCAL_HEADER_LEN: usize = 30;
const CENTRAL_HEADER_SIG: [u8; 4] = [0x50, 0x4B, 0x01, 0x02];
const CENTRAL_HEADER_LEN: usize = 46;

const fn u16_le_at(bytes: &[u8], at: usize) -> usize {
    u16::from_le_bytes([bytes[at], bytes[at + 1]]) as usize
}

/// Position of the next complete header with signature `sig` at or after `pos`.
fn next_header(bytes: &[u8], pos: usize, sig: &[u8], header_len: usize) -> Option<usize> {
    let abs = pos + find_bytes(&bytes[pos..], sig)?;
    (abs + header_len <= bytes.len()).then_some(abs)
}

/// True when the entry name at `name_start..name_start + name_len` ends in `.exe` or `.msi`.
fn name_is_installer(bytes: &[u8], name_start: usize, name_len: usize) -> bool {
    let name_end = name_start + name_len;
    if name_end > bytes.len() {
        return false;
    }
    let Ok(name_str) = std::str::from_utf8(&bytes[name_start..name_end]) else {
        return false;
    };
    std::path::Path::new(name_str)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("msi"))
}

/// Scan local file headers — available in the first bytes of the archive.
/// Local header: filename length at offset 26, extra length at 28, filename at 30.
fn local_headers_contain_installer(bytes: &[u8]) -> bool {
    let mut pos = 0;
    while pos + LOCAL_HEADER_LEN < bytes.len() {
        let Some(abs) = next_header(bytes, pos, &LOCAL_HEADER_SIG, LOCAL_HEADER_LEN) else {
            break;
        };
        let name_len = u16_le_at(bytes, abs + 26);
        let extra_len = u16_le_at(bytes, abs + 28);
        let name_start = abs + LOCAL_HEADER_LEN;
        if name_is_installer(bytes, name_start, name_len) {
            return true;
        }
        // Skip past this entry (header + name + extra + compressed data)
        // We don't know the compressed size without reading more, so just advance past the name
        pos = name_start + name_len + extra_len + 1;
    }
    false
}

/// Scan central directory headers (typically at the end of the archive).
/// Central header: filename length at offset 28, filename at 46.
fn central_directory_contains_installer(bytes: &[u8]) -> bool {
    let mut pos = 0;
    while pos + CENTRAL_HEADER_LEN < bytes.len() {
        let Some(abs) = next_header(bytes, pos, &CENTRAL_HEADER_SIG, CENTRAL_HEADER_LEN) else {
            break;
        };
        let name_len = u16_le_at(bytes, abs + 28);
        if name_is_installer(bytes, abs + CENTRAL_HEADER_LEN, name_len) {
            return true;
        }
        pos = abs + CENTRAL_HEADER_LEN + name_len;
    }
    false
}

fn classify_pe(bytes: &[u8]) -> FileType {
    if contains_bytes(bytes, b"NullsoftInst") {
        return FileType::Nsis;
    }
    if contains_bytes(bytes, b"Inno Setup") {
        return FileType::InnoSetup;
    }
    // WiX Burn bootstrapper — search for WiX-specific signatures
    if contains_bytes(bytes, b".wixburn")
        || contains_bytes(bytes, b"WixBurn")
        || contains_bytes(bytes, b"Windows Installer XML")
    {
        return FileType::Burn;
    }
    FileType::PeExe
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    find_bytes(haystack, needle).is_some()
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pe_exe() {
        let mut b = vec![0x4D, 0x5A];
        b.extend_from_slice(&[0; 510]);
        assert_eq!(detect_file_type(&b), FileType::PeExe);
    }

    #[test]
    fn zip() {
        assert_eq!(
            detect_file_type(&[0x50, 0x4B, 0x03, 0x04, 0, 0, 0, 0]),
            FileType::Zip
        );
    }

    #[test]
    fn msi() {
        assert_eq!(
            detect_file_type(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]),
            FileType::Msi
        );
    }

    #[test]
    fn nsis_nullsoft() {
        let mut b = vec![0x4D, 0x5A];
        b.extend_from_slice(&[0; 100]);
        b.extend_from_slice(b"NullsoftInst");
        b.extend_from_slice(&[0; 100]);
        assert_eq!(detect_file_type(&b), FileType::Nsis);
    }

    #[test]
    fn deadbeef_magic_no_longer_matches_nsis() {
        // DEADBEEF magic causes false positives on large binaries — removed
        let mut b = vec![0x4D, 0x5A];
        b.extend_from_slice(&[0; 100]);
        b.extend_from_slice(&[0xEF, 0xBE, 0xAD, 0xDE]);
        b.extend_from_slice(&[0; 100]);
        assert_eq!(detect_file_type(&b), FileType::PeExe);
    }

    #[test]
    fn inno_setup() {
        let mut b = vec![0x4D, 0x5A];
        b.extend_from_slice(&[0; 100]);
        b.extend_from_slice(b"Inno Setup Setup Data (6.3.3)");
        b.extend_from_slice(&[0; 100]);
        assert_eq!(detect_file_type(&b), FileType::InnoSetup);
    }

    #[test]
    fn unknown() {
        assert_eq!(detect_file_type(&[]), FileType::Unknown);
        assert_eq!(
            detect_file_type(&[0x7F, 0x45, 0x4C, 0x46]),
            FileType::Unknown
        );
    }

    #[test]
    fn zip_with_exe_inside() {
        let mut b = vec![0x50, 0x4B, 0x03, 0x04];
        b.extend_from_slice(&[0; 100]);
        b.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
        b.extend_from_slice(&[0; 24]);
        let name = b"setup.exe";
        #[expect(
            clippy::cast_possible_truncation,
            reason = "test fixture: name is <10 bytes"
        )]
        b.extend_from_slice(&(name.len() as u16).to_le_bytes());
        b.extend_from_slice(&[0; 16]);
        b.extend_from_slice(name);
        b.extend_from_slice(&[0; 50]);
        assert!(zip_contains_installer(&b));
    }

    #[test]
    fn zip_without_installer() {
        let mut b = vec![0x50, 0x4B, 0x03, 0x04];
        b.extend_from_slice(&[0; 100]);
        b.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
        b.extend_from_slice(&[0; 24]);
        let name = b"readme.txt";
        #[expect(
            clippy::cast_possible_truncation,
            reason = "test fixture: name is <10 bytes"
        )]
        b.extend_from_slice(&(name.len() as u16).to_le_bytes());
        b.extend_from_slice(&[0; 16]);
        b.extend_from_slice(name);
        b.extend_from_slice(&[0; 50]);
        assert!(!zip_contains_installer(&b));
    }

    /// A ZIP local file header (`PK\x03\x04`) for `name`, padded to the 30-byte header size.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "test fixture: name and extra are a few bytes"
    )]
    fn local_header(name: &[u8], extra: usize) -> Vec<u8> {
        let mut b = vec![0x50, 0x4B, 0x03, 0x04];
        b.extend_from_slice(&[0; 22]);
        b.extend_from_slice(&(name.len() as u16).to_le_bytes());
        b.extend_from_slice(&(extra as u16).to_le_bytes());
        b.extend_from_slice(name);
        b.extend(std::iter::repeat_n(0, extra));
        b
    }

    #[test]
    fn zip_local_header_with_installer() {
        for name in [&b"setup.exe"[..], b"SETUP.MSI", b"dir/App.Exe"] {
            assert!(zip_contains_installer(&local_header(name, 0)), "{name:?}");
        }
    }

    #[test]
    fn zip_local_header_finds_installer_after_other_entries() {
        let mut b = local_header(b"readme.txt", 4);
        b.extend_from_slice(&[0; 20]);
        b.extend(local_header(b"setup.msi", 0));
        b.extend_from_slice(&[0; 20]);
        assert!(zip_contains_installer(&b));
    }

    #[test]
    fn zip_local_header_without_installer_or_with_bad_name() {
        let mut b = local_header(b"readme.txt", 0);
        b.extend_from_slice(&[0; 40]);
        assert!(!zip_contains_installer(&b));

        let mut bad_utf8 = local_header(&[0xFF, 0xFE, b'.', b'e', b'x', b'e'], 0);
        bad_utf8.extend_from_slice(&[0; 40]);
        assert!(!zip_contains_installer(&bad_utf8));
    }

    #[test]
    fn zip_truncated_name_is_not_an_installer() {
        let mut b = local_header(b"setup.exe", 0);
        b.truncate(30 + 3);
        // The header claims a 9-byte name but the input ends after 3 bytes: the bounds check
        // must reject it instead of slicing past the end.
        assert!(!zip_contains_installer(&b));
    }

    #[test]
    fn short_or_signature_free_input_is_not_a_zip_with_installer() {
        assert!(!zip_contains_installer(&[]));
        assert!(!zip_contains_installer(&[0x50, 0x4B, 0x03, 0x04]));
        assert!(!zip_contains_installer(&[0; 200]));
    }
}
