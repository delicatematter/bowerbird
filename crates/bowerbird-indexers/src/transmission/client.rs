use std::path::{Path, PathBuf};

use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, ClientState, DownloadClient, DownloadClientKind,
    DownloadFiles, FetchedLink, RemoveFiles, TorrentFile,
};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{ErrorKind, OperationError, Release};
use bowerbird_http::{HttpClient, HttpError, MAX_LIST_BYTES, read_body};
use bowerbird_secrets::{Plaintext, SecretUse, Secrets};
use bowerbird_settings::SettingsSection;
use futures::FutureExt;
use futures::future::BoxFuture;
use reqwest::{Method, Response, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::client_download_id;
use crate::client_now::REFUSED_FOR;
use crate::client_paths::ClientPaths;
use crate::client_text::{base64, client_address};
use crate::transmission::torrent::{
    CONTENTS_FIELDS, Contents, Labeled, TORRENT_FIELDS, Torrent, TrackerStats, why_stuck,
};
use crate::transmission::transmission_settings::TransmissionSettings;

#[derive(Debug, thiserror::Error)]
pub enum TransmissionError {
    #[error("transmission.url is not a URL: {0}")]
    Url(url::ParseError),
}

/// Transmission's guard against other sites' pages: each call repeats the value it last gave.
const SESSION_ID: &str = "X-Transmission-Session-Id";

/// Transmission 4.0, the first whose `torrent-add` takes labels.
const LABELS_SINCE: i64 = 17;

/// With every file of each, an answer about all torrents could pass [`MAX_LIST_BYTES`].
const TORRENTS_PER_REQUEST: usize = 100;

/// The Download client for Transmission 4.0 and later.
pub struct Transmission {
    http: HttpClient,
    /// Where it answers calls.
    rpc: String,
    settings: TransmissionSettings,
    secrets: Secrets,
    session: Mutex<Session>,
}

#[derive(Clone, Default)]
struct Session {
    id: Option<String>,
    /// It is new enough: asked once.
    checked: bool,
    /// The last refusal of the user name or password, when, and the password refused: a new
    /// one is tried at once.
    refused: Option<(Instant, OperationError, Plaintext)>,
}

#[derive(Deserialize)]
struct Answer<T> {
    /// `success`, or what is wrong.
    result: String,
    /// `None` too for one that did not succeed.
    arguments: Option<T>,
}

#[derive(Deserialize)]
struct Torrents<T> {
    torrents: Vec<T>,
}

/// Neither key when the answer is no `success`.
#[derive(Deserialize)]
struct Added {
    #[serde(rename = "torrent-added")]
    added: Option<Known>,
    #[serde(rename = "torrent-duplicate")]
    duplicate: Option<Known>,
}

#[derive(Deserialize)]
struct Known {
    #[serde(rename = "hashString")]
    hash: String,
}

/// Of `session-get`, only these.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Folders {
    download_dir: PathBuf,
    incomplete_dir: PathBuf,
    incomplete_dir_enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Version {
    rpc_version: i64,
}

impl Transmission {
    /// `None` when `url` is unset: the client is off.
    pub fn new(
        settings: TransmissionSettings,
        http: HttpClient,
        secrets: Secrets,
    ) -> Result<Option<Self>, TransmissionError> {
        let Some(url) = &settings.url else {
            return Ok(None);
        };
        Ok(Some(Self {
            http,
            rpc: rpc_address(url).map_err(TransmissionError::Url)?,
            settings,
            secrets,
            session: Mutex::default(),
        }))
    }

    fn paths(&self) -> ClientPaths<'_> {
        ClientPaths {
            client: "Transmission",
            section: TransmissionSettings::KEY,
            mappings: &self.settings.path_mappings,
        }
    }

    /// The user name and password to send; `None` when neither is set.
    fn sign_in(&self) -> Result<Option<(&str, Plaintext)>, OperationError> {
        let username = (self.settings.username.as_deref()).filter(|name| !name.trim().is_empty());
        let password = match &self.settings.password {
            Some(name) => {
                let known = self
                    .secrets
                    .get(name, SecretUse::part(TransmissionSettings::KEY));
                Some(known.ok_or_else(|| {
                    OperationError::new(ErrorKind::Unavailable, format!("Secret {name} is not set"))
                        .with_hint("set Transmission's password on Settings")
                        .client_state(ClientState::Off)
                })?)
            }
            None => None,
        };
        if username.is_none() && password.is_none() {
            return Ok(None);
        }
        let password = password.unwrap_or_else(|| Plaintext::new(String::new()));
        Ok(Some((username.unwrap_or_default(), password)))
    }

    /// Sends once more with a new session id when Transmission asks for one, as after its
    /// restart. A refused password is remembered for [`REFUSED_FOR`].
    async fn send(&self, body: &Value) -> Result<Response, OperationError> {
        let sign_in = self.sign_in()?;
        let session = self.session.lock().await.clone();
        if let (Some((at, error, refused)), Some((_, password))) = (&session.refused, &sign_in)
            && at.elapsed() < REFUSED_FOR
            && refused == password
        {
            return Err(error.clone());
        }
        let post = |id: Option<&str>| {
            let mut request = self.http.request(Method::POST, &self.rpc).json(body);
            if let Some((username, password)) = &sign_in {
                request = request.basic_auth(username, Some(password.expose()));
            }
            if let Some(id) = id {
                request = request.header(SESSION_ID, id);
            }
            self.http.send(request)
        };
        let mut response = post(session.id.as_deref()).await?;
        if response.status() == StatusCode::CONFLICT {
            let id = (response.headers().get(SESSION_ID))
                .and_then(|id| id.to_str().ok())
                .map(str::to_owned);
            response = post(id.as_deref()).await?;
            self.session.lock().await.id = id;
        }
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            let error = OperationError::new(ErrorKind::Unavailable, UNAUTHORIZED)
                .with_hint("check transmission.username and transmission.password")
                .client_state(ClientState::Refused);
            if let Some((_, password)) = sign_in {
                self.session.lock().await.refused = Some((Instant::now(), error.clone(), password));
            }
            return Err(error);
        }
        // An address its lists leave out, or one locked out after too many wrong passwords.
        if matches!(
            status,
            StatusCode::FORBIDDEN | StatusCode::MISDIRECTED_REQUEST
        ) {
            return Err(OperationError::new(ErrorKind::Unavailable, UNAUTHORIZED)
                .with_hint("allow Bowerbird's address in Transmission's rpc-whitelist and the host of transmission.url in its rpc-host-whitelist, or restart Transmission if it locked the address out")
                .client_state(ClientState::Refused));
        }
        if !status.is_success() {
            return Err(HttpError::status(response.url(), status).into());
        }
        Ok(response)
    }

    async fn answer<T: DeserializeOwned>(
        &self,
        method: &str,
        arguments: Value,
    ) -> Result<Answer<T>, OperationError> {
        let body = json!({"method": method, "arguments": arguments});
        parse(self.send(&body).await?).await
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        arguments: Value,
    ) -> Result<T, OperationError> {
        if !self.session.lock().await.checked {
            let fields = json!({"fields": ["rpc-version"]});
            let Version { rpc_version } =
                succeeded("session-get", self.answer("session-get", fields).await?)?;
            if rpc_version < LABELS_SINCE {
                // One older drops the label unsaid, and its torrents are nobody's.
                return Err(OperationError::new(
                    ErrorKind::Unavailable,
                    "This Transmission is too old: it needs version 4.0 or later",
                )
                .with_hint("update Transmission")
                .client_state(ClientState::Down));
            }
            self.session.lock().await.checked = true;
        }
        succeeded(method, self.answer(method, arguments).await?)
    }

    async fn torrents<T: DeserializeOwned>(
        &self,
        ids: Option<&[&str]>,
        fields: &[&str],
    ) -> Result<Vec<T>, OperationError> {
        // Without `ids` it answers every torrent.
        let arguments = match ids {
            Some([]) => return Ok(Vec::new()),
            Some(ids) => json!({"ids": ids, "fields": fields}),
            None => json!({"fields": fields}),
        };
        let Torrents { torrents } = self.call("torrent-get", arguments).await?;
        Ok(torrents)
    }

    async fn one<T: DeserializeOwned>(
        &self,
        id: &str,
        fields: &[&str],
    ) -> Result<Option<T>, OperationError> {
        Ok(self.torrents(Some(&[id]), fields).await?.into_iter().next())
    }

    /// Every torrent `ids` names that Transmission has.
    async fn read(&self, ids: &[&str]) -> Result<Vec<ClientDownload>, OperationError> {
        let torrents: Vec<Torrent> = self.torrents(Some(ids), TORRENT_FIELDS).await?;
        Ok(torrents.into_iter().map(Torrent::client_download).collect())
    }

    fn is_ours(&self, torrent: &Labeled) -> bool {
        torrent.labels.contains(&self.settings.category)
    }

    async fn labeled(&self, id: &str) -> Result<Option<Labeled>, OperationError> {
        self.one(id, &["hashString", "labels"]).await
    }

    async fn folders(&self) -> Result<Folders, OperationError> {
        let fields = ["download-dir", "incomplete-dir", "incomplete-dir-enabled"];
        self.call("session-get", json!({"fields": fields})).await
    }

    /// Paused, a torrent is only read. The add's own look compares sizes and one piece, so the
    /// whole check is asked for.
    async fn add_to_check(
        &self,
        torrent: &TorrentFile,
        folder: &Path,
    ) -> Result<ClientDownloadId, OperationError> {
        let upload = FetchedLink::Torrent(torrent.clone());
        let id = self.add_fetched(upload, folder, true).await?;
        self.check_files(&id).await?;
        Ok(id)
    }

    async fn check_files(&self, id: &ClientDownloadId) -> Result<(), OperationError> {
        self.call::<Value>("torrent-verify", json!({"ids": [id.as_str()]}))
            .await?;
        Ok(())
    }

    /// Transmission answers a start of a torrent it does not have as done.
    async fn begin(&self, id: &ClientDownloadId) -> Result<(), OperationError> {
        self.labeled(id.as_str()).await?.ok_or_else(|| gone(id))?;
        self.call::<Value>("torrent-start", json!({"ids": [id.as_str()]}))
            .await?;
        Ok(())
    }

    async fn add_fetched(
        &self,
        fetched: FetchedLink,
        folder: &Path,
        paused: bool,
    ) -> Result<ClientDownloadId, OperationError> {
        let folder = self.paths().theirs(folder)?;
        let refused = |message| OperationError::new(ErrorKind::InvalidInput, message);
        let mut arguments = json!({
            "download-dir": folder.to_string_lossy(),
            "labels": [self.settings.category],
        });
        // Left out otherwise: Transmission's own setting says whether it starts.
        if paused {
            arguments["paused"] = json!(true);
        }
        // Transmission would read a `filename` that is no magnet as a URL or a file of its own.
        let unreadable = match &fetched {
            FetchedLink::Magnet(magnet) => {
                client_download_id::from_magnet(magnet.expose())
                    .ok_or_else(|| refused("the magnet has no info hash"))?;
                arguments["filename"] = json!(magnet.expose());
                "Transmission cannot read the magnet"
            }
            FetchedLink::Torrent(torrent) => {
                let read = client_download_id::reading(torrent, |torrent| {
                    client_download_id::from_torrent(torrent).map(|_| base64(torrent))
                });
                let data =
                    (read.await?).ok_or_else(|| refused("the link is not a torrent file"))?;
                arguments["metainfo"] = json!(data);
                "Transmission cannot read the torrent file"
            }
        };
        let added: Added = match self.call("torrent-add", arguments).await {
            // Its two refusals of what it was given, a v2-only torrent among them. Any other is
            // Transmission's own trouble: the Release waits.
            Err(error) if CANNOT_READ.iter().any(|said| error.message.ends_with(said)) => {
                return Err(refused(unreadable));
            }
            added => added?,
        };
        if let Some(known) = added.added {
            return Ok(ClientDownloadId::new(known.hash));
        }
        // It already has it: ours only with our label, or a later remove would delete another
        // owner's files.
        let held = match added.duplicate {
            Some(known) => self.labeled(&known.hash).await?,
            None => None,
        };
        match held {
            None => Err(OperationError::new(
                ErrorKind::Unavailable,
                "Transmission did not add the torrent",
            )
            .client_state(ClientState::Error)),
            Some(held) if self.is_ours(&held) => Ok(ClientDownloadId::new(held.hash_string)),
            Some(_) => Err(OperationError::new(
                ErrorKind::Conflict,
                format!(
                    "Transmission already has the torrent without the {} label",
                    self.settings.category
                ),
            )),
        }
    }

    async fn download_files(&self, id: &ClientDownloadId) -> Result<DownloadFiles, OperationError> {
        let contents: Contents =
            (self.one(id.as_str(), CONTENTS_FIELDS).await?).ok_or_else(|| gone(id))?;
        let mut root = contents.download_dir.clone();
        if !contents.finished() {
            let folders = self.folders().await?;
            if folders.incomplete_dir_enabled {
                root = folders.incomplete_dir;
            }
        }
        let named = (contents.files.into_iter())
            .map(|file| (file.name, file.length))
            .collect();
        self.paths().files(&root, named).await
    }

    async fn shared(&self, id: &ClientDownloadId) -> Result<bool, OperationError> {
        let folders = self.folders().await?;
        let places = |torrent: &Contents| {
            let mut roots = vec![torrent.download_dir.as_path()];
            // Either while unfinished: a finished torrent reads so too while it is verified.
            if folders.incomplete_dir_enabled && !torrent.finished() {
                roots.push(&folders.incomplete_dir);
            }
            let names = torrent.files.iter().map(|file| file.name.as_str());
            self.paths().places(&roots, names)
        };
        let own: Contents =
            (self.one(id.as_str(), CONTENTS_FIELDS).await?).ok_or_else(|| gone(id))?;
        let ours = places(&own);
        let all: Vec<Known> = self.torrents(None, &["hashString"]).await?;
        let others: Vec<&str> = (all.iter())
            .map(|torrent| torrent.hash.as_str())
            .filter(|hash| *hash != own.hash_string)
            .collect();
        for some in others.chunks(TORRENTS_PER_REQUEST) {
            let read: Vec<Contents> = self.torrents(Some(some), CONTENTS_FIELDS).await?;
            if read.iter().any(|other| !ours.is_disjoint(&places(other))) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn delete(
        &self,
        id: &ClientDownloadId,
        files: RemoveFiles,
    ) -> Result<(), OperationError> {
        // Never another owner's torrent, whatever id the engine holds.
        let held = (self.labeled(id.as_str()).await?).ok_or_else(|| gone(id))?;
        if !self.is_ours(&held) {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!(
                    "Transmission holds {id} without the {} label; Bowerbird leaves it",
                    self.settings.category
                ),
            ));
        }
        let arguments =
            json!({"ids": [id.as_str()], "delete-local-data": files == RemoveFiles::Delete});
        self.call::<Value>("torrent-remove", arguments).await?;
        Ok(())
    }
}

