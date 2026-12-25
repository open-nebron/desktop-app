use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Route {
    Home,
    Reels,
    Live,
    Saved,
    Explore,
    Spaces,
    Messages,
    Mentions,
    Calls,
    Profile,
    Settings,
}

impl Route {
    pub fn label(&self) -> &'static str {
        match self {
            Route::Home => "Home",
            Route::Reels => "Reels",
            Route::Live => "Live",
            Route::Saved => "Saved",
            Route::Explore => "Explore",
            Route::Spaces => "Spaces",
            Route::Messages => "Messages",
            Route::Mentions => "Mentions",
            Route::Calls => "Calls",
            Route::Profile => "Profile",
            Route::Settings => "Settings",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Route::Home => "H",
            Route::Reels => "R",
            Route::Live => "L",
            Route::Saved => "B",
            Route::Explore => "E",
            Route::Spaces => "S",
            Route::Messages => "M",
            Route::Mentions => "@",
            Route::Calls => "C",
            Route::Profile => "P",
            Route::Settings => "*",
        }
    }

    pub const ALL: &'static [Route] = &[
        Route::Home,
        Route::Reels,
        Route::Live,
        Route::Saved,
        Route::Explore,
        Route::Spaces,
        Route::Messages,
        Route::Mentions,
        Route::Calls,
        Route::Profile,
        Route::Settings,
    ];
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UserProfile {
    #[serde(alias = "id", alias = "_id", default)]
    pub user_id: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub bio: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub premium_plan: Option<String>,
}

