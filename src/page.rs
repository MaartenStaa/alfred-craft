use alfred::{Item, ItemBuilder};
use rusqlite::{Error, Row};
use tracing::instrument;

use crate::spaces::Space;

#[derive(Debug)]
pub struct Page<'a> {
    pub block_id: String,
    pub name: String,
    pub space: &'a Space,
}

impl<'a> Page<'a> {
    #[instrument]
    pub(crate) fn from_row(row: &'_ Row, space: &'a Space) -> Result<Self, Error> {
        Ok(Self {
            block_id: row.get::<_, String>("id")?,
            name: row.get::<_, String>("content")?,
            space,
        })
    }

    #[instrument]
    pub fn into_alfred_item(self) -> Item<'static> {
        ItemBuilder::new(self.name)
            .arg(format!(
                "craftdocs://open?spaceId={}&blockId={}",
                self.space.space_id, self.block_id
            ))
            .subtitle(format!("Open page in {}", self.space.details.name))
            .uid(self.block_id)
            .into_item()
    }
}
