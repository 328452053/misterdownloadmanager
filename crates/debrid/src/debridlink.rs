//! Debrid-Link's API v2, as documented at <https://debrid-link.com/api_doc/v2/introduction>
//! (read 2026-12-13). Only what MDM uses: the account (`account/infos`), the hosts list
//! (`downloader/hosts`), links (`downloader/add`, then `downloader/list` while one is processed)
//! and torrents (`seedbox/add`, `seedbox/list`, `seedbox/{id}/remove`).
//!
//! - Every call carries `Authorization: Bearer <key>`: the private API key the user makes on the
//!   service's API key page (the documentation's other way, `?access_token=`, ends up in logs and
//!   is never used). Its OAuth2 sign-in needs an app registered by MDM's maintainer: until then,
//!   the key is pasted.
//! - Bodies are JSON. Every answer is `{"success": true, "value": …}`, or an HTTP 4xx/5xx with
//!   `{"success": false, "error": "<code>"}` (`badToken`, `hostNotValid`, `maxData`…).
//! - A link's answer is one link, or a list when the link is a folder; `isProcessing` asks to
//!   wait before downloading. A torrent's files are ready when each says `downloadPercent` 100.

use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::torrents::{RemoteFile, Status};
use crate::{Fault, Http, ServiceKind};

/// Where Debrid-Link answers (tests: the lab server's `/dl/api/v2/`).
pub const BASE: &str = "https://debrid-link.com/api/v2/";

#[derive(Debug, Deserialize)]
struct Envelope {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    value: Value,
}

/// What an error code means for MDM (the documentation's list of codes, `api_doc/errors`).
pub(crate) fn fault_of(code: &str) -> Fault {
    use mdm_engine::ServiceFault as F;
    Fault::Service(match code {
        "badToken" | "access_denied" | "invalid_grant" => F::SignIn,
        // A free account whose e-mail address isn't confirmed yet.
        "unverifiedEmail" => F::AccountBlocked,
        "hostNotValid" => return Fault::Unsupported,
        "notFreeHost" => F::NotPremium,
        "maintenanceHost" | "fileNotAvailable" => F::HostDown,
        "maxLink" | "maxLinkHost" | "maxData" | "maxDataHost" | "maxTorrent" => F::LimitReached,
        "maxTransfer" => F::TooManyActive,
        // "Please retry later (~1h)".
        "floodDetected" => F::TooManyRequests(Some(Duration::from_secs(3600))),
        "fileNotFound" | "badFileUrl" | "badId" => F::FileUnavailable,
        "badFilePassword" => F::PasswordNeeded,
        "infringingFile" => F::FileRefused,
        "notAddTorrent" | "badTorrentFile" => F::TorrentUnavailable,
        "torrentTooBig" => F::Other("the torrent is too big or has too many files".into()),
        "notDebrid" | "freeServerOverload" | "internalError" | "server_error" => F::ServiceDown,
        other => F::Other(other.to_owned()),
    })
}

/// An answer's `value`, or its error.
fn read(status: u16, body: &[u8], retry: Option<u64>) -> Result<Value, Fault> {
    use mdm_engine::ServiceFault as F;
    if status == 429 {
        return Err(Fault::Service(F::TooManyRequests(
            retry.map(Duration::from_secs),
        )));
    }
    let Ok(e) = serde_json::from_slice::<Envelope>(body) else {
        return Err(Fault::Service(if status >= 500 {
            F::ServiceDown
        } else {
            F::Other("an answer MDM can't read".into())
        }));
    };
    match e.error.filter(|c| !c.is_empty()) {
        Some(code) => Err(fault_of(&code)),
        None if !e.success || !(200..300).contains(&status) => {
            Err(Fault::Service(if status >= 500 {
                F::ServiceDown
            } else {
                F::Other("an answer MDM can't read".into())
            }))
        }
        None => Ok(e.value),
    }
}

fn value<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, Fault> {
    serde_json::from_value(v).map_err(|_| {
        Fault::Service(mdm_engine::ServiceFault::Other(
            "an answer MDM can't read".into(),
        ))
    })
}

async fn call(http: &Http, req: reqwest::RequestBuilder) -> Result<Value, Fault> {
    let (status, body, retry) = http.send(ServiceKind::DebridLink, req).await?;
    read(status, &body, retry)
}

fn url(http: &Http, path: &str) -> Url {
    http.services.dl.join(path).expect("relative")
}

