use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, ClientState, DownloadClient, DownloadFile, DownloadFiles,
    FetchedLink, RemoveFiles, SourcePath,
};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{ErrorKind, OperationError, Release};
use bowerbird_http::{HttpClient, HttpError, MAX_BODY_BYTES, MAX_LIST_BYTES, read_body};
use bowerbird_secrets::{Plaintext, SecretName, SecretUse, Secrets};
use bowerbird_settings::Live;
use futures::FutureExt;
use futures::future::BoxFuture;
use reqwest::header::{COOKIE, SET_COOKIE};
use reqwest::multipart::{Form, Part};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::qbittorrent::client_download_id;
use crate::qbittorrent::qbittorrent_settings::{QbittorrentSettings, SignInWith, map_path};
use crate::qbittorrent::save_folder::{Category, Preferences};
use crate::qbittorrent::torrent::{TorrentContentEntry, TorrentInfo, TrackerEntry, why_stuck};

#[derive(Debug, thiserror::Error)]
pub enum QbittorrentError {
    #[error("qbittorrent.url is not a URL: {0}")]
    Url(url::ParseError),
}

/// How long a refused username or password is believed before Bowerbird tries again:
/// qBittorrent bans the address for an hour after five failures in a row.
const REFUSED_FOR: Duration = Duration::from_secs(15 * 60);

/// About 4 KB of URL: a reverse proxy in front of qBittorrent may refuse a request line
/// past 8 KB (nginx's default), though qBittorrent itself read 2,001 hashes in one.
const HASHES_PER_REQUEST: usize = 100;

/// How many finished torrents `finished_files` reads: more than one, since the newest may be on
/// another disk, or its files moved away.
const FINISHED_READ: &str = "5";

/// The Download client for qBittorrent's Web API v2 (qBittorrent 4.1 and later).
pub struct Qbittorrent {
    http: HttpClient,
    /// No trailing slash; may carry a reverse proxy's path prefix.
    base: String,
    settings: QbittorrentSettings,
    secrets: Secrets,
    /// Used in place of the saved Secret.
    typed_secret: Option<Plaintext>,
    tried: Tried,
    /// Leaves its sign-in in `tried`; every other client takes one from there.
    trial: bool,
    /// Held across a login, so parallel calls log in once.
    session: Mutex<LoginState>,
}

/// The client `following` hands out and the settings it was built from.
struct Built {
    settings: Arc<QbittorrentSettings>,
    client: Option<Arc<dyn DownloadClient>>,
}

#[derive(Clone, Default)]
struct LoginState {
    /// `name=value` as qBittorrent set it: qBittorrent 5 lets the cookie be renamed.
    cookie: Option<String>,
    /// The last refusal of the username or password, when, and the password refused: a
    /// new one is tried at once.
    refused: Option<(Instant, OperationError, Plaintext)>,
}

/// What a sign-in was made with.
#[derive(PartialEq)]
struct SignIn {
    base: String,
    username: String,
    password: Plaintext,
}

/// How the last sign-in of a [`Qbittorrent::trial`] went, for the client its settings become:
/// a save signs in once, so a wrong password counts once toward qBittorrent's ban.
#[derive(Clone, Default)]
pub struct Tried(Arc<std::sync::Mutex<Option<(SignIn, LoginState)>>>);

impl Tried {
    fn leave(&self, of: SignIn, state: LoginState) {
        // No answer is no sign-in.
        if state.cookie.is_none() && state.refused.is_none() {
            return;
        }
        // Poisoned, it is only one more sign-in.
        if let Ok(mut held) = self.0.lock() {
            *held = Some((of, state));
        }
    }

    fn take(&self, of: &SignIn) -> Option<LoginState> {
        let mut held = self.0.lock().ok()?;
        let (_, state) = held.take_if(|(tried, _)| tried == of)?;
        Some(state).filter(|state| {
            (state.refused.as_ref()).is_none_or(|(at, _, _)| at.elapsed() < REFUSED_FOR)
        })
    }
}

