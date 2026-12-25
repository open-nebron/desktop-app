use crate::api::{create_browser_pkce_auth, extract_code_from_input, NebronApi, PkceAuth};
use crate::cache::{clear_session, load_session, load_settings, save_session, save_settings, LocalCache};
use crate::ipc::start_ipc_listener;
use crate::models::{
    format_relative_time, CallItem, ChannelItem, ChatMessage, CommentItem, ConversationItem,
    FeedMode, LiveStreamItem, MentionItem, NativeSettings, PostItem, ReelItem, Route, SpaceItem,
    SpaceMember, StoredSession, StoryGroup, SuggestedUser, TrendingHashtag, UserProfile,
};
use crate::theme::{apply_nebron_theme, colors};
use crate::widgets::{draw_feed_skeleton, draw_list_skeleton};
use crate::worker::{BackgroundWorker, TextureCache, WorkerEvent};
use egui::{Align, Color32, Layout, Margin, RichText, Rounding, Sense, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

pub struct NebronNativeApp {
    settings: NativeSettings,
    cache: LocalCache,
    worker: BackgroundWorker,
    textures: TextureCache,

    session: Option<StoredSession>,
    pkce: Option<PkceAuth>,
    code_input: String,
    auth_error: Option<String>,
    auth_busy: bool,

    route: Route,
    quick_switcher_open: bool,
    quick_switcher_query: String,

    feed: Vec<PostItem>,
    feed_following: Vec<PostItem>,
    feed_following_tags: Vec<PostItem>,
    feed_loading: bool,
    feed_tab_loading: bool,
    cold_start_banner: bool,
    cold_start_dismissed: bool,
    dismissed_reason_ids: HashSet<String>,
    focused_post_idx: Option<usize>,
    lightbox_image_url: Option<String>,
    comment_sheet_post_id: Option<String>,
    comments_by_post: HashMap<String, Vec<CommentItem>>,
    comments_loading_post: Option<String>,
    comment_input: String,
    comment_sort: String,
    story_reply_text: String,
    share_modal: Option<(String, String)>,
    share_note: String,
    share_search: String,
    share_tab: u8,
    share_expanded_space: Option<String>,
    share_sent_ids: HashSet<String>,
    toast: Option<(String, Instant)>,
    spaces: Vec<SpaceItem>,
    spaces_loading: bool,
    selected_space_id: Option<String>,
    channels_by_space: HashMap<String, Vec<ChannelItem>>,
    members_by_space: HashMap<String, Vec<SpaceMember>>,
    selected_channel_id: Option<String>,
    channel_chat_input: String,
    mentions: Vec<MentionItem>,
    mentions_loading: bool,
    explore_posts: Vec<PostItem>,
    trending_tags: Vec<TrendingHashtag>,
    explore_loading: bool,
    saved_posts: Vec<PostItem>,
    saved_loading: bool,
    profile_posts: Vec<PostItem>,
    profile_loading: bool,
    viewed_profile: Option<UserProfile>,
    viewed_profile_posts: Vec<PostItem>,
    viewed_profile_loading: bool,
    reels: Vec<ReelItem>,
    reels_loading: bool,
    live_streams: Vec<LiveStreamItem>,
    live_loading: bool,
    active_calls: Vec<CallItem>,
    call_history: Vec<CallItem>,
    calls_loading: bool,
    voice_muted: bool,
    voice_deafened: bool,
    suggestions: Vec<SuggestedUser>,
    story_groups: Vec<StoryGroup>,
    active_story_group_idx: Option<usize>,
    active_story_slide_idx: usize,
    story_slide_started: Instant,
    liked_story_ids: HashMap<String, bool>,
    home_tab: u8,
    last_space_poll: Instant,
    conversations: Vec<ConversationItem>,
    conversations_loading: bool,
    selected_conv_id: Option<String>,
    conv_search: String,
    messages_by_conv: HashMap<String, Vec<ChatMessage>>,
    messages_loading_conv: Option<String>,
    chat_input: String,
    reply_to_msg: Option<ChatMessage>,
    last_chat_poll: Instant,
    ipc_rx: Receiver<String>,

    composer_text: String,
    sync_label: String,
    last_frame: Instant,
    fps_smooth: f32,
    settings_server_input: String,
}

impl NebronNativeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_deep_link: Option<String>) -> Self {
        apply_nebron_theme(&cc.egui_ctx);