/// What `torrent-add` answers for a file or magnet it cannot use.
const CANNOT_READ: [&str; 2] = ["unrecognized info", "invalid or corrupt torrent file"];

fn gone(id: &ClientDownloadId) -> OperationError {
    OperationError::new(
        ErrorKind::NotFound,
        format!("Transmission has no torrent {id}"),
    )
}

/// Where Transmission at `url` answers calls. `url` is what a person opens: the address alone,
/// or with the path of its web page, `/transmission/web/` unless a proxy or its `rpc-url` says
/// another.
fn rpc_address(url: &str) -> Result<String, url::ParseError> {
    let mut url = url::Url::parse(url)?;
    let path = url.path().trim_end_matches('/');
    let path = path.strip_suffix("/web").unwrap_or(path);
    let path = match path.strip_suffix("/rpc").unwrap_or(path) {
        "" => "/transmission",
        path => path,
    };
    let path = format!("{path}/rpc");
    url.set_path(&path);
    Ok(url.into())
}

/// The arguments of an answer to `method`, or what Transmission says is wrong.
fn succeeded<T>(method: &str, answer: Answer<T>) -> Result<T, OperationError> {
    let error = |message| {
        OperationError::new(ErrorKind::Unavailable, message).client_state(ClientState::Error)
    };
    if answer.result != "success" {
        return Err(error(format!(
            "Transmission refused {method}: {}",
            answer.result
        )));
    }
    (answer.arguments).ok_or_else(|| error(format!("Transmission answered {method} with nothing")))
}

