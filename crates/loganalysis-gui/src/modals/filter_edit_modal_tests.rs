// Explicit imports: `super::*` would pull in `gpui::test`, shadowing std `#[test]`.
use super::{
    bg_color_section_label, cycle_modal_focus_target, fg_color_section_label,
    fg_swatch_backing_rgb, format_hex_input_for_color_spec, format_swatch_tooltip,
    is_swatch_selected, parse_custom_hex_input, swatch_checkmark_rgb, swatch_element_id,
    HexInputParse, BG_PALETTE_SWATCHES, FG_PALETTE_SWATCHES, QUICK_FILTER_PRESETS,
};
use crate::theme::{rgba_to_rgb24, Theme};
use crate::types::InputFocusTarget;
use crate::workspace::FACET_FILTER_PALETTE;
use loganalysis_core::{contrast_ratio, parse_color_spec};
use std::collections::HashSet;

#[test]
fn test_palette_swatch_element_ids_are_distinct() {
    let bg_ids: HashSet<_> = (0..BG_PALETTE_SWATCHES.len())
        .map(|idx| swatch_element_id("bg-palette-color", idx))
        .collect();
    assert_eq!(bg_ids.len(), BG_PALETTE_SWATCHES.len());

    let fg_ids: HashSet<_> = (0..FG_PALETTE_SWATCHES.len())
        .map(|idx| swatch_element_id("fg-palette-color", idx))
        .collect();
    assert_eq!(fg_ids.len(), FG_PALETTE_SWATCHES.len());

    let default_idx = FG_PALETTE_SWATCHES
        .iter()
        .position(|(name, _)| *name == "Default")
        .expect("Default FG swatch must exist");
    let black_idx = FG_PALETTE_SWATCHES
        .iter()
        .position(|(name, _)| *name == "Black")
        .expect("Black FG swatch must exist");
    assert_ne!(
        swatch_element_id("fg-palette-color", default_idx),
        swatch_element_id("fg-palette-color", black_idx)
    );

    let bg_label = bg_color_section_label("Yellow");
    let fg_label = fg_color_section_label("Black");
    assert_eq!(bg_label, "Background Color: Yellow");
    assert_eq!(fg_label, "Text Color: Black");
    assert!(!bg_label.contains("배경색"));
    assert!(!fg_label.contains("글자색"));
}

#[test]
fn test_24x24_swatch_coverage_and_distinctness() {
    assert_eq!(BG_PALETTE_SWATCHES.len(), 24);
    assert_eq!(FG_PALETTE_SWATCHES.len(), 24);
    assert_eq!(BG_PALETTE_SWATCHES[0], ("None", None));
    assert_eq!(FG_PALETTE_SWATCHES[0], ("Default", None));

    // All 24 + 24 = 48 ElementIds across both grids must be distinct
    let mut all_ids = HashSet::new();
    for idx in 0..BG_PALETTE_SWATCHES.len() {
        assert!(
            all_ids.insert(swatch_element_id("bg-palette-color", idx)),
            "Duplicate BG ElementId at index {idx}"
        );
    }
    for idx in 0..FG_PALETTE_SWATCHES.len() {
        assert!(
            all_ids.insert(swatch_element_id("fg-palette-color", idx)),
            "Duplicate FG ElementId at index {idx}"
        );
    }
    assert_eq!(all_ids.len(), 48);

    let mut bg_hexes = HashSet::new();
    for &(name, val) in &BG_PALETTE_SWATCHES[1..] {
        let rgb_val = val.expect("Colored BG swatch must have RGB");
        assert!(
            bg_hexes.insert(rgb_val),
            "Duplicate BG swatch RGB for {name}"
        );
        assert_eq!(parse_color_spec(name, true), Some(rgb_val));
    }
    assert_eq!(bg_hexes.len(), 23);

    let mut fg_hexes = HashSet::new();
    for &(name, val) in &FG_PALETTE_SWATCHES[1..] {
        let rgb_val = val.expect("Colored FG swatch must have RGB");
        assert!(
            fg_hexes.insert(rgb_val),
            "Duplicate FG swatch RGB for {name}"
        );
        assert_eq!(parse_color_spec(name, false), Some(rgb_val));
    }
    assert_eq!(fg_hexes.len(), 23);

    for &(_label, _pat, bg, fg) in QUICK_FILTER_PRESETS {
        assert!(
            BG_PALETTE_SWATCHES.iter().any(|&(name, _)| name == bg),
            "Preset BG '{bg}' missing from BG_PALETTE_SWATCHES"
        );
        assert!(
            FG_PALETTE_SWATCHES.iter().any(|&(name, _)| name == fg),
            "Preset FG '{fg}' missing from FG_PALETTE_SWATCHES"
        );
    }

    for &facet_bg in &FACET_FILTER_PALETTE {
        assert!(
            BG_PALETTE_SWATCHES
                .iter()
                .any(|&(name, _)| name == facet_bg),
            "Facet palette color '{facet_bg}' missing from BG_PALETTE_SWATCHES"
        );
    }
}