        // Register DejaVuSans fallback so Unicode symbols & usernames render cleanly instead of tofu boxes
        if let Ok(font_bytes) = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf") {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "dejavu_fallback".to_owned(),
                egui::FontData::from_owned(font_bytes),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push("dejavu_fallback".to_owned());
            cc.egui_ctx.set_fonts(fonts);
        }

        let settings = load_settings();
        let cache = LocalCache::open().expect("Failed to open local SQLite cache");
        let worker = BackgroundWorker::new(cache.clone());
        let session = load_session();

        let (ipc_tx, ipc_rx) = mpsc::channel();
        start_ipc_listener(ipc_tx, cc.egui_ctx.clone());

        // Instant 0 ms paint from SQLite disk cache!
        let cached_feed = cache.get_feed();
        let cached_spaces = cache.get_spaces();
        let cached_convs = cache.get_conversations();
        let mut messages_by_conv = HashMap::new();
        for c in cached_convs.iter().take(5) {
            let msgs = cache.get_messages(&c.id);
            if !msgs.is_empty() {
                messages_by_conv.insert(c.id.clone(), msgs);
            }
        }

        let feed_loading = cached_feed.is_empty();
        let spaces_loading = cached_spaces.is_empty();
        let conversations_loading = cached_convs.is_empty();
        let first_space = cached_spaces.first().map(|s| s.id.clone());
        let first_conv = cached_convs.first().map(|c| c.id.clone());
        let mut channels_by_space = HashMap::new();
        let mut members_by_space = HashMap::new();
        for s in cached_spaces.iter().take(5) {
            let ch = cache.get_channels(&s.id);
            if !ch.is_empty() {
                channels_by_space.insert(s.id.clone(), ch);
            }
            let mem = cache.get_members(&s.id);
            if !mem.is_empty() {
                members_by_space.insert(s.id.clone(), mem);
            }
        }
        let first_channel = first_space
            .as_ref()
            .and_then(|sid| channels_by_space.get(sid))
            .and_then(|chs| chs.first())
            .map(|c| c.id.clone());

        let mut app = Self {
            settings_server_input: settings.server_url.clone(),
            settings,
            cache,
            worker,
            textures: TextureCache::new(),
            session,
            pkce: None,
            code_input: String::new(),
            auth_error: None,
            auth_busy: false,
            route: Route::Home,
            quick_switcher_open: false,
            quick_switcher_query: String::new(),
            feed: cached_feed,
            feed_following: Vec::new(),
            feed_following_tags: Vec::new(),
            feed_loading,
            feed_tab_loading: false,
            cold_start_banner: false,
            cold_start_dismissed: false,
            dismissed_reason_ids: HashSet::new(),
            focused_post_idx: None,
            lightbox_image_url: None,
            comment_sheet_post_id: None,
            comments_by_post: HashMap::new(),
            comments_loading_post: None,
            comment_input: String::new(),
            comment_sort: "top".to_string(),
            story_reply_text: String::new(),
            share_modal: None,
            share_note: String::new(),
            share_search: String::new(),
            share_tab: 0,
            share_expanded_space: None,
            share_sent_ids: HashSet::new(),
            toast: None,
            spaces: cached_spaces,
            spaces_loading,
            selected_space_id: first_space,
            channels_by_space,
            members_by_space,
            selected_channel_id: first_channel,
            channel_chat_input: String::new(),
            mentions: Vec::new(),
            mentions_loading: true,
            explore_posts: Vec::new(),
            trending_tags: Vec::new(),
            explore_loading: true,
            saved_posts: Vec::new(),
            saved_loading: true,
            profile_posts: Vec::new(),
            profile_loading: true,
            viewed_profile: None,
            viewed_profile_posts: Vec::new(),
            viewed_profile_loading: false,
            reels: Vec::new(),
            reels_loading: true,
            live_streams: Vec::new(),
            live_loading: true,
            active_calls: Vec::new(),
            call_history: Vec::new(),
            calls_loading: true,
            voice_muted: false,
            voice_deafened: false,
            suggestions: Vec::new(),
            story_groups: Vec::new(),
            active_story_group_idx: None,
            active_story_slide_idx: 0,
            story_slide_started: Instant::now(),
            liked_story_ids: HashMap::new(),
            home_tab: 0,
            last_space_poll: Instant::now(),
            conversations: cached_convs,
            conversations_loading,
            selected_conv_id: first_conv,
            conv_search: String::new(),
            messages_by_conv,
            messages_loading_conv: None,
            chat_input: String::new(),
            reply_to_msg: None,
            last_chat_poll: Instant::now(),
            ipc_rx,
            composer_text: String::new(),
            sync_label: "Warming cache…".to_string(),
            last_frame: Instant::now(),
            fps_smooth: 60.0,
        };

        if let Some(dl) = initial_deep_link {
            app.handle_deep_link(&dl, &cc.egui_ctx);
        }
        if app.settings.preload_on_start {
            app.trigger_sync(&cc.egui_ctx);
        }
        app
    }

    fn handle_deep_link(&mut self, raw_url: &str, ctx: &egui::Context) {
        if let Some(code) = extract_code_from_input(raw_url) {
            if let Some(pkce) = self.pkce.as_ref() {
                self.auth_busy = true;
                self.auth_error = None;
                self.worker.exchange_oauth(
                    self.api(),
                    code,
                    pkce.code_verifier.clone(),
                    ctx.clone(),
                );
            } else {
                // Pre-fill code input if app was restarted during browser login
                self.code_input = raw_url.to_string();
                self.auth_error = Some(
                    "Browser login returned! Click 'Complete Sign In' (or start login again if session reset).".to_string(),
                );
            }
        }
    }

    fn api(&self) -> NebronApi {
        let base = self
            .session
            .as_ref()
            .map(|s| s.server_url.clone())
            .unwrap_or_else(|| self.settings.server_url.clone());
        NebronApi::new(base)
    }

    fn is_token_expired(token: &str) -> bool {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() != 3 {
            return false;
        }
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine;
        let Ok(bytes) = URL_SAFE_NO_PAD.decode(parts[1]) else {
            return false;
        };
        let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return false;
        };
        let Some(exp) = val.get("exp").and_then(|v| v.as_i64()) else {
            return false;
        };
        exp <= chrono::Utc::now().timestamp() + 30
    }

    fn trigger_sync(&mut self, ctx: &egui::Context) {
        let Some(sess) = self.session.as_ref() else {
            self.sync_label = "Signed out".to_string();
            return;
        };
        let token = sess.access_token.clone();
        if token.is_empty() {
            return;
        }
        if Self::is_token_expired(&token) {
            if let Some(rt) = sess.refresh_token.clone().filter(|r| !r.is_empty()) {
                self.sync_label = "Refreshing session…".to_string();
                self.worker.refresh_session(self.api(), rt, ctx.clone());
                return;
            }
            self.sync_label = "Session expired — Sign out & in".to_string();
            return;
        }
        self.sync_label = "Syncing…".to_string();
        self.worker.preload_all(self.api(), token.clone(), ctx.clone());
        self.worker.load_mentions(self.api(), token.clone(), ctx.clone());
        self.worker.load_explore(self.api(), token.clone(), ctx.clone());
        self.worker.load_saved(self.api(), token.clone(), ctx.clone());
        self.worker.load_reels(self.api(), token.clone(), ctx.clone());
        self.worker.load_live_streams(self.api(), token.clone(), ctx.clone());
        self.worker.load_calls(self.api(), token.clone(), ctx.clone());
        self.worker.load_suggestions(self.api(), token.clone(), ctx.clone());
        self.worker.load_stories(self.api(), token.clone(), ctx.clone());
        if let Some(uid) = self.session.as_ref().and_then(|s| s.user.as_ref()).map(|u| u.user_id.clone()) {
            if !uid.is_empty() && uid != "guest" {
                self.worker.load_profile_posts(self.api(), token.clone(), uid, ctx.clone());
            }
        }
        if let Some(sid) = self.selected_space_id.clone() {
            self.worker.load_channels(self.api(), token, sid, ctx.clone());
        }
    }

    fn process_events(&mut self, ctx: &egui::Context) {
        let mut pending_links = Vec::new();
        while let Ok(link) = self.ipc_rx.try_recv() {
            pending_links.push(link);
        }
        for link in pending_links {
            self.handle_deep_link(&link, ctx);
        }

        for ev in self.worker.poll_events() {
            match ev {
                WorkerEvent::AuthReady {
                    access_token,
                    refresh_token,
                    user,
                } => {
                    let s = StoredSession {
                        access_token,
                        refresh_token,
                        server_url: self.settings.server_url.clone(),
                        user: Some(user),
                    };
                    let _ = save_session(&s);
                    self.session = Some(s);
                    self.pkce = None;
                    self.code_input.clear();
                    self.auth_error = None;
                    self.auth_busy = false;
                    self.trigger_sync(ctx);
                }
                WorkerEvent::AuthError(err) => {
                    self.auth_busy = false;
                    self.auth_error = Some(err);
                }
                WorkerEvent::TokensRefreshed {
                    access_token,
                    refresh_token,
                } => {
                    if let Some(s) = &mut self.session {
                        s.access_token = access_token;
                        if let Some(rt) = refresh_token {
                            s.refresh_token = Some(rt);
                        }
                        let _ = save_session(s);
                    }
                    self.trigger_sync(ctx);
                }
                WorkerEvent::MeLoaded(user) => {
                    if let Some(s) = &mut self.session {
                        s.user = Some(user);
                        let _ = save_session(s);
                    }
                }
                WorkerEvent::FeedLoaded(posts) => {
                    if !posts.is_empty() {
                        self.feed = posts;
                    }
                    self.feed_loading = false;
                }
                WorkerEvent::FeedModeLoaded {
                    mode,
                    posts,
                    is_cold_start,
                } => {
                    match mode {
                        FeedMode::ForYou => {
                            if !posts.is_empty() {
                                self.feed = posts;
                            }
                            self.cold_start_banner = is_cold_start;
                            self.feed_loading = false;
                        }
                        FeedMode::Following => {
                            self.feed_following = posts;
                        }
                        FeedMode::FollowingTags => {
                            self.feed_following_tags = posts;
                        }
                    }
                    self.feed_tab_loading = false;
                }
                WorkerEvent::CommentsLoaded { post_id, comments } => {
                    if self.comments_loading_post.as_deref() == Some(post_id.as_str()) {
                        self.comments_loading_post = None;
                    }
                    self.comments_by_post.insert(post_id, comments);
                }
                WorkerEvent::CommentCreated { post_id, comment } => {
                    self.comments_by_post
                        .entry(post_id.clone())
                        .or_default()
                        .insert(0, comment);
                    for list in [&mut self.feed, &mut self.feed_following, &mut self.feed_following_tags] {
                        if let Some(p) = list.iter_mut().find(|x| x.id == post_id) {
                            p.comments_count += 1;
                        }
                    }
                    self.show_toast("Comment posted");
                }
                WorkerEvent::PostDeleted(post_id) => {
                    self.feed.retain(|p| p.id != post_id);
                    self.feed_following.retain(|p| p.id != post_id);
                    self.feed_following_tags.retain(|p| p.id != post_id);
                    self.cache.set_feed(&self.feed);
                    self.show_toast("Post deleted");
                }
                WorkerEvent::SpacesLoaded(spaces) => {
                    if self.selected_space_id.is_none() {
                        self.selected_space_id = spaces.first().map(|s| s.id.clone());
                    }
                    self.spaces = spaces;
                    self.spaces_loading = false;
                    if let (Some(sid), Some(sess)) = (&self.selected_space_id, &self.session) {
                        if !self.channels_by_space.contains_key(sid) {
                            self.worker.load_channels(
                                self.api(),
                                sess.access_token.clone(),
                                sid.clone(),
                                ctx.clone(),
                            );
                        }
                    }
                }
                WorkerEvent::ChannelsLoaded { space_id, channels } => {
                    if self.selected_space_id.as_deref() == Some(space_id.as_str())
                        && self.selected_channel_id.is_none()
                    {
                        self.selected_channel_id = channels
                            .iter()
                            .find(|c| c.kind != "voice")
                            .or_else(|| channels.first())
                            .map(|c| c.id.clone());
                    }
                    self.channels_by_space.insert(space_id, channels);
                }
                WorkerEvent::MembersLoaded { space_id, members } => {
                    self.members_by_space.insert(space_id, members);
                }
                WorkerEvent::MentionsLoaded(items) => {
                    self.mentions = items;
                    self.mentions_loading = false;
                }
                WorkerEvent::MentionsMarkedRead => {
                    for m in &mut self.mentions {
                        m.read = true;
                    }
                }
                WorkerEvent::PostCreated(post) => {
                    self.feed.insert(0, post.clone());
                    self.profile_posts.insert(0, post);
                    self.cache.set_feed(&self.feed);
                    self.sync_label = "Published".to_string();
                }
                WorkerEvent::ExploreLoaded { posts, tags } => {
                    self.explore_posts = posts;
                    self.trending_tags = tags;
                    self.explore_loading = false;
                }
                WorkerEvent::SavedLoaded(posts) => {
                    self.saved_posts = posts;
                    self.saved_loading = false;
                }
                WorkerEvent::ProfilePostsLoaded(posts) => {
                    self.profile_posts = posts;
                    self.profile_loading = false;
                }
                WorkerEvent::ReelsLoaded(items) => {
                    self.reels = items;
                    self.reels_loading = false;
                }
                WorkerEvent::LiveStreamsLoaded(items) => {
                    self.live_streams = items;
                    self.live_loading = false;
                }
                WorkerEvent::CallsLoaded { active, history } => {
                    self.active_calls = active;
                    self.call_history = history;
                    self.calls_loading = false;
                }
                WorkerEvent::SuggestionsLoaded(items) => {
                    self.suggestions = items;
                }
                WorkerEvent::StoriesLoaded(groups) => {
                    self.story_groups = groups;
                }
                WorkerEvent::ViewedProfileLoaded { user, posts } => {
                    self.viewed_profile = Some(user);
                    self.viewed_profile_posts = posts;
                    self.viewed_profile_loading = false;
                }
                WorkerEvent::ConversationsLoaded(items) => {
                    if self.selected_conv_id.is_none() {
                        self.selected_conv_id = items.first().map(|c| c.id.clone());
                    }
                    self.conversations = items;
                    self.conversations_loading = false;
                }
                WorkerEvent::MessagesLoaded {
                    conversation_id,
                    messages,
                } => {
                    if self.messages_loading_conv.as_deref() == Some(conversation_id.as_str()) {
                        self.messages_loading_conv = None;
                    }
                    self.messages_by_conv.insert(conversation_id, messages);
                }
                WorkerEvent::MessageSent {
                    conversation_id,
                    client_id,
                    message,
                } => {
                    let list = self.messages_by_conv.entry(conversation_id).or_default();
                    if let Some(pos) = list.iter().position(|m| m.id == client_id) {
                        list[pos] = message;
                    } else if !list.iter().any(|m| m.id == message.id) {
                        list.push(message);
                    }
                }
                WorkerEvent::MessageSendFailed {
                    conversation_id,
                    client_id,
                    error,
                } => {
                    if let Some(list) = self.messages_by_conv.get_mut(&conversation_id) {
                        if let Some(m) = list.iter_mut().find(|m| m.id == client_id) {
                            m.pending = false;
                            m.failed = true;
                        }
                    }
                    self.sync_label = format!("Send failed: {}", error);
                }
                WorkerEvent::MessageDeleted {
                    conversation_id,
                    message_id,
                } => {
                    if let Some(list) = self.messages_by_conv.get_mut(&conversation_id) {
                        list.retain(|m| m.id != message_id);
                    }
                }
                WorkerEvent::ImageLoaded {
                    url,
                    rgba,
                    width,
                    height,
                } => {
                    self.textures.insert(ctx, url, rgba, width, height);
                }
                WorkerEvent::SyncFinished(msg) => {
                    self.sync_label = msg;
                }
                WorkerEvent::Error(e) => {
                    self.sync_label = e;
                }
            }
        }
    }

    fn draw_avatar_clickable(
        &mut self,
        ui: &mut egui::Ui,
        url: Option<&str>,
        initials_source: &str,
        size: f32,
        ctx: &egui::Context,
    ) -> bool {
        if let Some(u) = url {
            if let Some(tex) = self.textures.get(u) {
                let img = egui::Image::from_texture(tex)
                    .fit_to_exact_size(Vec2::splat(size))
                    .rounding(Rounding::same(size * 0.5))
                    .sense(Sense::click());
                return ui
                    .add(img)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
            }
            self.worker.request_image(
                self.api(),
                u.to_string(),
                self.settings.cache_media_on_disk,
                ctx.clone(),
            );
        }
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
        ui.painter().circle_filled(rect.center(), size * 0.5, colors::INDIGO_SOFT);
        ui.painter().circle_stroke(
            rect.center(),
            size * 0.5,
            Stroke::new(1.0_f32, colors::INDIGO),
        );
        let initial = initials_source
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "N".to_string());
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            initial,
            egui::FontId::proportional(size * 0.42),
            colors::TEXT,
        );
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    fn draw_avatar(
        &mut self,
        ui: &mut egui::Ui,
        url: Option<&str>,
        initials_source: &str,
        size: f32,
        ctx: &egui::Context,
    ) {
        if let Some(u) = url {
            if let Some(tex) = self.textures.get(u) {
                let img = egui::Image::from_texture(tex)
                    .fit_to_exact_size(Vec2::splat(size))
                    .rounding(Rounding::same(size * 0.5));
                ui.add(img);
                return;
            }
            self.worker.request_image(
                self.api(),
                u.to_string(),
                self.settings.cache_media_on_disk,
                ctx.clone(),
            );
        }
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        ui.painter().circle_filled(rect.center(), size * 0.5, colors::INDIGO_SOFT);
        ui.painter().circle_stroke(
            rect.center(),
            size * 0.5,
            Stroke::new(1.0_f32, colors::INDIGO),
        );
        let initial = initials_source
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "N".to_string());
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            initial,
            egui::FontId::proportional(size * 0.42),
            colors::TEXT,
        );
    }

    fn draw_login(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(colors::BG))
            .show(ctx, |ui| {
                ui.with_layout(Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
                    egui::Frame::none()
                        .fill(colors::CARD)
                        .stroke(Stroke::new(1.0_f32, colors::BORDER))
                        .rounding(Rounding::same(16.0))
                        .inner_margin(Margin::same(28.0))
                        .show(ui, |ui| {
                            ui.set_max_width(420.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("NEBRON NATIVE")
                                        .size(11.0)
                                        .strong()
                                        .color(colors::CYAN),
                                );
                                ui.add_space(4.0);
                                ui.label(RichText::new("Welcome to Nebron").size(24.0).strong());
                                ui.label(
                                    RichText::new("Pure Rust GPU client · Instant SQLite cache")
                                        .size(12.5)
                                        .color(colors::MUTED),
                                );
                                ui.add_space(18.0);
                            });

                            if let Some(err) = &self.auth_error {
                                egui::Frame::none()
                                    .fill(Color32::from_rgba_premultiplied(248, 113, 113, 25))
                                    .stroke(Stroke::new(1.0_f32, colors::DANGER))
                                    .rounding(Rounding::same(8.0))
                                    .inner_margin(Margin::same(10.0))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(err).size(12.0).color(colors::DANGER));
                                    });
                                ui.add_space(10.0);
                            }

                            let btn = egui::Button::new(
                                RichText::new(if self.pkce.is_some() {
                                    "Open Browser Again"
                                } else {
                                    "Continue with Zenuxs (Default Browser)"
                                })
                                .strong()
                                .color(Color32::WHITE),
                            )
                            .fill(colors::INDIGO)
                            .min_size(Vec2::new(ui.available_width(), 40.0))
                            .rounding(Rounding::same(9.0));

                            if ui.add(btn).clicked() {
                                let pkce = create_browser_pkce_auth(&self.settings.server_url);
                                let _ = open::that(&pkce.browser_url);
                                self.pkce = Some(pkce);
                                self.auth_error = None;
                            }

                            ui.add_space(14.0);
                            ui.label(
                                RichText::new(
                                    "After signing in, paste the redirect URL or authorization code below:",
                                )
                                .size(11.5)
                                .color(colors::MUTED),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut self.code_input)
                                    .hint_text("nebron:///oauth/callback?code=... or code")
                                    .desired_width(f32::INFINITY),
                            );
                            ui.add_space(6.0);

                            let can_submit = !self.code_input.trim().is_empty() && !self.auth_busy;
                            let submit_btn = egui::Button::new(if self.auth_busy {
                                "Signing in…"
                            } else {
                                "Complete Sign In"
                            })
                            .min_size(Vec2::new(ui.available_width(), 34.0));

                            if ui.add_enabled(can_submit, submit_btn).clicked() {
                                if let Some(code) = extract_code_from_input(&self.code_input) {
                                    let verifier = self
                                        .pkce
                                        .as_ref()
                                        .map(|p| p.code_verifier.clone())
                                        .unwrap_or_default();
                                    self.auth_busy = true;
                                    self.auth_error = None;
                                    self.worker.exchange_oauth(
                                        self.api(),
                                        code,
                                        verifier,
                                        ctx.clone(),
                                    );
                                }
                            }

                            ui.add_space(8.0);
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Server:").size(11.0).color(colors::DIM));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.settings.server_url)
                                        .desired_width(220.0),
                                );
                                if ui.small_button("Explore").clicked() {
                                    // Preview native UI immediately with skeleton/offline mode
                                    self.session = Some(StoredSession {
                                        access_token: String::new(),
                                        refresh_token: None,
                                        server_url: self.settings.server_url.clone(),
                                        user: Some(UserProfile {
                                            user_id: "guest".to_string(),
                                            username: "preview".to_string(),
                                            display_name: Some("Guest Preview".to_string()),
                                            ..Default::default()
                                        }),
                                    });
                                }
                            });
                        });
                });
            });
    }

    fn open_user_profile(
        &mut self,
        username: String,
        user_id: String,
        display_name: Option<String>,
        avatar_url: Option<String>,
        ctx: &egui::Context,
    ) {
        self.route = Route::Profile;
        self.viewed_profile = Some(UserProfile {
            user_id: user_id.clone(),
            username: username.clone(),
            display_name,
            avatar_url,
            ..Default::default()
        });
        self.viewed_profile_posts.clear();
        self.viewed_profile_loading = true;
        if let Some(tok) = self
            .session
            .as_ref()
            .map(|s| s.access_token.clone())
            .filter(|t| !t.is_empty())
        {
            self.worker
                .load_user_profile(self.api(), tok, username, user_id, ctx.clone());
        }
    }

    fn show_toast(&mut self, msg: &str) {
        self.toast = Some((msg.to_string(), Instant::now()));
    }

    fn switch_home_tab(&mut self, idx: u8, ctx: &egui::Context) {
        if self.home_tab == idx {
            return;
        }
        self.home_tab = idx;
        self.focused_post_idx = None;
        if let Some(tok) = self
            .session
            .as_ref()
            .map(|s| s.access_token.clone())
            .filter(|t| !t.is_empty())
        {
            let mode = match idx {
                0 => FeedMode::ForYou,
                1 => FeedMode::Following,
                _ => FeedMode::FollowingTags,
            };
            self.feed_tab_loading = true;
            self.worker.load_feed_mode(self.api(), tok, mode, ctx.clone());
        }
    }

    fn draw_post_image(&mut self, ui: &mut egui::Ui, url: &str, max_w: f32, ctx: &egui::Context) -> bool {
        if let Some(tex) = self.textures.get(url) {
            let sz = tex.size_vec2();
            let mut clicked = false;
            if sz.x > 0.0 && sz.y > 0.0 {
                let scale = (max_w / sz.x).min(520.0 / sz.y).min(1.5);
                let draw_size = sz * scale;
                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    let resp = ui
                        .add(
                            egui::Image::from_texture(tex)
                                .fit_to_exact_size(draw_size)
                                .rounding(Rounding::same(10.0))
                                .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    clicked = resp.clicked();
                });
            }
            return clicked;
        }
        self.worker.request_image_sized(
            self.api(),
            url.to_string(),
            self.settings.cache_media_on_disk,
            640,
            ctx.clone(),
        );
        ui.add_space(10.0);
        crate::widgets::skeleton_rect(ui, Vec2::new(max_w, 240.0), 10.0, 0.2);
        false
    }

    fn draw_home(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let token_opt = self
            .session
            .as_ref()
            .map(|s| s.access_token.clone())
            .filter(|t| !t.is_empty());
        let my_user_id = self
            .session
            .as_ref()
            .and_then(|s| s.user.as_ref())
            .map(|u| u.user_id.clone())
            .unwrap_or_default();
        let base_url = self.settings.server_url.trim_end_matches('/').to_string();

        // Keyboard shortcuts on Home (matches web: j/k move, l like, c comment, s save, Esc clear)
        let modal_open = self.quick_switcher_open
            || self.active_story_group_idx.is_some()
            || self.lightbox_image_url.is_some()
            || self.comment_sheet_post_id.is_some();
        let typing = ctx.wants_keyboard_input();
        let current_len = match self.home_tab {
            0 => self.feed.len(),
            1 => self.feed_following.len(),
            _ => self.feed_following_tags.len(),
        };
        if !modal_open && !typing && current_len > 0 {
            if ctx.input(|i| i.key_pressed(egui::Key::J)) {
                let next = self
                    .focused_post_idx
                    .map(|p| (p + 1).min(current_len - 1))
                    .unwrap_or(0);
                self.focused_post_idx = Some(next);
            } else if ctx.input(|i| i.key_pressed(egui::Key::K)) {
                let next = self
                    .focused_post_idx
                    .map(|p| p.saturating_sub(1))
                    .unwrap_or(0);
                self.focused_post_idx = Some(next);
            } else if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.focused_post_idx = None;
            } else if let Some(fidx) = self.focused_post_idx {
                let target_post = match self.home_tab {
                    0 => self.feed.get(fidx).cloned(),
                    1 => self.feed_following.get(fidx).cloned(),
                    _ => self.feed_following_tags.get(fidx).cloned(),
                };
                if let Some(tp) = target_post {
                    if ctx.input(|i| i.key_pressed(egui::Key::L)) {
                        let next = !tp.liked;
                        for list in [
                            &mut self.feed,
                            &mut self.feed_following,
                            &mut self.feed_following_tags,
                        ] {
                            if let Some(p) = list.iter_mut().find(|x| x.id == tp.id) {
                                p.liked = next;
                                p.likes_count = if next {
                                    p.likes_count + 1
                                } else {
                                    p.likes_count.saturating_sub(1)
                                };
                            }
                        }
                        if let Some(tok) = &token_opt {
                            self.worker.toggle_like(self.api(), tok.clone(), tp.id, next);
                        }
                    } else if ctx.input(|i| i.key_pressed(egui::Key::S)) {
                        let next = !tp.saved;
                        for list in [
                            &mut self.feed,
                            &mut self.feed_following,
                            &mut self.feed_following_tags,
                        ] {
                            if let Some(p) = list.iter_mut().find(|x| x.id == tp.id) {
                                p.saved = next;
                            }
                        }
                        if let Some(tok) = &token_opt {
                            self.worker.toggle_save(self.api(), tok.clone(), tp.id, next);
                        }
                    } else if ctx.input(|i| i.key_pressed(egui::Key::C)) {
                        self.comment_sheet_post_id = Some(tp.id.clone());
                        if let Some(tok) = &token_opt {
                            self.comments_loading_post = Some(tp.id.clone());
                            self.worker.load_comments(
                                self.api(),
                                tok.clone(),
                                tp.id,
                                self.comment_sort.clone(),
                                ctx.clone(),
                            );
                        }
                    }
                }
            }
        }

        // Exact web two-column centered container (max-w-5xl ~ 1024px)
        let avail_w = ui.available_width();
        let show_right = avail_w >= 860.0;
        let right_w = if show_right { 300.0 } else { 0.0 };
        let gap = if show_right { 32.0 } else { 0.0 };
        let feed_w = (avail_w - right_w - gap).max(340.0).min(660.0);
        let total_w = feed_w + right_w + gap;
        let side_pad = ((avail_w - total_w) * 0.5).max(0.0);

        // Compact Top Sticky Header Bar (For you | Following | Following tags + Notification/Refresh)
        egui::Frame::none()
            .fill(colors::BG)
            .stroke(Stroke::NONE)
            .inner_margin(Margin::symmetric(side_pad, 0.0))
            .show(ui, |ui| {
                ui.set_width(total_w);
                ui.horizontal(|ui| {
                    ui.set_height(40.0);
                    let mut switch_to: Option<u8> = None;
                    for (idx, label) in [
                        (0u8, "For you"),
                        (1, "Following"),
                        (2, "Following tags"),
                    ] {
                        let active = self.home_tab == idx;
                        let resp = ui
                            .vertical(|ui| {
                                ui.add_space(6.0);
                                let lbl = ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(label)
                                                .size(14.0)
                                                .strong()
                                                .color(if active {
                                                    colors::TEXT
                                                } else {
                                                    colors::MUTED
                                                }),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if active {
                                    let r = lbl.rect;
                                    ui.painter().line_segment(
                                        [
                                            egui::pos2(r.left(), r.bottom() + 9.0),
                                            egui::pos2(r.right(), r.bottom() + 9.0),
                                        ],
                                        Stroke::new(2.0_f32, colors::ACCENT),
                                    );
                                }
                                lbl
                            })
                            .inner;
                        if resp.clicked() {
                            switch_to = Some(idx);
                        }
                        ui.add_space(20.0);
                    }
                    if let Some(idx) = switch_to {
                        self.switch_home_tab(idx, ctx);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let bell_resp = ui
                            .add(
                                egui::Button::new(RichText::new("🔔").size(14.0))
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE)
                                    .min_size(Vec2::splat(30.0)),
                            )
                            .on_hover_text("Mentions & Notifications")
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if bell_resp.clicked() {
                            self.route = Route::Mentions;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("↻").size(14.0).color(colors::MUTED),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE)
                                .min_size(Vec2::splat(28.0)),
                            )
                            .on_hover_text("Refresh feed")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.trigger_sync(ctx);
                            if let Some(tok) = &token_opt {
                                let mode = match self.home_tab {
                                    0 => FeedMode::ForYou,
                                    1 => FeedMode::Following,
                                    _ => FeedMode::FollowingTags,
                                };
                                self.worker.load_feed_mode(self.api(), tok.clone(), mode, ctx.clone());
                            }
                        }
                    });
                });
            });
        // Full-width hairline under tabs
        let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, 1.0), Sense::hover());
        ui.painter()
            .rect_filled(sep_rect, Rounding::ZERO, colors::BORDER);
        ui.add_space(18.0);

        // Two-column body centered inside the viewport
        egui::Frame::none()
            .fill(Color32::TRANSPARENT)
            .inner_margin(Margin::symmetric(side_pad, 0.0))
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    // ── Center Feed Column ──────────────────────────────────────────
                    ui.allocate_ui_with_layout(
                        Vec2::new(feed_w, 0.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.set_width(feed_w);

                            // 1. Stories Bar Card (Exact web design: Your story pinned left w/ + badge)
                            let me = self.session.as_ref().and_then(|s| s.user.clone());
                            let my_story_idx = self.story_groups.iter().position(|g| g.is_mine);
                            let other_groups: Vec<(usize, StoryGroup)> = self
                                .story_groups
                                .iter()
                                .enumerate()
                                .filter(|(_, g)| !g.is_mine)
                                .map(|(i, g)| (i, g.clone()))
                                .collect();

                            egui::Frame::none()
                                .fill(colors::CARD)
                                .stroke(Stroke::new(1.0_f32, colors::BORDER))
                                .rounding(Rounding::same(12.0))
                                .inner_margin(Margin::symmetric(14.0, 12.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    egui::ScrollArea::horizontal()
                                        .id_salt("stories_strip_scroll")
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                // Pinned "Your story" tile with white "+" badge
                                                let my_avatar: Option<String> = me
                                                    .as_ref()
                                                    .and_then(|u| u.avatar_url.clone())
                                                    .or_else(|| {
                                                        my_story_idx.and_then(|i| {
                                                            self.story_groups[i].avatar_url.clone()
                                                        })
                                                    });
                                                let my_has_unviewed = my_story_idx
                                                    .map(|i| self.story_groups[i].has_unviewed)
                                                    .unwrap_or(false);
                                                let my_clicked = ui
                                                    .vertical(|ui| {
                                                        ui.set_width(68.0);
                                                        ui.vertical_centered(|ui| {
                                                            let (outer, resp) = ui
                                                                .allocate_exact_size(
                                                                    Vec2::splat(60.0),
                                                                    Sense::click(),
                                                                );
                                                            let resp = resp.on_hover_cursor(
                                                                egui::CursorIcon::PointingHand,
                                                            );
                                                            ui.painter().circle_stroke(
                                                                outer.center(),
                                                                28.5,
                                                                Stroke::new(
                                                                    2.0_f32,
                                                                    if my_has_unviewed {
                                                                        colors::ROSE
                                                                    } else {
                                                                        colors::BORDER
                                                                    },
                                                                ),
                                                            );
                                                            if let Some(u) = my_avatar.as_deref() {
                                                                if let Some(tex) = self.textures.get(u) {
                                                                    let img_rect =
                                                                        egui::Rect::from_center_size(
                                                                            outer.center(),
                                                                            Vec2::splat(52.0),
                                                                        );
                                                                    ui.put(
                                                                        img_rect,
                                                                        egui::Image::from_texture(tex)
                                                                            .fit_to_exact_size(Vec2::splat(52.0))
                                                                            .rounding(Rounding::same(26.0))
                                                                            .sense(Sense::hover()),
                                                                    );
                                                                } else {
                                                                    self.worker.request_image(
                                                                        self.api(),
                                                                        u.to_string(),
                                                                        self.settings.cache_media_on_disk,
                                                                        ctx.clone(),
                                                                    );
                                                                    ui.painter().circle_filled(
                                                                        outer.center(),
                                                                        25.0,
                                                                        colors::SURFACE,
                                                                    );
                                                                }
                                                            } else {
                                                                ui.painter().circle_filled(
                                                                    outer.center(),
                                                                    25.0,
                                                                    colors::SURFACE,
                                                                );
                                                            }
                                                            // Bottom-right white "+" badge
                                                            let badge_center = egui::pos2(
                                                                outer.right() - 10.0,
                                                                outer.bottom() - 10.0,
                                                            );
                                                            ui.painter().circle_filled(
                                                                badge_center,
                                                                10.0,
                                                                colors::BG,
                                                            );
                                                            ui.painter().circle_filled(
                                                                badge_center,
                                                                8.5,
                                                                Color32::WHITE,
                                                            );
                                                            ui.painter().text(
                                                                badge_center,
                                                                egui::Align2::CENTER_CENTER,
                                                                "+",
                                                                egui::FontId::proportional(13.0),
                                                                Color32::BLACK,
                                                            );
                                                            ui.label(
                                                                RichText::new("Your story")
                                                                    .size(11.5)
                                                                    .color(colors::TEXT_SECONDARY),
                                                            );
                                                            resp.clicked()
                                                        })
                                                        .inner
                                                    })
                                                    .inner;
                                                if my_clicked {
                                                    if let Some(i) = my_story_idx {
                                                        self.active_story_group_idx = Some(i);
                                                        self.active_story_slide_idx = 0;
                                                        self.story_slide_started = Instant::now();
                                                    } else {
                                                        let _ = open::that(format!("{}/", base_url));
                                                    }
                                                }
                                                ui.add_space(10.0);

                                                if other_groups.is_empty() {
                                                    ui.label(
                                                        RichText::new("Share a story or follow people to see their updates here.")
                                                            .size(12.5)
                                                            .color(colors::MUTED),
                                                    );
                                                } else {
                                                    for (orig_idx, g) in other_groups {
                                                        let ring_col = if g.has_unviewed {
                                                            colors::ROSE
                                                        } else {
                                                            colors::BORDER
                                                        };
                                                        let clicked = ui
                                                            .vertical(|ui| {
                                                                ui.set_width(68.0);
                                                                ui.vertical_centered(|ui| {
                                                                    let (outer, resp) = ui
                                                                        .allocate_exact_size(
                                                                            Vec2::splat(60.0),
                                                                            Sense::click(),
                                                                        );
                                                                    let resp = resp.on_hover_cursor(
                                                                        egui::CursorIcon::PointingHand,
                                                                    );
                                                                    ui.painter().circle_stroke(
                                                                        outer.center(),
                                                                        28.5,
                                                                        Stroke::new(2.2_f32, ring_col),
                                                                    );
                                                                    if let Some(u) = g.avatar_url.as_deref() {
                                                                        if let Some(tex) = self.textures.get(u) {
                                                                            let img_rect =
                                                                                egui::Rect::from_center_size(
                                                                                    outer.center(),
                                                                                    Vec2::splat(52.0),
                                                                                );
                                                                            ui.put(
                                                                                img_rect,
                                                                                egui::Image::from_texture(tex)
                                                                                    .fit_to_exact_size(Vec2::splat(52.0))
                                                                                    .rounding(Rounding::same(26.0))
                                                                                    .sense(Sense::hover()),
                                                                            );
                                                                        } else {
                                                                            self.worker.request_image(
                                                                                self.api(),
                                                                                u.to_string(),
                                                                                self.settings.cache_media_on_disk,
                                                                                ctx.clone(),
                                                                            );
                                                                            ui.painter().circle_filled(
                                                                                outer.center(),
                                                                                25.0,
                                                                                colors::SURFACE,
                                                                            );
                                                                        }
                                                                    }
                                                                    let lbl = g.label();
                                                                    let short: String =
                                                                        lbl.chars().take(12).collect();
                                                                    ui.label(
                                                                        RichText::new(short)
                                                                            .size(11.5)
                                                                            .color(colors::TEXT_SECONDARY),
                                                                    );
                                                                    resp.clicked()
                                                                })
                                                                .inner
                                                            })
                                                            .inner;
                                                        if clicked {
                                                            self.active_story_group_idx = Some(orig_idx);
                                                            self.active_story_slide_idx = 0;
                                                            self.story_slide_started = Instant::now();
                                                        }
                                                        ui.add_space(10.0);
                                                    }
                                                }
                                            });
                                        });
                                });
                            ui.add_space(16.0);

                            // 2. Post Composer Card (Exact web design: avatar + borderless input + Add image + 0/500 + Post)
                            egui::Frame::none()
                                .fill(colors::CARD)
                                .stroke(Stroke::new(1.0_f32, colors::BORDER))
                                .rounding(Rounding::same(12.0))
                                .inner_margin(Margin::same(16.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal_top(|ui| {
                                        if let Some(u) =
                                            self.session.as_ref().and_then(|s| s.user.clone())
                                        {
                                            self.draw_avatar(
                                                ui,
                                                u.avatar_url.as_deref(),
                                                &u.label(),
                                                38.0,
                                                ctx,
                                            );
                                        }
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::TextEdit::multiline(&mut self.composer_text)
                                                .hint_text(
                                                    RichText::new("What's happening?")
                                                        .size(15.0)
                                                        .color(colors::MUTED),
                                                )
                                                .desired_rows(2)
                                                .desired_width(f32::INFINITY)
                                                .frame(false),
                                        );
                                    });
                                    ui.add_space(10.0);
                                    ui.horizontal(|ui| {
                                        ui.add_space(46.0);
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Add image")
                                                        .size(12.5)
                                                        .color(colors::MUTED),
                                                )
                                                .fill(Color32::TRANSPARENT)
                                                .stroke(Stroke::NONE),
                                            )
                                            .on_hover_text("Attach image on web composer")
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            self.show_toast("Image upload coming next — or use web composer");
                                        }
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                let can_post =
                                                    !self.composer_text.trim().is_empty()
                                                        && self.composer_text.len() <= 500
                                                        && token_opt.is_some();
                                                let btn = egui::Button::new(
                                                    RichText::new("Post")
                                                        .size(12.5)
                                                        .strong()
                                                        .color(if can_post {
                                                            Color32::BLACK
                                                        } else {
                                                            colors::MUTED
                                                        }),
                                                )
                                                .fill(if can_post {
                                                    Color32::WHITE
                                                } else {
                                                    colors::SURFACE
                                                })
                                                .stroke(Stroke::new(1.0_f32, colors::BORDER))
                                                .min_size(Vec2::new(72.0, 32.0))
                                                .rounding(Rounding::same(8.0));
                                                if ui
                                                    .add_enabled(can_post, btn)
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .clicked()
                                                {
                                                    if let Some(tok) = token_opt.clone() {
                                                        let content =
                                                            self.composer_text.trim().to_string();
                                                        self.composer_text.clear();
                                                        self.sync_label = "Publishing…".to_string();
                                                        self.worker.create_post(
                                                            self.api(),
                                                            tok,
                                                            content,
                                                            ctx.clone(),
                                                        );
                                                    }
                                                }
                                                ui.add_space(6.0);
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} / 500",
                                                        self.composer_text.len()
                                                    ))
                                                    .size(12.0)
                                                    .color(if self.composer_text.len() > 500 {
                                                        colors::DANGER
                                                    } else {
                                                        colors::DIM
                                                    }),
                                                );
                                            },
                                        );
                                    });
                                });
                            ui.add_space(16.0);

                            // 3. Cold-Start Dismissible Banner (exact web copy)
                            if self.home_tab == 0
                                && self.cold_start_banner
                                && !self.cold_start_dismissed
                            {
                                egui::Frame::none()
                                    .fill(colors::CARD)
                                    .stroke(Stroke::new(1.0_f32, colors::BORDER))
                                    .rounding(Rounding::same(12.0))
                                    .inner_margin(Margin::symmetric(16.0, 12.0))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("Welcome! Here's what's popular. Like a few posts to see personalized recommendations.")
                                                    .size(13.0)
                                                    .color(colors::TEXT_SECONDARY),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new("×")
                                                                    .size(16.0)
                                                                    .color(colors::MUTED),
                                                            )
                                                            .fill(Color32::TRANSPARENT)
                                                            .stroke(Stroke::NONE),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        self.cold_start_dismissed = true;
                                                    }
                                                },
                                            );
                                        });
                                    });
                                ui.add_space(16.0);
                            }

                            // 4. Feed List
                            let is_loading = match self.home_tab {
                                0 => self.feed_loading && self.feed.is_empty(),
                                _ => {
                                    self.feed_tab_loading
                                        && match self.home_tab {
                                            1 => self.feed_following.is_empty(),
                                            _ => self.feed_following_tags.is_empty(),
                                        }
                                }
                            };
                            if is_loading {
                                draw_feed_skeleton(ui, 4);
                                return;
                            }

                            let posts = match self.home_tab {
                                0 => self.feed.clone(),
                                1 => self.feed_following.clone(),
                                _ => self.feed_following_tags.clone(),
                            };

                            if posts.is_empty() {
                                egui::Frame::none()
                                    .fill(colors::CARD)
                                    .stroke(Stroke::new(1.0_f32, colors::BORDER))
                                    .rounding(Rounding::same(12.0))
                                    .inner_margin(Margin::same(32.0))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.vertical_centered(|ui| {
                                            let title = if self.home_tab == 0 {
                                                "No posts yet"
                                            } else {
                                                "No posts yet from people you follow"
                                            };
                                            let sub = if self.home_tab == 0 {
                                                "Sign in with Zenuxs to sync your live feed into SQLite."
                                            } else {
                                                "When people you follow post updates or thoughts, they will appear here in your feed."
                                            };
                                            ui.label(RichText::new(title).size(16.0).strong());
                                            ui.add_space(4.0);
                                            ui.label(
                                                RichText::new(sub)
                                                    .size(13.0)
                                                    .color(colors::MUTED),
                                            );
                                        });
                                    });
                                return;
                            }

                            for (post_idx, post) in posts.iter().enumerate() {
                                let is_focused = self.focused_post_idx == Some(post_idx);
                                let card_stroke = if is_focused {
                                    Stroke::new(1.5_f32, colors::ACCENT)
                                } else {
                                    Stroke::new(1.0_f32, colors::BORDER)
                                };
                                let author = post.display_author();
                                let is_author = post
                                    .author
                                    .as_ref()
                                    .map(|a| !a.id.is_empty() && a.id == my_user_id)
                                    .unwrap_or(false);
                                let is_verified = post
                                    .author
                                    .as_ref()
                                    .map(|a| a.is_verified)
                                    .unwrap_or(false);
                                let content_path = if post.is_reel() {
                                    format!("/reels/{}", post.id)
                                } else {
                                    format!("/posts/{}", post.id)
                                };

                                egui::Frame::none()
                                    .fill(colors::CARD)
                                    .stroke(card_stroke)
                                    .rounding(Rounding::same(12.0))
                                    .inner_margin(Margin::same(16.0))
                                    .show(ui, |ui| {
                                        let inner_w = (feed_w - 34.0).max(240.0);
                                        ui.set_width(inner_w);

                                        // Optional recommendation reason label + dismiss X
                                        if let Some(reason) = post.display_reason() {
                                            if !self.dismissed_reason_ids.contains(&post.id) {
                                                ui.horizontal(|ui| {
                                                    ui.add_space(48.0);
                                                    ui.label(
                                                        RichText::new(reason)
                                                            .size(11.5)
                                                            .color(colors::MUTED),
                                                    );
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new("×")
                                                                    .size(13.0)
                                                                    .color(colors::DIM),
                                                            )
                                                            .fill(Color32::TRANSPARENT)
                                                            .stroke(Stroke::NONE)
                                                            .min_size(Vec2::splat(16.0)),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        self.dismissed_reason_ids
                                                            .insert(post.id.clone());
                                                    }
                                                });
                                                ui.add_space(4.0);
                                            }
                                        }

                                        // Post header row: Avatar + Name + Verified + @handle · time + ••• menu
                                        ui.horizontal(|ui| {
                                            let pfp_clicked = self.draw_avatar_clickable(
                                                ui,
                                                post.avatar_url(),
                                                &author,
                                                40.0,
                                                ctx,
                                            );
                                            ui.add_space(2.0);
                                            ui.horizontal(|ui| {
                                                let author_resp = ui
                                                    .add(
                                                        egui::Label::new(
                                                            RichText::new(&author)
                                                                .strong()
                                                                .size(14.0),
                                                        )
                                                        .sense(Sense::click()),
                                                    )
                                                    .on_hover_cursor(
                                                        egui::CursorIcon::PointingHand,
                                                    );
                                                if is_verified {
                                                    ui.label(
                                                        RichText::new("✓")
                                                            .size(11.5)
                                                            .strong()
                                                            .color(colors::CYAN),
                                                    );
                                                }
                                                let handle = post.display_handle();
                                                let handle_clicked = if !handle.is_empty() {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&handle)
                                                                .size(12.5)
                                                                .color(colors::MUTED),
                                                        )
                                                        .sense(Sense::click()),
                                                    )
                                                    .on_hover_cursor(
                                                        egui::CursorIcon::PointingHand,
                                                    )
                                                    .clicked()
                                                } else {
                                                    false
                                                };
                                                if pfp_clicked
                                                    || author_resp.clicked()
                                                    || handle_clicked
                                                {
                                                    let uname = post
                                                        .author
                                                        .as_ref()
                                                        .map(|a| a.username.clone())
                                                        .or_else(|| post.author_username.clone())
                                                        .unwrap_or_default();
                                                    let uid = post
                                                        .author
                                                        .as_ref()
                                                        .map(|a| a.id.clone())
                                                        .unwrap_or_default();
                                                    let av =
                                                        post.avatar_url().map(|s| s.to_string());
                                                    self.open_user_profile(
                                                        uname,
                                                        uid,
                                                        Some(author.clone()),
                                                        av,
                                                        ctx,
                                                    );
                                                }
                                                let rel =
                                                    format_relative_time(post.created_at.as_deref());
                                                if !rel.is_empty() {
                                                    ui.label(
                                                        RichText::new(format!("· {}", rel))
                                                            .size(12.5)
                                                            .color(colors::DIM),
                                                    );
                                                }
                                            });
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.menu_button(
                                                        RichText::new("•••")
                                                            .size(13.0)
                                                            .color(colors::MUTED),
                                                        |ui| {
                                                            if ui.button("Copy link").clicked() {
                                                                ui.output_mut(|o| {
                                                                    o.copied_text = format!(
                                                                        "{}{}",
                                                                        base_url, content_path
                                                                    );
                                                                });
                                                                self.show_toast("Link copied");
                                                                ui.close_menu();
                                                            }
                                                            if ui.button("Open on web").clicked() {
                                                                let _ = open::that(format!(
                                                                    "{}{}",
                                                                    base_url, content_path
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            if is_author {
                                                                ui.separator();
                                                                if ui
                                                                    .button(
                                                                        RichText::new("Delete post")
                                                                            .color(colors::DANGER),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    if let Some(tok) = &token_opt {
                                                                        self.worker.delete_post(
                                                                            self.api(),
                                                                            tok.clone(),
                                                                            post.id.clone(),
                                                                            ctx.clone(),
                                                                        );
                                                                    }
                                                                    ui.close_menu();
                                                                }
                                                            }
                                                        },
                                                    );
                                                },
                                            );
                                        });

                                        // Body text
                                        if !post.content.trim().is_empty() {
                                            ui.add_space(6.0);
                                            ui.label(
                                                RichText::new(&post.content)
                                                    .size(14.0)
                                                    .color(colors::TEXT),
                                            );
                                        }

                                        // Media: Image (opens Lightbox) or Reel card w/ badge + play button
                                        if let Some(img_url) = post.primary_image() {
                                            let u = img_url.to_string();
                                            let img_clicked =
                                                self.draw_post_image(ui, &u, inner_w, ctx);
                                            if img_clicked {
                                                if post.is_reel() {
                                                    let _ = open::that(format!(
                                                        "{}{}",
                                                        base_url, content_path
                                                    ));
                                                } else {
                                                    self.lightbox_image_url = Some(u);
                                                }
                                            }
                                            if post.is_reel() {
                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    let dur_lbl = post
                                                        .duration
                                                        .map(|d| format!("Reel · {}s", d.round() as u64))
                                                        .unwrap_or_else(|| "Reel".to_string());
                                                    egui::Frame::none()
                                                        .fill(colors::SURFACE)
                                                        .stroke(Stroke::new(1.0_f32, colors::BORDER))
                                                        .rounding(Rounding::same(6.0))
                                                        .inner_margin(Margin::symmetric(8.0, 3.0))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                RichText::new(dur_lbl)
                                                                    .size(11.0)
                                                                    .strong()
                                                                    .color(colors::TEXT_SECONDARY),
                                                            );
                                                        });
                                                    if ui
                                                        .small_button(
                                                            RichText::new("▶ Watch Reel")
                                                                .color(colors::TEXT),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        let _ = open::that(format!(
                                                            "{}{}",
                                                            base_url, content_path
                                                        ));
                                                    }
                                                });
                                            }
                                        } else if post.is_reel() {
                                            ui.add_space(8.0);
                                            if ui
                                                .button("▶ Open Reel")
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                let _ = open::that(format!(
                                                    "{}{}",
                                                    base_url, content_path
                                                ));
                                            }
                                        }

                                        // Bottom Action Row (exact web order: Heart, Comment, Share ... Bookmark)
                                        ui.add_space(10.0);
                                        ui.horizontal(|ui| {
                                            let like_label = if post.liked {
                                                format!("♥  {}", post.likes_count)
                                            } else {
                                                format!("♡  {}", post.likes_count)
                                            };
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(like_label)
                                                            .size(12.5)
                                                            .color(if post.liked {
                                                                colors::ROSE
                                                            } else {
                                                                colors::MUTED
                                                            }),
                                                    )
                                                    .fill(Color32::TRANSPARENT)
                                                    .stroke(Stroke::NONE)
                                                    .min_size(Vec2::new(40.0, 26.0)),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                let next = !post.liked;
                                                for list in [
                                                    &mut self.feed,
                                                    &mut self.feed_following,
                                                    &mut self.feed_following_tags,
                                                ] {
                                                    if let Some(p) =
                                                        list.iter_mut().find(|x| x.id == post.id)
                                                    {
                                                        p.liked = next;
                                                        p.likes_count = if next {
                                                            p.likes_count + 1
                                                        } else {
                                                            p.likes_count.saturating_sub(1)
                                                        };
                                                    }
                                                }
                                                if let Some(tok) = &token_opt {
                                                    self.worker.toggle_like(
                                                        self.api(),
                                                        tok.clone(),
                                                        post.id.clone(),
                                                        next,
                                                    );
                                                }
                                            }

                                            ui.add_space(10.0);
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(format!(
                                                            "💬  {}",
                                                            post.comments_count
                                                        ))
                                                        .size(12.5)
                                                        .color(colors::MUTED),
                                                    )
                                                    .fill(Color32::TRANSPARENT)
                                                    .stroke(Stroke::NONE)
                                                    .min_size(Vec2::new(40.0, 26.0)),
                                                )
                                                .on_hover_text("Comments")
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                self.comment_sheet_post_id = Some(post.id.clone());
                                                if let Some(tok) = &token_opt {
                                                    self.comments_loading_post =
                                                        Some(post.id.clone());
                                                    self.worker.load_comments(
                                                        self.api(),
                                                        tok.clone(),
                                                        post.id.clone(),
                                                        self.comment_sort.clone(),
                                                        ctx.clone(),
                                                    );
                                                }
                                            }

                                            ui.add_space(10.0);
                                            let share_lbl = if post.shares_count > 0 {
                                                format!("↗  {}", post.shares_count)
                                            } else {
                                                "↗  Share".to_string()
                                            };
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(share_lbl)
                                                            .size(12.5)
                                                            .color(colors::MUTED),
                                                    )
                                                    .fill(Color32::TRANSPARENT)
                                                    .stroke(Stroke::NONE)
                                                    .min_size(Vec2::new(48.0, 26.0)),
                                                )
                                                .on_hover_text("Share post")
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                let title = if post.is_reel() {
                                                    "Share Reel".to_string()
                                                } else {
                                                    "Share Post".to_string()
                                                };
                                                let url = format!("{}{}", base_url, content_path);
                                                self.share_modal = Some((title, url));
                                                self.share_note.clear();
                                                self.share_search.clear();
                                                self.share_sent_ids.clear();
                                            }

                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    let save_lbl = if post.saved {
                                                        "★"
                                                    } else {
                                                        "☆"
                                                    };
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new(save_lbl)
                                                                    .size(15.0)
                                                                    .color(if post.saved {
                                                                        colors::AMBER
                                                                    } else {
                                                                        colors::MUTED
                                                                    }),
                                                            )
                                                            .fill(Color32::TRANSPARENT)
                                                            .stroke(Stroke::NONE)
                                                            .min_size(Vec2::splat(28.0)),
                                                        )
                                                        .on_hover_text(if post.saved {
                                                            "Remove from Saved"
                                                        } else {
                                                            "Save post"
                                                        })
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        let next = !post.saved;
                                                        for list in [
                                                            &mut self.feed,
                                                            &mut self.feed_following,
                                                            &mut self.feed_following_tags,
                                                        ] {
                                                            if let Some(p) = list
                                                                .iter_mut()
                                                                .find(|x| x.id == post.id)
                                                            {
                                                                p.saved = next;
                                                            }
                                                        }
                                                        if let Some(tok) = &token_opt {
                                                            self.worker.toggle_save(
                                                                self.api(),
                                                                tok.clone(),
                                                                post.id.clone(),
                                                                next,
                                                            );
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                    });
                                ui.add_space(16.0);
                            }
                        },
                    );

                    // ── Right Sidebar (Suggested for you + Keyboard shortcuts) ─────
                    if show_right {
                        ui.add_space(gap);
                        ui.allocate_ui_with_layout(
                            Vec2::new(right_w, 0.0),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_width(right_w);
                                egui::Frame::none()
                                    .fill(colors::CARD)
                                    .stroke(Stroke::new(1.0_f32, colors::BORDER))
                                    .rounding(Rounding::same(12.0))
                                    .inner_margin(Margin::same(16.0))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("Suggested for you")
                                                    .strong()
                                                    .size(14.0),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if ui
                                                        .add(
                                                            egui::Label::new(
                                                                RichText::new("See all")
                                                                    .size(12.0)
                                                                    .color(colors::MUTED),
                                                            )
                                                            .sense(Sense::click()),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        self.route = Route::Explore;
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(10.0);
                                        let list = self.suggestions.clone();
                                        if list.is_empty() {
                                            draw_list_skeleton(ui, 3);
                                        } else {
                                            for (si, s) in list.iter().take(5).enumerate() {
                                                if si > 0 {
                                                    ui.add_space(4.0);
                                                    let (sr, _) = ui.allocate_exact_size(
                                                        Vec2::new(ui.available_width(), 1.0),
                                                        Sense::hover(),
                                                    );
                                                    ui.painter().rect_filled(
                                                        sr,
                                                        Rounding::ZERO,
                                                        colors::BORDER_SUBTLE,
                                                    );
                                                    ui.add_space(6.0);
                                                }
                                                ui.horizontal(|ui| {
                                                    let lbl = s.label();
                                                    let pfp_clicked = self.draw_avatar_clickable(
                                                        ui,
                                                        s.avatar_url.as_deref(),
                                                        &lbl,
                                                        36.0,
                                                        ctx,
                                                    );
                                                    let name_clicked = ui
                                                        .vertical(|ui| {
                                                            let n = ui
                                                                .add(
                                                                    egui::Label::new(
                                                                        RichText::new(&lbl)
                                                                            .strong()
                                                                            .size(12.5),
                                                                    )
                                                                    .sense(Sense::click()),
                                                                )
                                                                .on_hover_cursor(
                                                                    egui::CursorIcon::PointingHand,
                                                                );
                                                            let u = if !s.username.is_empty() {
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(format!(
                                                                            "@{}",
                                                                            s.username
                                                                        ))
                                                                        .size(11.0)
                                                                        .color(colors::MUTED),
                                                                    )
                                                                    .sense(Sense::click()),
                                                                )
                                                                .on_hover_cursor(
                                                                    egui::CursorIcon::PointingHand,
                                                                )
                                                                .clicked()
                                                            } else {
                                                                false
                                                            };
                                                            if let Some(rsn) = s.format_reason() {
                                                                ui.label(
                                                                    RichText::new(rsn)
                                                                        .size(10.5)
                                                                        .color(colors::DIM),
                                                                );
                                                            }
                                                            n.clicked() || u
                                                        })
                                                        .inner;
                                                    if pfp_clicked || name_clicked {
                                                        self.open_user_profile(
                                                            s.username.clone(),
                                                            s.user_id.clone(),
                                                            Some(lbl),
                                                            s.avatar_url.clone(),
                                                            ctx,
                                                        );
                                                    }
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            let f_btn = egui::Button::new(
                                                                RichText::new(if s.following {
                                                                    "Following"
                                                                } else {
                                                                    "+ Follow"
                                                                })
                                                                .size(11.5)
                                                                .strong()
                                                                .color(if s.following {
                                                                    colors::TEXT
                                                                } else {
                                                                    Color32::BLACK
                                                                }),
                                                            )
                                                            .fill(if s.following {
                                                                colors::SURFACE
                                                            } else {
                                                                Color32::WHITE
                                                            })
                                                            .min_size(Vec2::new(72.0, 28.0))
                                                            .rounding(Rounding::same(8.0));
                                                            if ui
                                                                .add(f_btn)
                                                                .on_hover_cursor(
                                                                    egui::CursorIcon::PointingHand,
                                                                )
                                                                .clicked()
                                                            {
                                                                let next = !s.following;
                                                                if let Some(item) = self
                                                                    .suggestions
                                                                    .iter_mut()
                                                                    .find(|x| {
                                                                        x.user_id == s.user_id
                                                                    })
                                                                {
                                                                    item.following = next;
                                                                }
                                                                if let Some(tok) = &token_opt {
                                                                    self.worker.toggle_follow(
                                                                        self.api(),
                                                                        tok.clone(),
                                                                        s.user_id.clone(),
                                                                        next,
                                                                    );
                                                                }
                                                            }
                                                        },
                                                    );
                                                });
                                                ui.add_space(4.0);
                                            }
                                        }
                                    });

                                ui.add_space(16.0);
                                // Exact web Keyboard shortcuts card with real kbd chips
                                let (sr, _) = ui.allocate_exact_size(
                                    Vec2::new(right_w, 1.0),
                                    Sense::hover(),
                                );
                                ui.painter()
                                    .rect_filled(sr, Rounding::ZERO, colors::BORDER);
                                ui.add_space(12.0);
                                ui.label(
                                    RichText::new("Keyboard shortcuts")
                                        .size(12.0)
                                        .strong()
                                        .color(colors::TEXT),
                                );
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    for (key, desc) in [
                                        ("j / k", "move"),
                                        ("l", "like"),
                                        ("c", "comment"),
                                        ("s", "save"),
                                    ] {
                                        egui::Frame::none()
                                            .fill(colors::CARD)
                                            .stroke(Stroke::new(1.0_f32, colors::BORDER))
                                            .rounding(Rounding::same(5.0))
                                            .inner_margin(Margin::symmetric(6.0, 2.0))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(key)
                                                        .size(11.0)
                                                        .color(colors::TEXT),
                                                );
                                            });
                                        ui.label(
                                            RichText::new(desc)
                                                .size(11.5)
                                                .color(colors::MUTED),
                                        );
                                        ui.add_space(6.0);
                                    }
                                });
                            },
                        );
                    }
                });
            });
    }

    fn draw_spaces(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let token_opt = self
            .session
            .as_ref()
            .map(|s| s.access_token.clone())
            .filter(|t| !t.is_empty());
        let my_id = self
            .session
            .as_ref()
            .and_then(|s| s.user.as_ref())
            .map(|u| u.user_id.clone())
            .unwrap_or_default();

        if self.spaces_loading && self.spaces.is_empty() {
            ui.label(RichText::new("Spaces").size(20.0).strong());
            ui.add_space(6.0);
            draw_list_skeleton(ui, 6);
            return;
        }
        if self.spaces.is_empty() {
            ui.label(RichText::new("Spaces").size(20.0).strong());
            ui.label(RichText::new("No spaces loaded yet.").color(colors::MUTED));
            return;
        }

        let space = self
            .selected_space_id
            .as_ref()
            .and_then(|sid| self.spaces.iter().find(|s| s.id == *sid))
            .cloned()
            .unwrap_or_else(|| self.spaces[0].clone());
        let space_id = space.id.clone();

        // Ensure channels & members are hydrated from cache/network
        if !self.channels_by_space.contains_key(&space_id) {
            let cached = self.cache.get_channels(&space_id);
            if !cached.is_empty() {
                self.channels_by_space.insert(space_id.clone(), cached);
            }
            if let Some(tok) = &token_opt {
                self.worker
                    .load_channels(self.api(), tok.clone(), space_id.clone(), ctx.clone());
            }
        }
        if !self.members_by_space.contains_key(&space_id) {
            let cached_m = self.cache.get_members(&space_id);
            if !cached_m.is_empty() {
                self.members_by_space.insert(space_id.clone(), cached_m);
            }
        }

        let channels = self
            .channels_by_space
            .get(&space_id)
            .cloned()
            .unwrap_or_default();
        let active_ch = self
            .selected_channel_id
            .as_ref()
            .and_then(|cid| channels.iter().find(|c| c.id == *cid))
            .cloned()
            .or_else(|| channels.iter().find(|c| c.kind != "voice").cloned())
            .or_else(|| channels.first().cloned());

        let active_conv_id = active_ch
            .as_ref()
            .and_then(|c| c.conversation_id.clone())
            .filter(|s| !s.is_empty());

        // Live 3s poll for active channel messages
        if let (Some(conv_id), Some(tok)) = (active_conv_id.clone(), token_opt.clone()) {
            if self.last_space_poll.elapsed() > Duration::from_secs(3) {
                self.last_space_poll = Instant::now();
                self.worker
                    .load_messages(self.api(), tok, conv_id, ctx.clone());
            }
        }

        ui.horizontal(|ui| {
            ui.label(RichText::new(&space.name).size(19.0).strong());
            ui.label(
                RichText::new(format!("{} members", space.member_count))
                    .size(11.5)
                    .color(colors::MUTED),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("↻ Sync").clicked() {
                    if let Some(tok) = &token_opt {
                        self.worker.load_channels(
                            self.api(),
                            tok.clone(),
                            space_id.clone(),
                            ctx.clone(),
                        );
                        if let Some(conv_id) = &active_conv_id {
                            self.worker.load_messages(
                                self.api(),
                                tok.clone(),
                                conv_id.clone(),
                                ctx.clone(),
                            );
                        }
                    }
                }
            });
        });
        ui.add_space(6.0);

        let avail_w = ui.available_width();
        let ch_w = 190.0_f32.min(avail_w * 0.25);
        let mem_w = 185.0_f32.min(avail_w * 0.23);
        let chat_w = (avail_w - ch_w - mem_w - 24.0).max(240.0);

        ui.horizontal_top(|ui| {
            // Pane 1: Channels
            ui.allocate_ui(Vec2::new(ch_w, 580.0), |ui| {
                egui::Frame::none()
                    .fill(colors::CARD)
                    .stroke(Stroke::new(1.0_f32, colors::BORDER_SUBTLE))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("TEXT CHANNELS")
                                .size(10.0)
                                .strong()
                                .color(colors::MUTED),
                        );
                        ui.add_space(3.0);
                        if channels.is_empty() {
                            draw_list_skeleton(ui, 4);
                        } else {
                            for ch in channels.iter().filter(|c| c.kind != "voice") {
                                let selected = active_ch
                                    .as_ref()
                                    .map(|a| a.id == ch.id)
                                    .unwrap_or(false);
                                if ui
                                    .selectable_label(selected, format!("#  {}", ch.name))
                                    .clicked()
                                {
                                    self.selected_channel_id = Some(ch.id.clone());
                                    if let Some(conv_id) = ch.conversation_id.clone() {
                                        if !self.messages_by_conv.contains_key(&conv_id) {
                                            let cached = self.cache.get_messages(&conv_id);
                                            if !cached.is_empty() {
                                                self.messages_by_conv
                                                    .insert(conv_id.clone(), cached);
                                            }
                                        }
                                        if let Some(tok) = &token_opt {
                                            self.last_space_poll = Instant::now();
                                            self.worker.load_messages(
                                                self.api(),
                                                tok.clone(),
                                                conv_id,
                                                ctx.clone(),
                                            );
                                        }
                                    }
                                }
                            }
                            let voice_chs: Vec<&ChannelItem> =
                                channels.iter().filter(|c| c.kind == "voice").collect();
                            if !voice_chs.is_empty() {
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new("VOICE CHANNELS")
                                        .size(10.0)
                                        .strong()
                                        .color(colors::MUTED),
                                );
                                ui.add_space(3.0);
                                for vc in voice_chs {
                                    ui.label(
                                        RichText::new(format!("🔊  {}", vc.name))
                                            .size(12.5)
                                            .color(colors::MUTED),
                                    );
                                }
                            }
                        }
                    });
            });

            ui.add_space(8.0);

            // Pane 2: Active Channel Chat
            ui.allocate_ui(Vec2::new(chat_w, 580.0), |ui| {
                egui::Frame::none()
                    .fill(colors::CARD)
                    .stroke(Stroke::new(1.0_f32, colors::BORDER))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(Margin::same(12.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let ch_title = active_ch
                            .as_ref()
                            .map(|c| format!("# {}", c.name))
                            .unwrap_or_else(|| "Select a channel".to_string());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&ch_title).strong().size(14.0));
                            if let Some(topic) = active_ch.as_ref().and_then(|c| c.topic.as_deref())
                            {
                                if !topic.trim().is_empty() {
                                    ui.label(
                                        RichText::new(format!("· {}", topic))
                                            .size(11.0)
                                            .color(colors::MUTED),
                                    );
                                }
                            }
                        });
                        ui.separator();

                        let Some(conv_id) = active_conv_id.clone() else {
                            ui.add_space(20.0);
                            ui.label(
                                RichText::new("Select a text channel to view messages.")
                                    .color(colors::MUTED),
                            );
                            return;
                        };

                        egui::ScrollArea::vertical()
                            .id_salt(("space_msg_scroll", &conv_id))
                            .max_height(430.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                let msgs = self
                                    .messages_by_conv
                                    .get(&conv_id)
                                    .cloned()
                                    .unwrap_or_default();
                                if msgs.is_empty() {
                                    ui.add_space(16.0);
                                    ui.label(
                                        RichText::new("No messages in this channel yet.")
                                            .color(colors::MUTED),
                                    );
                                    return;
                                }
                                for msg in msgs {
                                    let is_me = !my_id.is_empty() && msg.sender_id == my_id;
                                    ui.horizontal(|ui| {
                                        let sender = if is_me {
                                            "You".to_string()
                                        } else {
                                            msg.sender_name
                                                .clone()
                                                .unwrap_or_else(|| "Member".to_string())
                                        };
                                        ui.label(
                                            RichText::new(sender)
                                                .strong()
                                                .size(12.0)
                                                .color(if is_me {
                                                    colors::CYAN
                                                } else {
                                                    colors::TEXT
                                                }),
                                        );
                                        if msg.pending {
                                            ui.label(
                                                RichText::new("sending…")
                                                    .size(10.0)
                                                    .color(colors::CYAN),
                                            );
                                        }
                                    });
                                    ui.label(
                                        RichText::new(&msg.body)
                                            .size(13.0)
                                            .color(colors::TEXT_SECONDARY),
                                    );
                                    ui.add_space(6.0);
                                }
                            });

                        ui.separator();
                        let mut trigger_send = false;
                        ui.horizontal(|ui| {
                            let inp = ui.add(
                                egui::TextEdit::singleline(&mut self.channel_chat_input)
                                    .hint_text(format!("Message {}…", ch_title))
                                    .desired_width((ui.available_width() - 78.0).max(120.0)),
                            );
                            if inp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                trigger_send = true;
                                inp.request_focus();
                            }
                            let can_send =
                                !self.channel_chat_input.trim().is_empty() && token_opt.is_some();
                            if ui
                                .add_enabled(
                                    can_send,
                                    egui::Button::new("Send").fill(colors::INDIGO),
                                )
                                .clicked()
                            {
                                trigger_send = true;
                            }
                        });
                        if trigger_send && !self.channel_chat_input.trim().is_empty() {
                            if let Some(tok) = token_opt.clone() {
                                let body = self.channel_chat_input.trim().to_string();
                                let client_id =
                                    format!("tmp_{}", chrono::Utc::now().timestamp_millis());
                                self.channel_chat_input.clear();
                                self.messages_by_conv
                                    .entry(conv_id.clone())
                                    .or_default()
                                    .push(ChatMessage {
                                        id: client_id.clone(),
                                        conversation_id: conv_id.clone(),
                                        sender_id: my_id.clone(),
                                        sender_name: Some("You".to_string()),
                                        body: body.clone(),
                                        created_at: Some(chrono::Utc::now().to_rfc3339()),
                                        pending: true,
                                        ..Default::default()
                                    });
                                self.worker.send_message(
                                    self.api(),
                                    tok,
                                    conv_id,
                                    body,
                                    client_id,
                                    None,
                                    ctx.clone(),
                                );
                            }
                        }
                    });
            });

            ui.add_space(8.0);

            // Pane 3: Members sidebar
            ui.allocate_ui(Vec2::new(mem_w, 580.0), |ui| {
                egui::Frame::none()
                    .fill(colors::CARD)
                    .stroke(Stroke::new(1.0_f32, colors::BORDER_SUBTLE))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let members = self
                            .members_by_space
                            .get(&space_id)
                            .cloned()
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format!("MEMBERS — {}", members.len()))
                                .size(10.0)
                                .strong()
                                .color(colors::MUTED),
                        );
                        ui.add_space(4.0);
                        if members.is_empty() {
                            draw_list_skeleton(ui, 4);
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt(("mem_scroll", &space_id))
                                .max_height(520.0)
                                .show(ui, |ui| {
                                    for m in members.iter().take(60) {
                                        ui.horizontal(|ui| {
                                            let dot_color = if m.is_online {
                                                colors::EMERALD
                                            } else {
                                                colors::DIM
                                            };
                                            let (drect, _) = ui.allocate_exact_size(
                                                Vec2::splat(8.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                drect.center(),
                                                4.0,
                                                dot_color,
                                            );
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    RichText::new(m.label())
                                                        .size(12.0)
                                                        .color(colors::TEXT_SECONDARY),
                                                );
                                                if let Some(rn) = &m.role_name {
                                                    ui.label(
                                                        RichText::new(rn)
                                                            .size(10.0)
                                                            .color(colors::DIM),
                                                    );
                                                }
                                            });
                                        });
                                        ui.add_space(3.0);
                                    }
                                });
                        }
                    });
            });
        });
    }

    fn draw_mentions(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let token_opt = self
            .session
            .as_ref()
            .map(|s| s.access_token.clone())
            .filter(|t| !t.is_empty());

        ui.horizontal(|ui| {
            ui.label(RichText::new("Mentions").size(20.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Mark all read").clicked() {
                    if let Some(tok) = &token_opt {
                        self.worker.mark_mentions_read(self.api(), tok.clone(), ctx.clone());
                    }
                }
                if ui.small_button("↻ Refresh").clicked() {
                    if let Some(tok) = &token_opt {
                        self.worker.load_mentions(self.api(), tok.clone(), ctx.clone());
                    }
                }
            });
        });
        ui.add_space(8.0);

        if self.mentions_loading && self.mentions.is_empty() {
            draw_list_skeleton(ui, 5);
            return;
        }
        if self.mentions.is_empty() {
            ui.label(RichText::new("You're all caught up — no space mentions!").color(colors::MUTED));
            return;
        }

        let items = self.mentions.clone();
        for m in items {
            egui::Frame::none()
                .fill(if m.read { colors::CARD } else { colors::INDIGO_SOFT })
                .stroke(Stroke::new(
                    1.0_f32,
                    if m.read { colors::BORDER_SUBTLE } else { colors::INDIGO },
                ))
                .rounding(Rounding::same(10.0))
                .inner_margin(Margin::same(12.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(m.sender_name.as_deref().unwrap_or("Someone"))
                                .strong()
                                .size(13.0),
                        );
                        if !m.read {
                            ui.label(RichText::new("NEW").size(9.5).strong().color(colors::CYAN));
                        }
                        if let Some(ts) = &m.created_at {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(ts).size(10.5).color(colors::DIM));
                            });
                        }
                    });
                    if !m.body.is_empty() {
                        ui.add_space(4.0);
                        ui.label(RichText::new(&m.body).size(13.0).color(colors::TEXT_SECONDARY));
                    }
                    if let (Some(sid), Some(cid)) = (m.space_id.clone(), m.channel_id.clone()) {
                        ui.add_space(4.0);
                        if ui.small_button("Open channel →").clicked() {
                            self.selected_space_id = Some(sid);
                            self.selected_channel_id = Some(cid);
                            self.route = Route::Spaces;
                        }
                    }
                });
            ui.add_space(6.0);
        }
    }

    fn draw_messages(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let my_id = self
            .session
            .as_ref()
            .and_then(|s| s.user.as_ref())
            .map(|u| u.user_id.clone())
            .unwrap_or_default();
        let token_opt = self
            .session
            .as_ref()
            .map(|s| s.access_token.clone())
            .filter(|t| !t.is_empty());

        // Live refresh active conversation every 3s while Messages is open
        if let (Some(conv_id), Some(token)) = (self.selected_conv_id.clone(), token_opt.clone()) {
            if self.last_chat_poll.elapsed() > Duration::from_secs(3) {
                self.last_chat_poll = Instant::now();
                self.worker.load_messages(self.api(), token, conv_id, ctx.clone());
            }
        }

        ui.horizontal(|ui| {
            ui.label(RichText::new("Messages").size(20.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("↻ Sync").clicked() {
                    self.trigger_sync(ctx);
                    if let (Some(cid), Some(tok)) =
                        (self.selected_conv_id.clone(), token_opt.clone())
                    {
                        self.worker.load_messages(self.api(), tok, cid, ctx.clone());
                    }
                }
            });
        });
        ui.add_space(6.0);

        if self.conversations_loading && self.conversations.is_empty() {
            draw_list_skeleton(ui, 7);
            return;
        }
        if self.conversations.is_empty() {
            ui.label(RichText::new("No conversations cached yet.").color(colors::MUTED));
            return;
        }

        let convs = self.conversations.clone();
        let search_q = self.conv_search.trim().to_lowercase();
        let avail_w = ui.available_width();
        let left_w = (avail_w * 0.34).clamp(210.0, 290.0);

        ui.horizontal_top(|ui| {
            // Left column: conversation list
            ui.allocate_ui(Vec2::new(left_w, 580.0), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.conv_search)
                        .hint_text("Search conversations…")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("conv_list_scroll")
                    .max_height(520.0)
                    .show(ui, |ui| {
                        for c in &convs {
                            let title = c
                                .name
                                .clone()
                                .unwrap_or_else(|| format!("DM {}", &c.id[..c.id.len().min(6)]));
                            if !search_q.is_empty() && !title.to_lowercase().contains(&search_q) {
                                continue;
                            }
                            let selected = self.selected_conv_id.as_deref() == Some(c.id.as_str());
                            let resp = egui::Frame::none()
                                .fill(if selected { colors::INDIGO_SOFT } else { colors::CARD })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if selected { colors::INDIGO } else { colors::BORDER_SUBTLE },
                                ))
                                .rounding(Rounding::same(10.0))
                                .inner_margin(Margin::same(9.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        self.draw_avatar(ui, c.avatar_url.as_deref(), &title, 32.0, ctx);
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&title).strong().size(12.5));
                                            if let Some(preview) = &c.last_message_preview {
                                                let short: String = preview.chars().take(28).collect();
                                                ui.label(RichText::new(short).size(11.0).color(colors::MUTED));
                                            }
                                        });
                                        if c.unread_count > 0 {
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                ui.label(
                                                    RichText::new(format!(" {} ", c.unread_count))
                                                        .size(10.5)
                                                        .strong()
                                                        .color(Color32::WHITE)
                                                        .background_color(colors::INDIGO),
                                                );
                                            });
                                        }
                                    });
                                })
                                .response
                                .interact(Sense::click());
                            if resp.clicked() {
                                self.selected_conv_id = Some(c.id.clone());
                                self.reply_to_msg = None;
                                // Instant paint from SQLite if cached!
                                if !self.messages_by_conv.contains_key(&c.id) {
                                    let cached = self.cache.get_messages(&c.id);
                                    if !cached.is_empty() {
                                        self.messages_by_conv.insert(c.id.clone(), cached);
                                    } else {
                                        self.messages_loading_conv = Some(c.id.clone());
                                    }
                                }
                                if let Some(tok) = &token_opt {
                                    self.last_chat_poll = Instant::now();
                                    self.worker.load_messages(
                                        self.api(),
                                        tok.clone(),
                                        c.id.clone(),
                                        ctx.clone(),
                                    );
                                }
                            }
                            ui.add_space(5.0);
                        }
                    });
            });

            ui.add_space(10.0);

            // Right column: active conversation messages + composer
            let right_w = (avail_w - left_w - 18.0).max(260.0);
            ui.allocate_ui(Vec2::new(right_w, 580.0), |ui| {
                let Some(active_id) = self.selected_conv_id.clone() else {
                    ui.label(RichText::new("Select a conversation").color(colors::MUTED));
                    return;
                };
                let active_title = convs
                    .iter()
                    .find(|c| c.id == active_id)
                    .and_then(|c| c.name.clone())
                    .unwrap_or_else(|| format!("DM {}", &active_id[..active_id.len().min(6)]));

                egui::Frame::none()
                    .fill(colors::CARD)
                    .stroke(Stroke::new(1.0_f32, colors::BORDER))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(Margin::same(12.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&active_title).strong().size(14.0));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let count = self
                                    .messages_by_conv
                                    .get(&active_id)
                                    .map(|m| m.len())
                                    .unwrap_or(0);
                                ui.label(
                                    RichText::new(format!("{} msgs cached", count))
                                        .size(10.5)
                                        .color(colors::DIM),
                                );
                            });
                        });
                        ui.separator();

                        egui::ScrollArea::vertical()
                            .id_salt(("msg_scroll", &active_id))
                            .max_height(430.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                let msgs = self
                                    .messages_by_conv
                                    .get(&active_id)
                                    .cloned()
                                    .unwrap_or_default();
                                if msgs.is_empty()
                                    && self.messages_loading_conv.as_deref() == Some(active_id.as_str())
                                {
                                    draw_list_skeleton(ui, 6);
                                    return;
                                }
                                if msgs.is_empty() {
                                    ui.add_space(20.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new("No messages yet — say hi!")
                                                .color(colors::MUTED),
                                        );
                                    });
                                    return;
                                }
                                for msg in msgs {
                                    let is_me = !my_id.is_empty() && msg.sender_id == my_id;
                                    let bubble_fill = if msg.failed {
                                        Color32::from_rgba_premultiplied(248, 113, 113, 35)
                                    } else if is_me {
                                        colors::INDIGO_SOFT
                                    } else {
                                        colors::SURFACE
                                    };
                                    let border_color = if msg.failed {
                                        colors::DANGER
                                    } else if is_me {
                                        colors::INDIGO
                                    } else {
                                        colors::BORDER_SUBTLE
                                    };
                                    egui::Frame::none()
                                        .fill(bubble_fill)
                                        .stroke(Stroke::new(1.0_f32, border_color))
                                        .rounding(Rounding::same(10.0))
                                        .inner_margin(Margin::symmetric(10.0, 7.0))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let sender = if is_me {
                                                    "You".to_string()
                                                } else {
                                                    msg.sender_name
                                                        .clone()
                                                        .unwrap_or_else(|| "Member".to_string())
                                                };
                                                ui.label(RichText::new(sender).strong().size(11.5));
                                                if msg.pending {
                                                    ui.label(
                                                        RichText::new("sending…")
                                                            .size(10.0)
                                                            .color(colors::CYAN),
                                                    );
                                                } else if msg.failed {
                                                    ui.label(
                                                        RichText::new("failed")
                                                            .size(10.0)
                                                            .color(colors::DANGER),
                                                    );
                                                }
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if is_me
                                                            && !msg.pending
                                                            && ui
                                                                .small_button("×")
                                                                .on_hover_text("Delete")
                                                                .clicked()
                                                        {
                                                            if let Some(tok) = &token_opt {
                                                                self.worker.delete_message(
                                                                    self.api(),
                                                                    tok.clone(),
                                                                    active_id.clone(),
                                                                    msg.id.clone(),
                                                                    ctx.clone(),
                                                                );
                                                            }
                                                        }
                                                        if ui
                                                            .small_button("↩")
                                                            .on_hover_text("Reply")
                                                            .clicked()
                                                        {
                                                            self.reply_to_msg = Some(msg.clone());
                                                        }
                                                    },
                                                );
                                            });
                                            ui.label(
                                                RichText::new(&msg.body)
                                                    .size(13.0)
                                                    .color(colors::TEXT),
                                            );
                                        });
                                    ui.add_space(5.0);
                                }
                            });

                        ui.separator();
                        if let Some(reply) = self.reply_to_msg.clone() {
                            ui.horizontal(|ui| {
                                let preview: String = reply.body.chars().take(50).collect();
                                ui.label(
                                    RichText::new(format!("Replying to: {}", preview))
                                        .size(11.0)
                                        .color(colors::CYAN),
                                );
                                if ui.small_button("Cancel").clicked() {
                                    self.reply_to_msg = None;
                                }
                            });
                        }

                        let mut trigger_send = false;
                        ui.horizontal(|ui| {
                            let input_resp = ui.add(
                                egui::TextEdit::singleline(&mut self.chat_input)
                                    .hint_text(format!("Message {}…", active_title))
                                    .desired_width((ui.available_width() - 78.0).max(120.0)),
                            );
                            if input_resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                trigger_send = true;
                                input_resp.request_focus();
                            }
                            let can_send = !self.chat_input.trim().is_empty() && token_opt.is_some();
                            if ui
                                .add_enabled(
                                    can_send,
                                    egui::Button::new("Send").fill(colors::INDIGO),
                                )
                                .clicked()
                            {
                                trigger_send = true;
                            }
                        });

                        if trigger_send && !self.chat_input.trim().is_empty() {
                            if let Some(tok) = token_opt {
                                let body = self.chat_input.trim().to_string();
                                let client_id = format!("tmp_{}", chrono::Utc::now().timestamp_millis());
                                let reply_id = self.reply_to_msg.as_ref().map(|m| m.id.clone());
                                self.chat_input.clear();
                                self.reply_to_msg = None;

                                // Optimistic 0 ms UI append!
                                self.messages_by_conv
                                    .entry(active_id.clone())
                                    .or_default()
                                    .push(ChatMessage {
                                        id: client_id.clone(),
                                        conversation_id: active_id.clone(),
                                        sender_id: my_id,
                                        sender_name: Some("You".to_string()),
                                        body: body.clone(),
                                        created_at: Some(chrono::Utc::now().to_rfc3339()),
                                        reply_to_id: reply_id.clone(),
                                        pending: true,
                                        ..Default::default()
                                    });
                                self.worker.send_message(
                                    self.api(),
                                    tok,
                                    active_id,
                                    body,
                                    client_id,
                                    reply_id,
                                    ctx.clone(),
                                );
                            }
                        }
                    });
            });
        });
    }

    fn draw_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(RichText::new("Settings").size(20.0).strong());
        ui.add_space(8.0);

        let stats = self.cache.stats();
        egui::Frame::none()
            .fill(colors::CARD)
            .stroke(Stroke::new(1.0_f32, colors::BORDER))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(16.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("High-Level Local Cache (SQLite + Disk Media)").strong());
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Feed posts: {}  ·  Spaces: {}  ·  Conversations: {}  ·  Messages: {}  ·  SQLite: {:.1} KB  ·  Media: {} ({:.1} KB)",
                        stats.feed_entries,
                        stats.spaces_entries,
                        stats.conversations_entries,
                        stats.messages_entries,
                        stats.db_bytes as f64 / 1024.0,
                        stats.media_files,
                        stats.media_bytes as f64 / 1024.0,
                    ))
                    .size(12.0)
                    .color(colors::MUTED),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Clear Cache & Reload").clicked() {
                        self.cache.clear_all();
                        self.textures.clear();
                        self.feed.clear();
                        self.spaces.clear();
                        self.conversations.clear();
                        self.feed_loading = true;
                        self.spaces_loading = true;
                        self.conversations_loading = true;
                        self.trigger_sync(ctx);
                    }
                    ui.label(
                        RichText::new(format!("Render: {:.0} FPS", self.fps_smooth))
                            .size(11.5)
                            .color(colors::EMERALD),
                    );
                });
            });

        ui.add_space(10.0);
        egui::Frame::none()
            .fill(colors::CARD)
            .stroke(Stroke::new(1.0_f32, colors::BORDER))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(16.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.checkbox(&mut self.settings.preload_on_start, "Background preload all sections on launch");
                ui.checkbox(&mut self.settings.cache_media_on_disk, "Cache avatars and images on disk");
                ui.add_space(6.0);
                ui.label(RichText::new("Server URL").size(12.0).color(colors::MUTED));
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings_server_input)
                        .desired_width(340.0),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Save Settings").clicked() {
                        self.settings.server_url = self.settings_server_input.trim().to_string();
                        let _ = save_settings(&self.settings);
                        self.sync_label = "Settings saved".to_string();
                    }
                    if ui.button("Sign Out").clicked() {
                        clear_session();
                        self.session = None;
                        self.feed.clear();
                        self.spaces.clear();
                        self.conversations.clear();
                    }
                });
            });
    }

    fn draw_simple_post_card(&mut self, ui: &mut egui::Ui, post: &PostItem, ctx: &egui::Context) {
        egui::Frame::none()
            .fill(colors::CARD)
            .stroke(Stroke::new(1.0_f32, colors::BORDER_SUBTLE))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(14.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let author = post.display_author();
                    self.draw_avatar(ui, post.avatar_url(), &author, 34.0, ctx);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&author).strong().size(13.0));
                        let handle = post.display_handle();
                        if !handle.is_empty() {
                            ui.label(RichText::new(handle).size(11.0).color(colors::MUTED));
                        }
                    });
                });
                if !post.content.trim().is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(&post.content).size(13.0).color(colors::TEXT_SECONDARY));
                }
                if let Some(img_url) = post.primary_image() {
                    let u = img_url.to_string();
                    self.draw_post_image(ui, &u, ui.available_width().min(560.0), ctx);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("♥ {}", post.likes_count))
                            .size(11.0)
                            .color(colors::MUTED),
                    );
                    ui.label(
                        RichText::new(format!("💬 {}", post.comments_count))
                            .size(11.0)
                            .color(colors::MUTED),
                    );
                });
            });
        ui.add_space(8.0);
    }

    fn draw_explore(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let token_opt = self
            .session
            .as_ref()
            .map(|s| s.access_token.clone())
            .filter(|t| !t.is_empty());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Explore").size(20.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("↻ Refresh").clicked() {
                    if let Some(tok) = &token_opt {
                        self.worker.load_explore(self.api(), tok.clone(), ctx.clone());
                    }
                }
            });
        });
        ui.add_space(6.0);

        if !self.trending_tags.is_empty() {
            egui::Frame::none()
                .fill(colors::CARD)
                .stroke(Stroke::new(1.0_f32, colors::BORDER_SUBTLE))
                .rounding(Rounding::same(12.0))
                .inner_margin(Margin::same(12.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("TRENDING HASHTAGS").size(10.0).strong().color(colors::MUTED));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for t in &self.trending_tags {
                            ui.label(
                                RichText::new(format!("#{} ({})", t.tag, t.count))
                                    .size(12.0)
                                    .color(colors::CYAN),
                            );
                        }
                    });
                });
            ui.add_space(10.0);
        }

        if self.explore_loading && self.explore_posts.is_empty() {
            draw_feed_skeleton(ui, 3);
            return;
        }
        let posts = self.explore_posts.clone();
        if posts.is_empty() {
            ui.label(RichText::new("No trending posts yet.").color(colors::MUTED));
            return;
        }
        for p in &posts {
            self.draw_simple_post_card(ui, p, ctx);
        }
    }

    fn draw_saved(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let token_opt = self
            .session
            .as_ref()
            .map(|s| s.access_token.clone())
            .filter(|t| !t.is_empty());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Saved").size(20.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("↻ Refresh").clicked() {
                    if let Some(tok) = &token_opt {
                        self.worker.load_saved(self.api(), tok.clone(), ctx.clone());
                    }
                }
            });
        });
        ui.add_space(8.0);
        if self.saved_loading && self.saved_posts.is_empty() {
            draw_feed_skeleton(ui, 3);
            return;
        }
        let posts = self.saved_posts.clone();
        if posts.is_empty() {
            ui.label(RichText::new("No saved posts yet.").color(colors::MUTED));
            return;
        }
        for p in &posts {
            self.draw_simple_post_card(ui, p, ctx);
        }
    }

    fn draw_profile(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let is_viewing_other = self.viewed_profile.is_some();
        let user_opt = self
            .viewed_profile
            .clone()
            .or_else(|| self.session.as_ref().and_then(|s| s.user.clone()));
        let Some(user) = user_opt else {
            ui.label(RichText::new("Not signed in.").color(colors::MUTED));
            return;
        };

        if is_viewing_other {
            if ui.small_button("← Back to my profile").clicked() {
                self.viewed_profile = None;
                self.viewed_profile_posts.clear();
                self.viewed_profile_loading = false;
            }
            ui.add_space(6.0);
        }

        let plan = user.premium_plan.as_deref().unwrap_or("free").to_lowercase();
        let (border_col, emblem) = match plan.as_str() {
            "crystel" => (Color32::from_rgb(168, 85, 247), "◆"),
            "crystel_lite" => (colors::CYAN, "◇"),
            _ => (colors::BORDER, ""),
        };

        egui::Frame::none()
            .fill(colors::CARD)
            .stroke(Stroke::new(if plan == "free" { 1.0_f32 } else { 1.5_f32 }, border_col))
            .rounding(Rounding::same(14.0))
            .inner_margin(Margin::same(18.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let label = user.label();
                    self.draw_avatar(ui, user.avatar_url.as_deref(), &label, 56.0, ctx);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&label).size(19.0).strong());
                            if !emblem.is_empty() {
                                ui.label(RichText::new(emblem).size(16.0).color(border_col));
                            }
                        });
                        if !user.username.is_empty() {
                            ui.label(
                                RichText::new(format!("@{}", user.username))
                                    .size(12.5)
                                    .color(colors::MUTED),
                            );
                        }
                        if let Some(bio) = &user.bio {
                            if !bio.trim().is_empty() {
                                ui.add_space(4.0);
                                ui.label(RichText::new(bio).size(12.5).color(colors::TEXT_SECONDARY));
                            }
                        }
                    });
                });
            });

        ui.add_space(12.0);
        ui.label(
            RichText::new(if is_viewing_other { "POSTS" } else { "YOUR POSTS" })
                .size(10.5)
                .strong()
                .color(colors::MUTED),
        );
        ui.add_space(6.0);
        let (loading, posts) = if is_viewing_other {
            (self.viewed_profile_loading, self.viewed_profile_posts.clone())
        } else {
            (self.profile_loading, self.profile_posts.clone())
        };
        if loading && posts.is_empty() {
            draw_feed_skeleton(ui, 2);
            return;
        }
        if posts.is_empty() {
            ui.label(
                RichText::new(if is_viewing_other {
                    "No posts yet."
                } else {
                    "You haven't posted yet."
                })
                .color(colors::MUTED),
            );
            return;
        }
        for p in &posts {
            self.draw_simple_post_card(ui, p, ctx);
        }
    }

    fn draw_reels(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let token_opt = self
            .session
            .as_ref()
            .map(|s| s.access_token.clone())
            .filter(|t| !t.is_empty());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Reels").size(20.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("↻ Refresh").clicked() {
                    if let Some(tok) = &token_opt {
                        self.worker.load_reels(self.api(), tok.clone(), ctx.clone());
                    }
                }
            });
        });
        ui.add_space(8.0);
        if self.reels_loading && self.reels.is_empty() {
            draw_feed_skeleton(ui, 3);
            return;
        }
        if self.reels.is_empty() {
            ui.label(RichText::new("No reels loaded yet.").color(colors::MUTED));
            return;
        }

        let reels = self.reels.clone();
        let base_url = self.settings.server_url.trim_end_matches('/').to_string();
        for r in &reels {
            egui::Frame::none()
                .fill(colors::CARD)
                .stroke(Stroke::new(1.0_f32, colors::BORDER_SUBTLE))
                .rounding(Rounding::same(12.0))
                .inner_margin(Margin::same(14.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        // Thumbnail-first (lazy disk-cached load, never downloads full video upfront)
                        self.draw_avatar(
                            ui,
                            r.thumbnail_url.as_deref(),
                            r.author_name.as_deref().unwrap_or("R"),
                            72.0,
                            ctx,
                        );
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(r.author_name.as_deref().unwrap_or("Creator"))
                                    .strong()
                                    .size(13.5),
                            );
                            if !r.caption.trim().is_empty() {
                                ui.label(
                                    RichText::new(&r.caption)
                                        .size(12.5)
                                        .color(colors::TEXT_SECONDARY),
                                );
                            }
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if let Some(dur) = r.duration_seconds {
                                    ui.label(
                                        RichText::new(format!("⏱ {:.0}s", dur))
                                            .size(11.0)
                                            .color(colors::CYAN),
                                    );
                                }
                                ui.label(
                                    RichText::new(format!("👁 {}  ♥ {}", r.views_count, r.likes_count))
                                        .size(11.0)
                                        .color(colors::MUTED),
                                );
                                if ui.small_button("▷ Play").clicked() {
                                    let target = r
                                        .video_url
                                        .clone()
                                        .unwrap_or_else(|| format!("{}/reels/{}", base_url, r.id));
                                    let _ = open::that(target);
                                }
                            });
                        });
                    });
                });
            ui.add_space(8.0);
        }
    }

    fn draw_live(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let token_opt = self
            .session
            .as_ref()
            .map(|s| s.access_token.clone())
            .filter(|t| !t.is_empty());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Live").size(20.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("↻ Refresh").clicked() {
                    if let Some(tok) = &token_opt {
                        self.worker
                            .load_live_streams(self.api(), tok.clone(), ctx.clone());
                    }
                }
            });
        });
        ui.add_space(8.0);
        if self.live_loading && self.live_streams.is_empty() {
            draw_list_skeleton(ui, 4);
            return;
        }
        if self.live_streams.is_empty() {
            ui.label(RichText::new("No live streams right now.").color(colors::MUTED));
            return;
        }
        let streams = self.live_streams.clone();
        let base_url = self.settings.server_url.trim_end_matches('/').to_string();
        for s in &streams {
            egui::Frame::none()
                .fill(colors::CARD)
                .stroke(Stroke::new(1.0_f32, colors::ROSE))
                .rounding(Rounding::same(12.0))
                .inner_margin(Margin::same(14.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        self.draw_avatar(
                            ui,
                            s.thumbnail_url.as_deref(),
                            s.host_name.as_deref().unwrap_or("L"),
                            48.0,
                            ctx,
                        );
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("LIVE")
                                        .size(10.0)
                                        .strong()
                                        .color(colors::ROSE),
                                );
                                ui.label(RichText::new(&s.title).strong().size(14.0));
                            });
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} watching",
                                    s.host_name.as_deref().unwrap_or("Host"),
                                    s.viewer_count
                                ))
                                .size(11.5)
                                .color(colors::MUTED),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Watch").clicked() {
                                let _ = open::that(format!("{}/live/{}", base_url, s.id));
                            }
                        });
                    });
                });
            ui.add_space(8.0);
        }
    }

    fn draw_calls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let token_opt = self
            .session
            .as_ref()
            .map(|s| s.access_token.clone())
            .filter(|t| !t.is_empty());
        let base_url = self.settings.server_url.trim_end_matches('/').to_string();

        ui.horizontal(|ui| {
            ui.label(RichText::new("Calls").size(20.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("↻ Refresh").clicked() {
                    if let Some(tok) = &token_opt {
                        self.worker.load_calls(self.api(), tok.clone(), ctx.clone());
                    }
                }
            });
        });
        ui.add_space(6.0);

        // Quick native audio state toggles
        egui::Frame::none()
            .fill(colors::CARD)
            .stroke(Stroke::new(1.0_f32, colors::BORDER))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(12.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Voice Controls").strong().size(13.0));
                    let mute_label = if self.voice_muted { "🔇 Unmute" } else { "🎙 Mute" };
                    if ui
                        .button(RichText::new(mute_label).color(if self.voice_muted {
                            colors::DANGER
                        } else {
                            colors::EMERALD
                        }))
                        .clicked()
                    {
                        self.voice_muted = !self.voice_muted;
                    }
                    let deaf_label = if self.voice_deafened {
                        "🔕 Undeafen"
                    } else {
                        "🔊 Deafen"
                    };
                    if ui
                        .button(RichText::new(deaf_label).color(if self.voice_deafened {
                            colors::DANGER
                        } else {
                            colors::TEXT_SECONDARY
                        }))
                        .clicked()
                    {
                        self.voice_deafened = !self.voice_deafened;
                        if self.voice_deafened {
                            self.voice_muted = true;
                        }
                    }
                });
            });
        ui.add_space(10.0);

        if self.calls_loading && self.active_calls.is_empty() && self.call_history.is_empty() {
            draw_list_skeleton(ui, 5);
            return;
        }

        if !self.active_calls.is_empty() {
            ui.label(RichText::new("ACTIVE CALLS").size(10.5).strong().color(colors::EMERALD));
            ui.add_space(4.0);
            let active = self.active_calls.clone();
            for c in &active {
                egui::Frame::none()
                    .fill(Color32::from_rgba_premultiplied(16, 185, 129, 22))
                    .stroke(Stroke::new(1.0_f32, colors::EMERALD))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(Margin::same(12.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let label = c
                                .peer_name
                                .clone()
                                .unwrap_or_else(|| "Active Call".to_string());
                            ui.vertical(|ui| {
                                ui.label(RichText::new(label).strong().size(13.5));
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        if c.is_group { "Group" } else { "Direct" },
                                        c.mode
                                    ))
                                    .size(11.0)
                                    .color(colors::EMERALD),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("End").clicked() {
                                    if let Some(tok) = &token_opt {
                                        self.worker.call_action(
                                            self.api(),
                                            tok.clone(),
                                            c.id.clone(),
                                            "leave".to_string(),
                                            ctx.clone(),
                                        );
                                    }
                                }
                                if ui
                                    .add(egui::Button::new("Join").fill(colors::EMERALD))
                                    .clicked()
                                {
                                    let _ = open::that(format!("{}/calls", base_url));
                                }
                            });
                        });
                    });
                ui.add_space(6.0);
            }
            ui.add_space(8.0);
        }

        ui.label(RichText::new("RECENT CALLS").size(10.5).strong().color(colors::MUTED));
        ui.add_space(4.0);
        if self.call_history.is_empty() {
            ui.label(RichText::new("No recent calls.").color(colors::MUTED));
            return;
        }
        let hist = self.call_history.clone();
        for c in &hist {
            egui::Frame::none()
                .fill(colors::CARD)
                .stroke(Stroke::new(1.0_f32, colors::BORDER_SUBTLE))
                .rounding(Rounding::same(10.0))
                .inner_margin(Margin::same(10.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let label = c
                            .peer_name
                            .clone()
                            .unwrap_or_else(|| format!("Call {}", &c.id[..c.id.len().min(6)]));
                        ui.label(RichText::new(label).strong().size(13.0));
                        ui.label(
                            RichText::new(format!("{} · {}", c.mode, c.status))
                                .size(11.0)
                                .color(colors::MUTED),
                        );
                        if let Some(dur) = c.duration_seconds {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{}s", dur))
                                        .size(11.0)
                                        .color(colors::DIM),
                                );
                            });
                        }
                    });
                });
            ui.add_space(5.0);
        }
    }

}