/// `torrents/add`'s JSON answer from qBittorrent 5.2 (Web API 2.14.0) on.
#[derive(Debug, Deserialize)]
struct AddAnswer {
    success_count: u64,
    #[serde(default)]
    pending_count: u64,
}

impl Qbittorrent {
    /// `None` when `url` is unset: the client is off.
    pub fn new(
        settings: QbittorrentSettings,
        http: HttpClient,
        secrets: Secrets,
    ) -> Result<Option<Self>, QbittorrentError> {
        let Some(url) = &settings.url else {
            return Ok(None);
        };
        url::Url::parse(url).map_err(QbittorrentError::Url)?;
        Ok(Some(Self {
            http,
            base: url.trim_end_matches('/').to_owned(),
            settings,
            secrets,
            typed_secret: None,
            tried: Tried::default(),
            trial: false,
            session: Mutex::default(),
        }))
    }

    /// For settings not saved yet: signs in with `secret`, typed in the same save, and leaves
    /// how that went in `tried` for the client those settings become.
    #[must_use]
    pub fn trial(self, secret: Option<Plaintext>, tried: Tried) -> Self {
        Self {
            typed_secret: secret,
            tried,
            trial: true,
            ..self
        }
    }

    /// The client `live` names now, `None` while `url` is unset. A changed value builds a new
    /// client, which logs in again; a call holding the old one finishes on it. Fails only on
    /// the start's value: `validate` keeps an unparsable `url` from being saved.
    pub fn following(
        live: Live<QbittorrentSettings>,
        http: HttpClient,
        secrets: Secrets,
        tried: Tried,
    ) -> Result<impl Fn() -> Option<Arc<dyn DownloadClient>> + Send + Sync, QbittorrentError> {
        let build = move |settings: &QbittorrentSettings| {
            let client = Self::new(settings.clone(), http.clone(), secrets.clone())?;
            Ok::<_, QbittorrentError>(client.map(|client| {
                let tried = tried.clone();
                Arc::new(Self { tried, ..client }) as Arc<dyn DownloadClient>
            }))
        };
        let settings = live.get();
        let client = build(&settings)?;
        let built = std::sync::Mutex::new(Built { settings, client });
        let rebuild = move |settings: &QbittorrentSettings| {
            build(settings).unwrap_or_else(|error| {
                tracing::warn!(%error, "building the download client");
                None
            })
        };
        Ok(move || {
            let now = live.get();
            // A poisoned lock only loses the cache: build afresh and leave it.
            let Ok(mut built) = built.lock() else {
                return rebuild(&now);
            };
            if !Arc::ptr_eq(&built.settings, &now) {
                built.client = rebuild(&now);
                built.settings = now;
            }
            built.client.clone()
        })
    }

    /// Every torrent in Bowerbird's category.
    async fn listed(&self) -> Result<Vec<ClientDownload>, OperationError> {
        let torrents: Vec<TorrentInfo> = self
            .json(|c| {
                c.request(Method::GET, "torrents/info")
                    .query(&[("category", c.settings.category.as_str())])
            })
            .await?;
        Ok(torrents
            .into_iter()
            .map(TorrentInfo::client_download)
            .collect())
    }

    /// Any category: before Bowerbird's first download, its own holds nothing.
    async fn finished(&self) -> Result<Vec<PathBuf>, OperationError> {
        let torrents: Vec<TorrentInfo> = self
            .json(|c| {
                c.request(Method::GET, "torrents/info").query(&[
                    ("filter", "completed"),
                    ("sort", "completion_on"),
                    ("reverse", "true"),
                    ("limit", FINISHED_READ),
                ])
            })
            .await?;
        let mut largest = Vec::new();
        for torrent in torrents {
            // One removed meanwhile, or whose files lead out, says nothing.
            match self
                .download_files(&ClientDownloadId::new(torrent.hash))
                .await
            {
                Ok(read) => {
                    let file = read.files.into_iter().max_by_key(|file| file.bytes);
                    largest.extend(file.map(|file| file.path));
                }
                Err(error) if error.kind == ErrorKind::Unavailable => return Err(error),
                Err(_) => {}
            }
        }
        Ok(largest)
    }

