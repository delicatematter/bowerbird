use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, ClientState, DownloadClient, DownloadClientKind,
    DownloadFiles, FetchedLink, RemoveFiles, TorrentFile,
};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{ErrorKind, OperationError, Release};
use bowerbird_http::{HttpClient, HttpError, MAX_BODY_BYTES, MAX_LIST_BYTES, read_body};
use bowerbird_secrets::{Plaintext, SecretName, SecretUse, Secrets};
use bowerbird_settings::SettingsSection;
use futures::FutureExt;
use futures::future::BoxFuture;
use reqwest::header::{COOKIE, SET_COOKIE};
use reqwest::multipart::{Form, Part};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::client_download_id;
use crate::client_now::REFUSED_FOR;
use crate::client_paths::ClientPaths;
use crate::client_text::{client_address, printable};
use crate::qbittorrent::qbittorrent_settings::{QbittorrentSettings, SignInWith};
use crate::qbittorrent::save_folder::{Category, Preferences};
use crate::qbittorrent::torrent::{
    Kept, TorrentContentEntry, TorrentInfo, TrackerEntry, why_stuck,
};

#[derive(Debug, thiserror::Error)]
pub enum QbittorrentError {
    #[error("qbittorrent.url is not a URL: {0}")]
    Url(url::ParseError),
}

/// About 4 KB of URL: a reverse proxy in front of qBittorrent may refuse a request line
/// past 8 KB (nginx's default), though qBittorrent itself read 2,001 hashes in one.
const HASHES_PER_REQUEST: usize = 100;

/// The Download client for qBittorrent's Web API v2 (qBittorrent 4.1 and later).
pub struct Qbittorrent {
    http: HttpClient,
    /// No trailing slash; may carry a reverse proxy's path prefix.
    base: String,
    settings: QbittorrentSettings,
    secrets: Secrets,
    /// Held across a login, so parallel calls log in once.
    session: Mutex<LoginState>,
}

