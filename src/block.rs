use std::sync::Arc;

use alfred::ItemBuilder;
use rusqlite::{Error, Row};
use tracing::instrument;

use crate::spaces::Space;

#[derive(Debug)]
pub struct Block<T> {
    pub id: String,
    pub space: Arc<Space>,
    pub content: String,
    pub type_: String,
    pub entity_type: String,
    pub document_id: String,
    pub document_name: T,
    pub breadcrumbs: Option<Vec<String>>,
}

impl Block<()> {
    #[instrument]
    pub(crate) fn from_row(row: &'_ Row, space: Arc<Space>) -> Result<Self, Error> {
        tracing::debug!("row: {row:#?}");

        Ok(Self {
            id: row.get::<_, String>("id")?,
            content: row.get::<_, String>("content")?,
            type_: row.get::<_, String>("type")?,
            entity_type: row.get::<_, String>("entityType")?,
            document_id: row.get::<_, String>("documentID")?,
            space,
            // requires a separate query
            document_name: (),
            breadcrumbs: None,
        })
    }

    #[instrument]
    pub(crate) fn with_name(self, document_name: String) -> Block<String> {
        Block {
            id: self.id,
            space: self.space,
            content: self.content,
            type_: self.type_,
            entity_type: self.entity_type,
            document_id: self.document_id,
            document_name,
            breadcrumbs: self.breadcrumbs,
        }
    }
}

impl Block<String> {
    #[instrument]
    pub fn into_alfred_item(self) -> alfred::Item<'static> {
        let mut breadcrumbs = vec![self.space.details.name.as_str()];
        if let Some(path) = &self.breadcrumbs {
            breadcrumbs.extend(path.iter().map(|s| s.as_str()));
        }

        ItemBuilder::new(self.content)
            .subtitle(breadcrumbs.join(" / "))
            .arg(format!(
                "craftdocs://open?spaceId={}&blockId={}",
                self.space.space_id, self.id
            ))
            .uid(self.id)
            .into_item()
    }

    pub(crate) fn set_breadcrumbs(&mut self, breadcrumbs: Vec<String>) {
        self.breadcrumbs = Some(breadcrumbs);
    }
}
