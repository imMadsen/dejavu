//! The interactive view: jobs and saved runs, a target picker, and each run
//! shown host by host.

mod app;
mod gate;
mod input;
mod log;
mod question;
mod run_view;
mod targets;
mod view;

use std::future::pending;
use std::rc::Rc;

use anyhow::Result;
use dejavu::BoxFuture;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::Event;

use app::{App, AppAction};
use gate::{ApprovalGate, Redraw};
use input::EventReader;
use question::QuestionGate;
use crate::launcher::{Launcher, RunRequest};
use crate::record::{RunStore, SavedRun};
use crate::recorder::StepGate;

/// What the view shows first.
pub enum TuiStart {
    Home,
    Run(RunRequest),
    Load(SavedRun),
}

/// Restores the terminal however the view ends.
struct TerminalGuard(DefaultTerminal);

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

/// What woke the loop.
enum Wake {
    RunEnded,
    Event(Option<Event>),
    Redraw,
}

/// Open the view, and return once the user quits it. A run still going on
/// then is stopped and saved as interrupted.
pub async fn open(launcher: &dyn Launcher, store: &RunStore, start: TuiStart) -> Result<()> {
    let redraw = Rc::new(Redraw::default());
    let questions = Rc::new(QuestionGate::new(Rc::clone(&redraw)));
    let mut app = App::new(launcher.catalog(), store.list()?, questions);
    let mut running = None;
    match start {
        TuiStart::Home => {}
        TuiStart::Run(request) => running = Some(launch(launcher, &mut app, &request, &redraw)?),
        TuiStart::Load(saved) => app.open_saved(saved),
    }

    let mut terminal = TerminalGuard(ratatui::try_init()?);
    let mut events = EventReader::spawn();
    let result = drive(&mut terminal, &mut events, launcher, store, &mut app, &mut running, &redraw).await;
    drop(events);
    drop(terminal);

    if let Some(live) = app.live.take() {
        drop(running);
        live.record.borrow_mut().interrupt();
        store.save(&live.record.borrow())?;
    }
    result
}

async fn drive<'a>(
    terminal: &mut TerminalGuard,
    events: &mut EventReader,
    launcher: &'a dyn Launcher,
    store: &RunStore,
    app: &mut App,
    running: &mut Option<BoxFuture<'a, ()>>,
    redraw: &Rc<Redraw>,
) -> Result<()> {
    loop {
        terminal.0.draw(|frame| view::draw(frame, app))?;
        let wake = tokio::select! {
            () = async {
                match running.as_mut() {
                    Some(done) => done.await,
                    None => pending().await,
                }
            } => Wake::RunEnded,
            event = events.next() => Wake::Event(event),
            () = redraw.notify.notified() => Wake::Redraw,
        };
        match wake {
            Wake::RunEnded => {
                *running = None;
                if let Some(live) = &app.live {
                    let id = store.save(&live.record.borrow())?;
                    app.end_live(id);
                }
                app.set_saved(store.list()?);
            }
            Wake::Event(None) => return Ok(()),
            Wake::Event(Some(Event::Key(key))) => match app.key(key) {
                AppAction::Nothing => {}
                AppAction::Quit => return Ok(()),
                AppAction::Launch(request) => match launch(launcher, app, &request, redraw) {
                    Ok(done) => *running = Some(done),
                    Err(err) => app.message = Some(format!("{err:#}")),
                },
                AppAction::DeleteRun(id) => {
                    store.delete(&id)?;
                    app.set_saved(store.list()?);
                    app.message = Some(format!("deleted run {id}"));
                }
                AppAction::ClearRuns => {
                    let count = store.clear()?;
                    app.set_saved(store.list()?);
                    app.message = Some(format!("deleted {count} saved runs"));
                }
            },
            Wake::Event(Some(_)) | Wake::Redraw => {}
        }
    }
}

fn launch<'a>(
    launcher: &'a dyn Launcher,
    app: &mut App,
    request: &RunRequest,
    redraw: &Rc<Redraw>,
) -> Result<BoxFuture<'a, ()>> {
    let approvals = request.stepping.then(|| Rc::new(ApprovalGate::default()));
    let gate = approvals.clone().map(|gate| -> Rc<dyn StepGate> { gate });
    let observer: Rc<Redraw> = Rc::clone(redraw);
    let questions = Rc::clone(&app.questions);
    let live = launcher.launch(request, gate, questions, observer)?;
    app.start_live(live.record, approvals);
    Ok(live.done)
}
