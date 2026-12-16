#![deny(unsafe_code)]

//! Extractors oficiais internos embutidos no Savor.

pub mod apple_podcasts;
pub mod bilibili;
pub mod bluesky;
pub mod dailymotion;
pub mod dash_direct;
pub mod deezer;
pub mod direct_url;
pub mod discord_midia_publica;
pub mod dropbox_publico;
pub mod embed_router;
pub mod eporner;
pub mod facebook;
pub mod fansly;
pub mod flickr;
pub mod giphy;
pub mod google_drive_publico;
pub mod hls_direct;
pub mod html_generic;
pub mod imgur;
pub mod instagram;
pub mod ko_fi;
pub mod kwai;
pub mod linkedin;
mod mp4;
pub mod odysee;
pub mod onedrive_publico;
pub mod onlyfans;
pub mod patreon;
pub mod pinterest;
pub mod pornhub;
pub mod reddit;
pub mod redtube;
pub mod rumble;
pub mod snapchat_stories_publicos;
pub mod soundcloud;
pub mod spankbang;
pub mod spotify;
pub mod steam;
pub mod telegram_publico;
pub mod tiktok;
pub mod tumblr;
pub mod twitch;
pub mod vimeo;
pub mod vsco;
pub mod x_twitter;
pub mod xhamster;
pub mod xvideos;
pub mod youporn;
pub mod youtube;

pub use apple_podcasts::ApplePodcastsExtractor;
pub use bilibili::BilibiliExtractor;
pub use bluesky::BlueskyExtractor;
pub use dailymotion::DailymotionExtractor;
pub use dash_direct::DashDirectExtractor;
pub use deezer::DeezerExtractor;
pub use direct_url::DirectUrlExtractor;
pub use discord_midia_publica::DiscordMidiaPublicaExtractor;
pub use dropbox_publico::DropboxPublicoExtractor;
pub use embed_router::EmbedRouterExtractor;
pub use eporner::EpornerExtractor;
pub use facebook::FacebookExtractor;
pub use fansly::FanslyExtractor;
pub use flickr::FlickrExtractor;
pub use giphy::GiphyExtractor;
pub use google_drive_publico::GoogleDrivePublicoExtractor;
pub use hls_direct::HlsDirectExtractor;
pub use html_generic::HtmlGenericExtractor;
pub use imgur::ImgurExtractor;
pub use instagram::InstagramExtractor;
pub use ko_fi::KoFiExtractor;
pub use kwai::KwaiExtractor;
pub use linkedin::LinkedInExtractor;
pub use odysee::OdyseeExtractor;
pub use onedrive_publico::OneDrivePublicoExtractor;
pub use onlyfans::OnlyFansExtractor;
pub use patreon::PatreonExtractor;
pub use pinterest::PinterestExtractor;
pub use pornhub::PornhubExtractor;
pub use reddit::RedditExtractor;
pub use redtube::RedTubeExtractor;
pub use rumble::RumbleExtractor;
pub use snapchat_stories_publicos::SnapchatStoriesPublicosExtractor;
pub use soundcloud::SoundCloudExtractor;
pub use spankbang::SpankBangExtractor;
pub use spotify::SpotifyExtractor;
pub use steam::SteamExtractor;
pub use telegram_publico::TelegramPublicoExtractor;
pub use tiktok::TikTokExtractor;
pub use tumblr::TumblrExtractor;
pub use twitch::TwitchExtractor;
pub use vimeo::VimeoExtractor;
pub use vsco::VscoExtractor;
pub use x_twitter::XTwitterExtractor;
pub use xhamster::XHamsterExtractor;
pub use xvideos::XVideosExtractor;
pub use youporn::YouPornExtractor;
pub use youtube::YouTubeExtractor;

fn retry_after(value: &str) -> Option<String> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(format!("{seconds} segundos"));
    }
    // Só reproduza datas HTTP no formato padrão, nunca texto arbitrário do servidor.
    if value.len() != 29 || !value.is_ascii() {
        return None;
    }
    let weekdays = ["Mon,", "Tue,", "Wed,", "Thu,", "Fri,", "Sat,", "Sun,"];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let fields: Vec<_> = value.split(' ').collect();
    let [weekday, day, month, year, time, "GMT"] = fields[..] else {
        return None;
    };
    let number = |s: &str| s.len() == 2 && s.bytes().all(|c| c.is_ascii_digit());
    (weekdays.contains(&weekday)
        && months.contains(&month)
        && number(day)
        && ("01"..="31").contains(&day)
        && year.len() == 4
        && year.bytes().all(|c| c.is_ascii_digit())
        && time.len() == 8
        && time.split(':').all(number)
        && &time[..2] <= "23"
        && &time[3..5] <= "59"
        && &time[6..] <= "60")
        .then(|| value.to_string())
}
