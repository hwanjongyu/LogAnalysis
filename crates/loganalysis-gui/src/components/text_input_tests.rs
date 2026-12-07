use super::*;

#[test]
fn test_text_input_events_variants() {
    let submit = TextInputEvent::Submit;
    let cancel = TextInputEvent::Cancel;
    let change = TextInputEvent::Change;
    assert_ne!(submit, cancel);
    assert_ne!(submit, change);
    assert_eq!(submit, TextInputEvent::Submit);
    assert_eq!(cancel, TextInputEvent::Cancel);
    assert_eq!(change, TextInputEvent::Change);
}

#[test]
fn test_ime_composition_marked_range_semantics() {
    let mut state = TextInputState::default();

    // 1. Insert committed ASCII prefix
    state.replace_text_state(None, "prefix ");
    assert_eq!(state.content.as_ref(), "prefix ");
    assert!(state.marked_range.is_none());
    assert_eq!(state.selected_range, 7..7);

    // 2. Start Hangul IME preedit composition and verify UTF-8 / UTF-16 range consistency
    state.replace_and_mark_state(None, "가나", Some(0..2));
    assert_eq!(state.content.as_ref(), "prefix 가나");
    assert_eq!(state.marked_range, Some(7..13));
    assert_eq!(state.selected_range, 7..13);
    assert_eq!(state.range_to_utf16(&(7..13)), 7..9);
    assert_eq!(state.range_to_utf16(&state.selected_range), 7..9);

    // 3. Cancel active IME preedit (Escape): strips uncommitted slice, second cancel is a no-op
    assert!(state.cancel_ime_preedit());
    assert!(state.marked_range.is_none());
    assert_eq!(state.content.as_ref(), "prefix ");
    assert_eq!(state.selected_range, 7..7);
    assert_eq!(state.pivot, 7);
    assert!(!state.cancel_ime_preedit());

    // 4. Re-enter preedit and commit final Hangul text
    state.replace_and_mark_state(None, "한", None);
    assert_eq!(state.content.as_ref(), "prefix 한");
    assert_eq!(state.marked_range, Some(7..10));

    state.replace_text_state(None, "한글");
    assert!(state.marked_range.is_none());
    assert_eq!(state.content.as_ref(), "prefix 한글");
    assert_eq!(state.selected_range, 13..13);
}

#[test]
fn test_find_word_range_korean_cjk_emoji_no_panic() {
    let content = "안녕하세요 로그 분석";
    // Korean characters are 3 bytes each.
    // "안녕하세요" = 15 bytes (0..15)
    // " " = 1 byte (15..16)
    // "로그" = 6 bytes (16..22)
    // " " = 1 byte (22..23)
    // "분석" = 6 bytes (23..29)

    // Test offset in middle of first word
    let r1 = find_word_range_at(content, 6);
    assert_eq!(r1, 0..15);
    assert_eq!(&content[r1], "안녕하세요");

    // Test offset at boundary between first word and space
    let r_bound = find_word_range_at(content, 15);
    assert_eq!(r_bound, 0..15);
    assert_eq!(&content[r_bound], "안녕하세요");

    // Test offset in middle of second word
    let r2 = find_word_range_at(content, 19);
    assert_eq!(r2, 16..22);
    assert_eq!(&content[r2], "로그");

    // Test offset in middle of third word
    let r3 = find_word_range_at(content, 26);
    assert_eq!(r3, 23..29);
    assert_eq!(&content[r3], "분석");

    // Fuzz every single byte offset: every result must be a valid char boundary without panic!
    for offset in 0..=content.len() {
        let r = find_word_range_at(content, offset);
        assert!(content.is_char_boundary(r.start));
        assert!(content.is_char_boundary(r.end));
        assert!(r.start <= r.end);
        let _slice = &content[r];
    }

    // Test Japanese and Emoji
    let jp_emoji = "こんにちは 世界 🚀🦀";
    for offset in 0..=jp_emoji.len() {
        let r = find_word_range_at(jp_emoji, offset);
        assert!(jp_emoji.is_char_boundary(r.start));
        assert!(jp_emoji.is_char_boundary(r.end));
        let _slice = &jp_emoji[r];
    }
}

