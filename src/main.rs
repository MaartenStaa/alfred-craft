mod block;
mod page;
use alfred::{Item, ItemBuilder};
use anyhow::Result;
use tracing::instrument;
mod database;
mod spaces;
mod task;

use std::io::stdout;

use database::Database;
use spaces::*;

use clap::{Parser, Subcommand};
use tracing_chrome::ChromeLayerBuilder;
use tracing_subscriber::prelude::*;

use crate::{block::Block, page::Page, task::TaskInput};

#[derive(Debug, Parser)]
#[command(about = "Integrates with Craft docs, for use in Alfred.")]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List recently used pages.
    Recent,
    /// Navigate to a page or area.
    Navigate,
    /// Go to daily notes.
    Daily {
        /// An optional date in the format YYYY-MM-DD, or a filter for the default
        /// today/yesterday/tomorrow.
        date: Option<String>,
    },
    /// Search inside blocks.
    Search {
        /// Text to search for.
        terms: String,
    },
    /// Navigate to a specific space.
    Space,
    /// Create a new task.
    Task { query: String },
}

fn main() -> Result<()> {
    #[cfg(debug_assertions)]
    let _guard = {
        let (chrome_layer, _guard) = ChromeLayerBuilder::new().build();
        tracing_subscriber::registry().with(chrome_layer).init();
        _guard
    };

    let Args { command } = Args::parse();

    let result = match command {
        Command::Recent => recent(),
        Command::Navigate => navigate(),
        Command::Daily { date } => daily(date),
        Command::Search { terms } => search(terms),
        Command::Space => spaces(),
        Command::Task { query: input } => task(input),
    }?;

    dbg!(&result);

    alfred::json::write_items(stdout(), &result)?;

    Ok(())
}

#[instrument]
fn recent() -> Result<Vec<Item<'static>>> {
    todo!();
}

#[instrument]
fn navigate() -> Result<Vec<Item<'static>>> {
    let spaces = get_spaces()?;
    let mut result = vec![];
    for space in &spaces {
        let database = Database::open(space)?;
        result.extend(
            database
                .get_pages()?
                .into_iter()
                .map(Page::into_alfred_item),
        );
    }

    Ok(result)
}

#[instrument]
fn daily(date: Option<String>) -> Result<Vec<Item<'static>>> {
    let spaces = get_spaces()?;

    let date_regex = regex::Regex::new(r"^\d{4}-\d{2}-\d{2}$")?;
    let mut queries = vec![];
    let default_queries = ["today", "yesterday", "tomorrow"];
    match date.as_deref() {
        Some(date) if date_regex.is_match(date) => {
            queries.push(date);
        }
        Some(filter) => {
            for q in &default_queries {
                if q.contains(filter) {
                    queries.push(q);
                }
            }

            if queries.is_empty() {
                // If no default matches, just add all defaults
                queries.extend(&default_queries);
            }
        }
        _ => {
            // Default to today, yesterday, and tomorrow
            queries.extend(&default_queries);
        }
    }

    let mut items = vec![];
    for space in spaces {
        for date in &queries {
            items.push(
                ItemBuilder::new(format!("Daily note for {date}"))
                    .subtitle(format!(
                        "Open daily note for {date} in {}",
                        space.details.name
                    ))
                    .arg(format!(
                        "craftdocs://openByQuery?query={}&spaceId={}",
                        date, space.space_id
                    ))
                    .uid(format!("daily-note-{}-{}", space.space_id, date))
                    .into_item(),
            );
        }
    }

    Ok(items)
}

#[instrument]
fn search(terms: String) -> Result<Vec<Item<'static>>> {
    let spaces = match get_spaces() {
        Ok(spaces) => spaces,
        Err(e) => {
            eprintln!("Error retrieving spaces: {}", e);
            std::process::exit(1);
        }
    };

    let mut blocks = vec![];
    for space in &spaces {
        let database = Database::open(space)?;
        blocks.extend(database.search_blocks(&terms)?);
    }

    dbg!(&blocks);

    Ok(blocks.into_iter().map(Block::into_alfred_item).collect())
}

#[instrument]
fn spaces() -> Result<Vec<Item<'static>>> {
    let spaces = get_spaces()?;
    let tabs = ["calendar", "search", "documents"];

    Ok(spaces
        .into_iter()
        .flat_map(|space| {
            std::iter::once(space.as_alfred_item(None))
                .chain(tabs.iter().map(move |tab| space.as_alfred_item(Some(tab))))
        })
        .collect())
}

#[instrument]
fn task(input: String) -> Result<Vec<Item<'static>>> {
    let task_input = TaskInput::from_input(input);

    Ok(get_spaces()?
        .into_iter()
        .map(|space| task_input.as_alfred_item(space))
        .collect())
}