    /// Where qBittorrent saves a torrent added with the category and no save path, as it sees it.
    async fn own_save_path(&self) -> Result<PathBuf, OperationError> {
        let preferences: Preferences = self
            .json(|c| c.request(Method::GET, "app/preferences"))
            .await?;
        let category = self.settings.category.as_str();
        if category.is_empty() || !preferences.by_category() {
            return Ok(preferences.save_path);
        }
        let categories: HashMap<String, Category> = self
            .json(|c| c.request(Method::GET, "torrents/categories"))
            .await?;
        Ok(preferences.category_folder(&categories, category))
    }

    pub(crate) fn map_path(&self, path: &Path) -> PathBuf {
        map_path(&self.settings.path_mappings, path)
    }

    fn request(&self, method: Method, endpoint: &str) -> RequestBuilder {
        self.http
            .request(method, &format!("{}/api/v2/{endpoint}", self.base))
    }

    /// 5.0 and 5.1 refuse with 200 `Fails.` and no cookie, 5.2 on with 401; a banned
    /// address gets 403 on every version. Sent without the old cookie: 5.3.1 answers a
    /// login from a live session 204 with no new one.
    async fn login(&self, username: &str, password: &Plaintext) -> Result<String, LoginRefusal> {
        let form = [("username", username), ("password", password.expose())];
        let response = self
            .http
            .send(self.request(Method::POST, "auth/login").form(&form))
            .await
            .map_err(|error| LoginRefusal::Other(error.into()))?;
        match response.status() {
            StatusCode::UNAUTHORIZED => return Err(LoginRefusal::Credentials),
            StatusCode::FORBIDDEN => {
                let said = read_body(response, MAX_BODY_BYTES)
                    .await
                    .unwrap_or_default();
                let said = String::from_utf8_lossy(&said);
                return Err(LoginRefusal::Banned(said.trim().to_owned()));
            }
            _ => {}
        }
        let response = self.check(response).map_err(LoginRefusal::Other)?;
        let cookie = response
            .headers()
            .get(SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .map(str::to_owned);
        cookie.ok_or(LoginRefusal::Credentials)
    }

    /// The cookie to send, logging in when there is none or it is `stale`. A refusal is
    /// remembered for [`REFUSED_FOR`], so a wrong password does not walk into the ban.
    async fn cookie(&self, stale: Option<&str>) -> Result<Option<String>, OperationError> {
        let Some(SignInWith::Password {
            username,
            password: secret,
        }) = self.settings.sign_in_with()
        else {
            return Ok(None);
        };
        let mut session = self.session.lock().await;
        if let Some(current) = session.cookie.as_deref()
            && Some(current) != stale
        {
            return Ok(Some(current.to_owned()));
        }
        let password = match secret {
            Some(name) => self.secret(name, "set qBittorrent's password on Settings")?,
            None => Plaintext::new(String::new()),
        };
        if let Some((at, error, refused)) = &session.refused
            && at.elapsed() < REFUSED_FOR
            && *refused == password
        {
            return Err(error.clone());
        }
        session.cookie = None;
        let of = SignIn {
            base: self.base.clone(),
            username: username.to_owned(),
            password: password.clone(),
        };
        if !self.trial
            && let Some(tried) = self.tried.take(&of)
        {
            *session = tried;
            if let Some((_, error, _)) = &session.refused {
                return Err(error.clone());
            }
            if session.cookie.as_deref() != stale {
                return Ok(session.cookie.clone());
            }
            session.cookie = None;
        }
        let answer = self.log_in(&mut session, username, password).await;
        if self.trial {
            self.tried.leave(of, session.clone());
        }
        answer
    }

    fn secret(&self, name: &SecretName, hint: &str) -> Result<Plaintext, OperationError> {
        (self.typed_secret.clone())
            .or_else(|| self.secrets.get(name, SecretUse::part("qbittorrent")))
            .ok_or_else(|| {
                OperationError::new(ErrorKind::Unavailable, format!("Secret {name} is not set"))
                    .with_hint(hint)
                    .client_state(ClientState::Off)
            })
    }

    /// Every request carries the key, and none signs in. qBittorrent counts no refused key
    /// toward its ban, so one is tried at each call.
    async fn send_with_key(
        &self,
        request: RequestBuilder,
        name: &SecretName,
    ) -> Result<Response, OperationError> {
        let key = self.secret(name, "set qBittorrent's API key on Settings")?;
        let response = self.http.send(request.bearer_auth(key.expose())).await?;
        // 403 up to 5.3; 401 from Web API 2.17 on.
        if !matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            return Ok(response);
        }
        let error = if self.ignores_keys(&key).await {
            OperationError::new(
                ErrorKind::Unavailable,
                "This qBittorrent takes no API key: it needs version 5.2 or later",
            )
            .with_hint("update qBittorrent, or empty qbittorrent.api_key and give qbittorrent.username and qbittorrent.password")
        } else {
            OperationError::new(ErrorKind::Unavailable, UNAUTHORIZED).with_hint(
                "check qbittorrent.api_key, and that qbittorrent.url has the Web UI's own port",
            )
        };
        Err(error.client_state(ClientState::Refused))
    }

