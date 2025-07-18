use anyhow::anyhow;
use log::debug;
use r2d2::{Pool, PooledConnection};
use r2d2_sqlite::SqliteConnectionManager;
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tracing::instrument;

use rusqlite::params_from_iter;

use crate::{Space, block::Block, page::Page};

const SEARCH_QUERY: &str = "
SELECT id, content, type, entityType, documentId
FROM BlockSearch(?)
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

#[derive(Debug, Clone)]
pub(crate) struct Database {
    pub(crate) space: Arc<Space>,
    pub(crate) pool: Pool<SqliteConnectionManager>,
}

impl Database {
    #[instrument]
    pub(crate) fn open(space: Arc<Space>) -> anyhow::Result<Self> {
        let manager = SqliteConnectionManager::file(&space.path);
        let pool = Pool::builder().max_size(5).build(manager)?;

        Ok(Self { pool, space })
    }

    pub(crate) fn get_connection(&self) -> anyhow::Result<DatabaseConnection> {
        let connection = self.pool.get()?;

        Ok(DatabaseConnection {
            connection,
            space: Arc::clone(&self.space),
        })
    }
}

#[derive(Debug)]
pub(crate) struct DatabaseConnection {
    pub(crate) connection: PooledConnection<SqliteConnectionManager>,
    pub(crate) space: Arc<Space>,
}

impl DatabaseConnection {
    #[instrument]
    pub(crate) fn search_blocks(&self, terms: &str) -> anyhow::Result<Vec<Block<String>>> {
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

        let params = vec![
            (self.get_match_query(terms)),
            (LIMIT.to_string()),
        ];

        let mut statement = self.connection.prepare(sql)?;

        let blocks = statement
            .query_map(params_from_iter(params.into_iter()), |row| {
                Block::from_row(row, Arc::clone(&self.space))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        self.fill_blocks_document_names(blocks)
    }

    #[instrument]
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

    #[instrument]
    pub fn get_pages(&self) -> anyhow::Result<Vec<Page>> {
        let sql = "select id, content from BlockSearch where entityType = 'document'";

        Ok(self
            .connection
            .prepare(sql)?
            .query_map((), |row| Page::from_row(row, &self.space))?
            .collect::<Result<Vec<_>, _>>()?)
    }

    #[instrument]
    fn get_match_query(&self, query: &str) -> String {
        let split_terms: Vec<_> = Regex::new(r#""([^"]+)"|(\w+)"#)
            .unwrap()
            .captures_iter(query)
            .map(|cap| {
                cap.get(1)
                    .or_else(|| cap.get(2))
                    .unwrap()
                    .as_str()
                    .to_string()
            })
            .collect();
        let quoted_terms: Vec<_> = split_terms
            .into_iter()
            .map(|term| format!("\"{}\"", term))
            .collect();

        let mut match_phrases = vec![
            quoted_terms.join(" "),
            format!("{}*", quoted_terms.join(" ")),
        ];
        if quoted_terms.len() > 1 {
            match_phrases.push(quoted_terms.join("* ") + "*");
        }

        format!(
            "{{content exactMatchContent}} : ({})",
            match_phrases.join(" OR ")
        )
    }
}