#[test]
fn test_find_word_range_ascii_and_whitespace() {
    let text = "hello   world";
    let r_hello = find_word_range_at(text, 2);
    assert_eq!(&text[r_hello], "hello");

    // Inside whitespace
    let r_spaces = find_word_range_at(text, 6);
    assert_eq!(&text[r_spaces], "   ");

    let r_world = find_word_range_at(text, 10);
    assert_eq!(&text[r_world], "world");

    // Empty string
    assert_eq!(find_word_range_at("", 0), 0..0);
}

#[test]
fn test_utf16_range_to_utf8_in_str_mixed_ascii_and_cjk() {
    let text = "Hello 한국어 🚀 World";
    // "Hello " = 6 bytes, 6 UTF-16 code units
    // "한국어" = 9 bytes (3 UTF-8 chars, 3 bytes each), 3 UTF-16 code units
    // " " = 1 byte, 1 UTF-16 code unit
    // "🚀" = 4 bytes (1 UTF-8 char, 4 bytes), 2 UTF-16 code units (surrogate pair)
    // " World" = 6 bytes, 6 UTF-16 code units

    // UTF-16 range for "한국어": start at 6, end at 9 (len 3)
    let r_korean = utf16_range_to_utf8_in_str(text, &(6..9));
    assert_eq!(r_korean, 6..15);
    assert_eq!(&text[r_korean], "한국어");

    // UTF-16 range for "🚀": start at 10, end at 12 (len 2 UTF-16 code units)
    let r_rocket = utf16_range_to_utf8_in_str(text, &(10..12));
    assert_eq!(r_rocket, 16..20);
    assert_eq!(&text[r_rocket], "🚀");

    // Test every possible UTF-16 slice: must always align to valid UTF-8 char boundaries
    let total_utf16 = text.encode_utf16().count();
    for start_u16 in 0..=total_utf16 {
        for end_u16 in start_u16..=total_utf16 {
            let r_utf8 = utf16_range_to_utf8_in_str(text, &(start_u16..end_u16));
            assert!(text.is_char_boundary(r_utf8.start));
            assert!(text.is_char_boundary(r_utf8.end));
            assert!(r_utf8.start <= r_utf8.end);
        }
    }
}

#[test]
fn test_clamp_range_to_char_boundaries_empty_content() {
    assert_eq!(clamp_range_to_char_boundaries("", 0..0), 0..0);
    assert_eq!(clamp_range_to_char_boundaries("", 0..5), 0..0);
    assert_eq!(clamp_range_to_char_boundaries("", 10..2), 0..0);
    assert_eq!(clamp_range_to_char_boundaries("", 10..10), 0..0);
}

#[test]
fn test_clamp_range_to_char_boundaries_ascii() {
    let text = "hello world";
    assert_eq!(clamp_range_to_char_boundaries(text, 0..5), 0..5);
    assert_eq!(clamp_range_to_char_boundaries(text, 5..0), 0..5);
    assert_eq!(clamp_range_to_char_boundaries(text, 3..3), 3..3);
    assert_eq!(clamp_range_to_char_boundaries(text, 0..100), 0..11);
    assert_eq!(clamp_range_to_char_boundaries(text, 50..60), 11..11);
    assert_eq!(clamp_range_to_char_boundaries(text, 60..50), 11..11);
}

#[test]
fn test_clamp_range_to_char_boundaries_korean_hangul_mid_char_slices() {
    let text = "안녕하세요";
    // '안' = 0..3, '녕' = 3..6, '하' = 6..9, '세' = 9..12, '요' = 12..15
    assert_eq!(clamp_range_to_char_boundaries(text, 1..2), 0..3);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 1..2)], "안");

    // Inverted range inside '안'
    assert_eq!(clamp_range_to_char_boundaries(text, 2..1), 0..3);

    // Collapsed cursor inside '안'
    assert_eq!(clamp_range_to_char_boundaries(text, 1..1), 0..0);
    assert_eq!(clamp_range_to_char_boundaries(text, 2..2), 0..0);

    // Range spanning mid-char to mid-char across characters
    assert_eq!(clamp_range_to_char_boundaries(text, 1..4), 0..6);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 1..4)], "안녕");

    assert_eq!(clamp_range_to_char_boundaries(text, 4..8), 3..9);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 4..8)], "녕하");

    assert_eq!(clamp_range_to_char_boundaries(text, 5..13), 3..15);
    assert_eq!(
        &text[clamp_range_to_char_boundaries(text, 5..13)],
        "녕하세요"
    );

    // Boundary edges and out of bounds
    assert_eq!(clamp_range_to_char_boundaries(text, 14..20), 12..15);
    assert_eq!(clamp_range_to_char_boundaries(text, 20..30), 15..15);
}

