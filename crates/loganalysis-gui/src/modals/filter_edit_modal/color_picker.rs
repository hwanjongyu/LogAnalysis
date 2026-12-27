use gpui::prelude::FluentBuilder;
use gpui::*;
use loganalysis_core::parse_color_spec;

use crate::components::tooltip::render_tooltip;
use crate::types::InputFocusTarget;
use crate::workspace::LogAnalysisWorkspace;

/// Curated 24-color background palette (Row 1: Light/Pastel, Row 2: Neutral + Dark Surfaces).
pub const BG_PALETTE_SWATCHES: &[(&str, Option<u32>)] = &[
    // Row 1 — Light / Pastel (indices 0..12)
    ("None", None),
    ("Red", Some(0xFFB6B6)),
    ("Salmon", Some(0xFA8072)),
    ("Orange", Some(0xFFD580)),
    ("Yellow", Some(0xFFFF00)),
    ("Green", Some(0x90EE90)),
    ("Teal", Some(0xB2DFDB)),
    ("Cyan", Some(0x00FFFF)),
    ("Blue", Some(0xB6D0FF)),
    ("Purple", Some(0xE6E6FA)),
    ("Orchid", Some(0xDA70D6)),
    ("Gray", Some(0xD3D3D3)),
    // Row 2 — Neutral + Dark Surface (indices 12..24)
    ("White", Some(0xFFFFFF)),
    ("DarkRed", Some(0x450A0A)),
    ("DarkRose", Some(0x4C0519)),
    ("DarkOrange", Some(0x451A03)),
    ("DarkAmber", Some(0x422006)),
    ("DarkGreen", Some(0x064E3B)),
    ("DarkTeal", Some(0x134E4A)),
    ("DarkCyan", Some(0x164E63)),
    ("DarkBlue", Some(0x1E3A5F)),
    ("DarkIndigo", Some(0x312E81)),
    ("DarkPurple", Some(0x3B0764)),
    ("DarkSlate", Some(0x1E293B)),
];

/// Curated 24-color text foreground palette (Row 1: Deep/Classic, Row 2: Luminous/Light).
pub const FG_PALETTE_SWATCHES: &[(&str, Option<u32>)] = &[
    // Row 1 — Deep / Classic (indices 0..12)
    ("Default", None),
    ("Black", Some(0x000000)),
    ("DarkRed", Some(0x8B0000)),
    ("Crimson", Some(0xDC143C)),
    ("DeepAmber", Some(0xB45309)),
    ("DarkGreen", Some(0x006400)),
    ("Teal", Some(0x008080)),
    ("RoyalBlue", Some(0x4169E1)),
    ("DarkBlue", Some(0x00008B)),
    ("Indigo", Some(0x4B0082)),
    ("Purple", Some(0x800080)),
    ("Slate", Some(0x475569)),
    // Row 2 — Luminous / Light (indices 12..24)
    ("White", Some(0xFFFFFF)),
    ("CoralRed", Some(0xFCA5A5)),
    ("Rose", Some(0xFB7185)),
    ("Amber", Some(0xFBBF24)),
    ("WarmAmber", Some(0xFDE68A)),
    ("Mint", Some(0x6EE7B7)),
    ("LightTeal", Some(0x2DD4BF)),
    ("BrightCyan", Some(0x22D3EE)),
    ("Sky", Some(0x38BDF8)),
    ("Periwinkle", Some(0xA5B4FC)),
    ("Lavender", Some(0xA78BFA)),
    ("LightSlate", Some(0xCBD5E1)),
];

/// Returns a unique GPUI `ElementId` for the `idx`-th color swatch under `prefix`.
pub fn swatch_element_id(prefix: &'static str, idx: usize) -> ElementId {
    ElementId::NamedInteger(prefix.into(), idx as u64)
}

/// Formats the background color section heading for the Filter Rule Editor modal.
pub fn bg_color_section_label(bg_name: &str) -> String {
    format!("Background Color: {bg_name}")
}

/// Formats the foreground text color section heading for the Filter Rule Editor modal.
pub fn fg_color_section_label(fg_name: &str) -> String {
    format!("Text Color: {fg_name}")
}

/// Selects the higher-contrast checkmark foreground (`0xFFFFFF` or `0x000000`) for a BG swatch.
pub fn swatch_checkmark_rgb(bg_rgb: u32) -> u32 {
    if loganalysis_core::contrast_ratio(bg_rgb, 0xFFFFFF)
        > loganalysis_core::contrast_ratio(bg_rgb, 0x000000)
    {
        0xFFFFFF
    } else {
        0x000000
    }
}

