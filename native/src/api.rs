use crate::models::{
    CallItem, ChannelItem, ChatMessage, CommentItem, ConversationItem, FeedMode, LiveStreamItem,
    MentionItem, PostItem, ReelItem, SpaceItem, SpaceMember, StoryGroup, SuggestedUser,
    TrendingHashtag, UserProfile,
};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use reqwest::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::time::Duration;

pub struct PkceAuth {
    pub _state: String,
    pub code_verifier: String,
    pub browser_url: String,
}

pub fn create_browser_pkce_auth(server_url: &str) -> PkceAuth {
    let mut state_bytes = [0u8; 24];
    let mut verifier_bytes = [0u8; 48];
    rand::thread_rng().fill_bytes(&mut state_bytes);
    rand::thread_rng().fill_bytes(&mut verifier_bytes);

    let _state = format!("dsk.{}", URL_SAFE_NO_PAD.encode(state_bytes));
    let code_verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);

    let mut hasher = Sha256::new();
    hasher.update(code_verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(hasher.finalize());

    let base = server_url.trim_end_matches('/');
    let browser_url = format!(
        "{}/login?desktop_oauth=1&state={}&code_challenge={}",
        base,
        urlencoding_minimal(&_state),
        urlencoding_minimal(&challenge)
    );
    PkceAuth {
        _state,
        code_verifier,
        browser_url,
    }
}

