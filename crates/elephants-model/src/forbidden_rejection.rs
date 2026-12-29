use alchemy_domain_test::Message;

/// Shared authorization rejection for guarded views and protected commands.
#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub struct Forbidden {
    pub reason: String,
}

impl Forbidden {
    #[must_use]
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}
