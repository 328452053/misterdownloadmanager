//! Mister Download Manager's MCP server (Model Context Protocol). An AI assistant (Claude, Cursor,
//! VS Code, …) starts it and, through it, lists the running app's downloads, adds new ones and
//! pauses, resumes or removes them. A thin bridge to the app's automation API
//! (docs/command-line.md): nothing here downloads by itself. Guide: docs/ai-assistants.md.

use std::sync::Arc;

use mdm_ipc::Command;
use mdm_ipc::api::{API_OFF as API_OFF_CODE, ErrorAnswer, ListAnswer, NO_WINDOW as NO_WINDOW_CODE};
use rmcp::handler::server::{router::tool::ToolRouter, wrapper::Parameters};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;

/// How a tool reaches the app: [`mdm_ipc::request`] in the program, a stand-in in tests.
pub type Ask = Arc<dyn Fn(&Command) -> Result<String, String> + Send + Sync>;

/// Downloads listed when the assistant doesn't say how many.
const DEFAULT_LIMIT: usize = 100;

const NOT_RUNNING: &str = "Mister Download Manager isn't running. Ask the user to start it, then \
                           try again.";
const API_OFF: &str = "Mister Download Manager's automation API is off. Ask the user to turn it \
                       on once with `misterdownloadmanager-cli api on` (it stays on), then try \
                       again.";
const NO_WINDOW: &str = "Mister Download Manager runs without a window (headless), so it can't \
                         open Download video, where the user picks a video's quality. Ask the \
                         user to start it with its window, or to download the video with \
                         `misterdownloadmanager-cli video-get <address>`.";

const INSTRUCTIONS: &str = "Controls Mister Download Manager, the download manager running on \
    this computer. list_downloads shows its downloads with their ids (and optional id, status, \
    category, queue, or search filtering); pause_downloads, resume_downloads and \
    remove_downloads act on those ids; add_download adds an address (http, https, ftp, ftps \
    or a magnet link), and opens the app's Download video window for a video's page (a YouTube \
    or Vimeo video, ...), where the user picks the quality; download_video opens that window \
    for any web page's video, also one add_download doesn't know as a video's page; \
    start_queue starts a download queue (the main queue by default, or by name); stop_queue \
    stops a download queue (the main queue by default, or by name). \
    Listing and acting on downloads, stopping a queue, and starting a named queue need \
    the app's automation API, which the user turns on with `misterdownloadmanager-cli api on`. \
    Sizes, free space and speeds are in bytes and bytes per second.";

#[derive(Deserialize, JsonSchema, Default)]
pub struct ListArgs {
    /// Only the download with this id.
    pub id: Option<u64>,
    /// Only downloads with this status: Queued, Downloading, Stopped, Complete or Error.
    pub status: Option<String>,
    /// Only downloads whose file name or address contains this text (any case).
    pub search: Option<String>,
    /// Only downloads in this category (key in the app's categories: "General", "Compressed",
    /// "Documents", "Music", "Programs", "Video", or a custom category).
    pub category: Option<String>,
    /// Only downloads in this queue (the main queue by default, or by name).
    pub queue: Option<String>,
    /// At most this many, newest first (default 100).
    pub limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
pub struct AddArgs {
    /// The address: http, https, ftp or ftps, or a magnet link (the app then asks the user
    /// which of the torrent's files to take). A video's page (a YouTube watch address, a Vimeo
    /// video, ...) opens the app's Download video window, where the user picks the quality.
    pub url: String,
    /// The folder to save it in (default: the app's folder for that kind of file).
    pub folder: Option<String>,
    /// The file name to save it as (default: from the address or the server). For a video's
    /// page, its type follows the quality the user picks.
    pub file_name: Option<String>,
    /// A category for the download (key in the app's categories: "General", "Compressed",
    /// "Documents", "Music", "Programs", "Video", or a custom category; default: by file type).
    pub category: Option<String>,
    /// A queue by name: where the download waits (with `later`; default: main queue).
    pub queue: Option<String>,
    /// The checksum the finished file must have, as the command line's `--checksum` takes it
    /// (`sha256:…`, a bare hex value, …); the app refuses one it can't read.
    pub checksum: Option<String>,
    /// The page's address (Referer header), for links that need one or an expired link's renewal.
    pub referer: Option<String>,
    /// The User-Agent header to send with download requests.
    pub user_agent: Option<String>,
    /// A Cookie header to send with download requests (e.g. `session=xyz; uid=123`), for links
    /// that require authentication.
    #[serde(default, alias = "cookies")]
    pub cookie: Option<String>,
    /// true: do not save the download to the app's history or saved list.
    #[serde(default)]
    pub private: bool,
    /// true: only add it to the download queue, without starting it now.
    #[serde(default)]
    pub later: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct VideoArgs {
    /// The web page the video plays on (http or https), e.g. a YouTube watch page.
    pub url: String,
}

/// What the Download video window takes from a request besides the page (`Server::open_video`).
#[derive(Default)]
struct VideoContext {
    folder: Option<String>,
    file_name: Option<String>,
    referer: Option<String>,
    user_agent: Option<String>,
    cookie: Option<String>,
    private: bool,
}

#[derive(Deserialize, JsonSchema, Default)]
pub struct QueueArgs {
    /// The name of the download queue to start or stop (default: main queue).
    pub queue: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct IdsArgs {
    /// Download ids, from list_downloads.
    pub ids: Vec<u64>,
}

#[derive(Deserialize, JsonSchema)]
pub struct RemoveArgs {
    /// Download ids, from list_downloads. A running download must be paused first.
    pub ids: Vec<u64>,
    /// true: delete the downloaded files from the disk too; false (the default): keep them.
    #[serde(default)]
    pub delete_files: bool,
}

#[derive(Clone)]
pub struct Server {
    ask: Ask,
    tool_router: ToolRouter<Self>,
}

impl Server {
    pub fn new(ask: Ask) -> Self {
        Self {
            ask,
            tool_router: Self::tool_router(),
        }
    }

