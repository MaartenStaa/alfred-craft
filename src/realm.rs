use std::{
    collections::{HashMap, hash_map::Entry},
    sync::Arc,
};

use anyhow::Context;
use realm_db_reader::{Backlink, Group, Table, realm_model};
use tracing::{instrument, warn};

use crate::{block::Block, page::Page};

#[derive(Debug, Clone)]
struct BlockModel {
    content: String,
    document_id: String,
    backlinks: Vec<Backlink>,
}

realm_model!(BlockModel => content, document_id = "documentId"; backlinks);

#[derive(Debug, Clone)]
struct DocumentModel {
    id: String,
    backlinks: Vec<Backlink>,
}

realm_model!(DocumentModel => id; backlinks);

#[derive(Debug, Clone)]
struct FolderModel {
    id: String,
    name: String,
    parent_folder_id: Option<String>,
}

realm_model!(FolderModel => id, name, parent_folder_id = "parentFolderId");

const BLOCK_TABLE_NAME: &str = "class_BlockDataModel";
const DOCUMENT_TABLE_NAME: &str = "class_DocumentDataModel";
const FOLDER_TABLE_NAME: &str = "class_FolderDataModel";

#[instrument(skip(group))]
pub fn attach_breadcrumbs_to_blocks(
    group: &Group,
    blocks: &mut [Block<String>],
) -> anyhow::Result<()> {
    let blocks_table = group.get_table_by_name(BLOCK_TABLE_NAME)?;
    let documents_table = group.get_table_by_name(DOCUMENT_TABLE_NAME)?;
    let folders_table = group.get_table_by_name(FOLDER_TABLE_NAME)?;

    let mut blocks_cache = HashMap::new();
    let mut documents_cache = HashMap::new();
    let mut folders_cache = HashMap::new();

    for block in blocks {
        block.set_breadcrumbs(get_folder_breadcrumbs(
            &blocks_table,
            &documents_table,
            &folders_table,
            &mut blocks_cache,
            &mut documents_cache,
            &mut folders_cache,
            &block.id,
        )?);
    }

    Ok(())
}

#[instrument(skip(group))]
pub fn attach_breadcrumbs_to_pages(group: &Group, pages: &mut [Page]) -> anyhow::Result<()> {
    let blocks_table = group.get_table_by_name(BLOCK_TABLE_NAME)?;
    let documents_table = group.get_table_by_name(DOCUMENT_TABLE_NAME)?;
    let folders_table = group.get_table_by_name(FOLDER_TABLE_NAME)?;

    let mut blocks_cache = HashMap::new();
    let mut documents_cache = HashMap::new();
    let mut folders_cache = HashMap::new();

    for page in pages {
        page.set_breadcrumbs(get_folder_breadcrumbs(
            &blocks_table,
            &documents_table,
            &folders_table,
            &mut blocks_cache,
            &mut documents_cache,
            &mut folders_cache,
            &page.block_id,
        )?);
    }

    Ok(())
}

