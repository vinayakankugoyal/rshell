use nix::unistd::Pid;

/// A pipeline that was stopped with Ctrl+Z.
#[derive(Debug, Clone)]
pub struct Job {
    pub id: usize,
    /// Process group shared by all processes of the pipeline.
    pub pgid: Pid,
    /// Processes that haven't exited yet.
    pub pids: Vec<Pid>,
    pub command: String,
}

pub struct Jobs {
    jobs: Vec<Job>,
    next_id: usize,
}

impl Jobs {
    pub fn new() -> Self {
        Self {
            jobs: Vec::new(),
            next_id: 1,
        }
    }

    pub fn add(&mut self, pgid: Pid, pids: Vec<Pid>, command: String) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.jobs.push(Job {
            id,
            pgid,
            pids,
            command,
        });
        id
    }

    /// Removes and returns the job with `id`, or the most recent job if `id` is `None`.
    pub fn take(&mut self, id: Option<usize>) -> Option<Job> {
        let pos = match id {
            Some(id) => self.jobs.iter().position(|j| j.id == id)?,
            None => self.jobs.len().checked_sub(1)?,
        };
        Some(self.jobs.remove(pos))
    }

    /// Puts a job (that was taken with [`Jobs::take`]) back, keeping its id.
    pub fn restore(&mut self, job: Job) {
        self.jobs.push(job);
        self.jobs.sort_by_key(|j| j.id);
    }

    pub fn iter(&self) -> impl Iterator<Item = &Job> {
        self.jobs.iter()
    }
}
