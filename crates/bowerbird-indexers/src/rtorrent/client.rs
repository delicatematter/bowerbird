use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, ClientState, DownloadClient, DownloadClientKind,
    DownloadFiles, FetchedLink, RemoveFiles, TorrentFile,
};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{ErrorKind, OperationError, Release, blocking, confined};
use bowerbird_http::{HttpClient, HttpError, MAX_LIST_BYTES, read_body};
use bowerbird_secrets::{Plaintext, SecretUse, Secrets};
use bowerbird_settings::SettingsSection;
use futures::FutureExt;
use futures::future::BoxFuture;
use reqwest::header::CONTENT_TYPE;
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::client_download_id;
use crate::client_paths::ClientPaths;
use crate::client_text::client_address;
use crate::rtorrent::rtorrent_settings::RTorrentSettings;
use crate::rtorrent::torrent::{
    PLACE_FIELDS, Place, TORRENT_FIELDS, TRACKER_FIELDS, Torrent, Tracker, object, quoted,
    why_stuck,
};
use crate::rtorrent::xml_rpc::{self, Fault, Param};

#[derive(Debug, thiserror::Error)]
pub enum RTorrentError {
    #[error("rtorrent.url is not a URL: {0}")]
    Url(url::ParseError),
}

/// The label of a torrent, which its web pages show too.
const LABEL: &str = "d.custom1";

/// An add answers before the torrent is there, and says nothing of one rTorrent cannot use: how
/// often to look for it, and how long between two looks.
const LOOKS: usize = 10;
const BETWEEN_LOOKS: Duration = Duration::from_millis(200);

/// With every file of each, an answer about all torrents could pass [`MAX_LIST_BYTES`]. A question
/// about more would pass 512 KB, the most an older rTorrent takes unless told otherwise.
const TORRENTS_PER_REQUEST: usize = 100;

/// The Download client for rTorrent 0.9.8 and later, through the web server in front of it.
pub struct RTorrent {
    http: HttpClient,
    /// Where it answers calls.
    rpc: String,
    settings: RTorrentSettings,
    secrets: Secrets,
}

/// rTorrent answers, and fails at its own work.
fn trouble(message: impl Into<String>) -> OperationError {
    OperationError::new(ErrorKind::Unavailable, message).client_state(ClientState::Error)
}

/// Makes the Download's own folder, open to whom the folder that holds it is: rTorrent can run as
/// another user.
fn make_folder(folder: &Path) -> io::Result<()> {
    match fs::create_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        made => made?,
    }
    let holder = folder.parent().and_then(|holder| fs::metadata(holder).ok());
    // Some shares take no mode. The folder is there all the same.
    if let Some(Err(error)) = holder.map(|holder| fs::set_permissions(folder, holder.permissions()))
    {
        tracing::debug!(folder = %folder.display(), %error, "setting a download's folder's mode");
    }
    Ok(())
}

fn unreadable() -> OperationError {
    // Down, but an answer: not tried again at start.
    OperationError::new(
        ErrorKind::Unavailable,
        "rTorrent sent no XML-RPC answer Bowerbird can read",
    )
    .with_hint(
        "check rtorrent.url: it is where rTorrent answers XML-RPC, like http://rtorrent:8000/RPC2",
    )
    .client_state(ClientState::Down)
}

impl Fault {
    fn of(self, method: &str) -> OperationError {
        trouble(format!("rTorrent refused {method}: {}", self.0))
    }

    /// `Could not find info-hash.` up to 0.9.8, `…: info-hash not found` later.
    fn no_torrent(&self) -> bool {
        self.0.contains("info-hash")
    }

    /// `XML-RPC request too large. …` up to 0.9.8, `Content size exceeds maximum XML-RPC limit`
    /// later.
    fn too_large(&self) -> bool {
        self.0.contains("XML-RPC request too large") || self.0.contains("maximum XML-RPC limit")
    }
}

impl RTorrent {
    /// `None` when `url` is unset: the client is off.
    pub fn new(
        settings: RTorrentSettings,
        http: HttpClient,
        secrets: Secrets,
    ) -> Result<Option<Self>, RTorrentError> {
        let Some(url) = &settings.url else {
            return Ok(None);
        };
        Ok(Some(Self {
            http,
            rpc: rpc_address(url).map_err(RTorrentError::Url)?,
            settings,
            secrets,
        }))
    }