    /// The app's answer, or what went wrong in words the assistant can pass on. The channel
    /// blocks (up to a few seconds), so it runs off the async threads.
    async fn call(&self, cmd: Command) -> Result<String, String> {
        let ask = self.ask.clone();
        let answer = tokio::task::spawn_blocking(move || ask(&cmd))
            .await
            .map_err(|e| e.to_string())?;
        explain(answer)
    }

    /// Opens the app's Download video window for a video's page, as the browser's video button
    /// does, with what `context` gives the window (the folder, file name and sign-in), and asks
    /// the app whether it opened: an app started without a window can't, and says so (#3163).
    /// Nothing starts until the user picks a quality there. Every tool that hands a page to
    /// Download video goes through here.
    async fn open_video(&self, page: &str, context: VideoContext) -> Result<(), String> {
        self.call(Command {
            video_page: Some(page.to_owned()),
            video_page_answer: true,
            dir: context.folder,
            name: context.file_name,
            referer: context.referer,
            user_agent: context.user_agent,
            cookies: context.cookie,
            private: context.private,
            ..Default::default()
        })
        .await
        .map(drop)
    }

    /// add_download given a video's page ([`mdm_ipc::pages::is_video_page`]): downloaded as a
    /// file, it was the page's HTML, said Complete (#3163). Download video opens for it instead.
    async fn add_video_page(&self, url: String, args: AddArgs) -> Result<String, String> {
        let given = |v: Option<String>| v.filter(|s| !s.trim().is_empty());
        // What the window doesn't take: the user chooses Download Now or Later there.
        let unused: Vec<&str> = [
            ("later", args.later),
            ("queue", given(args.queue).is_some()),
            ("category", given(args.category).is_some()),
            ("checksum", given(args.checksum).is_some()),
        ]
        .into_iter()
        .filter_map(|(name, set)| set.then_some(name))
        .collect();
        let context = VideoContext {
            folder: given(args.folder),
            file_name: given(args.file_name),
            referer: given(args.referer),
            user_agent: given(args.user_agent),
            cookie: given(args.cookie),
            private: args.private,
        };
        self.open_video(&url, context).await?;
        let mut text = format!(
            "Opened {url} in Mister Download Manager's Download video window: the user picks the \
             quality there and starts it. It isn't in list_downloads until then."
        );
        if !unused.is_empty() {
            text.push_str(&format!(
                " Not used for a video's page: {}.",
                unused.join(", ")
            ));
        }
        Ok(text)
    }

    async fn act(&self, action: &str, ids: Vec<u64>) -> Result<String, String> {
        if ids.is_empty() {
            return Err("No download ids given (list_downloads shows them).".into());
        }
        self.call(Command {
            action: Some(action.into()),
            ids,
            ..Default::default()
        })
        .await
    }
}

#[tool_router]
impl Server {
    #[tool(
        description = "Lists Mister Download Manager's downloads, newest first: id, file, url, \
                       path, status (Queued, Downloading, Stopped, Complete or Error), category, \
                       size and downloaded (bytes; size null while unknown), speed (bytes per \
                       second), when it was added and, for a failed one, why (error); with the \
                       total speed, free disk space (bytes, null when unknown), available \
                       queues and categories, and how many match.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_downloads(
        &self,
        Parameters(args): Parameters<ListArgs>,
    ) -> Result<String, String> {
        let answer = self
            .call(Command {
                query: Some("list".into()),
                ..Default::default()
            })
            .await?;
        filter_list(&answer, &args)
    }