    /// Whether this qBittorrent is older than API keys. It then serves the Web UI's page as if
    /// no key was sent; 5.2 on answers a key anywhere but the API with 404, or 401.
    async fn ignores_keys(&self, key: &Plaintext) -> bool {
        let page = (self.http).request(Method::GET, &format!("{}/", self.base));
        let answer = self.http.send(page.bearer_auth(key.expose())).await;
        answer.is_ok_and(|page| page.status().is_success())
    }

    async fn log_in(
        &self,
        session: &mut LoginState,
        username: &str,
        password: Plaintext,
    ) -> Result<Option<String>, OperationError> {
        match self.login(username, &password).await {
            Ok(fresh) => {
                *session = LoginState {
                    cookie: Some(fresh.clone()),
                    refused: None,
                };
                Ok(Some(fresh))
            }
            Err(LoginRefusal::Other(error)) => Err(error),
            Err(refusal) => {
                let error = refusal.into_error();
                session.refused = Some((Instant::now(), error.clone(), password));
                Err(error)
            }
        }
    }

    /// Logs in again once on a 403: qBittorrent forgets sessions on restart and after
    /// its timeout. `build` runs per try because a multipart body cannot be cloned.
    async fn send_unchecked(
        &self,
        build: impl Fn(&Self) -> RequestBuilder,
    ) -> Result<Response, OperationError> {
        if let Some(SignInWith::ApiKey(name)) = self.settings.sign_in_with() {
            return self.send_with_key(build(self), name).await;
        }
        let cookie = self.cookie(None).await?;
        let response = self.send_with(build(self), cookie.as_deref()).await?;
        if response.status() != StatusCode::FORBIDDEN || cookie.is_none() {
            return Ok(response);
        }
        let cookie = self.cookie(cookie.as_deref()).await?;
        Ok(self.send_with(build(self), cookie.as_deref()).await?)
    }

    async fn send_with(
        &self,
        request: RequestBuilder,
        cookie: Option<&str>,
    ) -> Result<Response, HttpError> {
        let request = match cookie {
            Some(cookie) => request.header(COOKIE, cookie),
            None => request,
        };
        self.http.send(request).await
    }

    async fn send(
        &self,
        build: impl Fn(&Self) -> RequestBuilder,
    ) -> Result<Response, OperationError> {
        let response = self.send_unchecked(build).await?;
        self.check(response)
    }

