use std::path::{Path, PathBuf};

use bowerbird_core::plugin::{
    ClientDownloadId, DownloadClient, DownloadFile, DownloadStatus, RemoveFiles,
};
use bowerbird_core::{ErrorKind, OperationError, Release};
use bowerbird_http::{HttpClient, HttpError, RateLimitKey};
use futures::FutureExt;
use futures::future::BoxFuture;
use reqwest::header::{COOKIE, LOCATION, SET_COOKIE};
use reqwest::multipart::{Form, Part};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use tokio::sync::Mutex;

use crate::info_hash::InfoHash;
use crate::qbittorrent_settings::{QbittorrentLogin, QbittorrentSettings, map_path};
use crate::torrent::{NO_ETA, TorrentFile, TorrentInfo, download_state};

/// What `torrents/add` gets: never the Indexer's URL, which may hold an API key.
enum Upload {
    Magnet(String),
    Torrent(Vec<u8>),
}

/// URL schemes are case-insensitive.
fn is_magnet(link: &str) -> bool {
    link.get(..7)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("magnet:"))
}

#[derive(Debug, thiserror::Error)]
pub enum QbittorrentError {
    #[error("qbittorrent.url is not a URL: {0}")]
    Url(url::ParseError),
}

/// The Download client for qBittorrent's Web API v2 (qBittorrent 4.1 and later).
pub struct Qbittorrent {
    http: HttpClient,
    /// No trailing slash; may carry a reverse proxy's path prefix.
    base: String,
    settings: QbittorrentSettings,
    /// `name=value` as qBittorrent set it: qBittorrent 5 lets the cookie be renamed.
    /// Held across a login, so parallel calls log in once.
    cookie: Mutex<Option<String>>,
}

impl Qbittorrent {
    /// `None` when `url` is unset: the client is off.
    pub fn new(
        settings: QbittorrentSettings,
        http: HttpClient,
    ) -> Result<Option<Self>, QbittorrentError> {
        let Some(url) = &settings.url else {
            return Ok(None);
        };
        url::Url::parse(url).map_err(QbittorrentError::Url)?;
        Ok(Some(Self {
            http,
            base: url.trim_end_matches('/').to_owned(),
            settings,
            cookie: Mutex::new(None),
        }))
    }

    /// Every torrent in Bowerbird's category.
    pub(crate) async fn list(&self) -> Result<Vec<TorrentInfo>, OperationError> {
        self.json(|c| {
            c.request(Method::GET, "torrents/info")
                .query(&[("category", c.settings.category.as_str())])
        })
        .await
    }

    pub(crate) fn map_path(&self, path: &Path) -> PathBuf {
        map_path(&self.settings.path_mappings, path)
    }

    fn request(&self, method: Method, endpoint: &str) -> RequestBuilder {
        self.http
            .request(method, &format!("{}/api/v2/{endpoint}", self.base))
    }

    async fn login(&self, login: &QbittorrentLogin) -> Result<String, OperationError> {
        let form = [
            ("username", login.username.expose()),
            ("password", login.password.expose()),
        ];
        let response = self
            .http
            .send(self.request(Method::POST, "auth/login").form(&form))
            .await?;
        let response = self.check(response)?;
        let cookie = response
            .headers()
            .get(SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .map(str::to_owned);
        // A refused login is still a 200, with body `Fails.` and no cookie.
        cookie.ok_or_else(|| {
            OperationError::new(
                ErrorKind::Unavailable,
                "qBittorrent refused the username or password",
            )
            .with_hint("check qbittorrent.login")
        })
    }

    /// The cookie to send, logging in when there is none or it is `stale`.
    async fn cookie(&self, stale: Option<&str>) -> Result<Option<String>, OperationError> {
        let Some(login) = &self.settings.login else {
            return Ok(None);
        };
        let mut cookie = self.cookie.lock().await;
        if let Some(current) = cookie.as_deref()
            && Some(current) != stale
        {
            return Ok(Some(current.to_owned()));
        }
        let fresh = self.login(login).await?;
        *cookie = Some(fresh.clone());
        Ok(Some(fresh))
    }

    /// Logs in again once on a 403: qBittorrent forgets sessions on restart and after
    /// its timeout. `build` runs per try because a multipart body cannot be cloned.
    async fn send_unchecked(
        &self,
        build: impl Fn(&Self) -> RequestBuilder,
    ) -> Result<Response, OperationError> {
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
            StatusCode::FORBIDDEN => error.with_hint(
                "check qbittorrent.login, or whether qBittorrent banned Bowerbird's address",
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
        let torrents: Vec<TorrentInfo> = self
            .json(|c| {
                c.request(Method::GET, "torrents/info")
                    .query(&[("hashes", id.as_str())])
            })
            .await?;
        Ok(torrents.into_iter().next())
    }

    async fn add_release(&self, release: &Release) -> Result<ClientDownloadId, OperationError> {
        let link = release.link.as_str();
        // Fetched here, not by qBittorrent: its add call does not answer with the hash,
        // and the Indexer may be out of qBittorrent's reach.
        let upload = if is_magnet(link) {
            Upload::Magnet(link.to_owned())
        } else {
            self.fetch_link(release).await?
        };
        let hash = match &upload {
            Upload::Magnet(magnet) => InfoHash::from_magnet(magnet).ok_or_else(|| {
                OperationError::new(
                    ErrorKind::InvalidInput,
                    format!("the magnet for {} has no v1 info hash", release.name),
                )
            })?,
            Upload::Torrent(torrent) => InfoHash::from_torrent(torrent).ok_or_else(|| {
                OperationError::new(
                    ErrorKind::InvalidInput,
                    format!("the link for {} is not a v1 torrent file", release.name),
                )
            })?,
        };
        let id = ClientDownloadId::from(hash);
        let response = self
            .send(|c| {
                c.request(Method::POST, "torrents/add")
                    .multipart(c.add_form(&id, &upload))
            })
            .await?;
        let body = response.text().await.map_err(HttpError::from)?;
        if body.trim() != "Fails." {
            return Ok(id);
        }
        // `Fails.` also means qBittorrent already has it: ours only if it is in our
        // category, or a later remove would delete another user's files.
        match self.info(&id).await? {
            // It refused this torrent; retrying the same one would loop.
            None => Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("qBittorrent did not add {}", release.name),
            )),
            Some(torrent) if torrent.category != self.settings.category => {
                Err(OperationError::new(
                    ErrorKind::Conflict,
                    format!(
                        "qBittorrent already has {} outside the {} category",
                        release.name, self.settings.category
                    ),
                ))
            }
            Some(_) => Ok(id),
        }
    }

