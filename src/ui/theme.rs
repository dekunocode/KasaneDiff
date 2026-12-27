use gpui::{AnyView, App, Context, Hsla, Render, SharedString, Window, div, prelude::*, px, rgb, rgba};

use crate::settings::ThemeMode;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub is_dark: bool,
    pub bg_app: Hsla,
    pub bg_canvas: Hsla,
    pub bg_toolbar: Hsla,
    pub bg_subbar: Hsla,
    pub bg_control: Hsla,
    pub bg_control_hover: Hsla,
    pub bg_card: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_text: Hsla,
    pub accent_soft: Hsla,
    pub accent_border: Hsla,
    pub card_selected_bg: Hsla,
    pub input_bg: Hsla,
    pub selection_bg: Hsla,
    pub slot_a: Hsla,
    pub slot_b: Hsla,
    pub warn: Hsla,
    pub danger: Hsla,
    pub success: Hsla,
    pub modal_backdrop: Hsla,
    pub tooltip_bg: Hsla,
    pub tooltip_text: Hsla,
}

impl Theme {
    pub fn from_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                is_dark: true,
                bg_app: rgb(0x0b1120).into(),
                bg_canvas: rgb(0x111827).into(),
                bg_toolbar: rgb(0x0f172a).into(),
                bg_subbar: rgb(0x131d31).into(),
                bg_control: rgb(0x1e293b).into(),
                bg_control_hover: rgb(0x334155).into(),
                bg_card: rgb(0x162033).into(),
                border: rgb(0x283549).into(),
                border_strong: rgb(0x475569).into(),
                text_primary: rgb(0xf1f5f9).into(),
                text_secondary: rgb(0xcbd5e1).into(),
                text_muted: rgb(0x94a3b8).into(),
                accent: rgb(0x06b6d4).into(),
                accent_hover: rgb(0x0891b2).into(),
                accent_text: rgb(0x041218).into(),
                accent_soft: rgba(0x06b6d426).into(),
                accent_border: rgba(0x06b6d488).into(),
                card_selected_bg: rgb(0x1e293b).into(),
                input_bg: rgb(0x0b1120).into(),
                selection_bg: rgba(0x06b6d455).into(),
                slot_a: rgb(0x22d3ee).into(),
                slot_b: rgb(0xfb7185).into(),
                warn: rgb(0xf59e0b).into(),
                danger: rgb(0xef4444).into(),
                success: rgb(0x10b981).into(),
                modal_backdrop: rgba(0x020617b8).into(),
                tooltip_bg: rgb(0x020617).into(),
                tooltip_text: rgb(0xf8fafc).into(),
            },
            ThemeMode::Light => Self {
                is_dark: false,
                bg_app: rgb(0xe2e8f0).into(),
                bg_canvas: rgb(0xdbe2ec).into(),
                bg_toolbar: rgb(0xf8fafc).into(),
                bg_subbar: rgb(0xf1f5f9).into(),
                bg_control: rgb(0xffffff).into(),
                bg_control_hover: rgb(0xe2e8f0).into(),
                bg_card: rgb(0xffffff).into(),
                border: rgb(0xcbd5e1).into(),
                border_strong: rgb(0x94a3b8).into(),
                text_primary: rgb(0x0f172a).into(),
                text_secondary: rgb(0x334155).into(),
                text_muted: rgb(0x64748b).into(),
                accent: rgb(0x0891b2).into(),
                accent_hover: rgb(0x0e7490).into(),
                accent_text: rgb(0xffffff).into(),
                accent_soft: rgba(0x0891b21f).into(),
                accent_border: rgba(0x0891b277).into(),
                card_selected_bg: rgb(0xe0f2fe).into(),
                input_bg: rgb(0xffffff).into(),
                selection_bg: rgba(0x0891b244).into(),
                slot_a: rgb(0x0891b2).into(),
                slot_b: rgb(0xe11d48).into(),
                warn: rgb(0xd97706).into(),
                danger: rgb(0xdc2626).into(),
                success: rgb(0x059669).into(),
                modal_backdrop: rgba(0x0f172a80).into(),
                tooltip_bg: rgb(0x0f172a).into(),
                tooltip_text: rgb(0xf8fafc).into(),
            },
        }
    }
}

pub struct SimpleTooltip {
    text: SharedString,
    theme: Theme,
}

impl SimpleTooltip {
    pub fn build(text: impl Into<SharedString>, theme: Theme, cx: &mut App) -> AnyView {
        let text = text.into();
        cx.new(|_| Self { text, theme }).into()
    }
}

impl Render for SimpleTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(5.0))
            .bg(self.theme.tooltip_bg)
            .border_1()
            .border_color(self.theme.border_strong)
            .text_size(px(11.0))
            .text_color(self.theme.tooltip_text)
            .child(self.text.clone())
    }
}
