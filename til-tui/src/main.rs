mod action;
mod app;
mod appearance;
mod cli;
mod db;
mod domain;
mod error;
mod output;
mod ui;
mod week;

use std::io::{self, Write};
use std::time::{Duration, Instant};

use action::{Flow, map_key};
use app::App;
use clap::Parser;
use db::SqliteTilRepository;
use ratatui::{
    DefaultTerminal,
    crossterm::event::{self, Event, KeyEventKind},
};

const SYNC_INTERVAL: Duration = Duration::from_secs(1);

fn main() -> anyhow::Result<()> {
    let cli = cli::Cli::parse();
    if let Some(command) = cli.command {
        return cli::run(command);
    }

    let repository = SqliteTilRepository::open_default()?;
    let mut app = App::new(repository)?;
    let result = tui_kit::terminal::run(|terminal| run(terminal, &mut app))?;

    if let Some(text) = result? {
        print!("{text}");
        io::stdout().flush()?;
    }
    Ok(())
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> anyhow::Result<Option<String>> {
    let mut last_sync = Instant::now();

    loop {
        if last_sync.elapsed() >= SYNC_INTERVAL {
            app.sync_external_changes()?;
            last_sync = Instant::now();
        }
        terminal.draw(|frame| ui::render(frame, app))?;

        let wait = SYNC_INTERVAL.saturating_sub(last_sync.elapsed());
        if !event::poll(wait)? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        if let Some(action) = map_key(app, key) {
            match app.apply(action)? {
                Flow::Continue => {}
                Flow::Quit => return Ok(None),
                Flow::Output(text) => return Ok(Some(text)),
            }
        }
    }
}
