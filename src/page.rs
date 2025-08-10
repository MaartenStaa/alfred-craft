use alfred::{Item, ItemBuilder};
use rusqlite::{Error, Row};
use tracing::instrument;

use crate::spaces::Space;

#[derive(Debug)]
pub struct Page<'a> {
    pub block_id: String,
    pub name: String,
    pub space: &'a Space,
    pub breadcrumbs: Option<Vec<String>>,
}

impl<'a> Page<'a> {
    #[instrument]
    pub(crate) fn from_row(row: &'_ Row, space: &'a Space) -> Result<Self, Error> {
        Ok(Self {
            block_id: row.get::<_, String>("id")?,
            name: row.get::<_, String>("content")?,
            space,
            breadcrumbs: None,
        })
    }

    #[instrument]
    pub fn into_alfred_item(self) -> Item<'static> {
        let mut breadcrumbs = vec![self.space.details.name.as_str()];
        if let Some(b) = &self.breadcrumbs {
            breadcrumbs.extend(b.iter().map(|s| s.as_str()));
        }

        ItemBuilder::new(self.name)
            .arg(format!(
                "craftdocs://open?spaceId={}&blockId={}",
                self.space.space_id, self.block_id
            ))
            .subtitle(breadcrumbs.join(" / "))
            .uid(self.block_id)
            .into_item()
    }

    pub(crate) fn set_breadcrumbs(&mut self, breadcrumbs: Vec<String>) {
        self.breadcrumbs = Some(breadcrumbs);
    }
}
