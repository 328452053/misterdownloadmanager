//! Addresses of pages that hold a video, not of files: Add URL hands these to the video window
//! (yt-dlp) instead of downloading the page itself. Only addresses whose shape says "one video"
//! are listed — a channel, a search or a home page is left alone. Any other address that turns
//! out to be a web page is offered to the video window after the probe (Add URL).
//!
//! Here, with the command channel, so the app, its helpers (mdm-tools, which re-exports it) and
//! the MCP server's add_download (#3163) read addresses alike; it needs only `url`.

use url::Url;

/// Whether `url` is a video's page on a site yt-dlp reads (YouTube, Vimeo, Dailymotion, Twitch,
/// TikTok, X, Instagram, Facebook, Reddit, SoundCloud, Bilibili, Rumble), and the share links
/// that lead to one video there (TikTok's short links, Facebook's `share/r/`, `share/v/`).
pub fn is_video_page(url: &Url) -> bool {
    let Some(host) = site(url) else {
        return false;
    };
    let host = host.as_str();
    let path = url.path();
    // A stream's own address — an HLS playlist (`.m3u8`) or DASH's (`.mpd`) — is a video page in
    // this sense: yt-dlp reads the playlist and its qualities, and what is downloaded is merged
    // into one playable file. Pasting a playlist used to download the playlist itself.
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".m3u8") || lower.ends_with(".mpd") {
        return true;
    }
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let query = |k: &str| url.query_pairs().any(|(key, v)| key == k && !v.is_empty());
    match host {
        "youtube.com" | "music.youtube.com" | "youtube-nocookie.com" => {
            (path == "/watch" && query("v"))
                // A playlist's own page: the video window lists its videos (#69, #338).
                || (path == "/playlist" && query("list"))
                || matches!(segs.as_slice(), ["shorts" | "live" | "embed" | "v", _, ..])
        }
        "youtu.be" => segs.len() == 1,
        "vimeo.com" => segs.iter().any(|s| s.chars().all(|c| c.is_ascii_digit())),
        "player.vimeo.com" => matches!(segs.as_slice(), ["video", _, ..]),
        "dailymotion.com" => matches!(segs.as_slice(), ["video", _, ..]),
        "geo.dailymotion.com" => segs.first() == Some(&"player") && query("video"),
        "dai.ly" => segs.len() == 1,
        "twitch.tv" => matches!(segs.as_slice(), ["videos", _] | [_, "clip", _]),
        "clips.twitch.tv" => segs.len() == 1,
        // A video's page, or the short link TikTok's Share gives (`tiktok.com/t/<code>`,
        // `vm.`/`vt.tiktok.com/<code>`), which yt-dlp follows to the video. Taken as a file, the
        // short link downloaded TikTok's small page instead of the video (#3269).
        "tiktok.com" => matches!(segs.as_slice(), [_, "video", _] | ["t", _]),
        "vm.tiktok.com" | "vt.tiktok.com" => segs.len() == 1,
        "x.com" | "twitter.com" => matches!(segs.as_slice(), [_, "status", _, ..]),
        "instagram.com" => matches!(segs.as_slice(), ["reel" | "reels" | "p" | "tv", _, ..]),
        // `web.facebook.com` is the address Facebook gives in some countries. A reel's or a
        // video's share link (`share/r/<code>`, `share/v/<code>`, what the app's Share copies)
        // leads to the reel or video: yt-dlp follows it there. Taken as a file, Facebook answered
        // 400 (#3277).
        "facebook.com" | "web.facebook.com" => {
            (path == "/watch" || path == "/watch/") && query("v")
                || matches!(
                    segs.as_slice(),
                    [_, "videos", ..] | ["reel", _, ..] | ["share", "r" | "v", _, ..]
                )
        }
        "fb.watch" => segs.len() == 1,
        "reddit.com" | "old.reddit.com" => matches!(segs.as_slice(), ["r", _, "comments", _, ..]),
        "v.redd.it" => segs.len() == 1,
        "soundcloud.com" => segs.len() == 2,
        "bilibili.com" => matches!(segs.as_slice(), ["video", _, ..]),
        "rumble.com" => segs
            .first()
            .is_some_and(|s| s.starts_with('v') && s.contains('-')),
        _ => false,
    }
}

