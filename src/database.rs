use anyhow::anyhow;
use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params, params_from_iter};

use crate::{Space, block::Block};

const SEARCH_QUERY_A: &str = "
SELECT id, content, type, entityType, documentId
FROM BlockSearch({content exactMatchContent} : (";
const SEARCH_QUERY_B: &str = "))
ORDER BY rank + customRank
LIMIT ?
";

const SEARCH_QUERY: &str = "
SELECT id, content, type, entityType, documentId
FROM BlockSearch
WHERE content MATCH (?)
ORDER BY rank + customRank
LIMIT ?
";

const SEARCH_QUERY_ON_EMPTY_PARAMS: &str = "
SELECT id, content, type, entityType, documentId
FROM BlockSearch
ORDER BY customRank
LIMIT :limit
";

const SEARCH_QUERY_DOCUMENTS_ON_EMPTY_PARAMS: &str = "
SELECT id, content, type, entityType, documentId
FROM BlockSearch
WHERE entityType = 'document'
ORDER BY customRank
LIMIT ?
";

const LIMIT: &str = "40";

pub(crate) struct Database {
    pub(crate) space_id: String,
    pub(crate) connection: Connection,
}

impl Database {
    pub(crate) fn open(space: &Space) -> anyhow::Result<Self> {
        Ok(Self {
            space_id: space.space_id.clone(),
            connection: Connection::open(&space.path)?,
        })
    }

    pub(crate) fn search_blocks(&self, terms: Option<&str>) -> anyhow::Result<Vec<Block<String>>> {
        let mut params = vec![];
        let mut statement = match terms {
            Some(terms) if !terms.trim().is_empty() => {
                // let terms = terms
                //     .split_whitespace()
                //     .map(|term| term.trim())
                //     .collect::<Vec<_>>();
                // let mut phrases = vec![terms.join(" "), format!("{}*", terms.join(" "))];
                // if terms.len() > 1 {
                //     phrases.push(terms.join("* ") + "*");
                // }
                //
                // let placeholders: String = terms.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
                // let sql = format!("{SEARCH_QUERY_A}{placeholders}{SEARCH_QUERY_B}");
                let sql = SEARCH_QUERY;

                eprintln!("SQL: {sql:#?}");

                // params.append(&mut phrases);
                params.push(format!("{terms}*"));
                params.push(LIMIT.to_string());

                self.connection.prepare(&sql)?
            }
            _ => {
                params.push(LIMIT.to_string());

                self.connection
                    .prepare(SEARCH_QUERY_DOCUMENTS_ON_EMPTY_PARAMS)?
            }
        };

        let blocks = statement
            .query_map(params_from_iter(params.into_iter()), |row| {
                Block::from_row(row, self.space_id.clone())
            })?
            .collect::<Result<Vec<_>, _>>()?;

        self.fill_blocks_document_names(blocks)
    }

    fn fill_blocks_document_names(
        &self,
        blocks: Vec<Block<()>>,
    ) -> anyhow::Result<Vec<Block<String>>> {
        if blocks.is_empty() {
            return Ok(vec![]);
        }

        let unique_document_ids: Vec<_> = blocks
            .iter()
            .map(|block| block.document_id.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let placeholders: String = unique_document_ids
            .iter()
            .map(|_| "?")
            .collect::<Vec<_>>()
            .join(", ");

        let sql = format!(
            "select documentId, content from BlockSearch where entityType = 'document' and documentId in ({placeholders})"
        );

        let mut stmt = self.connection.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(unique_document_ids.iter()))?;
        let mut document_names = HashMap::new();

        while let Some(row) = rows.next()? {
            document_names.insert(
                row.get::<_, String>("documentId")?,
                row.get::<_, String>("content")?,
            );
        }

        blocks
            .into_iter()
            .map(|block| -> anyhow::Result<Block<String>> {
                let document_name = document_names
                    .get(&block.document_id)
                    .ok_or(anyhow!("invalid document id"))?;

                Ok(block.with_name(document_name.clone()))
            })
            .collect::<anyhow::Result<_>>()
    }
}
