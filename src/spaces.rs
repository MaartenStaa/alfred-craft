use alfred::ItemBuilder;
use anyhow::{anyhow, bail};
use std::borrow::Cow;
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;
use serde::Deserialize;

const POSSIBLE_BUNDLE_IDS: [&str; 2] = ["com.lukilabs.lukiapp", "com.lukilabs.lukiapp-setapp"];

#[derive(Debug)]
#[allow(unused)]
pub struct Space {
    pub path: PathBuf,
    pub space_id: String,
    pub primary: bool,
    pub details: SpaceDetails,
}

impl Space {
    pub fn as_alfred_item(&self, tab: Option<&str>) -> alfred::Item<'static> {
        match tab {
            Some(tab) => ItemBuilder::new(format!("Open {tab} in {}", self.details.name))
                .arg(format!(
                    "craftdocs://openspace?spaceId={}&tab={tab}",
                    self.space_id
                ))
                .uid(self.space_id.clone())
                .into_item(),
            None => ItemBuilder::new(self.details.name.to_owned())
                .arg(format!("craftdocs://openspace?spaceId={}", self.space_id))
                .uid(self.space_id.clone())
                .into_item(),
        }
    }
}

#[derive(Debug)]
struct CraftPaths {
    data_root: PathBuf,
    preferences_file: PathBuf,
}

#[derive(Debug, Deserialize)]
#[allow(unused)]
pub(crate) struct SpaceDetails {
    #[serde(rename = "userId")]
    pub user_id: String,
    #[serde(rename = "workspaceId")]
    pub workspace_id: String,
    #[serde(rename = "teamId")]
    pub team_id: String,
    #[serde(rename = "logoUrl")]
    pub logo_url: String,
    pub name: String,
}

fn get_craft_data_paths() -> Option<CraftPaths> {
    let home_dir = env::home_dir()?;

    for id in POSSIBLE_BUNDLE_IDS {
        let mut data_root = home_dir.join("Library/Containers");
        data_root.push(id);
        data_root.push("Data/Library");

        let mut preferences_file = data_root.clone();
        preferences_file.push("Preferences");
        preferences_file.push(format!("{id}.plist"));

        data_root.push("Application Support");
        data_root.push(id);

        if data_root.is_dir() && preferences_file.is_file() {
            return Some(CraftPaths {
                data_root,
                preferences_file,
            });
        }
    }

    None
}

fn build_filter_pattern_for_existing_realms(data_root: &Path) -> anyhow::Result<Regex> {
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
    let Some(CraftPaths {
        data_root,
        preferences_file,
    }) = get_craft_data_paths()
    else {
        bail!("Could not find the Craft data root. Please ensure it is installed.");
    };
    let index_databases_path = data_root.join("Search");

    let Ok(database_pattern) = build_filter_pattern_for_existing_realms(&data_root) else {
        eprintln!("Could not build a regex pattern for existing realms.");
        std::process::exit(1);
    };

    let mut space_details = HashMap::new();
    for details in get_spaces_details(&preferences_file)? {
        space_details.insert(details.workspace_id.clone(), details);
    }

    let space_id_regex = Regex::new(r"\w{8}-\w{4}-\w{4}-\w{4}-\w{12}")?;

    let mut spaces = vec![];
    for entry in index_databases_path.read_dir()? {
        let entry = entry?;
        let filename = entry.file_name();
        let filename = filename.to_string_lossy();

        if !database_pattern.is_match(&filename) {
            continue;
        }

        let space_id = space_id_regex
            .find_iter(&filename)
            .last()
            .map(|id| id.as_str().to_owned())
            .unwrap_or_default();
        spaces.push(Space {
            primary: !filename.contains("||"),
            path: entry.path(),
            details: space_details
                .remove(&space_id)
                .ok_or(anyhow!("failed to find details for space {space_id}"))?,
            space_id,
        });
    }

    Ok(spaces)
}

pub(crate) fn get_spaces_details(preferences_file: &Path) -> anyhow::Result<Vec<SpaceDetails>> {
    let num_spaces = Command::new("plutil")
        .args([
            "-extract",
            "WorkspaceInformationManager_InfoListKey",
            "raw",
            "-n",
        ])
        .arg(preferences_file)
        .output()?;
    let num_spaces: usize = String::from_utf8_lossy(&num_spaces.stdout).parse()?;

    let mut details = Vec::with_capacity(num_spaces);
    for i in 0..num_spaces {
        let space_json = Command::new("plutil")
            .args([
                "-extract",
                &format!("WorkspaceInformationManager_InfoListKey.{i}"),
                "raw",
                "-n",
            ])
            .arg(preferences_file)
            .output()?;
        let space_json = String::from_utf8_lossy(&space_json.stdout);

        details.push(serde_json::from_str::<SpaceDetails>(&space_json)?);
    }

    Ok(details)
}
