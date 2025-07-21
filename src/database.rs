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

use rusqlite::{params, params_from_iter};

use crate::{block::Block, page::Page, spaces::Space};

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
pub struct Database {
    pub(crate) space: Arc<Space>,
    pub(crate) pool: Pool<SqliteConnectionManager>,
    pub(crate) document_names: HashMap<String, String>,
}

impl Database {
    #[instrument]
    pub fn open(space: Arc<Space>) -> anyhow::Result<Self> {
        let manager = SqliteConnectionManager::file(&space.path);
        let pool = Pool::builder().max_size(5).build(manager)?;
        let document_names = Self::load_documents(&pool)?;

        Ok(Self {
            pool,
            space,
            document_names,
        })
    }

    fn load_documents(
        pool: &Pool<SqliteConnectionManager>,
    ) -> anyhow::Result<HashMap<String, String>> {
        let connection = pool.get()?;
        let mut statement = connection
            .prepare("SELECT documentId, content FROM BlockSearch WHERE entityType = 'document'")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>("documentId")?,
                row.get::<_, String>("content")?,
            ))
        })?;

        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn get_connection<'a>(&'a self) -> anyhow::Result<DatabaseConnection<'a>> {
        let connection = self.pool.get()?;

        Ok(DatabaseConnection {
            connection,
            space: Arc::clone(&self.space),
            document_names: &self.document_names,
        })
    }
}

#[derive(Debug)]
pub struct DatabaseConnection<'a> {
    pub(crate) connection: PooledConnection<SqliteConnectionManager>,
    pub(crate) space: Arc<Space>,
    pub(crate) document_names: &'a HashMap<String, String>,
}

impl DatabaseConnection<'_> {
    #[instrument]
    pub fn search_blocks(&self, terms: Option<&str>) -> anyhow::Result<Vec<Block<String>>> {
        let (sql, params) = match terms {
            Some(terms) => (
                SEARCH_QUERY,
                vec![self.get_match_query(terms), LIMIT.to_string()],
            ),
            None => (SEARCH_QUERY_ON_EMPTY_PARAMS, vec![LIMIT.to_string()]),
        };

        debug!("SQL: {sql:#?}");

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

        blocks
            .into_iter()
            .filter_map(|block| {
                let document_name = self.document_names.get(&block.document_id)?;

                Some(Ok(block.with_name(document_name.clone())))
            })
            .collect()
    }

    #[instrument]
    pub fn get_pages<'a>(&'a self) -> anyhow::Result<Vec<Page<'a>>> {
        Ok(self
            .connection
            .prepare(SEARCH_QUERY_DOCUMENTS_ON_EMPTY_PARAMS)?
            .query_map(params![LIMIT], |row| Page::from_row(row, &self.space))?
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