    fn paths(&self) -> ClientPaths<'_> {
        ClientPaths {
            client: "rTorrent",
            section: RTorrentSettings::KEY,
            mappings: &self.settings.path_mappings,
        }
    }

    /// The user name and password to send; `None` when neither is set.
    fn sign_in(&self) -> Result<Option<(&str, Plaintext)>, OperationError> {
        let username = (self.settings.username.as_deref()).filter(|name| !name.trim().is_empty());
        let password = match &self.settings.password {
            Some(name) => {
                let known = (self.secrets).get(name, SecretUse::part(RTorrentSettings::KEY));
                Some(known.ok_or_else(|| {
                    OperationError::new(ErrorKind::Unavailable, format!("Secret {name} is not set"))
                        .with_hint("set rTorrent's password on Settings")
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

    async fn try_call(
        &self,
        method: &str,
        params: &[Param<'_>],
    ) -> Result<Result<Value, Fault>, OperationError> {
        // It answers no request of another type.
        let mut request = (self.http.request(Method::POST, &self.rpc))
            .header(CONTENT_TYPE, "text/xml")
            .body(xml_rpc::call(method, params));
        if let Some((username, password)) = &self.sign_in()? {
            request = request.basic_auth(username, Some(password.expose()));
        }
        let response = self.http.send(request).await?;
        let status = response.status();
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(OperationError::new(ErrorKind::Unavailable, UNAUTHORIZED)
                .with_hint("check rtorrent.username and rtorrent.password")
                .client_state(ClientState::Refused));
        }
        if status == StatusCode::PAYLOAD_TOO_LARGE && method.starts_with("load.") {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "the torrent file is larger than rTorrent's web server takes",
            )
            .with_hint("raise the web server's limit, such as nginx's client_max_body_size"));
        }
        if !status.is_success() {
            return Err(HttpError::status(response.url(), status).into());
        }
        let body = read_body(response, MAX_LIST_BYTES).await?;
        // Its tree cannot cross an await.
        xml_rpc::answer(&body).ok_or_else(unreadable)
    }

    async fn call(&self, method: &str, params: &[Param<'_>]) -> Result<Value, OperationError> {
        let answer = self.try_call(method, params).await?;
        answer.map_err(|fault| fault.of(method))
    }

    /// What each of `fields` answers for each torrent of `ids`, in one call; `None` for one it
    /// does not have.
    async fn ask<T: DeserializeOwned>(
        &self,
        ids: &[&str],
        fields: &[&str],
    ) -> Result<Vec<Option<T>>, OperationError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let calls: Vec<(&str, Vec<&str>)> = (ids.iter())
            .flat_map(|id| fields.iter().map(move |field| (*field, vec![*id])))
            .collect();
        let answer = self
            .call("system.multicall", &[Param::Calls(&calls)])
            .await?;
        let mut answers = xml_rpc::answers(answer).ok_or_else(unreadable)?.into_iter();
        let mut torrents = Vec::with_capacity(ids.len());
        for _ in ids {
            let answers: Vec<_> = answers.by_ref().take(fields.len()).collect();
            if answers.len() != fields.len() {
                return Err(unreadable());
            }
            let torrent = match answers.into_iter().collect::<Result<Vec<_>, _>>() {
                Ok(values) => Some(read(object(fields, values))?),
                Err(fault) if fault.no_torrent() => None,
                Err(fault) => return Err(fault.of("system.multicall")),
            };
            torrents.push(torrent);
        }
        Ok(torrents)
    }

    /// Where the files of each torrent of `ids` may be; none for one rTorrent does not have.
    async fn places(&self, ids: &[&str]) -> Result<Vec<HashSet<PathBuf>>, OperationError> {
        let calls: Vec<(&str, Vec<&str>)> = (ids.iter())
            .flat_map(|id| {
                [
                    ("d.directory", vec![*id]),
                    ("f.multicall", vec![*id, "", "f.path="]),
                ]
            })
            .collect();
        let answer = self
            .call("system.multicall", &[Param::Calls(&calls)])
            .await?;
        let answers = xml_rpc::answers(answer).ok_or_else(unreadable)?;
        if answers.len() != calls.len() {
            return Err(unreadable());
        }
        let mut answers = answers.into_iter();
        let mut places = Vec::with_capacity(ids.len());
        while let (Some(folder), Some(files)) = (answers.next(), answers.next()) {
            places.push(match (folder, files) {
                (Ok(folder), Ok(files)) => {
                    let (folder, files): (PathBuf, Vec<(String,)>) = (read(folder)?, read(files)?);
                    let names = files.iter().map(|(name,)| name.as_str());
                    self.paths().places(&[&folder], names)
                }
                (Err(fault), _) | (_, Err(fault)) if fault.no_torrent() => HashSet::new(),
                (Err(fault), _) | (_, Err(fault)) => return Err(fault.of("system.multicall")),
            });
        }
        Ok(places)
    }

    async fn shared(&self, id: &ClientDownloadId) -> Result<bool, OperationError> {
        let own = theirs(id);
        let params = ["", "main", "d.hash="].map(Param::Text);
        let all: Vec<(String,)> = read(self.call("d.multicall2", &params).await?)?;
        let (ours, others): (Vec<&str>, Vec<&str>) =
            (all.iter().map(|(hash,)| hash.as_str())).partition(|hash| *hash == own);
        if ours.is_empty() {
            return Err(gone(id));
        }
        let ours: HashSet<PathBuf> = self.places(&ours).await?.into_iter().flatten().collect();
        for some in others.chunks(TORRENTS_PER_REQUEST) {
            let theirs = self.places(some).await?;
            if theirs.iter().any(|places| !ours.is_disjoint(places)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn read(&self, ids: &[&str]) -> Result<Vec<ClientDownload>, OperationError> {
        let mut torrents: Vec<Option<Torrent>> = Vec::with_capacity(ids.len());
        for some in ids.chunks(TORRENTS_PER_REQUEST) {
            torrents.extend(self.ask(some, TORRENT_FIELDS).await?);
        }
        let known = |(id, torrent): (&&str, Option<Torrent>)| {
            Some(torrent?.client_download(ClientDownloadId::new(id.to_ascii_lowercase())))
        };
        Ok(ids.iter().zip(torrents).filter_map(known).collect())
    }

    /// The torrent's label, empty with none; `None` when rTorrent does not have it.
    async fn label(&self, id: &ClientDownloadId) -> Result<Option<String>, OperationError> {
        match self.try_call(LABEL, &[Param::Text(&theirs(id))]).await? {
            Ok(label) => read(label).map(Some),
            Err(fault) if fault.no_torrent() => Ok(None),
            Err(fault) => Err(fault.of(LABEL)),
        }
    }

    fn not_ours(&self, said: &str) -> OperationError {
        let label = &self.settings.category;
        OperationError::new(
            ErrorKind::Conflict,
            format!("{said} without the {label} label"),
        )
    }

    fn folder_there(&self, folder: &Path) -> Result<String, OperationError> {
        let theirs = self.paths().theirs(folder)?;
        theirs.to_str().map(str::to_owned).ok_or_else(|| {
            trouble(format!(
                "rTorrent takes no folder named {}",
                theirs.display()
            ))
        })
    }

    /// It makes the folder a torrent names and none above it, and an older one stops without a word
    /// where one is missing.
    async fn has_folder(&self, folder: &Path) -> Result<(), OperationError> {
        self.folder_there(folder)?;
        let here = folder.to_owned();
        if !blocking(move || here.is_dir()).await? {
            return Err(trouble(format!("no folder there: {}", folder.display()))
                .with_hint("make it, or correct the media path's download_folder"));
        }
        Ok(())
    }

    async fn add_fetched(
        &self,
        fetched: FetchedLink,
        folder: &Path,
        stopped: bool,
    ) -> Result<ClientDownloadId, OperationError> {
        let theirs = self.folder_there(folder)?;
        let refused = |message| OperationError::new(ErrorKind::InvalidInput, message);
        // rTorrent would read a text that is no magnet as a URL or a file of its own.
        let (method, link, id, unreadable) = match &fetched {
            FetchedLink::Magnet(magnet) => {
                client_download_id::from_magnet(magnet.expose())
                    .ok_or_else(|| refused("the magnet has no info hash"))?;
                (
                    "load.start",
                    Param::Text(magnet.expose()),
                    // One with only a v2 hash ends an older rTorrent.
                    client_download_id::v1_from_magnet(magnet.expose()),
                    "rTorrent cannot read the magnet",
                )
            }
            FetchedLink::Torrent(torrent) => {
                let ids = client_download_id::reading(torrent, |torrent| {
                    client_download_id::from_torrent(torrent)
                        .map(|_| client_download_id::v1_from_torrent(torrent))
                });
                let v1 = (ids.await?).ok_or_else(|| refused("the link is not a torrent file"))?;
                (
                    if stopped {
                        "load.raw"
                    } else {
                        "load.raw_start"
                    },
                    Param::Data(&torrent.0),
                    v1,
                    "rTorrent cannot read the torrent file",
                )
            }
        };
        let id = id.ok_or_else(|| refused(unreadable))?;
        // An add of one it has changes nothing and says nothing. Ours only with our label, or a
        // later remove would delete another owner's files.
        match self.label(&id).await? {
            Some(label) if label == self.settings.category => return Ok(id),
            Some(_) => return Err(self.not_ours("rTorrent already has the torrent")),
            None => {}
        }
        let own = folder.to_owned();
        if let Err(error) = blocking(move || make_folder(&own)).await? {
            return Err(trouble(format!("making {}: {error}", folder.display()))
                .with_hint("let Bowerbird write in the media path's download_folder"));
        }
        let (label, folder) = (
            quoted("d.custom1.set", &self.settings.category),
            quoted("d.directory.set", &theirs),
        );
        // The first names a torrent the add is for: none.
        let params = [
            Param::Text(""),
            link,
            Param::Text(&label),
            Param::Text(&folder),
        ];
        match self.try_call(method, &params).await? {
            Ok(_) => {}
            // The fault of this torrent file alone: the other adds go on.
            Err(fault) if fault.too_large() => {
                return Err(refused("the torrent file is larger than rTorrent takes")
                    .with_hint("raise network.xmlrpc.size_limit in rtorrent.rc"));
            }
            Err(fault) => return Err(fault.of(method)),
        }
        for look in 0..LOOKS {
            if look > 0 {
                tokio::time::sleep(BETWEEN_LOOKS).await;
            }
            if self.label(&id).await?.is_some() {
                return Ok(id);
            }
        }
        Err(refused(unreadable))
    }

    async fn add_to_check(
        &self,
        torrent: &TorrentFile,
        folder: &Path,
    ) -> Result<ClientDownloadId, OperationError> {
        let upload = FetchedLink::Torrent(torrent.clone());
        let id = self.add_fetched(upload, folder, true).await?;
        self.on_one("d.check_hash", &id).await?;
        Ok(id)
    }

    /// A command that takes the torrent alone.
    async fn on_one(&self, method: &str, id: &ClientDownloadId) -> Result<(), OperationError> {
        match self.try_call(method, &[Param::Text(&theirs(id))]).await? {
            Ok(_) => Ok(()),
            Err(fault) if fault.no_torrent() => Err(gone(id)),
            Err(fault) => Err(fault.of(method)),
        }
    }

    async fn download_files(&self, id: &ClientDownloadId) -> Result<DownloadFiles, OperationError> {
        let (magnet, mut files) = self.on_disk(id).await?;
        if magnet {
            files.files.clear();
        }
        Ok(files)
    }

    /// Whether it is a magnet without its file list, and every file rTorrent writes for it.
    async fn on_disk(
        &self,
        id: &ClientDownloadId,
    ) -> Result<(bool, DownloadFiles), OperationError> {
        let theirs = theirs(id);
        let place: Option<Place> = self.ask(&[&theirs], PLACE_FIELDS).await?.pop().flatten();
        let place = place.ok_or_else(|| gone(id))?;
        let params = ["", "f.path=", "f.size_bytes="].map(Param::Text);
        let params: Vec<_> = [Param::Text(&theirs)].into_iter().chain(params).collect();
        let files = read(self.call("f.multicall", &params).await?)?;
        let magnet = place.magnet != 0;
        let (folder, files) = place.saved(files);
        Ok((magnet, self.paths().files(&folder, files).await?))
    }

    /// rTorrent deletes no files, so Bowerbird does: those the torrent names, once rTorrent has
    /// closed them, and the torrent last, so one cut short is done again.
    async fn delete(
        &self,
        id: &ClientDownloadId,
        files: RemoveFiles,
    ) -> Result<(), OperationError> {
        // Never another owner's torrent, whatever id the engine holds.
        let label = (self.label(id).await?).ok_or_else(|| gone(id))?;
        if label != self.settings.category {
            return Err(self.not_ours(&format!("rTorrent holds {id}")));
        }
        let theirs = theirs(id);
        if files == RemoveFiles::Delete {
            let (_, files) = self.on_disk(id).await?;
            self.call("d.close", &[Param::Text(&theirs)]).await?;
            blocking(move || delete_files(&files)).await??;
        }
        self.call("d.erase", &[Param::Text(&theirs)]).await?;
        Ok(())
    }

    /// Whether rTorrent moves a torrent when its download finishes. That is a command of its config
    /// or of ruTorrent's, on the event itself or in a method the event calls.
    async fn moves_finished(&self) -> Result<bool, OperationError> {
        let event = [Param::Text(""), Param::Text("event.download.finished")];
        let mut commands = self.call("method.get", &event).await?;
        let mut seen = BTreeSet::new();
        for _ in 0..DEEPEST_METHOD {
            let mut names = BTreeSet::new();
            words(&commands, &mut names);
            if MOVES.iter().any(|moves| names.contains(*moves)) {
                return Ok(true);
            }
            let new: Vec<String> = names.difference(&seen).cloned().collect();
            if new.is_empty() {
                break;
            }
            let calls: Vec<(&str, Vec<&str>)> = (new.iter())
                .map(|name| ("method.get", vec!["", name.as_str()]))
                .collect();
            let answer = (self.call("system.multicall", &[Param::Calls(&calls)])).await?;
            let answers = xml_rpc::answers(answer).ok_or_else(unreadable)?;
            // A fault is a word that is no method of a person's: rTorrent's own have no text.
            commands = answers.into_iter().filter_map(Result::ok).collect();
            seen.extend(new);
        }
        Ok(false)
    }

    /// `None` when it is not a whole path: of rTorrent's own working folder.
    async fn default_location(&self) -> Result<Option<PathBuf>, OperationError> {
        let folder: PathBuf = read(self.call("directory.default", &[]).await?)?;
        Ok(folder.is_absolute().then_some(folder))
    }
}

/// What moves a torrent. `d.set_*` are the names of old configs.
const MOVES: [&str; 5] = [
    "d.directory.set",
    "d.directory_base.set",
    "d.set_directory",
    "d.set_directory_base",
    "mv",
];

/// Methods that call each other are followed this far.
const DEEPEST_METHOD: usize = 8;

/// Every word in the commands that could name one.
fn words(commands: &Value, into: &mut BTreeSet<String>) {
    match commands {
        Value::String(text) => {
            let named = |letter: char| letter.is_ascii_alphanumeric() || "._".contains(letter);
            let words = text.split(|letter| !named(letter));
            let words = words.filter(|word| word.contains(|c: char| c.is_ascii_alphabetic()));
            into.extend(words.map(str::to_owned));
        }
        Value::Array(parts) => parts.iter().for_each(|part| words(part, into)),
        Value::Object(handlers) => handlers.values().for_each(|part| words(part, into)),
        _ => {}
    }
}

/// Deletes the files, and the folders that leaves empty.
fn delete_files(download: &DownloadFiles) -> Result<(), OperationError> {
    let root = &download.save_path;
    for file in &download.files {
        confined::remove_file(root, &file.path).map_err(|error| {
            trouble(format!(
                "Bowerbird cannot delete {}: {error}",
                file.path.display()
            ))
            .with_hint(
                "let Bowerbird write in the download folder: rTorrent deletes no files itself",
            )
        })?;
    }
    for folder in download.files.iter().filter_map(|file| file.path.parent()) {
        confined::remove_empty_dirs(root, folder);
    }
    Ok(())
}

/// `id` as rTorrent writes it.
fn theirs(id: &ClientDownloadId) -> String {
    id.as_str().to_ascii_uppercase()
}

fn gone(id: &ClientDownloadId) -> OperationError {
    OperationError::new(ErrorKind::NotFound, format!("rTorrent has no torrent {id}"))
}

fn read<T: DeserializeOwned>(value: Value) -> Result<T, OperationError> {
    serde_json::from_value(value).map_err(|_| unreadable())
}

/// Where rTorrent at `url` answers calls: at `/RPC2`, unless `url` has a path.
fn rpc_address(url: &str) -> Result<String, url::ParseError> {
    let mut url = url::Url::parse(url)?;
    if url.path().trim_end_matches('/').is_empty() {
        url.set_path("/RPC2");
    }
    Ok(url.into())
}

impl DownloadClient for RTorrent {
    fn kind(&self) -> DownloadClientKind {
        DownloadClientKind::RTorrent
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
        self.on_one("d.check_hash", id).boxed()
    }

    /// The event is for every torrent, and nothing on one torrent keeps it from being moved.
    fn refuses_partial(&self) -> BoxFuture<'_, Result<Option<String>, OperationError>> {
        async move {
            let moves = self.moves_finished().await?;
            Ok(moves.then(|| {
                "Partial needs rTorrent's move of finished downloads \
                 (event.download.finished) turned off"
                    .to_owned()
            }))
        }
        .boxed()
    }

    fn start<'a>(&'a self, id: &'a ClientDownloadId) -> BoxFuture<'a, Result<(), OperationError>> {
        self.on_one("d.start", id).boxed()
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
        async move {
            let ids: Vec<String> = ids.iter().map(theirs).collect();
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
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

    /// The label of every torrent, then ours alone in full.
    fn list(&self) -> BoxFuture<'_, Result<Vec<ClientDownload>, OperationError>> {
        async move {
            let params = ["", "main", "d.hash=", "d.custom1="].map(Param::Text);
            let all: Vec<(String, String)> = read(self.call("d.multicall2", &params).await?)?;
            let ours: Vec<&str> = (all.iter())
                .filter(|(_, label)| *label == self.settings.category)
                .map(|(id, _)| id.as_str())
                .collect();
            self.read(&ours).await
        }
        .boxed()
    }

    fn why_stuck<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<Option<String>, OperationError>> {
        async move {
            let id = theirs(id);
            let trackers = |fields: &[&'static str]| {
                let head = [Param::Text(&id), Param::Text("")];
                head.into_iter()
                    .chain(fields.iter().copied().map(Param::Text))
                    .collect::<Vec<_>>()
            };
            let found = match self
                .try_call("t.multicall", &trackers(TRACKER_FIELDS))
                .await?
            {
                // Removed since the poll: the next poll says it is gone.
                Err(fault) if fault.no_torrent() => return Ok(None),
                found => found.map_err(|fault| fault.of("t.multicall"))?,
            };
            let found: Vec<Tracker> = read(found)?;
            // One before 0.16 has no such command.
            let errors = match self
                .try_call("t.multicall", &trackers(&["t.error_message="]))
                .await?
            {
                Ok(errors) => read::<Vec<(String,)>>(errors)?,
                Err(_) => Vec::new(),
            };
            let errors: Vec<String> = errors.into_iter().map(|(error,)| error).collect();
            let message = match self.try_call("d.message", &[Param::Text(&id)]).await? {
                Ok(message) => read(message)?,
                Err(_) => String::new(),
            };
            Ok(why_stuck(&found, &errors, &message))
        }
        .boxed()
    }

    fn default_folder(&self) -> BoxFuture<'_, Result<Option<PathBuf>, OperationError>> {
        async move {
            let folder = self.default_location().await?;
            folder.map(|folder| self.paths().here(&folder)).transpose()
        }
        .boxed()
    }

    /// A label has no folder: the default one, or, with a whole path for `name`, that folder.
    fn category_folder<'a>(
        &'a self,
        name: &'a str,
    ) -> BoxFuture<'a, Result<Option<PathBuf>, OperationError>> {
        async move {
            let folder = match Path::new(name) {
                folder if folder.is_absolute() => Some(folder.to_owned()),
                _ => self.default_location().await?,
            };
            folder.map(|folder| self.paths().here(&folder)).transpose()
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_with_no_path_leads_to_rpc2() {
        for (given, rpc) in [
            ("http://r:8000", "http://r:8000/RPC2"),
            ("http://r:8000/", "http://r:8000/RPC2"),
            (
                "http://r/plugins/httprpc/action.php",
                "http://r/plugins/httprpc/action.php",
            ),
        ] {
            assert_eq!(rpc_address(given).unwrap(), rpc);
        }
    }
}
