use std::any::Any;
use std::io::stdout;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Arc;

use alfred::{Item, ItemBuilder};
use anyhow::Result;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch::{self, Receiver, Sender};
use tokio::time::{Duration, Instant};
use tokio::{fs, io};
use tracing::instrument;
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
    let _guard = setup_tracing();
    // Initialize logging
    // env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    // env_logger::init();

    // Start profiling in debug builds
    // #[cfg(debug_assertions)]
    // let _guard = {
    //     let (chrome_layer, _guard) = ChromeLayerBuilder::new().build();
    //     tracing_subscriber::registry().with(chrome_layer).init();
    //     _guard
    // };

    // Gather information about what spaces are available.
    let context = gather_context()?;
    log::info!("Found {} spaces.", context.spaces.len());

    // If a command is provided, run it directly, rather than entering daemon mode
    if let Some(command) = Args::parse().command {
        log::info!("Running command directly: {:?}", command);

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

    log::info!("Craft docs Alfred integration is running on port {port}.");

    // Track (in)activity via watch channel
    let (tx, rx) = watch::channel(Instant::now());
    tokio::spawn(monitor_timeout(rx, runtime_dir));

    loop {
        let (stream, _) = listener.accept().await?;
        log::info!("Accepted connection from {}", stream.peer_addr()?);

        tokio::spawn(handle_request(context.clone(), stream, tx.clone()));
    }
}

fn setup_tracing() -> Box<dyn Any> {
    let fmt_layer = fmt::layer();
    let filter_layer = EnvFilter::from_default_env().add_directive("info".parse().unwrap());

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

        log::info!("Received command: {:?}, split from {line:?}", line_split);

        let result = match SocketArgs::try_parse_from(line_split.into_iter()) {
            Ok(args) => handle_command(&context, args.command)?,
            Err(e) => {
                log::error!("Failed to parse command: {}", e);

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
                log::warn!("Idle for {:?}, shutting down.", TIMEOUT);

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
        log::error!(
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

        log::warn!("signal: cleaning up runtime files");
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

#[instrument]
fn handle_command(context: &Context, command: Command) -> anyhow::Result<Vec<Item<'static>>> {
    log::info!("Handling command: {:?}", command);

    let result = match command {
        Command::Recent => recent(),
        Command::Navigate => navigate(context),
        Command::Daily { date } => daily(context, date),
        Command::Search { terms } => search(context, terms),
        Command::Space => spaces(context),
        Command::Task { query: input } => task(context, input),
    }?;

    log::info!("command produced result {result:?}");

    Ok(result)
}

#[instrument]
fn recent() -> Result<Vec<Item<'static>>> {
    todo!();
}

#[instrument]
fn navigate(context: &Context) -> Result<Vec<Item<'static>>> {
    let mut result = vec![];
    for db in &context.databases {
        let connection = db.get_connection()?;
        result.extend(
            connection
                .get_pages()?
                .into_iter()
                .map(Page::into_alfred_item),
        );
    }

    Ok(result)
}

#[instrument]
fn daily(context: &Context, date: Option<String>) -> Result<Vec<Item<'static>>> {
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
    for space in &context.spaces {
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
fn search(context: &Context, terms: Option<String>) -> Result<Vec<Item<'static>>> {
    let mut blocks = vec![];
    for db in &context.databases {
        let connection = db.get_connection()?;
        blocks.extend(connection.search_blocks(terms.as_deref())?);
    }

    Ok(blocks.into_iter().map(Block::into_alfred_item).collect())
}

#[instrument]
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

#[instrument]
fn task(context: &Context, input: String) -> Result<Vec<Item<'static>>> {
    let task_input = TaskInput::from_input(input);

    Ok(context
        .spaces
        .iter()
        .map(|space| task_input.as_alfred_item(space))
        .collect())
}
