use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, ClientState, DownloadClient, DownloadClientKind,
    DownloadFiles, FetchedLink, RemoveFiles, TorrentFile,
};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{ErrorKind, OperationError, Release, blocking};
use bowerbird_http::{HttpClient, HttpError, MAX_LIST_BYTES, read_body};
use bowerbird_secrets::{Plaintext, SecretUse, Secrets};
use bowerbird_settings::SettingsSection;
use futures::FutureExt;
use futures::future::BoxFuture;
use reqwest::Method;
use reqwest::header::{COOKIE, SET_COOKIE};
use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::client_download_id;
use crate::client_paths::ClientPaths;
use crate::client_text::{base64, client_address, printable};
use crate::deluge::deluge_settings::DelugeSettings;
use crate::deluge::torrent::{
    CONTENTS_FIELDS, Contents, Labeled, TORRENT_FIELDS, Torrent, TrackerStatus,
};

#[derive(Debug, thiserror::Error)]
pub enum DelugeError {
    #[error("deluge.url is not a URL: {0}")]
    Url(url::ParseError),
}

/// With every file of each, an answer about all torrents could pass [`MAX_LIST_BYTES`].
const TORRENTS_PER_REQUEST: usize = 100;

/// The Download client for Deluge 2.0 and later, through its web page: that takes the calls and
/// hands them to the daemon it is connected to.
pub struct Deluge {
    http: HttpClient,
    /// Where it answers calls.
    json: String,
    settings: DelugeSettings,
    secrets: Secrets,
    /// Held across a sign-in, so parallel calls sign in once.
    session: Mutex<Option<Session>>,
    /// It is new enough: asked once.
    checked: AtomicBool,
}

#[derive(Clone)]
struct Session {
    /// `name=value` as Deluge set it.
    cookie: Plaintext,
    /// The password `cookie` was given for: a new one signs in again, so a wrong one never
    /// hides behind the old session.
    signed_in_with: Plaintext,
}

#[derive(Deserialize)]
struct Answer {
    result: Value,
    error: Option<Fault>,
}

#[derive(Deserialize)]
struct Fault {
    code: i64,
    message: String,
}

/// The session is gone: after an hour unused, or a restart of the web page.
const NOT_SIGNED_IN: i64 = 1;
/// No plugin or daemon it knows has the method.
const UNKNOWN_METHOD: i64 = 2;

impl Fault {
    /// Deluge's own sentence out of the Python error around it; `None` for one that quotes a
    /// link.
    fn said(&self) -> Option<&str> {
        let said = match self.message.split_once("'>: ") {
            Some((_, said)) => said.lines().next().unwrap_or_default(),
            None => &self.message,
        };
        printable(said.trim())
    }

    fn of(self, method: &str) -> OperationError {
        let said = self.said().unwrap_or("an error");
        trouble(format!("Deluge refused {method}: {said}"))
    }
}

/// Deluge answers, and fails at its own work.
fn trouble(message: impl Into<String>) -> OperationError {
    OperationError::new(ErrorKind::Unavailable, message).client_state(ClientState::Error)
}

/// Deluge cannot be used until a person changes something in it.
fn unusable(message: &str) -> OperationError {
    OperationError::new(ErrorKind::Unavailable, message).client_state(ClientState::Down)
}

impl Deluge {
    /// `None` when `url` is unset: the client is off.
    pub fn new(
        settings: DelugeSettings,
        http: HttpClient,
        secrets: Secrets,
    ) -> Result<Option<Self>, DelugeError> {
        let Some(url) = &settings.url else {
            return Ok(None);
        };
        url::Url::parse(url).map_err(DelugeError::Url)?;
        Ok(Some(Self {
            http,
            json: format!("{}/json", url.trim_end_matches('/')),
            settings,
            secrets,
            session: Mutex::default(),
            checked: AtomicBool::default(),
        }))
    }

