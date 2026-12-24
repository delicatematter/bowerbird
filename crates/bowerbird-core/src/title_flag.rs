use crate::text_enum;

text_enum! {
    /// What Bowerbird keeps in mind about a Title for later.
    #[derive(PartialOrd, Ord)]
    pub enum TitleFlag ("title flag") {
        /// What is wanted had to wait for a download to finish or for a Media path to be loaded:
        /// the `search_again` Schedule searches for it once it can be.
        SearchAgain = "search_again" (was "needs_upgrading", "search_when_loaded"),
    }
}
