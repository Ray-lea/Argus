// Argus patch: subpixel glyphs on a window with a backdrop behind it
// (subpixel_backdrop.rs).
//
// A glyph blended by colour channel lets a share of what is behind it through
// each channel, `1 - alpha.r`, `1 - alpha.g` and `1 - alpha.b`, and a
// translucent window has one alpha for a pixel: the compositor lets the same
// share of the backdrop through all three. A pixel is given the largest of
// the three coverages as its alpha, `cover` (`subpixel_sprite_fragment`), and
// the colour the backdrop is expected to have, `backdrop`, stands in for the
// shares that alpha keeps out. Over an empty pixel the compositor then shows
//
//   glyph * alpha + backdrop * (cover - alpha) + behind * (1 - cover)
//
// which is `glyph * alpha + behind * (1 - alpha)` where the backdrop has the
// colour expected, as on an opaque window, and differs from it by
// `(behind - backdrop) * (cover - alpha)` elsewhere: by a share of the
// difference on the edges of a stroke only.
//
// This fills the cells around a batch of glyphs with the backdrop's colour,
// blended as `backdrop * (1 - target alpha)`: added before the glyphs are
// drawn and taken back after them.

MonochromeSpriteFragmentInput subpixel_backdrop_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    return monochrome_sprite_vertex(vertex_id, instance_id);
}

float4 subpixel_backdrop_fragment(MonochromeSpriteFragmentInput input): SV_Target {
    return float4(
        float((subpixel_backdrop >> 16) & 0xffu),
        float((subpixel_backdrop >> 8) & 0xffu),
        float(subpixel_backdrop & 0xffu),
        255.0) / 255.0;
}
