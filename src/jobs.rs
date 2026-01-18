use std::fmt;
use nix::unistd::Pid;

#[derive(Debug, Clone, PartialEq)]
pub enum JobStatus {
    Running,
    Stopped,
}

impl fmt::Display for JobStatus {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            JobStatus::Running => write!(f, "Running"),
            JobStatus::Stopped => write!(f, "Stopped"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Job {
    pub id: usize,
    pub pid: Pid,
    pub command: String,
    pub status: JobStatus,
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

    pub fn add(&mut self, pid: Pid, command: String, status: JobStatus) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.jobs.push(Job {
            id,
            pid,
            command,
            status,
        });
        id
    }

    pub fn get_by_id(&mut self, id: usize) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|j| j.id == id)
    }

    pub fn get_last(&mut self) -> Option<&mut Job> {
        self.jobs.last_mut()
    }

    pub fn remove(&mut self, id: usize) {
        if let Some(pos) = self.jobs.iter().position(|j| j.id == id) {
            self.jobs.remove(pos);
        }
    }

    pub fn list(&self) -> Vec<&Job> {
        self.jobs.iter().collect()
    }
    
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }
}
