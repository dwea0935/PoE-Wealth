//! Settings tab, authentication card, league/character dropdown popups, and tracking options.

use super::*;

impl PoeWealthApp {
    /// Shared onboarding banner with left vertical accent bar used by PoE 1 & PoE 2 Settings.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_settings_onboarding_banner(
        ui: &mut egui::Ui,
        avail_w: f32,
        mode: GameMode,
        title: &str,
        body: &str,
        btn_w: f32,
        render_cta: impl FnOnce(&mut egui::Ui, f32),
    ) {
        let theme = ModeTheme::for_mode(mode);
        let (fill, stroke_col, margin_l, margin_v, body_sz) = match mode {
            GameMode::Poe1 => (
                Color32::from_rgb(20, 23, 32),
                Color32::from_rgba_unmultiplied(214, 166, 72, 115),
                20,
                14,
                12.5,
            ),
            GameMode::Poe2 => (Color32::from_rgb(27, 20, 17), theme.accent_dim, 18, 12, 12.0),
        };
        let banner = egui::Frame::new()
            .fill(fill)
            .corner_radius(CornerRadius::same(4))
            .stroke(Stroke::new(1.0_f32, stroke_col))
            .inner_margin(Margin {
                left: margin_l,
                right: 16,
                top: margin_v,
                bottom: margin_v,
            })
            .show(ui, |ui| {
                let inner_banner_w = (avail_w - 38.0).max(240.0);
                let gap_x = 14.0_f32;
                let text_w = (inner_banner_w - btn_w - gap_x).max(160.0);
                ui.set_width(inner_banner_w);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap_x;
                    ui.allocate_ui_with_layout(
                        Vec2::new(text_w, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_width(text_w);
                            ui.label(
                                RichText::new(title)
                                    .font(Self::font_semibold(11.5))
                                    .color(theme.accent),
                            );
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(body)
                                        .font(FontId::proportional(body_sz))
                                        .color(TEXT_PRIMARY),
                                )
                                .wrap(),
                            );
                        },
                    );
                    render_cta(ui, btn_w);
                });
            });
        let br = banner.response.rect;
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(br.left() + 1.0, br.top() + 5.0),
                egui::pos2(br.left() + 4.0, br.bottom() - 5.0),
            ),
            CornerRadius::same(2),
            theme.accent,
        );
        ui.add_space(14.0);
    }

    /// Shared League & optional Character dropdown row for PoE 1 & PoE 2 Settings.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_settings_league_char_row(
        &mut self,
        ui: &mut egui::Ui,
        theme: ModeTheme,
        selected_league: &str,
        league_placeholder: bool,
        selected_char: &str,
        char_placeholder: bool,
        show_character: bool,
    ) {
        let lang = self.handle.state.lock().config.language;
        ui.add_space(16.0);
        let inner_w = ui.available_width();
        if !show_character {
            self.settings_char_open = false;
            self.settings_char_rect = egui::Rect::NOTHING;
            ui.label(
                RichText::new(t(lang, "settings.league"))
                    .font(Self::font_semibold(12.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(4.0);
            let trigger_w = (inner_w - 4.0).max(120.0);
            let (trig_rect, clicked) = Self::render_settings_dropdown_trigger(
                ui,
                trigger_w,
                selected_league,
                league_placeholder,
                self.settings_league_open,
                theme.accent,
                theme.accent_dim,
            );
            self.settings_league_rect = trig_rect;
            if clicked {
                self.settings_league_open = !self.settings_league_open;
            }
            return;
        }
        let half_w = ((inner_w - 12.0) / 2.0).floor().max(100.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.allocate_ui_with_layout(
                Vec2::new(half_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.label(
                        RichText::new(t(lang, "settings.league"))
                            .font(Self::font_semibold(12.0))
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(4.0);
                    let trigger_w = (half_w - 4.0).max(80.0);
                    let (trig_rect, clicked) = Self::render_settings_dropdown_trigger(
                        ui,
                        trigger_w,
                        selected_league,
                        league_placeholder,
                        self.settings_league_open,
                        theme.accent,
                        theme.accent_dim,
                    );
                    self.settings_league_rect = trig_rect;
                    if clicked {
                        self.settings_league_open = !self.settings_league_open;
                        if self.settings_league_open {
                            self.settings_char_open = false;
                        }
                    }
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(half_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.label(
                        RichText::new(t(lang, "settings.character"))
                            .font(Self::font_semibold(12.0))
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(4.0);
                    let trigger_w = (half_w - 4.0).max(80.0);
                    let (trig_rect, clicked) = Self::render_settings_dropdown_trigger(
                        ui,
                        trigger_w,
                        selected_char,
                        char_placeholder,
                        self.settings_char_open,
                        theme.accent,
                        theme.accent_dim,
                    );
                    self.settings_char_rect = trig_rect;
                    if clicked {
                        self.settings_char_open = !self.settings_char_open;
                        if self.settings_char_open {
                            self.settings_league_open = false;
                        }
                    }
                },
            );
        });
    }

    /// Shared `Client.txt` path field + Auto-detect button for PoE 1 & PoE 2 Settings.
    pub(super) fn render_settings_client_log_row(
        ui: &mut egui::Ui,
        lang: AppLanguage,
        label: &str,
        path: &mut String,
        hint: Option<&str>,
        dirty: &mut bool,
        auto_detect: impl FnOnce() -> Option<std::path::PathBuf>,
    ) {
        ui.add_space(14.0);
        ui.label(
            RichText::new(label)
                .font(Self::font_semibold(12.0))
                .color(TEXT_PRIMARY),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(t(lang, "settings.auto_detect"))
                            .min_size(Vec2::new(88.0, 24.0)),
                    )
                    .clicked()
                {
                    if let Some(p) = auto_detect() {
                        *path = p.to_string_lossy().into_owned();
                        *dirty = true;
                    }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let resp = ui.add(egui::TextEdit::singleline(path).desired_width(f32::INFINITY));
                    if let Some(h) = hint {
                        paint_faded_input_hint(ui, &resp, path.is_empty(), h, 12.0, 6.0);
                    }
                    if resp.changed() {
                        *dirty = true;
                    }
                });
            });
        });
    }

    /// Shared 1-click live Language selector (`English | Українська | Русский`) for PoE 1 & PoE 2 Settings.
    pub(super) fn render_settings_language_row(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        accent: Color32,
        accent_dim: Color32,
    ) {
        let cur = state.config.language;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(t(cur, "lang.label"))
                    .font(FontId::proportional(12.0))
                    .color(TEXT_SECONDARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for &lang_opt in AppLanguage::ALL.iter().rev() {
                    let active = cur == lang_opt;
                    let fill = if active {
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 28)
                    } else {
                        BG_CARD_ALT
                    };
                    let stroke = if active { accent_dim } else { BORDER_SUBTLE };
                    let fg = if active { accent } else { TEXT_SECONDARY };
                    let btn = egui::Button::new(
                        RichText::new(lang_opt.native_name())
                            .font(if active {
                                Self::font_semibold(11.0)
                            } else {
                                FontId::proportional(11.0)
                            })
                            .color(fg),
                    )
                    .fill(fill)
                    .stroke(Stroke::new(1.0_f32, stroke))
                    .corner_radius(CornerRadius::same(3))
                    .min_size(Vec2::new(66.0, 22.0));
                    if ui.add(btn).clicked() && !active {
                        self.draft_cfg.language = lang_opt;
                        self.handle.send(TrackerCommand::SetLanguage(lang_opt));
                    }
                }
            });
        });
    }

    /// Shared Disconnect Account / Confirm Reset footer for PoE 1 & PoE 2 Settings.
    pub(super) fn render_settings_disconnect_section(
        &mut self,
        ui: &mut egui::Ui,
        hover_tip: &str,
        confirm_prompt: &str,
    ) {
        let lang = self.handle.state.lock().config.language;
        ui.add_space(14.0);
        ui.separator();
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if !self.disconnect_confirm {
                ui.label(
                    RichText::new(t(lang, "settings.disconnect_title"))
                        .font(FontId::proportional(11.0))
                        .color(TEXT_MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let disc_btn = egui::Button::new(
                        RichText::new(t(lang, "settings.disconnect_account"))
                            .font(Self::font_semibold(11.5))
                            .color(ACCENT_RED),
                    )
                    .fill(BG_CARD_ALT)
                    .stroke(Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(224, 108, 117, 130),
                    ))
                    .min_size(Vec2::new(136.0, 28.0));
                    if ui.add(disc_btn).on_hover_text(hover_tip).clicked() {
                        self.disconnect_confirm = true;
                    }
                });
            } else {
                ui.label(
                    RichText::new(confirm_prompt)
                        .font(Self::font_semibold(11.5))
                        .color(ACCENT_RED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let confirm_btn = egui::Button::new(
                        RichText::new(t(lang, "settings.confirm_reset"))
                            .font(Self::font_semibold(11.5))
                            .color(Color32::from_rgb(250, 240, 240)),
                    )
                    .fill(Color32::from_rgb(168, 52, 62))
                    .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                    .min_size(Vec2::new(104.0, 28.0));
                    if ui.add(confirm_btn).clicked() {
                        self.disconnect_confirm = false;
                        self.handle.send(TrackerCommand::DisconnectAccount);
                    }
                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::Button::new(t(lang, "common.cancel"))
                                .min_size(Vec2::new(62.0, 28.0)),
                        )
                        .clicked()
                    {
                        self.disconnect_confirm = false;
                    }
                });
            }
        });
    }

    /// Shared `OVERVIEW CURRENCY RATES (N/3 PAIRS)` configurator block for PoE 1 & PoE 2 Settings.
    pub(super) fn render_settings_rates_section(
        ui: &mut egui::Ui,
        lang: AppLanguage,
        pairs: &mut Vec<CurrencyRatePair>,
        currency_names: &[String],
        id_prefix: &str,
        default_pairs: impl FnOnce() -> Vec<CurrencyRatePair>,
        next_pair: impl FnOnce(usize) -> CurrencyRatePair,
    ) -> bool {
        let mut rates_changed = false;
        let cnt_s = pairs.len().to_string();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tf(lang, "settings.rates_header", &[("count", &cnt_s)]))
                    .font(Self::font_semibold(10.0))
                    .color(TEXT_MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(t(lang, "common.reset")).clicked() {
                    *pairs = default_pairs();
                    rates_changed = true;
                }
                if pairs.len() < 3 && ui.small_button(t(lang, "settings.add_short")).clicked() {
                    pairs.push(next_pair(pairs.len()));
                    rates_changed = true;
                }
            });
        });
        ui.add_space(6.0);
        let row_w = ui.available_width();
        if Self::render_currency_rate_pair_rows(
            ui,
            lang,
            pairs,
            currency_names,
            id_prefix,
            row_w,
            5.0,
            28.0,
            18.0,
            4.0,
        ) {
            rates_changed = true;
        }
        rates_changed
    }

    pub(super) fn render_settings(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        let lang = state.config.language;
        let outer_avail_w = ui.available_width().max(320.0);
        ui.vertical(|ui| {
            let avail_w = outer_avail_w.min(ui.available_width()).floor().max(300.0);
            let gap = 16.0;

            // First-start onboarding prompt when no Path of Exile account is bound yet
            if !state.is_account_bound() {
                let busy = state.busy_message.is_some();
                let mut launch_login = false;
                Self::render_settings_onboarding_banner(
                    ui,
                    avail_w,
                    GameMode::Poe1,
                    t(lang, "settings.onboard_title"),
                    t(lang, "settings.onboard_body"),
                    178.0,
                    |ui, btn_w| {
                        let cta_btn = egui::Button::new(
                            RichText::new(t(lang, "settings.sign_in_poe"))
                                .font(Self::font_semibold(12.0))
                                .color(if busy {
                                    TEXT_MUTED
                                } else {
                                    Color32::from_rgb(16, 18, 24)
                                }),
                        )
                        .fill(if busy { BG_CARD_ALT } else { ACCENT_GOLD })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if busy {
                                BORDER_SUBTLE
                            } else {
                                Color32::from_rgb(252, 224, 148)
                            },
                        ))
                        .corner_radius(CornerRadius::same(3))
                        .min_size(Vec2::new(btn_w, 34.0));
                        if ui.add_enabled(!busy, cta_btn).clicked() {
                            launch_login = true;
                        }
                    },
                );
                if launch_login {
                    self.handle.send(TrackerCommand::LaunchWebLogin);
                }
            }

            let two_col = avail_w >= 760.0;
            let col_w = if two_col {
                ((avail_w - gap) / 2.0).floor()
            } else {
                avail_w.floor()
            };

            if two_col {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    self.render_settings_auth_card(ui, state, col_w, 420.0);
                    self.render_settings_tracking_card(ui, state, col_w, 420.0);
                });
            } else {
                self.render_settings_auth_card(ui, state, col_w, 0.0);
                ui.add_space(gap);
                self.render_settings_tracking_card(ui, state, col_w, 0.0);
            }

            ui.add_space(14.0);
            self.render_about_footer_bar(ui, state);
        });
    }


    pub(super) fn render_settings_auth_card(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        col_w: f32,
        min_h: f32,
    ) {
        let lang = state.config.language;
        // Left column: Account & Auth
        column_card(ui, col_w, min_h, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t(lang, "settings.account_auth"))
                        .font(Self::font_semibold(10.5))
                        .color(TEXT_MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let badge = if state.poesessid_configured {
                        RichText::new(t(lang, "common.connected"))
                            .font(Self::font_mono_bold(10.0))
                            .color(ACCENT_GREEN)
                    } else {
                        RichText::new(t(lang, "common.not_signed_in"))
                            .font(Self::font_mono_bold(10.0))
                            .color(ACCENT_AMBER)
                    };
                    ui.label(badge);
                });
            });
            ui.add_space(12.0);

            // Primary in-app WebKit login button (Steam / email / 2FA)
            let busy = state.busy_message.is_some();
            let login_label = if state.poesessid_configured {
                t(lang, "settings.reauth_poe")
            } else {
                t(lang, "settings.sign_in_poe")
            };
            let login_btn = egui::Button::new(
                RichText::new(login_label)
                    .font(Self::font_semibold(12.5))
                    .color(if busy { TEXT_MUTED } else { ACCENT_GOLD }),
            )
            .fill(BG_CARD_ALT)
            .stroke(Stroke::new(
                1.0_f32,
                if busy { BORDER_SUBTLE } else { ACCENT_GOLD_DIM },
            ))
            .corner_radius(CornerRadius::same(3))
            .min_size(Vec2::new(ui.available_width(), 34.0));
            if ui.add_enabled(!busy, login_btn).clicked() {
                self.handle.send(TrackerCommand::LaunchWebLogin);
            }
            ui.add_space(4.0);
            #[cfg(target_os = "windows")]
            let login_hint = t(lang, "settings.ephemeral_win");
            #[cfg(not(target_os = "windows"))]
            let login_hint = t(lang, "settings.ephemeral_linux");
            ui.add(
                egui::Label::new(
                    RichText::new(login_hint)
                        .font(FontId::proportional(10.5))
                        .color(TEXT_MUTED),
                )
                .wrap(),
            );

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(10.0);

            ui.label(
                RichText::new(t(lang, "settings.account_name"))
                    .font(Self::font_semibold(12.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(4.0);
            let acct_resp = ui.add(
                egui::TextEdit::singleline(&mut self.draft_cfg.account_name)
                    .desired_width(f32::INFINITY),
            );
            paint_faded_input_hint(
                ui,
                &acct_resp,
                self.draft_cfg.account_name.is_empty(),
                t(lang, "settings.account_placeholder"),
                12.5,
                6.0,
            );
            if acct_resp.changed() {
                self.settings_dirty = true;
            }

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t(lang, "settings.manual_poesessid"))
                        .font(Self::font_semibold(11.5))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let badge = if state.poesessid_configured {
                        RichText::new(t(lang, "common.stored"))
                            .font(Self::font_mono_bold(10.0))
                            .color(ACCENT_GREEN)
                    } else {
                        RichText::new(t(lang, "common.optional"))
                            .font(Self::font_mono_bold(10.0))
                            .color(TEXT_MUTED)
                    };
                    ui.label(badge);
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(if self.show_poesessid {
                                t(lang, "common.hide")
                            } else {
                                t(lang, "common.show")
                            })
                            .min_size(Vec2::new(56.0, 24.0)),
                        )
                        .clicked()
                    {
                        self.show_poesessid = !self.show_poesessid;
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.draft_poesessid)
                                .password(!self.show_poesessid)
                                .desired_width(f32::INFINITY),
                        );
                        paint_faded_input_hint(
                            ui,
                            &resp,
                            self.draft_poesessid.is_empty(),
                            if state.poesessid_configured {
                                t(lang, "settings.poesessid_stored_hint")
                            } else {
                                t(lang, "settings.poesessid_paste_hint")
                            },
                            12.5,
                            6.0,
                        );
                        if resp.changed() {
                            self.settings_dirty = true;
                        }
                    });
                });
            });

            let selected_league = if self.draft_cfg.league.trim().is_empty() {
                t(lang, "settings.select_league").to_string()
            } else {
                self.draft_cfg.league.clone()
            };
            let league_placeholder = self.draft_cfg.league.trim().is_empty();
            let has_league_chars = state
                .characters
                .iter()
                .any(|c| c.league.eq_ignore_ascii_case(&self.draft_cfg.league));
            let (selected_char, char_placeholder) = if !self.draft_cfg.character_name.is_empty() {
                (self.draft_cfg.character_name.clone(), false)
            } else if state.characters.is_empty() {
                (t(lang, "settings.load_characters_ell").to_string(), true)
            } else if !has_league_chars {
                (
                    tf(
                        lang,
                        "settings.no_league_chars",
                        &[("league", &self.draft_cfg.league)],
                    ),
                    true,
                )
            } else {
                (t(lang, "settings.select_character").to_string(), true)
            };
            self.render_settings_league_char_row(
                ui,
                ModeTheme::poe1(),
                &selected_league,
                league_placeholder,
                &selected_char,
                char_placeholder,
                !self.active_visibility().settings_character_selector.is_hidden,
            );

            Self::render_settings_client_log_row(
                ui,
                lang,
                t(lang, "settings.client_log_path"),
                &mut self.draft_cfg.client_log_path,
                None,
                &mut self.settings_dirty,
                guess_client_log_path,
            );

            ui.add_space(18.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                let save_btn = egui::Button::new(
                    RichText::new(t(lang, "settings.save_settings"))
                        .font(Self::font_semibold(12.0))
                        .color(ACCENT_GOLD),
                )
                .fill(BG_CARD_ALT)
                .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                .min_size(Vec2::new(108.0, 30.0));
                if ui.add(save_btn).clicked() {
                    let new_sess = (!self.draft_poesessid.trim().is_empty())
                        .then(|| self.draft_poesessid.clone());
                    self.handle.send(TrackerCommand::SaveSettings {
                        config: self.draft_cfg.clone(),
                        new_poesessid: new_sess,
                    });
                    self.draft_poesessid.clear();
                    self.settings_dirty = false;
                }

                if ui
                    .add_sized(
                        Vec2::new(112.0, 30.0),
                        egui::Button::new(t(lang, "settings.load_characters")),
                    )
                    .clicked()
                {
                    self.handle.send(TrackerCommand::FetchCharacters);
                }
                if ui
                    .add_sized(
                        Vec2::new(110.0, 30.0),
                        egui::Button::new(t(lang, "settings.load_stash_tabs")),
                    )
                    .clicked()
                {
                    self.handle.send(TrackerCommand::FetchStashTabList);
                }
            });

            if state.poesessid_configured || !state.config.account_name.trim().is_empty() {
                self.render_settings_disconnect_section(
                    ui,
                    t(lang, "settings.disconnect_tip"),
                    t(lang, "settings.disconnect_confirm"),
                );
            }
        });
    }

    pub(super) fn render_settings_dropdown_trigger(
        ui: &mut egui::Ui,
        width: f32,
        label: &str,
        muted: bool,
        is_open: bool,
        accent: Color32,
        accent_dim: Color32,
    ) -> (egui::Rect, bool) {
        let h = 28.0_f32;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, h), egui::Sense::click());
        let active = is_open || resp.hovered();
        let fill = if active {
            Color32::from_rgb(24, 28, 39)
        } else {
            BG_CARD_ALT
        };
        let stroke = if is_open {
            accent
        } else if resp.hovered() {
            accent_dim
        } else {
            BORDER_SUBTLE
        };
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(3),
            fill,
            Stroke::new(1.0_f32, stroke),
            egui::StrokeKind::Inside,
        );

        let text_col = if muted { TEXT_MUTED } else { TEXT_PRIMARY };
        let mut job = egui::text::LayoutJob::single_section(
            label.to_string(),
            egui::TextFormat {
                font_id: FontId::proportional(12.0),
                color: text_col,
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: (rect.width() - 30.0).max(24.0),
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let galley = p.layout_job(job);
        ui.painter_at(rect.shrink2(Vec2::new(6.0, 2.0))).galley(
            egui::pos2(rect.left() + 9.0, rect.center().y - galley.size().y * 0.5),
            galley,
            text_col,
        );

        // Crisp vector chevron on the right (flips smoothly when open)
        let cx = rect.right() - 12.0;
        let cy = rect.center().y;
        let chev_col = if active { accent } else { TEXT_SECONDARY };
        let (dy_top, dy_bot) = if is_open { (2.0, -2.0) } else { (-2.0, 2.0) };
        p.line_segment(
            [
                egui::pos2(cx - 3.5, cy + dy_top),
                egui::pos2(cx, cy + dy_bot),
            ],
            Stroke::new(1.4_f32, chev_col),
        );
        p.line_segment(
            [
                egui::pos2(cx, cy + dy_bot),
                egui::pos2(cx + 3.5, cy + dy_top),
            ],
            Stroke::new(1.4_f32, chev_col),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        (rect, resp.clicked())
    }

    /// Configures the same thin semi-transparent floating scrollbar used by the top-left character dropdown.
    pub(super) fn apply_compact_popup_scroll_style(ui: &mut egui::Ui) {
        let sc = &mut ui.style_mut().spacing.scroll;
        sc.floating = true;
        sc.bar_width = 5.0;
        sc.floating_width = 4.0;
        sc.floating_allocated_width = 12.0;
        sc.bar_inner_margin = 5.0;
        sc.bar_outer_margin = 2.0;
        sc.handle_min_length = 20.0;
        sc.foreground_color = true;
        sc.dormant_background_opacity = 0.0;
        sc.active_background_opacity = 0.0;
        sc.interact_background_opacity = 0.25;
        sc.dormant_handle_opacity = 0.45;
        sc.active_handle_opacity = 0.72;
        sc.interact_handle_opacity = 0.96;

        let acc = ui.visuals().selection.stroke.color;
        let vis = ui.visuals_mut();
        vis.extreme_bg_color = Color32::TRANSPARENT;
        vis.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(148, 160, 180, 72);
        vis.widgets.inactive.bg_stroke = Stroke::NONE;
        vis.widgets.hovered.bg_fill =
            Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 145);
        vis.widgets.hovered.bg_stroke = Stroke::NONE;
        vis.widgets.active.bg_fill =
            Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 200);
        vis.widgets.active.bg_stroke = Stroke::NONE;
    }

    pub(super) fn render_settings_league_popup(&mut self, ctx: &egui::Context, state: &TrackerState) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.settings_league_open = false;
            return;
        }
        let trig = self.settings_league_rect;
        if !trig.is_positive() {
            self.settings_league_open = false;
            return;
        }

        let is_poe2 = self.game_mode == GameMode::Poe2;
        let accent = if is_poe2 { POE2_ACCENT } else { ACCENT_GOLD };
        let chars_slice = if is_poe2 {
            state.poe2_characters.as_slice()
        } else {
            state.characters.as_slice()
        };
        let avail_leagues = if is_poe2 {
            state.poe2_available_leagues.as_slice()
        } else {
            state.available_leagues.as_slice()
        };
        let current_league = if is_poe2 {
            self.draft_cfg.poe2_league.clone()
        } else {
            self.draft_cfg.league.clone()
        };

        // Show ONLY enumerated leagues where the player has >= 1 character when characters are loaded,
        // sorted strictly by relevance; fall back to available_leagues before login / character sync.
        let dropdown_leagues: Vec<(String, usize)> = if !chars_slice.is_empty() {
            let mut filtered: Vec<(String, usize)> = avail_leagues
                .iter()
                .filter_map(|l| {
                    let cnt = chars_slice
                        .iter()
                        .filter(|c| c.league.eq_ignore_ascii_case(l))
                        .count();
                    (cnt > 0).then(|| (l.clone(), cnt))
                })
                .collect();
            if filtered.is_empty() {
                filtered = avail_leagues.iter().map(|l| (l.clone(), 0)).collect();
            }
            filtered
        } else {
            avail_leagues.iter().map(|l| (l.clone(), 0)).collect()
        };

        const MAX_VISIBLE: usize = 6;
        const ROW_H: f32 = 26.0;
        let popup_w = trig.width().max(180.0);
        let needs_scroll = dropdown_leagues.len() > MAX_VISIBLE;
        let visible_rows = dropdown_leagues.len().clamp(1, MAX_VISIBLE);
        let list_h = visible_rows as f32 * ROW_H;
        let est_h = list_h + 10.0;
        let screen = ctx.screen_rect();
        let anchor_y = if trig.bottom() + 4.0 + est_h <= screen.bottom() - 8.0 {
            trig.bottom() + 4.0
        } else {
            (trig.top() - 4.0 - est_h).max(screen.top() + 8.0)
        };
        let anchor = egui::pos2(trig.left(), anchor_y);

        let mut picked: Option<String> = None;

        // Exact same clean borderless Area as the top-left character picker!
        let area_resp = egui::Area::new(egui::Id::new("settings_league_floating_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor)
            .fade_in(false)
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(15, 19, 27, 250))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(4))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 22,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 165),
                    })
                    .inner_margin(Margin::symmetric(5, 5))
                    .show(ui, |ui| {
                        ui.set_min_width(popup_w - 10.0);
                        ui.set_max_width(popup_w - 10.0);
                        Self::apply_compact_popup_scroll_style(ui);

                        let vis_mode = if needs_scroll {
                            egui::scroll_area::ScrollBarVisibility::AlwaysVisible
                        } else {
                            egui::scroll_area::ScrollBarVisibility::AlwaysHidden
                        };
                        egui::ScrollArea::vertical()
                            .id_salt("settings_league_popup_scroll")
                            .min_scrolled_height(list_h)
                            .max_height(list_h)
                            .auto_shrink([false, false])
                            .scroll_bar_visibility(vis_mode)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let row_w = ui.available_width().max(100.0);
                                for (l, char_cnt) in &dropdown_leagues {
                                    let is_cur = l.eq_ignore_ascii_case(&current_league);
                                    let (row_r, resp) = ui.allocate_exact_size(
                                        Vec2::new(row_w, ROW_H),
                                        egui::Sense::click(),
                                    );
                                    if is_cur {
                                        ui.painter().rect_filled(
                                            row_r,
                                            CornerRadius::same(3),
                                            Color32::from_rgba_unmultiplied(
                                                accent.r(),
                                                accent.g(),
                                                accent.b(),
                                                28,
                                            ),
                                        );
                                    } else if resp.hovered() {
                                        ui.painter().rect_filled(
                                            row_r,
                                            CornerRadius::same(3),
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 13),
                                        );
                                    }

                                    let menu_label = if *char_cnt > 0 {
                                        format!("{l} ({char_cnt})")
                                    } else {
                                        l.clone()
                                    };
                                    let col = if is_cur { accent } else { TEXT_PRIMARY };
                                    let font = if is_cur {
                                        Self::font_semibold(12.0)
                                    } else {
                                        FontId::proportional(12.0)
                                    };
                                    let mut job = egui::text::LayoutJob::single_section(
                                        menu_label,
                                        egui::TextFormat {
                                            font_id: font,
                                            color: col,
                                            ..Default::default()
                                        },
                                    );
                                    job.wrap = egui::text::TextWrapping {
                                        max_width: (row_r.width() - 16.0).max(40.0),
                                        max_rows: 1,
                                        break_anywhere: true,
                                        overflow_character: Some('…'),
                                    };
                                    let galley = ui.painter().layout_job(job);
                                    ui.painter_at(row_r).galley(
                                        egui::pos2(
                                            row_r.left() + 8.0,
                                            row_r.center().y - galley.size().y * 0.5,
                                        ),
                                        galley,
                                        col,
                                    );
                                    if resp.clicked() {
                                        picked = Some(l.clone());
                                    }
                                }
                            });
                    });
            });

        if let Some(chosen) = picked {
            self.settings_league_open = false;
            if is_poe2 {
                if !chosen.eq_ignore_ascii_case(&self.draft_cfg.poe2_league) {
                    self.draft_cfg.poe2_league = chosen.clone();
                    let in_new_league = state.poe2_characters.iter().any(|c| {
                        c.name == self.draft_cfg.poe2_character_name
                            && c.league.eq_ignore_ascii_case(&chosen)
                    });
                    if !in_new_league {
                        self.draft_cfg.poe2_character_name = state
                            .poe2_characters
                            .iter()
                            .filter(|c| c.league.eq_ignore_ascii_case(&chosen))
                            .max_by_key(|c| c.level)
                            .map(|c| c.name.clone())
                            .unwrap_or_default();
                    }
                    self.handle.send(TrackerCommand::SelectPoe2League(chosen));
                }
            } else if !chosen.eq_ignore_ascii_case(&self.draft_cfg.league) {
                self.draft_cfg.league = chosen.clone();
                self.settings_dirty = true;
                let in_new_league = state.characters.iter().any(|c| {
                    c.name == self.draft_cfg.character_name
                        && c.league.eq_ignore_ascii_case(&chosen)
                });
                if !in_new_league {
                    self.draft_cfg.character_name = state
                        .characters
                        .iter()
                        .filter(|c| c.league.eq_ignore_ascii_case(&chosen))
                        .max_by_key(|c| c.level)
                        .map(|c| c.name.clone())
                        .unwrap_or_default();
                }
            }
        } else {
            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !area_resp.response.rect.contains(p) && !trig.contains(p))
            });
            if clicked_outside {
                self.settings_league_open = false;
            }
        }
    }

    pub(super) fn render_settings_char_popup(&mut self, ctx: &egui::Context, state: &TrackerState) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.settings_char_open = false;
            return;
        }
        let trig = self.settings_char_rect;
        if !trig.is_positive() {
            self.settings_char_open = false;
            return;
        }

        let is_poe2 = self.game_mode == GameMode::Poe2;
        let chars_slice = if is_poe2 {
            state.poe2_characters.as_slice()
        } else {
            state.characters.as_slice()
        };
        let target_league = if is_poe2 {
            self.draft_cfg.poe2_league.as_str()
        } else {
            self.draft_cfg.league.as_str()
        };
        let current_char = if is_poe2 {
            self.draft_cfg.poe2_character_name.as_str()
        } else {
            self.draft_cfg.character_name.as_str()
        };

        let league_count = chars_slice
            .iter()
            .filter(|c| c.league.eq_ignore_ascii_case(target_league))
            .count();

        const MAX_VISIBLE: usize = 6;
        const ROW_H: f32 = 26.0;
        let popup_w = trig.width().max(210.0);
        let visible_rows = league_count.clamp(1, MAX_VISIBLE);
        let list_h = visible_rows as f32 * ROW_H;
        let est_h = list_h + 10.0;
        let screen = ctx.screen_rect();
        let anchor_y = if trig.bottom() + 4.0 + est_h <= screen.bottom() - 8.0 {
            trig.bottom() + 4.0
        } else {
            (trig.top() - 4.0 - est_h).max(screen.top() + 8.0)
        };
        let anchor = egui::pos2(trig.left(), anchor_y);

        let lang = state.config.language;
        let mut picked_char: Option<String> = None;
        let mut request_fetch = false;
        let empty_lbl = if is_poe2 {
            tf(
                lang,
                "settings.no_poe2_chars_in_league_named",
                &[("league", target_league)],
            )
        } else {
            tf(
                lang,
                "settings.no_chars_in_league_named",
                &[("league", target_league)],
            )
        };

        let area_resp = egui::Area::new(egui::Id::new("settings_char_floating_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor)
            .fade_in(false)
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(15, 19, 27, 250))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(4))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 22,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 165),
                    })
                    .inner_margin(Margin::symmetric(5, 5))
                    .show(ui, |ui| {
                        ui.set_min_width(popup_w - 10.0);
                        ui.set_max_width(popup_w - 10.0);
                        let (picked, fetch) = Self::render_character_picker_list(
                            ui,
                            chars_slice,
                            target_league,
                            current_char,
                            if is_poe2 {
                                "poe2_settings_char_popup_scroll"
                            } else {
                                "settings_char_popup_scroll"
                            },
                            MAX_VISIBLE,
                            ROW_H,
                            3,
                            (popup_w - 10.0).max(100.0),
                            &empty_lbl,
                            if is_poe2 {
                                if state.oauth_connected {
                                    t(lang, "header.load_poe2_chars_ggg")
                                } else {
                                    t(lang, "settings.connect_oauth_load_chars")
                                }
                            } else {
                                t(lang, "header.load_chars_ggg")
                            },
                            !is_poe2 || state.oauth_connected,
                            if is_poe2 { POE2_ACCENT } else { ACCENT_GOLD },
                        );
                        picked_char = picked;
                        request_fetch = fetch;
                    });
            });

        if let Some(chosen) = picked_char {
            self.settings_char_open = false;
            if is_poe2 {
                if chosen != self.draft_cfg.poe2_character_name {
                    self.draft_cfg.poe2_character_name = chosen.clone();
                    self.handle
                        .send(TrackerCommand::SelectPoe2Character(chosen));
                }
            } else if chosen != self.draft_cfg.character_name {
                self.draft_cfg.character_name = chosen;
                self.settings_dirty = true;
            }
        } else if request_fetch {
            self.settings_char_open = false;
            if is_poe2 {
                self.handle.send(TrackerCommand::FetchPoe2Characters);
            } else {
                self.handle.send(TrackerCommand::FetchCharacters);
            }
        } else {
            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !area_resp.response.rect.contains(p) && !trig.contains(p))
            });
            if clicked_outside {
                self.settings_char_open = false;
            }
        }
    }

    pub(super) fn render_settings_tracking_card(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        col_w: f32,
        min_h: f32,
    ) {
        let lang = state.config.language;
        // Right column: Tracking & Stash Tabs
        column_card(ui, col_w, min_h, |ui| {
            ui.label(
                RichText::new(t(lang, "settings.tracking_stash_tabs"))
                    .font(Self::font_semibold(10.5))
                    .color(TEXT_MUTED),
            );
            ui.add_space(12.0);

            self.render_settings_language_row(ui, state, ACCENT_GOLD, ACCENT_GOLD_DIM);
            ui.add_space(10.0);

            let playable_cnt = state
                .stash_tabs
                .iter()
                .filter(|t| !t.hidden && !t.tab_type.eq_ignore_ascii_case("Folder"))
                .count();
            let checked_cnt = state.config.tracked_tab_ids.len();
            let chk_s = checked_cnt.to_string();
            let tot_s = playable_cnt.to_string();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tf(
                        lang,
                        "settings.queried_tabs_row",
                        &[("checked", &chk_s), ("total", &tot_s)],
                    ))
                    .font(FontId::proportional(12.0))
                    .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            RichText::new(t(lang, "common.configure"))
                                .font(FontId::proportional(11.5))
                                .color(ACCENT_GOLD),
                        )
                        .on_hover_text(t(lang, "settings.configure_tabs_tip"))
                        .clicked()
                    {
                        self.switch_tab(NavTab::Inventory);
                    }
                });
            });
            ui.add_space(12.0);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t(lang, "settings.min_item_value"))
                        .font(FontId::proportional(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.draft_cfg.min_item_chaos)
                                .range(0.0..=500.0)
                                .speed(0.5)
                                .suffix(" c"),
                        )
                        .changed()
                    {
                        self.settings_dirty = true;
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t(lang, "settings.auto_snapshot_interval"))
                        .font(FontId::proportional(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.draft_cfg.auto_snapshot_mins)
                                    .range(0..=180)
                                    .suffix(" min"),
                            )
                            .on_hover_text(t(lang, "settings.auto_snapshot_tip"))
                            .changed()
                        {
                            self.settings_dirty = true;
                        }
                    },
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t(lang, "settings.auto_price_interval"))
                        .font(FontId::proportional(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.draft_cfg.auto_price_refresh_mins)
                                .range(0..=60)
                                .suffix(" min"),
                        )
                        .changed()
                    {
                        self.settings_dirty = true;
                    }
                });
            });

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(10.0);

            // Overview Currency Rates configurator (full currency names, 1-3 pairs)
            let (mut pairs, currency_names) = Self::collect_rate_pairs_and_names(state);
            if Self::render_settings_rates_section(
                ui,
                lang,
                &mut pairs,
                &currency_names,
                "set_rate",
                default_currency_rate_pairs,
                Self::next_default_currency_pair,
            ) {
                self.draft_cfg.currency_rate_pairs = pairs.clone();
                self.handle
                    .send(TrackerCommand::UpdateCurrencyRatePairs(pairs));
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button(t(lang, "snapshots.compact_db"))
                        .on_hover_text(t(lang, "snapshots.compact_db_tip"))
                        .clicked()
                    {
                        self.handle.send(TrackerCommand::CompactDatabase);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let mb = format!("{:.2}", state.db_stats.db_size_bytes as f64 / (1024.0 * 1024.0));
                        let hot_mb = format!("{:.2}", state.db_stats.hot_size_bytes as f64 / (1024.0 * 1024.0));
                        let arch_mb = format!("{:.2}", state.db_stats.archive_size_bytes as f64 / (1024.0 * 1024.0));
                        let snaps_s = state.db_stats.total_snapshots.to_string();
                        let db_line = if state.db_stats.archive_size_bytes > 0 {
                            tf(
                                lang,
                                "settings.db_line_archived",
                                &[
                                    ("mb", &mb),
                                    ("hot", &hot_mb),
                                    ("arch", &arch_mb),
                                    ("snaps", &snaps_s),
                                ],
                            )
                        } else {
                            tf(
                                lang,
                                "settings.db_line",
                                &[("mb", &mb), ("snaps", &snaps_s)],
                            )
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(db_line)
                                    .font(Self::font_mono(10.0))
                                    .color(TEXT_MUTED),
                            )
                            .truncate(),
                        );
                    });
                });
            });
        });
    }
}
