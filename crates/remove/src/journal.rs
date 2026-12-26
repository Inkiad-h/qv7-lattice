//! The diary of one removal. Each step is written down, and is safely on the
//! disk, before it is done. So even after a power cut everything can come back.
use crate::problem::Problem;
use crate::step::Step;
use rules::WinPath;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;

const FORMAT: u32 = 1;
const NAME: &str = "journal.jsonl";

#[derive(Serialize, Deserialize)]
enum Line {
    Start { format: u32, app: String },
    Begin(usize, Step),
    Done(usize),
    /// It did not work, and all of it is as it was.
    Failed(usize, Problem),
    Undone(usize),
}

pub struct Journal {
    file: File,
    next: usize,
}

/// What a journal says that can still be taken back.
pub struct Content {
    pub app: String,
    pub open: Vec<(usize, Step)>,
}

fn path(folder: &WinPath) -> String {
    format!(r"\\?\{folder}\{NAME}")
}

impl Journal {
    pub fn create(folder: &WinPath, app: &str) -> Result<Journal, Problem> {
        let file = File::options().append(true).create_new(true).open(path(folder)).map_err(|_| Problem::NoJournal)?;
        let mut journal = Journal { file, next: 0 };
        journal.write(&Line::Start { format: FORMAT, app: app.into() })?;
        Ok(journal)
    }

    /// Goes on with a journal, to write down what is taken back.
    pub fn open(folder: &WinPath) -> Result<Journal, Problem> {
        let mut file = File::options().append(true).open(path(folder)).map_err(|_| Problem::NoJournal)?;
        // The last line may be half written, so start on a new one.
        file.write_all(b"\n").map_err(|_| Problem::NoJournal)?;
        Ok(Journal { file, next: 0 })
    }

    fn write(&mut self, line: &Line) -> Result<(), Problem> {
        let mut bytes = serde_json::to_vec(line).map_err(|_| Problem::NoJournal)?;
        bytes.push(b'\n');
        self.file.write_all(&bytes).map_err(|_| Problem::NoJournal)
    }

    /// Does this step, or leaves everything as it was.
    pub fn act(&mut self, step: Step) -> Result<(), Problem> {
        let id = self.next;
        self.next += 1;
        let begin = Line::Begin(id, step);
        self.write(&begin)?;
        self.file.sync_data().map_err(|_| Problem::NoJournal)?;
        let Line::Begin(_, step) = begin else { unreachable!() };
        let result = step.act();
        // Without this line, an undo only looks at more than it must.
        let _ = match &result {
            Ok(()) => self.write(&Line::Done(id)),
            // Half of it may be gone. If it cannot come back now, it stays open.
            Err(problem) => step.undo().and_then(|()| self.write(&Line::Failed(id, problem.clone()))),
        };
        result
    }

    pub fn undone(&mut self, id: usize) {
        let _ = self.write(&Line::Undone(id));
    }
}

pub fn read(folder: &WinPath) -> Result<Content, Problem> {
    let bytes = std::fs::read(path(folder))?;
    // A line that was cut off by a power cut was never acted on.
    let mut lines = bytes.split(|b| *b == b'\n').filter_map(|line| serde_json::from_slice::<Line>(line).ok());
    let Some(Line::Start { format: FORMAT, app }) = lines.next() else { return Err(Problem::NoJournal) };
    let mut open: Vec<(usize, Step)> = Vec::new();
    for line in lines {
        match line {
            Line::Begin(id, step) => open.push((id, step)),
            Line::Failed(id, _) | Line::Undone(id) => open.retain(|(other, _)| *other != id),
            Line::Start { .. } | Line::Done(_) => {}
        }
    }
    Ok(Content { app, open })
}
