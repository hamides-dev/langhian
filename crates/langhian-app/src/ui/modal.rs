use crate::ui::icons::{ProviderLogoKind, UiIcon, app_logo, provider_logo, ui_icon};
use crate::ui::rtl_editor::{self, rtl_editor};
use crate::ui::theme::{
    FramelessShellKind, aligned_text, badge_style, elevated_box_style, font_for_text, font_for_ui,
    ghost_button_style, hairline_divider, keycap, palette_for, pill_button_style,
    render_markdown_with_highlights, rtl_row, seamless_editor_style, sleek_scrollable,
    square_icon_button, window_close_button_style, wrap_frameless_resize_frame,
};
use iced::font::Weight;
use iced::widget::{Space, button, column, container, image, mouse_area, row, text, tooltip};
use iced::{Alignment, Color, ContentFit, Element, Length, Padding, window};
use langhian_core::{
    AppConfig, SpeechAudio, TextSegment, Translator, VocabEntry, VocabMatcher, detect_direction,
    find_vocab_match_index, language_display_name,
};
use std::collections::HashSet;

#[derive(Debug)]
pub struct ModalState {
    pub source_editor: rtl_editor::Content,
    pub output_editor: rtl_editor::Content,
    pub output_force_selectable: bool,
    pub source_text: String,
    pub screenshot_png: Option<Vec<u8>>,
    pub screenshot_handle: Option<image::Handle>,
    pub translated_text: String,
    pub effective_target_lang: String,
    pub detected_source_lang: Option<String>,
    pub was_auto_reversed: bool,
    pub voice_mode: bool,
    pub voice_audio: Option<SpeechAudio>,
    pub voice_used: Option<String>,
    pub voice_is_playing: bool,
    pub voice_generating: bool,
    pub is_loading: bool,
    pub error_message: Option<String>,
    pub is_vision_error: bool,
    pub pinned: bool,
    pub close_hovered: bool,
    pub selected_vocab_preview: Option<VocabEntry>,
    pub copied_source: bool,
    pub copied_source_seq: u64,
    pub copied_output: bool,
    pub copied_output_seq: u64,
}

fn decode_screenshot_handle(png_bytes: &[u8]) -> image::Handle {
    match ::image::load_from_memory(png_bytes) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (width, height) = rgba.dimensions();
            image::Handle::from_rgba(width, height, rgba.into_raw())
        }
        Err(_) => image::Handle::from_bytes(png_bytes.to_vec()),
    }
}

impl ModalState {
    pub fn for_text(source_text: String, pinned: bool, default_target_lang: &str) -> Self {
        let has_source = !source_text.trim().is_empty();
        let source_editor = rtl_editor::Content::with_text(&source_text);
        Self {
            source_editor,
            output_editor: rtl_editor::Content::new(),
            output_force_selectable: false,
            source_text,
            screenshot_png: None,
            screenshot_handle: None,
            translated_text: String::new(),
            effective_target_lang: default_target_lang.to_string(),
            detected_source_lang: None,
            was_auto_reversed: false,
            voice_mode: false,
            voice_audio: None,
            voice_used: None,
            voice_is_playing: false,
            voice_generating: false,
            is_loading: has_source,
            error_message: None,
            is_vision_error: false,
            pinned,
            close_hovered: false,
            selected_vocab_preview: None,
            copied_source: false,
            copied_source_seq: 0,
            copied_output: false,
            copied_output_seq: 0,
        }
    }

