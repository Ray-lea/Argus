use super::{DirectWriteTextSystem, rasterizing_mode};
use anyhow::Result;
use gpui::{
    Font, FontRun, PlatformTextSystem, RenderGlyphParams, TextRun, TextSystem, WindowTextSystem,
    point, px,
};
use std::sync::Arc;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_HIT_TEST_METRICS, DWRITE_RENDERING_MODE1_NATURAL,
    DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC, DWRITE_RENDERING_MODE1_OUTLINE, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, IDWriteTextLayout,
};

#[test]
fn experimental_profiles_separate_cache_keys_and_preserve_ink() -> Result<()> {
    use gpui::GrayscaleProfile::{Hybrid, Native, Soft};
    let system = DirectWriteTextSystem::new()?;
    let font_id = system.font_id(&gpui::font("Segoe UI"))?;
    let glyph_id = system.glyph_for_char(font_id, '8').unwrap();
    for scale_factor in [1., 1.25, 1.5, 2.5] {
        for x in 0..gpui::SUBPIXEL_VARIANTS_X {
            let params = RenderGlyphParams {
                font_id,
                glyph_id,
                font_size: px(13.),
                subpixel_variant: point(x, 0),
                scale_factor,
                is_emoji: false,
                subpixel_rendering: false,
                grayscale_profile: Native,
                dilation: 0,
            };
            let mut keys = std::collections::HashSet::new();
            let mut masks = Vec::new();
            for profile in [Native, Soft, Hybrid] {
                let key = RenderGlyphParams {
                    grayscale_profile: profile,
                    ..params.clone()
                };
                assert!(keys.insert(key.clone()));
                let bounds = system.glyph_raster_bounds(&key)?;
                let (size, mask) = system.rasterize_glyph(&key, bounds)?;
                assert_eq!(mask.len(), (size.width.0 * size.height.0) as usize);
                assert!(mask.iter().any(|&a| a > 128));
                masks.push((bounds, mask));
            }
            let (native_bounds, native) = &masks[0];
            let (bounds, hybrid) = &masks[2];
            assert_eq!(*bounds, native_bounds.dilate(gpui::DevicePixels(1)));
            let w = bounds.size.width.0 as usize;
            let inner: Vec<_> = hybrid
                .chunks_exact(w)
                .skip(1)
                .take(native_bounds.size.height.0 as usize)
                .flat_map(|row| row[1..w - 1].iter().copied())
                .collect();
            assert_ne!(&inner, native, "area refinement unexpectedly fell back");
            let sum = |data: &[u8]| data.iter().map(|&a| u32::from(a)).sum::<u32>() as f32;
            assert!((0.7..1.3).contains(&(sum(hybrid) / sum(native))));
        }
    }
    Ok(())
}

/// A glyph blended with one alpha takes DirectWrite's grayscale coverage,
/// as Direct2D draws grayscale text. The three LCD samples of a pixel
/// weighted into one value spread every edge over more pixels: the same
/// ink then lies on more, lighter pixels.
#[test]
fn grayscale_glyphs_keep_their_edges_sharper_than_weighted_lcd_samples() -> Result<()> {
    let system = DirectWriteTextSystem::new()?;
    let font_id = system.font_id(&gpui::font("Segoe UI"))?;
    // Mean coverage of the ink, weighted by itself: one for a glyph of
    // full and empty pixels only, lower the more of it is partly covered.
    let sharpness = |coverage: &[f64]| {
        let ink: f64 = coverage.iter().sum();
        coverage.iter().map(|c| c * c).sum::<f64>() / ink
    };
    let mut levels = [false; 256];
    for character in ['A', 'l', 'e'] {
        let glyph_id = system
            .glyph_for_char(font_id, character)
            .expect("a Segoe UI letter");
        let (mut gray_sharpness, mut lcd_sharpness) = (0., 0.);
        for scale in [1.0, 1.25, 1.5] {
            for x in 0..gpui::SUBPIXEL_VARIANTS_X as u8 {
                let gray = RenderGlyphParams {
                    font_id,
                    glyph_id,
                    font_size: px(13.),
                    subpixel_variant: point(x, 0),
                    scale_factor: scale,
                    is_emoji: false,
                    subpixel_rendering: false,
                    grayscale_profile: Default::default(),
                    dilation: 0,
                };
                let lcd = RenderGlyphParams {
                    subpixel_rendering: true,
                    ..gray.clone()
                };
                let bounds = system.glyph_raster_bounds(&gray)?;
                let (size, alpha) = system.rasterize_glyph(&gray, bounds)?;
                assert_eq!(alpha.len(), (size.width.0 * size.height.0) as usize);
                let lcd_bounds = system.glyph_raster_bounds(&lcd)?;
                let (lcd_size, rgba) = system.rasterize_glyph(&lcd, lcd_bounds)?;
                assert_eq!(
                    rgba.len(),
                    4 * (lcd_size.width.0 * lcd_size.height.0) as usize
                );
                // The filter of the LCD samples reaches past the grayscale
                // ink on either side.
                assert!(size.width <= lcd_size.width);
                for &a in &alpha {
                    levels[a as usize] = true;
                }
                let gray: Vec<f64> = alpha.iter().map(|&a| f64::from(a) / 255.).collect();
                let weighted: Vec<f64> = rgba
                    .chunks_exact(4)
                    .map(|p| {
                        (54. * f64::from(p[0]) + 183. * f64::from(p[1]) + 19. * f64::from(p[2]))
                            / (256. * 255.)
                    })
                    .collect();
                gray_sharpness += sharpness(&gray);
                lcd_sharpness += sharpness(&weighted);
            }
        }
        assert!(
            gray_sharpness > lcd_sharpness,
            "{character}: {gray_sharpness} against {lcd_sharpness}"
        );
    }
    // Antialiased both ways: DirectWrite samples a grayscale pixel four
    // times across and four times down.
    assert!(levels.into_iter().filter(|used| *used).count() > 8);
    Ok(())
}

