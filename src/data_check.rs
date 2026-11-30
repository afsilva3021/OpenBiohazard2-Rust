//! Start-up check of the game data folder, migrated from Go
//! `resource/validation.go` (`ValidateFilesExist`, called by `main.go`)
//! with the paths of `resource/paths.go`.
//!
//! Go stops at the first missing entry; Rust lists every missing entry in one
//! error. Names are matched without regard to case, and each folder accepts
//! the PC release names seen in practice (`Data`/`DATP`, `Rdt`/`RDP`).

use std::path::{Path, PathBuf};

/// One path below the data folder: each step lists the accepted names.
type Entry = &'static [&'static [&'static str]];

const COMMON: &[&str] = &["Common"];
const COMMON_DATA: &[&str] = &["Data", "DATP"];
const PL0: &[&str] = &["Pl0"];

/// Go `coreFolders` and `regionFolders`.
const FOLDERS: [Entry; 6] = [
    &[COMMON],
    &[COMMON, &["bin"]],
    &[COMMON, &["Door"]],
    &[PL0],
    &[PL0, &["Rdt", "RDP"]],
    &[COMMON, COMMON_DATA],
];

/// Go `criticalFiles`.
const FILES: [Entry; 11] = [
    &[COMMON, &["bin"], &["roomcut.bin"]],
    &[COMMON, &["bin"], &["itemdata.bin"]],
    &[COMMON, &["bin"], &["espdat1.bin"]],
    &[COMMON, &["bin"], &["espdat2.bin"]],
    &[PL0, &["PLD"], &["PL00.PLD"]],
    &[COMMON, COMMON_DATA, &["CORE00.ESP"]],
    &[COMMON, COMMON_DATA, &["st0_pl.tim"]],
    &[COMMON, COMMON_DATA, &["Tit_bg.adt"]],
    &[COMMON, COMMON_DATA, &["tmojipal.bin"]],
    &[COMMON, COMMON_DATA, &["itemall.bin"]],
    &[COMMON, COMMON_DATA, &["type00.adt"]],
];

/// Checks every folder and critical file; the error names all missing ones.
pub fn validate(data: &Path) -> Result<(), String> {
    let mut missing = Vec::new();
    for entry in FOLDERS {
        if !resolve(data, entry).is_some_and(|path| path.is_dir()) {
            missing.push(format!("folder {}", describe(entry)));
        }
    }
    for entry in FILES {
        if !resolve(data, entry).is_some_and(|path| path.is_file()) {
            missing.push(format!("file {}", describe(entry)));
        }
    }
    if missing.is_empty() {
        println!("Game data check passed: {}", data.display());
        Ok(())
    } else {
        Err(format!(
            "game data in {} is incomplete; missing: {}",
            data.display(),
            missing.join(", ")
        ))
    }
}

fn describe(entry: Entry) -> String {
    entry
        .iter()
        .map(|names| names.join("|"))
        .collect::<Vec<_>>()
        .join("/")
}

/// Follows `entry` below `data`, each step matching any accepted name
/// without regard to case.
fn resolve(data: &Path, entry: Entry) -> Option<PathBuf> {
    let mut path = data.to_path_buf();
    for names in entry {
        path = names
            .iter()
            .find_map(|name| child_ignoring_case(&path, name))?;
    }
    Some(path)
}

fn child_ignoring_case(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.exists() {
        return Some(exact);
    }
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|file| file.to_str())
                .is_some_and(|file| file.eq_ignore_ascii_case(name))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("obh2-data-check-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: PathBuf) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }

    #[test]
    fn accepts_a_complete_tree_with_other_capitalization_and_folder_names() {
        let data = temp_dir("ok");
        std::fs::create_dir_all(data.join("COMMON/DOOR")).unwrap();
        std::fs::create_dir_all(data.join("Pl0/RDP")).unwrap();
        for file in ["ROOMCUT.BIN", "ITEMDATA.BIN", "ESPDAT1.BIN", "ESPDAT2.BIN"] {
            touch(data.join("COMMON/BIN").join(file));
        }
        touch(data.join("Pl0/pld/PL00.PLD"));
        for file in [
            "CORE00.ESP",
            "ST0_PL.TIM",
            "TIT_BG.ADT",
            "TMOJIPAL.BIN",
            "ITEMALL.BIN",
            "TYPE00.ADT",
        ] {
            touch(data.join("COMMON/DATP").join(file));
        }
        assert_eq!(validate(&data), Ok(()));
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn lists_every_missing_entry() {
        let data = temp_dir("missing");
        touch(data.join("Common/bin/roomcut.bin"));
        let error = validate(&data).unwrap_err();
        assert!(error.contains("folder Common/Door"));
        assert!(error.contains("folder Pl0/Rdt|RDP"));
        assert!(error.contains("file Pl0/PLD/PL00.PLD"));
        assert!(!error.contains("roomcut.bin"));
        std::fs::remove_dir_all(&data).unwrap();
    }
}