    pub fn for_screenshot(png_bytes: Vec<u8>, pinned: bool, default_target_lang: &str) -> Self {
        let screenshot_handle = Some(decode_screenshot_handle(&png_bytes));
        Self {
            source_editor: rtl_editor::Content::new(),
            output_editor: rtl_editor::Content::new(),
            output_force_selectable: false,
            source_text: String::new(),
            screenshot_png: Some(png_bytes),
            screenshot_handle,
            translated_text: String::new(),
            effective_target_lang: default_target_lang.to_string(),
            detected_source_lang: None,
            was_auto_reversed: false,
            voice_mode: false,
            voice_audio: None,
            voice_used: None,
            voice_is_playing: false,
            voice_generating: false,
            is_loading: true,
            error_message: None,
            is_vision_error: false,
            pinned,
            close_hovered: false,
            selected_vocab_preview: None,
            copied_source: false,
            copied_source_seq: 0,
            copied_output: false,
            copied_output_seq: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ModalMsg {
    EditSourceAction(rtl_editor::Action),
    EditOutputAction(rtl_editor::Action),
    ToggleOutputSelectable,
    PlayAudio,
    StopAudio,
    TranslateOrRegenerate,
    CopySource,
    CopyOutput,
    ToggleStarVocab,
    TogglePin,
    CloseHovered(bool),
    Close,
    DragWindow,
    ResizeWindow(window::Direction),
    ClickVocabHighlight(VocabEntry),
    DismissVocabPreview,
    SwitchToModel(String),
    OpenModelsSettings,
}

pub fn view_modal<'a>(
    state: &'a ModalState,
    config: &'a AppConfig,
    i18n: &'a Translator,
    vocab: &'a [VocabEntry],
    highlighter: &'a VocabMatcher,
) -> Element<'a, ModalMsg> {
    let mode = config.theme;
    let p = palette_for(mode);
    let is_rtl = i18n.direction().is_rtl();
    let ui_font = font_for_ui(i18n.direction(), Weight::Normal);
    let ui_font_semi = font_for_ui(i18n.direction(), Weight::Medium);

    let active_model = if state.screenshot_png.is_some() {
        config
            .resolved_vision_model()
            .unwrap_or_else(|| config.active_model())
    } else {
        config.active_model()
    };

    // Header: compact leading logo/target pill (drag strip) + quiet action icons on trailing side
    let brand_group = mouse_area(
        rtl_row(
            is_rtl,
            vec![
                app_logo(18.0).into(),
                container(
                    text(language_display_name(&state.effective_target_lang))
                        .size(10.5)
                        .font(ui_font_semi)
                        .color(p.accent_text)
                        .shaping(iced::widget::text::Shaping::Advanced),
                )
                .padding([2, 8])
                .style(badge_style(p.accent_soft, p.accent_text, p.border_subtle))
                .into(),
                Space::new().width(Length::Fill).height(Length::Fill).into(),
            ],
        )
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fixed(34.0)),
    )
    .on_press(ModalMsg::DragWindow)
    .interaction(iced::mouse::Interaction::Grab);

    let retranslate_btn = tooltip(
        square_icon_button(
            ui_icon(
                UiIcon::Translate,
                15.0,
                if state.is_loading {
                    p.accent_text
                } else {
                    p.text_secondary
                },
            ),
            30.0,
            ModalMsg::TranslateOrRegenerate,
            ghost_button_style(mode, false),
        ),
        text(i18n.t("nav.translate"))
            .size(12)
            .font(ui_font)
            .color(p.text_primary)
            .shaping(iced::widget::text::Shaping::Advanced),
        tooltip::Position::Bottom,
    )
    .gap(6)
    .padding(6)
    .style(elevated_box_style(mode, 6.0));

    let model_btn = square_icon_button(
        provider_logo(
            ProviderLogoKind::from_profile(
                active_model.provider,
                &active_model.base_url,
                &active_model.name,
            ),
            15.0,
            p.text_secondary,
        ),
        30.0,
        ModalMsg::OpenModelsSettings,
        ghost_button_style(mode, false),
    );

    let pin_btn = square_icon_button(
        ui_icon(
            if state.pinned {
                UiIcon::KeepFill
            } else {
                UiIcon::Keep
            },
            15.0,
            if state.pinned {
                p.accent_text
            } else {
                p.text_secondary
            },
        ),
        30.0,
        ModalMsg::TogglePin,
        ghost_button_style(mode, state.pinned),
    );