#[test]
fn fallback_glyphs_keep_the_requested_fonts_ascent_and_descent() -> Result<()> {
    let system = DirectWriteTextSystem::new()?;
    let font_id = system.font_id(&gpui::font("Segoe UI"))?;
    let metrics = system.font_metrics(font_id);
    let size = px(14.);
    let expected_ascent = size * (metrics.ascent / metrics.units_per_em as f32);
    let expected_descent = size * (-metrics.descent / metrics.units_per_em as f32);
    // Latin alone, Chinese alone (laid out in a fallback font where the
    // system has one) and both.
    for text in [
        "Argus",
        "\u{8fdb}\u{7a0b}",
        "Argus \u{5f00}\u{53d1}\u{7248}",
    ] {
        let layout = system.layout_line(
            text,
            size,
            &[FontRun {
                len: text.len(),
                font_id,
            }],
        );
        assert!(
            (layout.ascent - expected_ascent).abs() < px(0.001),
            "{text}"
        );
        assert!(
            (layout.descent - expected_descent).abs() < px(0.001),
            "{text}"
        );
    }
    Ok(())
}

#[test]
fn rendering_follows_the_recommended_smoothing() {
    assert_eq!(
        rasterizing_mode(DWRITE_RENDERING_MODE1_NATURAL),
        DWRITE_RENDERING_MODE1_NATURAL
    );
    assert_eq!(
        rasterizing_mode(DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC),
        DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC
    );
    assert_eq!(
        rasterizing_mode(DWRITE_RENDERING_MODE1_OUTLINE),
        DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC
    );
}

/// Microsoft YaHei UI at 13 px asks for horizontal smoothing only. Drawn
/// that way, the stem of 忄 in 性 reaches the row of the bottom stroke of
/// 生, as in Windows and Chromium; with vertical smoothing on the same
/// hints it stopped a row short. Skipped where the font is not installed.
#[test]
fn hinted_chinese_strokes_keep_their_length() -> Result<()> {
    let system = DirectWriteTextSystem::new()?;
    let Ok(font_id) = system.font_id(&gpui::font("Microsoft YaHei UI")) else {
        return Ok(());
    };
    let Some(glyph_id) = system.glyph_for_char(font_id, '\u{6027}') else {
        return Ok(());
    };
    let params = RenderGlyphParams {
        font_id,
        glyph_id,
        font_size: px(13.),
        subpixel_variant: point(0, 0),
        scale_factor: 1.0,
        is_emoji: false,
        subpixel_rendering: false,
        grayscale_profile: Default::default(),
        dilation: 0,
    };
    let bounds = system.glyph_raster_bounds(&params)?;
    let (size, alpha) = system.rasterize_glyph(&params, bounds)?;
    let (width, height) = (size.width.0 as usize, size.height.0 as usize);
    let inked = |column: usize, row: usize| alpha[row * width + column] >= 128;
    let last_row = (0..height)
        .rev()
        .find(|&row| (0..width).any(|column| inked(column, row)))
        .expect("inked glyph");
    // The stem is the tallest column in the left third.
    let stem = (0..width / 3)
        .max_by_key(|&column| (0..height).filter(|&row| inked(column, row)).count())
        .expect("left third");
    assert!(
        inked(stem, last_row),
        "the stem ends above the bottom stroke"
    );
    Ok(())
}

