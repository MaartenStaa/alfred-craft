mod block;
mod database;
mod spaces;

use std::io::stdout;

use database::Database;
use spaces::*;

use clap::{Arg, Parser, Subcommand};

use crate::block::Block;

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
    /// Search inside blocks.
    Search {
        /// Text to search for.
        terms: String,
    },
}

fn main() -> anyhow::Result<()> {
    let Args { command } = Args::parse();

    let result = match command {
        Command::Recent => recent(),
        Command::Search { terms } => search(terms),
    }?;

    dbg!(&result);

    alfred::json::write_items(stdout(), &result)?;

    Ok(())
}

fn recent() -> anyhow::Result<Vec<alfred::Item<'static>>> {
    todo!();
}

fn search(terms: String) -> anyhow::Result<Vec<alfred::Item<'static>>> {
    let spaces = match get_spaces() {
        Ok(spaces) => spaces,
        Err(e) => {
            eprintln!("Error retrieving spaces: {}", e);
            std::process::exit(1);
        }
    };

    let mut blocks = vec![];
    for space in spaces {
        dbg!(&space);
        let database = Database::open(&space)?;
        // let blocks = database.search_blocks(&terms)?;
        blocks.extend(database.search_blocks(&terms)?);
    }

    dbg!(&blocks);

    Ok(blocks.into_iter().map(Block::into_alfred_item).collect())
}
