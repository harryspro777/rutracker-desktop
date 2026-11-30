use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortField {
    #[default]
    Date,
    Title,
    Downloads,
    Seeds,
    Leeches,
    Size,
}

impl SortField {
    pub fn tracker_value(self) -> &'static str {
        match self {
            Self::Date => "1",
            Self::Title => "2",
            Self::Downloads => "4",
            Self::Size => "7",
            Self::Seeds => "10",
            Self::Leeches => "11",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortOrder {
    Asc,
    #[default]
    Desc,
}

impl SortOrder {
    pub fn tracker_value(self) -> &'static str {
        match self {
            Self::Asc => "1",
            Self::Desc => "2",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TimeFilter {
    #[default]
    All,
    Today,
    ThreeDays,
    Week,
    TwoWeeks,
    Month,
}

impl TimeFilter {
    pub fn tracker_value(self) -> &'static str {
        match self {
            Self::All => "-1",
            Self::Today => "1",
            Self::ThreeDays => "3",
            Self::Week => "7",
            Self::TwoWeeks => "14",
            Self::Month => "32",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SearchQuery {
    pub query: String,
    /// Forum IDs. An empty list or a list containing `-1` searches all forums.
    pub forums: Vec<String>,
    pub sort: SortField,
    pub order: SortOrder,
    pub time: TimeFilter,
    /// Zero-based results page (50 entries per page on RuTracker).
    pub page: u32,
    pub only_seeded: bool,
    pub min_seeds: u32,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            query: String::new(),
            forums: vec!["-1".into()],
            sort: SortField::Date,
            order: SortOrder::Desc,
            time: TimeFilter::All,
            page: 0,
            only_seeded: true,
            min_seeds: 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchItem {
    pub id: u64,
    pub title: String,
    pub category: String,
    pub forum_id: Option<u32>,
    pub author: String,
    pub size_bytes: u64,
    pub size_human: String,
    pub seeds: u32,
    pub leeches: u32,
    pub downloads: u32,
    pub registered_ts: Option<i64>,
    pub registered: String,
    pub status: String,
    pub topic_url: String,
    pub download_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    pub items: Vec<SearchItem>,
    pub page: u32,
    pub page_size: u32,
    pub total_pages: Option<u32>,
    pub total_results: Option<u32>,
    pub query: SearchQuery,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: Option<u64>,
    pub author: String,
    pub date: String,
    pub avatar: Option<String>,
    pub body_html: String,
    pub post_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicDetail {
    pub id: u64,
    pub title: String,
    pub category: String,
    pub forum_id: Option<u32>,
    pub author: String,
    pub size_bytes: u64,
    pub size_human: String,
    pub seeds: u32,
    pub leeches: u32,
    pub downloads: u32,
    pub registered: String,
    pub hash: Option<String>,
    pub magnet: Option<String>,
    pub torrent_url: String,
    pub description_html: String,
    pub description_text: String,
    pub poster: Option<String>,
    pub images: Vec<String>,
    pub media_info: Option<String>,
    pub comments: Vec<Comment>,
    pub comments_page: u32,
    pub comments_pages: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentFile {
    pub path: String,
    pub length: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentListing {
    pub name: String,
    pub total_size: u64,
    pub files: Vec<TorrentFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub id: String,
    pub name: String,
    pub group: String,
    /// 0 for a root forum, 1 for a nested forum.
    pub depth: u8,
    pub has_subforums: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptchaChallenge {
    pub image_data_url: Option<String>,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum LoginOutcome {
    Success {
        username: Option<String>,
    },
    CaptchaRequired {
        challenge: CaptchaChallenge,
        message: String,
    },
    InvalidCredentials {
        message: String,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatus {
    pub authenticated: bool,
    pub verified: bool,
    pub username: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadResult {
    pub path: String,
    pub bytes: u64,
    pub sent_to_client: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentClientTest {
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct LoginPage {
    pub action: String,
    pub hidden: BTreeMap<String, String>,
    pub captcha_image: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PendingLogin {
    pub username: String,
    pub password: String,
    pub action: String,
    pub hidden: BTreeMap<String, String>,
    pub captcha: bool,
}