    let close_btn = mouse_area(square_icon_button(
        ui_icon(
            UiIcon::Close,
            15.0,
            if state.close_hovered {
                Color::WHITE
            } else {
                p.text_secondary
            },
        ),
        30.0,
        ModalMsg::Close,
        window_close_button_style(mode),
    ))
    .on_enter(ModalMsg::CloseHovered(true))
    .on_exit(ModalMsg::CloseHovered(false));

    let header = rtl_row(
        is_rtl,
        vec![
            brand_group.into(),
            rtl_row(
                is_rtl,
                vec![
                    retranslate_btn.into(),
                    model_btn.into(),
                    pin_btn.into(),
                    close_btn.into(),
                ],
            )
            .spacing(2)
            .align_y(Alignment::Center)
            .into(),
        ],
    )
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    // 1) Borderless Editable Source Area
    let source_section: Element<'a, ModalMsg> = if let Some(handle) = &state.screenshot_handle {
        container(
            image(handle.clone())
                .content_fit(ContentFit::Contain)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .padding([4, 4])
        .width(Length::Fill)
        .height(Length::FillPortion(2))
        .style(elevated_box_style(mode, 10.0))
        .into()
    } else {
        let source_text_preview = state.source_editor.text();
        let src_font = font_for_text(&source_text_preview, None, Weight::Normal);
        let copy_src_icon = square_icon_button(
            ui_icon(
                if state.copied_source {
                    UiIcon::Check
                } else {
                    UiIcon::Copy
                },
                13.0,
                if state.copied_source {
                    p.success
                } else {
                    p.text_muted
                },
            ),
            26.0,
            ModalMsg::CopySource,
            ghost_button_style(mode, state.copied_source),
        );

        let src_is_rtl = detect_direction(&source_text_preview, None).is_rtl();
        let editor = rtl_editor(&state.source_editor)
            .placeholder(i18n.t("translate.source_placeholder"))
            .on_action(ModalMsg::EditSourceAction)
            .font(src_font)
            .size(14.0)
            .line_height(if src_is_rtl { 1.65 } else { 1.45 })
            .padding([4, 6])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(seamless_editor_style(mode));

        container(
            rtl_row(is_rtl, vec![editor.into(), copy_src_icon.into()])
                .spacing(4)
                .align_y(Alignment::Start)
                .height(Length::Fill),
        )
        .padding([4, 2])
        .width(Length::Fill)
        .height(Length::FillPortion(2))
        .into()
    };

    // 2) Borderless Output Area
    // Render all translations with the BiDi-safe rich reader by default for crisp RTL/LTR
    // wrapping, line spacing, and inline vocab highlights; allow toggling to selectable editor anytime.
    let show_selectable_editor = state.output_force_selectable;
    let output_ready = !state.is_loading
        && state.error_message.is_none()
        && !state.translated_text.trim().is_empty();

    let is_starred = !state.source_text.trim().is_empty()
        && !state.translated_text.trim().is_empty()
        && find_vocab_match_index(vocab, &state.source_text, &state.translated_text).is_some();

    let settings_btn = square_icon_button(
        ui_icon(UiIcon::Tune, 14.5, p.text_secondary),
        30.0,
        ModalMsg::OpenModelsSettings,
        ghost_button_style(mode, false),
    );

    let speaker_active = state.voice_is_playing || state.voice_generating;
    let speaker_btn = square_icon_button(
        ui_icon(
            if state.voice_is_playing {
                UiIcon::Stop
            } else {
                UiIcon::VolumeUp
            },
            15.0,
            if speaker_active {
                p.accent_text
            } else if output_ready {
                p.text_secondary
            } else {
                p.text_muted
            },
        ),
        30.0,
        if state.voice_is_playing {
            ModalMsg::StopAudio
        } else {
            ModalMsg::PlayAudio
        },
        ghost_button_style(mode, speaker_active),
    );

    let star_btn = square_icon_button(
        ui_icon(
            if is_starred {
                UiIcon::StarFill
            } else {
                UiIcon::Star
            },
            15.0,
            if is_starred {
                p.warning
            } else {
                p.text_secondary
            },
        ),
        30.0,
        ModalMsg::ToggleStarVocab,
        ghost_button_style(mode, is_starred),
    );