/// `GET account/infos`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct User {
    #[serde(default)]
    pub username: String,
    /// 0 free, 1 premium, 2 premium for life.
    #[serde(default)]
    pub account_type: i64,
    /// Seconds of premium left (0 for a free account).
    #[serde(default)]
    pub premium_left: i64,
}

pub(crate) async fn user(http: &Http, key: &str) -> Result<User, Fault> {
    value(call(http, http.get(&url(http, "account/infos")).bearer_auth(key)).await?)
}

#[derive(Debug, Deserialize)]
struct Host {
    #[serde(default)]
    domains: Vec<String>,
}

/// `GET downloader/hosts?keys=name,domains` (public): every domain of every host it takes (as
/// the documentation asks instead of its older `downloader/domains`).
pub(crate) async fn domains(http: &Http) -> Result<Vec<String>, Fault> {
    let mut u = url(http, "downloader/hosts");
    u.query_pairs_mut().append_pair("keys", "name,domains");
    let hosts: Vec<Host> = value(call(http, http.get(&u)).await?)?;
    Ok(hosts.into_iter().flat_map(|h| h.domains).collect())
}

/// A link in `downloader/add`'s and `downloader/list`'s answers.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Link {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub download_url: String,
    /// The most connections (0: not said).
    #[serde(default)]
    pub chunk: i64,
    /// May be an estimate.
    #[serde(default)]
    pub size: i64,
    /// The service prepares the file first: wait before downloading.
    #[serde(default)]
    pub is_processing: bool,
}

/// `POST downloader/add` (`url`): the link, or None when the link is a folder of several (not a
/// file, as Premiumize's several entries).
pub(crate) async fn add(http: &Http, key: &str, link: &Url) -> Result<Option<Link>, Fault> {
    let v = call(
        http,
        http.post_json(
            &url(http, "downloader/add"),
            &serde_json::json!({ "url": link.as_str() }),
        )
        .bearer_auth(key),
    )
    .await?;
    match v {
        Value::Array(mut a) if a.len() == 1 => value(a.swap_remove(0)).map(Some),
        Value::Array(_) => Ok(None),
        v => value(v).map(Some),
    }
}

/// `GET downloader/list?ids=`: one link again (while the service processes it).
pub(crate) async fn link(http: &Http, key: &str, id: &str) -> Result<Link, Fault> {
    let mut u = url(http, "downloader/list");
    u.query_pairs_mut().append_pair("ids", crate::plain_id(id)?);
    let list: Vec<Link> = value(call(http, http.get(&u).bearer_auth(key)).await?)?;
    list.into_iter()
        .find(|l| l.id == id)
        .ok_or(Fault::Service(mdm_engine::ServiceFault::FileUnavailable))
}

/// `POST seedbox/add` (`url`: the magnet link; `wait` false: every file, at once): its id.
pub(crate) async fn add_magnet(http: &Http, key: &str, magnet: &str) -> Result<String, Fault> {
    #[derive(Deserialize)]
    struct Added {
        id: String,
    }
    let a: Added = value(
        call(
            http,
            http.post_json(
                &url(http, "seedbox/add"),
                &serde_json::json!({ "url": magnet, "wait": false }),
            )
            .bearer_auth(key),
        )
        .await?,
    )?;
    crate::plain_id(&a.id).map(str::to_owned)
}

/// A torrent in `seedbox/list`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Torrent {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// 0 paused, 1 queued, 2 verifying, 4 downloading, 8 seeding, 100 finished.
    #[serde(default)]
    pub status: i64,
    /// 0 to 100.
    #[serde(default)]
    pub download_percent: f64,
    #[serde(default)]
    pub files: Vec<Node>,
}

/// A file, or with `structureType=tree` a folder of them (`type` "folder", its `files`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Node {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub download_url: String,
    #[serde(default)]
    pub download_percent: f64,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub files: Vec<Node>,
}

/// The tree's files, each with its path under the torrent (`/`-separated), and whether every one
/// is ready.
pub(crate) fn flatten(nodes: &[Node], prefix: &str, out: &mut Vec<RemoteFile>) -> bool {
    let mut ready = true;
    for n in nodes {
        let path = if prefix.is_empty() {
            n.name.clone()
        } else {
            format!("{prefix}/{}", n.name)
        };
        if n.kind == "folder" || (!n.files.is_empty() && n.download_url.is_empty()) {
            ready &= flatten(&n.files, &path, out);
        } else {
            ready &= n.download_percent >= 100.0 && !n.download_url.is_empty();
            out.push(RemoteFile {
                path,
                size: n.size,
                link: n.download_url.clone(),
            });
        }
    }
    ready
}