    fn check(&self, response: Response) -> Result<Response, OperationError> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let error = OperationError::from(HttpError::status(response.url(), status));
        Err(match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                OperationError::new(ErrorKind::Unavailable, UNAUTHORIZED)
                    .with_hint(
                        "check qbittorrent.username and qbittorrent.password, or whether qBittorrent banned Bowerbird's address",
                    )
                    .client_state(ClientState::Refused)
            }
            // The same file would be refused again.
            StatusCode::UNSUPPORTED_MEDIA_TYPE => OperationError::new(
                ErrorKind::InvalidInput,
                "qBittorrent cannot read the torrent file",
            ),
            _ => error,
        })
    }

    async fn json<T: DeserializeOwned>(
        &self,
        build: impl Fn(&Self) -> RequestBuilder,
    ) -> Result<T, OperationError> {
        parse(self.send(build).await?).await
    }

    async fn info(&self, id: &ClientDownloadId) -> Result<Option<TorrentInfo>, OperationError> {
        Ok(self
            .infos(std::slice::from_ref(id))
            .await?
            .into_iter()
            .next())
    }

    /// One request per [`HASHES_PER_REQUEST`] of `ids`, `|`-separated; none for none,
    /// since qBittorrent reads an empty `hashes` as every torrent.
    async fn infos(&self, ids: &[ClientDownloadId]) -> Result<Vec<TorrentInfo>, OperationError> {
        let mut infos = Vec::new();
        for chunk in ids.chunks(HASHES_PER_REQUEST) {
            let hashes = chunk
                .iter()
                .map(ClientDownloadId::as_str)
                .collect::<Vec<_>>()
                .join("|");
            let read: Vec<TorrentInfo> = self
                .json(|c| {
                    c.request(Method::GET, "torrents/info")
                        .query(&[("hashes", hashes.as_str())])
                })
                .await?;
            infos.extend(read);
        }
        Ok(infos)
    }

    async fn add_fetched(
        &self,
        upload: FetchedLink,
        folder: Option<&Path>,
    ) -> Result<ClientDownloadId, OperationError> {
        let id = match &upload {
            // Each line of `urls` is a download of its own.
            FetchedLink::Magnet(magnet) if magnet.expose().contains(char::is_control) => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "the magnet holds a line break or other control character",
                ));
            }
            FetchedLink::Magnet(magnet) => client_download_id::from_magnet(magnet.expose())
                .ok_or_else(|| {
                    OperationError::new(ErrorKind::InvalidInput, "the magnet has no info hash")
                })?,
            FetchedLink::Torrent(torrent) => client_download_id::from_torrent(&torrent.0)
                .ok_or_else(|| {
                    OperationError::new(ErrorKind::InvalidInput, "the link is not a torrent file")
                })?,
        };
        let response = self
            .send_unchecked(|c| {
                c.request(Method::POST, "torrents/add")
                    .multipart(c.add_form(&id, &upload, folder))
            })
            .await?;
        // 5.2 on answers 409 when nothing was added.
        let added = if response.status() == StatusCode::CONFLICT {
            false
        } else {
            let response = self.check(response)?;
            let body = read_body(response, MAX_BODY_BYTES).await?;
            added_by(&String::from_utf8_lossy(&body))?
        };
        if added {
            self.until_listed(&id).await?;
            return Ok(id);
        }
        // Nothing added also means qBittorrent already has it: ours only if it is in our
        // category, or a later remove would delete another owner's files.
        match self.info(&id).await? {
            // A file it cannot read is a 415, so this is qBittorrent itself (still
            // starting, say): the Release waits rather than being refused.
            None => Err(OperationError::new(
                ErrorKind::Unavailable,
                "qBittorrent did not add the torrent",
            )
            .client_state(ClientState::Error)),
            Some(torrent) if torrent.category != self.settings.category => {
                Err(OperationError::new(
                    ErrorKind::Conflict,
                    format!(
                        "qBittorrent already has the torrent outside the {} category",
                        self.settings.category
                    ),
                ))
            }
            Some(_) => Ok(id),
        }
    }

    /// qBittorrent answers the add before libtorrent has the torrent, and lists it only
    /// then; a status call in between would find nothing and the engine would take the
    /// Download for gone. Waits up to about 2.5 s, then leaves it to the next status.
    async fn until_listed(&self, id: &ClientDownloadId) -> Result<(), OperationError> {
        let mut wait = Duration::from_millis(10);
        for _ in 0..8 {
            if self.info(id).await?.is_some() {
                return Ok(());
            }
            tokio::time::sleep(wait).await;
            wait *= 2;
        }
        tracing::warn!(%id, "added, not listed after 2.5 s");
        Ok(())
    }

    /// `folder` is the Download's own; `None` leaves it to the settings.
    fn add_form(&self, id: &ClientDownloadId, upload: &FetchedLink, folder: Option<&Path>) -> Form {
        let mut form = Form::new().text("category", self.settings.category.clone());
        form = match upload {
            FetchedLink::Torrent(torrent) => form.part(
                "torrents",
                Part::bytes(torrent.0.clone()).file_name(format!("{id}.torrent")),
            ),
            FetchedLink::Magnet(magnet) => form.text("urls", magnet.expose().to_owned()),
        };
        if let Some(save_path) = folder.or(self.settings.save_path.as_deref()) {
            // Under automatic management the category's path would win.
            form = form
                .text("savepath", save_path.to_string_lossy().into_owned())
                .text("autoTMM", "false");
        }
        form
    }

    async fn download_files(&self, id: &ClientDownloadId) -> Result<DownloadFiles, OperationError> {
        let not_found = || {
            OperationError::new(
                ErrorKind::NotFound,
                format!("qBittorrent has no torrent {id}"),
            )
        };
        let info = self.info(id).await?.ok_or_else(not_found)?;
        let response = self
            .send_unchecked(|c| {
                c.request(Method::GET, "torrents/files")
                    .query(&[("hash", id.as_str())])
            })
            .await?;
        // Removed between the two calls.
        if response.status() == StatusCode::NOT_FOUND {
            return Err(not_found());
        }
        let files: Vec<TorrentContentEntry> = parse(self.check(response)?).await?;
        let root = self.map_path(info.files_root());
        tokio::task::spawn_blocking(move || {
            let files = files
                .into_iter()
                .map(|file| {
                    let path = content_path(&root, &file.name)?;
                    if SourcePath::in_download(&root, &path).leads_outside() {
                        return Err(leads_out(&file.name));
                    }
                    Ok(DownloadFile {
                        path,
                        bytes: file.size,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(DownloadFiles {
                save_path: root,
                files,
            })
        })
        .await
        .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?
    }

    async fn delete(
        &self,
        id: &ClientDownloadId,
        files: RemoveFiles,
    ) -> Result<(), OperationError> {
        // Never another owner's torrent, whatever id the engine holds.
        let Some(info) = self.info(id).await? else {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("qBittorrent has no torrent {id}"),
            ));
        };
        if info.category != self.settings.category {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!(
                    "qBittorrent holds {id} outside the {} category; Bowerbird leaves it",
                    self.settings.category
                ),
            ));
        }
        let delete_files = match files {
            RemoveFiles::Keep => "false",
            RemoveFiles::Delete => "true",
        };
        self.send(|c| {
            c.request(Method::POST, "torrents/delete")
                .form(&[("hashes", id.as_str()), ("deleteFiles", delete_files)])
        })
        .await?;
        Ok(())
    }
}

