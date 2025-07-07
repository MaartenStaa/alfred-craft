use alfred::{ItemBuilder, ItemType};
use rusqlite::{Error, Row};

#[derive(Debug)]
pub(crate) struct Block<T> {
    pub(crate) id: String,
    pub(crate) space_id: String,
    pub(crate) content: String,
    pub(crate) type_: String,
    pub(crate) entity_type: String,
    pub(crate) document_id: String,
    pub(crate) document_name: T,
}

impl Block<()> {
    pub(crate) fn from_row(row: &Row, space_id: String) -> Result<Self, Error> {
        Ok(Self {
            id: row.get::<_, String>("id")?,
            content: row.get::<_, String>("content")?,
            type_: row.get::<_, String>("type")?,
            entity_type: row.get::<_, String>("entityType")?,
            document_id: row.get::<_, String>("documentID")?,
            space_id,
            // requires a separate query
            document_name: (),
        })
    }

    pub(crate) fn with_name(self, document_name: String) -> Block<String> {
        Block {
            id: self.id,
            space_id: self.space_id,
            content: self.content,
            type_: self.type_,
            entity_type: self.entity_type,
            document_id: self.document_id,
            document_name,
        }
    }
}

impl Block<String> {
    pub(crate) fn into_alfred_item(self) -> alfred::Item<'static> {
        ItemBuilder::new(self.content)
            .subtitle(format!("{} ⏺ {}", self.entity_type, self.document_name))
            .arg(format!(
                "craftdocs://open?spaceId={}&blockId={}",
                self.space_id, self.id
            ))
            .type_(if self.entity_type == "document" {
                ItemType::FileSkipCheck
            } else {
                ItemType::Default
            })
            .uid(self.id)
            .into_item()
    }
}
