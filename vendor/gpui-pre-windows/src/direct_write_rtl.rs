//! Argus patch: the glyphs of a right-to-left run placed where DirectWrite
//! draws them, and its clusters in visual order.
use super::*;

/// Places the next glyph of a run whose pen is at `pen` and returns the x of
/// the glyph's origin, as DirectWrite draws the run. In a right-to-left run
/// (odd bidi level), given the glyph's design advance, the pen moves leftward
/// and DirectWrite sets the glyph with the right end of its design advance at
/// the pen, whatever its advance in the run; a positive advance offset moves
/// the glyph further left.
pub(super) fn place_glyph(
    pen: &mut f32,
    advance: f32,
    advance_offset: f32,
    right_to_left_design_advance: Option<f32>,
) -> f32 {
    if let Some(design_advance) = right_to_left_design_advance {
        let x = *pen - design_advance - advance_offset;
        *pen -= advance;
        x
    } else {
        let x = *pen + advance_offset;
        *pen += advance;
        x
    }
}

/// The design advances of `glyphs` in a run of `em_size`, which DirectWrite
/// sets the glyphs of a right-to-left run by (see [`place_glyph`]).
pub(super) fn design_advances(
    font_face: &IDWriteFontFace3,
    em_size: f32,
    is_sideways: BOOL,
    glyphs: &[u16],
) -> windows::core::Result<SmallVec<[f32; 32]>> {
    let mut metrics = DWRITE_FONT_METRICS1::default();
    let mut advances = SmallVec::<[i32; 32]>::from_elem(0, glyphs.len());
    unsafe {
        font_face.GetMetrics(&mut metrics);
        font_face.GetDesignGlyphAdvances(
            glyphs.len() as u32,
            glyphs.as_ptr(),
            advances.as_mut_ptr(),
            is_sideways.as_bool(),
        )?;
    }
    let scale = em_size / f32::from(metrics.Base.designUnitsPerEm);
    Ok(advances
        .into_iter()
        .map(|advance| advance as f32 * scale)
        .collect())
}

/// Sets a right-to-left paragraph on `layout` when `text` has right-to-left
/// letters in a right-to-left interface, and returns whether it did. DirectWrite
/// lays such a paragraph out from the right edge of its box, so the box is
/// the line's own width, measured as it is, with no wrapping: the line then
/// starts at its right edge and its runs take the places a right-to-left
/// paragraph gives them.
pub(super) fn set_paragraph_direction(
    layout: &IDWriteTextLayout,
    text: &[u16],
) -> windows::core::Result<bool> {
    let has_right_to_left_letters = text
        .iter()
        .any(|unit| matches!(*unit, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF));
    if !has_right_to_left_letters || !gpui::text_right_to_left() {
        return Ok(false);
    }
    unsafe {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        layout.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
        layout.SetMaxWidth(metrics.widthIncludingTrailingWhitespace)?;
    }
    Ok(true)
}

/// The Latin digit glyph and its advance for an ASCII digit `unit` that
/// DirectWrite shaped as `shaped`, when that is another glyph. In Arabic
/// text DirectWrite substitutes the Arabic-Indic digits for the digits of
/// numbers after Arabic letters (its contextual number substitution, which a
/// text layout does not let a caller turn off), so the process ids,
/// percentages and sizes inside a sentence did not match the Latin digits of
/// the tables and charts. The font's own glyph for the digit replaces it, with
/// its own advance: the Arabic-Indic digits are narrower, and the Latin glyph
/// drawn in their cell overlapped its neighbour.
pub(super) fn latin_digit(
    font_face: &IDWriteFontFace3,
    em_size: f32,
    is_sideways: BOOL,
    unit: u16,
    shaped: u16,
) -> Option<(u16, f32)> {
    if !(u16::from(b'0')..=u16::from(b'9')).contains(&unit)
        && !(unit < 0x80 && [b'%', b'.', b','].contains(&(unit as u8)))
    {
        return None;
    }
    let code = u32::from(unit);
    let mut glyph = 0u16;
    unsafe { font_face.GetGlyphIndices(&code, 1, &mut glyph).ok()? };
    if glyph == 0 || glyph == shaped {
        return None;
    }
    let advance = design_advances(font_face, em_size, is_sideways, &[glyph]).ok()?[0];
    Some((glyph, advance))
}

/// Reverses the clusters of a right-to-left run, whose glyphs DirectWrite lists
/// in logical order, into visual order. Each cluster keeps its own glyphs in
/// order, a base before its marks, so its first glyph stays at its left edge.
pub(super) fn clusters_in_visual_order(glyphs: Vec<ShapedGlyph>) -> Vec<ShapedGlyph> {
    let mut visual = Vec::with_capacity(glyphs.len());
    let mut end = glyphs.len();
    while end > 0 {
        let index = glyphs[end - 1].index;
        let start = glyphs[..end]
            .iter()
            .rposition(|glyph| glyph.index != index)
            .map_or(0, |previous| previous + 1);
        visual.extend_from_slice(&glyphs[start..end]);
        end = start;
    }
    visual
}