    #[tool(
        description = "Adds a download to Mister Download Manager and starts it (or only queues \
                       it, with later). If the list already has the address, the app asks the \
                       user what to do. A video's page (YouTube, Vimeo, Dailymotion, ...) isn't \
                       saved as a file: it opens the app's Download video window, with the \
                       folder, file name and sign-in given, where the user picks the quality and \
                       starts it.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn add_download(&self, Parameters(args): Parameters<AddArgs>) -> Result<String, String> {
        let url = args.url.trim().to_owned();
        if !addable(&url) {
            return Err(format!(
                "{url:?} isn't an address Mister Download Manager downloads: it takes http, \
                 https, ftp and ftps addresses and magnet links."
            ));
        }
        if url::Url::parse(&url).is_ok_and(|u| mdm_ipc::pages::is_video_page(&u)) {
            return self.add_video_page(url, args).await;
        }
        let queue = args.queue.filter(|q| !q.trim().is_empty());
        let category = args.category.filter(|c| !c.trim().is_empty());
        self.call(Command {
            url: Some(url.clone()),
            dir: args.folder.filter(|d| !d.trim().is_empty()),
            name: args.file_name.filter(|n| !n.trim().is_empty()),
            category: category.clone(),
            queue: queue.clone(),
            checksum: args.checksum.filter(|c| !c.trim().is_empty()),
            referer: args.referer.filter(|r| !r.trim().is_empty()),
            user_agent: args.user_agent.filter(|u| !u.trim().is_empty()),
            cookies: args.cookie.filter(|c| !c.trim().is_empty()),
            later: args.later,
            private: args.private,
            silent: true,
            ..Default::default()
        })
        .await?;
        Ok(if args.later {
            match queue {
                Some(q) => {
                    format!("Added {url} to queue \"{q}\" (not started). list_downloads shows it.")
                }
                None => {
                    format!("Added {url} to the main queue (not started). list_downloads shows it.")
                }
            }
        } else {
            format!("Added {url} and started it. list_downloads shows its progress.")
        })
    }

    #[tool(
        description = "Pauses running downloads by id. Answers {\"done\": [ids], \"skipped\": \
                       [{\"id\", \"why\"}]}.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn pause_downloads(
        &self,
        Parameters(args): Parameters<IdsArgs>,
    ) -> Result<String, String> {
        self.act("pause", args.ids).await
    }