#[derive(Clone, Default)]
struct LoginState {
    /// `name=value` as qBittorrent set it: qBittorrent 5 lets the cookie be renamed.
    cookie: Option<Plaintext>,
    /// The password `cookie` was given for: a new one signs in again, so a wrong one never
    /// hides behind the old session.
    signed_in_with: Option<Plaintext>,
    /// The last refusal of the username or password, when, and the password refused: a
    /// new one is tried at once.
    refused: Option<(Instant, OperationError, Plaintext)>,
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
            session: Mutex::default(),
        }))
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

    async fn preferences(&self) -> Result<Preferences, OperationError> {
        self.json(|c| c.request(Method::GET, "app/preferences"))
            .await
    }

    async fn categories(&self) -> Result<HashMap<String, Category>, OperationError> {
        self.json(|c| c.request(Method::GET, "torrents/categories"))
            .await
    }

    fn paths(&self) -> ClientPaths<'_> {
        ClientPaths {
            client: "qBittorrent",
            section: QbittorrentSettings::KEY,
            mappings: &self.settings.path_mappings,
        }
    }

    fn request(&self, method: Method, endpoint: &str) -> RequestBuilder {
        self.http
            .request(method, &format!("{}/api/v2/{endpoint}", self.base))
    }

    /// 5.0 and 5.1 refuse with 200 `Fails.` and no cookie, 5.2 on with 401; a banned
    /// address gets 403 on every version. Sent without the old cookie: 5.3.1 answers a
    /// login from a live session 204 with no new one.
    async fn login(&self, username: &str, password: &Plaintext) -> Result<Plaintext, LoginRefusal> {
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
                return Err(LoginRefusal::Banned(
                    printable(said.trim()).map(str::to_owned),
                ));
            }
            _ => {}
        }
        let response = self.check(response).map_err(LoginRefusal::Other)?;
        let cookie = response
            .headers()
            .get(SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .map(|value| Plaintext::new(value.to_owned()));
        cookie.ok_or(LoginRefusal::Credentials)
    }

    /// The cookie to send, logging in when there is none or it is `stale`. A refusal is
    /// remembered for [`REFUSED_FOR`], so a wrong password does not walk into the ban.
    async fn cookie(&self, stale: Option<&Plaintext>) -> Result<Option<Plaintext>, OperationError> {
        let Some(SignInWith::Password {
            username,
            password: secret,
        }) = self.settings.sign_in_with()
        else {
            return Ok(None);
        };
        let mut session = self.session.lock().await;
        let now = match secret {
            Some(name) => self.secrets.peek(name),
            None => Some(Plaintext::new(String::new())),
        };
        if let Some(current) = session.cookie.as_ref()
            && Some(current) != stale
            && session.signed_in_with == now
        {
            return Ok(Some(current.clone()));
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
        self.log_in(&mut session, username, password).await
    }

    fn secret(&self, name: &SecretName, hint: &str) -> Result<Plaintext, OperationError> {
        (self.secrets.get(name, SecretUse::part("qbittorrent"))).ok_or_else(|| {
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
    ) -> Result<Option<Plaintext>, OperationError> {
        match self.login(username, &password).await {
            Ok(fresh) => {
                *session = LoginState {
                    cookie: Some(fresh.clone()),
                    signed_in_with: Some(password),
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
        let response = self.send_with(build(self), cookie.as_ref()).await?;
        if response.status() != StatusCode::FORBIDDEN || cookie.is_none() {
            return Ok(response);
        }
        let cookie = self.cookie(cookie.as_ref()).await?;
        Ok(self.send_with(build(self), cookie.as_ref()).await?)
    }

    async fn send_with(
        &self,
        request: RequestBuilder,
        cookie: Option<&Plaintext>,
    ) -> Result<Response, HttpError> {
        let request = match cookie {
            Some(cookie) => request.header(COOKIE, cookie.expose()),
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
        folder: &Path,
    ) -> Result<ClientDownloadId, OperationError> {
        let folder = self.paths().theirs(folder)?;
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
            FetchedLink::Torrent(torrent) => {
                let id = client_download_id::reading(torrent, client_download_id::from_torrent);
                id.await?.ok_or_else(not_a_torrent)?
            }
        };
        let response = self
            .send_unchecked(|c| {
                c.request(Method::POST, "torrents/add")
                    .multipart(c.add_form(&id, &upload, &folder))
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
            None => Err(did_not_add()),
            Some(torrent) if torrent.category != self.settings.category => Err(self.anothers()),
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

    /// With a download path qBittorrent moves what a check finds incomplete there, so the add
    /// turns it off, which needs Web API 2.8.4. Before 5.0 `stopped` was `paused`; each version
    /// leaves out the other's.
    async fn add_to_check(
        &self,
        torrent: &TorrentFile,
        folder: &Path,
    ) -> Result<ClientDownloadId, OperationError> {
        let folder = self.paths().theirs(folder)?;
        let id = client_download_id::reading(torrent, client_download_id::from_torrent);
        let id = id.await?.ok_or_else(not_a_torrent)?;
        let version = self
            .send(|c| c.request(Method::GET, "app/webapiVersion"))
            .await?;
        let version = read_body(version, MAX_BODY_BYTES).await?;
        if !keeps_files_in_place(&String::from_utf8_lossy(&version)) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "This qBittorrent cannot seed files already on disk: it needs version 4.4 or later",
            ));
        }
        match self.info(&id).await? {
            Some(held) if held.category != self.settings.category => {
                return Err(self.anothers());
            }
            Some(_) => {}
            None => {
                let upload = FetchedLink::Torrent(torrent.clone());
                self.send(|c| {
                    let form = (c.add_form(&id, &upload, &folder))
                        .text("stopped", "true")
                        .text("paused", "true")
                        .text("useDownloadPath", "false")
                        .text("contentLayout", "Original");
                    c.request(Method::POST, "torrents/add").multipart(form)
                })
                .await?;
                self.until_listed(&id).await?;
                if self.info(&id).await?.is_none() {
                    return Err(did_not_add());
                }
            }
        }
        self.check_files(&id).await?;
        Ok(id)
    }

    async fn check_files(&self, id: &ClientDownloadId) -> Result<(), OperationError> {
        self.send(|c| {
            c.request(Method::POST, "torrents/recheck")
                .form(&[("hashes", id.as_str())])
        })
        .await?;
        Ok(())
    }

    /// `torrents/start` was `torrents/resume` before 5.0. Both answer 200 for a hash it does not
    /// have.
    async fn begin(&self, id: &ClientDownloadId) -> Result<(), OperationError> {
        if self.info(id).await?.is_none() {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("qBittorrent has no torrent {id}"),
            ));
        }
        let post = |endpoint: &'static str| {
            self.send_unchecked(move |c| {
                c.request(Method::POST, endpoint)
                    .form(&[("hashes", id.as_str())])
            })
        };
        let mut response = post("torrents/start").await?;
        if response.status() == StatusCode::NOT_FOUND {
            response = post("torrents/resume").await?;
        }
        self.check(response).map(|_| ())
    }

    fn anothers(&self) -> OperationError {
        OperationError::new(
            ErrorKind::Conflict,
            format!(
                "qBittorrent already has the torrent outside the {} category",
                self.settings.category
            ),
        )
    }

    /// `folder`, as qBittorrent sees it.
    fn add_form(&self, id: &ClientDownloadId, upload: &FetchedLink, folder: &Path) -> Form {
        let form = Form::new().text("category", self.settings.category.clone());
        let form = match upload {
            FetchedLink::Torrent(torrent) => form.part(
                "torrents",
                Part::bytes(torrent.0.clone()).file_name(format!("{id}.torrent")),
            ),
            FetchedLink::Magnet(magnet) => form.text("urls", magnet.expose().to_owned()),
        };
        // Under automatic management the category's path would win.
        form.text("savepath", folder.to_string_lossy().into_owned())
            .text("autoTMM", "false")
    }

    /// `None` when qBittorrent has no torrent `hash`.
    async fn contents(
        &self,
        hash: &str,
    ) -> Result<Option<Vec<TorrentContentEntry>>, OperationError> {
        let response = self
            .send_unchecked(|c| {
                c.request(Method::GET, "torrents/files")
                    .query(&[("hash", hash)])
            })
            .await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        parse(self.check(response)?).await.map(Some)
    }

    async fn download_files(&self, id: &ClientDownloadId) -> Result<DownloadFiles, OperationError> {
        let info = self.info(id).await?.ok_or_else(|| gone(id))?;
        // Removed between the two calls.
        let files = self.contents(id.as_str()).await?.ok_or_else(|| gone(id))?;
        let named = (files.into_iter())
            .map(|file| (file.name, file.size))
            .collect();
        self.paths().files(info.files_root(), named).await
    }

    async fn shared(&self, id: &ClientDownloadId) -> Result<bool, OperationError> {
        let all: Vec<Kept> = self
            .json(|c| c.request(Method::GET, "torrents/info"))
            .await?;
        let (own, others): (Vec<&Kept>, Vec<&Kept>) =
            all.iter().partition(|torrent| torrent.hash == id.as_str());
        let own = own.first().ok_or_else(|| gone(id))?;
        let places = async |torrent: &Kept| {
            let files = self.contents(&torrent.hash).await?;
            let names = files.iter().flatten().map(|file| file.name.as_str());
            Ok::<_, OperationError>(self.paths().places(&torrent.roots(), names))
        };
        let ours = places(own).await?;
        for other in others {
            if other.may_hold(&ours, self.paths()) && !ours.is_disjoint(&places(other).await?) {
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
        let info = self.info(id).await?.ok_or_else(|| gone(id))?;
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

fn gone(id: &ClientDownloadId) -> OperationError {
    OperationError::new(
        ErrorKind::NotFound,
        format!("qBittorrent has no torrent {id}"),
    )
}

fn did_not_add() -> OperationError {
    OperationError::new(
        ErrorKind::Unavailable,
        "qBittorrent did not add the torrent",
    )
    .client_state(ClientState::Error)
}

fn not_a_torrent() -> OperationError {
    OperationError::new(ErrorKind::InvalidInput, "the link is not a torrent file")
}

/// Whether `useDownloadPath` can turn the download path off: since Web API 2.8.4.
fn keeps_files_in_place(web_api: &str) -> bool {
    let mut parts = web_api.trim().split('.').map(|part| part.parse().ok());
    let mut part = || parts.next().flatten().unwrap_or(0);
    (part(), part(), part()) >= (2, 8, 4)
}

/// Why a login gave no cookie.
enum LoginRefusal {
    Credentials,
    /// qBittorrent's own words, unless [`printable`] drops them.
    Banned(Option<String>),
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
                match said {
                    Some(said) => format!("qBittorrent banned the login: {said}"),
                    None => "qBittorrent banned the login".to_owned(),
                },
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
    fn kind(&self) -> DownloadClientKind {
        DownloadClientKind::Qbittorrent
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
        self.add_fetched(fetched, folder).boxed()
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
        self.listed().boxed()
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

    fn default_folder(&self) -> BoxFuture<'_, Result<Option<PathBuf>, OperationError>> {
        async move {
            let preferences = self.preferences().await?;
            let category = self.settings.category.as_str();
            if category.is_empty() || !preferences.by_category() {
                return self.paths().here(&preferences.save_path).map(Some);
            }
            let categories = self.categories().await?;
            self.paths()
                .here(&preferences.category_folder(&categories, category))
                .map(Some)
        }
        .boxed()
    }

    fn category_folder<'a>(
        &'a self,
        name: &'a str,
    ) -> BoxFuture<'a, Result<Option<PathBuf>, OperationError>> {
        async move {
            let categories = self.categories().await?;
            if !categories.contains_key(name) {
                return Ok(None);
            }
            let preferences = self.preferences().await?;
            self.paths()
                .here(&preferences.folder_of(&categories, name))
                .map(Some)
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
}