#[test]
fn test_clamp_range_to_char_boundaries_japanese_kana_kanji() {
    let text = "日本語テスト";
    // '日' = 0..3, '本' = 3..6, '語' = 6..9, 'テ' = 9..12, 'ス' = 12..15, 'ト' = 15..18
    assert_eq!(clamp_range_to_char_boundaries(text, 1..2), 0..3);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 1..2)], "日");

    assert_eq!(clamp_range_to_char_boundaries(text, 4..5), 3..6);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 4..5)], "本");

    assert_eq!(clamp_range_to_char_boundaries(text, 7..11), 6..12);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 7..11)], "語テ");

    assert_eq!(clamp_range_to_char_boundaries(text, 10..16), 9..18);
    assert_eq!(
        &text[clamp_range_to_char_boundaries(text, 10..16)],
        "テスト"
    );

    // Inverted
    assert_eq!(clamp_range_to_char_boundaries(text, 11..7), 6..12);
}

#[test]
fn test_clamp_range_to_char_boundaries_chinese_hanzi() {
    let text = "北京欢迎你";
    // '北' = 0..3, '京' = 3..6, '欢' = 6..9, '迎' = 9..12, '你' = 12..15
    assert_eq!(clamp_range_to_char_boundaries(text, 2..8), 0..9);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 2..8)], "北京欢");

    assert_eq!(clamp_range_to_char_boundaries(text, 1..1), 0..0);

    assert_eq!(clamp_range_to_char_boundaries(text, 8..14), 6..15);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 8..14)], "欢迎你");
}

#[test]
fn test_clamp_range_to_char_boundaries_emojis_4bytes() {
    let text = "🚀🦀🎉🔥";
    // '🚀' = 0..4, '🦀' = 4..8, '🎉' = 8..12, '🔥' = 12..16
    assert_eq!(clamp_range_to_char_boundaries(text, 1..3), 0..4);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 1..3)], "🚀");

    assert_eq!(clamp_range_to_char_boundaries(text, 2..7), 0..8);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 2..7)], "🚀🦀");

    assert_eq!(clamp_range_to_char_boundaries(text, 6..10), 4..12);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 6..10)], "🦀🎉");

    // Collapsed cursors inside 4-byte emojis
    assert_eq!(clamp_range_to_char_boundaries(text, 2..2), 0..0);
    assert_eq!(clamp_range_to_char_boundaries(text, 7..7), 4..4);

    assert_eq!(clamp_range_to_char_boundaries(text, 10..15), 8..16);
    assert_eq!(&text[clamp_range_to_char_boundaries(text, 10..15)], "🎉🔥");

    // Inverted
    assert_eq!(clamp_range_to_char_boundaries(text, 7..2), 0..8);
}

#[test]
fn test_clamp_range_to_char_boundaries_mixed_complex() {
    let text = "Log분석: 🚀 오류(Error 500)発生! 再試行中...";
    // Slice inside Korean '분' (3..6)
    let r1 = clamp_range_to_char_boundaries(text, 4..5);
    assert_eq!(&text[r1], "분");

    // Slice spanning Korean, colon, space, emoji
    let r2 = clamp_range_to_char_boundaries(text, 5..14);
    assert!(text.is_char_boundary(r2.start));
    assert!(text.is_char_boundary(r2.end));
    let _ = &text[r2];
}