    let copy_out_btn = square_icon_button(
        ui_icon(
            if state.copied_output {
                UiIcon::Check
            } else {
                UiIcon::Copy
            },
            14.0,
            if state.copied_output {
                p.success
            } else {
                p.text_secondary
            },
        ),
        30.0,
        ModalMsg::CopyOutput,
        ghost_button_style(mode, state.copied_output),
    );

    let mut footer_actions: Vec<Element<'a, ModalMsg>> =
        vec![settings_btn.into(), speaker_btn.into(), star_btn.into()];
    if output_ready {
        footer_actions.push(
            square_icon_button(
                ui_icon(
                    if show_selectable_editor {
                        UiIcon::MenuBook
                    } else {
                        UiIcon::Edit
                    },
                    14.0,
                    if state.output_force_selectable {
                        p.accent_text
                    } else {
                        p.text_secondary
                    },
                ),
                30.0,
                ModalMsg::ToggleOutputSelectable,
                ghost_button_style(mode, state.output_force_selectable),
            )
            .into(),
        );
    }
    footer_actions.push(copy_out_btn.into());

    let footer_hints = rtl_row(
        is_rtl,
        vec![
            keycap("Shift×2", mode, ui_font_semi),
            text(i18n.t("translate.modal_hint_voice"))
                .size(11)
                .font(ui_font)
                .color(p.text_muted)
                .shaping(iced::widget::text::Shaping::Advanced)
                .into(),
            Space::new().width(6).into(),
            keycap("Esc", mode, ui_font_semi),
            text(i18n.t("translate.modal_hint_close"))
                .size(11)
                .font(ui_font)
                .color(p.text_muted)
                .shaping(iced::widget::text::Shaping::Advanced)
                .into(),
        ],
    )
    .spacing(5)
    .align_y(Alignment::Center);

