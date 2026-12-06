#![cfg(windows)]

use anyhow::Result;
use gpui_test as gpui;
use gpui_test::{TextRun, px};

#[test]
fn reordered_text_paints_with_its_logical_decoration_runs() -> Result<()> {
    use gpui::{
        Context, IntoElement, ParentElement, Platform, Render, StrikethroughStyle, Styled,
        StyledText, TestAppContext, TestDispatcher, UnderlineStyle, Window, div, rgb,
    };

    const TEXT: &str = "abc مستكشف def";
    const PREFIX: u32 = 0xf03020;
    const SUFFIX: u32 = 0x2080f0;
    const PREFIX_BACKGROUND: u32 = 0x602010;
    const SUFFIX_BACKGROUND: u32 = 0x104060;
    struct Label;
    impl Render for Label {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let runs = [
                (3, PREFIX, PREFIX_BACKGROUND),
                (TEXT.len() - 3, SUFFIX, SUFFIX_BACKGROUND),
            ]
            .map(|(len, foreground, background)| TextRun {
                len,
                font: gpui::font("Segoe UI"),
                color: rgb(foreground).into(),
                background_color: Some(rgb(background).into()),
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                strikethrough: Some(StrikethroughStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
            });
            div()
                .text_size(px(16.))
                .child(StyledText::new(TEXT).with_runs(runs.to_vec()))
        }
    }

    let platform = gpui_windows::WindowsPlatform::new(false)?;
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(0),
        None,
        platform.text_system(),
    );
    let window = cx.add_window(|_, _| Label);
    cx.run_until_parked();
    window.update(&mut cx, |_, window, _| {
        let scene = window.rendered_scene();
        let prefix = rgb(PREFIX).into();
        let suffix = rgb(SUFFIX).into();
        let prefix_glyphs: Vec<_> = scene
            .monochrome_sprites
            .iter()
            .filter(|glyph| glyph.color == prefix)
            .collect();
        assert_eq!(prefix_glyphs.len(), 3);
        let prefix_left = prefix_glyphs
            .iter()
            .map(|glyph| glyph.bounds.left())
            .min()
            .unwrap();
        assert!(
            scene
                .monochrome_sprites
                .iter()
                .any(|glyph| { glyph.color == suffix && glyph.bounds.left() < prefix_left })
        );
        for color in [prefix, suffix] {
            assert_eq!(
                scene
                    .underlines
                    .iter()
                    .filter(|line| line.color == color)
                    .count(),
                2
            );
        }
        let background = |color| {
            scene
                .quads
                .iter()
                .find(|quad| quad.background.as_solid() == Some(rgb(color).into()))
                .unwrap()
                .bounds
        };
        assert!(background(SUFFIX_BACKGROUND).left() < background(PREFIX_BACKGROUND).left());
    })?;
    Ok(())
}