    fn paths(&self) -> ClientPaths<'_> {
        ClientPaths {
            client: "Deluge",
            section: DelugeSettings::KEY,
            mappings: &self.settings.path_mappings,
        }
    }

    /// One request, and with `Set-Cookie` the cookie it gave.
    async fn post(
        &self,
        cookie: Option<&Plaintext>,
        method: &str,
        params: &Value,
    ) -> Result<(Answer, Option<Plaintext>), OperationError> {
        let body = json!({"id": 1, "method": method, "params": params});
        let mut request = self.http.request(Method::POST, &self.json).json(&body);
        if let Some(cookie) = cookie {
            request = request.header(COOKIE, cookie.expose());
        }
        let response = self.http.send(request).await?;
        let status = response.status();
        if !status.is_success() {
            return Err(HttpError::status(response.url(), status).into());
        }
        let cookie = (response.headers().get(SET_COOKIE))
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .map(|value| Plaintext::new(value.to_owned()));
        Ok((parse(&read_body(response, MAX_LIST_BYTES).await?)?, cookie))
    }

    /// The cookie to send, signing in when there is none or it is `stale`. Deluge refuses no
    /// address after wrong passwords, so one is sent each time.
    async fn cookie(&self, stale: Option<&Plaintext>) -> Result<Plaintext, OperationError> {
        let mut session = self.session.lock().await;
        let secret = self.settings.password.as_ref();
        let now = secret.map_or_else(
            || Some(Plaintext::new(String::new())),
            |name| self.secrets.peek(name),
        );
        if let Some(session) = session.as_ref()
            && Some(&session.cookie) != stale
            && Some(&session.signed_in_with) == now.as_ref()
        {
            return Ok(session.cookie.clone());
        }
        *session = None;
        let password = match secret {
            Some(name) => (self.secrets.get(name, SecretUse::part(DelugeSettings::KEY)))
                .ok_or_else(|| {
                    OperationError::new(ErrorKind::Unavailable, format!("Secret {name} is not set"))
                        .with_hint("set Deluge's password on Settings")
                        .client_state(ClientState::Off)
                })?,
            None => Plaintext::new(String::new()),
        };
        let (answer, cookie) = (self.post(None, "auth.login", &json!([password.expose()]))).await?;
        if let Some(fault) = answer.error {
            return Err(fault.of("auth.login"));
        }
        let Some(cookie) = cookie.filter(|_| answer.result == json!(true)) else {
            return Err(OperationError::new(ErrorKind::Unavailable, UNAUTHORIZED)
                .with_hint("check deluge.password")
                .client_state(ClientState::Refused));
        };
        *session = Some(Session {
            cookie: cookie.clone(),
            signed_in_with: password,
        });
        Ok(cookie)
    }

    /// A call the web page answers, or hands on once it is connected. Signs in again once.
    async fn ask(
        &self,
        method: &str,
        params: &Value,
    ) -> Result<Result<Value, Fault>, OperationError> {
        let cookie = self.cookie(None).await?;
        let (mut answer, _) = self.post(Some(&cookie), method, params).await?;
        if (answer.error.as_ref()).is_some_and(|fault| fault.code == NOT_SIGNED_IN) {
            let cookie = self.cookie(Some(&cookie)).await?;
            (answer, _) = self.post(Some(&cookie), method, params).await?;
        }
        Ok(match answer.error {
            Some(fault) => Err(fault),
            None => Ok(answer.result),
        })
    }

    async fn web<T: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
    ) -> Result<T, OperationError> {
        let answer = self.ask(method, &params).await?;
        read(answer.map_err(|fault| fault.of(method))?)
    }

    /// Connects the web page to its daemon where it is not: it is not after a restart of either
    /// until a person opens it, and then never answers a call for the daemon.
    async fn connect(&self) -> Result<(), OperationError> {
        if self.web("web.connected", json!([])).await? {
            return Ok(());
        }
        // Id, address, port and user name of each.
        let hosts: Vec<(String, Value, Value, Value)> =
            self.web("web.get_hosts", json!([])).await?;
        let [(host, ..)] = hosts.as_slice() else {
            return Err(unusable(
                "Deluge's web page is connected to no daemon: connect it in its Connection Manager",
            ));
        };
        self.web::<Value>("web.connect", json!([host])).await?;
        if self.web("web.connected", json!([])).await? {
            return Ok(());
        }
        Err(unusable("Deluge's web page cannot reach its daemon"))
    }

    async fn try_call(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Result<Value, Fault>, OperationError> {
        self.connect().await?;
        if !self.checked.load(Ordering::Relaxed) {
            // One older has no such method. It drops the name an add gives, unsaid.
            match self.ask("daemon.get_version", &json!([])).await? {
                Err(fault) if fault.code == UNKNOWN_METHOD => {
                    return Err(unusable(
                        "This Deluge is too old: it needs version 2.0 or later",
                    ));
                }
                version => version.map_err(|fault| fault.of("daemon.get_version"))?,
            };
            self.checked.store(true, Ordering::Relaxed);
        }
        self.ask(method, &params).await
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
    ) -> Result<T, OperationError> {
        let answer = self.try_call(method, params).await?;
        read(answer.map_err(|fault| fault.of(method))?)
    }

    /// Every label Deluge has. Only its Label plugin keeps them, which is off at first.
    async fn labels(&self) -> Result<Vec<String>, OperationError> {
        // Turned off, it answers its own calls until the daemon restarts, and no torrent shows a
        // label.
        let plugins: Vec<String> = self.call("core.get_enabled_plugins", json!([])).await?;
        if !plugins.iter().any(|plugin| plugin == "Label") {
            return Err(unusable(
                "Deluge's Label plugin is off: turn it on under Plugins in its Preferences",
            ));
        }
        self.call("label.get_labels", json!([])).await
    }

    /// The torrents `filter` leaves, by id.
    async fn torrents<T: DeserializeOwned>(
        &self,
        filter: Value,
        fields: &[&str],
    ) -> Result<BTreeMap<String, T>, OperationError> {
        self.call("core.get_torrents_status", json!([filter, fields]))
            .await
    }

    async fn read(&self, filter: Value) -> Result<Vec<ClientDownload>, OperationError> {
        let torrents: BTreeMap<String, Torrent> = self.torrents(filter, TORRENT_FIELDS).await?;
        Ok((torrents.into_iter())
            .map(|(id, torrent)| torrent.client_download(id))
            .collect())
    }

    async fn one<T: DeserializeOwned>(
        &self,
        id: &str,
        fields: &[&str],
    ) -> Result<Option<T>, OperationError> {
        let mut found = self.torrents(json!({"id": [id]}), fields).await?;
        Ok(found.remove(id))
    }

    fn is_ours(&self, torrent: &Labeled) -> bool {
        torrent.label == self.settings.category
    }

    /// The end of the name a torrent has from the add to its label.
    fn mark(&self) -> String {
        format!(" [{}]", self.settings.category)
    }

    async fn labeled(&self, id: &str) -> Result<Option<Labeled>, OperationError> {
        // Without the plugin no torrent has a `label`.
        self.labels().await?;
        self.one(id, &["label", "name"]).await
    }

    /// With no such folder it downloads nothing and never says why. One missing here too it can
    /// make itself.
    async fn has_folder(&self, folder: &Path) -> Result<(), OperationError> {
        let here = folder.to_owned();
        let theirs = self.paths().theirs(folder)?;
        if blocking(move || here.is_dir()).await?
            && self
                .call::<i64>("core.get_free_space", json!([theirs.to_string_lossy()]))
                .await?
                < 0
        {
            return Err(
                trouble(format!("Deluge has no folder {}", theirs.display()))
                    .with_hint("correct deluge.path_mappings, or make the folder there"),
            );
        }
        Ok(())
    }

    async fn add_fetched(
        &self,
        release: &Release,
        fetched: FetchedLink,
        folder: &Path,
        paused: bool,
    ) -> Result<ClientDownloadId, OperationError> {
        let folder = self.paths().theirs(folder)?;
        let refused = |message| OperationError::new(ErrorKind::InvalidInput, message);
        // An add takes no label, so its name says whose it is until it has one.
        let mut options = json!({
            "download_location": folder.to_string_lossy(),
            "name": format!("{}{}", release.name, self.mark()),
            "move_completed": false,
        });
        // Left out otherwise: Deluge's own setting says whether it starts.
        if paused {
            options["add_paused"] = json!(true);
        }
        // The last is the name it keeps: an empty one is the torrent's own, which a magnet has not
        // got yet.
        let (method, params, unreadable, name) = match &fetched {
            FetchedLink::Magnet(magnet) => {
                client_download_id::from_magnet(magnet.expose())
                    .ok_or_else(|| refused("the magnet has no info hash"))?;
                (
                    "core.add_torrent_magnet",
                    json!([magnet.expose(), options]),
                    "Deluge cannot read the magnet",
                    release.name.as_str(),
                )
            }
            FetchedLink::Torrent(torrent) => {
                let read = client_download_id::reading(torrent, |torrent| {
                    client_download_id::from_torrent(torrent).map(|id| (id, base64(torrent)))
                });
                let (id, data) =
                    (read.await?).ok_or_else(|| refused("the link is not a torrent file"))?;
                (
                    "core.add_torrent_file",
                    json!([format!("{id}.torrent"), data, options]),
                    "Deluge cannot read the torrent file",
                    "",
                )
            }
        };
        if !self.labels().await?.contains(&self.settings.category) {
            self.call::<Value>("label.add", json!([self.settings.category]))
                .await?;
        }
        let known = match self.try_call(method, params).await? {
            Ok(id) => {
                let id: Option<String> = read(id)?;
                let id = id.ok_or_else(|| trouble("Deluge did not add the torrent"))?;
                return self.label(id, name).await;
            }
            Err(fault) if CANNOT_READ.iter().any(|said| fault.message.contains(said)) => {
                return Err(refused(unreadable));
            }
            Err(fault) => match held(&fault.message) {
                Some(id) => id.to_owned(),
                None => return Err(fault.of(method)),
            },
        };
        // It already has it: ours only with our mark, or a later remove would delete another
        // owner's files.
        match self.labeled(&known).await? {
            None => Err(trouble("Deluge did not add the torrent")),
            // Added before a restart that came before the label.
            Some(held) if held.name.ends_with(&self.mark()) => self.label(known, name).await,
            Some(held) if self.is_ours(&held) => Ok(ClientDownloadId::new(known)),
            Some(_) => Err(OperationError::new(
                ErrorKind::Conflict,
                format!(
                    "Deluge already has the torrent without the {} label",
                    self.settings.category
                ),
            )),
        }
    }

    async fn add_to_check(
        &self,
        release: &Release,
        torrent: &TorrentFile,
        folder: &Path,
    ) -> Result<ClientDownloadId, OperationError> {
        let upload = FetchedLink::Torrent(torrent.clone());
        let id = self.add_fetched(release, upload, folder, true).await?;
        self.check_files(&id).await?;
        Ok(id)
    }

    /// Deluge starts a torrent for its check and stops it after. One it restarted in the middle of
    /// goes on by itself, so it may fetch next to nothing until [`Self::begin`].
    async fn check_files(&self, id: &ClientDownloadId) -> Result<(), OperationError> {
        self.limit(id, ONE_BYTE_A_SECOND).await?;
        self.call::<Value>("core.force_recheck", json!([[id.as_str()]]))
            .await?;
        Ok(())
    }

    async fn begin(&self, id: &ClientDownloadId) -> Result<(), OperationError> {
        self.labeled(id.as_str()).await?.ok_or_else(|| gone(id))?;
        self.limit(id, NO_LIMIT).await?;
        self.call::<Value>("core.resume_torrent", json!([id.as_str()]))
            .await?;
        Ok(())
    }

    /// `speed` is in KiB a second.
    async fn limit(&self, id: &ClientDownloadId, speed: f64) -> Result<(), OperationError> {
        let options = json!([[id.as_str()], {"max_download_speed": speed}]);
        self.call::<Value>("core.set_torrent_options", options)
            .await?;
        Ok(())
    }

    /// Labels a torrent this added, then takes the mark off its name.
    async fn label(&self, id: String, name: &str) -> Result<ClientDownloadId, OperationError> {
        self.call::<Value>("label.set_torrent", json!([id, self.settings.category]))
            .await?;
        self.call::<Value>("core.set_torrent_options", json!([[id], {"name": name}]))
            .await?;
        Ok(ClientDownloadId::new(id))
    }

    async fn download_files(&self, id: &ClientDownloadId) -> Result<DownloadFiles, OperationError> {
        let contents: Contents =
            (self.one(id.as_str(), CONTENTS_FIELDS).await?).ok_or_else(|| gone(id))?;
        let named = (contents.files.into_iter())
            .map(|file| (file.path, file.size))
            .collect();
        self.paths().files(&contents.download_location, named).await
    }

    async fn shared(&self, id: &ClientDownloadId) -> Result<bool, OperationError> {
        let places = |torrent: &Contents| {
            let names = torrent.files.iter().map(|file| file.path.as_str());
            self.paths().places(&[&torrent.download_location], names)
        };
        let own: Contents =
            (self.one(id.as_str(), CONTENTS_FIELDS).await?).ok_or_else(|| gone(id))?;
        let ours = places(&own);
        let all: BTreeMap<String, IgnoredAny> = self.torrents(json!({}), &["hash"]).await?;
        let others: Vec<&String> = all.keys().filter(|hash| *hash != id.as_str()).collect();
        for some in others.chunks(TORRENTS_PER_REQUEST) {
            let read: BTreeMap<String, Contents> =
                self.torrents(json!({"id": some}), CONTENTS_FIELDS).await?;
            if read.values().any(|other| !ours.is_disjoint(&places(other))) {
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
                    "Deluge holds {id} without the {} label; Bowerbird leaves it",
                    self.settings.category
                ),
            ));
        }
        let params = json!([id.as_str(), files == RemoveFiles::Delete]);
        if self.call("core.remove_torrent", params).await? {
            return Ok(());
        }
        Err(trouble("Deluge did not remove the torrent"))
    }

    async fn default_location(&self) -> Result<PathBuf, OperationError> {
        self.call("core.get_config_value", json!(["download_location"]))
            .await
    }

    /// Where a torrent with the label `name` ends up; `None` when Deluge has no such label.
    async fn label_location(&self, name: &str) -> Result<Option<PathBuf>, OperationError> {
        if !self.labels().await?.iter().any(|label| label == name) {
            return Ok(None);
        }
        let options: LabelOptions = self.call("label.get_options", json!([name])).await?;
        if options.apply_move_completed && options.move_completed {
            return Ok(Some(options.move_completed_path));
        }
        self.default_location().await.map(Some)
    }
}