    let footer_bar = rtl_row(
        is_rtl,
        vec![
            rtl_row(is_rtl, footer_actions)
                .spacing(2)
                .align_y(Alignment::Center)
                .into(),
            Space::new().width(Length::Fill).into(),
            footer_hints.into(),
        ],
    )
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let output_inner: Element<'a, ModalMsg> = if state.is_loading {
        container(aligned_text(
            i18n.t("app.status_translating"),
            13.5,
            ui_font_semi,
            Some(p.text_secondary),
            is_rtl,
        ))
        .padding([8, 6])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else if let Some(err) = &state.error_message {
        let mut err_col = column![aligned_text(
            err.clone(),
            13.0,
            ui_font,
            Some(p.danger),
            is_rtl
        )]
        .spacing(8);

        if state.is_vision_error {
            let vision_models: Vec<_> =
                config.models.iter().filter(|m| m.supports_vision).collect();
            if !vision_models.is_empty() {
                let chip_elems: Vec<Element<'a, ModalMsg>> = vision_models
                    .into_iter()
                    .map(|vm| {
                        button(text(&vm.name).size(11).font(ui_font_semi))
                            .on_press(ModalMsg::SwitchToModel(vm.id.clone()))
                            .padding([4, 10])
                            .style(pill_button_style(mode))
                            .into()
                    })
                    .collect();
                err_col = err_col.push(row(chip_elems).spacing(6).wrap());
            } else {
                err_col = err_col.push(
                    button(
                        text(i18n.t("models.title"))
                            .size(11)
                            .font(ui_font_semi)
                            .shaping(iced::widget::text::Shaping::Advanced),
                    )
                    .on_press(ModalMsg::OpenModelsSettings)
                    .padding([4, 10])
                    .style(pill_button_style(mode)),
                );
            }
        }
        sleek_scrollable(container(err_col).padding([6, 6]).width(Length::Fill), mode)
            .height(Length::Fill)
            .into()
    } else if state.translated_text.trim().is_empty() {
        container(aligned_text(
            i18n.t("translate.result_placeholder"),
            13.5,
            ui_font,
            Some(p.text_muted),
            is_rtl,
        ))
        .padding([8, 6])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else if show_selectable_editor {
        let out_font = font_for_text(
            &state.translated_text,
            Some(&state.effective_target_lang),
            Weight::Normal,
        );
        let out_is_rtl =
            detect_direction(&state.translated_text, Some(&state.effective_target_lang)).is_rtl();
        let editor = rtl_editor(&state.output_editor)
            .read_only(true)
            .on_action(ModalMsg::EditOutputAction)
            .font(out_font)
            .size(14.5)
            .line_height(if out_is_rtl { 1.65 } else { 1.45 })
            .padding([6, 10])
            .height(Length::Fill)
            .style(seamless_editor_style(mode));

        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut matched_chips: Vec<Element<'a, ModalMsg>> = Vec::new();
        for seg in highlighter.highlight_segments(&state.translated_text) {
            if let TextSegment::Saved { entry, .. } = seg
                && seen_ids.insert(entry.id.clone())
            {
                let chip_label = entry.term.clone();
                let chip_font = font_for_text(&chip_label, None, Weight::Medium);
                matched_chips.push(
                    button(
                        text(chip_label)
                            .size(11)
                            .font(chip_font)
                            .color(p.vocab_highlight_text)
                            .shaping(iced::widget::text::Shaping::Advanced),
                    )
                    .on_press(ModalMsg::ClickVocabHighlight(entry))
                    .padding([3, 9])
                    .style(ghost_button_style(mode, false))
                    .into(),
                );
            }
        }

        if matched_chips.is_empty() {
            editor.into()
        } else {
            column![
                editor,
                container(row(matched_chips).spacing(6).wrap())
                    .padding([2, 2])
                    .width(Length::Fill),
            ]
            .spacing(6)
            .height(Length::Fill)
            .into()
        }
    } else {
        sleek_scrollable(
            container(render_markdown_with_highlights(
                &state.translated_text,
                config.preserve_markdown,
                Some(&state.effective_target_lang),
                highlighter,
                ModalMsg::ClickVocabHighlight,
                mode,
                14.5,
            ))
            .padding(Padding::from([6, 10]))
            .width(Length::Fill),
            mode,
        )
        .height(Length::Fill)
        .into()
    };

    let output_section = container(output_inner)
        .padding([2, 2])
        .width(Length::Fill)
        .height(Length::FillPortion(3));

    let mut body = column![
        header,
        source_section,
        hairline_divider(mode),
        output_section,
    ]
    .spacing(8)
    .height(Length::Fill);

    if let Some(v) = &state.selected_vocab_preview {
        let preview = container(
            rtl_row(
                is_rtl,
                vec![
                    {
                        let mut preview_col = column![aligned_text(
                            format!("{} -> {}", v.term, v.translation),
                            12.0,
                            font_for_text(&v.term, None, Weight::Medium),
                            Some(p.vocab_highlight_text),
                            is_rtl,
                        )]
                        .spacing(2)
                        .width(Length::Fill);
                        if !v.notes.is_empty() {
                            preview_col = preview_col.push(aligned_text(
                                v.notes.as_str(),
                                11.0,
                                ui_font,
                                Some(p.text_secondary),
                                is_rtl,
                            ));
                        }
                        Element::from(preview_col)
                    },
                    square_icon_button(
                        ui_icon(UiIcon::Close, 13.0, p.text_secondary),
                        26.0,
                        ModalMsg::DismissVocabPreview,
                        ghost_button_style(mode, false),
                    )
                    .into(),
                ],
            )
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(elevated_box_style(mode, 8.0));

        body = body.push(preview);
    }

    body = body.push(hairline_divider(mode));
    body = body.push(footer_bar);

    let modal_inner = container(body)
        .padding(Padding {
            top: 4.0,
            right: 14.0,
            bottom: 10.0,
            left: 14.0,
        })
        .width(Length::Fill)
        .height(Length::Fill);

    wrap_frameless_resize_frame(
        modal_inner.into(),
        mode,
        FramelessShellKind::Modal,
        14.0,
        false,
        ModalMsg::ResizeWindow,
    )
}