#[test]
fn test_24x24_palette_wcag_aa_contrast_matrix() {
    let light = Theme::light();
    let dark = Theme::dark();
    assert_eq!(rgba_to_rgb24(light.text_primary), 0x0F172A);
    assert_eq!(rgba_to_rgb24(light.bg_dark), 0xFFFFFF);
    assert_eq!(rgba_to_rgb24(dark.text_primary), 0xE6E7EE);
    assert_eq!(rgba_to_rgb24(dark.bg_dark), 0x12131A);
    assert_eq!(rgba_to_rgb24(dark.bg_card), 0x1C1E2A);

    // Row-1 Light/Pastel BGs (1..=11) + White (12) pass WCAG AA with Black & Light text_primary
    for &(name, val) in &BG_PALETTE_SWATCHES[1..=12] {
        let bg_rgb = val.unwrap();
        assert!(
            contrast_ratio(bg_rgb, 0x000000) >= 4.5,
            "BG swatch {name} must have >= 4.5:1 vs #000000"
        );
        assert!(
            contrast_ratio(bg_rgb, 0x0F172A) >= 4.5,
            "BG swatch {name} must have >= 4.5:1 vs #0F172A"
        );
    }

    // Row-2 Dark BGs (13..=23) pass WCAG AA with White & Dark text_primary
    for &(name, val) in &BG_PALETTE_SWATCHES[13..=23] {
        let bg_rgb = val.unwrap();
        assert!(
            contrast_ratio(bg_rgb, 0xFFFFFF) >= 4.5,
            "Dark BG swatch {name} must have >= 4.5:1 vs #FFFFFF"
        );
        assert!(
            contrast_ratio(bg_rgb, 0xE6E7EE) >= 4.5,
            "Dark BG swatch {name} must have >= 4.5:1 vs #E6E7EE"
        );
    }

    // Row-1 Deep FGs (1..=11) pass WCAG AA on Light bg_dark (#FFFFFF)
    for &(name, val) in &FG_PALETTE_SWATCHES[1..=11] {
        let fg_rgb = val.unwrap();
        assert!(
            contrast_ratio(0xFFFFFF, fg_rgb) >= 4.5,
            "Row-1 FG swatch {name} must have >= 4.5:1 vs #FFFFFF"
        );
    }

    // Row-2 Luminous FGs (12..=23) pass WCAG AA on Dark bg_dark (#12131A), Dark bg_card (#1C1E2A),
    // and paired Row-2 Dark BG surface (White paired with DarkSlate, 13..=23 paired by column)
    for (idx, &(fg_name, fg_val)) in FG_PALETTE_SWATCHES.iter().enumerate().skip(12) {
        let fg_rgb = fg_val.unwrap();
        assert!(
            contrast_ratio(0x12131A, fg_rgb) >= 4.5,
            "Row-2 FG swatch {fg_name} must have >= 4.5:1 vs #12131A"
        );
        assert!(
            contrast_ratio(0x1C1E2A, fg_rgb) >= 4.5,
            "Row-2 FG swatch {fg_name} must have >= 4.5:1 vs #1C1E2A"
        );
        let paired_idx = if idx == 12 { 23 } else { idx };
        let (bg_name, bg_val) = BG_PALETTE_SWATCHES[paired_idx];
        let bg_rgb = bg_val.unwrap();
        assert!(
            contrast_ratio(bg_rgb, fg_rgb) >= 4.5,
            "Row-2 FG swatch {fg_name} must have >= 4.5:1 on paired {bg_name}"
        );
    }
}