/// Why a login gave no cookie.
enum LoginRefusal {
    Credentials,
    /// qBittorrent's own words.
    Banned(String),
    Other(OperationError),
}

impl LoginRefusal {
    fn into_error(self) -> OperationError {
        match self {
            Self::Credentials => OperationError::new(ErrorKind::Unavailable, UNAUTHORIZED)
            // qBittorrent answers a Host header naming another port with the same 401.
            .with_hint(
                "check qbittorrent.username and qbittorrent.password, and that qbittorrent.url has the Web UI's own port",
            )
            .client_state(ClientState::Refused),
            Self::Banned(said) => OperationError::new(
                ErrorKind::Unavailable,
                format!("qBittorrent banned the login: {said}"),
            )
            .with_hint("check qbittorrent.username and qbittorrent.password; wait out the ban or restart qBittorrent")
            .client_state(ClientState::Refused),
            Self::Other(error) => error,
        }
    }
}

/// Whether a 2xx `torrents/add` answer added anything: `Ok.` or `Fails.` before 5.2,
/// [`AddAnswer`] since. A link qBittorrent still fetches (`pending_count`) counts.
fn added_by(body: &str) -> Result<bool, OperationError> {
    match body.trim() {
        "Ok." => return Ok(true),
        "Fails." => return Ok(false),
        _ => {}
    }
    let answer: AddAnswer = serde_json::from_str(body).map_err(|error| {
        OperationError::new(
            ErrorKind::Unavailable,
            format!("unreadable torrents/add answer: {error}"),
        )
        .client_state(ClientState::Down)
    })?;
    Ok(answer.success_count + answer.pending_count > 0)
}