async fn parse<T: DeserializeOwned>(response: Response) -> Result<Answer<T>, OperationError> {
    let body = read_body(response, MAX_LIST_BYTES).await?;
    let unreadable = |error: serde_json::Error| {
        OperationError::new(
            ErrorKind::Unavailable,
            format!("Transmission sent JSON Bowerbird cannot read: {error}"),
        )
        // Down, but an answer: not tried again at start.
        .client_state(ClientState::Down)
    };
    let Answer { result, arguments } =
        serde_json::from_slice::<Answer<Value>>(&body).map_err(unreadable)?;
    // One that failed has no arguments of the kind asked for.
    let arguments = match (result.as_str(), arguments) {
        ("success", Some(arguments)) => {
            Some(serde_json::from_value(arguments).map_err(unreadable)?)
        }
        _ => None,
    };
    Ok(Answer { result, arguments })
}

impl DownloadClient for Transmission {
    fn kind(&self) -> DownloadClientKind {
        DownloadClientKind::Transmission
    }

    fn address(&self) -> String {
        client_address(self.settings.url.as_deref())
    }

    fn add<'a>(
        &'a self,
        _: &'a Release,
        fetched: FetchedLink,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        self.add_fetched(fetched, folder, false).boxed()
    }

    fn add_over_files<'a>(
        &'a self,
        _: &'a Release,
        torrent: &'a TorrentFile,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        self.add_to_check(torrent, folder).boxed()
    }

    fn check_again<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<(), OperationError>> {
        self.check_files(id).boxed()
    }

    /// Its incomplete folder is for every torrent, and no answer says which files of one are there.
    /// A move to the torrent's own folder takes it out only until Transmission restarts.
    fn refuses_partial(&self) -> BoxFuture<'_, Result<Option<String>, OperationError>> {
        async move {
            let on = self.folders().await?.incomplete_dir_enabled;
            Ok(on.then(|| "Partial needs Transmission's incomplete folder turned off".to_owned()))
        }
        .boxed()
    }

    fn start<'a>(&'a self, id: &'a ClientDownloadId) -> BoxFuture<'a, Result<(), OperationError>> {
        self.begin(id).boxed()
    }

    fn ids_of(&self, _: &Release, fetched: &FetchedLink) -> Vec<ClientDownloadId> {
        client_download_id::all_of(fetched)
    }

    fn takes_folder<'a>(&'a self, folder: &'a Path) -> BoxFuture<'a, Result<(), OperationError>> {
        async move { self.paths().theirs(folder).map(|_| ()) }.boxed()
    }

    fn downloads<'a>(
        &'a self,
        ids: &'a [ClientDownloadId],
    ) -> BoxFuture<'a, Result<Vec<ClientDownload>, OperationError>> {
        async move {
            let ids: Vec<&str> = ids.iter().map(ClientDownloadId::as_str).collect();
            self.read(&ids).await
        }
        .boxed()
    }

    fn files<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<DownloadFiles, OperationError>> {
        self.download_files(id).boxed()
    }

    fn shares_files<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<bool, OperationError>> {
        self.shared(id).boxed()
    }

    fn remove<'a>(
        &'a self,
        id: &'a ClientDownloadId,
        files: RemoveFiles,
    ) -> BoxFuture<'a, Result<(), OperationError>> {
        self.delete(id, files).boxed()
    }

    /// Transmission filters by no label: the labels of every torrent, then ours alone in full,
    /// since each peer of each torrent comes with that.
    fn list(&self) -> BoxFuture<'_, Result<Vec<ClientDownload>, OperationError>> {
        async move {
            let all: Vec<Labeled> = self.torrents(None, &["hashString", "labels"]).await?;
            let ours: Vec<&str> = (all.iter())
                .filter(|torrent| self.is_ours(torrent))
                .map(|torrent| torrent.hash_string.as_str())
                .collect();
            self.read(&ours).await
        }
        .boxed()
    }

    fn why_stuck<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<Option<String>, OperationError>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Trackers {
            tracker_stats: Vec<TrackerStats>,
        }
        async move {
            // None when it was removed since the poll: the next poll says it is gone.
            let found: Option<Trackers> = self.one(id.as_str(), &["trackerStats"]).await?;
            Ok(found.and_then(|found| why_stuck(&found.tracker_stats)))
        }
        .boxed()
    }

    fn default_folder(&self) -> BoxFuture<'_, Result<Option<PathBuf>, OperationError>> {
        async move {
            let folders = self.folders().await?;
            self.paths().here(&folders.download_dir).map(Some)
        }
        .boxed()
    }

    /// Transmission has no categories: a program gives its downloads a folder of that name in
    /// the default one, or, with a whole path for `name`, that folder.
    fn category_folder<'a>(
        &'a self,
        name: &'a str,
    ) -> BoxFuture<'a, Result<Option<PathBuf>, OperationError>> {
        async move {
            let folders = self.folders().await?;
            self.paths()
                .here(&folders.download_dir.join(name))
                .map(Some)
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_a_person_opens_leads_to_the_one_that_answers() {
        for (given, rpc) in [
            ("http://t:9091", "http://t:9091/transmission/rpc"),
            ("http://t:9091/", "http://t:9091/transmission/rpc"),
            (
                "http://t:9091/transmission/web/",
                "http://t:9091/transmission/rpc",
            ),
            (
                "http://t:9091/transmission/rpc",
                "http://t:9091/transmission/rpc",
            ),
            (
                "https://home.example/tr/transmission",
                "https://home.example/tr/transmission/rpc",
            ),
            ("https://home.example/own/", "https://home.example/own/rpc"),
        ] {
            assert_eq!(rpc_address(given).unwrap(), rpc, "{given}");
        }
    }
}
