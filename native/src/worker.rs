use crate::api::NebronApi;
use crate::cache::{media_disk_path, LocalCache};
use crate::models::{
    CallItem, ChannelItem, ChatMessage, CommentItem, ConversationItem, FeedMode, LiveStreamItem,
    MentionItem, PostItem, ReelItem, SpaceItem, SpaceMember, StoryGroup, SuggestedUser,
    TrendingHashtag, UserProfile,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::mpsc::{self, Receiver, Sender};
use tokio::runtime::Runtime;

#[derive(Debug)]
pub enum WorkerEvent {
    AuthReady {
        access_token: String,
        refresh_token: Option<String>,
        user: UserProfile,
    },
    AuthError(String),
    TokensRefreshed {
        access_token: String,
        refresh_token: Option<String>,
    },
    MeLoaded(UserProfile),
    FeedLoaded(Vec<PostItem>),
    FeedModeLoaded {
        mode: FeedMode,
        posts: Vec<PostItem>,
        is_cold_start: bool,
    },
    CommentsLoaded {
        post_id: String,
        comments: Vec<CommentItem>,
    },
    CommentCreated {
        post_id: String,
        comment: CommentItem,
    },
    PostDeleted(String),
    SpacesLoaded(Vec<SpaceItem>),
    ChannelsLoaded {
        space_id: String,
        channels: Vec<ChannelItem>,
    },
    MembersLoaded {
        space_id: String,
        members: Vec<SpaceMember>,
    },
    MentionsLoaded(Vec<MentionItem>),
    MentionsMarkedRead,
    PostCreated(PostItem),
    ExploreLoaded {
        posts: Vec<PostItem>,
        tags: Vec<TrendingHashtag>,
    },
    SavedLoaded(Vec<PostItem>),
    ProfilePostsLoaded(Vec<PostItem>),
    ReelsLoaded(Vec<ReelItem>),
    LiveStreamsLoaded(Vec<LiveStreamItem>),
    CallsLoaded {
        active: Vec<CallItem>,
        history: Vec<CallItem>,
    },
    SuggestionsLoaded(Vec<SuggestedUser>),
    StoriesLoaded(Vec<StoryGroup>),
    ViewedProfileLoaded {
        user: UserProfile,
        posts: Vec<PostItem>,
    },
    ConversationsLoaded(Vec<ConversationItem>),
    MessagesLoaded {
        conversation_id: String,
        messages: Vec<ChatMessage>,
    },
    MessageSent {
        conversation_id: String,
        client_id: String,
        message: ChatMessage,
    },
    MessageSendFailed {
        conversation_id: String,
        client_id: String,
        error: String,
    },
    MessageDeleted {
        conversation_id: String,
        message_id: String,
    },
    ImageLoaded {
        url: String,
        rgba: Vec<u8>,
        width: usize,
        height: usize,
    },
    SyncFinished(String),
    Error(String),
}

pub struct BackgroundWorker {
    rt: Runtime,
    tx: Sender<WorkerEvent>,
    rx: Receiver<WorkerEvent>,
    cache: LocalCache,
    inflight_images: HashSet<String>,
}

impl BackgroundWorker {
    pub fn new(cache: LocalCache) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("Failed to create tokio runtime");
        let (tx, rx) = mpsc::channel();
        Self {
            rt,
            tx,
            rx,
            cache,
            inflight_images: HashSet::new(),
        }
    }

    pub fn poll_events(&self) -> Vec<WorkerEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn refresh_session(
        &self,
        api: NebronApi,
        refresh_token: String,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            match api.refresh_tokens(&refresh_token).await {
                Ok((access_token, new_refresh)) => {
                    let _ = tx.send(WorkerEvent::TokensRefreshed {
                        access_token,
                        refresh_token: new_refresh,
                    });
                }
                Err(e) => {
                    let _ = tx.send(WorkerEvent::Error(format!("Session expired — {}", e)));
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn exchange_oauth(&self, api: NebronApi, code: String, verifier: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            match api.exchange_code(&code, &verifier).await {
                Ok((access_token, refresh_token)) => {
                    let user = api
                        .fetch_me(&access_token)
                        .await
                        .unwrap_or_default();
                    let _ = tx.send(WorkerEvent::AuthReady {
                        access_token,
                        refresh_token,
                        user,
                    });
                }
                Err(e) => {
                    let _ = tx.send(WorkerEvent::AuthError(e));
                }
            }
            ctx.request_repaint();
        });
    }

    /// Preload all core sections concurrently in the background (UI stays 100% responsive)
    pub fn preload_all(&self, api: NebronApi, token: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        let cache = self.cache.clone();

        self.rt.spawn(async move {
            let me_api = api.clone();
            let feed_api = api.clone();
            let spaces_api = api.clone();
            let conv_api = api.clone();

            let t_me = token.clone();
            let t_feed = token.clone();
            let t_spaces = token.clone();
            let t_conv = token.clone();

            let (me_res, feed_res, spaces_res, conv_res) = tokio::join!(
                me_api.fetch_me(&t_me),
                feed_api.fetch_feed(&t_feed),
                spaces_api.fetch_spaces(&t_spaces),
                conv_api.fetch_conversations(&t_conv),
            );

            if let Ok(me) = me_res {
                let _ = tx.send(WorkerEvent::MeLoaded(me));
            }
            if let Ok(feed) = feed_res {
                cache.set_feed(&feed);
                let _ = tx.send(WorkerEvent::FeedLoaded(feed));
            }
            if let Ok(spaces) = spaces_res {
                cache.set_spaces(&spaces);
                let _ = tx.send(WorkerEvent::SpacesLoaded(spaces));
            }
            if let Ok(convs) = conv_res {
                cache.set_conversations(&convs);
                // Background preload messages for the top 3 conversations so opening DMs is instant (0 ms)
                for conv in convs.iter().take(3) {
                    if let Ok(msgs) = api.fetch_messages(&token, &conv.id).await {
                        cache.set_messages(&conv.id, &msgs);
                        let _ = tx.send(WorkerEvent::MessagesLoaded {
                            conversation_id: conv.id.clone(),
                            messages: msgs,
                        });
                    }
                }
                let _ = tx.send(WorkerEvent::ConversationsLoaded(convs));
            }
            let _ = tx.send(WorkerEvent::SyncFinished("Synced".to_string()));
            ctx.request_repaint();
        });
    }

    pub fn load_feed_mode(
        &self,
        api: NebronApi,
        token: String,
        mode: FeedMode,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        self.rt.spawn(async move {
            if let Ok((posts, is_cold_start)) = api.fetch_feed_mode(&token, mode).await {
                if mode == FeedMode::ForYou && !posts.is_empty() {
                    cache.set_feed(&posts);
                }
                let _ = tx.send(WorkerEvent::FeedModeLoaded {
                    mode,
                    posts,
                    is_cold_start,
                });
                ctx.request_repaint();
            }
        });
    }

    pub fn load_comments(
        &self,
        api: NebronApi,
        token: String,
        post_id: String,
        sort: String,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let comments = api
                .fetch_comments(&token, &post_id, &sort)
                .await
                .unwrap_or_default();
            let _ = tx.send(WorkerEvent::CommentsLoaded { post_id, comments });
            ctx.request_repaint();
        });
    }

    pub fn create_comment(
        &self,
        api: NebronApi,
        token: String,
        post_id: String,
        body: String,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            match api.create_comment(&token, &post_id, &body).await {
                Ok(comment) => {
                    let _ = tx.send(WorkerEvent::CommentCreated { post_id, comment });
                }
                Err(e) => {
                    let _ = tx.send(WorkerEvent::Error(format!("Comment failed: {}", e)));
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn delete_post(
        &self,
        api: NebronApi,
        token: String,
        post_id: String,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if api.delete_post(&token, &post_id).await.is_ok() {
                let _ = tx.send(WorkerEvent::PostDeleted(post_id));
                ctx.request_repaint();
            }
        });
    }

    pub fn load_channels(
        &self,
        api: NebronApi,
        token: String,
        space_id: String,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        self.rt.spawn(async move {
            let api_m = api.clone();
            let tok_m = token.clone();
            let sid_m = space_id.clone();
            let (ch_res, mem_res) = tokio::join!(
                api.fetch_channels(&token, &space_id),
                api_m.fetch_space_members(&tok_m, &sid_m),
            );
            if let Ok(channels) = ch_res {
                cache.set_channels(&space_id, &channels);
                let _ = tx.send(WorkerEvent::ChannelsLoaded { space_id, channels });
            }
            if let Ok(members) = mem_res {
                cache.set_members(&sid_m, &members);
                let _ = tx.send(WorkerEvent::MembersLoaded {
                    space_id: sid_m,
                    members,
                });
            }
            ctx.request_repaint();
        });
    }

    pub fn load_mentions(&self, api: NebronApi, token: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if let Ok(items) = api.fetch_mentions(&token).await {
                let _ = tx.send(WorkerEvent::MentionsLoaded(items));
                ctx.request_repaint();
            }
        });
    }

    pub fn create_post(&self, api: NebronApi, token: String, content: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            match api.create_post(&token, &content).await {
                Ok(post) => {
                    let _ = tx.send(WorkerEvent::PostCreated(post));
                }
                Err(e) => {
                    let _ = tx.send(WorkerEvent::Error(format!("Post: {}", e)));
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn toggle_like(&self, api: NebronApi, token: String, post_id: String, like: bool) {
        self.rt.spawn(async move {
            let _ = api.toggle_like_post(&token, &post_id, like).await;
        });
    }

    pub fn toggle_save(&self, api: NebronApi, token: String, post_id: String, save: bool) {
        self.rt.spawn(async move {
            let _ = api.toggle_save_post(&token, &post_id, save).await;
        });
    }

    pub fn load_explore(&self, api: NebronApi, token: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if let Ok((posts, tags)) = api.fetch_explore(&token).await {
                let _ = tx.send(WorkerEvent::ExploreLoaded { posts, tags });
                ctx.request_repaint();
            }
        });
    }

    pub fn load_saved(&self, api: NebronApi, token: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if let Ok(posts) = api.fetch_saved_posts(&token).await {
                let _ = tx.send(WorkerEvent::SavedLoaded(posts));
                ctx.request_repaint();
            }
        });
    }

    pub fn load_profile_posts(
        &self,
        api: NebronApi,
        token: String,
        user_id: String,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if let Ok(posts) = api.fetch_user_posts(&token, &user_id).await {
                let _ = tx.send(WorkerEvent::ProfilePostsLoaded(posts));
                ctx.request_repaint();
            }
        });
    }

    pub fn load_reels(&self, api: NebronApi, token: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if let Ok(items) = api.fetch_reels(&token).await {
                let _ = tx.send(WorkerEvent::ReelsLoaded(items));
                ctx.request_repaint();
            }
        });
    }

    pub fn load_live_streams(&self, api: NebronApi, token: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if let Ok(items) = api.fetch_live_streams(&token).await {
                let _ = tx.send(WorkerEvent::LiveStreamsLoaded(items));
                ctx.request_repaint();
            }
        });
    }

    pub fn load_calls(&self, api: NebronApi, token: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if let Ok((active, history)) = api.fetch_calls(&token).await {
                let _ = tx.send(WorkerEvent::CallsLoaded { active, history });
                ctx.request_repaint();
            }
        });
    }

    pub fn call_action(
        &self,
        api: NebronApi,
        token: String,
        call_id: String,
        action: String,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let _ = api.call_action(&token, &call_id, &action).await;
            if let Ok((active, history)) = api.fetch_calls(&token).await {
                let _ = tx.send(WorkerEvent::CallsLoaded { active, history });
                ctx.request_repaint();
            }
        });
    }

    pub fn mark_mentions_read(&self, api: NebronApi, token: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if api.mark_mentions_read(&token).await.is_ok() {
                let _ = tx.send(WorkerEvent::MentionsMarkedRead);
                ctx.request_repaint();
            }
        });
    }

    pub fn load_messages(
        &self,
        api: NebronApi,
        token: String,
        conversation_id: String,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        self.rt.spawn(async move {
            match api.fetch_messages(&token, &conversation_id).await {
                Ok(messages) => {
                    cache.set_messages(&conversation_id, &messages);
                    let _ = tx.send(WorkerEvent::MessagesLoaded {
                        conversation_id,
                        messages,
                    });
                }
                Err(e) => {
                    let _ = tx.send(WorkerEvent::Error(format!("Messages: {}", e)));
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn send_message(
        &self,
        api: NebronApi,
        token: String,
        conversation_id: String,
        body: String,
        client_id: String,
        reply_to_id: Option<String>,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        self.rt.spawn(async move {
            match api
                .send_message(&token, &conversation_id, &body, &client_id, reply_to_id.as_deref())
                .await
            {
                Ok(message) => {
                    cache.upsert_message(&conversation_id, &message);
                    let _ = tx.send(WorkerEvent::MessageSent {
                        conversation_id,
                        client_id,
                        message,
                    });
                }
                Err(error) => {
                    let _ = tx.send(WorkerEvent::MessageSendFailed {
                        conversation_id,
                        client_id,
                        error,
                    });
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn delete_message(
        &self,
        api: NebronApi,
        token: String,
        conversation_id: String,
        message_id: String,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        self.rt.spawn(async move {
            if api.delete_message(&token, &conversation_id, &message_id).await.is_ok() {
                cache.delete_message(&conversation_id, &message_id);
                let _ = tx.send(WorkerEvent::MessageDeleted {
                    conversation_id,
                    message_id,
                });
                ctx.request_repaint();
            }
        });
    }

    pub fn load_user_profile(
        &self,
        api: NebronApi,
        token: String,
        username: String,
        fallback_user_id: String,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let user_opt = if !username.is_empty() {
                api.fetch_user_by_username(&token, &username).await.ok()
            } else {
                None
            };
            let uid = user_opt
                .as_ref()
                .map(|u| u.user_id.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback_user_id);
            let posts = if !uid.is_empty() {
                api.fetch_user_posts(&token, &uid).await.unwrap_or_default()
            } else {
                Vec::new()
            };
            let user = user_opt.unwrap_or(UserProfile {
                user_id: uid,
                username,
                ..Default::default()
            });
            let _ = tx.send(WorkerEvent::ViewedProfileLoaded { user, posts });
            ctx.request_repaint();
        });
    }

    pub fn load_stories(&self, api: NebronApi, token: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if let Ok(groups) = api.fetch_stories(&token).await {
                let _ = tx.send(WorkerEvent::StoriesLoaded(groups));
                ctx.request_repaint();
            }
        });
    }

    pub fn load_suggestions(&self, api: NebronApi, token: String, ctx: egui::Context) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if let Ok(items) = api.fetch_suggestions(&token).await {
                let _ = tx.send(WorkerEvent::SuggestionsLoaded(items));
                ctx.request_repaint();
            }
        });
    }

    pub fn toggle_follow(&self, api: NebronApi, token: String, user_id: String, follow: bool) {
        self.rt.spawn(async move {
            let _ = api.follow_user(&token, &user_id, follow).await;
        });
    }

    pub fn request_image(
        &mut self,
        api: NebronApi,
        url: String,
        cache_to_disk: bool,
        ctx: egui::Context,
    ) {
        self.request_image_sized(api, url, cache_to_disk, 180, ctx);
    }

    pub fn request_image_sized(
        &mut self,
        api: NebronApi,
        url: String,
        cache_to_disk: bool,
        max_dim: u32,
        ctx: egui::Context,
    ) {
        if url.is_empty() || self.inflight_images.contains(&url) {
            return;
        }
        self.inflight_images.insert(url.clone());
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let disk_path = media_disk_path(&url);
            let bytes = if cache_to_disk && disk_path.exists() {
                fs::read(&disk_path).ok()
            } else {
                None
            };
            let bytes = match bytes {
                Some(b) => Some(b),
                None => match api.download_image_bytes(&url).await {
                    Ok(b) => {
                        if cache_to_disk {
                            let _ = fs::write(&disk_path, &b);
                        }
                        Some(b)
                    }
                    Err(_) => None,
                },
            };
            if let Some(raw) = bytes {
                if let Ok(img) = image::load_from_memory(&raw) {
                    let thumb = img.thumbnail(max_dim, max_dim).to_rgba8();
                    let width = thumb.width() as usize;
                    let height = thumb.height() as usize;
                    let _ = tx.send(WorkerEvent::ImageLoaded {
                        url,
                        rgba: thumb.into_raw(),
                        width,
                        height,
                    });
                    ctx.request_repaint();
                }
            }
        });
    }
}

pub struct TextureCache {
    textures: HashMap<String, egui::TextureHandle>,
}

impl TextureCache {
    pub fn new() -> Self {
        Self {
            textures: HashMap::new(),
        }
    }

    pub fn get(&self, url: &str) -> Option<&egui::TextureHandle> {
        self.textures.get(url)
    }

    pub fn insert(&mut self, ctx: &egui::Context, url: String, rgba: Vec<u8>, w: usize, h: usize) {
        let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        let handle = ctx.load_texture(format!("img:{}", url), img, egui::TextureOptions::LINEAR);
        self.textures.insert(url, handle);
    }

    pub fn clear(&mut self) {
        self.textures.clear();
    }
}
