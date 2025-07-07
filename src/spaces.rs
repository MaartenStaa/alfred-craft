use std::borrow::Cow;
use std::env;
use std::path::{Path, PathBuf};

use regex::Regex;

const POSSIBLE_BUNDLE_IDS: [&str; 2] = ["com.lukilabs.lukiapp", "com.lukilabs.lukiapp-setapp"];

#[derive(Debug)]
pub(crate) struct Space {
    pub(crate) path: PathBuf,
    pub(crate) space_id: String,
    pub(crate) primary: bool,
}

fn get_craft_data_root() -> Option<PathBuf> {
    let home_dir = env::home_dir()?;

    for id in POSSIBLE_BUNDLE_IDS {
        let mut data_root = home_dir.join("Library/Containers");
        data_root.push(id);
        data_root.push("Data/Library/Application Support");
        data_root.push(id);

        if data_root.exists() {
            return Some(data_root);
        }
    }

    None
}

fn build_filter_pattern_for_existing_realms(data_root: &Path) -> anyhow::Result<Regex> {
    // let realm_ids = data_root
    //     .read_dir()?
    //     .filter(|entry| {
    //         entry.map(|e| e.path()).map(|p| {
    //             p.is_file()
    //                 && match p.extension() {
    //                     Some(".realm") => true,
    //                     _ => false,
    //                 }
    //         })
    //     })
    //     .filter_map(|entry| {
    //         if entry.map(|e| e.path()).ok()?.is_file() {
    //             Some(entry.ok()?.file_name().to_string_lossy().into_owned())
    //         } else {
    //             None
    //         }
    //     })
    //     .collect::<anyhow::Result<Vec<_>>>();
    let mut space_ids = vec![];
    for entry in data_root.read_dir()? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("realm") {
                let file_name = path
                    .file_name()
                    .expect("A file with an extension should also have a filename")
                    .to_string_lossy();

                let Some(space_id) = realm_filename_to_space_id(file_name) else {
                    continue;
                };

                space_ids.push(space_id);
            }
        }
    }

    let space_ids = space_ids.join("|");

    Ok(Regex::new(&format!(r"(?:{space_ids})[^\.]*\.sqlite$"))?)
}

fn realm_filename_to_space_id(file_name: Cow<'_, str>) -> Option<String> {
    // Main Realm file is named in this way:
    // LukiMain_e95db95e-286c-e7c9-276e-c61b378d1e1c_2E3178A2-26CD-4991-BBCB-67F097040B59.realm
    //          ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
    //          ID of the main space
    //
    // Additional spaces are named like this:
    // LukiMain_e95db95e-286c-e7c9-276e-c61b378d1e1c||b3fccbd6-1e8e-a73f-16d5-9d14a9f17793_2E3178A2-26CD-4991-BBCB-67F097040B59.realm
    //                                                ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
    //                                                ID of secondary spaces
    //
    // With the provided string, this function selects ID or returns undefined.

    let mut parts = file_name.splitn(3, '_');
    if parts.clone().count() != 3 {
        return None;
    }

    parts
        .nth(1)
        .unwrap()
        .split("||")
        .last()
        .map(|s| s.to_owned())
}

pub(crate) fn get_spaces() -> anyhow::Result<Vec<Space>> {
    let Some(data_root) = get_craft_data_root() else {
        eprintln!("Could not find the Craft data root. Please ensure it is installed.");
        std::process::exit(1);
    };
    let index_databases_path = data_root.join("Search");

    let Ok(database_pattern) = build_filter_pattern_for_existing_realms(&data_root) else {
        eprintln!("Could not build a regex pattern for existing realms.");
        std::process::exit(1);
    };

    let space_id_regex = Regex::new(r"\w{8}-\w{4}-\w{4}-\w{4}-\w{12}")?;

    let mut spaces = vec![];
    for entry in index_databases_path.read_dir()? {
        let entry = entry?;
        let filename = entry.file_name();
        let filename = filename.to_string_lossy();

        if !database_pattern.is_match(&filename) {
            continue;
        }

        spaces.push(Space {
            primary: !filename.contains("||"),
            path: entry.path(),
            space_id: space_id_regex
                .find(&filename)
                .map(|id| id.as_str().to_owned())
                .unwrap_or_default(),
        });
    }

    Ok(spaces)
}
