//! The component files beside an Alibre assembly, which it names by bare file name.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use cadmpeg_core::decode::{Companion, CompanionError, Companions};

/// The files beside `input` that the placed components of `model` name, in path order.
pub(crate) fn component_files(input: &Path, model: &crate::Model) -> Vec<PathBuf> {
    let Ok(rows) = crate::assembly::products::occurrences(&model.ir.model) else {
        return Vec::new();
    };
    let beside = Beside::new(input);
    let mut found = BTreeSet::new();
    for stored in rows
        .as_array()
        .into_iter()
        .flatten()
        .take(crate::MAX_PLACEMENTS)
        .filter_map(|row| {
            row.pointer("/prototype/document/path")
                .and_then(serde_json::Value::as_str)
        })
    {
        let stem = stored.rsplit(['/', '\\']).next().unwrap_or_default();
        // Design-layer references may already carry the part's extension.
        if Path::new(stem).extension().is_some() {
            if let Ok(path) = beside.locate(None, stem) {
                found.insert(PathBuf::from(path));
                continue;
            }
        }
        // Older references name only the stem; try the codec's suffixes.
        for extension in ["AD_PRT", "AD_ASM", "ad_prt", "ad_asm"] {
            if let Ok(path) = beside.locate(None, &format!("{stem}.{extension}")) {
                found.insert(PathBuf::from(path));
                break;
            }
        }
    }
    found.into_iter().collect()
}

/// Opens the files an Alibre assembly names from the folder of the assembly (or of the file that
/// names them). A file's identity is its canonical path.
#[derive(Debug)]
pub(crate) struct Beside {
    /// The canonical path of the assembly, or `None` when it is not a file on disk.
    input: Option<PathBuf>,
}

impl Beside {
    pub(crate) fn new(input: &Path) -> Self {
        Self {
            input: input.canonicalize().ok(),
        }
    }

    /// The canonical path of the file that `name` names from `anchor`.
    fn resolve(&self, anchor: Option<&str>, name: &str) -> Result<PathBuf, CompanionError> {
        let mut parts = Path::new(name).components();
        if !matches!(
            (parts.next(), parts.next()),
            (Some(Component::Normal(_)), None)
        ) {
            return Err(unread("is not a plain file name"));
        }
        let anchor = match (anchor, &self.input) {
            (Some(anchor), _) => PathBuf::from(anchor),
            (None, Some(input)) => input.clone(),
            (None, None) => {
                return Err(unread(
                    "the assembly is not a file on disk, so no file was found beside it",
                ))
            }
        };
        let folder = anchor.parent().unwrap_or(Path::new(""));
        let joined = folder.join(name);
        joined.canonicalize().or_else(|error| {
            same_name_other_case(folder, name)?.ok_or_else(|| CompanionError::from(error))
        })
    }
}

/// Why a file is not read. cadmpeg puts the file's name before the reason, and a reason can reach
/// a report, so it holds no path of this computer.
fn unread(reason: &str) -> CompanionError {
    CompanionError::Unread(reason.to_owned())
}

/// The one file in `folder` whose name is `name` apart from letter case: Alibre files copied from
/// Windows keep whatever case they were saved with. Of several such files none is chosen.
fn same_name_other_case(folder: &Path, name: &str) -> Result<Option<PathBuf>, CompanionError> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Ok(None);
    };
    let mut found = None;
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|candidate| candidate.eq_ignore_ascii_case(name))
        {
            if found.is_some() {
                return Err(unread(
                    "several files have this name apart from letter case, so it isn't clear which \
                     one is meant",
                ));
            }
            found = Some(entry.path());
        }
    }
    Ok(found.and_then(|path| path.canonicalize().ok()))
}

impl Companions for Beside {
    fn locate(&self, anchor: Option<&str>, path: &str) -> Result<String, CompanionError> {
        Ok(self.resolve(anchor, path)?.to_string_lossy().into_owned())
    }