/// Selects an accessible circular backing plate RGB for a foreground swatch `"A"` glyph.
/// Uses `card_bg_rgb` when contrast meets WCAG AA (>= 4.5:1); otherwise chooses the
/// higher-contrast plate between light paper (`0xF8FAFC`) and dark obsidian (`0x161722`).
pub fn fg_swatch_backing_rgb(fg_rgb: u32, card_bg_rgb: u32) -> u32 {
    if loganalysis_core::contrast_ratio(card_bg_rgb, fg_rgb) >= 4.5 {
        return card_bg_rgb;
    }
    const LIGHT_PLATE: u32 = 0xF8FAFC;
    const DARK_PLATE: u32 = 0x161722;
    if loganalysis_core::contrast_ratio(LIGHT_PLATE, fg_rgb)
        >= loganalysis_core::contrast_ratio(DARK_PLATE, fg_rgb)
    {
        LIGHT_PLATE
    } else {
        DARK_PLATE
    }
}

/// Formats the hover tooltip string for a background or foreground color swatch.
pub fn format_swatch_tooltip(name: &str, rgb_opt: Option<u32>, is_bg: bool) -> String {
    match rgb_opt {
        Some(hex) => format!("{name} (#{hex:06X})"),
        None if is_bg => "None (Theme Default)".to_string(),
        None => "Default (Theme Text)".to_string(),
    }
}

/// Parsed representation of the modal's inline custom `#RRGGBB` hex input text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HexInputParse {
    Empty,
    Valid { rgb: u32, normalized: String },
    Invalid,
}

/// Parses a user-entered custom hex input (`#RRGGBB` or `RRGGBB`, trimmed, ASCII hex only).
pub fn parse_custom_hex_input(raw: &str) -> HexInputParse {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return HexInputParse::Empty;
    }
    let hex_part = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex_part.len() == 6 && hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
        if let Ok(rgb) = u32::from_str_radix(hex_part, 16) {
            return HexInputParse::Valid {
                rgb,
                normalized: format!("#{rgb:06X}"),
            };
        }
    }
    HexInputParse::Invalid
}

/// Formats an existing `FilterRule` color spec (`None`/`Default`/named/`#RRGGBB`)
/// into the initial string shown in the modal's hex input box (`""` or `"#RRGGBB"`).
pub fn format_hex_input_for_color_spec(spec: &str, is_bg: bool) -> String {
    parse_color_spec(spec, is_bg)
        .map(|rgb| format!("#{rgb:06X}"))
        .unwrap_or_default()
}

/// Returns whether `(swatch_name, swatch_rgb)` matches `current_spec` while honoring ADR-2
/// (typed `#RRGGBB` highlights a matching RGB swatch) and legacy/invalid name protection.
pub fn is_swatch_selected(
    current_spec: &str,
    swatch_name: &str,
    swatch_rgb: Option<u32>,
    is_fg: bool,
    hex_invalid: bool,
) -> bool {
    if hex_invalid {
        return false;
    }
    let trimmed = current_spec.trim();
    match swatch_rgb {
        None => {
            trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case("none")
                || (is_fg && trimmed.eq_ignore_ascii_case("default"))
        }
        Some(target_rgb) => {
            trimmed.eq_ignore_ascii_case(swatch_name)
                || matches!(
                    parse_custom_hex_input(trimmed),
                    HexInputParse::Valid { rgb, .. } if rgb == target_rgb
                )
        }
    }
}

struct ColorHexHeaderProps<'a> {
    section_label: String,
    hex_input_id: &'static str,
    clear_btn_id: &'static str,
    hex_input: &'a Entity<crate::components::text_input::TextInput>,
    hex_text: &'a str,
    hex_invalid: bool,
    hex_focused: bool,
    chip_color: Rgba,
    is_bg: bool,
    theme: crate::theme::Theme,
}

