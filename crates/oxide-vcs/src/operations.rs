//! What was done to a repository, each step on record, and taken back.

/// Something done to the repository, as its system recorded it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Logged {
    pub id: String,
    /// "Rebase commit 829d7cef and descendants".
    pub what: String,
    /// The command that did it, if the system says.
    pub command: String,
    /// Seconds since 1970, and the offset there and then.
    pub time: i64,
    pub offset: i32,
    /// It took others back, so taking it back does them again.
    pub undo: bool,
    /// It can't be taken back: there was nothing before it.
    pub first: bool,
    /// It can't be taken back, as what it did isn't only here (a push) or
    /// isn't all on record (a remote's address).
    /// Taking back what came before leaves it as it is.
    pub stays: bool,
}

impl Logged {
    /// Whether it can be taken back.
    pub fn undoable(&self) -> bool {
        !self.first && !self.stays
    }
}

/// The operations of a system that records them
/// ([`Repository::operations`]).
///
/// [`Repository::operations`]: crate::Repository::operations
pub trait Operations {
    /// The newest, first. Those that only took in edits to files aren't
    /// told: they're the user's typing, not something they did here.
    fn list(&self, limit: usize) -> Result<Vec<Logged>, String>;

    /// The newest that hasn't been taken back, going past those that stay
    /// and what took others back: what undoing again and again takes, one after another. `None`
    /// if there's nothing left.
    fn last(&self) -> Result<Option<Logged>, String>;

    /// Take back the operation `id`: the repository and its files are as
    /// before it, but for the files edited since the newest operation,
    /// which keep the edits. An error, and nothing done, if one of those
    /// was changed by what's taken back too, or if there have been others
    /// since (that don't stay) and `later` doesn't say to take them back as
    /// well. It's an
    /// operation itself, so it can be taken back.
    fn undo(&self, id: &str, later: bool) -> Result<(), String>;
}