fn urlencoding_minimal(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

pub fn extract_code_from_input(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = url::Url::parse(trimmed) {
        if let Some((_, code)) = parsed.query_pairs().find(|(k, _)| k == "code") {
            let c = code.into_owned();
            if !c.is_empty() {
                return Some(c);
            }
        }
    }
    Some(trimmed.to_string())
}

#[derive(Clone)]
pub struct NebronApi {
    client: Client,
    pub base_url: String,
}

impl NebronApi {
    pub fn new(base_url: String) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(12))
            .user_agent("NebronNative/0.1 (Rust; eframe)")
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
        }
    }

    pub async fn exchange_code(
        &self,
        code: &str,
        code_verifier: &str,
    ) -> Result<(String, Option<String>), String> {
        let redirect_uri = format!("{}/oauth/callback", self.base_url);
        let url = format!("{}/api/auth-cookie/zenuxs/exchange", self.base_url);
        let res = self
            .client
            .post(&url)
            .json(&serde_json::json!({
                "code": code,
                "codeVerifier": code_verifier,
                "redirectUri": redirect_uri,
            }))
            .send()
            .await
            .map_err(|e| format!("Network error: {}", e))?;

        let status = res.status();
        let body: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let msg = body
                .pointer("/error/message")
                .or_else(|| body.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("OAuth code exchange failed");
            return Err(format!("{} (HTTP {})", msg, status.as_u16()));
        }
        let access = body
            .get("accessToken")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| "Missing accessToken in response".to_string())?;
        let refresh = body
            .get("refreshToken")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        Ok((access, refresh))
    }

    pub async fn refresh_tokens(
        &self,
        refresh_token: &str,
    ) -> Result<(String, Option<String>), String> {
        let url = format!("{}/api/auth/refresh", self.base_url);
        let res = self
            .client
            .post(&url)
            .json(&serde_json::json!({ "refreshToken": refresh_token }))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = res.status();
        let body: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(format!("Refresh failed (HTTP {})", status.as_u16()));
        }
        let access = body
            .get("accessToken")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| "Missing accessToken in refresh response".to_string())?;
        let refresh = body
            .get("refreshToken")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        Ok((access, refresh))
    }

    pub async fn fetch_me(&self, token: &str) -> Result<UserProfile, String> {
        let url = format!("{}/api/core/me", self.base_url);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let inner = val.get("user").cloned().unwrap_or(val);
        serde_json::from_value(inner).map_err(|e| e.to_string())
    }

    pub async fn fetch_feed(&self, token: &str) -> Result<Vec<PostItem>, String> {
        self.fetch_feed_mode(token, FeedMode::ForYou).await.map(|(posts, _)| posts)
    }

    pub async fn fetch_feed_mode(
        &self,
        token: &str,
        mode: FeedMode,
    ) -> Result<(Vec<PostItem>, bool), String> {
        let candidates: Vec<String> = match mode {
            FeedMode::ForYou => vec![
                format!("{}/api/recommendation/recommendations/feed?limit=25", self.base_url),
                format!("{}/api/core/feed?limit=25", self.base_url),
                format!("{}/api/core/posts/popular?limit=25", self.base_url),
            ],
            FeedMode::Following => vec![format!("{}/api/core/feed?limit=25", self.base_url)],
            FeedMode::FollowingTags => {
                vec![format!("{}/api/core/feed?limit=25&includeFollowedTags=true", self.base_url)]
            }
        };

        for url in candidates {
            if let Ok(res) = self.client.get(&url).bearer_auth(token).send().await {
                if res.status().is_success() {
                    if let Ok(val) = res.json::<Value>().await {
                        let is_cold_start = val
                            .get("isColdStart")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let arr = val
                            .get("data")
                            .or_else(|| val.get("items"))
                            .or_else(|| val.get("posts"))
                            .and_then(|v| v.as_array())
                            .or_else(|| val.as_array());
                        if let Some(list) = arr {
                            let parsed: Vec<PostItem> = list
                                .iter()
                                .filter_map(|item| {
                                    // Recommendation endpoint wraps items in { content, contentType, reason, reasonLabel }
                                    let is_rec = item.get("content").is_some()
                                        && item.get("content").unwrap().is_object();
                                    let mut p = if is_rec {
                                        item.get("content").cloned().unwrap_or_else(|| item.clone())
                                    } else {
                                        item.get("post").cloned().unwrap_or_else(|| item.clone())
                                    };
                                    if is_rec {
                                        if let Some(obj) = p.as_object_mut() {
                                            if let Some(ct) = item.get("contentType").cloned() {
                                                obj.entry("contentType".to_string()).or_insert(ct);
                                            }
                                            if let Some(rl) = item.get("reasonLabel").cloned() {
                                                obj.insert("reasonLabel".to_string(), rl);
                                            }
                                            if let Some(r) = item.get("reason").cloned() {
                                                obj.insert("recommendationReason".to_string(), r);
                                            }
                                            // Map thumbnailUrl -> imageUrl for reel items
                                            if obj.get("imageUrl").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
                                                if let Some(thumb) = obj.get("thumbnailUrl").cloned() {
                                                    obj.insert("imageUrl".to_string(), thumb);
                                                }
                                            }
                                        }
                                    }
                                    serde_json::from_value::<PostItem>(p).ok()
                                })
                                .filter(|p| !p.id.is_empty() || !p.content.is_empty())
                                .collect();
                            if !parsed.is_empty() || mode != FeedMode::ForYou {
                                return Ok((parsed, is_cold_start));
                            }
                        }
                    }
                }
            }
        }
        Ok((Vec::new(), false))
    }

    pub async fn fetch_comments(
        &self,
        token: &str,
        post_id: &str,
        sort: &str,
    ) -> Result<Vec<CommentItem>, String> {
        let url = format!(
            "{}/api/core/posts/{}/comments?limit=40&sort={}",
            self.base_url, post_id, sort
        );
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .get("comments")
            .or_else(|| val.get("data"))
            .or_else(|| val.get("items"))
            .and_then(|v| v.as_array())
            .or_else(|| val.as_array());
        Ok(arr
            .map(|list| {
                list.iter()
                    .filter_map(|item| serde_json::from_value::<CommentItem>(item.clone()).ok())
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn create_comment(
        &self,
        token: &str,
        post_id: &str,
        body: &str,
    ) -> Result<CommentItem, String> {
        let url = format!("{}/api/core/posts/{}/comments", self.base_url, post_id);
        let res = self
            .client
            .post(&url)
            .bearer_auth(token)
            .json(&serde_json::json!({ "body": body }))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let inner = val.get("comment").cloned().unwrap_or(val);
        serde_json::from_value(inner).map_err(|e| e.to_string())
    }

    pub async fn delete_post(&self, token: &str, post_id: &str) -> Result<(), String> {
        let url = format!("{}/api/core/posts/{}", self.base_url, post_id);
        let res = self
            .client
            .delete(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() && res.status().as_u16() != 204 {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        Ok(())
    }

    pub async fn fetch_spaces(&self, token: &str) -> Result<Vec<SpaceItem>, String> {
        let url = format!("{}/api/spaces/spaces", self.base_url);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .get("spaces")
            .or_else(|| val.get("data"))
            .and_then(|v| v.as_array())
            .or_else(|| val.as_array());
        Ok(arr
            .map(|list| {
                list.iter()
                    .filter_map(|item| serde_json::from_value::<SpaceItem>(item.clone()).ok())
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn fetch_channels(
        &self,
        token: &str,
        space_id: &str,
    ) -> Result<Vec<ChannelItem>, String> {
        let url = format!("{}/api/spaces/spaces/{}/channels", self.base_url, space_id);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .get("channels")
            .or_else(|| val.get("data"))
            .and_then(|v| v.as_array())
            .or_else(|| val.as_array());
        Ok(arr
            .map(|list| {
                list.iter()
                    .filter_map(|item| serde_json::from_value::<ChannelItem>(item.clone()).ok())
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn fetch_conversations(&self, token: &str) -> Result<Vec<ConversationItem>, String> {
        let url = format!("{}/api/chat/conversations", self.base_url);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .get("data")
            .or_else(|| val.get("conversations"))
            .and_then(|v| v.as_array())
            .or_else(|| val.as_array());
        Ok(arr
            .map(|list| {
                list.iter()
                    .filter_map(|item| serde_json::from_value::<ConversationItem>(item.clone()).ok())
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn fetch_messages(
        &self,
        token: &str,
        conversation_id: &str,
    ) -> Result<Vec<ChatMessage>, String> {
        let url = format!(
            "{}/api/chat/conversations/{}/messages?limit=60",
            self.base_url, conversation_id
        );
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .get("messages")
            .or_else(|| val.get("data"))
            .and_then(|v| v.as_array())
            .or_else(|| val.as_array());
        let mut list: Vec<ChatMessage> = arr
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let mut m = serde_json::from_value::<ChatMessage>(item.clone()).ok()?;
                        if m.conversation_id.is_empty() {
                            m.conversation_id = conversation_id.to_string();
                        }
                        if m.sender_name.is_none() {
                            m.sender_name = item
                                .pointer("/sender/displayName")
                                .or_else(|| item.pointer("/sender/name"))
                                .or_else(|| item.pointer("/sender/username"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                        }
                        if m.body.is_empty() && m.encrypted {
                            m.body = "[Encrypted message — view on web/mobile]".to_string();
                        }
                        Some(m)
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Ensure oldest-to-newest display order
        if list.len() >= 2 {
            let first_ts = list.first().and_then(|m| m.created_at.as_deref()).unwrap_or("");
            let last_ts = list.last().and_then(|m| m.created_at.as_deref()).unwrap_or("");
            if !first_ts.is_empty() && !last_ts.is_empty() && first_ts > last_ts {
                list.reverse();
            }
        }
        Ok(list)
    }

    pub async fn send_message(
        &self,
        token: &str,
        conversation_id: &str,
        body: &str,
        client_id: &str,
        reply_to_id: Option<&str>,
    ) -> Result<ChatMessage, String> {
        let url = format!(
            "{}/api/chat/conversations/{}/messages",
            self.base_url, conversation_id
        );
        let mut payload = serde_json::json!({
            "body": body,
            "clientId": client_id,
        });
        if let Some(rid) = reply_to_id {
            payload["replyToId"] = serde_json::Value::String(rid.to_string());
        }
        let res = self
            .client
            .post(&url)
            .bearer_auth(token)
            .json(&payload)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = res.status();
        let val: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let msg = val
                .pointer("/error/message")
                .or_else(|| val.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("Failed to send message");
            return Err(format!("{} (HTTP {})", msg, status.as_u16()));
        }
        let inner = val
            .get("message")
            .or_else(|| val.get("data"))
            .cloned()
            .unwrap_or(val);
        let mut msg = serde_json::from_value::<ChatMessage>(inner).unwrap_or(ChatMessage {
            id: client_id.to_string(),
            conversation_id: conversation_id.to_string(),
            body: body.to_string(),
            created_at: Some(chrono::Utc::now().to_rfc3339()),
            ..Default::default()
        });
        if msg.conversation_id.is_empty() {
            msg.conversation_id = conversation_id.to_string();
        }
        Ok(msg)
    }

    pub async fn delete_message(
        &self,
        token: &str,
        conversation_id: &str,
        message_id: &str,
    ) -> Result<(), String> {
        let url = format!(
            "{}/api/chat/conversations/{}/messages/{}",
            self.base_url, conversation_id, message_id
        );
        let res = self
            .client
            .delete(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() && res.status().as_u16() != 204 {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        Ok(())
    }

    pub async fn fetch_space_members(
        &self,
        token: &str,
        space_id: &str,
    ) -> Result<Vec<SpaceMember>, String> {
        let url = format!("{}/api/spaces/spaces/{}/members?limit=100", self.base_url, space_id);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .get("members")
            .or_else(|| val.get("data"))
            .and_then(|v| v.as_array())
            .or_else(|| val.as_array());
        Ok(arr
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let user_id = item
                            .get("userId")
                            .or_else(|| item.pointer("/user/userId"))
                            .or_else(|| item.pointer("/user/id"))
                            .or_else(|| item.get("id"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        if user_id.is_empty() {
                            return None;
                        }
                        let username = item
                            .get("username")
                            .or_else(|| item.pointer("/user/username"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let display_name = item
                            .get("nickname")
                            .or_else(|| item.get("displayName"))
                            .or_else(|| item.pointer("/user/displayName"))
                            .or_else(|| item.pointer("/user/name"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        let avatar_url = item
                            .get("avatarUrl")
                            .or_else(|| item.pointer("/user/avatarUrl"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        let is_online = item
                            .get("isOnline")
                            .or_else(|| item.pointer("/presence/online"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let role_name = item
                            .pointer("/roles/0/name")
                            .or_else(|| item.get("role"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        Some(SpaceMember {
                            user_id,
                            username,
                            display_name,
                            avatar_url,
                            is_online,
                            role_name,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn fetch_mentions(&self, token: &str) -> Result<Vec<MentionItem>, String> {
        let url = format!("{}/api/chat/users/me/mentions?limit=30", self.base_url);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .get("mentions")
            .or_else(|| val.get("data"))
            .and_then(|v| v.as_array())
            .or_else(|| val.as_array());
        Ok(arr
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let mut m = serde_json::from_value::<MentionItem>(item.clone()).ok()?;
                        if m.sender_name.is_none() {
                            m.sender_name = item
                                .pointer("/sender/displayName")
                                .or_else(|| item.pointer("/sender/username"))
                                .or_else(|| item.get("authorName"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                        }
                        if m.body.is_empty() {
                            m.body = item
                                .get("body")
                                .or_else(|| item.get("preview"))
                                .or_else(|| item.pointer("/message/body"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                        }
                        Some(m)
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn mark_mentions_read(&self, token: &str) -> Result<(), String> {
        let url = format!("{}/api/chat/users/me/mentions/read", self.base_url);
        let res = self
            .client
            .post(&url)
            .bearer_auth(token)
            .json(&serde_json::json!({ "all": true }))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() && res.status().as_u16() != 204 {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        Ok(())
    }

    pub async fn fetch_stories(&self, token: &str) -> Result<Vec<StoryGroup>, String> {
        let url = format!("{}/api/core/stories", self.base_url);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .get("groups")
            .or_else(|| val.get("data"))
            .and_then(|v| v.as_array())
            .or_else(|| val.as_array());
        Ok(arr
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| serde_json::from_value::<StoryGroup>(item.clone()).ok())
                    .filter(|g| !g.stories.is_empty())
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn fetch_suggestions(&self, token: &str) -> Result<Vec<SuggestedUser>, String> {
        let url = format!("{}/api/core/users/me/suggestions?limit=6", self.base_url);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .as_array()
            .or_else(|| val.get("users").and_then(|v| v.as_array()))
            .or_else(|| val.get("suggestions").and_then(|v| v.as_array()))
            .or_else(|| val.get("data").and_then(|v| v.as_array()));
        Ok(arr
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| serde_json::from_value::<SuggestedUser>(item.clone()).ok())
                    .filter(|u| !u.user_id.is_empty() || !u.username.is_empty())
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn follow_user(&self, token: &str, user_id: &str, follow: bool) -> Result<(), String> {
        let url = format!("{}/api/core/users/{}/follow", self.base_url, user_id);
        let req = if follow {
            self.client.post(&url)
        } else {
            self.client.delete(&url)
        };
        let res = req.bearer_auth(token).send().await.map_err(|e| e.to_string())?;
        if !res.status().is_success() && res.status().as_u16() != 204 {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        Ok(())
    }

    pub async fn create_post(&self, token: &str, content: &str) -> Result<PostItem, String> {
        let url = format!("{}/api/core/posts", self.base_url);
        let res = self
            .client
            .post(&url)
            .bearer_auth(token)
            .json(&serde_json::json!({ "body": content }))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = res.status();
        let val: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let msg = val
                .pointer("/error/message")
                .or_else(|| val.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("Failed to publish post");
            return Err(format!("{} (HTTP {})", msg, status.as_u16()));
        }
        let inner = val.get("post").cloned().unwrap_or(val);
        serde_json::from_value::<PostItem>(inner).map_err(|e| e.to_string())
    }

    pub async fn toggle_like_post(
        &self,
        token: &str,
        post_id: &str,
        like: bool,
    ) -> Result<(), String> {
        let url = format!("{}/api/core/posts/{}/like", self.base_url, post_id);
        let req = if like {
            self.client.post(&url)
        } else {
            self.client.delete(&url)
        };
        let res = req.bearer_auth(token).send().await.map_err(|e| e.to_string())?;
        if !res.status().is_success() && res.status().as_u16() != 204 {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        Ok(())
    }

    pub async fn toggle_save_post(
        &self,
        token: &str,
        post_id: &str,
        save: bool,
    ) -> Result<(), String> {
        let url = format!("{}/api/core/posts/{}/save", self.base_url, post_id);
        let req = if save {
            self.client.post(&url)
        } else {
            self.client.delete(&url)
        };
        let res = req.bearer_auth(token).send().await.map_err(|e| e.to_string())?;
        if !res.status().is_success() && res.status().as_u16() != 204 {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        Ok(())
    }

    pub async fn fetch_explore(&self, token: &str) -> Result<(Vec<PostItem>, Vec<TrendingHashtag>), String> {
        let pop_url = format!("{}/api/core/posts/popular?limit=20", self.base_url);
        let tag_url = format!("{}/api/core/hashtags/trending?limit=10", self.base_url);
        let (pop_res, tag_res) = tokio::join!(
            self.client.get(&pop_url).bearer_auth(token).send(),
            self.client.get(&tag_url).bearer_auth(token).send(),
        );
        let posts = match pop_res {
            Ok(r) if r.status().is_success() => r
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v.as_array().cloned().or_else(|| v.get("posts").and_then(|x| x.as_array()).cloned()))
                .map(|arr| {
                    arr.into_iter()
                        .filter_map(|item| serde_json::from_value::<PostItem>(item).ok())
                        .collect()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let tags = match tag_res {
            Ok(r) if r.status().is_success() => r
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v.as_array().cloned().or_else(|| v.get("hashtags").and_then(|x| x.as_array()).cloned()))
                .map(|arr| {
                    arr.into_iter()
                        .filter_map(|item| serde_json::from_value::<TrendingHashtag>(item).ok())
                        .collect()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        Ok((posts, tags))
    }

    pub async fn fetch_saved_posts(&self, token: &str) -> Result<Vec<PostItem>, String> {
        let url = format!("{}/api/core/users/me/saved/posts?limit=30", self.base_url);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .as_array()
            .or_else(|| val.get("posts").and_then(|v| v.as_array()))
            .or_else(|| val.get("data").and_then(|v| v.as_array()));
        Ok(arr
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| serde_json::from_value::<PostItem>(item.clone()).ok())
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn fetch_user_by_username(
        &self,
        token: &str,
        username: &str,
    ) -> Result<UserProfile, String> {
        let url = format!("{}/api/core/users/by-username/{}", self.base_url, username.trim_start_matches('@'));
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let inner = val.get("user").cloned().unwrap_or(val);
        serde_json::from_value(inner).map_err(|e| e.to_string())
    }

    pub async fn fetch_user_posts(&self, token: &str, user_id: &str) -> Result<Vec<PostItem>, String> {
        let url = format!("{}/api/core/users/{}/posts?limit=20", self.base_url, user_id);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .as_array()
            .or_else(|| val.get("posts").and_then(|v| v.as_array()))
            .or_else(|| val.get("data").and_then(|v| v.as_array()));
        Ok(arr
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| serde_json::from_value::<PostItem>(item.clone()).ok())
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn fetch_reels(&self, token: &str) -> Result<Vec<ReelItem>, String> {
        let url = format!("{}/api/core/reels?limit=20", self.base_url);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .get("reels")
            .or_else(|| val.get("items"))
            .or_else(|| val.get("data"))
            .and_then(|v| v.as_array())
            .or_else(|| val.as_array());
        Ok(arr
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let id = item
                            .get("id")
                            .or_else(|| item.get("_id"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        if id.is_empty() {
                            return None;
                        }
                        Some(ReelItem {
                            id,
                            caption: item
                                .get("caption")
                                .or_else(|| item.get("description"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            author_name: item
                                .pointer("/author/displayName")
                                .or_else(|| item.pointer("/author/username"))
                                .or_else(|| item.get("authorName"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string()),
                            thumbnail_url: item
                                .get("thumbnailUrl")
                                .or_else(|| item.get("posterUrl"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string()),
                            video_url: item
                                .get("videoUrl")
                                .or_else(|| item.get("mediaUrl"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string()),
                            duration_seconds: item
                                .get("durationSeconds")
                                .or_else(|| item.get("duration"))
                                .and_then(|v| v.as_f64()),
                            likes_count: item
                                .get("likesCount")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0),
                            views_count: item
                                .get("viewsCount")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0),
                            saved: item.get("saved").and_then(|v| v.as_bool()).unwrap_or(false),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn fetch_live_streams(&self, token: &str) -> Result<Vec<LiveStreamItem>, String> {
        let url = format!("{}/api/core/live/streams", self.base_url);
        let res = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let val: Value = res.json().await.map_err(|e| e.to_string())?;
        let arr = val
            .get("streams")
            .or_else(|| val.get("data"))
            .and_then(|v| v.as_array())
            .or_else(|| val.as_array());
        Ok(arr
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let id = item
                            .get("id")
                            .or_else(|| item.get("_id"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        if id.is_empty() {
                            return None;
                        }
                        Some(LiveStreamItem {
                            id,
                            title: item
                                .get("title")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Live Stream")
                                .to_string(),
                            host_name: item
                                .pointer("/host/displayName")
                                .or_else(|| item.pointer("/host/username"))
                                .or_else(|| item.get("hostName"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string()),
                            thumbnail_url: item
                                .get("thumbnailUrl")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string()),
                            status: item
                                .get("status")
                                .and_then(|v| v.as_str())
                                .unwrap_or("live")
                                .to_string(),
                            viewer_count: item
                                .get("viewerCount")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn fetch_calls(&self, token: &str) -> Result<(Vec<CallItem>, Vec<CallItem>), String> {
        let active_url = format!("{}/api/voice/calls/active", self.base_url);
        let history_url = format!("{}/api/voice/calls?limit=25", self.base_url);
        let (a_res, h_res) = tokio::join!(
            self.client.get(&active_url).bearer_auth(token).send(),
            self.client.get(&history_url).bearer_auth(token).send(),
        );

        let parse_calls = |val: Value| -> Vec<CallItem> {
            let arr = val
                .get("calls")
                .or_else(|| val.get("data"))
                .and_then(|v| v.as_array())
                .or_else(|| val.as_array());
            arr.map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let id = item
                            .get("id")
                            .or_else(|| item.get("_id"))
                            .or_else(|| item.get("callId"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        if id.is_empty() {
                            return None;
                        }
                        Some(CallItem {
                            id,
                            mode: item
                                .get("mode")
                                .and_then(|v| v.as_str())
                                .unwrap_or("audio")
                                .to_string(),
                            status: item
                                .get("status")
                                .and_then(|v| v.as_str())
                                .unwrap_or("ended")
                                .to_string(),
                            is_group: item
                                .get("isGroup")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                            peer_name: item
                                .pointer("/caller/displayName")
                                .or_else(|| item.pointer("/caller/username"))
                                .or_else(|| item.get("title"))
                                .or_else(|| item.get("name"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string()),
                            created_at: item
                                .get("createdAt")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string()),
                            duration_seconds: item.get("durationSeconds").and_then(|v| v.as_u64()),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
        };

        let active = match a_res {
            Ok(r) if r.status().is_success() => r.json::<Value>().await.ok().map(parse_calls).unwrap_or_default(),
            _ => Vec::new(),
        };
        let history = match h_res {
            Ok(r) if r.status().is_success() => r.json::<Value>().await.ok().map(parse_calls).unwrap_or_default(),
            _ => Vec::new(),
        };
        Ok((active, history))
    }

    pub async fn call_action(
        &self,
        token: &str,
        call_id: &str,
        action: &str,
    ) -> Result<(), String> {
        let url = format!("{}/api/voice/calls/{}/{}", self.base_url, call_id, action);
        let res = self
            .client
            .post(&url)
            .bearer_auth(token)
            .json(&serde_json::json!({}))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() && res.status().as_u16() != 204 {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        Ok(())
    }

    pub async fn download_image_bytes(&self, url: &str) -> Result<Vec<u8>, String> {
        let res = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        res.bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| e.to_string())
    }
}