    #[tool(
        description = "Starts or resumes stopped, queued or failed downloads by id. Answers \
                       {\"done\": [ids], \"skipped\": [{\"id\", \"why\"}]}.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn resume_downloads(
        &self,
        Parameters(args): Parameters<IdsArgs>,
    ) -> Result<String, String> {
        self.act("start", args.ids).await
    }

    #[tool(
        description = "Removes downloads from Mister Download Manager's list by id, keeping \
                       their files, or deleting them from the disk too with delete_files. A \
                       running download must be paused first. Answers {\"done\": [ids], \
                       \"skipped\": [{\"id\", \"why\"}]}.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true
        )
    )]
    async fn remove_downloads(
        &self,
        Parameters(args): Parameters<RemoveArgs>,
    ) -> Result<String, String> {
        let action = if args.delete_files {
            "delete"
        } else {
            "remove"
        };
        self.act(action, args.ids).await
    }

    #[tool(
        description = "Opens Mister Download Manager's Download video window for the video on a \
                       web page (YouTube and the many other sites the app's video downloader \
                       knows), also a page add_download doesn't know as a video's. The app looks \
                       the page up there; the user picks the quality and starts it, and \
                       list_downloads shows it once started.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn download_video(
        &self,
        Parameters(args): Parameters<VideoArgs>,
    ) -> Result<String, String> {
        let url = args.url.trim().to_owned();
        if !url::Url::parse(&url)
            .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
        {
            return Err(format!(
                "{url:?} isn't a web page's address: give an http or https one."
            ));
        }
        self.open_video(&url, VideoContext::default()).await?;
        Ok(format!(
            "Opened the Download video window for {url}. The user picks the quality and starts \
             it there; list_downloads shows it once started."
        ))
    }

    #[tool(
        description = "Starts Mister Download Manager's download queue (starts the main queue \
                       if omitted, or a queue by name).",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn start_queue(&self, Parameters(args): Parameters<QueueArgs>) -> Result<String, String> {
        let queue = args.queue.filter(|q| !q.trim().is_empty());
        match queue {
            Some(ref q) => {
                self.call(Command {
                    action: Some("start_queue".into()),
                    queue: Some(q.clone()),
                    ..Default::default()
                })
                .await?;
                Ok(format!("Started download queue \"{q}\"."))
            }
            None => {
                self.call(Command {
                    start_queue: true,
                    ..Default::default()
                })
                .await?;
                Ok("Started the main download queue.".into())
            }
        }
    }

    #[tool(
        description = "Stops Mister Download Manager's download queue (stops the main queue \
                       if omitted, or a queue by name).",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn stop_queue(&self, Parameters(args): Parameters<QueueArgs>) -> Result<String, String> {
        let queue = args.queue.filter(|q| !q.trim().is_empty());
        self.call(Command {
            action: Some("stop_queue".into()),
            queue: queue.clone(),
            ..Default::default()
        })
        .await?;
        Ok(match queue {
            Some(q) => format!("Stopped download queue \"{q}\"."),
            None => "Stopped the main download queue.".into(),
        })
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Server {
    fn get_info(&self) -> rmcp::model::ServerConfig {
        rmcp::model::ServerConfig::new(
            rmcp::model::ServerCapabilities::builder()
                .enable_tools()
                .build(),
        )
        .with_server_info(rmcp::model::Implementation::new(
            "misterdownloadmanager",
            env!("CARGO_PKG_VERSION"),
        ))
        .with_instructions(INSTRUCTIONS)
    }
}

/// The app's answer read: a channel failure, a timeout, a refusal or an `{"error"}` become the
/// tool's error.
fn explain(answer: Result<String, String>) -> Result<String, String> {
    let answer = answer.map_err(|e| format!("{NOT_RUNNING} ({e})"))?;
    match answer.as_str() {
        "timeout" => {
            return Err(
                "Mister Download Manager didn't answer in time (a dialog may be open \
                        in it); try again."
                    .into(),
            );
        }
        "denied" => {
            return Err(
                "Mister Download Manager refused the request: its channel file \
                        (ipc.json) is from another start. Ask the user to restart the app."
                    .into(),
            );
        }
        "gone" => {
            return Err(
                "Mister Download Manager is closing; try again once it has started.".into(),
            );
        }
        // The channel itself, not an answer: more connections than it takes at once, or a
        // request over its line limit. Neither is a success.
        "busy" => {
            return Err("Mister Download Manager is busy with other requests; try again.".into());
        }
        "too-large" => {
            return Err("Mister Download Manager didn't take the request: it is too large.".into());
        }
        _ => {}
    }
    if let Ok(e) = serde_json::from_str::<ErrorAnswer>(&answer) {
        return Err(if e.code.as_deref() == Some(API_OFF_CODE) {
            API_OFF.into()
        } else if e.code.as_deref() == Some(NO_WINDOW_CODE) {
            NO_WINDOW.into()
        } else {
            format!("Mister Download Manager: {}", e.error)
        });
    }
    Ok(answer)
}

/// What the app adds (`mdm_engine::supported`, and magnet links for Add torrent).
fn addable(url: &str) -> bool {
    if url
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("magnet:"))
    {
        return true;
    }
    url::Url::parse(url)
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https" | "ftp" | "ftps") && u.has_host())
}

