use std::any::Any;
use std::io::stdout;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Arc;

use alfred::{Item, ItemBuilder};
use anyhow::Result;
use chrono::Local;
use clap::{Parser, Subcommand};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch::{self, Receiver, Sender};
use tokio::time::{Duration, Instant};
use tokio::{fs, io};
use tracing::instrument;
use tracing::level_filters::LevelFilter;
#[cfg(debug_assertions)]
use tracing_chrome::ChromeLayerBuilder;
use tracing_subscriber::{EnvFilter, Registry, fmt, prelude::*};

use alfred_craft::block::Block;
use alfred_craft::database::Database;
use alfred_craft::dates::extract_dates;
use alfred_craft::page::Page;
use alfred_craft::spaces::*;
use alfred_craft::task::TaskInput;

#[derive(Debug, Parser)]
#[command(about = "Integrates with Craft docs, for use in Alfred.")]
struct Args {
    /// Run a command directly, rather than running in socket mode.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Parser)]
struct SocketArgs {
    /// Run a command directly, rather than running in socket mode.
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List recently used pages.
    Recent,
    /// Navigate to a page or area.
    Navigate {
        /// The page or area to navigate to.
        target: Option<String>,
    },
    /// Go to daily notes.
    Daily {
        /// An optional date in the format YYYY-MM-DD, or a filter for the default
        /// today/yesterday/tomorrow.
        date: Option<String>,
    },
    /// Search inside blocks.
    Search {
        /// Text to search for.
        terms: Option<String>,
    },
    /// Navigate to a specific space.
    Space,
    /// Create a new task.
    Task { query: String },
}

const TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone)]
struct Context {
    spaces: Vec<Arc<Space>>,
    databases: Vec<Database>,
}

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize logging
    let _guard = setup_tracing();

    // Gather information about what spaces are available.
    let context = gather_context()?;
    tracing::info!("Found {} spaces.", context.spaces.len());

    // If a command is provided, run it directly, rather than entering daemon mode
    if let Some(command) = Args::parse().command {
        tracing::info!("Running command directly: {:?}", command);

        let result = handle_command(&context, command)?;

        alfred::json::write_items(stdout(), &result)?;

        return Ok(());
    } else {
        eprintln!("No command provided, entering daemon mode.");
    }

    let runtime_dir = get_runtime_dir();
    tokio::fs::create_dir_all(&runtime_dir).await?;

    // Bind to ephemeral port
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();

    // Write information about where to find this process, and try to clean up
    // those files automatically.
    write_runtime_files(&runtime_dir, port).await?;
    install_signal_cleanup(runtime_dir.clone());

    tracing::info!("Craft docs Alfred integration is running on port {port}.");

    // Track (in)activity via watch channel
    let (tx, rx) = watch::channel(Instant::now());
    tokio::spawn(monitor_timeout(rx, runtime_dir));

    loop {
        let (stream, _) = listener.accept().await?;
        tracing::info!("Accepted connection from {}", stream.peer_addr()?);

        tokio::spawn(handle_request(context.clone(), stream, tx.clone()));
    }
}

fn setup_tracing() -> Box<dyn Any> {
    let fmt_layer = fmt::layer();
    let filter_layer = EnvFilter::builder()
        .with_default_directive(LevelFilter::INFO.into())
        .from_env_lossy();

    #[cfg(debug_assertions)]
    let (chrome_layer, _guard) = ChromeLayerBuilder::new().build();

    let subscriber = Registry::default().with(filter_layer).with(fmt_layer);

    #[cfg(debug_assertions)]
    let subscriber = subscriber.with(chrome_layer);

    tracing::subscriber::set_global_default(subscriber).unwrap();

    #[cfg(debug_assertions)]
    return Box::new(_guard);
    #[cfg(not(debug_assertions))]
    return Box::new(());
}