fn render_color_section_header(
    props: ColorHexHeaderProps<'_>,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> AnyElement {
    let ColorHexHeaderProps {
        section_label,
        hex_input_id,
        clear_btn_id,
        hex_input,
        hex_text,
        hex_invalid,
        hex_focused,
        chip_color,
        is_bg,
        theme,
    } = props;

    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_muted)
                .child(section_label),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .flex_shrink_0()
                .when(hex_invalid, |d| {
                    d.child(
                        div()
                            .text_size(px(10.0))
                            .text_color(theme.error_red)
                            .whitespace_nowrap()
                            .child("Invalid #RRGGBB"),
                    )
                })
                .child(
                    div()
                        .id(hex_input_id)
                        .w(px(124.0))
                        .h(px(26.0))
                        .px(px(7.0))
                        .bg(theme.bg_dark)
                        .border_1()
                        .border_color(if hex_invalid {
                            theme.error_red
                        } else if hex_focused {
                            theme.accent
                        } else {
                            theme.border
                        })
                        .rounded_md()
                        .font_family("monospace")
                        .text_size(px(11.0))
                        .text_color(theme.text_primary)
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .cursor_text()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                this.filters.edit_modal.suggestions_open = false;
                                this.filters.edit_modal.suggestion_index = None;
                                if is_bg {
                                    this.input_focus = InputFocusTarget::ModalBgHex;
                                    let fh = this.modal_bg_hex_input.read(cx).focus_handle.clone();
                                    window.focus(&fh, cx);
                                } else {
                                    this.input_focus = InputFocusTarget::ModalFgHex;
                                    let fh = this.modal_fg_hex_input.read(cx).focus_handle.clone();
                                    window.focus(&fh, cx);
                                }
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .w(px(12.0))
                                .h(px(12.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .border_1()
                                .border_color(theme.border)
                                .bg(chip_color),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(hex_input.clone()),
                        )
                        .when(!hex_text.is_empty(), |d| {
                            d.child(
                                div()
                                    .id(clear_btn_id)
                                    .flex_shrink_0()
                                    .px(px(2.0))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .hover(move |s| {
                                        s.text_color(theme.text_primary).bg(theme.btn_hover)
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.filters.edit_modal.suggestions_open = false;
                                        this.filters.edit_modal.suggestion_index = None;
                                        if is_bg {
                                            this.filters.edit_modal.bg_color_name =
                                                "None".to_string();
                                            this.sync_modal_bg_hex_input(cx);
                                            this.input_focus = InputFocusTarget::ModalBgHex;
                                            let fh = this
                                                .modal_bg_hex_input
                                                .read(cx)
                                                .focus_handle
                                                .clone();
                                            window.focus(&fh, cx);
                                        } else {
                                            this.filters.edit_modal.fg_color_name =
                                                "Default".to_string();
                                            this.sync_modal_fg_hex_input(cx);
                                            this.input_focus = InputFocusTarget::ModalFgHex;
                                            let fh = this
                                                .modal_fg_hex_input
                                                .read(cx)
                                                .focus_handle
                                                .clone();
                                            window.focus(&fh, cx);
                                        }
                                        cx.stop_propagation();
                                        cx.notify();
                                    }))
                                    .child("✕"),
                            )
                        }),
                ),
        )
        .into_any_element()
}