#[test]
fn test_clamp_range_to_char_boundaries_exhaustive_fuzz() {
    let samples = [
        "LogAnalysis GPU",
        "대한민국로그분석기",
        "ログ解析ツールこんにちは",
        "日志分析工具欢迎使用",
        "🚀🦀🔥🎉⭐✨",
        "2026-11-08 [오류] 🚀 Exception in 端末: 接続失敗 (Retry #3) 🔥",
    ];

    for sample in samples {
        let len = sample.len();
        for start in 0..=len + 8 {
            for end in 0..=len + 8 {
                let clamped = clamp_range_to_char_boundaries(sample, start..end);
                assert!(
                    clamped.start <= clamped.end,
                    "Range must be monotonic: {:?}",
                    clamped
                );
                assert!(
                    clamped.end <= len,
                    "End bound must not exceed len {}: {:?}",
                    len,
                    clamped
                );
                assert!(
                    sample.is_char_boundary(clamped.start),
                    "Start must be char boundary in '{}' at {}",
                    sample,
                    clamped.start
                );
                assert!(
                    sample.is_char_boundary(clamped.end),
                    "End must be char boundary in '{}' at {}",
                    sample,
                    clamped.end
                );
                // Safe slicing invariant: must never panic!
                let slice = &sample[clamped];
                assert!(slice.len() <= len);
            }
        }
    }
}

#[test]
fn test_simulated_replace_text_in_range_mid_character_cjk_emoji() {
    let text = "안녕하세요 세계 🚀";
    // Slicing inside Korean '안' (0..3) with 1..2
    let clamped1 = clamp_range_to_char_boundaries(text, 1..2);
    assert_eq!(clamped1, 0..3);
    let res1 = format!(
        "{}{}{}",
        &text[..clamped1.start],
        "대",
        &text[clamped1.end..]
    );
    assert_eq!(res1, "대녕하세요 세계 🚀");

    // Slicing across '안' and '녕' with 1..4
    let clamped2 = clamp_range_to_char_boundaries(text, 1..4);
    assert_eq!(clamped2, 0..6);
    let res2 = format!(
        "{}{}{}",
        &text[..clamped2.start],
        "안녕",
        &text[clamped2.end..]
    );
    assert_eq!(res2, "안녕하세요 세계 🚀");

    // Slicing inside emoji '🚀' (22..26) with 23..25
    let emoji_pos = text.find('🚀').unwrap();
    let clamped3 = clamp_range_to_char_boundaries(text, emoji_pos + 1..emoji_pos + 3);
    assert_eq!(clamped3, emoji_pos..emoji_pos + 4);
    let res3 = format!(
        "{}{}{}",
        &text[..clamped3.start],
        "🔥",
        &text[clamped3.end..]
    );
    assert_eq!(res3, "안녕하세요 세계 🔥");

    // Inverted range replacement
    let clamped4 = clamp_range_to_char_boundaries(text, 6..3);
    assert_eq!(clamped4, 3..6); // '녕'
    let res4 = format!(
        "{}{}{}",
        &text[..clamped4.start],
        "심",
        &text[clamped4.end..]
    );
    assert_eq!(res4, "안심하세요 세계 🚀");
}

#[test]
fn test_floor_char_boundary_cursor_operations() {
    let text = "한국어 🚀";
    // '한' = 0..3, '국' = 3..6, '어' = 6..9, ' ' = 9..10, '🚀' = 10..14
    assert_eq!(text.floor_char_boundary(0), 0);
    assert_eq!(text.floor_char_boundary(1), 0);
    assert_eq!(text.floor_char_boundary(2), 0);
    assert_eq!(text.floor_char_boundary(3), 3);
    assert_eq!(text.floor_char_boundary(4), 3);
    assert_eq!(text.floor_char_boundary(5), 3);
    assert_eq!(text.floor_char_boundary(6), 6);
    assert_eq!(text.floor_char_boundary(7), 6);
    assert_eq!(text.floor_char_boundary(8), 6);
    assert_eq!(text.floor_char_boundary(9), 9);
    assert_eq!(text.floor_char_boundary(10), 10);
    assert_eq!(text.floor_char_boundary(11), 10);
    assert_eq!(text.floor_char_boundary(12), 10);
    assert_eq!(text.floor_char_boundary(13), 10);
    assert_eq!(text.floor_char_boundary(14), 14);
    assert_eq!(text.floor_char_boundary(99), 14);

    for offset in 0..=text.len() + 20 {
        let clamped = text.floor_char_boundary(offset);
        assert!(text.is_char_boundary(clamped));
        assert!(clamped <= text.len());
    }
}