#[test]
fn right_to_left_runs_are_laid_out_in_visual_order() -> Result<()> {
    let platform_text_system = Arc::new(DirectWriteTextSystem::new()?);
    let font = Font {
        family: "Segoe UI".into(),
        ..Default::default()
    };
    platform_text_system.font_id(&font)?;
    let text_system =
        WindowTextSystem::new(Arc::new(TextSystem::new(platform_text_system.clone())));
    // The byte index of each glyph from left to right: a right-to-left
    // run reads from its right edge, and numbers inside it left to right.
    let font_id = platform_text_system.font_id(&font)?;
    for (text, visual_order) in [
        ("مستكشف", vec![10, 8, 6, 4, 2, 0]),
        (
            "abc مستكشف def",
            vec![0, 1, 2, 3, 14, 12, 10, 8, 6, 4, 16, 17, 18, 19],
        ),
        // A line whose first strong character is right-to-left is a
        // right-to-left paragraph: the name comes first, from the right.
        ("مستكشف.exe", vec![13, 14, 15, 12, 10, 8, 6, 4, 2, 0]),
        ("3 תהליכים", vec![14, 12, 10, 8, 6, 4, 2, 1, 0]),
        ("مستكشف 2", vec![13, 12, 10, 8, 6, 4, 2, 0]),
        ("אבג 123 דה", vec![13, 11, 10, 7, 8, 9, 6, 4, 2, 0]),
        ("a\tאב\tb", vec![0, 1, 4, 2, 6, 7]),
        // Marks stay after their bases, at the same index.
        ("مُسْتَكْشِف", vec![20, 16, 16, 12, 12, 8, 8, 4, 4, 0, 0]),
    ] {
        for font_size in [px(12.0), px(14.0), px(16.0)] {
            let runs = [TextRun {
                len: text.len(),
                font: font.clone(),
                ..Default::default()
            }];
            let shaped = text_system.shape_line(text.into(), font_size, &runs, None);
            let glyphs = shaped
                .runs
                .iter()
                .flat_map(|run| run.glyphs.iter().map(|glyph| (run.font_id, glyph)))
                .collect::<Vec<_>>();
            assert_eq!(
                glyphs
                    .iter()
                    .map(|(_, glyph)| glyph.index)
                    .collect::<Vec<_>>(),
                visual_order,
                "{text:?}, {font_size:?}"
            );
            // Digits in Arabic text are drawn as Latin ones, whose advances
            // differ from the Arabic-Indic digits DirectWrite measures.
            if text.chars().any(|c| c.is_ascii_digit())
                && text.chars().any(|c| ('؀'..='ۿ').contains(&c))
            {
                continue;
            }
            let layout = native_layout(&platform_text_system, font_id, font_size, text)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            unsafe { layout.GetMetrics(&mut metrics)? };
            assert!(
                (shaped.width - px(metrics.widthIncludingTrailingWhitespace)).abs() < px(0.001),
                "{text:?}, {font_size:?}"
            );
            // Each cluster's first glyph sits where DirectWrite draws it in
            // the cluster DirectWrite hit-tests.
            let mut previous_index = None;
            for (glyph_font_id, glyph) in &glyphs {
                if previous_index.replace(glyph.index) == Some(glyph.index) {
                    continue;
                }
                let position = text[..glyph.index].encode_utf16().count() as u32;
                let mut cluster = DWRITE_HIT_TEST_METRICS::default();
                let (mut x, mut y) = (0.0, 0.0);
                unsafe {
                    layout.HitTestTextPosition(position, false, &mut x, &mut y, &mut cluster)?
                };
                let mut expected = cluster.left;
                if cluster.bidiLevel % 2 == 1 {
                    let design_advance = platform_text_system
                        .advance(*glyph_font_id, glyph.id)?
                        .width
                        * font_size.as_f32()
                        / platform_text_system
                            .font_metrics(*glyph_font_id)
                            .units_per_em as f32;
                    expected += cluster.width - design_advance;
                }
                assert!(
                    (glyph.position.x - px(expected)).abs() < px(0.001),
                    "{text:?}, {font_size:?}: the cluster at {} starts at {:?}, not {expected}",
                    glyph.index,
                    glyph.position.x,
                );
            }
        }
    }
    Ok(())
}

