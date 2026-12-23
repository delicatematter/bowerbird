use crate::text_enum;

text_enum! {
    /// What Bowerbird keeps in mind about a Title for later.
    #[derive(PartialOrd, Ord)]
    pub enum TitleFlag ("title flag") {
        /// A better Release came while a download had to finish, or the Profile rules out the
        /// running one and nothing else fits: the `needs_upgrading` Schedule searches again once
        /// it is done.
        NeedsUpgrading = "needs_upgrading",
    }
}