#[test]
fn test_text_input_cancel_ime_preedit_strips_uncommitted_text() {
    let content = "검색어: 한abc";
    // '검'=0..3, '색'=3..6, '어'=6..9, ':'=9..10, ' '=10..11, '한'=11..14, 'abc'=14..17
    let (stripped, cursor) = super::strip_marked_range_from_content(content, 11..14);
    assert_eq!(stripped, "검색어: abc");
    assert_eq!(cursor, 11);

    // Interior & out-of-bounds preedit byte range must clamp cleanly to char boundaries
    let (stripped_interior, cursor_interior) =
        super::strip_marked_range_from_content(content, 1..999);
    assert_eq!(stripped_interior, "");
    assert_eq!(cursor_interior, 0);
}

#[test]
fn test_prepaint_state_missing_line_returns_none_without_panic() {
    let state = PrepaintState {
        line: None,
        cursor: None,
        selection: None,
        scroll_offset: px(0.0),
    };
    assert!(
        state.into_paint_parts().is_none(),
        "PrepaintState::into_paint_parts must return None cleanly when shaped line is absent"
    );
}

#[test]
fn test_placeholder_color_derives_from_theme_foreground() {
    let dark_fg: Hsla = crate::theme::Theme::dark().text_primary.into();
    let light_fg: Hsla = crate::theme::Theme::light().text_primary.into();

    let dark_ph = placeholder_color(dark_fg);
    let light_ph = placeholder_color(light_fg);
    assert_eq!(dark_ph.l, dark_fg.l);
    assert!((dark_ph.a - 0.45).abs() < 1e-5);
    assert!(dark_ph.l > 0.5, "Dark theme placeholder must remain light");
    assert_eq!(light_ph.l, light_fg.l);
    assert!((light_ph.a - 0.45).abs() < 1e-5);
}

#[test]
fn test_cursor_moves_and_selections_clear_stale_marked_range() {
    // 1. move_cursor_state clears marked_range so subsequent insert goes at cursor
    let mut st = TextInputState::default();
    st.replace_text_state(None, "hello");
    st.replace_and_mark_state(None, "가", None);
    assert_eq!(st.content.as_ref(), "hello가");
    assert_eq!(st.marked_range, Some(5..8));

    st.move_cursor_state(0);
    assert_eq!(st.marked_range, None);
    st.replace_text_state(None, "X");
    assert_eq!(st.content.as_ref(), "Xhello가");

    // 2. select_to_state clears marked_range
    st.replace_and_mark_state(None, "나", None);
    assert!(st.marked_range.is_some());
    st.select_to_state(0);
    assert_eq!(st.marked_range, None);

    // 3. select_word_state clears marked_range
    st.replace_text_state(None, "hello world");
    st.replace_and_mark_state(None, "!", None);
    assert!(st.marked_range.is_some());
    assert!(st.select_word_state(2));
    assert_eq!(st.marked_range, None);
    assert_eq!(st.selected_range, 0..5);

    // 4. select_all_state clears marked_range
    st.replace_and_mark_state(None, "다", None);
    assert!(st.marked_range.is_some());
    st.select_all_state();
    assert_eq!(st.marked_range, None);
    assert_eq!(st.selected_range, 0..st.content.len());
}

#[test]
fn test_mouse_down_shift_click_extends_selection_from_existing_pivot() {
    let mut st = TextInputState::default();
    st.replace_text_state(None, "alpha beta gamma");

    // Single click sets cursor and pivot at 6 ('b' in "beta")
    st.handle_mouse_down_state(6, 1, false);
    assert_eq!(st.selected_range, 6..6);
    assert_eq!(st.pivot, 6);
    assert!(!st.selection_reversed);

    // Shift-click forward to 10 extends selection from existing pivot 6..10
    st.handle_mouse_down_state(10, 1, true);
    assert_eq!(st.selected_range, 6..10);
    assert_eq!(st.pivot, 6);
    assert!(!st.selection_reversed);

    // Shift-click backward past pivot to 2 reverses selection to 2..6
    st.handle_mouse_down_state(2, 1, true);
    assert_eq!(st.selected_range, 2..6);
    assert_eq!(st.pivot, 6);
    assert!(st.selection_reversed);

    // Double-click selects word and clears marked_range
    st.handle_mouse_down_state(16, 1, false);
    st.replace_and_mark_state(None, "!", None);
    assert!(st.marked_range.is_some());
    st.handle_mouse_down_state(7, 2, false);
    assert_eq!(st.marked_range, None);
    assert_eq!(st.selected_range, 6..10);

    // Triple-click selects all and clears marked_range
    st.replace_and_mark_state(None, "?", None);
    assert!(st.marked_range.is_some());
    st.handle_mouse_down_state(0, 3, false);
    assert_eq!(st.marked_range, None);
    assert_eq!(st.selected_range, 0..st.content.len());
}