#[test]
fn hebrew_glyphs_in_a_monospace_label_keep_their_fallback_face() -> Result<()> {
    let system = DirectWriteTextSystem::new()?;
    let Ok(mono) = system.font_id(&gpui::font("Cascadia Mono")) else {
        return Ok(());
    };
    for letter in ['ב', 'ת'] {
        let text = letter.to_string();
        let layout = system.layout_line(
            &text,
            px(14.),
            &[FontRun {
                len: text.len(),
                font_id: mono,
            }],
        );
        let run = &layout.runs[0];
        assert_eq!(
            Some(run.glyphs[0].id),
            system.glyph_for_char(run.font_id, letter)
        );
    }
    Ok(())
}

#[test]
fn right_to_left_paragraphs_wrap_in_reading_order() -> Result<()> {
    let platform_text_system = Arc::new(DirectWriteTextSystem::new()?);
    let font = Font {
        family: "Segoe UI".into(),
        ..Default::default()
    };
    platform_text_system.font_id(&font)?;
    let text_system =
        WindowTextSystem::new(Arc::new(TextSystem::new(platform_text_system.clone())));
    let text = "יש לבחור אפליקציה או תהליך כדי להציג את פרטיהם 2 Chrome.exe";
    let runs = [TextRun {
        len: text.len(),
        font: font.clone(),
        ..Default::default()
    }];
    let wrap_width = px(120.0);
    let lines = text_system.shape_text(text.into(), px(14.0), &runs, Some(wrap_width), None)?;
    let layout = &lines[0];
    assert!(
        layout.wrap_boundaries().len() >= 2,
        "{:?}",
        layout.wrap_boundaries()
    );
    // Each line holds the text after the one above it, and fits.
    let mut line_starts = vec![(0, 0)];
    line_starts.extend(
        layout
            .wrap_boundaries()
            .iter()
            .map(|boundary| (boundary.run_ix, boundary.glyph_ix)),
    );
    let runs = &layout.unwrapped_layout.runs;
    let glyphs = runs
        .iter()
        .enumerate()
        .flat_map(|(run_ix, run)| {
            run.glyphs
                .iter()
                .enumerate()
                .map(move |(glyph_ix, glyph)| ((run_ix, glyph_ix), glyph))
        })
        .collect::<Vec<_>>();
    let mut previous_max = None;
    for (line_ix, start) in line_starts.iter().enumerate() {
        let end = line_starts.get(line_ix + 1).copied();
        let line = glyphs
            .iter()
            .filter(|(at, _)| at >= start && end.is_none_or(|end| *at < end))
            .collect::<Vec<_>>();
        let min = line.iter().map(|(_, glyph)| glyph.index).min().unwrap();
        let max = line.iter().map(|(_, glyph)| glyph.index).max().unwrap();
        if line_ix == 0 {
            assert_eq!(min, 0);
        }
        if let Some(previous_max) = previous_max {
            assert!(
                min > previous_max,
                "line {line_ix} starts before the line above ends"
            );
        }
        previous_max = Some(max);
        let left = line.first().unwrap().1.position.x;
        let right = end
            .and_then(|end| glyphs.iter().find(|(at, _)| *at == end))
            .map_or(layout.unwrapped_layout.width, |(_, glyph)| glyph.position.x);
        assert!(
            right - left <= wrap_width + px(1.0),
            "line {line_ix} overflows"
        );
    }
    Ok(())
}