/// Of a label's own settings, only these.
#[derive(Deserialize)]
struct LabelOptions {
    apply_move_completed: bool,
    move_completed: bool,
    move_completed_path: PathBuf,
}

/// The least Deluge can be told: 0 is no limit.
const ONE_BYTE_A_SECOND: f64 = 1.0 / 1024.0;
const NO_LIMIT: f64 = -1.0;

/// What an add answers for a file or magnet it cannot use.
const CANNOT_READ: [&str; 2] = [
    "Unable to add torrent, decoding filedump failed",
    "Unable to add magnet, invalid magnet info",
];

/// The id in what an add answers for a torrent Deluge has.
fn held(message: &str) -> Option<&str> {
    let (_, rest) = message.split_once("Torrent already in session (")?;
    rest.split_once(')').map(|(id, _)| id)
}

fn gone(id: &ClientDownloadId) -> OperationError {
    OperationError::new(ErrorKind::NotFound, format!("Deluge has no torrent {id}"))
}

fn unreadable(error: serde_json::Error) -> OperationError {
    // Down, but an answer: not tried again at start.
    unusable(&format!("Deluge sent JSON Bowerbird cannot read: {error}"))
}

fn parse(body: &[u8]) -> Result<Answer, OperationError> {
    serde_json::from_slice(body).map_err(unreadable)
}