/// What the service says about a torrent: still at it, or finished with its files.
pub(crate) fn torrent_state(t: Torrent) -> Status {
    let what = match t.status {
        0 => "paused",
        1 => "queued",
        2 => "verifying",
        4 => "downloading",
        8 => "seeding",
        100 => "finished",
        _ => "working",
    };
    let mut files = Vec::new();
    let ready = flatten(&t.files, "", &mut files);
    if ready && !files.is_empty() {
        return Status::Ready {
            name: t.name,
            files,
            partial: false,
        };
    }
    Status::Working {
        progress: Some((t.download_percent / 100.0).clamp(0.0, 1.0) as f32),
        what: what.into(),
    }
}

/// `GET seedbox/list?ids=&structureType=tree`: how the torrent is doing (gone from the list: it
/// can't be had any more).
pub(crate) async fn torrent_status(http: &Http, key: &str, id: &str) -> Result<Status, Fault> {
    let mut u = url(http, "seedbox/list");
    u.query_pairs_mut()
        .append_pair("ids", crate::plain_id(id)?)
        .append_pair("structureType", "tree");
    let list: Vec<Torrent> = value(call(http, http.get(&u).bearer_auth(key)).await?)?;
    Ok(match list.into_iter().find(|t| t.id == id) {
        Some(t) => torrent_state(t),
        None => Status::Failed(mdm_engine::ServiceFault::TorrentUnavailable),
    })
}