#[test]
fn test_swatch_checkmark_rgb_and_fg_backing_plate() {
    assert_eq!(swatch_checkmark_rgb(0x000000), 0xFFFFFF);
    assert_eq!(swatch_checkmark_rgb(0xFFFFFF), 0x000000);

    for &(name, val) in &BG_PALETTE_SWATCHES[1..=12] {
        let bg_rgb = val.unwrap();
        let check = swatch_checkmark_rgb(bg_rgb);
        assert_eq!(
            check, 0x000000,
            "Light swatch {name} should use black check"
        );
        assert!(contrast_ratio(bg_rgb, check) >= 7.0);
    }
    for &(name, val) in &BG_PALETTE_SWATCHES[13..=23] {
        let bg_rgb = val.unwrap();
        let check = swatch_checkmark_rgb(bg_rgb);
        assert_eq!(check, 0xFFFFFF, "Dark swatch {name} should use white check");
        assert!(contrast_ratio(bg_rgb, check) >= 7.0);
    }

    let light_card = rgba_to_rgb24(Theme::light().bg_card);
    let dark_card = rgba_to_rgb24(Theme::dark().bg_card);
    assert_eq!(light_card, 0xFFFFFF);
    assert_eq!(dark_card, 0x1C1E2A);

    for &(name, val) in &FG_PALETTE_SWATCHES[1..=11] {
        let fg_rgb = val.unwrap();
        assert_eq!(
            fg_swatch_backing_rgb(fg_rgb, light_card),
            light_card,
            "Row-1 FG swatch {name} should render directly on Light bg_card"
        );
        assert_eq!(
            fg_swatch_backing_rgb(fg_rgb, dark_card),
            0xF8FAFC,
            "Row-1 FG swatch {name} should use light paper backing plate on Dark bg_card"
        );
    }
    for &(name, val) in &FG_PALETTE_SWATCHES[12..=23] {
        let fg_rgb = val.unwrap();
        assert_eq!(
            fg_swatch_backing_rgb(fg_rgb, light_card),
            0x161722,
            "Row-2 FG swatch {name} should use dark obsidian backing plate on Light bg_card"
        );
        assert_eq!(
            fg_swatch_backing_rgb(fg_rgb, dark_card),
            dark_card,
            "Row-2 FG swatch {name} should render directly on Dark bg_card"
        );
    }
    for &(name, val) in &FG_PALETTE_SWATCHES[1..] {
        let fg_rgb = val.unwrap();
        let light_plate = fg_swatch_backing_rgb(fg_rgb, light_card);
        let dark_plate = fg_swatch_backing_rgb(fg_rgb, dark_card);
        assert!(
            contrast_ratio(light_plate, fg_rgb) >= 4.5,
            "FG swatch {name} failed light theme backing contrast"
        );
        assert!(
            contrast_ratio(dark_plate, fg_rgb) >= 4.5,
            "FG swatch {name} failed dark theme backing contrast"
        );
    }
}

#[test]
fn test_format_swatch_tooltip() {
    assert_eq!(
        format_swatch_tooltip("None", None, true),
        "None (Theme Default)"
    );
    assert_eq!(
        format_swatch_tooltip("Default", None, false),
        "Default (Theme Text)"
    );
    assert_eq!(
        format_swatch_tooltip("DarkRed", Some(0x450A0A), true),
        "DarkRed (#450A0A)"
    );
    assert_eq!(
        format_swatch_tooltip("CoralRed", Some(0xFCA5A5), false),
        "CoralRed (#FCA5A5)"
    );
    assert_eq!(
        format_swatch_tooltip("Black", Some(0x000000), false),
        "Black (#000000)"
    );
    assert_eq!(
        format_swatch_tooltip("DarkGreen", Some(0x064E3B), true),
        "DarkGreen (#064E3B)"
    );
}

#[test]
fn test_parse_custom_hex_input_and_format_for_spec() {
    assert_eq!(parse_custom_hex_input(""), HexInputParse::Empty);
    assert_eq!(parse_custom_hex_input("   \t"), HexInputParse::Empty);
    assert_eq!(
        parse_custom_hex_input("#1a2b3c"),
        HexInputParse::Valid {
            rgb: 0x1A2B3C,
            normalized: "#1A2B3C".to_string(),
        }
    );
    assert_eq!(
        parse_custom_hex_input("1a2b3c"),
        HexInputParse::Valid {
            rgb: 0x1A2B3C,
            normalized: "#1A2B3C".to_string(),
        }
    );
    assert_eq!(
        parse_custom_hex_input("  #ff00aa  "),
        HexInputParse::Valid {
            rgb: 0xFF00AA,
            normalized: "#FF00AA".to_string(),
        }
    );
    assert_eq!(
        parse_custom_hex_input("#000000"),
        HexInputParse::Valid {
            rgb: 0x000000,
            normalized: "#000000".to_string(),
        }
    );
    assert_eq!(
        parse_custom_hex_input("ffffff"),
        HexInputParse::Valid {
            rgb: 0xFFFFFF,
            normalized: "#FFFFFF".to_string(),
        }
    );

    for invalid in [
        "#", "#123", "#12345", "#1234567", "#12345G", "12345G", "+12345", "#+12345", "-12345",
        "#-12345", "Red",
    ] {
        assert_eq!(
            parse_custom_hex_input(invalid),
            HexInputParse::Invalid,
            "Expected Invalid for '{invalid}'"
        );
    }

    assert_eq!(format_hex_input_for_color_spec("None", true), "");
    assert_eq!(format_hex_input_for_color_spec("Default", false), "");
    assert_eq!(format_hex_input_for_color_spec("", true), "");
    assert_eq!(format_hex_input_for_color_spec("Yellow", true), "#FFFF00");
    assert_eq!(format_hex_input_for_color_spec("DarkRed", true), "#450A0A");
    assert_eq!(format_hex_input_for_color_spec("DarkRed", false), "#8B0000");
    assert_eq!(format_hex_input_for_color_spec("#1a2b3c", true), "#1A2B3C");
    assert_eq!(format_hex_input_for_color_spec("1a2b3c", false), "#1A2B3C");
    assert_eq!(format_hex_input_for_color_spec("Magenta", true), "");
}

