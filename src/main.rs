//! Terminal client for Filc (https://filc.petrik.hu): timetables,
//! substitutions and moved lessons of Petrik.

mod api;
mod app;
mod config;
mod ui;

use std::time::Duration;

use ratatui::crossterm::event::{self, Event, KeyEventKind};

use crate::app::App;

fn main() -> anyhow::Result<()> {
    let mut terminal = ratatui::init();
    let mut app = App::new();
    let result = (|| -> anyhow::Result<()> {
        while app.running {
            app.poll();
            terminal.draw(|frame| ui::draw(frame, &mut app))?;
            // Wake up regularly so finished background requests show up.
            if event::poll(Duration::from_millis(100))?
                && let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                app.handle_key(key);
            }
        }
        Ok(())
    })();
    ratatui::restore();
    result
}