#[test]
fn right_to_left_edge_cases() -> Result<()> {
    let platform_text_system = Arc::new(DirectWriteTextSystem::new()?);
    let font = Font {
        family: "Segoe UI".into(),
        ..Default::default()
    };
    platform_text_system.font_id(&font)?;
    let text_system =
        WindowTextSystem::new(Arc::new(TextSystem::new(platform_text_system.clone())));
    let shape = |text: &str, wrap_width: Option<gpui::Pixels>| {
        let runs = [TextRun {
            len: text.len(),
            font: font.clone(),
            ..Default::default()
        }];
        text_system.shape_text(text.to_owned().into(), px(14.0), &runs, wrap_width, None)
    };
    // Arabic-Indic digits are weak: the first strong character decides.
    assert!(!gpui::is_right_to_left_paragraph("١٢٣ Chrome.exe"));
    assert!(gpui::is_right_to_left_paragraph("١٢٣ مستكشف"));
    // Separators with only whitespace between them wrap without panicking.
    for text in [
        "אבג\u{2028} \u{2028}דהו",
        "אבג\u{2029}  \u{2029} \u{2029}דהו זחט",
        "אבג\u{0085}\u{000B}\u{000C}דהו",
    ] {
        let lines = shape(text, Some(px(20.0)))?;
        let boundaries = lines[0].wrap_boundaries();
        assert!(
            boundaries.windows(2).all(|pair| pair[0] < pair[1]),
            "{text:?}: {boundaries:?}"
        );
    }
    // The trailing space may be the first visual glyph. Keep Latin words
    // in logical order when a narrow Arabic paragraph wraps between them.
    let text = "ا abc def ";
    let width = ["abc", "def"]
        .into_iter()
        .map(|word| shape(word, None).map(|lines| lines[0].unwrapped_layout.width))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .max()
        .unwrap()
        + px(1.);
    let lines = shape(text, Some(width))?;
    let starts = lines[0].row_start_indices();
    let row = |word| starts.partition_point(|start| *start <= text.find(word).unwrap());
    assert!(row("abc") < row("def"), "{starts:?}");
    let _ = shape("اب ", Some(px(10.)))?;

    // The end of a line that ends left to right is right of its last word.
    let text = "abc مستكشف def";
    let lines = shape(text, None)?;
    let end = lines[0]
        .position_for_index(text.len(), px(20.0))
        .expect("end");
    assert!(
        (end.x - lines[0].unwrapped_layout.width).abs() < px(0.001),
        "{end:?}"
    );
    // A right-to-left paragraph that fits needs no wrap boundaries.
    let lines = shape("מנהל משימות", Some(px(1000.0)))?;
    assert!(lines[0].wrap_boundaries().is_empty());
    // A word wider than the line breaks inside, and no line is wider than it.
    let text = "אבג abcdefghijklmnopqrstuvwxyz";
    let wrap_width = px(60.0);
    let lines = shape(text, Some(wrap_width))?;
    let line = &lines[0];
    assert!(
        line.wrap_boundaries().len() >= 3,
        "{:?}",
        line.wrap_boundaries()
    );
    let edges = line
        .wrap_boundaries()
        .iter()
        .map(|boundary| {
            line.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix]
                .position
                .x
        })
        .chain([line.unwrapped_layout.width])
        .collect::<Vec<_>>();
    let mut start = px(0.0);
    for end in edges {
        assert!(end - start <= wrap_width, "{start:?}..{end:?}");
        start = end;
    }
    // Each row starts at its first character in the text, not at its
    // boundary glyph, which right to left is its last.
    let text = "אבג דהו";
    let lines = shape(text, Some(px(30.0)))?;
    assert_eq!(lines[0].row_start_indices(), vec!["אבג ".len()]);
    Ok(())
}

fn native_layout(
    system: &DirectWriteTextSystem,
    font_id: gpui::FontId,
    font_size: gpui::Pixels,
    text: &str,
) -> Result<IDWriteTextLayout> {
    // GPUI's layouts put tab stops every four spaces of the line's font.
    let tab_interval = system
        .layout_line("    ", font_size, &[FontRun { font_id, len: 4 }])
        .width;
    let state = system.state.read();
    let font = &state.fonts[font_id.0];
    let right_to_left = gpui::is_right_to_left_paragraph(text);
    let text = text.encode_utf16().collect::<Vec<_>>();
    unsafe {
        let format = system.components.factory.CreateTextFormat(
            &font.font_family_h,
            &font.font_collection,
            font.font_face.GetWeight(),
            font.font_face.GetStyle(),
            DWRITE_FONT_STRETCH_NORMAL,
            font_size.as_f32(),
            &system.components.locale,
        )?;
        format.SetIncrementalTabStop(tab_interval.as_f32())?;
        let layout = system.components.factory.CreateTextLayout(
            &text,
            &format,
            f32::INFINITY,
            f32::INFINITY,
        )?;
        // The features GPUI's layouts ask for.
        layout.SetTypography(
            &font.features,
            DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: text.len() as u32,
            },
        )?;
        if right_to_left {
            super::make_right_to_left(&layout)?;
        }
        Ok(layout)
    }
}