#[test]
fn test_commit_ime_preedit_clears_marked_range_and_allows_subsequent_submit() {
    let mut st = TextInputState::default();
    // No preedit -> commit returns false
    assert!(!st.commit_ime_preedit());

    // Populate committed text + Hangul preedit syllable
    st.replace_text_state(None, "로그 ");
    st.replace_and_mark_state(None, "한", None);
    let expected_end = st.content.len();
    assert_eq!(st.marked_range, Some(7..expected_end));

    // First Enter commits preedit in place and blocks submit
    assert!(st.commit_ime_preedit());
    assert_eq!(st.marked_range, None);
    assert_eq!(st.content.as_ref(), "로그 한");
    assert_eq!(st.selected_range, expected_end..expected_end);
    assert_eq!(st.pivot, expected_end);
    assert!(!st.selection_reversed);

    // Subsequent Enter sees no marked_range -> returns false so submit proceeds
    assert!(!st.commit_ime_preedit());

    // Out-of-bounds / mid-UTF-8 marked_range clamps cleanly without panic
    st.marked_range = Some(1..999);
    assert!(st.commit_ime_preedit());
    assert_eq!(st.marked_range, None);
    assert_eq!(st.selected_range, expected_end..expected_end);
    assert_eq!(st.pivot, expected_end);
}

#[test]
fn test_compute_scroll_margin_scales_for_narrow_inputs() {
    assert_eq!(compute_scroll_margin(px(0.0)), px(0.0));
    assert_eq!(compute_scroll_margin(px(40.0)), px(8.0));
    assert_eq!(compute_scroll_margin(px(55.0)), px(11.0));
    // Must always stay strictly less than half the viewport width on narrow inputs
    for w in [10.0, 20.0, 40.0, 55.0] {
        let m: f32 = compute_scroll_margin(px(w)).into();
        assert!(m * 2.0 < w, "margin {m} would oscillate for width {w}");
    }
    assert_eq!(compute_scroll_margin(px(140.0)), px(28.0));
    assert_eq!(compute_scroll_margin(px(300.0)), px(28.0));
}

#[test]
fn test_cancel_ime_preedit_and_empty_boundary_guards() {
    let mut st = TextInputState::default();
    assert!(!st.cancel_ime_preedit());

    st.replace_text_state(None, "abc");
    // At offset 0, previous_boundary(0) == 0 -> selected_range stays empty
    st.selected_range = 0..0;
    assert_eq!(st.previous_boundary(0), 0);
    // At content.len(), next_boundary(len) == len -> selected_range stays empty
    let len = st.content.len();
    assert_eq!(st.next_boundary(len), len);

    // Cancel preedit removes the marked composition text and reports true so caller emits Change
    st.move_cursor_state(len);
    st.replace_and_mark_state(None, "ㅎ", None);
    assert!(st.marked_range.is_some());
    assert!(st.cancel_ime_preedit());
    assert_eq!(st.content.as_ref(), "abc");
    assert_eq!(st.marked_range, None);
    assert_eq!(st.selected_range, 3..3);
}