/// Renders the background color section (header, custom `#RRGGBB` input, and 24-swatch grid).
pub(super) fn render_bg_color_section(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> AnyElement {
    let theme = workspace.theme;
    let bg_name = workspace.filters.edit_modal.bg_color_name.clone();
    let bg_hex_text = workspace.modal_bg_hex_input.read(cx).text();
    let bg_hex_invalid = workspace.filters.edit_modal.bg_hex_invalid;
    let is_bg_hex_focused = workspace.input_focus == InputFocusTarget::ModalBgHex;
    let bg_chip_color = parse_color_spec(&bg_name, true)
        .map(rgb)
        .unwrap_or(theme.bg_card);

    let bg_header_el = render_color_section_header(
        ColorHexHeaderProps {
            section_label: bg_color_section_label(&bg_name),
            hex_input_id: "input-modal-bg-hex",
            clear_btn_id: "btn-clear-modal-bg-hex",
            hex_input: &workspace.modal_bg_hex_input,
            hex_text: &bg_hex_text,
            hex_invalid: bg_hex_invalid,
            hex_focused: is_bg_hex_focused,
            chip_color: bg_chip_color,
            is_bg: true,
            theme,
        },
        cx,
    );

    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(bg_header_el)
        .child(
            div().flex().flex_col().gap_1p5().children(
                BG_PALETTE_SWATCHES
                    .chunks(12)
                    .enumerate()
                    .map(|(row_idx, row)| {
                        div().flex().items_center().gap_2().children(
                            row.iter()
                                .copied()
                                .enumerate()
                                .map(|(col_idx, (name, bg_val))| {
                                    let idx = row_idx * 12 + col_idx;
                                    let is_curr = is_swatch_selected(
                                        &bg_name,
                                        name,
                                        bg_val,
                                        false,
                                        bg_hex_invalid,
                                    );
                                    let bg_color = bg_val.map(rgb).unwrap_or(theme.bg_card);
                                    div()
                                        .id(swatch_element_id("bg-palette-color", idx))
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .rounded_full()
                                        .bg(bg_color)
                                        .border_2()
                                        .border_color(if is_curr {
                                            theme.accent
                                        } else {
                                            theme.border
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .tooltip(render_tooltip(
                                            format_swatch_tooltip(name, bg_val, true),
                                            None,
                                            theme,
                                        ))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.filters.edit_modal.bg_color_name =
                                                name.to_string();
                                            this.sync_modal_bg_hex_input(cx);
                                            this.input_focus = InputFocusTarget::ModalPattern;
                                            let fh = this
                                                .modal_pattern_input
                                                .read(cx)
                                                .focus_handle
                                                .clone();
                                            window.focus(&fh, cx);
                                            cx.stop_propagation();
                                            cx.notify();
                                        }))
                                        .child(if let Some(rgb_val) = bg_val {
                                            if is_curr {
                                                div()
                                                    .text_size(px(10.0))
                                                    .text_color(rgb(swatch_checkmark_rgb(rgb_val)))
                                                    .child("✓")
                                            } else {
                                                div().child("")
                                            }
                                        } else {
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(theme.text_muted)
                                                .child("⊘")
                                        })
                                })
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>(),
            ),
        )
        .into_any_element()
}

/// Renders the text foreground color section (header, custom `#RRGGBB` input, and 24-swatch grid).
pub(super) fn render_fg_color_section(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> AnyElement {
    let theme = workspace.theme;
    let card_bg_rgb = crate::theme::rgba_to_rgb24(theme.bg_card);
    let fg_name = workspace.filters.edit_modal.fg_color_name.clone();
    let fg_hex_text = workspace.modal_fg_hex_input.read(cx).text();
    let fg_hex_invalid = workspace.filters.edit_modal.fg_hex_invalid;
    let is_fg_hex_focused = workspace.input_focus == InputFocusTarget::ModalFgHex;
    let fg_chip_color = parse_color_spec(&fg_name, false)
        .map(rgb)
        .unwrap_or(theme.text_primary);

    let fg_header_el = render_color_section_header(
        ColorHexHeaderProps {
            section_label: fg_color_section_label(&fg_name),
            hex_input_id: "input-modal-fg-hex",
            clear_btn_id: "btn-clear-modal-fg-hex",
            hex_input: &workspace.modal_fg_hex_input,
            hex_text: &fg_hex_text,
            hex_invalid: fg_hex_invalid,
            hex_focused: is_fg_hex_focused,
            chip_color: fg_chip_color,
            is_bg: false,
            theme,
        },
        cx,
    );

    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(fg_header_el)
        .child(
            div().flex().flex_col().gap_1p5().children(
                FG_PALETTE_SWATCHES
                    .chunks(12)
                    .enumerate()
                    .map(|(row_idx, row)| {
                        div().flex().items_center().gap_2().children(
                            row.iter()
                                .copied()
                                .enumerate()
                                .map(|(col_idx, (name, fg_val))| {
                                    let idx = row_idx * 12 + col_idx;
                                    let is_curr = is_swatch_selected(
                                        &fg_name,
                                        name,
                                        fg_val,
                                        true,
                                        fg_hex_invalid,
                                    );
                                    let swatch_bg = match fg_val {
                                        Some(val) => rgb(fg_swatch_backing_rgb(val, card_bg_rgb)),
                                        None if is_curr => theme.accent_muted,
                                        None => theme.bg_card,
                                    };
                                    div()
                                        .id(swatch_element_id("fg-palette-color", idx))
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .rounded_full()
                                        .bg(swatch_bg)
                                        .border_2()
                                        .border_color(if is_curr {
                                            theme.accent
                                        } else {
                                            theme.border
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .tooltip(render_tooltip(
                                            format_swatch_tooltip(name, fg_val, false),
                                            None,
                                            theme,
                                        ))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.filters.edit_modal.fg_color_name =
                                                name.to_string();
                                            this.sync_modal_fg_hex_input(cx);
                                            this.input_focus = InputFocusTarget::ModalPattern;
                                            let fh = this
                                                .modal_pattern_input
                                                .read(cx)
                                                .focus_handle
                                                .clone();
                                            window.focus(&fh, cx);
                                            cx.stop_propagation();
                                            cx.notify();
                                        }))
                                        .child(if let Some(val) = fg_val {
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(val))
                                                .child("A")
                                        } else {
                                            div()
                                                .text_size(px(9.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(if is_curr {
                                                    theme.accent_muted_fg
                                                } else {
                                                    theme.text_muted
                                                })
                                                .child("Def")
                                        })
                                })
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>(),
            ),
        )
        .into_any_element()
}