#[test]
fn right_to_left_glyphs_sit_where_direct_write_draws_them() -> Result<()> {
    use super::{design_advances, place_glyph};
    use std::mem::ManuallyDrop;
    use windows::Win32::{
        Foundation::RECT,
        Graphics::DirectWrite::{
            DWRITE_GLYPH_OFFSET, DWRITE_GLYPH_RUN, DWRITE_GRID_FIT_MODE_DISABLED,
            DWRITE_MEASURING_MODE_NATURAL, DWRITE_RENDERING_MODE1_ALIASED,
            DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, DWRITE_TEXTURE_ALIASED_1x1,
        },
    };
    use windows::core::{BOOL, Interface};

    let system = DirectWriteTextSystem::new()?;
    let font_id = system.font_id(&gpui::font("Segoe UI"))?;
    let state = system.state.read();
    let font_face = &state.fonts[font_id.0].font_face;
    let characters = ['م', '\u{64f}', 'س', '\u{652}', 'ت'].map(u32::from);
    let mut glyph_ids = [0u16; 5];
    unsafe {
        font_face.GetGlyphIndices(
            characters.as_ptr(),
            characters.len() as u32,
            glyph_ids.as_mut_ptr(),
        )?;
    }
    assert!(glyph_ids.iter().all(|&id| id != 0));
    // At 32 px, Segoe UI's 2048 design units per em make every design
    // advance a whole number of 64ths of a pixel; with quarter pixels for
    // the rest, every sum is exact.
    const EM_SIZE: f32 = 32.0;
    let advances = [8.25f32, 0.0, 11.75, 0.0, 5.5];
    let offsets = [
        (0.0, 0.0),
        (-1.25, 4.5),
        (0.0, 0.0),
        (2.5, -2.25),
        (0.75, 0.0),
    ]
    .map(|(advance_offset, ascender_offset)| DWRITE_GLYPH_OFFSET {
        advanceOffset: advance_offset,
        ascenderOffset: ascender_offset,
    });
    let (origin_x, origin_y) = (64.0, 32.0);
    let coverage = |glyph_ids: &[u16],
                    advances: &[f32],
                    offsets: &[DWRITE_GLYPH_OFFSET],
                    bidi_level: u32,
                    origin_x: f32|
     -> Result<(RECT, Vec<u8>)> {
        let glyph_run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(font_face.cast()?)),
            fontEmSize: EM_SIZE,
            glyphCount: glyph_ids.len() as u32,
            glyphIndices: glyph_ids.as_ptr(),
            glyphAdvances: advances.as_ptr(),
            glyphOffsets: offsets.as_ptr(),
            isSideways: BOOL(0),
            bidiLevel: bidi_level,
        };
        let result = unsafe {
            system
                .components
                .factory
                .CreateGlyphRunAnalysis(
                    &glyph_run,
                    None,
                    DWRITE_RENDERING_MODE1_ALIASED,
                    DWRITE_MEASURING_MODE_NATURAL,
                    DWRITE_GRID_FIT_MODE_DISABLED,
                    DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                    origin_x,
                    origin_y,
                )
                .and_then(|analysis| {
                    let bounds = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
                    let mut alpha = vec![
                        0u8;
                        ((bounds.right - bounds.left) * (bounds.bottom - bounds.top))
                            as usize
                    ];
                    analysis.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &bounds, &mut alpha)?;
                    Ok((bounds, alpha))
                })
        };
        drop(ManuallyDrop::into_inner(glyph_run.fontFace));
        Ok(result?)
    };

    // Advances unlike the glyphs' own (as kerning makes them), with
    // offsets either way: DirectWrite sets a right-to-left glyph by its
    // design advance and moves the pen by its advance in the run.
    let expected = coverage(&glyph_ids, &advances, &offsets, 1, origin_x)?;
    let design_advances = design_advances(font_face, EM_SIZE, BOOL(0), &glyph_ids)?;
    assert_ne!(design_advances.as_slice(), advances.as_slice());
    // Draw each glyph where `place_glyph` puts it, left to right, the way
    // GPUI draws a line's glyphs one by one.
    let mut pen = origin_x;
    let placed = advances
        .iter()
        .zip(&offsets)
        .zip(&design_advances)
        .map(
            |((&advance, offset), &design_advance)| DWRITE_GLYPH_OFFSET {
                advanceOffset: place_glyph(
                    &mut pen,
                    advance,
                    offset.advanceOffset,
                    Some(design_advance),
                ),
                ascenderOffset: offset.ascenderOffset,
            },
        )
        .collect::<Vec<_>>();
    let actual = coverage(&glyph_ids, &[0.0; 5], &placed, 0, 0.0)?;
    assert_eq!(pen, origin_x - advances.iter().sum::<f32>());
    assert_eq!(
        (actual.0.left, actual.0.top, actual.0.right, actual.0.bottom),
        (
            expected.0.left,
            expected.0.top,
            expected.0.right,
            expected.0.bottom
        )
    );
    assert!(actual.1 == expected.1, "the glyphs are drawn elsewhere");
    Ok(())
}