/// An http(s) address's site as [`is_video_page`] reads it: its host in lower case, without
/// `www.` or `m.`.
fn site(url: &Url) -> Option<String> {
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    Some(
        match host
            .strip_prefix("www.")
            .or_else(|| host.strip_prefix("m."))
        {
            Some(rest) => rest.to_owned(),
            None => host,
        },
    )
}

/// A YouTube video's page that also names the playlist it was opened from
/// (`watch?v=…&list=…`, `youtu.be/…?list=…`, YouTube Music's `watch?v=…&list=…`): Add URL asks
/// whether the video or the whole playlist is wanted (#2737).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoInPlaylist {
    /// The playlist's own page (`youtube.com/playlist?list=…`, YouTube Music's on its site): what
    /// a link to the playlist alone is. It is a video page too ([`is_video_page`]), whose
    /// look-up finds a list, which the video window then lists, as for any playlist link (#69).
    pub playlist: String,
}

/// [`VideoInPlaylist`] for `url`, when it is a video's page ([`is_video_page`]) that names a
/// playlist too. None for any other address: a playlist's own page, which is the playlist and
/// asks nothing, a video alone, another site; a video in one of YouTube's automatic mixes
/// (`list=RD…`, "Mix"), whose own page YouTube doesn't show ("This playlist type is
/// unviewable", yt-dlp says), so it can't be listed as a playlist is; and a video in one of the
/// signed-in viewer's own lists (`WL` Watch later, `LL` Liked videos, `LM` YouTube Music's
/// likes), which YouTube lists only with the account's cookies ("The playlist does not exist",
/// yt-dlp says without them). Such a link stays the one video, as before. YouTube Music's own
/// curated lists (`RDCLAK5uy_…`) start with `RD` too but are listed like any playlist: those ask.
pub fn video_in_playlist(url: &Url) -> Option<VideoInPlaylist> {
    if !is_video_page(url) {
        return None;
    }
    let host = site(url)?;
    let query = |k: &str| {
        url.query_pairs()
            .find(|(key, v)| key == k && !v.is_empty())
            .map(|(_, v)| v.into_owned())
    };
    let video = match host.as_str() {
        "youtube.com" | "music.youtube.com" => url.path() == "/watch" && query("v").is_some(),
        "youtu.be" => true,
        _ => false,
    };
    let list = query("list").filter(|_| video)?;
    let mix = list.starts_with("RD") && !list.starts_with("RDCLAK");
    let private = matches!(list.as_str(), "WL" | "LL" | "LM");
    // A playlist's id is letters, digits, `-` and `_`; anything else isn't one to ask about.
    if mix
        || private
        || !list
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let at = if host == "music.youtube.com" {
        "music.youtube.com"
    } else {
        "www.youtube.com"
    };
    Some(VideoInPlaylist {
        playlist: format!("https://{at}/playlist?list={list}"),
    })
}

/// The address to give yt-dlp for a video page: Dailymotion's embedded player
/// (`geo.dailymotion.com/player/<player>.html?video=<id>`, what a site embedding it shows) becomes
/// the video's own page, which is the one that always lists its formats (#359). Any other address
/// as it is.
pub fn video_address(page: &str) -> String {
    let id = Url::parse(page).ok().and_then(|url| {
        let player = url
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("geo.dailymotion.com"))
            && url.path().starts_with("/player");
        player
            .then(|| {
                url.query_pairs()
                    .find(|(k, _)| k == "video")
                    .map(|(_, v)| v.into_owned())
            })
            .flatten()
    });
    match id {
        Some(id) if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) => {
            format!("https://www.dailymotion.com/video/{id}")
        }
        _ => page.to_owned(),
    }
}