/// The list answer cut to what was asked for, newest (highest id) first, with how many match.
fn filter_list(answer: &str, args: &ListArgs) -> Result<String, String> {
    let list: ListAnswer =
        serde_json::from_str(answer).map_err(|e| format!("unreadable answer: {e}"))?;
    let filter = mdm_ipc::api::ListFilter {
        id: args.id,
        status: args.status.as_deref(),
        search: args.search.as_deref(),
        category: args.category.as_deref(),
        queue: args.queue.as_deref(),
        limit: None,
    };
    let filtered = list.filtered(&filter).map_err(|e| e.to_string())?;
    let matching = filtered.downloads.len();
    let mut downloads = filtered.downloads;
    downloads.truncate(args.limit.unwrap_or(DEFAULT_LIMIT));
    let mut obj = serde_json::json!({
        "downloads": downloads,
        "matching": matching,
        "speed": filtered.speed,
        "free": filtered.free,
    });
    if !filtered.queues.is_empty() {
        obj["queues"] = serde_json::to_value(&filtered.queues).unwrap_or_default();
    }
    if !filtered.categories.is_empty() {
        obj["categories"] = serde_json::to_value(&filtered.categories).unwrap_or_default();
    }
    Ok(obj.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const LIST: &str = r#"{"downloads":[
        {"id":1,"file":"ubuntu.iso","url":"https://releases.ubuntu.com/ubuntu.iso","status":"Complete","path":"/downloads/f","size":100,"downloaded":50,"speed":0,"added":null,"category":"Programs"},
        {"id":2,"file":"7z.exe","url":"https://www.7-zip.org/a/7z.exe","status":"Downloading","path":"/downloads/f","size":100,"downloaded":50,"speed":0,"added":null,"category":"Compressed"},
        {"id":3,"file":"report.pdf","url":"https://example.com/report.pdf","status":"Stopped","path":"/downloads/f","size":100,"downloaded":50,"speed":0,"added":null,"category":"Documents"}
    ],"speed":1234,"free":50000000000,"queues":[{"name":"Main","running":true,"ids":[1,2]},{"name":"Night","running":false,"ids":[3]}],"categories":[{"key":"Programs","name":"Programs"},{"key":"Compressed","name":"Compressed"},{"key":"Documents","name":"Documents"}]}"#;

    fn ids(answer: &str) -> Vec<u64> {
        let v: Value = serde_json::from_str(answer).unwrap();
        v["downloads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["id"].as_u64().unwrap())
            .collect()
    }

    #[test]
    fn lists_newest_first_filtered_and_cut() {
        let all = filter_list(LIST, &ListArgs::default()).unwrap();
        assert_eq!(ids(&all), [3, 2, 1]);
        assert!(
            all.contains(r#""matching":3"#)
                && all.contains(r#""speed":1234"#)
                && all.contains(r#""free":50000000000"#)
        );
        let args = ListArgs {
            id: Some(2),
            ..Default::default()
        };
        assert_eq!(ids(&filter_list(LIST, &args).unwrap()), [2]);
        let args = ListArgs {
            status: Some("downloading".into()),
            ..Default::default()
        };
        assert_eq!(ids(&filter_list(LIST, &args).unwrap()), [2]);
        let args = ListArgs {
            search: Some("UBUNTU".into()),
            ..Default::default()
        };
        assert_eq!(ids(&filter_list(LIST, &args).unwrap()), [1]);
        let args = ListArgs {
            category: Some("compressed".into()),
            ..Default::default()
        };
        assert_eq!(ids(&filter_list(LIST, &args).unwrap()), [2]);
        let args = ListArgs {
            queue: Some("night".into()),
            ..Default::default()
        };
        assert_eq!(ids(&filter_list(LIST, &args).unwrap()), [3]);
        let args = ListArgs {
            queue: Some("missing".into()),
            ..Default::default()
        };
        assert!(
            filter_list(LIST, &args)
                .unwrap_err()
                .contains("Unknown queue")
        );
        let args = ListArgs {
            limit: Some(1),
            ..Default::default()
        };
        let one = filter_list(LIST, &args).unwrap();
        assert_eq!(ids(&one), [3]);
        assert!(one.contains(r#""matching":3"#));
        let args = ListArgs {
            status: Some("paused".into()),
            ..Default::default()
        };
        assert!(
            filter_list(LIST, &args)
                .unwrap_err()
                .contains("Unknown status")
        );
    }

    #[test]
    fn explains_what_went_wrong() {
        assert!(
            explain(Err("refused".into()))
                .unwrap_err()
                .starts_with(NOT_RUNNING)
        );
        assert!(
            explain(Ok("timeout".into()))
                .unwrap_err()
                .contains("in time")
        );
        assert!(
            explain(Ok("denied".into()))
                .unwrap_err()
                .contains("restart")
        );
        assert!(explain(Ok("gone".into())).unwrap_err().contains("closing"));
        let off = r#"{"error":"the automation API is off","code":"api-off"}"#;
        assert_eq!(explain(Ok(off.into())).unwrap_err(), API_OFF);
        let headless = r#"{"error":"MDM runs without a window","code":"no-window"}"#;
        assert_eq!(explain(Ok(headless.into())).unwrap_err(), NO_WINDOW);
        let other = r#"{"error":"unknown action \"x\""}"#;
        assert!(
            explain(Ok(other.into()))
                .unwrap_err()
                .contains("unknown action")
        );
        assert_eq!(explain(Ok("ok".into())).unwrap(), "ok");
    }

    #[test]
    fn adds_only_what_the_app_downloads() {
        assert!(addable("https://example.com/a.zip"));
        assert!(addable("ftp://example.com/a.zip"));
        assert!(addable("MAGNET:?xt=urn:btih:abc"));
        assert!(!addable("file:///etc/passwd"));
        assert!(!addable("javascript:alert(1)"));
        assert!(!addable("example.com/a.zip"));
    }
}
