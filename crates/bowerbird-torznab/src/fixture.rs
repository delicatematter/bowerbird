use bowerbird_core::text_enum;

text_enum! {
    /// A recorded search response compiled into the binary. Where each came from:
    /// `fixtures/README.md`.
    pub enum Fixture ("fixture") {
        ProwlarrSearch = "prowlarr_search",
        JackettSearch = "jackett_search",
    }
}

impl Fixture {
    pub fn body(self) -> &'static str {
        match self {
            Self::ProwlarrSearch => include_str!("../fixtures/prowlarr_search.xml"),
            Self::JackettSearch => include_str!("../fixtures/jackett_search.xml"),
        }
    }
}