impl eframe::App for NebronNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Track real frame rate
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().max(0.001);
        self.last_frame = now;
        self.fps_smooth = self.fps_smooth * 0.9 + (1.0 / dt) * 0.1;

        self.process_events(ctx);

        // Ctrl+K Quick Switcher
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
            self.quick_switcher_open = !self.quick_switcher_open;
            self.quick_switcher_query.clear();
        }

        if self.session.is_none() {
            self.draw_login(ctx);
            return;
        }

        // Left Space Rail (56px)
        egui::SidePanel::left("space_rail")
            .resizable(false)
            .exact_width(56.0)
            .frame(
                egui::Frame::none()
                    .fill(colors::RAIL)
                    .inner_margin(Margin::symmetric(8.0, 12.0))
                    .stroke(Stroke::new(1.0_f32, colors::BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    let home_btn = egui::Button::new(RichText::new("N").strong().size(15.0))
                        .fill(if self.route == Route::Home {
                            colors::INDIGO
                        } else {
                            colors::SURFACE
                        })
                        .min_size(Vec2::splat(38.0))
                        .rounding(Rounding::same(12.0));
                    if ui.add(home_btn).on_hover_text("Home").clicked() {
                        self.route = Route::Home;
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);

                    let rail_spaces = self.spaces.clone();
                    for s in rail_spaces.iter().take(12) {
                        let active = self.route == Route::Spaces
                            && self.selected_space_id.as_deref() == Some(s.id.as_str());
                        let clicked = if let Some(icon_url) = s.resolved_icon_url() {
                            if let Some(tex) = self.textures.get(&icon_url) {
                                let img = egui::Image::from_texture(tex)
                                    .fit_to_exact_size(Vec2::splat(38.0))
                                    .rounding(Rounding::same(if active { 12.0 } else { 19.0 }));
                                ui.add(img.sense(Sense::click())).on_hover_text(&s.name).clicked()
                            } else {
                                self.worker.request_image(
                                    self.api(),
                                    icon_url,
                                    self.settings.cache_media_on_disk,
                                    ctx.clone(),
                                );
                                let label = s
                                    .name
                                    .chars()
                                    .next()
                                    .map(|c| c.to_uppercase().to_string())
                                    .unwrap_or_else(|| "S".to_string());
                                let btn = egui::Button::new(RichText::new(label).strong())
                                    .fill(if active { colors::INDIGO } else { colors::SURFACE })
                                    .min_size(Vec2::splat(38.0))
                                    .rounding(Rounding::same(if active { 12.0 } else { 19.0 }));
                                ui.add(btn).on_hover_text(&s.name).clicked()
                            }
                        } else {
                            let label = s
                                .name
                                .chars()
                                .next()
                                .map(|c| c.to_uppercase().to_string())
                                .unwrap_or_else(|| "S".to_string());
                            let btn = egui::Button::new(RichText::new(label).strong())
                                .fill(if active { colors::INDIGO } else { colors::SURFACE })
                                .min_size(Vec2::splat(38.0))
                                .rounding(Rounding::same(if active { 12.0 } else { 19.0 }));
                            ui.add(btn).on_hover_text(&s.name).clicked()
                        };
                        if clicked {
                            self.route = Route::Spaces;
                            self.selected_space_id = Some(s.id.clone());
                            if let Some(sess) = &self.session {
                                self.worker.load_channels(
                                    self.api(),
                                    sess.access_token.clone(),
                                    s.id.clone(),
                                    ctx.clone(),
                                );
                            }
                        }
                        ui.add_space(4.0);
                    }
                });
            });

        // Navigation Sidebar (220px)
        egui::SidePanel::left("nav_sidebar")
            .resizable(false)
            .exact_width(220.0)
            .frame(
                egui::Frame::none()
                    .fill(colors::SIDEBAR)
                    .inner_margin(Margin::same(12.0))
                    .stroke(Stroke::new(1.0_f32, colors::BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Nebron").size(16.0).strong());
                    ui.label(RichText::new("NATIVE").size(9.5).strong().color(colors::CYAN));
                });
                ui.add_space(4.0);

                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Search…   Ctrl+K")
                                .size(11.5)
                                .color(colors::MUTED),
                        )
                        .fill(colors::SURFACE)
                        .min_size(Vec2::new(ui.available_width(), 30.0)),
                    )
                    .clicked()
                {
                    self.quick_switcher_open = true;
                }
                ui.add_space(8.0);

                for r in Route::ALL {
                    let active = self.route == *r;
                    let dot = if active { "●  " } else { "    " };
                    let text = format!("{}{}", dot, r.label());
                    let btn = egui::Button::new(
                        RichText::new(text)
                            .size(13.0)
                            .color(if active { Color32::WHITE } else { colors::TEXT_SECONDARY }),
                    )
                    .fill(if active { colors::SURFACE } else { Color32::TRANSPARENT })
                    .stroke(Stroke::new(
                        if active { 1.0_f32 } else { 0.0_f32 },
                        colors::BORDER,
                    ))
                    .min_size(Vec2::new(ui.available_width(), 32.0));
                    if ui.add(btn).clicked() {
                        self.route = r.clone();
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    if let Some(user) = self.session.as_ref().and_then(|s| s.user.clone()) {
                        egui::Frame::none()
                            .fill(colors::SURFACE)
                            .rounding(Rounding::same(10.0))
                            .inner_margin(Margin::same(8.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let label = user.label();
                                    self.draw_avatar(
                                        ui,
                                        user.avatar_url.as_deref(),
                                        &label,
                                        30.0,
                                        ctx,
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(label).strong().size(12.0));
                                        ui.label(
                                            RichText::new(format!("@{}", user.username))
                                                .size(10.5)
                                                .color(colors::MUTED),
                                        );
                                    });
                                });
                            });
                    }
                    ui.label(
                        RichText::new(format!("{:.0} FPS · {}", self.fps_smooth, self.sync_label))
                            .size(10.0)
                            .color(colors::DIM),
                    );
                });
            });

        // Main Content Canvas
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(colors::BG).inner_margin(Margin::same(18.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                    match self.route {
                        Route::Home => self.draw_home(ui, ctx),
                        Route::Spaces => self.draw_spaces(ui, ctx),
                        Route::Messages => self.draw_messages(ui, ctx),
                        Route::Settings => self.draw_settings(ui, ctx),
                        Route::Reels => self.draw_reels(ui, ctx),
                        Route::Live => self.draw_live(ui, ctx),
                        Route::Saved => self.draw_saved(ui, ctx),
                        Route::Explore => self.draw_explore(ui, ctx),
                        Route::Mentions => self.draw_mentions(ui, ctx),
                        Route::Calls => self.draw_calls(ui, ctx),
                        Route::Profile => self.draw_profile(ui, ctx),
                    }
                });
            });

        // Full-Screen 9:16 Native Story Viewer Overlay (Instagram / Nebron Web Style)
        if let Some(g_idx) = self.active_story_group_idx {
            if let Some(group) = self.story_groups.get(g_idx).cloned() {
                let slide_count = group.stories.len().max(1);
                let slide_idx = self.active_story_slide_idx.min(slide_count - 1);
                let slide = group.stories.get(slide_idx).cloned();
                let base_url = self.settings.server_url.trim_end_matches('/').to_string();
                let slide_dur = 7.0_f32;
                let elapsed = self.story_slide_started.elapsed().as_secs_f32();
                let progress = (elapsed / slide_dur).clamp(0.0, 1.0);
                ctx.request_repaint();

                if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.active_story_group_idx = None;
                } else if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                    if slide_idx + 1 < slide_count {
                        self.active_story_slide_idx = slide_idx + 1;
                        self.story_slide_started = Instant::now();
                    } else if g_idx + 1 < self.story_groups.len() {
                        self.active_story_group_idx = Some(g_idx + 1);
                        self.active_story_slide_idx = 0;
                        self.story_slide_started = Instant::now();
                    } else {
                        self.active_story_group_idx = None;
                    }
                } else if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                    if slide_idx > 0 {
                        self.active_story_slide_idx = slide_idx - 1;
                        self.story_slide_started = Instant::now();
                    } else if g_idx > 0 {
                        self.active_story_group_idx = Some(g_idx - 1);
                        self.active_story_slide_idx = 0;
                        self.story_slide_started = Instant::now();
                    }
                }

                // Dimmed full-screen backdrop
                egui::Area::new(egui::Id::new("story_backdrop"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(egui::pos2(0.0, 0.0))
                    .show(ctx, |ui| {
                        let screen = ctx.screen_rect();
                        let (bg_rect, bg_resp) =
                            ui.allocate_exact_size(screen.size(), Sense::click());
                        ui.painter()
                            .rect_filled(bg_rect, Rounding::ZERO, Color32::from_black_alpha(225));
                        if bg_resp.clicked() {
                            self.active_story_group_idx = None;
                        }
                    });

                // Centered 9:16 Story Card
                egui::Area::new(egui::Id::new("story_card_area"))
                    .order(egui::Order::Tooltip)
                    .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            // Left prev chevron
                            let can_prev = slide_idx > 0 || g_idx > 0;
                            if ui
                                .add_enabled(
                                    can_prev,
                                    egui::Button::new(RichText::new("<").size(18.0).strong())
                                        .fill(colors::SURFACE)
                                        .min_size(Vec2::splat(38.0))
                                        .rounding(Rounding::same(19.0)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                if slide_idx > 0 {
                                    self.active_story_slide_idx = slide_idx - 1;
                                } else if g_idx > 0 {
                                    self.active_story_group_idx = Some(g_idx - 1);
                                    self.active_story_slide_idx = 0;
                                }
                                self.story_slide_started = Instant::now();
                            }

                            ui.add_space(12.0);

                            // Main 9:16 Story Container
                            let card_w = 370.0_f32;
                            let card_h = (ctx.screen_rect().height() - 60.0).clamp(480.0, 660.0);
                            egui::Frame::none()
                                .fill(Color32::from_rgb(12, 12, 16))
                                .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(26)))
                                .rounding(Rounding::same(18.0))
                                .inner_margin(Margin::same(14.0))
                                .show(ui, |ui| {
                                    ui.set_min_size(Vec2::new(card_w, card_h));
                                    ui.set_max_size(Vec2::new(card_w, card_h));

                                    // Segmented progress bars
                                    ui.horizontal(|ui| {
                                        let gap = 4.0_f32;
                                        let seg_w = (card_w - gap * (slide_count as f32 - 1.0))
                                            / slide_count as f32;
                                        for i in 0..slide_count {
                                            let (bar, _) = ui.allocate_exact_size(
                                                Vec2::new(seg_w, 3.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                bar,
                                                Rounding::same(2.0),
                                                Color32::from_white_alpha(55),
                                            );
                                            let fill_frac = if i < slide_idx {
                                                1.0
                                            } else if i == slide_idx {
                                                progress
                                            } else {
                                                0.0
                                            };
                                            if fill_frac > 0.0 {
                                                let filled = egui::Rect::from_min_size(
                                                    bar.min,
                                                    Vec2::new(bar.width() * fill_frac, bar.height()),
                                                );
                                                ui.painter().rect_filled(
                                                    filled,
                                                    Rounding::same(2.0),
                                                    Color32::WHITE,
                                                );
                                            }
                                            if i + 1 < slide_count {
                                                ui.add_space(gap);
                                            }
                                        }
                                    });
                                    ui.add_space(10.0);

                                    // Header: Avatar + Name + Time + Views + Close X
                                    if let Some(st) = slide.clone() {
                                        ui.horizontal(|ui| {
                                            let lbl = group.label();
                                            self.draw_avatar(
                                                ui,
                                                group.avatar_url.as_deref(),
                                                &lbl,
                                                34.0,
                                                ctx,
                                            );
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    RichText::new(&lbl)
                                                        .strong()
                                                        .size(13.5)
                                                        .color(Color32::WHITE),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} · {} views",
                                                        format_relative_time(st.created_at.as_deref()),
                                                        st.viewer_count
                                                    ))
                                                    .size(11.0)
                                                    .color(colors::MUTED),
                                                );
                                            });
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new("X")
                                                                    .strong()
                                                                    .color(Color32::WHITE),
                                                            )
                                                            .fill(Color32::from_white_alpha(20))
                                                            .min_size(Vec2::splat(30.0))
                                                            .rounding(Rounding::same(15.0)),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        self.active_story_group_idx = None;
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(10.0);

                                        // Media Canvas
                                        let media_h = (card_h - 140.0).max(240.0);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(card_w, media_h),
                                            Layout::centered_and_justified(
                                                egui::Direction::TopDown,
                                            ),
                                            |ui| {
                                                if st.media_type == "video" {
                                                    ui.vertical_centered(|ui| {
                                                        ui.add_space(media_h * 0.30);
                                                        ui.label(
                                                            RichText::new("Video Story")
                                                                .size(17.0)
                                                                .strong()
                                                                .color(Color32::WHITE),
                                                        );
                                                        ui.add_space(4.0);
                                                        ui.label(
                                                            RichText::new(
                                                                "Opens in your default browser/player",
                                                            )
                                                            .size(11.5)
                                                            .color(colors::MUTED),
                                                        );
                                                        ui.add_space(14.0);
                                                        let play_btn = egui::Button::new(
                                                            RichText::new("Play Video")
                                                                .strong()
                                                                .size(13.5)
                                                                .color(Color32::BLACK),
                                                        )
                                                        .fill(Color32::WHITE)
                                                        .min_size(Vec2::new(150.0, 38.0))
                                                        .rounding(Rounding::same(999.0));
                                                        if ui
                                                            .add(play_btn)
                                                            .on_hover_cursor(
                                                                egui::CursorIcon::PointingHand,
                                                            )
                                                            .clicked()
                                                        {
                                                            let target = if !st.media_url.is_empty()
                                                            {
                                                                st.media_url.clone()
                                                            } else {
                                                                format!(
                                                                    "{}/stories/{}",
                                                                    base_url, group.user_id
                                                                )
                                                            };
                                                            let _ = open::that(target);
                                                        }
                                                    });
                                                } else if !st.media_url.is_empty() {
                                                    let u = st.media_url.clone();
                                                    self.draw_post_image(ui, &u, card_w, ctx);
                                                }
                                            },
                                        );

                                        if let Some(cap) = &st.caption {
                                            if !cap.trim().is_empty() {
                                                ui.label(
                                                    RichText::new(cap)
                                                        .size(13.0)
                                                        .color(Color32::WHITE),
                                                );
                                            }
                                        }

                                        // Bottom Action Bar (Exact web StoryViewer layout)
                                        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                                            ui.horizontal(|ui| {
                                                if group.is_mine {
                                                    // Own story: Seen by N pill + Share button
                                                    egui::Frame::none()
                                                        .fill(Color32::from_white_alpha(24))
                                                        .rounding(Rounding::same(999.0))
                                                        .inner_margin(Margin::symmetric(12.0, 6.0))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "Seen by {}",
                                                                    st.viewer_count
                                                                ))
                                                                .size(12.0)
                                                                .strong()
                                                                .color(Color32::WHITE),
                                                            );
                                                        });
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(
                                                                        RichText::new("↗")
                                                                            .size(14.0)
                                                                            .color(Color32::WHITE),
                                                                    )
                                                                    .fill(Color32::from_white_alpha(24))
                                                                    .min_size(Vec2::splat(34.0))
                                                                    .rounding(Rounding::same(17.0)),
                                                                )
                                                                .on_hover_text("Share story")
                                                                .on_hover_cursor(
                                                                    egui::CursorIcon::PointingHand,
                                                                )
                                                                .clicked()
                                                            {
                                                                let title = format!(
                                                                    "Share {}'s story",
                                                                    group.label()
                                                                );
                                                                let url = format!(
                                                                    "{}/stories/{}",
                                                                    base_url, group.user_id
                                                                );
                                                                self.share_modal =
                                                                    Some((title, url));
                                                                self.share_note.clear();
                                                                self.share_search.clear();
                                                                self.share_sent_ids.clear();
                                                            }
                                                        },
                                                    );
                                                } else {
                                                    // Other user's story: Reply input + Send + Heart + Share
                                                    let reply_w = (ui.available_width() - 92.0)
                                                        .max(120.0);
                                                    egui::Frame::none()
                                                        .fill(Color32::from_white_alpha(22))
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            Color32::from_white_alpha(45),
                                                        ))
                                                        .rounding(Rounding::same(999.0))
                                                        .inner_margin(Margin::symmetric(12.0, 5.0))
                                                        .show(ui, |ui| {
                                                            ui.set_width(reply_w);
                                                            let r = ui.add(
                                                                egui::TextEdit::singleline(
                                                                    &mut self.story_reply_text,
                                                                )
                                                                .hint_text(format!(
                                                                    "Reply to @{}…",
                                                                    group.username
                                                                ))
                                                                .desired_width(f32::INFINITY)
                                                                .frame(false),
                                                            );
                                                            if r.lost_focus()
                                                                && ui.input(|i| {
                                                                    i.key_pressed(egui::Key::Enter)
                                                                })
                                                                && !self
                                                                    .story_reply_text
                                                                    .trim()
                                                                    .is_empty()
                                                            {
                                                                self.story_reply_text.clear();
                                                                self.show_toast("Reply sent");
                                                            }
                                                        });

                                                    let liked = self
                                                        .liked_story_ids
                                                        .get(&st.id)
                                                        .copied()
                                                        .unwrap_or(false);
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new(if liked {
                                                                    "♥"
                                                                } else {
                                                                    "♡"
                                                                })
                                                                .size(15.0)
                                                                .color(if liked {
                                                                    colors::ROSE
                                                                } else {
                                                                    Color32::WHITE
                                                                }),
                                                            )
                                                            .fill(Color32::from_white_alpha(24))
                                                            .min_size(Vec2::splat(34.0))
                                                            .rounding(Rounding::same(17.0)),
                                                        )
                                                        .on_hover_text("Like story")
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        self.liked_story_ids
                                                            .insert(st.id.clone(), !liked);
                                                    }

                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new("↗")
                                                                    .size(14.0)
                                                                    .color(Color32::WHITE),
                                                            )
                                                            .fill(Color32::from_white_alpha(24))
                                                            .min_size(Vec2::splat(34.0))
                                                            .rounding(Rounding::same(17.0)),
                                                        )
                                                        .on_hover_text("Share story")
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        let title = format!(
                                                            "Share {}'s story",
                                                            group.label()
                                                        );
                                                        let url = format!(
                                                            "{}/stories/{}",
                                                            base_url, group.user_id
                                                        );
                                                        self.share_modal = Some((title, url));
                                                        self.share_note.clear();
                                                        self.share_search.clear();
                                                        self.share_sent_ids.clear();
                                                    }
                                                }
                                            });
                                        });
                                    }
                                });

                            ui.add_space(12.0);

                            // Right next chevron
                            let can_next = slide_idx + 1 < slide_count
                                || g_idx + 1 < self.story_groups.len();
                            if ui
                                .add_enabled(
                                    can_next,
                                    egui::Button::new(RichText::new(">").size(18.0).strong())
                                        .fill(colors::SURFACE)
                                        .min_size(Vec2::splat(38.0))
                                        .rounding(Rounding::same(19.0)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                if slide_idx + 1 < slide_count {
                                    self.active_story_slide_idx = slide_idx + 1;
                                } else if g_idx + 1 < self.story_groups.len() {
                                    self.active_story_group_idx = Some(g_idx + 1);
                                    self.active_story_slide_idx = 0;
                                }
                                self.story_slide_started = Instant::now();
                            }
                        });
                    });
            }
        }

        // Native Image Lightbox Overlay
        if let Some(lb_url) = self.lightbox_image_url.clone() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.lightbox_image_url = None;
            }
            egui::Area::new(egui::Id::new("lightbox_backdrop"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(0.0, 0.0))
                .show(ctx, |ui| {
                    let screen = ctx.screen_rect();
                    let (bg_rect, bg_resp) =
                        ui.allocate_exact_size(screen.size(), Sense::click());
                    ui.painter()
                        .rect_filled(bg_rect, Rounding::ZERO, Color32::from_black_alpha(232));
                    if bg_resp.clicked() {
                        self.lightbox_image_url = None;
                    }
                });
            egui::Area::new(egui::Id::new("lightbox_image_area"))
                .order(egui::Order::Tooltip)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    let max_sz = ctx.screen_rect().size() * 0.84;
                    if let Some(tex) = self.textures.get(&lb_url) {
                        let sz = tex.size_vec2();
                        if sz.x > 0.0 && sz.y > 0.0 {
                            let scale = (max_sz.x / sz.x).min(max_sz.y / sz.y).min(2.0);
                            ui.add(
                                egui::Image::from_texture(tex)
                                    .fit_to_exact_size(sz * scale)
                                    .rounding(Rounding::same(10.0)),
                            );
                        }
                    }
                    ui.add_space(10.0);
                    ui.vertical_centered(|ui| {
                        if ui
                            .button(RichText::new("Close (Esc)").size(12.0))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.lightbox_image_url = None;
                        }
                    });
                });
        }

        // Native Comment Sheet Modal (Exact web CommentSheet + CommentList layout)
        if let Some(post_id) = self.comment_sheet_post_id.clone() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.comment_sheet_post_id = None;
            }
            let tok_opt = self
                .session
                .as_ref()
                .map(|s| s.access_token.clone())
                .filter(|t| !t.is_empty());
            let post_preview = self
                .feed
                .iter()
                .chain(self.feed_following.iter())
                .chain(self.feed_following_tags.iter())
                .find(|p| p.id == post_id)
                .cloned();
            egui::Window::new("Comments")
                .id(egui::Id::new("comment_sheet_window"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .fixed_size(Vec2::new(500.0, 480.0))
                .show(ctx, |ui| {
                    // Context strip: Replying to @username + quoted post body
                    if let Some(p) = &post_preview {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Replying to")
                                    .size(11.5)
                                    .color(colors::MUTED),
                            );
                            ui.label(
                                RichText::new(p.display_handle())
                                    .size(11.5)
                                    .strong()
                                    .color(colors::TEXT),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("×").size(15.0).color(colors::MUTED),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    self.comment_sheet_post_id = None;
                                }
                            });
                        });
                        if !p.content.trim().is_empty() {
                            let snippet: String = p.content.chars().take(110).collect();
                            ui.label(
                                RichText::new(format!("\"{}\"", snippet))
                                    .size(11.5)
                                    .italics()
                                    .color(colors::TEXT_SECONDARY),
                            );
                        }
                        ui.separator();
                    }

                    // Sort toggle: Top | Newest
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            for (val, label) in [("new", "Newest"), ("top", "Top")] {
                                let active = self.comment_sort == val;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(label)
                                                .size(11.0)
                                                .strong()
                                                .color(if active {
                                                    Color32::BLACK
                                                } else {
                                                    colors::MUTED
                                                }),
                                        )
                                        .fill(if active {
                                            Color32::WHITE
                                        } else {
                                            Color32::TRANSPARENT
                                        })
                                        .stroke(Stroke::NONE)
                                        .rounding(Rounding::same(6.0)),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                    && !active
                                {
                                    self.comment_sort = val.to_string();
                                    if let Some(tok) = &tok_opt {
                                        self.comments_loading_post = Some(post_id.clone());
                                        self.worker.load_comments(
                                            self.api(),
                                            tok.clone(),
                                            post_id.clone(),
                                            self.comment_sort.clone(),
                                            ctx.clone(),
                                        );
                                    }
                                }
                            }
                            ui.label(
                                RichText::new("Sort:").size(11.0).color(colors::MUTED),
                            );
                        });
                    });
                    ui.add_space(4.0);

                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            if self.comments_loading_post.as_deref() == Some(post_id.as_str()) {
                                draw_list_skeleton(ui, 3);
                            } else if let Some(comments) = self.comments_by_post.get(&post_id) {
                                if comments.is_empty() {
                                    ui.add_space(28.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new("No comments yet. Be the first to reply!")
                                                .size(12.5)
                                                .color(colors::MUTED),
                                        );
                                    });
                                } else {
                                    for c in comments.clone() {
                                        egui::Frame::none()
                                            .fill(colors::SURFACE)
                                            .stroke(Stroke::new(1.0_f32, colors::BORDER_SUBTLE))
                                            .rounding(Rounding::same(10.0))
                                            .inner_margin(Margin::same(10.0))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.horizontal(|ui| {
                                                    let name = c.author_label();
                                                    self.draw_avatar(
                                                        ui,
                                                        c.author_avatar(),
                                                        &name,
                                                        28.0,
                                                        ctx,
                                                    );
                                                    ui.vertical(|ui| {
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                RichText::new(&name)
                                                                    .strong()
                                                                    .size(12.0),
                                                            );
                                                            let handle = c.author_handle();
                                                            if !handle.is_empty() {
                                                                ui.label(
                                                                    RichText::new(handle)
                                                                        .size(11.0)
                                                                        .color(colors::MUTED),
                                                                );
                                                            }
                                                            let rel = format_relative_time(
                                                                c.created_at.as_deref(),
                                                            );
                                                            if !rel.is_empty() {
                                                                ui.label(
                                                                    RichText::new(format!("· {}", rel))
                                                                        .size(10.5)
                                                                        .color(colors::DIM),
                                                                );
                                                            }
                                                        });
                                                        ui.label(
                                                            RichText::new(&c.body)
                                                                .size(12.5)
                                                                .color(colors::TEXT_SECONDARY),
                                                        );
                                                    });
                                                });
                                            });
                                        ui.add_space(6.0);
                                    }
                                }
                            }
                        });

                    ui.separator();
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.comment_input)
                                .hint_text("Write a comment…")
                                .desired_width(ui.available_width() - 80.0),
                        );
                        let enter = resp.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let can_send = !self.comment_input.trim().is_empty() && tok_opt.is_some();
                        let send_clicked = ui
                            .add_enabled(
                                can_send,
                                egui::Button::new(
                                    RichText::new("Reply")
                                        .strong()
                                        .color(if can_send { Color32::BLACK } else { colors::MUTED }),
                                )
                                .fill(if can_send { Color32::WHITE } else { colors::SURFACE })
                                .min_size(Vec2::new(66.0, 28.0)),
                            )
                            .clicked();
                        if (send_clicked || enter) && can_send {
                            if let Some(tok) = tok_opt {
                                let body = self.comment_input.trim().to_string();
                                self.comment_input.clear();
                                self.worker.create_comment(
                                    self.api(),
                                    tok,
                                    post_id.clone(),
                                    body,
                                    ctx.clone(),
                                );
                            }
                        }
                    });
                });
        }

        // Native Share Modal (Exact web ShareDialog.tsx layout & functionality)
        if let Some((share_title, share_url)) = self.share_modal.clone() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.share_modal = None;
            }
            let tok_opt = self
                .session
                .as_ref()
                .map(|s| s.access_token.clone())
                .filter(|t| !t.is_empty());
            let q = self.share_search.trim().to_lowercase();

            egui::Window::new(&share_title)
                .id(egui::Id::new("share_modal_window"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .fixed_size(Vec2::new(460.0, 490.0))
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(
                            "Send in Nebron first to chats or server channels, or copy & share externally.",
                        )
                        .size(11.5)
                        .color(colors::MUTED),
                    );
                    ui.add_space(8.0);

                    // Optional note
                    ui.add(
                        egui::TextEdit::singleline(&mut self.share_note)
                            .hint_text("Add a note (optional)…")
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(6.0);

                    // 2-tab switcher: Send to Chats | Send to Servers
                    egui::Frame::none()
                        .fill(colors::SURFACE)
                        .rounding(Rounding::same(8.0))
                        .inner_margin(Margin::same(3.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let half_w = (ui.available_width() - 6.0) * 0.5;
                            ui.horizontal(|ui| {
                                for (idx, lbl) in [(0u8, "Send to Chats"), (1, "Send to Servers")] {
                                    let active = self.share_tab == idx;
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(lbl)
                                                    .size(12.0)
                                                    .strong()
                                                    .color(if active {
                                                        colors::TEXT
                                                    } else {
                                                        colors::MUTED
                                                    }),
                                            )
                                            .fill(if active {
                                                colors::BG
                                            } else {
                                                Color32::TRANSPARENT
                                            })
                                            .stroke(Stroke::NONE)
                                            .min_size(Vec2::new(half_w, 28.0))
                                            .rounding(Rounding::same(6.0)),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        self.share_tab = idx;
                                    }
                                }
                            });
                        });
                    ui.add_space(6.0);

                    ui.add(
                        egui::TextEdit::singleline(&mut self.share_search)
                            .hint_text(if self.share_tab == 0 {
                                "Search people or groups…"
                            } else {
                                "Search servers…"
                            })
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(6.0);

                    // Scrollable destinations list
                    egui::Frame::none()
                        .fill(colors::BG)
                        .stroke(Stroke::new(1.0_f32, colors::BORDER))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(Margin::same(6.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::ScrollArea::vertical()
                                .id_salt("share_dest_scroll")
                                .max_height(175.0)
                                .show(ui, |ui| {
                                    if self.share_tab == 0 {
                                        let convs = self.conversations.clone();
                                        if convs.is_empty() {
                                            ui.vertical_centered(|ui| {
                                                ui.add_space(16.0);
                                                ui.label(
                                                    RichText::new("No conversations found.")
                                                        .size(12.0)
                                                        .color(colors::MUTED),
                                                );
                                            });
                                        }
                                        for c in convs {
                                            let title = c
                                                .name
                                                .clone()
                                                .filter(|s| !s.trim().is_empty())
                                                .unwrap_or_else(|| "Direct Message".to_string());
                                            if !q.is_empty()
                                                && !title.to_lowercase().contains(&q)
                                            {
                                                continue;
                                            }
                                            let sent = self.share_sent_ids.contains(&c.id);
                                            ui.horizontal(|ui| {
                                                self.draw_avatar(
                                                    ui,
                                                    c.avatar_url.as_deref(),
                                                    &title,
                                                    28.0,
                                                    ctx,
                                                );
                                                ui.label(RichText::new(&title).size(12.5).strong());
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        let lbl = if sent { "✓ Sent" } else { "Send" };
                                                        if ui
                                                            .add_enabled(
                                                                !sent && tok_opt.is_some(),
                                                                egui::Button::new(
                                                                    RichText::new(lbl)
                                                                        .size(11.5)
                                                                        .color(if sent {
                                                                            colors::EMERALD
                                                                        } else {
                                                                            colors::TEXT
                                                                        }),
                                                                )
                                                                .min_size(Vec2::new(62.0, 24.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            if let Some(tok) = &tok_opt {
                                                                let text = if self
                                                                    .share_note
                                                                    .trim()
                                                                    .is_empty()
                                                                {
                                                                    share_url.clone()
                                                                } else {
                                                                    format!(
                                                                        "{}\n{}",
                                                                        self.share_note.trim(),
                                                                        share_url
                                                                    )
                                                                };
                                                                let cid = format!(
                                                                    "share-{}",
                                                                    chrono::Utc::now()
                                                                        .timestamp_millis()
                                                                );
                                                                self.worker.send_message(
                                                                    self.api(),
                                                                    tok.clone(),
                                                                    c.id.clone(),
                                                                    cid,
                                                                    text,
                                                                    None,
                                                                    ctx.clone(),
                                                                );
                                                                self.share_sent_ids
                                                                    .insert(c.id.clone());
                                                                self.show_toast(&format!(
                                                                    "Sent to {}",
                                                                    title
                                                                ));
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(4.0);
                                        }
                                    } else {
                                        let spaces = self.spaces.clone();
                                        if spaces.is_empty() {
                                            ui.vertical_centered(|ui| {
                                                ui.add_space(16.0);
                                                ui.label(
                                                    RichText::new("No servers found.")
                                                        .size(12.0)
                                                        .color(colors::MUTED),
                                                );
                                            });
                                        }
                                        for sp in spaces {
                                            if !q.is_empty()
                                                && !sp.name.to_lowercase().contains(&q)
                                            {
                                                continue;
                                            }
                                            let expanded = self.share_expanded_space.as_deref()
                                                == Some(sp.id.as_str());
                                            if ui
                                                .selectable_label(
                                                    expanded,
                                                    format!(
                                                        "{}  {}",
                                                        if expanded { "▾" } else { "▸" },
                                                        sp.name
                                                    ),
                                                )
                                                .clicked()
                                            {
                                                if expanded {
                                                    self.share_expanded_space = None;
                                                } else {
                                                    self.share_expanded_space =
                                                        Some(sp.id.clone());
                                                    if !self.channels_by_space.contains_key(&sp.id)
                                                    {
                                                        if let Some(tok) = &tok_opt {
                                                            self.worker.load_channels(
                                                                self.api(),
                                                                tok.clone(),
                                                                sp.id.clone(),
                                                                ctx.clone(),
                                                            );
                                                        }
                                                    }
                                                }
                                            }
                                            if expanded {
                                                let chs = self
                                                    .channels_by_space
                                                    .get(&sp.id)
                                                    .cloned()
                                                    .unwrap_or_default();
                                                for ch in chs
                                                    .into_iter()
                                                    .filter(|c| c.kind != "voice")
                                                {
                                                    let Some(conv_id) = ch.conversation_id.clone()
                                                    else {
                                                        continue;
                                                    };
                                                    let sent =
                                                        self.share_sent_ids.contains(&conv_id);
                                                    ui.horizontal(|ui| {
                                                        ui.add_space(18.0);
                                                        ui.label(
                                                            RichText::new(format!("# {}", ch.name))
                                                                .size(12.0)
                                                                .color(colors::TEXT_SECONDARY),
                                                        );
                                                        ui.with_layout(
                                                            Layout::right_to_left(Align::Center),
                                                            |ui| {
                                                                if ui
                                                                    .add_enabled(
                                                                        !sent && tok_opt.is_some(),
                                                                        egui::Button::new(
                                                                            RichText::new(if sent {
                                                                                "✓ Sent"
                                                                            } else {
                                                                                "Send"
                                                                            })
                                                                            .size(11.0),
                                                                        ),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    if let Some(tok) = &tok_opt {
                                                                        let text = if self
                                                                            .share_note
                                                                            .trim()
                                                                            .is_empty()
                                                                        {
                                                                            share_url.clone()
                                                                        } else {
                                                                            format!(
                                                                                "{}\n{}",
                                                                                self.share_note
                                                                                    .trim(),
                                                                                share_url
                                                                            )
                                                                        };
                                                                        let cid = format!(
                                                                            "share-{}",
                                                                            chrono::Utc::now()
                                                                                .timestamp_millis()
                                                                        );
                                                                        self.worker.send_message(
                                                                            self.api(),
                                                                            tok.clone(),
                                                                            conv_id.clone(),
                                                                            cid,
                                                                            text,
                                                                            None,
                                                                            ctx.clone(),
                                                                        );
                                                                        self.share_sent_ids
                                                                            .insert(conv_id);
                                                                        self.show_toast(&format!(
                                                                            "Sent to #{}",
                                                                            ch.name
                                                                        ));
                                                                    }
                                                                }
                                                            },
                                                        );
                                                    });
                                                }
                                            }
                                        }
                                    }
                                });
                        });

                    ui.add_space(10.0);
                    ui.separator();
                    ui.label(RichText::new("Share link").size(11.5).color(colors::MUTED));
                    ui.horizontal(|ui| {
                        let mut ro_url = share_url.clone();
                        ui.add(
                            egui::TextEdit::singleline(&mut ro_url)
                                .desired_width(ui.available_width() - 96.0)
                                .interactive(false),
                        );
                        if ui
                            .button(RichText::new("Copy link").size(11.5))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            ui.output_mut(|o| {
                                o.copied_text = share_url.clone();
                            });
                            self.show_toast("Link copied");
                        }
                    });

                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Share externally").size(11.5).color(colors::MUTED),
                    );
                    let enc_url = share_url.replace(':', "%3A").replace('/', "%2F");
                    ui.horizontal(|ui| {
                        let btn_w = (ui.available_width() - 16.0) / 3.0;
                        if ui
                            .add(
                                egui::Button::new(RichText::new("WhatsApp").size(11.5))
                                    .min_size(Vec2::new(btn_w, 28.0)),
                            )
                            .clicked()
                        {
                            let _ = open::that(format!("https://wa.me/?text={}", enc_url));
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Telegram").size(11.5))
                                    .min_size(Vec2::new(btn_w, 28.0)),
                            )
                            .clicked()
                        {
                            let _ =
                                open::that(format!("https://t.me/share/url?url={}", enc_url));
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Twitter / X").size(11.5))
                                    .min_size(Vec2::new(btn_w, 28.0)),
                            )
                            .clicked()
                        {
                            let _ = open::that(format!(
                                "https://twitter.com/intent/tweet?url={}",
                                enc_url
                            ));
                        }
                    });

                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            self.share_modal = None;
                        }
                    });
                });
        }

        // Bottom-center Toast Notification
        if let Some((msg, shown_at)) = self.toast.clone() {
            if shown_at.elapsed().as_secs_f32() < 2.6 {
                ctx.request_repaint();
                egui::Area::new(egui::Id::new("toast_area"))
                    .order(egui::Order::Tooltip)
                    .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -24.0))
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(colors::SURFACE)
                            .stroke(Stroke::new(1.0_f32, colors::BORDER))
                            .rounding(Rounding::same(999.0))
                            .inner_margin(Margin::symmetric(16.0, 8.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(msg).size(12.5).color(colors::TEXT));
                            });
                    });
            } else {
                self.toast = None;
            }
        }

        // Ctrl+K Quick Switcher Modal
        if self.quick_switcher_open {
            egui::Window::new("Quick Switcher")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 90.0))
                .fixed_size(Vec2::new(420.0, 260.0))
                .show(ctx, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.quick_switcher_query)
                            .hint_text("Jump to route or space…")
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(6.0);
                    let q = self.quick_switcher_query.to_lowercase();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for r in Route::ALL {
                            if q.is_empty() || r.label().to_lowercase().contains(&q) {
                                if ui.selectable_label(false, format!("{}  {}", r.icon(), r.label())).clicked() {
                                    self.route = r.clone();
                                    self.quick_switcher_open = false;
                                }
                            }
                        }
                        let spaces = self.spaces.clone();
                        for s in spaces {
                            if !q.is_empty() && s.name.to_lowercase().contains(&q) {
                                if ui.selectable_label(false, format!("◫  {}", s.name)).clicked() {
                                    self.route = Route::Spaces;
                                    self.selected_space_id = Some(s.id.clone());
                                    self.quick_switcher_open = false;
                                }
                            }
                        }
                    });
                    if ui.button("Close (Esc)").clicked()
                        || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        self.quick_switcher_open = false;
                    }
                });
        }
    }
}