#[instrument(skip(
    blocks_table,
    documents_table,
    folders_table,
    blocks_cache,
    documents_cache,
    folders_cache
))]
fn get_folder_breadcrumbs(
    blocks_table: &Table,
    documents_table: &Table,
    folders_table: &Table,
    blocks_cache: &mut HashMap<BlockKey, Arc<BlockModel>>,
    documents_cache: &mut HashMap<String, Arc<DocumentModel>>,
    folders_cache: &mut HashMap<String, Arc<FolderModel>>,
    block_id: &str,
) -> anyhow::Result<Vec<String>> {
    let mut breadcrumbs = vec![];

    let Some(block) = get_block(
        BlockKey::Id(block_id.to_string()),
        blocks_table,
        blocks_cache,
    )?
    else {
        warn!("Block with ID {} not found", block_id);
        return Ok(breadcrumbs);
    };
    let document_id =
        get_blocks_breadcrumbs_recursive(blocks_table, blocks_cache, block, &mut breadcrumbs)?;

    let Some(document) = get_document(&document_id, documents_table, documents_cache)? else {
        warn!("Document with ID {document_id} not found");
        return Ok(breadcrumbs);
    };

    let Some(folder_for_document) = get_document_folder(&document, folders_table, folders_cache)?
    else {
        warn!("Could not find folder for document {document:?}");
        return Ok(breadcrumbs);
    };
    get_folder_breadcrumbs_recursive(
        folder_for_document.clone(),
        folders_table,
        folders_cache,
        &mut breadcrumbs,
    )?;

    // We backtracked through the folder hierarchy to get the breadcrumbs,
    // so reverse the order to get the correct path.
    breadcrumbs.reverse();

    Ok(breadcrumbs)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum BlockKey {
    Id(String),
    RowNumber(usize),
}

#[instrument(skip(blocks_table, blocks_cache,))]
fn get_block(
    block_key: BlockKey,
    blocks_table: &Table,
    blocks_cache: &mut HashMap<BlockKey, Arc<BlockModel>>,
) -> anyhow::Result<Option<Arc<BlockModel>>> {
    if let Entry::Vacant(e) = blocks_cache.entry(block_key.clone()) {
        let row = match &block_key {
            BlockKey::Id(id) => {
                let Some(row) =
                    blocks_table.find_row_from_indexed_column("id", &id.as_str().into())?
                else {
                    warn!("Block with ID {block_key:?} not found");
                    return Ok(None);
                };

                row
            }
            BlockKey::RowNumber(row_number) => blocks_table.get_row(*row_number)?,
        };

        let block: BlockModel = row.try_into()?;
        let block = Arc::new(block);
        e.insert(Arc::clone(&block));

        return Ok(Some(block));
    }

    Ok(blocks_cache.get(&block_key).cloned())
}

#[instrument(skip(blocks_table, blocks_cache))]
fn get_blocks_breadcrumbs_recursive(
    blocks_table: &Table,
    blocks_cache: &mut HashMap<BlockKey, Arc<BlockModel>>,
    block: Arc<BlockModel>,
    breadcrumbs: &mut Vec<String>,
) -> anyhow::Result<String> {
    // Blocks have backlinks to their parent block. Climb up the tree to the root.
    let Some(next_block_link) =
        find_backlink(blocks_table.get_table_number(), block.backlinks.iter())
    else {
        return Ok(block.document_id.to_string());
    };

    let next_block_row_number = *next_block_link.row_numbers.first().unwrap();
    // let next_block_row = blocks_table.get_row(next_block_row_number)?;
    let Some(next_block) = get_block(
        BlockKey::RowNumber(next_block_row_number),
        blocks_table,
        blocks_cache,
    )?
    else {
        warn!("Block with row number {next_block_row_number} not found");
        return Ok(block.document_id.to_string());
    };
    // let next_block: BlockModel = next_block_row.unwrap_or_clone().try_into()?;

    breadcrumbs.push(next_block.content.clone());

    get_blocks_breadcrumbs_recursive(blocks_table, blocks_cache, next_block, breadcrumbs)
}

#[instrument(skip(documents_table, documents_cache,))]
fn get_document(
    document_id: &str,
    documents_table: &Table,
    documents_cache: &mut HashMap<String, Arc<DocumentModel>>,
) -> anyhow::Result<Option<Arc<DocumentModel>>> {
    if !documents_cache.contains_key(document_id) {
        let Some(row) = documents_table.find_row_from_indexed_column("id", &document_id.into())?
        else {
            warn!("Block with ID {document_id} not found");
            return Ok(None);
        };

        documents_cache.insert(document_id.to_string(), Arc::new(row.try_into()?));
    }

    Ok(documents_cache.get(document_id).cloned())
}

#[instrument(skip(folders_table, folders_cache))]
fn get_document_folder(
    document: &DocumentModel,
    folders_table: &Table,
    folders_cache: &mut HashMap<String, Arc<FolderModel>>,
) -> anyhow::Result<Option<Arc<FolderModel>>> {
    let Some(folder_backlink) =
        find_backlink(folders_table.get_table_number(), document.backlinks.iter())
    else {
        warn!("No folder backlink found for document {}", document.id);
        return Ok(None);
    };

    let folder_row_number = *folder_backlink.row_numbers.first().unwrap();
    let folder_row = folders_table.get_row(folder_row_number)?;
    let folder: FolderModel = folder_row.try_into()?;
    let folder_id = folder.id.clone();

    if !folders_cache.contains_key(&folder.id) {
        folders_cache.insert(folder.id.clone(), Arc::new(folder));
    }

    Ok(folders_cache.get(&folder_id).cloned())
}

#[instrument(skip(folders_table, folders_cache))]
fn get_folder_breadcrumbs_recursive(
    folder: Arc<FolderModel>,
    folders_table: &Table,
    folders_cache: &mut HashMap<String, Arc<FolderModel>>,
    breadcrumbs: &mut Vec<String>,
) -> anyhow::Result<()> {
    breadcrumbs.push(folder.name.clone());

    match folder.parent_folder_id.as_ref() {
        Some(parent_folder_id) if !parent_folder_id.is_empty() => {
            let parent_folder_id = parent_folder_id.clone();
            let Some(parent_folder) = get_folder(&parent_folder_id, folders_table, folders_cache)
                .with_context(|| "while loading parent folder")?
            else {
                return Ok(());
            };

            get_folder_breadcrumbs_recursive(
                parent_folder,
                folders_table,
                folders_cache,
                breadcrumbs,
            )?;
        }
        _ => {}
    }

    Ok(())
}

#[instrument(skip(folders_table, folders_cache))]
fn get_folder(
    folder_id: &str,
    folders_table: &Table,
    folders_cache: &mut HashMap<String, Arc<FolderModel>>,
) -> anyhow::Result<Option<Arc<FolderModel>>> {
    if !folders_cache.contains_key(folder_id) {
        let Some(row) = folders_table.find_row_from_indexed_column("id", &folder_id.into())? else {
            warn!("Folder with ID {folder_id} not found");
            return Ok(None);
        };

        folders_cache.insert(folder_id.to_string(), Arc::new(row.try_into()?));
    }

    Ok(folders_cache.get(folder_id).cloned())
}

/// Find the first backlink that is related to the target table number.
fn find_backlink<'a>(
    table_number: usize,
    mut backlinks: impl Iterator<Item = &'a Backlink>,
) -> Option<&'a Backlink> {
    backlinks.find(|b| b.origin_table_number == table_number)
}