    fn open(
        &self,
        anchor: Option<&str>,
        path: &str,
        max_bytes: u64,
    ) -> Result<Companion, CompanionError> {
        let resolved = self.resolve(anchor, path)?;
        let file = File::open(&resolved)?;
        if !file.metadata()?.is_file() {
            return Err(unread("is not a file"));
        }
        let mut bytes = Vec::new();
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(CompanionError::Unread(format!(
                "exceeds the remaining input budget of {max_bytes} bytes"
            )));
        }
        Ok(Companion {
            id: resolved.to_string_lossy().into_owned(),
            bytes,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn folder() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("asm.AD_ASM"), b"asm").unwrap();
        std::fs::write(dir.path().join("Box.AD_PRT"), b"12345").unwrap();
        dir
    }

    #[test]
    fn opens_a_file_beside_the_assembly_and_names_it_by_path() {
        let dir = folder();
        let beside = Beside::new(&dir.path().join("asm.AD_ASM"));
        let opened = beside.open(None, "Box.AD_PRT", 100).unwrap();
        assert_eq!(opened.bytes, b"12345");
        assert_eq!(beside.locate(None, "Box.AD_PRT").unwrap(), opened.id);
        // A file that names others resolves them beside itself.
        assert_eq!(
            beside.open(Some(&opened.id), "Box.AD_PRT", 100).unwrap().id,
            opened.id
        );
    }

    #[test]
    fn a_missing_file_is_reported_as_not_found() {
        let dir = folder();
        let beside = Beside::new(&dir.path().join("asm.AD_ASM"));
        // cadmpeg tries the next extension only for this answer.
        assert_eq!(
            beside.open(None, "Gone.AD_PRT", 100).unwrap_err(),
            CompanionError::NotFound
        );
        assert_eq!(
            beside.locate(None, "Gone.AD_PRT").unwrap_err(),
            CompanionError::NotFound
        );
    }

    #[test]
    fn a_folder_named_like_a_part_is_unread_not_missing() {
        let dir = folder();
        std::fs::create_dir(dir.path().join("Folder.AD_PRT")).unwrap();
        let beside = Beside::new(&dir.path().join("asm.AD_ASM"));
        // Some systems refuse to open a folder and others open it: neither says it is missing.
        assert!(matches!(
            beside.open(None, "Folder.AD_PRT", 100),
            Err(CompanionError::Unread(_))
        ));
    }

    #[test]
    fn finds_a_file_whose_case_differs() {
        let dir = folder();
        let beside = Beside::new(&dir.path().join("asm.AD_ASM"));
        assert!(beside.open(None, "box.AD_PRT", 100).is_ok());
    }

    #[test]
    fn two_files_whose_case_differs_are_unread_not_missing() {
        let dir = folder();
        if dir.path().join("box.AD_PRT").exists() {
            // This file system ignores case, so it can't hold two such files.
            return;
        }
        std::fs::write(dir.path().join("BOX.AD_PRT"), b"other").unwrap();
        let beside = Beside::new(&dir.path().join("asm.AD_ASM"));
        for error in [
            beside.open(None, "box.AD_PRT", 100).unwrap_err(),
            beside.locate(None, "box.AD_PRT").unwrap_err(),
        ] {
            assert!(
                matches!(&error, CompanionError::Unread(reason) if reason.contains("letter case")),
                "{error}"
            );
        }
        // The exact name is still clear.
        let exact = beside.open(None, "BOX.AD_PRT", 100).unwrap();
        assert_eq!(exact.bytes, b"other");
    }

    #[test]
    fn refuses_paths_and_oversize_files() {
        let dir = folder();
        let beside = Beside::new(&dir.path().join("asm.AD_ASM"));
        for (name, max_bytes, says) in [
            ("../Box.AD_PRT", 100, "plain file name"),
            ("sub/Box.AD_PRT", 100, "plain file name"),
            ("Box.AD_PRT", 4, "exceeds"),
        ] {
            let error = beside.open(None, name, max_bytes).unwrap_err();
            assert!(
                matches!(&error, CompanionError::Unread(reason) if reason.contains(says)),
                "{error}"
            );
            // The reason can reach a report, so it does not say where the files are.
            assert!(!error.to_string().contains(&*dir.path().to_string_lossy()));
        }
    }

    #[test]
    fn an_assembly_that_is_not_on_disk_finds_nothing() {
        let beside = Beside::new(Path::new("not-on-disk.AD_ASM"));
        assert!(matches!(
            beside.open(None, "Box.AD_PRT", 100),
            Err(CompanionError::Unread(_))
        ));
    }
}
