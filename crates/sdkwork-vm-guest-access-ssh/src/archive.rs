use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read},
};

use flate2::read::GzDecoder;
use tar::Archive;

use sdkwork_vm_workload_service::WorkloadError;

const MAX_COMPRESSED_BYTES: usize = 64 * 1024 * 1024;
const MAX_UNCOMPRESSED_BYTES: usize = 512 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;
const MAX_PATH_BYTES: usize = 240;

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct StaticSiteArchive {
    pub(crate) files: BTreeMap<String, Vec<u8>>,
    pub(crate) directories: BTreeSet<String>,
}

pub(crate) fn extract_static_site(payload: &[u8]) -> Result<StaticSiteArchive, WorkloadError> {
    if payload.is_empty() || payload.len() > MAX_COMPRESSED_BYTES {
        return Err(WorkloadError::InvalidRequest);
    }

    let decoder = GzDecoder::new(Cursor::new(payload));
    let mut archive = Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|_| WorkloadError::InvalidRequest)?;
    let mut files = BTreeMap::new();
    let mut directories = BTreeSet::new();
    let mut total_bytes = 0_usize;
    let mut count = 0_usize;

    for entry in entries {
        let mut entry = entry.map_err(|_| WorkloadError::InvalidRequest)?;
        count += 1;
        if count > MAX_ENTRIES {
            return Err(WorkloadError::InvalidRequest);
        }

        let path_bytes = entry.path_bytes();
        let raw_path =
            std::str::from_utf8(path_bytes.as_ref()).map_err(|_| WorkloadError::InvalidRequest)?;
        let (path, is_root) = normalize_archive_path(raw_path)?;
        let kind = entry.header().entry_type();
        if is_root {
            if !kind.is_dir() {
                return Err(WorkloadError::InvalidRequest);
            }
            continue;
        }

        if kind.is_dir() {
            if files.contains_key(&path) || !directories.insert(path.clone()) {
                return Err(WorkloadError::InvalidRequest);
            }
            add_parent_directories(&path, &mut directories);
            continue;
        }
        if !kind.is_file() || files.contains_key(&path) || directories.contains(&path) {
            return Err(WorkloadError::InvalidRequest);
        }

        let remaining = MAX_UNCOMPRESSED_BYTES
            .checked_sub(total_bytes)
            .ok_or(WorkloadError::InvalidRequest)?;
        let read_limit = u64::try_from(remaining)
            .map_err(|_| WorkloadError::InvalidRequest)?
            .saturating_add(1);
        let mut content = Vec::new();
        entry
            .by_ref()
            .take(read_limit)
            .read_to_end(&mut content)
            .map_err(|_| WorkloadError::InvalidRequest)?;
        if content.len() > remaining {
            return Err(WorkloadError::InvalidRequest);
        }
        total_bytes = total_bytes
            .checked_add(content.len())
            .ok_or(WorkloadError::InvalidRequest)?;
        add_parent_directories(&path, &mut directories);
        files.insert(path, content);
    }

    if files.keys().any(|path| {
        let mut parent = path.as_str();
        while let Some((prefix, _)) = parent.rsplit_once('/') {
            if files.contains_key(prefix) {
                return true;
            }
            parent = prefix;
        }
        false
    }) || !files.contains_key("index.html")
    {
        return Err(WorkloadError::InvalidRequest);
    }

    Ok(StaticSiteArchive { files, directories })
}

fn normalize_archive_path(path: &str) -> Result<(String, bool), WorkloadError> {
    if path.is_empty()
        || path.len() > MAX_PATH_BYTES
        || path.starts_with('/')
        || path.contains('\\')
        || path.bytes().any(|byte| byte.is_ascii_control())
    {
        return Err(WorkloadError::InvalidRequest);
    }

    let normalized = path.strip_prefix("./").unwrap_or(path);
    if normalized == "." {
        return Ok((String::new(), true));
    }

    let components: Vec<&str> = normalized.split('/').collect();
    if components.iter().any(|component| {
        component.is_empty()
            || *component == "."
            || *component == ".."
            || !component
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    }) {
        return Err(WorkloadError::InvalidRequest);
    }

    Ok((normalized.to_owned(), false))
}

