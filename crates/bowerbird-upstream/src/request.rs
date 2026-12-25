//! One GET to an upstream. The own-keys path and the relay send it each their own way.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub path: String,
    /// Not encoded, in the order sent.
    pub query: Vec<(&'static str, String)>,
}

impl Request {
    pub(crate) fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            query: Vec::new(),
        }
    }

    pub(crate) fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.query.push((name, value.into()));
        self
    }

    pub(crate) fn with_year(self, name: &'static str, year: Option<u32>) -> Self {
        match year {
            Some(year) => self.with(name, year.to_string()),
            None => self,
        }
    }
}