/// A file `name` qBittorrent reports, under `root`. A name that is absolute or holds `..`
/// would point outside the Download, where its files are deleted or placed from.
fn content_path(root: &Path, name: &str) -> Result<PathBuf, OperationError> {
    let relative = Path::new(name);
    let normal = relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    if !normal || name.is_empty() {
        return Err(leads_out(name));
    }
    Ok(root.join(relative))
}

/// Internal, not Unavailable like `parse`: this stops the Job instead of retrying a name
/// that will never change.
fn leads_out(name: &str) -> OperationError {
    OperationError::new(
        ErrorKind::Internal,
        format!("qBittorrent file name {name:?} leads outside its Download"),
    )
}

async fn parse<T: DeserializeOwned>(response: Response) -> Result<T, OperationError> {
    let body = read_body(response, MAX_LIST_BYTES).await?;
    serde_json::from_slice(&body).map_err(|error| {
        OperationError::new(
            ErrorKind::Unavailable,
            format!("qBittorrent sent JSON Bowerbird cannot read: {error}"),
        )
        // Down, but an answer: not tried again at start.
        .client_state(ClientState::Down)
    })
}

impl DownloadClient for Qbittorrent {
    fn add<'a>(
        &'a self,
        _: &'a Release,
        fetched: FetchedLink,
        folder: Option<&'a Path>,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        self.add_fetched(fetched, folder).boxed()
    }

    fn downloads<'a>(
        &'a self,
        ids: &'a [ClientDownloadId],
    ) -> BoxFuture<'a, Result<Vec<ClientDownload>, OperationError>> {
        async move {
            let torrents = self.infos(ids).await?;
            Ok(torrents
                .into_iter()
                .map(TorrentInfo::client_download)
                .collect())
        }
        .boxed()
    }

    fn files<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<DownloadFiles, OperationError>> {
        self.download_files(id).boxed()
    }

    fn remove<'a>(
        &'a self,
        id: &'a ClientDownloadId,
        files: RemoveFiles,
    ) -> BoxFuture<'a, Result<(), OperationError>> {
        self.delete(id, files).boxed()
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<ClientDownload>, OperationError>> {
        self.listed().boxed()
    }

    fn finished_files(&self) -> BoxFuture<'_, Result<Vec<PathBuf>, OperationError>> {
        self.finished().boxed()
    }

    fn why_stuck<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<Option<String>, OperationError>> {
        async move {
            let response = self
                .send_unchecked(|c| {
                    c.request(Method::GET, "torrents/trackers")
                        .query(&[("hash", id.as_str())])
                })
                .await?;
            // Removed since the poll: the next poll says it is gone.
            if response.status() == StatusCode::NOT_FOUND {
                return Ok(None);
            }
            let trackers: Vec<TrackerEntry> = parse(self.check(response)?).await?;
            Ok(why_stuck(&trackers))
        }
        .boxed()
    }

    fn save_path<'a>(
        &'a self,
        folder: Option<&'a Path>,
    ) -> BoxFuture<'a, Result<Option<PathBuf>, OperationError>> {
        async move {
            if let Some(folder) = folder {
                return Ok(self.settings.local(folder));
            }
            if self.settings.names_save_path() {
                return Ok(self.settings.local_save_path());
            }
            let folder = self.own_save_path().await?;
            let local = self.map_path(&folder);
            if !local.is_absolute() {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    format!(
                        "qBittorrent saves in {}, which no path mapping makes a folder here",
                        folder.display()
                    ),
                ));
            }
            Ok(Some(local))
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_add_answer_shape_is_read() {
        assert!(added_by("Ok.").unwrap(), "5.0");
        assert!(!added_by("Fails.").unwrap(), "5.0");
        // As 5.3.1 sent them: tests/fixtures/qbittorrent/README.md.
        let added = r#"{"added_torrent_ids":["651f1a1a6ef909df11d8e58a8daa0cd964a2fe5b"],"failure_count":0,"pending_count":0,"success_count":1}"#;
        assert!(added_by(added).unwrap(), "5.2 on, 200");
        let pending =
            r#"{"added_torrent_ids":[],"failure_count":0,"pending_count":1,"success_count":0}"#;
        assert!(added_by(pending).unwrap(), "5.2 on, 202");
        let error = added_by("<html>proxy error</html>").unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
        assert_eq!(
            error.client_state,
            Some(ClientState::Down),
            "an answer, not a missed one"
        );
    }

    #[tokio::test]
    async fn an_unreadable_list_is_an_answer_marked_down() {
        let response = Response::from(http::Response::new("<html>proxy error</html>"));
        let error = parse::<Vec<TorrentInfo>>(response).await.unwrap_err();
        assert_eq!(error.client_state, Some(ClientState::Down), "{error:?}");
    }

    #[test]
    fn a_file_name_leading_outside_the_download_is_refused() {
        let root = Path::new("/downloads");
        assert_eq!(
            content_path(root, "Film (2020)/Film.mkv").unwrap(),
            Path::new("/downloads/Film (2020)/Film.mkv")
        );
        for name in [
            "../library/Film.mkv",
            "Film/../../x",
            "/library/Film.mkv",
            "",
        ] {
            assert!(content_path(root, name).is_err(), "{name}");
        }
    }

    #[test]
    fn a_symlink_leading_out_of_the_download_is_refused() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let (saved, root) = (dir.path().join("saved"), dir.path().join("root"));
        std::fs::create_dir_all(saved.join("Film/Sub")).unwrap();
        std::fs::create_dir_all(saved.join("Other")).unwrap();
        for file in ["Film/film.mkv", "Film/Sub/a.mkv", "Other/other.mkv"] {
            std::fs::write(saved.join(file), b"video").unwrap();
        }
        std::fs::write(dir.path().join("private"), b"private").unwrap();
        // The save path itself may be a link.
        symlink(&saved, &root).unwrap();
        symlink(dir.path().join("private"), saved.join("Film/out.mkv")).unwrap();
        symlink("../Other/other.mkv", saved.join("Film/other.mkv")).unwrap();
        symlink(dir.path(), saved.join("Film/up")).unwrap();
        symlink("Sub/a.mkv", saved.join("Film/within.mkv")).unwrap();
        symlink(dir.path().join("private"), saved.join("single.mkv")).unwrap();
        symlink("Other", saved.join("Linked")).unwrap();
        for (name, out) in [
            ("Film/film.mkv", false),
            ("Film/within.mkv", false),
            ("Film/not there yet.mkv", false),
            ("Film/out.mkv", true),
            ("Film/other.mkv", true),
            ("Film/up/private", true),
            ("single.mkv", true),
            ("Linked/other.mkv", true),
        ] {
            let source = SourcePath::in_download(&root, root.join(name));
            assert_eq!(source.leads_outside(), out, "{name}");
        }
    }
}
