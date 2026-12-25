use crate::api::{create_browser_pkce_auth, extract_code_from_input, NebronApi, PkceAuth};
use crate::cache::{clear_session, load_session, load_settings, save_session, save_settings, LocalCache};
use crate::models::{
    ChannelItem, ConversationItem, NativeSettings, PostItem, Route, SpaceItem, StoredSession,
    UserProfile,
};
use crate::theme::{apply_nebron_theme, colors};
use crate::widgets::{draw_feed_skeleton, draw_list_skeleton};
use crate::worker::{BackgroundWorker, TextureCache, WorkerEvent};
use egui::{Align, Color32, Layout, Margin, RichText, Rounding, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::time::Instant;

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
    feed_loading: bool,
    spaces: Vec<SpaceItem>,
    spaces_loading: bool,
    selected_space_id: Option<String>,
    channels_by_space: HashMap<String, Vec<ChannelItem>>,
    selected_channel_id: Option<String>,
    conversations: Vec<ConversationItem>,
    conversations_loading: bool,
    selected_conv_id: Option<String>,

    composer_text: String,
    sync_label: String,
    last_frame: Instant,
    fps_smooth: f32,
    settings_server_input: String,
}

impl NebronNativeApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_nebron_theme(&cc.egui_ctx);

        let settings = load_settings();
        let cache = LocalCache::open().expect("Failed to open local SQLite cache");
        let worker = BackgroundWorker::new(cache.clone());
        let session = load_session();

        // Instant 0 ms paint from SQLite disk cache!
        let cached_feed = cache.get_feed();
        let cached_spaces = cache.get_spaces();
        let cached_convs = cache.get_conversations();

        let feed_loading = cached_feed.is_empty();
        let spaces_loading = cached_spaces.is_empty();
        let conversations_loading = cached_convs.is_empty();
        let first_space = cached_spaces.first().map(|s| s.id.clone());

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
            feed_loading,
            spaces: cached_spaces,
            spaces_loading,
            selected_space_id: first_space,
            channels_by_space: HashMap::new(),
            selected_channel_id: None,
            conversations: cached_convs,
            conversations_loading,
            selected_conv_id: None,
            composer_text: String::new(),
            sync_label: "Warming cache…".to_string(),
            last_frame: Instant::now(),
            fps_smooth: 60.0,
        };

        if app.settings.preload_on_start {
            app.trigger_sync(&cc.egui_ctx);
        }
        app
    }

    fn api(&self) -> NebronApi {
        let base = self
            .session
            .as_ref()
            .map(|s| s.server_url.clone())
            .unwrap_or_else(|| self.settings.server_url.clone());
        NebronApi::new(base)
    }

    fn trigger_sync(&mut self, ctx: &egui::Context) {
        let Some(token) = self.session.as_ref().map(|s| s.access_token.clone()) else {
            self.sync_label = "Signed out".to_string();
            return;
        };
        self.sync_label = "Syncing…".to_string();
        self.worker.preload_all(self.api(), token.clone(), ctx.clone());
        if let Some(sid) = self.selected_space_id.clone() {
            self.worker.load_channels(self.api(), token, sid, ctx.clone());
        }
    }

    fn process_events(&mut self, ctx: &egui::Context) {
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
                        self.selected_channel_id = channels.first().map(|c| c.id.clone());
                    }
                    self.channels_by_space.insert(space_id, channels);
                }
                WorkerEvent::ConversationsLoaded(items) => {
                    if self.selected_conv_id.is_none() {
                        self.selected_conv_id = items.first().map(|c| c.id.clone());
                    }
                    self.conversations = items;
                    self.conversations_loading = false;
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
            Stroke::new(1.0, colors::INDIGO),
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
                        .stroke(Stroke::new(1.0, colors::BORDER))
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
                                    .stroke(Stroke::new(1.0, colors::DANGER))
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

    fn draw_home(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Home").size(20.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("↻ Refresh").clicked() {
                    self.trigger_sync(ctx);
                }
                ui.label(RichText::new(&self.sync_label).size(11.0).color(colors::MUTED));
            });
        });
        ui.add_space(6.0);

        // Native post composer card
        egui::Frame::none()
            .fill(colors::CARD)
            .stroke(Stroke::new(1.0, colors::BORDER))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(12.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::TextEdit::multiline(&mut self.composer_text)
                        .hint_text("What's happening?")
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .frame(false),
                );
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} / 500", self.composer_text.len()))
                            .size(11.0)
                            .color(colors::DIM),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let _ = ui.add_enabled(
                            !self.composer_text.trim().is_empty(),
                            egui::Button::new("Post").fill(colors::INDIGO),
                        );
                        ui.label(
                            RichText::new("Phase 4 wires live posting")
                                .size(10.5)
                                .color(colors::DIM),
                        );
                    });
                });
            });
        ui.add_space(12.0);

        if self.feed_loading && self.feed.is_empty() {
            draw_feed_skeleton(ui, 4);
            return;
        }

        if self.feed.is_empty() {
            egui::Frame::none()
                .fill(colors::CARD)
                .stroke(Stroke::new(1.0, colors::BORDER_SUBTLE))
                .rounding(Rounding::same(12.0))
                .inner_margin(Margin::same(24.0))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("No cached posts yet").strong());
                        ui.label(
                            RichText::new("Sign in with Zenuxs to sync your live feed into SQLite.")
                                .size(12.0)
                                .color(colors::MUTED),
                        );
                    });
                });
            return;
        }

        let posts = self.feed.clone();
        for post in posts {
            egui::Frame::none()
                .fill(colors::CARD)
                .stroke(Stroke::new(1.0, colors::BORDER_SUBTLE))
                .rounding(Rounding::same(12.0))
                .inner_margin(Margin::same(14.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let author = post.display_author();
                        self.draw_avatar(ui, post.avatar_url(), &author, 36.0, ctx);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&author).strong().size(13.5));
                                let handle = post.display_handle();
                                if !handle.is_empty() {
                                    ui.label(RichText::new(handle).size(11.5).color(colors::MUTED));
                                }
                            });
                            if let Some(ts) = &post.created_at {
                                ui.label(RichText::new(ts).size(10.5).color(colors::DIM));
                            }
                        });
                    });
                    if !post.content.trim().is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(&post.content).size(13.5).color(colors::TEXT_SECONDARY));
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("♥ {}", post.likes_count))
                                .size(11.5)
                                .color(colors::MUTED),
                        );
                        ui.label(
                            RichText::new(format!("💬 {}", post.comments_count))
                                .size(11.5)
                                .color(colors::MUTED),
                        );
                        ui.label(
                            RichText::new(format!("↗ {}", post.shares_count))
                                .size(11.5)
                                .color(colors::MUTED),
                        );
                    });
                });
            ui.add_space(10.0);
        }
    }

    fn draw_spaces(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(RichText::new("Spaces").size(20.0).strong());
        ui.add_space(6.0);

        if self.spaces_loading && self.spaces.is_empty() {
            draw_list_skeleton(ui, 6);
            return;
        }

        if self.spaces.is_empty() {
            ui.label(RichText::new("No spaces loaded yet.").color(colors::MUTED));
            return;
        }

        let spaces = self.spaces.clone();
        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                ui.label(RichText::new("YOUR SPACES").size(10.5).strong().color(colors::MUTED));
                ui.add_space(4.0);
                for s in &spaces {
                    let selected = self.selected_space_id.as_deref() == Some(s.id.as_str());
                    let resp = egui::Frame::none()
                        .fill(if selected { colors::INDIGO_SOFT } else { colors::CARD })
                        .stroke(Stroke::new(
                            1.0,
                            if selected { colors::INDIGO } else { colors::BORDER_SUBTLE },
                        ))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(Margin::same(10.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                self.draw_avatar(ui, s.icon_url.as_deref(), &s.name, 32.0, ctx);
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&s.name).strong().size(13.0));
                                    ui.label(
                                        RichText::new(format!("{} members", s.member_count))
                                            .size(11.0)
                                            .color(colors::MUTED),
                                    );
                                });
                            });
                        })
                        .response
                        .interact(Sense::click());
                    if resp.clicked() {
                        self.selected_space_id = Some(s.id.clone());
                        self.selected_channel_id = None;
                        if let Some(sess) = &self.session {
                            self.worker.load_channels(
                                self.api(),
                                sess.access_token.clone(),
                                s.id.clone(),
                                ctx.clone(),
                            );
                        }
                    }
                    ui.add_space(6.0);
                }
            });

            cols[1].vertical(|ui| {
                ui.label(RichText::new("CHANNELS").size(10.5).strong().color(colors::MUTED));
                ui.add_space(4.0);
                if let Some(sid) = &self.selected_space_id {
                    if let Some(channels) = self.channels_by_space.get(sid) {
                        for ch in channels {
                            let active = self.selected_channel_id.as_deref() == Some(ch.id.as_str());
                            let prefix = if ch.kind == "voice" { "🔊" } else { "#" };
                            if ui
                                .selectable_label(active, format!("{}  {}", prefix, ch.name))
                                .clicked()
                            {
                                self.selected_channel_id = Some(ch.id.clone());
                            }
                        }
                    } else {
                        draw_list_skeleton(ui, 4);
                    }
                }
            });
        });
    }

    fn draw_messages(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(RichText::new("Messages").size(20.0).strong());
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
        for c in convs {
            let title = c
                .name
                .clone()
                .unwrap_or_else(|| format!("Conversation {}", &c.id[..c.id.len().min(6)]));
            let selected = self.selected_conv_id.as_deref() == Some(c.id.as_str());
            let resp = egui::Frame::none()
                .fill(if selected { colors::SURFACE } else { colors::CARD })
                .stroke(Stroke::new(
                    1.0,
                    if selected { colors::INDIGO } else { colors::BORDER_SUBTLE },
                ))
                .rounding(Rounding::same(10.0))
                .inner_margin(Margin::same(10.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        self.draw_avatar(ui, c.avatar_url.as_deref(), &title, 34.0, ctx);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&title).strong().size(13.0));
                            if let Some(preview) = &c.last_message_preview {
                                ui.label(RichText::new(preview).size(11.5).color(colors::MUTED));
                            }
                        });
                        if c.unread_count > 0 {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!(" {} ", c.unread_count))
                                        .size(11.0)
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
            }
            ui.add_space(6.0);
        }
    }

    fn draw_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(RichText::new("Settings").size(20.0).strong());
        ui.add_space(8.0);

        let stats = self.cache.stats();
        egui::Frame::none()
            .fill(colors::CARD)
            .stroke(Stroke::new(1.0, colors::BORDER))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(16.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("High-Level Local Cache (SQLite + Disk Media)").strong());
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Feed posts: {}  ·  Spaces: {}  ·  Conversations: {}  ·  SQLite: {:.1} KB  ·  Media files: {} ({:.1} KB)",
                        stats.feed_entries,
                        stats.spaces_entries,
                        stats.conversations_entries,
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
            .stroke(Stroke::new(1.0, colors::BORDER))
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

    fn draw_phase_placeholder(&mut self, ui: &mut egui::Ui, title: &str, phase: &str) {
        ui.label(RichText::new(title).size(20.0).strong());
        ui.add_space(8.0);
        egui::Frame::none()
            .fill(colors::CARD)
            .stroke(Stroke::new(1.0, colors::BORDER))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(20.0))
            .show(ui, |ui| {
                ui.label(RichText::new(format!("Scheduled for {}", phase)).strong().color(colors::CYAN));
                ui.label(
                    RichText::new("Native shell, routing, SQLite cache, and shimmer skeleton loaders are wired and ready.")
                        .size(12.0)
                        .color(colors::MUTED),
                );
            });
        ui.add_space(12.0);
        draw_list_skeleton(ui, 3);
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
                    .stroke(Stroke::new(1.0, colors::BORDER_SUBTLE)),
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
                        if ui.add(btn).on_hover_text(&s.name).clicked() {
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
                    .stroke(Stroke::new(1.0, colors::BORDER_SUBTLE)),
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
                    let text = format!("{}   {}", r.icon(), r.label());
                    let btn = egui::Button::new(
                        RichText::new(text)
                            .size(13.0)
                            .color(if active { Color32::WHITE } else { colors::TEXT_SECONDARY }),
                    )
                    .fill(if active { colors::INDIGO_SOFT } else { Color32::TRANSPARENT })
                    .stroke(Stroke::new(
                        if active { 1.0 } else { 0.0 },
                        colors::INDIGO,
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
                        Route::Reels => self.draw_phase_placeholder(ui, "Reels", "Phase 5 (Media & Video)"),
                        Route::Live => self.draw_phase_placeholder(ui, "Live", "Phase 5 (Media & Video)"),
                        Route::Saved => self.draw_phase_placeholder(ui, "Saved", "Phase 4 (Social)"),
                        Route::Explore => self.draw_phase_placeholder(ui, "Explore", "Phase 4 (Social)"),
                        Route::Mentions => self.draw_phase_placeholder(ui, "Mentions", "Phase 3 (Spaces)"),
                        Route::Calls => self.draw_phase_placeholder(ui, "Calls", "Phase 6 (Voice & Video)"),
                        Route::Profile => self.draw_phase_placeholder(ui, "Profile", "Phase 4 (Social)"),
                    }
                });
            });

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