#[test]
fn test_cycle_modal_focus_target_and_swatch_selection() {
    assert_eq!(
        cycle_modal_focus_target(InputFocusTarget::ModalPattern, false),
        InputFocusTarget::ModalBgHex
    );
    assert_eq!(
        cycle_modal_focus_target(InputFocusTarget::ModalBgHex, false),
        InputFocusTarget::ModalFgHex
    );
    assert_eq!(
        cycle_modal_focus_target(InputFocusTarget::ModalFgHex, false),
        InputFocusTarget::ModalPattern
    );
    for other in [
        InputFocusTarget::None,
        InputFocusTarget::SearchBar,
        InputFocusTarget::CommandPalette,
        InputFocusTarget::BookmarkNote,
    ] {
        assert_eq!(
            cycle_modal_focus_target(other, false),
            InputFocusTarget::ModalBgHex
        );
        assert_eq!(
            cycle_modal_focus_target(other, true),
            InputFocusTarget::ModalFgHex
        );
    }

    assert_eq!(
        cycle_modal_focus_target(InputFocusTarget::ModalPattern, true),
        InputFocusTarget::ModalFgHex
    );
    assert_eq!(
        cycle_modal_focus_target(InputFocusTarget::ModalFgHex, true),
        InputFocusTarget::ModalBgHex
    );
    assert_eq!(
        cycle_modal_focus_target(InputFocusTarget::ModalBgHex, true),
        InputFocusTarget::ModalPattern
    );

    // ADR-2: typed #FFB6B6 highlights matching Red BG swatch
    assert!(is_swatch_selected(
        "#FFB6B6",
        "Red",
        Some(0xFFB6B6),
        false,
        false
    ));
    assert!(is_swatch_selected(
        "#ffb6b6",
        "Red",
        Some(0xFFB6B6),
        false,
        false
    ));
    assert!(is_swatch_selected(
        "ffb6b6",
        "Red",
        Some(0xFFB6B6),
        false,
        false
    ));
    assert!(is_swatch_selected(
        "  #ffb6b6  ",
        "Red",
        Some(0xFFB6B6),
        false,
        false
    ));
    assert!(is_swatch_selected(
        "#FCA5A5",
        "CoralRed",
        Some(0xFCA5A5),
        true,
        false
    ));
    assert!(!is_swatch_selected(
        "#123456",
        "Red",
        Some(0xFFB6B6),
        false,
        false
    ));
    assert!(!is_swatch_selected(
        "Aqua",
        "Cyan",
        Some(0x00FFFF),
        false,
        false
    ));

    // Legacy/invalid name protection for None / Default
    assert!(is_swatch_selected("None", "None", None, false, false));
    assert!(is_swatch_selected("", "None", None, false, false));
    assert!(!is_swatch_selected("White", "None", None, false, false));
    assert!(!is_swatch_selected("Default", "None", None, false, false));
    assert!(!is_swatch_selected("Magenta", "None", None, false, false));
    assert!(is_swatch_selected("Default", "Default", None, true, false));
    assert!(is_swatch_selected("none", "Default", None, true, false));
    assert!(is_swatch_selected("", "Default", None, true, false));
    assert!(!is_swatch_selected("Unknown", "Default", None, true, false));

    // Invalid hex state suppresses swatch selection ring
    assert!(!is_swatch_selected(
        "Red",
        "Red",
        Some(0xFFB6B6),
        false,
        true
    ));
    assert!(!is_swatch_selected("None", "None", None, false, true));
}