/// Whether `url` is an image gallery's page on a site gallery-dl reads (#58): a Wikimedia
/// Commons category, a Flickr album or photographer, a DeviantArt or ArtStation gallery, an
/// Imgur album, a Pixiv artist or work, a Pinterest board, a Danbooru or Gelbooru search, a
/// Tumblr blog, a Bluesky profile. A picture's own address (a file) is not one. gallery-dl reads
/// many more; this list is what Add URL sends to its window without asking it first.
pub fn is_gallery_page(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let segs: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).collect();
    // A file's own address is downloaded as a file.
    if segs.last().is_some_and(|s| {
        let s = s.to_ascii_lowercase();
        [
            ".jpg", ".jpeg", ".png", ".gif", ".webp", ".avif", ".bmp", ".tif", ".tiff", ".svg",
        ]
        .iter()
        .any(|e| s.ends_with(e))
    }) {
        return false;
    }
    let query = |k: &str| url.query_pairs().any(|(key, v)| key == k && !v.is_empty());
    match host {
        "commons.wikimedia.org" => {
            matches!(segs.as_slice(), ["wiki", p] if p.starts_with("Category:"))
        }
        "flickr.com" => matches!(segs.as_slice(), ["photos", _, ..]),
        "deviantart.com" => matches!(segs.as_slice(), [_, "gallery", ..]),
        h if h.ends_with(".deviantart.com") => true,
        "artstation.com" => matches!(segs.as_slice(), [_] | ["artwork", _]),
        "imgur.com" => matches!(segs.as_slice(), ["a" | "gallery", _]),
        "pixiv.net" => matches!(
            segs.as_slice(),
            ["users", _, ..] | ["artworks", _] | [_, "users" | "artworks", _, ..]
        ),
        // A board (`/user/board/`) or a pin (`/pin/id/`).
        "pinterest.com" => segs.len() == 2,
        "danbooru.donmai.us" | "safebooru.donmai.us" => {
            matches!(segs.as_slice(), ["posts"]) && query("tags")
        }
        "gelbooru.com" => query("tags"),
        h if h.ends_with(".tumblr.com") => true,
        "bsky.app" => matches!(segs.as_slice(), ["profile", _, ..]),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(s: &str) -> bool {
        is_video_page(&s.parse().unwrap())
    }

    fn gallery(s: &str) -> bool {
        is_gallery_page(&s.parse().unwrap())
    }

    #[test]
    fn a_streams_playlist_is_a_video_page() {
        assert!(page("https://cdn.example/hls/master.m3u8"));
        assert!(page("https://cdn.example/v/index.M3U8?token=abc"));
        assert!(page("https://cdn.example/movie/manifest.mpd"));
        // A plain file, or a scheme no video is fetched over.
        assert!(!page("https://cdn.example/files/readme.txt"));
        assert!(!page("ftp://cdn.example/hls/master.m3u8"));
    }

    #[test]
    fn gallery_pages_are_recognised() {
        assert!(gallery(
            "https://commons.wikimedia.org/wiki/Category:Featured_pictures_of_birds"
        ));
        assert!(gallery(
            "https://www.flickr.com/photos/nasawebbtelescope/albums/72177720313923911"
        ));
        assert!(gallery("https://www.flickr.com/photos/nasawebbtelescope/"));
        assert!(gallery("https://www.deviantart.com/someone/gallery"));
        assert!(gallery("https://imgur.com/a/abc123"));
        assert!(gallery("https://www.pixiv.net/en/users/123456"));
        assert!(gallery("https://danbooru.donmai.us/posts?tags=landscape"));
        assert!(gallery("https://bsky.app/profile/nasa.gov"));
        // A page that's no gallery, a picture's own address, a video page.
        assert!(!gallery("https://commons.wikimedia.org/wiki/Main_Page"));
        assert!(!gallery(
            "https://upload.wikimedia.org/wikipedia/commons/9/9d/Rhea.jpg"
        ));
        assert!(!gallery(
            "https://www.flickr.com/photos/x/123/in/album/a.JPG"
        ));
        assert!(!gallery("https://www.youtube.com/watch?v=Tg6byXUo8RU"));
        assert!(!gallery("ftp://commons.wikimedia.org/wiki/Category:Birds"));
    }

    #[test]
    fn video_pages_are_recognised() {
        // Reported 2026-10-29: a watch page from a mix (list=RD…, start_radio) — one video.
        assert!(page(
            "https://www.youtube.com/watch?v=Tg6byXUo8RU&list=RDTg6byXUo8RU&start_radio=1"
        ));
        assert!(page("https://youtube.com/watch?v=Tg6byXUo8RU"));
        assert!(page("https://m.youtube.com/watch?v=Tg6byXUo8RU&t=42s"));
        assert!(page("https://music.youtube.com/watch?v=Tg6byXUo8RU"));
        assert!(page("https://www.youtube.com/shorts/abcDEF12345"));
        assert!(page("https://youtu.be/Tg6byXUo8RU?si=x"));
        assert!(page("https://vimeo.com/76979871"));
        assert!(page("https://www.dailymotion.com/video/x8abcd"));
        assert!(page(
            "https://geo.dailymotion.com/player/x19jsm.html?video=k4lGbCpdJJFSQgMvE8W"
        ));
        assert!(page("https://www.youtube.com/playlist?list=PLS37ZBSRa46"));
        assert!(page("https://www.twitch.tv/videos/123456"));
        assert!(page(
            "https://www.tiktok.com/@someone/video/7300000000000000000"
        ));
        assert!(page("https://x.com/someone/status/1800000000000000000"));
        assert!(page("https://www.instagram.com/reel/Cabc123/"));
        assert!(page(
            "https://www.reddit.com/r/videos/comments/abc123/title/"
        ));
        assert!(page("https://soundcloud.com/artist/track"));
    }

    /// What a phone's Share gives for a TikTok video (#3269) or a Facebook reel (#3277): a short
    /// link to the video, which goes to the video look-up as the video's own page does.
    #[test]
    fn share_links_to_one_video_are_video_pages() {
        for share in [
            "https://vm.tiktok.com/ZMabc123/",
            "https://vt.tiktok.com/ZSxyz789/",
            "https://www.tiktok.com/t/ZTRC5xgJp/",
            "https://m.tiktok.com/t/ZTRC5xgJp",
            "https://www.facebook.com/share/r/1AbCdEfGhI/",
            "https://www.facebook.com/share/v/1AbCdEfGhI/?mibextid=abc",
            "https://m.facebook.com/share/r/1AbCdEfGhI/",
            "https://web.facebook.com/share/r/1AbCdEfGhI/",
            "https://web.facebook.com/reel/1234567890",
            "https://facebook.com/reel/1234567890/",
        ] {
            assert!(page(share), "{share} should be a video page");
        }
        // A share link that isn't one video (a post, a profile), a short link with no code,
        // TikTok's and Facebook's home pages and a profile.
        for not in [
            "https://www.facebook.com/share/p/1AbCdEfGhI/",
            "https://www.facebook.com/share/",
            "https://vm.tiktok.com/",
            "https://www.tiktok.com/t/",
            "https://www.tiktok.com/",
            "https://www.tiktok.com/@someone",
            "https://www.facebook.com/",
            "https://web.facebook.com/someone",
        ] {
            assert!(!page(not), "{not} should not be a video page");
        }
    }

    #[test]
    fn dailymotions_player_becomes_the_videos_own_page() {
        assert_eq!(
            video_address(
                "https://geo.dailymotion.com/player/x19jsm.html?video=k4lGbCpdJJFSQgMvE8W"
            ),
            "https://www.dailymotion.com/video/k4lGbCpdJJFSQgMvE8W"
        );
        for same in [
            "https://geo.dailymotion.com/player/x19jsm.html",
            "https://geo.dailymotion.com/player/x19jsm.html?video=a/b",
            "https://www.dailymotion.com/video/x8abcd",
            "https://www.youtube.com/watch?v=x",
            "not an address",
        ] {
            assert_eq!(video_address(same), same);
        }
    }

    fn in_playlist(s: &str) -> Option<VideoInPlaylist> {
        video_in_playlist(&s.parse().unwrap())
    }

    /// #2737: a video opened from a playlist names both; the playlist's own page is what a link
    /// to the playlist alone is, and goes the same way (a video page, looked up as a list).
    #[test]
    fn a_video_in_a_playlist_names_the_playlists_own_page() {
        for (link, playlist) in [
            (
                "https://www.youtube.com/watch?v=Tg6byXUo8RU&list=PLS37ZBSRa46&index=3",
                "https://www.youtube.com/playlist?list=PLS37ZBSRa46",
            ),
            // The list before the video, a mobile link, no `www.`, a time.
            (
                "https://m.youtube.com/watch?list=PLS37ZBSRa46&v=Tg6byXUo8RU&t=42s",
                "https://www.youtube.com/playlist?list=PLS37ZBSRa46",
            ),
            (
                "http://youtube.com/watch?v=Tg6byXUo8RU&list=OLAK5uy_kVz-x",
                "https://www.youtube.com/playlist?list=OLAK5uy_kVz-x",
            ),
            // Share's short link, with its `si`.
            (
                "https://youtu.be/Tg6byXUo8RU?list=PLS37ZBSRa46&si=abc",
                "https://www.youtube.com/playlist?list=PLS37ZBSRa46",
            ),
            // YouTube Music keeps its own site.
            (
                "https://music.youtube.com/watch?v=Tg6byXUo8RU&list=OLAK5uy_kVz-x",
                "https://music.youtube.com/playlist?list=OLAK5uy_kVz-x",
            ),
            // YouTube Music's curated lists start with RD but are no mix: yt-dlp lists them
            // (checked 2026-12-20: "The Hit List", 50 videos, signed in nowhere).
            (
                "https://music.youtube.com/watch?v=oIv_Y2RPQ_A&list=RDCLAK5uy_kmPRjHDECIcuVwnKsx2Ng7fyNgFKWNJFs",
                "https://music.youtube.com/playlist?list=RDCLAK5uy_kmPRjHDECIcuVwnKsx2Ng7fyNgFKWNJFs",
            ),
            (
                "https://www.youtube.com/watch?v=oIv_Y2RPQ_A&list=RDCLAK5uy_kmPRjHDECIcuVwnKsx2Ng7fyNgFKWNJFs",
                "https://www.youtube.com/playlist?list=RDCLAK5uy_kmPRjHDECIcuVwnKsx2Ng7fyNgFKWNJFs",
            ),
        ] {
            let found = in_playlist(link).unwrap_or_else(|| panic!("{link}: no playlist"));
            assert_eq!(found.playlist, playlist, "{link}");
            // The way a playlist's own link goes (#69): a video page, naming no video.
            assert!(page(&found.playlist), "{link}");
            assert_eq!(in_playlist(&found.playlist), None, "{link}");
        }
    }

    /// Nothing to ask: one video, a playlist alone, a list that isn't one, another site, a video
    /// in a mix (its page can't be listed: it stays the one video, as reported 2026-10-29), and a
    /// video in the viewer's own Watch later, Liked videos or YouTube Music likes, which yt-dlp
    /// can't list without the account's cookies ("The playlist does not exist").
    #[test]
    fn other_links_name_no_playlist_to_ask_about() {
        for link in [
            "https://www.youtube.com/watch?v=Tg6byXUo8RU",
            "https://www.youtube.com/watch?v=Tg6byXUo8RU&list=",
            "https://www.youtube.com/playlist?list=PLS37ZBSRa46",
            "https://music.youtube.com/playlist?list=OLAK5uy_kVz-x",
            "https://www.youtube.com/watch?list=PLS37ZBSRa46",
            "https://youtu.be/?list=PLS37ZBSRa46",
            "https://www.youtube.com/shorts/abcDEF12345?list=PLS37ZBSRa46",
            "https://www.youtube.com/watch?v=Tg6byXUo8RU&list=PL%2F..%2Fx",
            "https://www.youtube.com/watch?v=Tg6byXUo8RU&list=PL x",
            "https://www.youtube.com/watch?v=Tg6byXUo8RU&list=RDTg6byXUo8RU&start_radio=1",
            "https://youtu.be/Tg6byXUo8RU?list=RDMMTg6byXUo8RU",
            "https://music.youtube.com/watch?v=Tg6byXUo8RU&list=RDAMVMTg6byXUo8RU",
            "https://www.youtube.com/watch?v=Tg6byXUo8RU&list=WL&index=2",
            "https://youtu.be/Tg6byXUo8RU?list=WL",
            "https://www.youtube.com/watch?v=Tg6byXUo8RU&list=LL",
            "https://m.youtube.com/watch?list=LL&v=Tg6byXUo8RU",
            "https://music.youtube.com/watch?v=Tg6byXUo8RU&list=LM",
            "https://www.youtube.com/watch?v=Tg6byXUo8RU&list=LM",
            "https://vimeo.com/76979871?list=PLS37ZBSRa46",
            "https://example.com/watch?v=Tg6byXUo8RU&list=PLS37ZBSRa46",
            "ftp://youtube.com/watch?v=Tg6byXUo8RU&list=PLS37ZBSRa46",
        ] {
            assert_eq!(in_playlist(link), None, "{link}");
        }
    }

    #[test]
    fn other_pages_and_files_are_not() {
        assert!(!page("https://www.youtube.com/"));
        assert!(!page("https://www.youtube.com/watch"));
        assert!(!page("https://www.youtube.com/@channel/videos"));
        assert!(!page("https://www.youtube.com/results?search_query=x"));
        assert!(!page("https://www.youtube.com/playlist"));
        assert!(!page("https://geo.dailymotion.com/player/x19jsm.html"));
        assert!(!page("https://vimeo.com/channels/staffpicks"));
        assert!(!page("https://example.com/video.mp4"));
        assert!(!page("https://x.com/someone"));
        assert!(!page("ftp://youtube.com/watch?v=x"));
    }
}
