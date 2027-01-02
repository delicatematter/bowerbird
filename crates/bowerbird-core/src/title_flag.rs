use crate::text_enum;

text_enum! {
    /// What Bowerbird keeps in mind about a title for later.
    #[derive(PartialOrd, Ord)]
    pub enum TitleFlag ("title flag") {
        /// What is wanted had to wait for a download to finish, or for a Media path or a Profile to load:
        /// the `search_again` Schedule searches for it once it can be.
        SearchAgain = "search_again",
    }
}