fn read<T: DeserializeOwned>(result: Value) -> Result<T, OperationError> {
    serde_json::from_value(result).map_err(unreadable)
}

impl DownloadClient for Deluge {
    fn kind(&self) -> DownloadClientKind {
        DownloadClientKind::Deluge
    }

    fn address(&self) -> String {
        client_address(self.settings.url.as_deref())
    }

    fn add<'a>(
        &'a self,
        release: &'a Release,
        fetched: FetchedLink,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        self.add_fetched(release, fetched, folder, false).boxed()
    }

    fn add_over_files<'a>(
        &'a self,
        release: &'a Release,
        torrent: &'a TorrentFile,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        self.add_to_check(release, torrent, folder).boxed()
    }

    fn check_again<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<(), OperationError>> {
        self.check_files(id).boxed()
    }

    fn start<'a>(&'a self, id: &'a ClientDownloadId) -> BoxFuture<'a, Result<(), OperationError>> {
        self.begin(id).boxed()
    }

    fn ids_of(&self, _: &Release, fetched: &FetchedLink) -> Vec<ClientDownloadId> {
        client_download_id::all_of(fetched)
    }

    fn takes_folder<'a>(&'a self, folder: &'a Path) -> BoxFuture<'a, Result<(), OperationError>> {
        self.has_folder(folder).boxed()
    }

    fn downloads<'a>(
        &'a self,
        ids: &'a [ClientDownloadId],
    ) -> BoxFuture<'a, Result<Vec<ClientDownload>, OperationError>> {
        self.read(json!({"id": ids})).boxed()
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

    fn list(&self) -> BoxFuture<'_, Result<Vec<ClientDownload>, OperationError>> {
        async move {
            // With the plugin off, no torrent would match, and none would seem to be there.
            self.labels().await?;
            self.read(json!({"label": self.settings.category})).await
        }
        .boxed()
    }

    fn why_stuck<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<Option<String>, OperationError>> {
        async move {
            // None when it was removed since the poll: the next poll says it is gone.
            let fields = ["tracker_status", "total_seeds"];
            let found: Option<TrackerStatus> = self.one(id.as_str(), &fields).await?;
            Ok(found.and_then(|found| found.why_stuck()))
        }
        .boxed()
    }

    fn default_folder(&self) -> BoxFuture<'_, Result<Option<PathBuf>, OperationError>> {
        async move {
            let folder = self.default_location().await?;
            self.paths().here(&folder).map(Some)
        }
        .boxed()
    }

    /// The folder of the label `name`, or, with a whole path for `name`, that folder.
    fn category_folder<'a>(
        &'a self,
        name: &'a str,
    ) -> BoxFuture<'a, Result<Option<PathBuf>, OperationError>> {
        async move {
            let folder = match Path::new(name) {
                folder if folder.is_absolute() => Some(folder.to_owned()),
                _ => self.label_location(name).await?,
            };
            folder.map(|folder| self.paths().here(&folder)).transpose()
        }
        .boxed()
    }
}