    /// A torrent file, or the magnet the link redirects to. The link is the Indexer's, so
    /// it counts against that Indexer's rate limit.
    async fn fetch_link(&self, release: &Release) -> Result<Upload, OperationError> {
        let response = self
            .http
            .send_limited(
                &RateLimitKey::indexer(&release.indexer_id),
                self.http.request(Method::GET, release.link.as_str()),
            )
            .await?;
        let status = response.status();
        let magnet = response
            .headers()
            .get(LOCATION)
            .and_then(|location| location.to_str().ok())
            .filter(|location| is_magnet(location));
        if let (true, Some(magnet)) = (status.is_redirection(), magnet) {
            return Ok(Upload::Magnet(magnet.to_owned()));
        }
        if !status.is_success() {
            let error = HttpError::status(response.url(), status);
            // A wrong or expired key is the Indexer's fault, not the Release's. The message
            // names no Release: the Engine says so once per reason.
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                return Err(OperationError::new(
                    ErrorKind::Forbidden,
                    format!("{error} for a Release link: check its key"),
                ));
            }
            // The link expired or was removed: retrying it every poll would never end.
            // 408 and 429 are transient, as in `SinkError::is_permanent`; a 5xx is the Indexer
            // being down.
            if status.is_client_error()
                && status != StatusCode::REQUEST_TIMEOUT
                && status != StatusCode::TOO_MANY_REQUESTS
            {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    format!("the Indexer refused the link for {}: {error}", release.name),
                ));
            }
            return Err(error.into());
        }
        Ok(Upload::Torrent(
            response.bytes().await.map_err(HttpError::from)?.to_vec(),
        ))
    }

    fn add_form(&self, id: &ClientDownloadId, upload: &Upload) -> Form {
        let mut form = Form::new().text("category", self.settings.category.clone());
        form = match upload {
            Upload::Torrent(bytes) => form.part(
                "torrents",
                Part::bytes(bytes.clone()).file_name(format!("{id}.torrent")),
            ),
            Upload::Magnet(magnet) => form.text("urls", magnet.clone()),
        };
        if let Some(save_path) = &self.settings.save_path {
            // Under automatic management the category's path would win.
            form = form
                .text("savepath", save_path.to_string_lossy().into_owned())
                .text("autoTMM", "false");
        }
        form
    }

    async fn download_status(
        &self,
        id: &ClientDownloadId,
    ) -> Result<DownloadStatus, OperationError> {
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
        let files: Vec<TorrentFile> = parse(self.check(response)?).await?;
        let root = self.map_path(info.files_root());
        let files = files
            .into_iter()
            .map(|file| DownloadFile {
                path: root.join(&file.name),
                bytes: file.size,
            })
            .collect();
        let (state, message) = download_state(&info.state);
        Ok(DownloadStatus {
            state,
            progress: info.progress,
            message,
            files,
            bytes: Some(info.size),
            bytes_done: info.amount_left.map(|left| info.size.saturating_sub(left)),
            bytes_per_second: info.dlspeed,
            seconds_left: info.eta.filter(|eta| *eta < NO_ETA),
            ratio: info.ratio,
        })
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

async fn parse<T: DeserializeOwned>(response: Response) -> Result<T, OperationError> {
    let body = response.bytes().await.map_err(HttpError::from)?;
    serde_json::from_slice(&body).map_err(|error| {
        OperationError::new(
            ErrorKind::Unavailable,
            format!("qBittorrent sent JSON Bowerbird cannot read: {error}"),
        )
    })
}

impl DownloadClient for Qbittorrent {
    fn add<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        self.add_release(release).boxed()
    }

    fn status<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<DownloadStatus, OperationError>> {
        self.download_status(id).boxed()
    }

    fn remove<'a>(
        &'a self,
        id: &'a ClientDownloadId,
        files: RemoveFiles,
    ) -> BoxFuture<'a, Result<(), OperationError>> {
        self.delete(id, files).boxed()
    }
}
