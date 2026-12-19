//! A backend that only records what it was asked, for GPUI tests.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::{Backend, Cmd};

/// Records every command; a test reads `sent` and sets `running` (clones share both).
#[derive(Debug, Clone, Default)]
pub struct FakeBackend {
    pub sent: Rc<RefCell<Vec<Cmd>>>,
    /// What `game_running` answers.
    pub running: Rc<Cell<bool>>,
    /// How often `shutdown` was called.
    pub shutdowns: Rc<Cell<u32>>,
}

impl Backend for FakeBackend {
    fn send(&self, cmd: Cmd) {
        self.sent.borrow_mut().push(cmd);
    }

    fn game_running(&self) -> bool {
        self.running.get()
    }

    fn shutdown(&self) {
        self.shutdowns.set(self.shutdowns.get() + 1);
    }
}