#[test]
fn test_ime_mid_preedit_backspace_and_delete_preserve_marked_range() {
    // Mid-preedit backspace deletes single grapheme and preserves remaining marked_range
    let mut st = TextInputState::default();
    st.replace_and_mark_state(None, "가나", None);
    assert_eq!(st.marked_range, Some(0..6));
    st.selected_range = 3..3;
    st.pivot = 3;
    assert!(st.backspace_state());
    assert_eq!(st.content.as_ref(), "나");
    assert_eq!(st.marked_range, Some(0..3));
    assert_eq!(st.selected_range, 0..0);
    assert_eq!(st.pivot, 0);

    // Mid-preedit delete deletes single grapheme and preserves remaining marked_range
    let mut st_del = TextInputState::default();
    st_del.replace_and_mark_state(None, "가나", None);
    st_del.selected_range = 3..3;
    st_del.pivot = 3;
    assert!(st_del.delete_state());
    assert_eq!(st_del.content.as_ref(), "가");
    assert_eq!(st_del.marked_range, Some(0..3));
    assert_eq!(st_del.selected_range, 3..3);
    assert_eq!(st_del.pivot, 3);

    // Boundary no-ops at 0..0 (backspace) and len..len (delete)
    let mut st_start = TextInputState::default();
    st_start.replace_and_mark_state(None, "가나", None);
    st_start.selected_range = 0..0;
    st_start.pivot = 0;
    assert!(!st_start.backspace_state());
    assert_eq!(st_start.content.as_ref(), "가나");
    assert_eq!(st_start.marked_range, Some(0..6));

    let mut st_end = TextInputState::default();
    st_end.replace_and_mark_state(None, "가나", None);
    assert_eq!(st_end.selected_range, 6..6);
    assert!(!st_end.delete_state());
    assert_eq!(st_end.content.as_ref(), "가나");
    assert_eq!(st_end.marked_range, Some(0..6));

    // Deleting full preedit clears marked_range = None
    let mut st_full = TextInputState::default();
    st_full.replace_and_mark_state(None, "가", None);
    assert_eq!(st_full.marked_range, Some(0..3));
    assert!(st_full.backspace_state());
    assert_eq!(st_full.content.as_ref(), "");
    assert_eq!(st_full.marked_range, None);
    assert_eq!(st_full.selected_range, 0..0);

    // Non-empty selection spanning full preedit clears marked_range = None
    let mut st_sel_full = TextInputState::default();
    st_sel_full.replace_and_mark_state(None, "가나", Some(0..2));
    assert_eq!(st_sel_full.marked_range, Some(0..6));
    assert_eq!(st_sel_full.selected_range, 0..6);
    assert!(st_sel_full.backspace_state());
    assert_eq!(st_sel_full.content.as_ref(), "");
    assert_eq!(st_sel_full.marked_range, None);
    assert_eq!(st_sel_full.selected_range, 0..0);

    // Non-empty selection inside preedit deletes selected slice and shrinks marked_range
    let mut st_sel_partial = TextInputState::default();
    st_sel_partial.replace_and_mark_state(None, "가나다", None);
    st_sel_partial.selected_range = 3..6;
    assert!(st_sel_partial.delete_state());
    assert_eq!(st_sel_partial.content.as_ref(), "가다");
    assert_eq!(st_sel_partial.marked_range, Some(0..6));
    assert_eq!(st_sel_partial.selected_range, 3..3);

    // Backspace at boundary before preedit shifts marked_range cleanly
    let mut st_prefix = TextInputState::default();
    st_prefix.replace_text_state(None, "ab");
    st_prefix.replace_and_mark_state(None, "가나", None);
    st_prefix.selected_range = 2..2;
    st_prefix.pivot = 2;
    assert!(st_prefix.backspace_state());
    assert_eq!(st_prefix.content.as_ref(), "a가나");
    assert_eq!(st_prefix.marked_range, Some(1..7));
    assert_eq!(st_prefix.selected_range, 1..1);

    // Normal backspace/delete with marked_range == None
    let mut st_norm = TextInputState::default();
    st_norm.replace_text_state(None, "abc");
    st_norm.move_cursor_state(2);
    assert!(st_norm.backspace_state());
    assert_eq!(st_norm.content.as_ref(), "ac");
    assert_eq!(st_norm.selected_range, 1..1);
    assert!(st_norm.delete_state());
    assert_eq!(st_norm.content.as_ref(), "a");
    assert_eq!(st_norm.selected_range, 1..1);
}

#[test]
fn test_replace_and_mark_state_sets_pivot_to_selection_start() {
    let mut st = TextInputState::default();
    st.replace_text_state(None, "prefix ");
    st.replace_and_mark_state(None, "가나", Some(0..2));
    assert_eq!(st.content.as_ref(), "prefix 가나");
    assert_eq!(st.marked_range, Some(7..13));
    assert_eq!(st.selected_range, 7..13);
    assert_eq!(st.pivot, 7);
    assert!(!st.selection_reversed);

    st.select_to_state(10);
    assert_eq!(st.selected_range, 7..10);
    assert!(!st.selection_reversed);

    st.select_to_state(3);
    assert_eq!(st.selected_range, 3..7);
    assert!(st.selection_reversed);
}