/// DirectWrite shapes the digits after Arabic letters as Arabic-Indic digits;
/// the text system keeps the font's Latin digit glyphs, as in the numbers of
/// the tables, with no change to text without Arabic.
#[test]
fn digits_in_arabic_text_stay_latin() -> Result<()> {
    let system = DirectWriteTextSystem::new()?;
    let font_id = system.font_id(&gpui::font("Segoe UI"))?;
    let glyphs = |text: &str| {
        let layout = system.layout_line(
            text,
            px(14.),
            &[FontRun {
                len: text.len(),
                font_id,
            }],
        );
        layout
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter().map(|glyph| (glyph.index, glyph.id.0)))
            .collect::<Vec<_>>()
    };
    let latin = glyphs("80");
    let arabic = glyphs("ب 80");
    // The two digits sit at byte indices 3 and 4 after the letter and space.
    for (digit, expected) in [(3, latin[0].1), (4, latin[1].1)] {
        let (_, id) = arabic.iter().find(|(index, _)| *index == digit).unwrap();
        assert_eq!(*id, expected, "digit at byte {digit}");
    }
    // Each digit advances by its own Latin advance, so neighbours do not overlap.
    let positions = {
        let layout = system.layout_line(
            "ب 80",
            px(14.),
            &[FontRun {
                len: "ب 80".len(),
                font_id,
            }],
        );
        layout
            .runs
            .iter()
            .flat_map(|run| {
                run.glyphs
                    .iter()
                    .map(|glyph| (glyph.index, glyph.position.x))
            })
            .collect::<Vec<_>>()
    };
    let x = |digit| {
        positions
            .iter()
            .find(|(index, _)| *index == digit)
            .unwrap()
            .1
    };
    let design = system.advance(font_id, gpui::GlyphId(latin[0].1))?.width * 14.
        / system.font_metrics(font_id).units_per_em as f32;
    assert!(((x(4) - x(3)) - px(design)).abs() < px(0.001));
    Ok(())
}

/// DirectWrite's fallback served a face with Arabic glyphs under the family
/// name "Cascadia Mono", which the text system took for the listed font of
/// that name and drew with its glyph indices (skipped where the font is not
/// installed).
#[test]
fn a_fallback_face_sharing_a_listed_family_name_keeps_its_own_font() -> Result<()> {
    let platform = Arc::new(DirectWriteTextSystem::new()?);
    let Ok(listed) = platform.font_id(&gpui::font("Cascadia Mono")) else {
        return Ok(());
    };
    let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(platform.clone())));
    let font = gpui::font("Cascadia Mono");
    let text = "الافتراضي";
    let runs = [TextRun {
        len: text.len(),
        font: font.clone(),
        ..Default::default()
    }];
    let shaped = text_system.shape_line(text.into(), px(13.), &runs, None);
    let state = platform.state.read();
    let listed_glyphs = unsafe { state.fonts[listed.0].font_face.GetGlyphCount() };
    for run in &shaped.runs {
        // Arabic is drawn with a face of its own, not the listed one.
        let drawn = unsafe { state.fonts[run.font_id.0].font_face.GetGlyphCount() };
        if drawn == listed_glyphs {
            let mut cmap = 0u16;
            unsafe {
                state.fonts[run.font_id.0]
                    .font_face
                    .GetGlyphIndices(&0x627, 1, &mut cmap)?
            };
            assert_ne!(cmap, 0, "Arabic letters drawn with a font lacking them");
        }
    }
    Ok(())
}