#[instrument]
async fn handle_request(
    context: Context,
    stream: TcpStream,
    tx: Sender<Instant>,
) -> anyhow::Result<()> {
    let (r, mut w) = stream.into_split();
    let mut reader = BufReader::new(r);
    let mut line = String::new();

    while reader.read_line(&mut line).await? != 0 {
        // Update activity, ignore any errors from this
        let _ = tx.send(Instant::now());

        let mut line_split = line.split('\0').collect::<Vec<_>>();
        // argv[0] is normally the binary name, so account for that
        line_split.insert(0, "alfred-craft");

        // The line should have had a trailing \0
        assert!(line_split[line_split.len() - 1].is_empty());
        line_split.pop();

        tracing::info!("Received command: {:?}, split from {line:?}", line_split);

        let result = match SocketArgs::try_parse_from(line_split.into_iter()) {
            Ok(args) => handle_command(&context, args.command)?,
            Err(e) => {
                tracing::error!("Failed to parse command: {}", e);

                let error_item = ItemBuilder::new("Error parsing command")
                    .subtitle(format!("Error: {}", e))
                    .into_item();
                vec![error_item]
            }
        };

        let mut output = vec![];
        alfred::json::write_items(&mut output, &result)?;
        w.write_all(&output).await?;
        w.write_u8(b'\n').await?;

        line.clear();
    }

    Ok(())
}

#[instrument]
async fn monitor_timeout(mut rx: Receiver<Instant>, runtime_dir: PathBuf) {
    loop {
        // Wait for either timeout or a new activity timestamp
        let last_activity = *rx.borrow();
        let next_deadline = last_activity + TIMEOUT;

        tokio::select! {
            _ = rx.changed() => {
                // Got activity update, restart loop
            }
            _ = tokio::time::sleep_until(next_deadline) => {
                tracing::warn!("Idle for {:?}, shutting down.", TIMEOUT);

                // Cleanup socket and exit
                let _ = tokio::fs::remove_file(runtime_dir).await;
                process::exit(0);
            }
        }
    }
}

#[instrument]
fn get_runtime_dir() -> PathBuf {
    let Some(alfred_workflow_cache) = alfred::env::workflow_cache() else {
        tracing::error!(
            "Could not find the Alfred workflow cache directory. Please run daemon mode from within Alfred."
        );
        process::exit(1);
    };

    alfred_workflow_cache
}

#[instrument]
async fn write_runtime_files(dir: &Path, port: u16) -> io::Result<()> {
    fs::write(dir.join("port"), port.to_string()).await?;
    fs::write(dir.join("pid"), process::id().to_string()).await?;

    Ok(())
}

#[instrument]
fn cleanup_runtime_files(dir: &Path) -> io::Result<()> {
    let _ = std::fs::remove_file(dir.join("port"));
    let _ = std::fs::remove_file(dir.join("pid"));

    Ok(())
}

#[instrument]
fn install_signal_cleanup(runtime_dir: PathBuf) {
    // Spawn a blocking handler bridge because signal futures need runtime
    tokio::spawn(async move {
        let mut signal = signal::unix::signal(signal::unix::SignalKind::terminate()).unwrap();

        use tokio::signal;
        tokio::select! {
            _ = signal::ctrl_c() => (),
            _ = signal.recv() => (),
        }

        tracing::warn!("signal: cleaning up runtime files");
        let _ = cleanup_runtime_files(&runtime_dir);
        process::exit(0);
    });
}

#[instrument]
fn gather_context() -> Result<Context> {
    let spaces = get_spaces()?.into_iter().map(Arc::new).collect();
    let mut databases = vec![];

    for space in &spaces {
        let database = Database::open(Arc::clone(space))?;
        databases.push(database);
    }

    Ok(Context { spaces, databases })
}

