use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
};

use anyhow::{Result, bail};

use crate::git::{Change, ContextLines, DiffLine, Mode, Repository, Snapshot, Sources, Whitespace};

#[derive(Default, PartialEq, Eq)]
pub struct Preview {
    pub patch: Vec<DiffLine>,
    pub sources: Sources,
    pub warning: Option<String>,
}

impl Preview {
    pub fn read(
        repo: &Repository,
        snapshot: &Snapshot,
        change: &Change,
        whitespace: Whitespace,
        context: ContextLines,
    ) -> Result<Self> {
        let patch = repo.patch(snapshot, change, whitespace, context)?;
        let has_code = patch.iter().any(|line| line.kind.is_code());
        let (sources, warning) = if has_code {
            match repo.sources(snapshot, change) {
                Ok(sources) => (sources, None),
                Err(error) => (
                    Sources::default(),
                    Some(format!("구문 강조용 소스를 읽을 수 없습니다: {error:#}")),
                ),
            }
        } else {
            (Sources::default(), None)
        };
        Ok(Self {
            patch,
            sources,
            warning,
        })
    }
}

pub struct Request {
    pub generation: u64,
    pub mode: Mode,
    pub selected: Option<Change>,
    pub whitespace: Whitespace,
    pub context: ContextLines,
}

pub struct Update {
    pub snapshot: Snapshot,
    pub preview: Option<(Change, Preview)>,
}

impl Request {
    pub fn read(&self, repo: &Repository) -> Result<Update> {
        let snapshot = repo.snapshot(&self.mode)?;
        let preview = self
            .selected
            .as_ref()
            .and_then(|selected| {
                snapshot
                    .changes
                    .iter()
                    .find(|change| change.path == selected.path)
            })
            .map(|change| {
                Preview::read(repo, &snapshot, change, self.whitespace, self.context)
                    .map(|preview| (change.clone(), preview))
            })
            .transpose()?;
        Ok(Update { snapshot, preview })
    }
}

type Reply = (Request, Result<Update>);

pub struct Poller {
    requests: Sender<Request>,
    replies: Receiver<Reply>,
    in_flight: bool,
}

impl Poller {
    pub fn new(root: PathBuf) -> Result<Self> {
        let (requests, pending) = mpsc::channel::<Request>();
        let (completed, replies) = mpsc::channel();
        thread::Builder::new()
            .name("git-refresh".into())
            .spawn(move || {
                let repo = Repository { root };
                for request in pending {
                    let update = request.read(&repo);
                    if completed.send((request, update)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            requests,
            replies,
            in_flight: false,
        })
    }

    pub fn is_reading(&self) -> bool {
        self.in_flight
    }

    pub fn request(&mut self, request: Request) -> Result<()> {
        if !self.in_flight {
            self.requests.send(request)?;
            self.in_flight = true;
        }
        Ok(())
    }

    pub fn take_ready(&mut self) -> Result<Option<Reply>> {
        match self.replies.try_recv() {
            Ok(reply) => {
                self.in_flight = false;
                Ok(Some(reply))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => bail!("Git 새로고침 작업이 멈췄습니다"),
        }
    }
}
