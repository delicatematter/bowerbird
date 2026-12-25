use crate::text_enum;

text_enum! {
    /// What a Test of a stored connection (a Radarr, a Sonarr, a Jellyfin server) found, in
    /// `ClientState`'s words.
    pub enum Reached ("reached") {
        Ready = "ready",
        /// No answer, or an error status.
        Down = "down",
        /// It refused the key.
        Refused = "refused",
        /// It answered, but as some other app, or with a status it cannot read.
        WrongApp = "wrong_app",
        /// It answered, but a path mapping points into none of its libraries.
        WrongPath = "wrong_path",
    }
}
