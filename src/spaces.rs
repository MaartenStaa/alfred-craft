use alfred::ItemBuilder;
use anyhow::{Result, anyhow, bail};
use plist::Value;
use realm_db_reader::{Group, Realm};
use std::borrow::Cow;
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use tracing::instrument;

use regex::Regex;
use serde::Deserialize;

const POSSIBLE_BUNDLE_IDS: [&str; 2] = ["com.lukilabs.lukiapp", "com.lukilabs.lukiapp-setapp"];

#[derive(Debug, Clone)]
pub struct Space {
    pub database_path: PathBuf,
    pub realm_path: PathBuf,
    pub space_id: String,
    pub primary: bool,
    pub details: SpaceDetails,
}

impl Space {
    #[instrument]
    pub fn get_realm(&self) -> Result<Group> {
        let realm = Realm::open(&self.realm_path)?;
        realm.into_group()
    }

    #[instrument]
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

#[derive(Debug, Deserialize, Clone)]
pub struct SpaceDetails {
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

#[instrument]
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

#[instrument]
fn build_filter_pattern_for_existing_realms(
    data_root: &Path,
) -> Result<(Regex, HashMap<String, PathBuf>)> {
    let mut space_ids = vec![];
    let mut space_realms = HashMap::new();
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

                space_ids.push(space_id.clone());
                space_realms.insert(space_id, path);
            }
        }
    }

    let space_ids = space_ids.join("|");

    Ok((
        Regex::new(&format!(r"(?:{space_ids})[^\.]*\.sqlite$"))?,
        space_realms,
    ))
}

#[instrument]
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

#[instrument]
pub fn get_spaces() -> Result<Vec<Space>> {
    let Some(CraftPaths {
        data_root,
        preferences_file,
    }) = get_craft_data_paths()
    else {
        bail!("Could not find the Craft data root. Please ensure it is installed.");
    };
    let index_databases_path = data_root.join("Search");

    let Ok((database_pattern, mut space_realms)) =
        build_filter_pattern_for_existing_realms(&data_root)
    else {
        tracing::error!("Could not build a regex pattern for existing realms.");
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
            database_path: entry.path(),
            realm_path: space_realms
                .remove(&space_id)
                .ok_or_else(|| anyhow!("failed to find realm path for space {space_id}"))?,
            details: space_details
                .remove(&space_id)
                .ok_or(anyhow!("failed to find details for space {space_id}"))?,
            space_id,
        });
    }

    Ok(spaces)
}

#[instrument]
pub(crate) fn get_spaces_details(preferences_file: &Path) -> Result<Vec<SpaceDetails>> {
    Value::from_file(preferences_file)?
        .as_dictionary()
        .ok_or(anyhow!("failed to parse plist as dictionary"))?
        .get("WorkspaceInformationManager_InfoListKey")
        .ok_or(anyhow!(
            "failed to find WorkspaceInformationManager_InfoListKey in plist"
        ))?
        .as_array()
        .ok_or(anyhow!(
            "failed to parse WorkspaceInformationManager_InfoListKey as array"
        ))?
        .iter()
        .map(|value| {
            serde_json::from_str::<SpaceDetails>(value.as_string().unwrap())
                .map_err(|e| anyhow!("failed to parse space details: {e}"))
        })
        .collect::<Result<Vec<_>, _>>()
}