impl UserProfile {
    pub fn label(&self) -> String {
        self.display_name
            .clone()
            .or_else(|| self.name.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if !self.username.is_empty() {
                    self.username.clone()
                } else {
                    "Nebron User".to_string()
                }
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PostAuthor {
    #[serde(alias = "userId", alias = "_id", default)]
    pub id: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub is_verified: bool,
    #[serde(default)]
    pub premium_plan: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PostItem {
    #[serde(alias = "_id", default)]
    pub id: String,
    #[serde(alias = "body", alias = "caption", default)]
    pub content: String,
    #[serde(default)]
    pub author: Option<PostAuthor>,
    #[serde(default)]
    pub author_name: Option<String>,
    #[serde(default)]
    pub author_username: Option<String>,
    #[serde(default)]
    pub author_avatar: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub video_url: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(alias = "likeCount", default)]
    pub likes_count: u64,
    #[serde(alias = "commentCount", default)]
    pub comments_count: u64,
    #[serde(alias = "shareCount", default)]
    pub shares_count: u64,
    #[serde(alias = "likedByViewer", default)]
    pub liked: bool,
    #[serde(alias = "savedByViewer", default)]
    pub saved: bool,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub media_urls: Vec<String>,
    #[serde(default)]
    pub reason_label: Option<String>,
    #[serde(default)]
    pub recommendation_reason: Option<String>,
}

impl PostItem {
    pub fn primary_image(&self) -> Option<&str> {
        self.image_url
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| self.media_urls.first().map(|s| s.as_str()).filter(|s| !s.is_empty()))
    }

    pub fn is_reel(&self) -> bool {
        self.content_type.as_deref() == Some("reel")
    }

    pub fn display_reason(&self) -> Option<String> {
        if let Some(lbl) = self.reason_label.as_deref().filter(|s| !s.trim().is_empty()) {
            return Some(lbl.to_string());
        }
        match self.recommendation_reason.as_deref() {
            Some("following") => Some("From someone you follow".to_string()),
            Some("popular") | Some("trending") => Some("Popular now".to_string()),
            Some("similar_interests") | Some("topic") => Some("Based on your interests".to_string()),
            Some("friends_liked") => Some("Liked by people you follow".to_string()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedMode {
    ForYou,
    Following,
    FollowingTags,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CommentAuthor {
    #[serde(alias = "userId", alias = "_id", default)]
    pub id: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CommentItem {
    #[serde(alias = "_id", default)]
    pub id: String,
    #[serde(alias = "content", default)]
    pub body: String,
    #[serde(default)]
    pub author: Option<CommentAuthor>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub like_count: u64,
}

impl CommentItem {
    pub fn author_label(&self) -> String {
        if let Some(a) = &self.author {
            if let Some(n) = a.display_name.as_deref().or(a.name.as_deref()).filter(|s| !s.trim().is_empty()) {
                return n.to_string();
            }
            if !a.username.is_empty() {
                return a.username.clone();
            }
        }
        "User".to_string()
    }

    pub fn author_handle(&self) -> String {
        self.author
            .as_ref()
            .map(|a| if a.username.is_empty() { String::new() } else { format!("@{}", a.username) })
            .unwrap_or_default()
    }

    pub fn author_avatar(&self) -> Option<&str> {
        self.author.as_ref().and_then(|a| a.avatar_url.as_deref()).filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedUser {
    #[serde(alias = "id", alias = "_id", default)]
    pub user_id: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub following: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StorySlide {
    #[serde(alias = "_id", default)]
    pub id: String,
    #[serde(default)]
    pub media_url: String,
    #[serde(default)]
    pub media_type: String,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub viewed_by_me: bool,
    #[serde(default)]
    pub viewer_count: u64,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StoryGroup {
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub is_mine: bool,
    #[serde(default)]
    pub has_unviewed: bool,
    #[serde(default)]
    pub stories: Vec<StorySlide>,
}

impl StoryGroup {
    pub fn label(&self) -> String {
        if self.is_mine {
            return "Your story".to_string();
        }
        self.name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.username.clone())
    }
}

impl SuggestedUser {
    pub fn label(&self) -> String {
        self.display_name
            .clone()
            .or_else(|| self.name.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if !self.username.is_empty() {
                    self.username.clone()
                } else {
                    "User".to_string()
                }
            })
    }

    pub fn format_reason(&self) -> Option<&str> {
        match self.reason.as_deref() {
            Some("popular") => Some("Popular now"),
            Some("similar_interests") => Some("Similar interests"),
            Some("followed_by_friends") => Some("Followed by friends"),
            Some(other) if !other.trim().is_empty() => Some(other),
            _ => None,
        }
    }
}

pub fn format_relative_time(iso: Option<&str>) -> String {
    let Some(raw) = iso else {
        return String::new();
    };
    let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) else {
        return raw.chars().take(10).collect();
    };
    let secs = (chrono::Utc::now() - dt.with_timezone(&chrono::Utc)).num_seconds().max(0);
    if secs < 60 {
        "just now".to_string()
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else if secs < 604_800 {
        format!("{}d ago", secs / 86_400)
    } else {
        dt.format("%b %d").to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrendingHashtag {
    #[serde(alias = "name", default)]
    pub tag: String,
    #[serde(alias = "postsCount", default)]
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReelItem {
    #[serde(alias = "_id", default)]
    pub id: String,
    #[serde(default)]
    pub caption: String,
    #[serde(default)]
    pub author_name: Option<String>,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub video_url: Option<String>,
    #[serde(default)]
    pub duration_seconds: Option<f64>,
    #[serde(default)]
    pub likes_count: u64,
    #[serde(default)]
    pub views_count: u64,
    #[serde(default)]
    pub saved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LiveStreamItem {
    #[serde(alias = "_id", default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub host_name: Option<String>,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub viewer_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CallItem {
    #[serde(alias = "_id", alias = "callId", default)]
    pub id: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub is_group: bool,
    #[serde(default)]
    pub peer_name: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub duration_seconds: Option<u64>,
}

impl PostItem {
    pub fn display_author(&self) -> String {
        if let Some(a) = &self.author {
            if let Some(dn) = &a.display_name {
                if !dn.trim().is_empty() {
                    return dn.clone();
                }
            }
            if let Some(n) = &a.name {
                if !n.trim().is_empty() {
                    return n.clone();
                }
            }
            if !a.username.is_empty() {
                return a.username.clone();
            }
        }
        self.author_name
            .clone()
            .or_else(|| self.author_username.clone())
            .unwrap_or_else(|| "Nebron Member".to_string())
    }

    pub fn display_handle(&self) -> String {
        if let Some(a) = &self.author {
            if !a.username.is_empty() {
                return format!("@{}", a.username);
            }
        }
        if let Some(u) = &self.author_username {
            if !u.is_empty() {
                return format!("@{}", u);
            }
        }
        String::new()
    }

    pub fn avatar_url(&self) -> Option<&str> {
        self.author
            .as_ref()
            .and_then(|a| a.avatar_url.as_deref())
            .or(self.author_avatar.as_deref())
            .filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SpaceItem {
    #[serde(alias = "_id", default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(alias = "icon", alias = "iconKey", default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub member_count: u64,
}

impl SpaceItem {
    pub fn resolved_icon_url(&self) -> Option<String> {
        let raw = self.icon_url.as_deref()?.trim();
        if raw.is_empty() {
            return None;
        }
        if raw.starts_with("http://") || raw.starts_with("https://") {
            return Some(raw.to_string());
        }
        let cleaned = raw.trim_start_matches('/');
        if cleaned.starts_with("nebron-media/") {
            Some(format!("https://s3.nebron.live/{}", cleaned))
        } else {
            Some(format!("https://s3.nebron.live/nebron-media/{}", cleaned))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChannelItem {
    #[serde(alias = "_id", default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(alias = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub conversation_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SpaceMember {
    #[serde(alias = "id", alias = "_id", default)]
    pub user_id: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub is_online: bool,
    #[serde(default)]
    pub role_name: Option<String>,
}

impl SpaceMember {
    pub fn label(&self) -> String {
        self.display_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if !self.username.is_empty() {
                    self.username.clone()
                } else {
                    "Member".to_string()
                }
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MentionItem {
    #[serde(alias = "_id", default)]
    pub id: String,
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub space_id: Option<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub sender_name: Option<String>,
    #[serde(alias = "content", default)]
    pub body: String,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConversationItem {
    #[serde(alias = "_id", default)]
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(alias = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub unread_count: u64,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub last_message_preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StoredSession {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub server_url: String,
    pub user: Option<UserProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeSettings {
    pub server_url: String,
    pub preload_on_start: bool,
    pub cache_media_on_disk: bool,
    pub max_media_cache_mb: u64,
}

impl Default for NativeSettings {
    fn default() -> Self {
        Self {
            server_url: "https://app.nebron.live".to_string(),
            preload_on_start: true,
            cache_media_on_disk: true,
            max_media_cache_mb: 256,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    #[serde(alias = "_id", alias = "messageId", default)]
    pub id: String,
    #[serde(default)]
    pub conversation_id: String,
    #[serde(default)]
    pub sender_id: String,
    #[serde(default)]
    pub sender_name: Option<String>,
    #[serde(alias = "content", default)]
    pub body: String,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub reply_to_id: Option<String>,
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub failed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CacheStats {
    pub kv_entries: usize,
    pub feed_entries: usize,
    pub spaces_entries: usize,
    pub conversations_entries: usize,
    pub messages_entries: usize,
    pub media_files: usize,
    pub media_bytes: u64,
    pub db_bytes: u64,
}