fn add_parent_directories(path: &str, directories: &mut BTreeSet<String>) {
    let mut parent = path;
    while let Some((directory, _)) = parent.rsplit_once('/') {
        directories.insert(directory.to_owned());
        parent = directory;
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use flate2::{Compression, write::GzEncoder};
    use tar::{Builder, EntryType, Header};

    use super::{extract_static_site, normalize_archive_path};
    use sdkwork_vm_workload_service::WorkloadError;

    #[test]
    fn normalizes_only_safe_relative_archive_paths() {
        assert_eq!(
            normalize_archive_path("./index.html"),
            Ok(("index.html".to_owned(), false))
        );
        assert_eq!(
            normalize_archive_path("../index.html"),
            Err(WorkloadError::InvalidRequest)
        );
        assert_eq!(
            normalize_archive_path("/index.html"),
            Err(WorkloadError::InvalidRequest)
        );
        assert_eq!(
            normalize_archive_path("nested\\index.html"),
            Err(WorkloadError::InvalidRequest)
        );
    }

    #[test]
    fn extracts_valid_static_site_files() {
        let archive = archive(&[("index.html", b"<html></html>")]);
        let extracted = extract_static_site(&archive);
        assert!(extracted.is_ok());
        let Ok(extracted) = extracted else { return };
        assert_eq!(
            extracted.files.get("index.html"),
            Some(&b"<html></html>".to_vec())
        );
    }

    #[test]
    fn rejects_path_traversal_and_symlink_entries() {
        let symlink = archive_with_symlink();
        assert_eq!(
            extract_static_site(&symlink),
            Err(WorkloadError::InvalidRequest)
        );
    }

    #[test]
    fn rejects_missing_root_index_and_file_directory_collisions() {
        let missing_index = archive(&[("assets/app.js", b"app")]);
        assert_eq!(
            extract_static_site(&missing_index),
            Err(WorkloadError::InvalidRequest)
        );

        let collision = archive(&[
            ("assets", b"file"),
            ("assets/app.js", b"app"),
            ("index.html", b"ok"),
        ]);
        assert_eq!(
            extract_static_site(&collision),
            Err(WorkloadError::InvalidRequest)
        );
    }

    fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let encoder = GzEncoder::new(Vec::new(), Compression::default());
        let mut builder = Builder::new(encoder);
        for (path, bytes) in entries {
            let mut header = Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            let append = builder.append_data(&mut header, *path, Cursor::new(*bytes));
            assert!(append.is_ok());
        }
        let finish = builder.into_inner();
        assert!(finish.is_ok());
        let Ok(encoder) = finish else {
            return Vec::new();
        };
        let bytes = encoder.finish();
        assert!(bytes.is_ok());
        bytes.unwrap_or_default()
    }

    fn archive_with_symlink() -> Vec<u8> {
        let encoder = GzEncoder::new(Vec::new(), Compression::default());
        let mut builder = Builder::new(encoder);
        let mut header = Header::new_gnu();
        header.set_entry_type(EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        let append = builder.append_link(&mut header, "link", "safe-target");
        assert!(append.is_ok());
        let mut index_header = Header::new_gnu();
        index_header.set_size(2);
        index_header.set_mode(0o644);
        index_header.set_cksum();
        let append_index = builder.append_data(&mut index_header, "index.html", Cursor::new(b"ok"));
        assert!(append_index.is_ok());
        let finish = builder.into_inner();
        assert!(finish.is_ok());
        let Ok(mut encoder) = finish else {
            return Vec::new();
        };
        let flush = encoder.flush();
        assert!(flush.is_ok());
        encoder.finish().unwrap_or_default()
    }
}