#[instrument(skip(context))]
fn handle_command(context: &Context, command: Command) -> anyhow::Result<Vec<Item<'static>>> {
    tracing::info!("Handling command: {:?}", command);

    let result = match command {
        Command::Recent => recent(),
        Command::Navigate { target } => navigate(context, target),
        Command::Daily { date } => daily(context, date),
        Command::Search { terms } => search(context, terms),
        Command::Space => spaces(context),
        Command::Task { query: input } => task(context, input),
    }?;

    tracing::info!("command produced result {result:?}");

    Ok(result)
}

#[instrument]
fn recent() -> Result<Vec<Item<'static>>> {
    todo!();
}

#[instrument(skip(context))]
fn navigate(context: &Context, target: Option<String>) -> Result<Vec<Item<'static>>> {
    let mut result = vec![];
    for (index, db) in context.databases.iter().enumerate() {
        let connection = db.get_connection()?;
        let mut pages = connection.search_pages(target.as_deref())?;

        let realm = context.spaces[index].get_realm()?;
        alfred_craft::realm::attach_breadcrumbs_to_pages(&realm, &mut pages)?;

        result.extend(pages.into_iter().map(Page::into_alfred_item));
    }

    Ok(result)
}

#[instrument(skip(context))]
fn daily(context: &Context, date: Option<String>) -> Result<Vec<Item<'static>>> {
    let mut queries = vec![];
    let default_queries = ["today", "yesterday", "tomorrow"];
    let rest_filter = if let Some(filter) = date.as_deref() {
        let now = Local::now().date_naive();
        let (rest, dates) = extract_dates(filter, Some(now));

        for date in dates {
            let date = date.to_naive_date();

            queries.push((
                alfred_craft::text::date_to_text(date, now),
                date.format("%Y-%m-%d").to_string(),
            ));
        }

        Some(rest)
    } else {
        None
    };

    // If no default matches, add from defaults
    if queries.is_empty() {
        // We didn't parse any dates, does the rest of the filter, if any, match
        // any default queries?
        let default_queries = if let Some(rest_filter) = rest_filter {
            let matching_default_queries: Vec<_> = default_queries
                .iter()
                .filter(|q| q.contains(&rest_filter))
                .copied()
                .collect();
            if matching_default_queries.is_empty() {
                default_queries.to_vec()
            } else {
                matching_default_queries
            }
        } else {
            default_queries.to_vec()
        };

        queries.extend(
            default_queries
                .into_iter()
                .map(|s| (s.to_string(), s.to_string())),
        );
    }

    let mut items = vec![];
    for space in &context.spaces {
        for (date_text, date) in &queries {
            items.push(
                ItemBuilder::new(format!("Daily note for {date_text}"))
                    .subtitle(format!(
                        "Open daily note for {date_text} in {}",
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

#[instrument(skip(context))]
fn search(context: &Context, terms: Option<String>) -> Result<Vec<Item<'static>>> {
    let mut blocks = vec![];

    for (index, db) in context.databases.iter().enumerate() {
        let connection = db.get_connection()?;
        let mut search_results = connection.search_blocks(terms.as_deref())?;

        // Get the folders for the blocks.
        let realm = context.spaces[index].get_realm()?;
        alfred_craft::realm::attach_breadcrumbs_to_blocks(&realm, &mut search_results)?;

        blocks.extend(search_results);
    }

    Ok(blocks.into_iter().map(Block::into_alfred_item).collect())
}

#[instrument(skip(context))]
fn spaces(context: &Context) -> Result<Vec<Item<'static>>> {
    let tabs = ["calendar", "search", "documents"];

    Ok(context
        .spaces
        .iter()
        .flat_map(|space| {
            std::iter::once(space.as_alfred_item(None))
                .chain(tabs.iter().map(move |tab| space.as_alfred_item(Some(tab))))
        })
        .collect())
}

#[instrument(skip(context))]
fn task(context: &Context, input: String) -> Result<Vec<Item<'static>>> {
    let (text, dates) = extract_dates(&input, None);
    let task_input = TaskInput::from_parsed_input(text, dates);

    Ok(context
        .spaces
        .iter()
        .map(|space| task_input.as_alfred_item(space))
        .collect())
}