/// `DELETE seedbox/{id}/remove`.
pub(crate) async fn torrent_delete(http: &Http, key: &str, id: &str) -> Result<(), Fault> {
    let u = url(http, &format!("seedbox/{}/remove", crate::plain_id(id)?));
    call(http, http.delete(&u).bearer_auth(key))
        .await
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdm_engine::ServiceFault as F;

    #[test]
    fn the_documented_answers_read() {
        // The documentation's own samples.
        let account =
            br#"{"success": true, "value": {"username": "Amy", "email": "p**d@deb*******k",
            "emailVerified": true, "accountType": 1, "premiumLeft": 3628800, "pts": 500,
            "registerDate": "2009-06-20", "serverDetected": false, "settings": {"https": true}}}"#;
        let u: User = value(read(200, account, None).unwrap()).unwrap();
        assert_eq!(
            (u.username.as_str(), u.account_type, u.premium_left),
            ("Amy", 1, 3628800)
        );
        let link = br#"{"success": true, "value": {"created": 1797141386,
            "id": "ab034778198a045c1ed80be271cdd029b76874f6fc", "name": "Host.link.filename.ext",
            "url": "http://host.ext/file/...", "downloadUrl": "https://dl6.debrid.link/dl/...",
            "expired": false, "chunk": 8, "host": "host", "size": 125002}}"#;
        let l: Link = value(read(200, link, None).unwrap()).unwrap();
        assert_eq!(
            (l.name.as_str(), l.chunk, l.size, l.is_processing),
            ("Host.link.filename.ext", 8, 125002, false)
        );
        let hosts = br#"{"success": true, "value": [{"name": "uploaded", "type": "host",
            "status": 1, "isFree": true, "domains": ["uploaded.net", "uploaded.to", "ul.to"],
            "regexs": ["(https?:\\/\\/)?(www\\.)?(ul|uploaded)"]}]}"#;
        let h: Vec<Host> = value(read(200, hosts, None).unwrap()).unwrap();
        assert_eq!(h[0].domains, ["uploaded.net", "uploaded.to", "ul.to"]);
        // An error: HTTP 4xx/5xx, the code in `error`.
        let bad = br#"{"success": false, "error": "badToken"}"#;
        assert_eq!(read(401, bad, None).unwrap_err(), Fault::Service(F::SignIn));
        let host = br#"{"success": false, "error": "hostNotValid"}"#;
        assert_eq!(read(400, host, None).unwrap_err(), Fault::Unsupported);
        // Not JSON from a failing server; a 429 with its wait.
        assert_eq!(
            read(502, b"<html>Bad gateway</html>", None).unwrap_err(),
            Fault::Service(F::ServiceDown)
        );
        assert_eq!(
            read(429, b"", Some(7)).unwrap_err(),
            Fault::Service(F::TooManyRequests(Some(Duration::from_secs(7))))
        );
        // Success said false without a code, or a wrong shape: never a panic.
        assert!(read(200, br#"{"success": false}"#, None).is_err());
        assert!(value::<User>(serde_json::json!("not an object")).is_err());
    }

    #[test]
    fn documented_codes_mean_what_they_say() {
        assert_eq!(fault_of("badToken"), Fault::Service(F::SignIn));
        assert_eq!(fault_of("hostNotValid"), Fault::Unsupported);
        assert_eq!(fault_of("notFreeHost"), Fault::Service(F::NotPremium));
        for quota in [
            "maxLink",
            "maxLinkHost",
            "maxData",
            "maxDataHost",
            "maxTorrent",
        ] {
            assert_eq!(fault_of(quota), Fault::Service(F::LimitReached), "{quota}");
        }
        assert_eq!(fault_of("maxTransfer"), Fault::Service(F::TooManyActive));
        assert_eq!(
            fault_of("floodDetected"),
            Fault::Service(F::TooManyRequests(Some(Duration::from_secs(3600))))
        );
        assert_eq!(fault_of("fileNotFound"), Fault::Service(F::FileUnavailable));
        assert_eq!(fault_of("maintenanceHost"), Fault::Service(F::HostDown));
        assert_eq!(
            fault_of("badFilePassword"),
            Fault::Service(F::PasswordNeeded)
        );
        assert_eq!(
            fault_of("notAddTorrent"),
            Fault::Service(F::TorrentUnavailable)
        );
        assert_eq!(
            fault_of("aNewCode"),
            Fault::Service(F::Other("aNewCode".into()))
        );
    }

    #[test]
    fn a_torrents_tree_and_list_give_its_files_once_all_are_ready() {
        // The documentation's sample (`structureType=list`): names only, all at 100%.
        let list: Torrent = serde_json::from_str(
            r#"{"id": "2115ca3cf4356d24510", "name": "The name of torrent", "status": 8,
            "downloadPercent": 100, "isZip": false, "files": [
            {"id": "2115ca3cf4356d24510-1", "name": "The.file.name.ext", "size": 1278087873,
             "downloadUrl": "https://seed20.debrid.link/dl/a", "downloadPercent": 100}]}"#,
        )
        .unwrap();
        let Status::Ready { name, files, .. } = torrent_state(list) else {
            panic!("ready")
        };
        assert_eq!(name, "The name of torrent");
        assert_eq!(
            (files[0].path.as_str(), files[0].size),
            ("The.file.name.ext", 1278087873)
        );
        // A tree: the folders give the paths.
        let tree: Torrent = serde_json::from_str(
            r#"{"id": "t1", "name": "Show", "status": 100, "downloadPercent": 100, "files": [
            {"type": "file", "i": 0, "name": "a.mkv", "size": 2, "downloadUrl": "https://x/a", "downloadPercent": 100},
            {"type": "folder", "name": "Sub", "files": [
              {"type": "file", "i": 1, "name": "b.srt", "size": 1, "downloadUrl": "https://x/b", "downloadPercent": 100}]}]}"#,
        )
        .unwrap();
        let Status::Ready { files, .. } = torrent_state(tree) else {
            panic!("ready")
        };
        assert_eq!(
            files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            ["a.mkv", "Sub/b.srt"]
        );
        // One file not there yet: still at work, as far as the torrent says.
        let busy: Torrent = serde_json::from_str(
            r#"{"id": "t1", "name": "Show", "status": 4, "downloadPercent": 42, "files": [
            {"type": "file", "name": "a.mkv", "downloadUrl": "https://x/a", "downloadPercent": 100},
            {"type": "file", "name": "b.mkv", "downloadUrl": "", "downloadPercent": 10}]}"#,
        )
        .unwrap();
        assert_eq!(
            torrent_state(busy),
            Status::Working {
                progress: Some(0.42),
                what: "downloading".into()
            }
        );
        // No files listed yet (the metadata comes later): at work, not ready.
        let new: Torrent =
            serde_json::from_str(r#"{"id": "t1", "status": 1, "files": []}"#).unwrap();
        assert!(matches!(torrent_state(new), Status::Working { .. }));
    }
}
